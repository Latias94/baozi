use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Arc;

use baozi_core::{Node, NodeId, SkinId};

use super::link::relative_frame;
use super::mesh::{ExternalMeshFrame, MeshInput};
use super::{Context, LinkGeometryRole};
use crate::budget::overflow;
use crate::compile::{Evaluated, Placement};
use crate::error::ModelError;
use crate::external::core_affine_to_row_major;
use crate::lower::rig::{RigScope, SkinBinding, ordinal};
use crate::lower::{SceneLowerer, core_matrix};
use crate::math::{IDENTITY, Mat4D, det3, invert_affine, mul, scale};
use crate::rig::{PreparedWeights, SkinBindDef, invalid, order_skin_bindings};

pub(in crate::lower) struct PendingSkinBinding {
    name: Option<String>,
    path: String,
    bind: Arc<SkinBindDef>,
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
        if bind.from_placement.is_some() {
            let index = self.pending_skin_bindings.len();
            self.ledger
                .charge_buffer(1, size_of::<PendingSkinBinding>())?;
            self.ledger.charge_memory(context.path.len())?;
            self.ledger
                .charge_memory(placement.name.as_ref().map_or(0, String::len))?;
            self.pending_skin_bindings.push(PendingSkinBinding {
                name: placement.name.clone(),
                path: context.path.to_owned(),
                bind: Arc::clone(bind),
                meshes: Vec::new(),
            });
            return Ok((None, Some(index)));
        }
        let skin = self.bind_skin(
            scope,
            context.parent.expect("placement node"),
            placement.name.as_deref(),
            bind,
            &context.exact_node_frame,
            scope_world,
        )?;
        Ok((Some(skin), None))
    }

    pub(super) fn defer_skin_mesh(
        &mut self,
        binding: usize,
        placement: &Placement,
        context: &Context<'_>,
        exact: &Mat4D,
        link_role: Option<LinkGeometryRole>,
    ) -> Result<NodeId, ModelError> {
        self.ledger.charge_buffer(1, size_of::<PendingMesh>())?;
        self.ledger.charge_memory(context.path.len())?;
        self.ledger
            .charge_memory(placement.name.as_ref().map_or(0, String::len))?;
        // Reserve the mesh host within the authored subtree before visiting its children.
        let host = self.add_node(context.parent, Node::new())?;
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
            .charge_buffer(pending.len(), size_of::<(Option<&str>, &str)>())?;
        let dependencies: Vec<_> = pending
            .iter()
            .map(|job| {
                (
                    job.name.as_deref(),
                    job.bind
                        .from_placement
                        .as_deref()
                        .expect("external placement"),
                )
            })
            .collect();
        let order = order_skin_bindings(
            &dependencies,
            |name| self.named.contains_key(name) || self.folded_link_parts.contains_key(name),
            &mut self.ledger,
            self.control,
        )?;
        for index in order {
            self.control.check()?;
            let job = &pending[index];
            let source = dependencies[index].1;
            self.attach_live_skin(job, source, &mut frames)
                .map_err(|error| error.at_node(job.name.as_deref().unwrap_or(&job.path)))?;
        }
        Ok(())
    }

    fn attach_live_skin(
        &mut self,
        job: &PendingSkinBinding,
        source: &str,
        frames: &mut BTreeMap<SkinId, BindFrame>,
    ) -> Result<(), ModelError> {
        let (skins, anchor) = if let Some(asset) = self.rig_targets.external.get(source) {
            (asset.map.skins.as_slice(), Some(asset.anchor))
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
                entry.insert(self.external_bind_frame(
                    id,
                    anchor.expect("first use of external skin"),
                    source,
                )?)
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
        let skin = SkinBinding {
            id,
            recipe_frame: None,
            world: frame.world,
            weights,
        };
        for pending in &job.meshes {
            self.control.check()?;
            self.finish_skin_mesh(pending, &skin)?;
        }
        if let Some(name) = &job.name {
            self.ledger.charge_memory(name.len())?;
            self.ledger
                .charge_buffer(1, size_of::<(String, SkinId)>() + 24)?;
            self.rig_targets.inherited.insert(name.clone(), id);
        }
        Ok(())
    }

    fn finish_skin_mesh(
        &mut self,
        mesh: &PendingMesh,
        skin: &SkinBinding,
    ) -> Result<(), ModelError> {
        // For each vertex the emitter bakes B^-1 M into q.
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
        let frame = ExternalMeshFrame {
            host: mesh.host,
            node_to_bind,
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

    fn external_bind_frame(
        &mut self,
        id: SkinId,
        anchor: NodeId,
        source: &str,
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
