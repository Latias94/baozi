use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::ptr;
use std::sync::Arc;

use baozi_core::{
    AnimationTarget, Mat4, MeshInstanceId, Node, NodeId, Scene, SceneAppendMap, Skin, SkinId,
};

use super::placement::FaceRegions;
use super::{SceneLowerer, core_trs, node_matrix};
use crate::budget::{ModelLedger, overflow, product};
use crate::compile::Placement;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::math::{IDENTITY, Mat4D, det3, invert_affine, mul};
use crate::rig::{PreparedWeights, SkinBindDef, ValidatedSkeleton, invalid};

#[derive(Default)]
pub(super) struct RigTargets {
    qualified: BTreeMap<String, RigKey>,
    bare: BTreeMap<String, Option<NodeId>>,
    skins: Vec<SkinId>,
    pub(super) external: BTreeMap<String, PlacedExternal>,
    pub(super) inherited: BTreeMap<String, SkinId>,
    pub(super) transfer_sources: BTreeMap<String, TransferSourceMeshes>,
    pub(super) transfer_regions: BTreeMap<MeshInstanceId, FaceRegions>,
    // Validated definitions stay alive for the entire lowering pass.
    shared: BTreeSet<RigKey>,
    rigs: BTreeMap<RigKey, SharedRig>,
}

#[derive(Default)]
pub(super) struct TransferSourceMeshes {
    pub(super) collect_regions: bool,
    pub(super) meshes: Vec<MeshInstanceId>,
}

pub(super) struct PlacedExternal {
    pub(super) anchor: NodeId,
    pub(super) map: SceneAppendMap,
    pub(super) meters_per_bind_unit: f64,
    folded_node_names: Vec<Option<String>>,
}

impl PlacedExternal {
    pub(super) fn new(
        anchor: NodeId,
        map: SceneAppendMap,
        folded_node_names: Vec<Option<String>>,
    ) -> Self {
        Self {
            anchor,
            map,
            meters_per_bind_unit: 1.0,
            folded_node_names,
        }
    }

    pub(super) fn mesh_node_name<'a>(
        &'a self,
        scene: &'a Scene,
        index: usize,
        instance: MeshInstanceId,
    ) -> Option<&'a str> {
        match self.folded_node_names.get(index) {
            Some(name) => name.as_deref(),
            None => scene[scene[instance].node].name.as_deref(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RigScope {
    Siblings(Option<NodeId>),
    Link(NodeId),
}

type RigKey = (RigScope, *const ValidatedSkeleton);

struct SharedRig {
    id: SkinId,
    frame: RecipeSkinFrame,
    world: Mat4D,
    binds: Vec<Mat4D>,
    indices: BTreeMap<String, u32>,
}

#[derive(Clone, Copy)]
pub(super) struct RecipeSkinFrame {
    pub(super) wrapper: NodeId,
    pub(super) bind_ancestor: Option<NodeId>,
}

pub(super) struct SkinBinding {
    pub(super) id: SkinId,
    pub(super) recipe_frame: Option<RecipeSkinFrame>,
    pub(super) world: Mat4D,
    pub(super) weights: PreparedWeights,
    pub(super) meters_per_bind_unit: f64,
    pub(super) transfer_owner: Option<String>,
}

impl RigTargets {
    pub(super) fn transfer_owner(
        &self,
        name: Option<&str>,
        ledger: &mut ModelLedger,
    ) -> Result<Option<String>, ModelError> {
        if let Some(name) = name.filter(|&name| self.transfer_sources.contains_key(name)) {
            ledger.charge_memory(name.len())?;
            Ok(Some(name.to_owned()))
        } else {
            Ok(None)
        }
    }

    pub(super) fn resolve(
        &self,
        name: &str,
        scene: &Scene,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<NodeId>, ModelError> {
        if let Some((placement, joint)) = name.split_once('/') {
            if let Some(key) = self.qualified.get(placement) {
                let rig = &self.rigs[key];
                return Ok(rig
                    .indices
                    .get(joint)
                    .map(|&index| scene[rig.id].joints[index as usize]));
            }
            let skins = self
                .external
                .get(placement)
                .map(|asset| asset.map.skins.as_slice())
                .or_else(|| self.inherited.get(placement).map(std::slice::from_ref));
            if let Some(skins) = skins {
                return external_joint(scene, skins, placement, joint, ledger, control);
            }
        }
        match self.bare.get(name) {
            Some(Some(node)) => Ok(Some(*node)),
            Some(None) => Err(invalid(format!(
                "ambiguous joint target {name:?}; use <instance_name>/<joint_name>"
            ))
            .at_node(name)),
            None => Ok(None),
        }
    }

    fn insert_joint(
        &mut self,
        joint: &str,
        node: NodeId,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_memory(joint.len())?;
        ledger.charge_buffer(1, size_of::<(String, Option<NodeId>)>() + 24)?;
        self.bare
            .entry(joint.to_owned())
            .and_modify(|target| {
                if *target != Some(node) {
                    *target = None;
                }
            })
            .or_insert(Some(node));
        Ok(())
    }

    fn insert_alias(
        &mut self,
        instance: &str,
        key: RigKey,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_memory(instance.len())?;
        ledger.charge_buffer(1, size_of::<(String, RigKey)>() + 24)?;
        match self.qualified.entry(instance.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(key);
                Ok(())
            }
            Entry::Occupied(entry) if *entry.get() == key => Ok(()),
            Entry::Occupied(entry) => Err(invalid(format!(
                "duplicate rig target placement {:?}",
                entry.key()
            ))),
        }
    }
}

pub(super) fn ordinal(name: &str) -> Option<usize> {
    name.strip_prefix('#')?.parse().ok()
}

fn external_joint(
    scene: &Scene,
    skins: &[SkinId],
    placement: &str,
    joint: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<NodeId>, ModelError> {
    if let Some((skin, index)) = joint.split_once('/')
        && let (Some(skin), Some(index)) = (ordinal(skin), ordinal(index))
    {
        return Ok(skins
            .get(skin)
            .and_then(|&id| scene[id].joints.get(index))
            .copied());
    }
    let mut candidates = BTreeMap::new();
    for (skin_index, &skin) in skins.iter().enumerate() {
        ledger.charge_work(scene[skin].joints.len())?;
        for (index, &node) in scene[skin].joints.iter().enumerate() {
            control.check()?;
            if scene[node].name.as_deref() == Some(joint)
                && let Entry::Vacant(entry) = candidates.entry(node)
            {
                ledger.charge_buffer(1, size_of::<(NodeId, (usize, usize))>() + 24)?;
                entry.insert((skin_index, index));
            }
        }
    }
    if candidates.len() > 1 {
        let paths = candidates
            .values()
            .map(|(skin, index)| format!("{placement}/#{skin}/#{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(invalid(format!(
            "ambiguous joint target {placement}/{joint}; candidates: {paths}"
        )));
    }
    ledger.release_memory(candidates.len() * (size_of::<(NodeId, (usize, usize))>() + 24));
    Ok(candidates.into_keys().next())
}

impl SceneLowerer<'_> {
    pub(super) fn register_external(
        &mut self,
        placement: &str,
        external: PlacedExternal,
    ) -> Result<(), ModelError> {
        let map = &external.map;
        for count in [
            map.nodes.len(),
            map.meshes.len(),
            map.mesh_instances.len(),
            map.skins.len(),
            map.materials.len(),
            map.material_variants.len(),
            map.images.len(),
            map.samplers.len(),
            map.textures.len(),
            map.cameras.len(),
            map.lights.len(),
            map.animations.len(),
        ] {
            self.ledger.charge_buffer(count, size_of::<u32>())?;
        }
        self.ledger
            .charge_buffer(map.skins.len(), size_of::<SkinId>())?;
        for &skin in &map.skins {
            self.rig_targets.skins.push(skin);
            self.ledger.charge_work(self.scene[skin].joints.len())?;
            for &node in &self.scene[skin].joints {
                self.control.check()?;
                if let Some(name) = self.scene[node]
                    .name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                {
                    self.rig_targets
                        .insert_joint(name, node, &mut self.ledger)?;
                }
            }
        }
        self.ledger
            .charge_buffer(1, size_of::<(String, PlacedExternal)>() + 24)?;
        self.ledger.charge_memory(placement.len())?;
        if self
            .rig_targets
            .external
            .insert(placement.to_owned(), external)
            .is_some()
        {
            return Err(invalid(format!(
                "duplicate external placement {placement:?}"
            )));
        }
        Ok(())
    }

    pub(super) fn plan_sibling_rigs<'a>(
        &mut self,
        parent: Option<NodeId>,
        placements: impl Iterator<Item = &'a Placement>,
    ) -> Result<(), ModelError> {
        if self.skeletons.is_empty() {
            return Ok(());
        }
        let mut seen = BTreeSet::new();
        let entry_size = size_of::<*const ValidatedSkeleton>() + 24;
        for placement in placements {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if placement.mount.is_some() || placement.link.is_some() {
                continue;
            }
            let Some(skeleton) = placement
                .skin
                .as_ref()
                .and_then(|bind| bind.skeleton.as_deref())
                .and_then(|name| self.skeletons.get(name))
                .map(ptr::from_ref)
            else {
                continue;
            };
            if seen.contains(&skeleton) {
                let key = (RigScope::Siblings(parent), skeleton);
                if !self.rig_targets.shared.contains(&key) {
                    self.ledger.charge_buffer(1, size_of::<RigKey>() + 24)?;
                    self.rig_targets.shared.insert(key);
                }
            } else {
                self.ledger.charge_memory(entry_size)?;
                seen.insert(skeleton);
            }
        }
        let bytes = product(seen.len(), entry_size)?;
        drop(seen);
        self.ledger.release_memory(bytes);
        Ok(())
    }

    pub(super) fn bind_skin(
        &mut self,
        scope: RigScope,
        wrapper: NodeId,
        instance_name: Option<&str>,
        bind: &SkinBindDef,
        wrapper_actual: &Mat4D,
        scope_actual: &Mat4D,
    ) -> Result<SkinBinding, ModelError> {
        let skeletons = Arc::clone(&self.skeletons);
        let name = bind.skeleton.as_deref().expect("recipe skeleton binding");
        let skeleton = skeletons.get(name).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::UnknownReference,
                format!("unknown skeleton {name:?}"),
            )
        })?;
        let key = (scope, ptr::from_ref(skeleton));
        let id = match self.rig_targets.rigs.get(&key) {
            Some(rig) => rig.id,
            None => {
                // Anchor siblings in their parent frame and singleton rigs in their placement frame.
                let (wrapper, world, bind_ancestor) = if let RigScope::Siblings(parent) = scope
                    && self.rig_targets.shared.remove(&key)
                {
                    self.ledger.release_memory(size_of::<RigKey>() + 24);
                    let wrapper = match parent {
                        Some(parent) => parent,
                        None => self.add_node(None, Node::new())?,
                    };
                    (wrapper, *scope_actual, parent)
                } else {
                    (wrapper, *wrapper_actual, Some(wrapper))
                };
                self.ledger
                    .charge_buffer(1, size_of::<(RigKey, SharedRig)>() + 24)?;
                let rig = self.add_rig(
                    wrapper,
                    instance_name.unwrap_or(name),
                    skeleton,
                    world,
                    bind_ancestor,
                )?;
                let id = rig.id;
                self.rig_targets.rigs.insert(key, rig);
                id
            }
        };
        if let Some(name) = instance_name {
            self.rig_targets.insert_alias(name, key, &mut self.ledger)?;
        }
        let rig = &self.rig_targets.rigs[&key];
        let weights = PreparedWeights::new(
            &bind.weights,
            |name| {
                rig.indices
                    .get(name)
                    .copied()
                    .ok_or_else(|| invalid(format!("weight references unknown joint {name:?}")))
            },
            skeleton.joints.iter().map(|joint| joint.parent),
            &rig.binds,
            &mut self.ledger,
            self.control,
        );
        Ok(SkinBinding {
            id,
            recipe_frame: Some(rig.frame),
            world: rig.world,
            weights: weights?,
            meters_per_bind_unit: 1.0,
            transfer_owner: self
                .rig_targets
                .transfer_owner(instance_name, &mut self.ledger)?,
        })
    }

    pub(super) fn node_to_ancestor(
        &mut self,
        node: NodeId,
        ancestor: Option<NodeId>,
    ) -> Result<Mat4D, ModelError> {
        // Work in the local chain so small offsets survive distant world origins.
        let mut local = IDENTITY;
        let mut current = Some(node);
        while current != ancestor {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let id = current.ok_or_else(|| invalid("skin bind frame is outside its placement"))?;
            let node = &self.scene[id];
            local = mul(&node_matrix(node), &local);
            current = node.parent;
        }
        Ok(local)
    }

    fn add_rig(
        &mut self,
        wrapper: NodeId,
        name: &str,
        skeleton: &ValidatedSkeleton,
        wrapper_actual: Mat4D,
        bind_ancestor: Option<NodeId>,
    ) -> Result<SharedRig, ModelError> {
        invert_affine(&wrapper_actual)?;
        let wrapper_world = self.rig_wrapper_world(wrapper)?;
        invert_affine(&core_affine_to_row_major(wrapper_world))?;

        let count = skeleton.joints.len();
        self.ledger
            .charge_buffer(1, size_of::<Skin>() + size_of::<SkinId>())?;
        self.ledger.charge_buffer(
            count,
            size_of::<NodeId>()
                + size_of::<Mat4D>()
                + 2 * size_of::<Mat4>()
                + size_of::<(String, u32)>()
                + 24,
        )?;
        self.ledger.charge_work(count)?;
        let forest_root = if skeleton
            .joints
            .iter()
            .filter(|joint| joint.parent.is_none())
            .count()
            > 1
        {
            Some(self.add_node(Some(wrapper), Node::new())?)
        } else {
            None
        };
        let mut skeleton_root = forest_root;
        let mut nodes = Vec::with_capacity(count);
        let mut binds: Vec<Mat4D> = Vec::with_capacity(count);
        let mut inverse_binds = Vec::with_capacity(count);
        let mut worlds: Vec<Mat4> = Vec::with_capacity(count);
        let mut indices = BTreeMap::new();

        for (index, joint) in skeleton.joints.iter().enumerate() {
            self.control.check()?;
            let mut node = Node::new();
            self.ledger.charge_buffer(2, joint.name.len())?;
            node.name = Some(joint.name.clone());
            node.set_transform_f64(
                core_trs(joint.transform).map_err(|error| error.at_node(&joint.name))?,
            );
            let local = node.transform.to_matrix();
            let local_wide = core_affine_to_row_major(local);
            let (parent, bind, world) = match joint.parent {
                Some(parent) => (
                    nodes[parent],
                    mul(&binds[parent], &local_wide),
                    worlds[parent] * local,
                ),
                None => (
                    forest_root.unwrap_or(wrapper),
                    local_wide,
                    wrapper_world * local,
                ),
            };
            let inverse = invert_affine(&bind).map_err(|error| error.at_node(&joint.name))?;
            let narrowed = Mat4::from_cols_array_2d(std::array::from_fn(|column| {
                std::array::from_fn(|row| inverse[row][column] as f32)
            }));
            let inverse_wide = core_affine_to_row_major(narrowed);
            invert_affine(&inverse_wide).map_err(|error| error.at_node(&joint.name))?;
            if det3(&bind) <= 0.0 || det3(&inverse_wide) <= 0.0 {
                return Err(
                    ModelError::singular_transform("joint bind must preserve orientation")
                        .at_node(&joint.name),
                );
            }
            // Check the bind in wrapper space as well as the actual Core rest palette,
            // so large placement translations cannot hide an invalid inverse bind.
            if !rest_matches(&mul(&bind, &inverse_wide), &IDENTITY)
                || !rest_matches(
                    &core_affine_to_row_major(world * narrowed),
                    &core_affine_to_row_major(wrapper_world),
                )
            {
                return Err(ModelError::singular_transform(
                    "narrowed inverse bind does not reproduce the mesh rest transform",
                )
                .at_node(&joint.name));
            }
            let id = self.add_node(Some(parent), node)?;
            if skeleton_root.is_none() {
                skeleton_root = Some(id);
            }
            self.rig_targets
                .insert_joint(&joint.name, id, &mut self.ledger)?;
            nodes.push(id);
            binds.push(bind);
            inverse_binds.push(narrowed);
            worlds.push(world);
            indices.insert(
                joint.name.clone(),
                u32::try_from(index).map_err(|_| overflow())?,
            );
        }

        let mut skin = Skin::new(nodes, inverse_binds);
        self.ledger.charge_memory(name.len())?;
        skin.name = Some(name.to_owned());
        skin.skeleton = skeleton_root;
        let id = SkinId::try_from(self.scene.skins.len()).map_err(|_| overflow())?;
        self.scene.skins.push(skin);
        self.rig_targets.skins.push(id);
        Ok(SharedRig {
            id,
            frame: RecipeSkinFrame {
                wrapper,
                bind_ancestor,
            },
            world: wrapper_actual,
            binds,
            indices,
        })
    }

    fn rig_wrapper_world(&mut self, wrapper: NodeId) -> Result<Mat4, ModelError> {
        let mut locals = Vec::new();
        let mut current = Some(wrapper);
        while let Some(id) = current {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            self.ledger.charge_buffer(1, size_of::<Mat4>())?;
            let node = &self.scene[id];
            locals.push(node.transform.to_matrix());
            current = node.parent;
        }
        Ok(locals
            .into_iter()
            .rev()
            .fold(Mat4::IDENTITY, |world, local| world * local))
    }

    /// Bounds the joint-time expansion of the first clip, including all scene
    /// ancestors that USD inserts into the skeleton. Reserve full TRS samples
    /// for the union of timestamps, a conservative ceiling on the writer's
    /// per-lane, animated-joint arrays.
    pub(crate) fn validate_skin_animation_budget(&mut self) -> Result<(), ModelError> {
        let Some(clip) = self.scene.animations.first() else {
            return Ok(());
        };
        if self.rig_targets.skins.is_empty() {
            return Ok(());
        }
        self.ledger
            .charge_buffer(clip.channels.len(), size_of::<(NodeId, &[f64])>() + 48)?;
        let mut tracks = BTreeMap::<NodeId, Vec<&[f64]>>::new();
        for channel in &clip.channels {
            self.control.check()?;
            let node = match channel.target {
                AnimationTarget::NodeTranslation(node)
                | AnimationTarget::NodeRotation(node)
                | AnimationTarget::NodeScale(node)
                | AnimationTarget::NodeEulerRotation { node, .. } => node,
                _ => continue,
            };
            tracks.entry(node).or_default().push(&channel.timestamps);
        }
        for &skin in &self.rig_targets.skins {
            let mut joints = BTreeSet::new();
            for &joint in &self.scene[skin].joints {
                let mut current = Some(joint);
                while let Some(node) = current.filter(|node| !joints.contains(node)) {
                    self.control.check()?;
                    self.ledger.charge_buffer(1, size_of::<NodeId>() + 24)?;
                    joints.insert(node);
                    current = self.scene[node].parent;
                }
            }
            let mut times = Vec::new();
            for source in joints.iter().filter_map(|node| tracks.get(node)).flatten() {
                self.control.check()?;
                self.ledger.charge_work(source.len())?;
                self.ledger.charge_buffer(source.len(), size_of::<f64>())?;
                times
                    .try_reserve_exact(source.len())
                    .map_err(|_| overflow())?;
                times.extend_from_slice(source);
            }
            if times.is_empty() {
                continue;
            }
            times.sort_unstable_by(f64::total_cmp);
            times.dedup();
            self.control.check()?;
            let rows = product(
                joints.len(),
                times.len().checked_add(1).ok_or_else(overflow)?,
            )?;
            self.ledger.charge_work(rows)?;
            self.ledger
                .charge_buffer(rows, size_of::<[f32; 10]>())
                .map_err(|mut error| {
                    error.message = format!(
                        "USD joint-time expansion ({} timestamps, {} joints): {}",
                        times.len(),
                        joints.len(),
                        error.message
                    );
                    error
                })?;
        }
        Ok(())
    }
}

fn rest_matches(actual: &Mat4D, expected: &Mat4D) -> bool {
    const TOLERANCE: f64 = 1e-5;
    let scale = expected
        .iter()
        .take(3)
        .flat_map(|row| &row[..3])
        .map(|value| value.abs())
        .fold(0.0, f64::max);
    actual.iter().flatten().all(|value| value.is_finite())
        && (0..4).all(|column| {
            let magnitude = (0..3)
                .map(|row| expected[row][column].abs())
                .fold(0.0, f64::max);
            let magnitude = if column == 3 {
                magnitude.max(scale)
            } else {
                magnitude
            };
            (0..3).all(|row| {
                (actual[row][column] - expected[row][column]).abs() <= TOLERANCE * magnitude
            })
        })
}
