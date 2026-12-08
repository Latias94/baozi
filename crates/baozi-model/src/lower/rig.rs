use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{AnimationTarget, Mat4, Node, NodeId, Skin, SkinId};

use super::{SceneLowerer, core_trs};
use crate::budget::{ModelLedger, overflow, product};
use crate::error::ModelError;
use crate::external::core_affine_to_row_major;
use crate::math::{IDENTITY, Mat4D, det3, invert_affine, mul, transform_point};
use crate::rig::{PreparedWeights, SkinBindDef, ValidatedSkeleton, invalid};

#[derive(Default)]
pub(super) struct RigTargets {
    qualified: BTreeMap<String, NodeId>,
    bare: BTreeMap<String, Option<NodeId>>,
    skins: Vec<SkinId>,
}

impl RigTargets {
    pub(super) fn resolve(&self, name: &str) -> Result<Option<NodeId>, ModelError> {
        if let Some(&node) = self.qualified.get(name) {
            return Ok(Some(node));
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

    fn insert(
        &mut self,
        instance: Option<&str>,
        joint: &str,
        node: NodeId,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_memory(joint.len())?;
        ledger.charge_buffer(1, size_of::<(String, Option<NodeId>)>() + 24)?;
        self.bare
            .entry(joint.to_owned())
            .and_modify(|target| *target = None)
            .or_insert(Some(node));
        if let Some(instance) = instance {
            ledger.charge_memory(
                instance
                    .len()
                    .checked_add(joint.len() + 1)
                    .ok_or_else(overflow)?,
            )?;
            ledger.charge_buffer(1, size_of::<(String, NodeId)>() + 24)?;
            let name = format!("{instance}/{joint}");
            if self.qualified.contains_key(&name) {
                return Err(invalid(format!("duplicate joint target {name:?}")));
            }
            self.qualified.insert(name, node);
        }
        Ok(())
    }
}

impl SceneLowerer<'_> {
    pub(super) fn skin(
        &mut self,
        wrapper: NodeId,
        instance_name: Option<&str>,
        bind: &SkinBindDef,
        skeleton: &ValidatedSkeleton,
        wrapper_actual: &Mat4D,
    ) -> Result<(SkinId, PreparedWeights), ModelError> {
        invert_affine(wrapper_actual)?;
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
                + size_of::<(&str, u32)>()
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
            self.ledger.charge_memory(joint.name.len())?;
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
                .insert(instance_name, &joint.name, id, &mut self.ledger)?;
            nodes.push(id);
            binds.push(bind);
            inverse_binds.push(narrowed);
            worlds.push(world);
            indices.insert(
                joint.name.as_str(),
                u32::try_from(index).map_err(|_| overflow())?,
            );
        }

        let weights = PreparedWeights::new(
            &bind.weights,
            &indices,
            &mut self.ledger,
            self.control,
            || {
                skeleton
                    .joints
                    .iter()
                    .zip(&binds)
                    .map(|(joint, bind)| {
                        let end = transform_point(bind, [0.0; 3]);
                        let start = joint
                            .parent
                            .map_or(end, |parent| transform_point(&binds[parent], [0.0; 3]));
                        [start, end]
                    })
                    .collect()
            },
        )?;
        let mut skin = Skin::new(nodes, inverse_binds);
        let name = instance_name.unwrap_or(&bind.skeleton);
        self.ledger.charge_memory(name.len())?;
        skin.name = Some(name.to_owned());
        skin.skeleton = skeleton_root;
        let id = SkinId::try_from(self.scene.skins.len()).map_err(|_| overflow())?;
        self.scene.skins.push(skin);
        self.rig_targets.skins.push(id);
        Ok((id, weights))
    }

    fn rig_wrapper_world(&mut self, wrapper: NodeId) -> Result<Mat4, ModelError> {
        let mut locals = Vec::new();
        let mut current = Some(wrapper);
        while let Some(id) = current {
            self.control.check()?;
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
