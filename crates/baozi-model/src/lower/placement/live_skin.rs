use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use baozi_core::{Node, NodeId, SkinId};

use super::link::relative_frame;
use super::mesh::{DeferredMeshFrame, MeshInput};
use super::{Context, LinkGeometryRole};
use crate::budget::overflow;
use crate::compile::{Evaluated, Placement, Shape};
use crate::error::ModelError;
use crate::external::core_affine_to_row_major;
use crate::lower::rig::{RigScope, SkinBinding, TransferSourceMeshes, ordinal};
use crate::lower::{SceneLowerer, core_matrix};
use crate::math::{IDENTITY, Mat4D, det3, invert_affine, mul, scale};
use crate::rig::{
    PreparedWeights, SkinBindDef, SkinDependencies, TransferCollector, TransferWeights,
    WeightStrategy, invalid, order_placement_skins,
};

const GROUP_ENTRY_BYTES: usize = size_of::<*const Placement>() + 24;

pub(in crate::lower) struct PendingSkinBinding {
    name: Option<String>,
    path: String,
    bind: Arc<SkinBindDef>,
    local: Option<SkinBinding>,
    meshes: Vec<PendingMesh>,
}

struct PendingMesh {
    name: Option<String>,
    value: Arc<Evaluated>,
    baked_placement_material: bool,
    path: String,
    context: Context<'static>,
    exact: Mat4D,
    link_role: Option<LinkGeometryRole>,
    host: NodeId,
}

struct BindFrame {
    world: Mat4D,
    meters_per_bind_unit: f64,
    binds: Vec<Mat4D>,
    parents: Vec<Option<usize>>,
    names: BTreeMap<String, Vec<u32>>,
}

impl BindFrame {
    fn resolve_joint(&self, name: &str) -> Result<u32, ModelError> {
        if let Some(index) = ordinal(name).filter(|&index| index < self.binds.len()) {
            return u32::try_from(index).map_err(|_| overflow());
        }
        match self.names.get(name).map(Vec::as_slice) {
            Some(&[index]) => Ok(index),
            Some(indices) => Err(invalid(format!(
                "weight references ambiguous external joint {name:?}; use #<joint_palette_index>, candidates: {indices:?}"
            ))),
            None => Err(invalid(format!(
                "weight references unknown external joint {name:?}"
            ))),
        }
    }
}

impl SceneLowerer<'_> {
    pub(super) fn collect_transfer_sources(
        &mut self,
        placements: &[Placement],
    ) -> Result<(), ModelError> {
        let mut groups = BTreeSet::new();
        let result = self.scan_transfer_sources(placements, &mut groups, 1);
        self.ledger.release_memory(groups.len() * GROUP_ENTRY_BYTES);
        result
    }

    fn scan_transfer_sources(
        &mut self,
        placements: &[Placement],
        groups: &mut BTreeSet<*const Placement>,
        depth: usize,
    ) -> Result<(), ModelError> {
        for placement in placements {
            self.control.check()?;
            self.ledger.check_depth(depth)?;
            self.ledger.charge_work(1)?;
            if let Some(bind) = &placement.skin
                && let WeightStrategy::Transfer {
                    source,
                    source_regions,
                    ..
                } = &bind.weights
            {
                let meshes = if let Some(meshes) = self.rig_targets.transfer_sources.get_mut(source)
                {
                    meshes
                } else {
                    self.ledger
                        .charge_buffer(1, size_of::<(String, TransferSourceMeshes)>() + 24)?;
                    self.ledger.charge_memory(source.len())?;
                    self.rig_targets
                        .transfer_sources
                        .entry(source.clone())
                        .or_default()
                };
                meshes.collect_regions |= !source_regions.is_empty();
            }
            // Source declarations are identical in every occurrence of a shared group.
            if let Shape::Group(children) = &placement.value.shape
                && !children.is_empty()
                && !groups.contains(&children.as_ptr())
            {
                self.ledger.charge_memory(GROUP_ENTRY_BYTES)?;
                groups.insert(children.as_ptr());
                self.scan_transfer_sources(children, groups, depth + 1)?;
            }
            self.scan_transfer_sources(&placement.children, groups, depth + 1)?;
        }
        Ok(())
    }

    pub(super) fn placement_skin(
        &mut self,
        placement: &Placement,
        context: &Context<'_>,
        scope: RigScope,
        scope_world: &Mat4D,
    ) -> Result<(Option<SkinBinding>, Option<usize>), ModelError> {
        let Some(bind) = &placement.skin else {
            return Ok((None, context.live_skin));
        };
        let local = if bind.skeleton.is_some() {
            Some(self.bind_skin(
                scope,
                context.parent.expect("placement node"),
                placement.name.as_deref(),
                bind,
                &context.exact_node_frame,
                scope_world,
            )?)
        } else {
            None
        };
        if local.is_none() || matches!(bind.weights, WeightStrategy::Transfer { .. }) {
            let index = self.pending_skin_bindings.len();
            if index == self.pending_skin_bindings.capacity() {
                let grow = index.max(4);
                self.ledger
                    .charge_buffer(grow, size_of::<PendingSkinBinding>())?;
                self.pending_skin_bindings
                    .try_reserve_exact(grow)
                    .map_err(|_| overflow())?;
            }
            self.ledger.charge_memory(context.path.len())?;
            self.ledger
                .charge_memory(placement.name.as_ref().map_or(0, String::len))?;
            self.pending_skin_bindings.push(PendingSkinBinding {
                name: placement.name.clone(),
                path: context.path.to_owned(),
                bind: Arc::clone(bind),
                local,
                meshes: Vec::new(),
            });
            return Ok((None, Some(index)));
        }
        Ok((local, None))
    }

    pub(super) fn defer_skin_mesh(
        &mut self,
        binding: usize,
        placement: &Placement,
        context: &Context<'_>,
        exact: &Mat4D,
        link_role: Option<LinkGeometryRole>,
    ) -> Result<NodeId, ModelError> {
        if self.pending_skin_bindings[binding].meshes.len()
            == self.pending_skin_bindings[binding].meshes.capacity()
        {
            let meshes = &mut self.pending_skin_bindings[binding].meshes;
            let grow = meshes.len().max(4);
            self.ledger.charge_buffer(grow, size_of::<PendingMesh>())?;
            meshes.try_reserve_exact(grow).map_err(|_| overflow())?;
        }
        self.ledger.charge_memory(context.path.len())?;
        self.ledger
            .charge_memory(placement.name.as_ref().map_or(0, String::len))?;
        // Reserve the mesh host within the authored subtree before visiting its children.
        let parent = self.pending_skin_bindings[binding]
            .local
            .as_ref()
            .and_then(|skin| skin.recipe_frame)
            .filter(|_| link_role.is_none())
            .map(|frame| frame.wrapper)
            .or(context.parent);
        let host = self.add_node(parent, Node::new())?;
        self.pending_skin_bindings[binding]
            .meshes
            .push(PendingMesh {
                name: placement.name.clone(),
                value: Arc::clone(&placement.value),
                baked_placement_material: placement.baked_placement_material,
                path: context.path.to_owned(),
                context: Context {
                    skin: None,
                    live_skin: None,
                    path: "",
                    ..*context
                },
                exact: *exact,
                link_role,
                host,
            });
        Ok(host)
    }

    pub(super) fn finish_live_skins(&mut self) -> Result<(), ModelError> {
        let pending = std::mem::take(&mut self.pending_skin_bindings);
        let mut frames = BTreeMap::new();
        self.ledger
            .charge_buffer(pending.len(), size_of::<SkinDependencies<'_>>())?;
        let dependencies: Vec<_> = pending
            .iter()
            .map(|job| job.bind.dependencies(job.name.as_deref()))
            .collect();
        let aliases = pending.iter().enumerate().flat_map(|(index, job)| {
            job.meshes
                .iter()
                .filter_map(move |mesh| mesh.name.as_deref().map(|name| (name, index)))
        });
        let order = order_placement_skins(
            &dependencies,
            aliases,
            |name| self.named.contains_key(name) || self.folded_link_parts.contains_key(name),
            &mut self.ledger,
            self.control,
        )?;
        for index in order {
            self.control.check()?;
            let job = &pending[index];
            self.finish_skin_binding(job, &mut frames)
                .map_err(|error| error.at_node(job.name.as_deref().unwrap_or(&job.path)))?;
        }
        Ok(())
    }

    fn finish_skin_binding(
        &mut self,
        job: &PendingSkinBinding,
        frames: &mut BTreeMap<SkinId, BindFrame>,
    ) -> Result<(), ModelError> {
        let external;
        let skin = if let Some(skin) = &job.local {
            skin
        } else {
            external = self.resolve_live_skin(job, frames)?;
            &external
        };
        let before = self.ledger.usage().memory_bytes;
        let transfer = if let WeightStrategy::Transfer {
            source,
            max_influences,
            max_distance,
            source_regions,
        } = &job.bind.weights
        {
            Some(self.prepare_transfer(
                source,
                source_regions,
                skin,
                *max_influences,
                *max_distance,
            )?)
        } else {
            None
        };
        let scratch = self.ledger.usage().memory_bytes - before;
        for pending in &job.meshes {
            self.control.check()?;
            self.finish_skin_mesh(pending, skin, transfer.as_ref())?;
        }
        drop(transfer);
        self.ledger.release_memory(scratch);
        if job.local.is_none()
            && let Some(name) = &job.name
        {
            self.ledger.charge_memory(name.len())?;
            self.ledger
                .charge_buffer(1, size_of::<(String, SkinId)>() + 24)?;
            self.rig_targets.inherited.insert(name.clone(), skin.id);
        }
        Ok(())
    }

    fn resolve_live_skin(
        &mut self,
        job: &PendingSkinBinding,
        frames: &mut BTreeMap<SkinId, BindFrame>,
    ) -> Result<SkinBinding, ModelError> {
        let source = job
            .bind
            .from_placement
            .as_deref()
            .expect("external placement binding");
        let (skins, anchor) = if let Some(asset) = self.rig_targets.external.get(source) {
            (
                asset.map.skins.as_slice(),
                Some((asset.anchor, asset.meters_per_bind_unit)),
            )
        } else if let Some(skin) = self.rig_targets.inherited.get(source) {
            (std::slice::from_ref(skin), None)
        } else {
            (&[][..], None)
        };
        let id = select_skin(skins, source, job.bind.skin_index)?;
        let frame = match frames.entry(id) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                self.ledger
                    .charge_buffer(1, size_of::<(SkinId, BindFrame)>() + 24)?;
                let (anchor, meters_per_bind_unit) = anchor.expect("first use of external skin");
                entry.insert(self.external_bind_frame(id, anchor, source, meters_per_bind_unit)?)
            }
        };
        let weights = PreparedWeights::new(
            &job.bind.weights,
            |name| frame.resolve_joint(name),
            frame.parents.iter().copied(),
            &frame.binds,
            &mut self.ledger,
            self.control,
        )?;
        Ok(SkinBinding {
            id,
            recipe_frame: None,
            world: frame.world,
            weights,
            meters_per_bind_unit: frame.meters_per_bind_unit,
            transfer_owner: self
                .rig_targets
                .transfer_owner(job.name.as_deref(), &mut self.ledger)?,
        })
    }

    fn finish_skin_mesh(
        &mut self,
        mesh: &PendingMesh,
        skin: &SkinBinding,
        transfer: Option<&TransferWeights>,
    ) -> Result<(), ModelError> {
        let node_to_bind = if skin.recipe_frame.is_none() {
            Some(self.place_live_mesh_host(mesh, skin)?)
        } else {
            None
        };
        let frame = DeferredMeshFrame {
            host: mesh.host,
            node_to_bind,
            transfer,
        };
        let source = MeshInput {
            value: &mesh.value,
            name: mesh.name.as_deref(),
            baked_placement_material: mesh.baked_placement_material,
            morph_weights: None,
        };
        let context = Context {
            skin: Some(skin),
            path: &mesh.path,
            ..mesh.context
        };
        let first = self.scene.mesh_instances.len();
        self.emit_geometry(source, &context, &mesh.exact, mesh.link_role, Some(&frame))?;
        if context.track_mass_sources
            && let Some(definition) = &mesh.value.definition
        {
            self.remember_mass_sources(first, definition)?;
        }
        Ok(())
    }

    fn place_live_mesh_host(
        &mut self,
        mesh: &PendingMesh,
        skin: &SkinBinding,
    ) -> Result<Mat4D, ModelError> {
        // The emitter bakes B^-1 M into bind-space vertex positions.
        let node_to_bind = relative_frame(&skin.world, &mesh.context.exact_node_frame)?;
        let bind_to_node = invert_affine(&node_to_bind)?;
        let mut host = core_matrix(&bind_to_node)?;
        if !host.to_f32().to_matrix().is_trs_decomposable() {
            // The joint palette supplies the full bind transform for unbatched skinning.
            // Keep the host representable in glTF and retain the actual frame for rest geometry.
            host = core_matrix(&scale([det3(&bind_to_node).signum(), 1.0, 1.0]))?;
            self.ledger
                .charge_buffer(1, size_of::<(NodeId, Mat4D)>() + 24)?;
            self.mesh_bind_frames.insert(mesh.host, bind_to_node);
        }
        self.scene[mesh.host].set_transform_f64(host);
        Ok(node_to_bind)
    }

    fn prepare_transfer(
        &mut self,
        source: &str,
        regions: &[String],
        skin: &SkinBinding,
        max_influences: usize,
        max_distance: Option<f64>,
    ) -> Result<TransferWeights, ModelError> {
        let external = self.rig_targets.external.get(source);
        let meshes = if let Some(asset) = external {
            asset.map.mesh_instances.as_slice()
        } else {
            self.rig_targets
                .transfer_sources
                .get(source)
                .map_or(&[][..], |local| local.meshes.as_slice())
        };
        let mut collector = TransferCollector::new(regions, &mut self.ledger)?;
        let mut has_skin = false;
        let mut shared_skin = false;
        for (ordinal, &instance) in meshes.iter().enumerate() {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let Some(id) = self.scene[instance].skin else {
                continue;
            };
            has_skin = true;
            if id != skin.id {
                continue;
            }
            shared_skin = true;
            let mesh = &self.scene[self.scene[instance].mesh];
            let local_regions = self.rig_targets.transfer_regions.get(&instance);
            let node_name =
                external.and_then(|asset| asset.mesh_node_name(&self.scene, ordinal, instance));
            // Both external palette vertices and emitted procedural skin vertices are in B.
            collector.add_mesh(
                &self.scene,
                instance,
                |primitive, face, region, ledger| {
                    if external.is_some() {
                        Ok(mesh.name.as_deref() == Some(region) || node_name == Some(region))
                    } else if let Some(regions) = local_regions {
                        regions.matches(&mesh.primitives[primitive], face, region, ledger)
                    } else {
                        Ok(false)
                    }
                },
                &mut self.ledger,
                self.control,
            )?;
        }
        if !has_skin {
            return Err(invalid(format!(
                "transfer source {source:?} is not a skinned placement"
            )));
        }
        if !shared_skin {
            return Err(invalid(format!(
                "transfer source {source:?} uses a different SkinId than the target placement"
            )));
        }
        collector.finish(
            source,
            (skin.id, skin.meters_per_bind_unit),
            max_influences,
            max_distance,
            &mut self.ledger,
            self.control,
        )
    }

    fn external_bind_frame(
        &mut self,
        id: SkinId,
        anchor: NodeId,
        source: &str,
        meters_per_bind_unit: f64,
    ) -> Result<BindFrame, ModelError> {
        let count = self.scene[id].joints.len();
        self.ledger.charge_buffer(
            count,
            size_of::<Mat4D>() + size_of::<Option<usize>>() + size_of::<(NodeId, usize)>() + 24,
        )?;
        let indices: BTreeMap<_, _> = self.scene[id]
            .joints
            .iter()
            .copied()
            .enumerate()
            .map(|(index, joint)| (joint, index))
            .collect();
        let mut binds = Vec::with_capacity(count);
        let mut parents = Vec::with_capacity(count);
        let mut names = BTreeMap::<String, Vec<u32>>::new();
        let mut frame = None;
        for index in 0..count {
            self.control.check()?;
            let skin = &self.scene[id];
            let joint = skin.joints[index];
            let inverse_bind = core_affine_to_row_major(skin.inverse_bind_matrices[index]);
            let bind = invert_affine(&inverse_bind)
                .map_err(|error| bind_error(source, index, error.message))?;
            let joint_to_anchor = self.node_to_ancestor(joint, Some(anchor))?;
            let product = mul(&joint_to_anchor, &inverse_bind);
            // Compare in asset coordinates so distant world origins cannot mask a discrepancy.
            if let Some(expected) = &frame {
                let relative = relative_frame(expected, &product)
                    .map_err(|error| bind_error(source, index, error.message))?;
                if !relative
                    .iter()
                    .flatten()
                    .zip(IDENTITY.iter().flatten())
                    .all(|(actual, expected)| (actual - expected).abs() <= 1e-4)
                {
                    return Err(bind_error(
                        source,
                        index,
                        "joint rest transform and inverse bind matrix disagree with the shared bind frame",
                    ));
                }
            } else {
                frame = Some(product);
            }
            binds.push(bind);

            let mut parent = self.scene[joint].parent;
            let nearest = loop {
                let Some(node) = parent.filter(|&node| node != anchor) else {
                    break None;
                };
                self.control.check()?;
                self.ledger.charge_work(1)?;
                if let Some(&index) = indices.get(&node) {
                    break Some(index);
                }
                parent = self.scene[node].parent;
            };
            parents.push(nearest);
            if let Some(name) = self.scene[joint]
                .name
                .as_deref()
                .filter(|name| !name.is_empty())
            {
                self.ledger
                    .charge_buffer(1, size_of::<(String, Vec<u32>)>() + 24 + size_of::<u32>())?;
                self.ledger.charge_memory(name.len())?;
                names
                    .entry(name.to_owned())
                    .or_default()
                    .push(u32::try_from(index).map_err(|_| overflow())?);
            }
        }
        let world = mul(
            &self.node_to_ancestor(anchor, None)?,
            &frame.expect("validated nonempty skin"),
        );
        invert_affine(&world).map_err(|error| bind_error(source, 0, error.message))?;
        Ok(BindFrame {
            world,
            meters_per_bind_unit,
            binds,
            parents,
            names,
        })
    }
}

fn select_skin(
    skins: &[SkinId],
    source: &str,
    skin_index: Option<usize>,
) -> Result<SkinId, ModelError> {
    if skins.is_empty() {
        return Err(invalid(format!(
            "skin.from_placement source {source:?} has no live external skin"
        )));
    }
    match skin_index {
        Some(index) => skins.get(index).copied().ok_or_else(|| {
            invalid(format!(
                "skin_index {index} is out of range for placement {source:?} with {} skins",
                skins.len()
            ))
        }),
        None if skins.len() == 1 => Ok(skins[0]),
        None => Err(invalid(format!(
            "skin.from_placement source {source:?} has {} skins; specify skin_index (0..{})",
            skins.len(),
            skins.len()
        ))),
    }
}

fn bind_error(source: &str, joint: usize, reason: impl std::fmt::Display) -> ModelError {
    invalid(format!(
        "inconsistent external bind frame for placement {source:?}, joint palette index {joint}: {reason}"
    ))
}
