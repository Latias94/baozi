use std::collections::HashMap;
use std::error::Error;
use std::mem;

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::postprocess::{PassContext, UnifyAndJoinVertices};
use baozi::scene::{
    AnimationClipId, AttributeDomain, AuthoredTransform, LogicalMesh, MeshId, MeshInstance,
    MeshInstanceId, Node, NodeId, Primitive, Skin, TangentAttribute, TypedAttribute,
};
use baozi::{Aabb, CancellationToken, ImportLimits, Mat4, Scene};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub(crate) fn bake(
    scene: &mut Scene,
    seconds: f64,
    limits: ImportLimits,
    cancellation: &CancellationToken,
) -> Result<()> {
    check_cancelled(cancellation)?;
    if !seconds.is_finite() {
        return Err("--bake-frame requires a finite time in seconds".into());
    }
    scene.validate()?;
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)
        .map_err(|error| format!("could not prepare VRM node constraints: {error}"))?;
    let mut pose = ScenePose::default();
    if scene.animations.is_empty() {
        evaluator.evaluate_rest(scene, &mut pose)?;
    } else {
        evaluator
            .evaluate_clip(scene, AnimationClipId::new(0), seconds, &mut pose)
            .map_err(|error| {
                format!("could not sample the first animation at {seconds}s: {error}")
            })?;
    }
    check_cancelled(cancellation)?;

    let mut output = StaticScene::new(scene, limits, cancellation);
    let mut referenced = vec![false; scene.meshes.len()];
    let mut evaluated = EvaluatedPrimitive::default();
    for node in &scene.nodes {
        check_cancelled(cancellation)?;
        for &id in &node.mesh_instances {
            check_cancelled(cancellation)?;
            let instance = &scene[id];
            let source = &scene[instance.mesh];
            referenced[instance.mesh.index()] = true;
            let placements = instance.instance_transforms.as_ref().map_or(1, Vec::len);
            let skinned = instance.skin.is_some() && placements != 0;
            let bound = if skinned {
                source
                    .primitives
                    .iter()
                    .filter(|p| p.influences.is_some())
                    .count()
            } else {
                0
            };

            // Keep rigid and morph-only draws in their authored node and placement frames.
            if bound == 0 || bound < source.primitives.len() {
                let weights = pose
                    .morph_weights(id)
                    .ok_or("missing sampled morph weights")?;
                let mut local = instance.clone();
                local.mesh = output
                    .local_mesh(scene, instance.mesh, weights, bound != 0)
                    .map_err(|error| format!("mesh instance {id}: {error}"))?;
                local.skin = None;
                local.morph_weights = None;
                output.attach(local)?;
            }
            if bound == 0 {
                continue;
            }

            // Skinning yields world-space vertices. A neutral host also keeps the evaluator's
            // skinned winding, which does not include a rigid placement's reflection adjustment.
            let owner = if pose.worlds()[instance.node] == Mat4::IDENTITY {
                instance.node
            } else {
                output.world_root(scene.nodes.len())?
            };
            let mut projected = None;
            let mut duplicates = HashMap::new();
            for placement in 0..placements {
                check_cancelled(cancellation)?;
                let key = instance.instance_transforms.as_ref().map(|transforms| {
                    transforms[placement]
                        .to_matrix()
                        .columns
                        .map(|col| col.map(f32::to_bits))
                });
                let mesh = if let Some(mesh) = key.and_then(|key| duplicates.get(&key).copied()) {
                    mesh
                } else {
                    output.budget.charge_mesh()?;
                    if placement == 0 {
                        projected =
                            SkinFrames::project(scene, &pose, id, output.budget, cancellation)
                                .map_err(|error| {
                                    format!("mesh instance {id}, placement {placement}: {error}")
                                })?;
                    }
                    let mut mesh = mesh_shell(source);
                    mesh.primitives.try_reserve_exact(bound)?;
                    for (index, primitive) in source.primitives.iter().enumerate() {
                        if primitive.influences.is_none() {
                            continue;
                        }
                        check_cancelled(cancellation)?;
                        let location = |error| {
                            format!(
                                "mesh instance {id}, placement {placement}, primitive {index}: {error}"
                            )
                        };
                        let (eval_scene, eval_pose, eval_instance, eval_index) = projected
                            .as_ref()
                            .and_then(|frames| frames.primitive_source(index))
                            .unwrap_or((scene, &pose, id, index));
                        let primitive =
                            &eval_scene[eval_scene[eval_instance].mesh].primitives[eval_index];
                        output
                            .budget
                            .charge_primitive(primitive)
                            .map_err(|error| location(error.to_string()))?;
                        evaluator
                            .deform_primitive_at(
                                eval_scene,
                                eval_pose,
                                eval_instance,
                                placement,
                                eval_index,
                                &mut evaluated,
                            )
                            .map_err(|error| location(error.to_string()))?;
                        mesh.primitives.push(
                            skinned_primitive(primitive, &mut evaluated, cancellation)
                                .map_err(|error| location(error.to_string()))?,
                        );
                    }
                    let mesh = output.push_mesh(PreparedMesh::Baked(mesh))?;
                    if let Some(key) = key {
                        duplicates.try_reserve(1)?;
                        duplicates.insert(key, mesh);
                    }
                    mesh
                };
                let mut baked = MeshInstance::new(mesh, owner);
                baked.metadata.clone_from(&instance.metadata);
                output.attach(baked)?;
            }
        }
    }

    // Unattached meshes are rendered at identity. A replaced source mesh must not become
    // an extra unattached draw, even when all its original attachments had zero placements.
    for (id, mesh) in scene.meshes_iter() {
        check_cancelled(cancellation)?;
        if !referenced[id.index()] {
            output
                .local_mesh(scene, id, &mesh.default_morph_weights, false)
                .map_err(|error| format!("unattached mesh {id}: {error}"))?;
        }
    }
    output.finish(scene, pose.locals())
}

enum PreparedMesh {
    Original(MeshId),
    Baked(LogicalMesh),
}

struct StaticScene<'a> {
    cancellation: &'a CancellationToken,
    meshes: Vec<PreparedMesh>,
    originals: Vec<Option<MeshId>>,
    // The flag selects the subset without skin influences when the original draw is mixed.
    morphs: HashMap<(MeshId, bool, Vec<u32>), MeshId>,
    instances: Vec<MeshInstance>,
    attachments: Vec<Vec<MeshInstanceId>>,
    world_root: Option<NodeId>,
    budget: MeshBudget,
}

impl<'a> StaticScene<'a> {
    fn new(scene: &Scene, limits: ImportLimits, cancellation: &'a CancellationToken) -> Self {
        Self {
            cancellation,
            meshes: Vec::new(),
            originals: vec![None; scene.meshes.len()],
            morphs: HashMap::new(),
            instances: Vec::new(),
            attachments: vec![Vec::new(); scene.nodes.len()],
            world_root: None,
            budget: MeshBudget::new(limits),
        }
    }

    fn local_mesh(
        &mut self,
        scene: &Scene,
        id: MeshId,
        weights: &[f32],
        omit_bound: bool,
    ) -> Result<MeshId> {
        let active = weights.iter().any(|&weight| weight != 0.0);
        let source = &scene[id];
        if !active && !omit_bound {
            if let Some(mesh) = self.originals[id.index()] {
                return Ok(mesh);
            }
            self.budget.charge_mesh()?;
            for primitive in &source.primitives {
                check_cancelled(self.cancellation)?;
                self.budget.charge_primitive(primitive)?;
            }
            let mesh = self.push_mesh(PreparedMesh::Original(id))?;
            self.originals[id.index()] = Some(mesh);
            return Ok(mesh);
        }

        let key = (
            id,
            omit_bound,
            weights
                .iter()
                .map(|&weight| if weight == 0.0 { 0 } else { weight.to_bits() })
                .collect(),
        );
        if let Some(&mesh) = self.morphs.get(&key) {
            return Ok(mesh);
        }
        self.budget.charge_mesh()?;
        let mut mesh = mesh_shell(source);
        for (index, primitive) in source.primitives.iter().enumerate() {
            check_cancelled(self.cancellation)?;
            if omit_bound && primitive.influences.is_some() {
                continue;
            }
            let unify =
                active && needs_vertex_frames(primitive) && morph_channels(primitive, weights).1;
            let primitive = if unify {
                self.budget
                    .unify_frames(primitive, self.cancellation)
                    .map_err(|error| format!("morph primitive {index}: {error}"))?
            } else {
                self.budget.charge_primitive(primitive)?;
                primitive.clone()
            };
            mesh.primitives.try_reserve(1)?;
            mesh.primitives.push(primitive);
        }
        if active {
            mesh.morph_targets.clone_from(&source.morph_targets);
            mesh.default_morph_weights.extend_from_slice(weights);
            mesh = bake_local_morphs(mesh, weights, self.cancellation)?;
        }
        let mesh = self.push_mesh(PreparedMesh::Baked(mesh))?;
        self.morphs.try_reserve(1)?;
        self.morphs.insert(key, mesh);
        Ok(mesh)
    }

    fn push_mesh(&mut self, mesh: PreparedMesh) -> Result<MeshId> {
        let id = MeshId::try_from(self.meshes.len()).map_err(|_| "too many baked meshes")?;
        self.meshes.try_reserve(1)?;
        self.meshes.push(mesh);
        Ok(id)
    }

    fn world_root(&mut self, node_count: usize) -> Result<NodeId> {
        if let Some(root) = self.world_root {
            return Ok(root);
        }
        let root =
            NodeId::try_from(node_count).map_err(|_| "too many nodes to add a baked root")?;
        self.attachments.try_reserve(1)?;
        self.attachments.push(Vec::new());
        self.world_root = Some(root);
        Ok(root)
    }

    fn attach(&mut self, instance: MeshInstance) -> Result<()> {
        let id = MeshInstanceId::try_from(self.instances.len())
            .map_err(|_| "too many baked mesh instances")?;
        let attachments = &mut self.attachments[instance.node.index()];
        attachments.try_reserve(1)?;
        self.instances.try_reserve(1)?;
        attachments.push(id);
        self.instances.push(instance);
        Ok(())
    }

    fn finish(self, scene: &mut Scene, locals: &[AuthoredTransform]) -> Result<()> {
        let mut source = Vec::new();
        source.try_reserve_exact(scene.meshes.len())?;
        let mut meshes = Vec::new();
        meshes.try_reserve_exact(self.meshes.len())?;
        if self.world_root.is_some() {
            scene.nodes.try_reserve(1)?;
            scene.roots.try_reserve(1)?;
        }
        check_cancelled(self.cancellation)?;

        source.extend(mem::take(&mut scene.meshes).into_iter().map(Some));
        for mesh in self.meshes {
            let mut mesh = match mesh {
                PreparedMesh::Original(id) => {
                    source[id.index()].take().expect("unique source mesh")
                }
                PreparedMesh::Baked(mesh) => mesh,
            };
            mesh.morph_targets.clear();
            mesh.default_morph_weights.clear();
            for primitive in &mut mesh.primitives {
                primitive.morph_deltas.clear();
                primitive.influences = None;
            }
            meshes.push(mesh);
        }
        for (node, &local) in scene.nodes.iter_mut().zip(locals) {
            node.transform = local;
        }
        if self.world_root.is_some() {
            scene.add_root_node(Node::new());
        }
        for (node, attachments) in scene.nodes.iter_mut().zip(self.attachments) {
            node.mesh_instances = attachments;
        }
        scene.meshes = meshes;
        scene.mesh_instances = self.instances;
        scene.skins.clear();
        scene.animations.clear();
        if let Some(vrm) = scene.vrm.as_deref_mut() {
            // The sampled local transforms already include these constraints.
            vrm.node_constraints.clear();
            if let Some(expressions) = vrm
                .avatar
                .as_mut()
                .and_then(|avatar| avatar.expressions.as_mut())
            {
                for expression in expressions
                    .preset
                    .values_mut()
                    .chain(expressions.custom.values_mut())
                {
                    expression.morph_target_binds.clear();
                }
            }
        }
        Ok(())
    }
}

fn mesh_shell(source: &LogicalMesh) -> LogicalMesh {
    let mut mesh = LogicalMesh::default();
    mesh.name.clone_from(&source.name);
    mesh.metadata.clone_from(&source.metadata);
    mesh
}

struct SkinFrames {
    scene: Scene,
    pose: ScenePose,
    instance: MeshInstanceId,
    primitive_map: HashMap<usize, usize>,
}

impl SkinFrames {
    fn project(
        scene: &Scene,
        pose: &ScenePose,
        id: MeshInstanceId,
        mut scratch_budget: MeshBudget,
        cancellation: &CancellationToken,
    ) -> Result<Option<Self>> {
        let source = &scene[id];
        let source_mesh = &scene[source.mesh];
        let mut mesh = LogicalMesh::default();
        let mut primitive_map = HashMap::new();
        // The scratch mesh uses a copy of the remaining budget. Each materialized placement
        // charges the output budget when it consumes the unified geometry.
        for (index, primitive) in source_mesh.primitives.iter().enumerate() {
            check_cancelled(cancellation)?;
            if primitive.influences.is_none() || !needs_vertex_frames(primitive) {
                continue;
            }
            let unified = scratch_budget
                .unify_frames(primitive, cancellation)
                .map_err(|error| format!("primitive {index}: {error}"))?;
            primitive_map.try_reserve(1)?;
            mesh.primitives.try_reserve(1)?;
            primitive_map.insert(index, mesh.primitives.len());
            mesh.primitives.push(unified);
        }
        if primitive_map.is_empty() {
            return Ok(None);
        }
        mesh.morph_targets.clone_from(&source_mesh.morph_targets);
        let weights = pose
            .morph_weights(id)
            .ok_or("missing sampled morph weights")?;
        mesh.default_morph_weights.extend_from_slice(weights);

        // Reuse the sampled world transforms in an isolated rig. This keeps the original
        // palette and placement semantics while sharing the unified geometry across placements.
        let mut projected = Scene::new();
        let mut sampled_node = |id| {
            let mut node = Node::new();
            node.transform = AuthoredTransform::Matrix(pose.worlds()[id]);
            projected.add_root_node(node)
        };
        let owner = sampled_node(source.node);
        let source_skin = &scene[source.skin.expect("bound source instance")];
        let mut joints = Vec::new();
        joints.try_reserve_exact(source_skin.joints.len())?;
        for &joint in &source_skin.joints {
            check_cancelled(cancellation)?;
            joints.push(sampled_node(joint));
        }
        let skin = projected.add_skin(Skin::new(joints, source_skin.inverse_bind_matrices.clone()));
        let mesh = projected.add_mesh(mesh);
        let instance = projected.add_mesh_instance(owner, mesh)?;
        projected[instance].skin = Some(skin);
        projected[instance]
            .instance_transforms
            .clone_from(&source.instance_transforms);
        let pose = ScenePose::from_rest(&projected)?;
        Ok(Some(Self {
            scene: projected,
            pose,
            instance,
            primitive_map,
        }))
    }

    fn primitive_source(
        &self,
        index: usize,
    ) -> Option<(&Scene, &ScenePose, MeshInstanceId, usize)> {
        let index = *self.primitive_map.get(&index)?;
        Some((&self.scene, &self.pose, self.instance, index))
    }
}

fn needs_vertex_frames(primitive: &Primitive) -> bool {
    primitive
        .normals
        .as_ref()
        .is_some_and(|attribute| attribute.domain != AttributeDomain::Vertex)
        || primitive
            .tangents
            .as_ref()
            .is_some_and(|attribute| attribute.domain != AttributeDomain::Vertex)
}

fn morph_channels(primitive: &Primitive, weights: &[f32]) -> (bool, bool) {
    let mut positions = false;
    let mut directions = false;
    for (delta, &weight) in primitive.morph_deltas.iter().zip(weights) {
        if weight != 0.0 {
            positions |= delta.positions.is_some();
            directions |= delta.normals.is_some() || delta.tangents.is_some();
        }
    }
    (positions, directions)
}

fn bake_local_morphs(
    mesh: LogicalMesh,
    weights: &[f32],
    cancellation: &CancellationToken,
) -> Result<LogicalMesh> {
    // Deformation returns world coordinates. Sample morphs at an identity node to avoid a
    // world-space round trip and to share the result even between singular or reflected hosts.
    let mut local = Scene::new();
    let node = local.add_root_node(Node::new());
    let mesh = local.add_mesh(mesh);
    let instance = local.add_mesh_instance(node, mesh)?;
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator.evaluate_rest(&local, &mut pose)?;
    let mut evaluated = EvaluatedPrimitive::default();
    for index in 0..local[mesh].primitives.len() {
        check_cancelled(cancellation)?;
        let (positions, directions) = morph_channels(&local[mesh].primitives[index], weights);
        let deformation = if directions {
            evaluator.deform_primitive(&local, &pose, instance, index, &mut evaluated)
        } else if positions {
            evaluator.deform_positions_at(&local, &pose, instance, 0, index, &mut evaluated)
        } else {
            continue;
        };
        deformation.map_err(|error| format!("morph primitive {index}: {error}"))?;
        let primitive = &mut local[mesh].primitives[index];
        if positions {
            primitive.positions = mem::take(&mut evaluated.positions).into();
            primitive.bounds = bounds(primitive);
        }
        if directions {
            (primitive.normals, primitive.tangents) =
                directions_from(primitive, &mut evaluated, cancellation)
                    .map_err(|error| format!("morph primitive {index}: {error}"))?;
        }
    }
    Ok(local.meshes.pop().expect("one local morph mesh"))
}

fn skinned_primitive(
    source: &Primitive,
    evaluated: &mut EvaluatedPrimitive,
    cancellation: &CancellationToken,
) -> Result<Primitive> {
    let (normals, tangents) = directions_from(source, evaluated, cancellation)?;
    let mut primitive = Primitive::new(source.topology, mem::take(&mut evaluated.positions).into());
    primitive.material = source.material;
    primitive
        .material_variants
        .clone_from(&source.material_variants);
    primitive.indices.clone_from(&source.indices);
    primitive
        .polygon_face_sizes
        .clone_from(&source.polygon_face_sizes);
    primitive.normals = normals;
    primitive.tangents = tangents;
    primitive.texcoords.clone_from(&source.texcoords);
    primitive.colors.clone_from(&source.colors);
    primitive
        .smoothing_groups
        .clone_from(&source.smoothing_groups);
    primitive
        .custom_attributes
        .clone_from(&source.custom_attributes);
    primitive.metadata.clone_from(&source.metadata);
    primitive.bounds = bounds(&primitive);
    Ok(primitive)
}

type VertexDirections = (Option<TypedAttribute<[f32; 3]>>, Option<TangentAttribute>);

fn directions_from(
    source: &Primitive,
    evaluated: &mut EvaluatedPrimitive,
    cancellation: &CancellationToken,
) -> Result<VertexDirections> {
    if source.bitangents.is_some() {
        return Err("cannot bake explicit bitangents; use a signed vertex tangent basis".into());
    }
    let normals = evaluated
        .take_normals()
        .map(|values| TypedAttribute::new(AttributeDomain::Vertex, values));
    if let Some(normals) = &normals {
        for chunk in normals.values.chunks(4096) {
            check_cancelled(cancellation)?;
            if chunk.contains(&[0.0; 3]) {
                return Err("the sampled pose collapses a normal; choose another frame".into());
            }
        }
    }
    let tangents = if let Some(source) = &source.tangents {
        let values = evaluated.take_tangents().ok_or(
            "cannot bake tangents without vertex normals and a signed vertex tangent basis",
        )?;
        for chunk in values.chunks(4096) {
            check_cancelled(cancellation)?;
            if chunk.contains(&[0.0; 4]) {
                return Err("the sampled pose collapses a tangent; choose another frame".into());
            }
        }
        Some(TangentAttribute::new(
            AttributeDomain::Vertex,
            values,
            source.basis,
        ))
    } else {
        None
    };
    Ok((normals, tangents))
}

fn bounds(primitive: &Primitive) -> Option<Aabb> {
    Aabb::from_points(
        primitive
            .positions
            .as_f32()?
            .iter()
            .copied()
            .map(Into::into),
    )
}

#[derive(Clone, Copy)]
struct MeshBudget {
    limits: ImportLimits,
    meshes: usize,
    vertices: usize,
    indices: usize,
}

impl MeshBudget {
    fn new(limits: ImportLimits) -> Self {
        Self {
            limits,
            meshes: 0,
            vertices: 0,
            indices: 0,
        }
    }

    fn charge_mesh(&mut self) -> Result<()> {
        self.meshes = checked_count("baked meshes", self.meshes, 1, self.limits.max_meshes)?;
        Ok(())
    }

    fn charge_primitive(&mut self, primitive: &Primitive) -> Result<()> {
        let vertices = checked_count(
            "baked vertices",
            self.vertices,
            primitive.positions.len(),
            self.limits.max_vertices,
        )?;
        let indices = checked_count(
            "baked indices",
            self.indices,
            primitive.indices.as_ref().map_or(0, Vec::len),
            self.limits.max_indices,
        )?;
        self.vertices = vertices;
        self.indices = indices;
        Ok(())
    }

    fn unify_frames(
        &mut self,
        source: &Primitive,
        cancellation: &CancellationToken,
    ) -> Result<Primitive> {
        let remaining_vertices = self.limits.max_vertices - self.vertices;
        let remaining_indices = self.limits.max_indices - self.indices;
        let context = PassContext::default().with_cancellation(cancellation.clone());
        let output = UnifyAndJoinVertices::unify_primitive(
            source,
            remaining_vertices,
            remaining_indices,
            &context,
        )
        .map_err(|error| format!("vertex unification: {error}"))?;
        self.charge_primitive(&output)?;
        Ok(output)
    }
}

fn checked_count(resource: &'static str, used: usize, added: usize, limit: usize) -> Result<usize> {
    let total = used
        .checked_add(added)
        .ok_or_else(|| format!("{resource} count overflow"))?;
    ImportLimits::check_count(resource, total, limit)?;
    Ok(total)
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<()> {
    if cancellation.is_cancelled() {
        return Err("pose baking cancelled".into());
    }
    Ok(())
}
