use std::{collections::HashMap, ops::Range};

use baozi_core::{
    AuthoredTransform, LogicalMesh, Mat4, MeshId, MeshInstance, MeshInstanceId, NodeId, Primitive,
    Scene,
};

use super::StaticScene;
use super::primitive::{materialize, mesh_shell, needs_vertex_frames};
use crate::{
    EvalError, ScenePose,
    deform::{InstancePose, deform},
};

struct PrimitiveRun {
    range: Range<usize>,
    skinned: bool,
    rigid_mesh: Option<MeshId>,
}

impl StaticScene<'_> {
    pub(super) fn bake_instance(
        &mut self,
        scene: &Scene,
        pose: &ScenePose,
        id: MeshInstanceId,
    ) -> Result<(), EvalError> {
        let instance = &scene[id];
        let source = &scene[instance.mesh];
        let options = self.options;
        let cancellation = options.cancellation.as_ref();
        let weights = pose
            .morph_weights(id)
            .ok_or(EvalError::InvalidData("missing sampled morph weights"))?;
        let locals = instance.instance_transforms.as_deref();
        let mut runs: Vec<PrimitiveRun> = Vec::new();
        if instance.skin.is_some() && locals.is_none_or(|list| !list.is_empty()) {
            for (index, primitive) in source.primitives.iter().enumerate() {
                options.check()?;
                let skinned = primitive.influences.is_some();
                if let Some(last) = runs.last_mut().filter(|last| last.skinned == skinned) {
                    last.range.end += 1;
                } else {
                    runs.try_reserve(1)?;
                    runs.push(PrimitiveRun {
                        range: index..index + 1,
                        skinned,
                        rigid_mesh: None,
                    });
                }
            }
        }
        if runs.iter().all(|run| !run.skinned) {
            let mesh = options.at(
                self.local_mesh(source, instance.mesh, weights, 0..source.primitives.len()),
                format_args!("mesh instance {id}"),
            )?;
            let mut local = MeshInstance::new(mesh, instance.node);
            local
                .instance_transforms
                .clone_from(&instance.instance_transforms);
            local.metadata.clone_from(&instance.metadata);
            local.collision_role = instance.collision_role;
            return self.attach(local);
        }

        let owner = self.skin_host(scene, pose, instance.node)?;
        let sampled = InstancePose::new(scene, pose, id, instance, cancellation)?;
        let mut duplicates = HashMap::new();
        let mut prepared = None;
        let placements = locals
            .into_iter()
            .flatten()
            .copied()
            .map(Some)
            .chain(locals.is_none().then_some(None));
        for (placement, local) in placements.enumerate() {
            let transform_key = local.map(|local| {
                local
                    .to_matrix()
                    .columns
                    .map(|col| col.map(|value| if value == 0.0 { 0 } else { value.to_bits() }))
            });
            for run in &mut runs {
                options.check()?;
                let location = format_args!("mesh instance {id}, placement {placement}");
                let mut baked = if run.skinned {
                    let key = transform_key.map(|key| (run.range.start, key));
                    let mesh = if let Some(mesh) = key.and_then(|key| duplicates.get(&key).copied())
                    {
                        mesh
                    } else {
                        self.budget.charge_mesh(options)?;
                        if prepared.is_none() {
                            let frames = options.at(self.prepare_skin(source), location)?;
                            self.unified |= !frames.is_empty();
                            prepared = Some(frames);
                        }
                        let mesh = self.skin_mesh(
                            source,
                            run.range.clone(),
                            prepared.as_ref().unwrap(),
                            &sampled,
                            local,
                            location,
                        )?;
                        if let Some(key) = key {
                            duplicates.try_reserve(1)?;
                            duplicates.insert(key, mesh);
                        }
                        mesh
                    };
                    MeshInstance::new(mesh, owner)
                } else {
                    let mesh = if let Some(mesh) = run.rigid_mesh {
                        mesh
                    } else {
                        let mesh = options.at(
                            self.local_mesh(source, instance.mesh, weights, run.range.clone()),
                            location,
                        )?;
                        run.rigid_mesh = Some(mesh);
                        mesh
                    };
                    let mut rigid = MeshInstance::new(mesh, instance.node);
                    rigid.instance_transforms = local.map(|local| vec![local]);
                    rigid
                };
                baked.metadata.clone_from(&instance.metadata);
                baked.collision_role = instance.collision_role;
                self.attach(baked)?;
            }
        }
        Ok(())
    }

    fn skin_mesh(
        &mut self,
        source: &LogicalMesh,
        range: Range<usize>,
        prepared: &HashMap<usize, Primitive>,
        sampled: &InstancePose<'_>,
        local: Option<AuthoredTransform>,
        location: std::fmt::Arguments<'_>,
    ) -> Result<MeshId, EvalError> {
        let options = self.options;
        let cancellation = options.cancellation.as_ref();
        let mut mesh = mesh_shell(source);
        mesh.primitives.try_reserve_exact(range.len())?;
        for index in range {
            options.check()?;
            let primitive = prepared.get(&index).unwrap_or(&source.primitives[index]);
            let result = (|| {
                self.budget.charge_primitive(primitive, options)?;
                let placement = sampled.place(primitive, local)?;
                deform(
                    primitive,
                    placement,
                    sampled.morphs(primitive)?,
                    (true, true),
                    &mut self.evaluated,
                )?;
                if self.evaluated.has_reflected_faces() {
                    self.budget.charge_reflected_indices(primitive, options)?;
                }
                materialize(primitive, &mut self.evaluated, (true, true), cancellation)
            })();
            mesh.primitives
                .push(options.at(result, format_args!("{location}, primitive {index}"))?);
        }
        options.at(self.push_mesh(mesh), location)
    }

    fn skin_host(
        &mut self,
        scene: &Scene,
        pose: &ScenePose,
        node: NodeId,
    ) -> Result<NodeId, EvalError> {
        // World-space skin vertices need a neutral host to preserve winding.
        if pose.worlds()[node] == Mat4::IDENTITY {
            return Ok(node);
        }
        let visible = self.effective_visibility.get_or_insert_with(|| {
            scene.compute_effective_visibility_with(|id| pose.local_visibility()[id.index()])
        })[node.index()];

        // Give VRM first-person annotated nodes their own identity host so annotations stay valid.
        let has_vrm_annotation = scene
            .vrm
            .as_deref()
            .and_then(|vrm| vrm.avatar.as_ref())
            .and_then(|avatar| avatar.first_person.as_ref())
            .is_some_and(|fp| {
                fp.mesh_annotations
                    .iter()
                    .any(|annotation| annotation.node == node)
            });
        if has_vrm_annotation {
            if let Some(&host) = self.annotated_hosts.get(&node) {
                return Ok(host);
            }
            let host = self.alloc_world_host(visible)?;
            self.annotated_hosts.try_reserve(1)?;
            self.annotated_hosts.insert(node, host);
            return Ok(host);
        }

        // Shared identity hosts group draws with the same effective visibility.
        let index = usize::from(visible);
        if let Some(root) = self.world_roots[index] {
            return Ok(root);
        }
        let root = self.alloc_world_host(visible)?;
        self.world_roots[index] = Some(root);
        Ok(root)
    }

    fn prepare_skin(&self, source: &LogicalMesh) -> Result<HashMap<usize, Primitive>, EvalError> {
        let mut prepared = HashMap::new();
        // The scratch geometry and each unique output placement have separate budgets.
        let mut budget = self.budget;
        for (index, primitive) in source.primitives.iter().enumerate() {
            self.options.check()?;
            if primitive.influences.is_none() || !needs_vertex_frames(primitive) {
                continue;
            }
            let primitive = self.options.at(
                budget.unify(primitive, self.options),
                format_args!("primitive {index}"),
            )?;
            prepared.try_reserve(1)?;
            prepared.insert(index, primitive);
        }
        Ok(prepared)
    }
}
