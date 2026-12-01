use std::{collections::HashMap, fmt, mem};

use baozi_core::{
    Aabb, AnimationClipId, AttributeDomain, AuthoredTransform, CancellationToken, LogicalMesh,
    Mat4, MeshId, MeshInstance, MeshInstanceId, NodeId, Primitive, Scene, TangentAttribute,
    TypedAttribute, Vec3,
};

use crate::{
    EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, check_cancelled, checkpoint,
    deform::{InstancePose, Morphs, PlacedPrimitive, deform},
};

type VertexUnifier<'a> =
    dyn Fn(&Primitive, usize, usize) -> Result<Primitive, EvalError> + Sync + 'a;
type ErrorReporter<'a> = dyn Fn(BakeErrorDetail<'_>) + Sync + 'a;

/// Additional display details reported by [`BakeOptions::with_error_details`].
#[non_exhaustive]
pub enum BakeErrorDetail<'a> {
    /// A location to prepend to the error message.
    Location(fmt::Arguments<'a>),
    /// A more specific message to display in place of the underlying error.
    Message(fmt::Arguments<'a>),
}

/// Resource limits and optional callbacks for [`SceneEvaluator::bake_pose_with`].
/// The default imposes no resource limits and uses no cancellation token or callbacks.
#[derive(Clone)]
#[non_exhaustive]
pub struct BakeOptions<'a> {
    /// Maximum number of output meshes, including unattached meshes.
    pub max_meshes: usize,
    /// Maximum total vertices across unique output meshes.
    pub max_vertices: usize,
    /// Maximum total explicit indices across unique output meshes.
    pub max_indices: usize,
    /// Shared flag checked during materialization and around scene validation.
    pub cancellation: Option<CancellationToken>,
    unify: Option<&'a VertexUnifier<'a>>,
    report: Option<&'a ErrorReporter<'a>>,
}

impl Default for BakeOptions<'_> {
    fn default() -> Self {
        Self {
            max_meshes: usize::MAX,
            max_vertices: usize::MAX,
            max_indices: usize::MAX,
            cancellation: None,
            unify: None,
            report: None,
        }
    }
}

impl<'a> BakeOptions<'a> {
    /// Supplies a vertex unifier for deformed face- or corner-domain normals and tangents.
    /// The callback receives the source primitive and the remaining vertex and index limits.
    /// Return equivalent geometry with vertex-domain frames and remapped morph and skin rows.
    /// The callback runs only when skinning or directional morphing needs those frames.
    #[must_use]
    pub fn with_vertex_unifier(mut self, unify: &'a VertexUnifier<'a>) -> Self {
        self.unify = Some(unify);
        self
    }

    /// Supplies a callback for additional failure details, reported innermost first.
    /// Locations and limit counts can be displayed alongside the returned [`EvalError`].
    #[must_use]
    pub fn with_error_details(mut self, report: &'a ErrorReporter<'a>) -> Self {
        self.report = Some(report);
        self
    }

    fn check(&self) -> Result<(), EvalError> {
        check_cancelled(self.cancellation.as_ref())
    }

    fn at<T>(
        &self,
        result: Result<T, EvalError>,
        location: fmt::Arguments<'_>,
    ) -> Result<T, EvalError> {
        result.inspect_err(|_| {
            if let Some(report) = self.report {
                report(BakeErrorDetail::Location(location));
            }
        })
    }

    fn charge(
        &self,
        used: &mut usize,
        added: usize,
        limit: usize,
        resource: &'static str,
    ) -> Result<(), EvalError> {
        let total = used.checked_add(added);
        if let Some(total) = total.filter(|&total| total <= limit) {
            *used = total;
            return Ok(());
        }
        if let Some(report) = self.report {
            match total {
                Some(total) => report(BakeErrorDetail::Message(format_args!(
                    "{resource} limit exceeded ({total} > {limit})"
                ))),
                None => report(BakeErrorDetail::Message(format_args!(
                    "{resource} count overflow"
                ))),
            }
        }
        Err(EvalError::LimitExceeded(resource))
    }
}

/// Samples a clip at `time_seconds` and returns its baked static scene.
/// With the `vrm` feature, typed VRM node constraints are applied in their authored basis.
/// See [`SceneEvaluator::bake_pose`] for the deformation and output rules.
pub fn bake_frame(
    scene: &Scene,
    clip: AnimationClipId,
    time_seconds: f64,
) -> Result<Scene, EvalError> {
    #[cfg(feature = "vrm")]
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)?;
    #[cfg(not(feature = "vrm"))]
    let evaluator = SceneEvaluator::new();
    evaluator.bake_clip(scene, clip, time_seconds)
}

impl SceneEvaluator {
    /// Materializes a previously sampled pose in a new scene, leaving the source intact.
    /// Use a pose sampled from the same, unedited scene. The pose supplies the final node
    /// transforms, including any constraints already evaluated. Rigid and morph-only draws
    /// keep their authored placements. Skinning uses world-space geometry, with an identity
    /// node added when needed. Deformed positions are stored as `f32`.
    ///
    /// The output removes clips, skins, morph targets, VRM node constraints and expression
    /// morph bindings. glTF pointer animation is left at the authored property values.
    ///
    /// # Errors
    ///
    /// Deformed normals and tangents must be vertex-domain by default. Deformed tangents
    /// also need vertex normals and a signed basis. Explicit bitangents and collapsed frames
    /// cannot be baked when directions are deformed. Instanced skinning needs an invertible
    /// sampled mesh node transform. An invalid scene or incompatible pose also fails.
    pub fn bake_pose(&self, scene: &Scene, pose: &ScenePose) -> Result<Scene, EvalError> {
        self.bake_pose_with(scene, pose, &BakeOptions::default())
    }

    /// Bakes a sampled pose with resource limits, cancellation, or a vertex unifier.
    /// On error or cancellation the operation returns no partial scene.
    pub fn bake_pose_with(
        &self,
        scene: &Scene,
        pose: &ScenePose,
        options: &BakeOptions<'_>,
    ) -> Result<Scene, EvalError> {
        options.check()?;
        pose.check_scene_match(scene)?;
        let valid = scene.validate();
        options.check()?;
        valid?;
        bake(scene, pose, options)
    }

    /// Samples a clip at a finite time and bakes it, using this evaluator's constraints.
    /// Uses the same sampling rules as [`Self::evaluate_clip`] and geometry rules as [`Self::bake_pose`].
    pub fn bake_clip(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
    ) -> Result<Scene, EvalError> {
        scene.validate()?;
        let mut pose = ScenePose::default();
        self.evaluate_clip(scene, clip, time_seconds, &mut pose)?;
        bake(scene, &pose, &BakeOptions::default())
    }

    /// Bakes the authored transforms and morph weights, using this evaluator's constraints.
    /// See [`Self::bake_pose`] for the geometry rules.
    pub fn bake_rest(&self, scene: &Scene) -> Result<Scene, EvalError> {
        scene.validate()?;
        let mut pose = ScenePose::default();
        self.evaluate_rest(scene, &mut pose)?;
        bake(scene, &pose, &BakeOptions::default())
    }
}

fn bake(scene: &Scene, pose: &ScenePose, options: &BakeOptions<'_>) -> Result<Scene, EvalError> {
    let mut output = StaticScene::new(scene, options)?;
    let mut referenced = Vec::new();
    referenced.try_reserve_exact(scene.meshes.len())?;
    referenced.resize(scene.meshes.len(), false);
    for node in &scene.nodes {
        options.check()?;
        for &id in &node.mesh_instances {
            options.check()?;
            let instance = &scene[id];
            let source = &scene[instance.mesh];
            referenced[instance.mesh.index()] = true;
            let mut bound = 0;
            if instance.skin.is_some()
                && instance
                    .instance_transforms
                    .as_ref()
                    .is_none_or(|list| !list.is_empty())
            {
                for primitive in &source.primitives {
                    options.check()?;
                    bound += usize::from(primitive.influences.is_some());
                }
            }
            if bound == 0 || bound < source.primitives.len() {
                let weights = pose
                    .morph_weights(id)
                    .ok_or(EvalError::InvalidData("missing sampled morph weights"))?;
                let mesh = options.at(
                    output.local_mesh(source, instance.mesh, weights, bound != 0),
                    format_args!("mesh instance {id}"),
                )?;
                let mut local = MeshInstance::new(mesh, instance.node);
                local
                    .instance_transforms
                    .clone_from(&instance.instance_transforms);
                local.metadata.clone_from(&instance.metadata);
                output.attach(local)?;
            }
            if bound != 0 {
                output.skin_placements(scene, pose, id, bound)?;
            }
        }
    }

    // Replaced source meshes must not become extra unattached draws.
    for (id, mesh) in scene.meshes_iter() {
        options.check()?;
        if !referenced[id.index()] {
            options.at(
                output.local_mesh(mesh, id, &mesh.default_morph_weights, false),
                format_args!("unattached mesh {id}"),
            )?;
        }
    }
    output.finish(scene, pose.locals())
}

// The flag selects unbound primitives in a draw that mixes rigid and skinned primitives.
type MeshKey = (MeshId, bool, Vec<u32>);

struct StaticScene<'a> {
    options: &'a BakeOptions<'a>,
    meshes: Vec<LogicalMesh>,
    variants: HashMap<MeshKey, MeshId>,
    instances: Vec<MeshInstance>,
    attachments: Vec<Vec<MeshInstanceId>>,
    world_root: Option<NodeId>,
    budget: MeshBudget,
    evaluated: EvaluatedPrimitive,
    unified: bool,
}

impl<'a> StaticScene<'a> {
    fn new(scene: &Scene, options: &'a BakeOptions<'a>) -> Result<Self, EvalError> {
        let mut attachments = Vec::new();
        attachments.try_reserve_exact(scene.nodes.len())?;
        attachments.resize_with(scene.nodes.len(), Vec::new);
        Ok(Self {
            options,
            meshes: Vec::new(),
            variants: HashMap::new(),
            instances: Vec::new(),
            attachments,
            world_root: None,
            budget: MeshBudget::default(),
            evaluated: EvaluatedPrimitive::default(),
            unified: false,
        })
    }

    fn local_mesh(
        &mut self,
        source: &LogicalMesh,
        id: MeshId,
        weights: &[f32],
        omit_bound: bool,
    ) -> Result<MeshId, EvalError> {
        let options = self.options;
        let cancellation = options.cancellation.as_ref();
        let mut active = false;
        for chunk in weights.chunks(4096) {
            options.check()?;
            if chunk.iter().any(|&weight| weight != 0.0) {
                active = true;
                break;
            }
        }
        let mut bits = Vec::new();
        if active {
            bits.try_reserve_exact(weights.len())?;
            for (index, &weight) in weights.iter().enumerate() {
                checkpoint(cancellation, index)?;
                bits.push(if weight == 0.0 { 0 } else { weight.to_bits() });
            }
        }
        let key = (id, omit_bound, bits);
        if let Some(&mesh) = self.variants.get(&key) {
            return Ok(mesh);
        }

        self.budget.charge_mesh(options)?;
        let mut mesh = mesh_shell(source);
        if !active && !omit_bound {
            mesh.source_index = source.source_index;
        }
        for (index, primitive) in source.primitives.iter().enumerate() {
            options.check()?;
            if omit_bound && primitive.influences.is_some() {
                continue;
            }
            let channels = if active {
                morph_channels(primitive, weights, cancellation)?
            } else {
                (false, false)
            };
            let location = format_args!("morph primitive {index}");
            let unified = if channels.1 && needs_vertex_frames(primitive) {
                self.unified = true;
                Some(options.at(self.budget.unify(primitive, options), location)?)
            } else {
                self.budget.charge_primitive(primitive, options)?;
                None
            };
            let primitive = unified.as_ref().unwrap_or(primitive);
            if channels.0 || channels.1 {
                let morphs = Morphs::new(primitive, &source.morph_targets, weights, cancellation)?;
                options.at(
                    deform(
                        primitive,
                        PlacedPrimitive::identity(cancellation),
                        morphs,
                        channels.1,
                        &mut self.evaluated,
                    ),
                    location,
                )?;
            }
            mesh.primitives.try_reserve(1)?;
            mesh.primitives.push(options.at(
                materialize(primitive, &mut self.evaluated, channels, cancellation),
                location,
            )?);
        }
        let mesh = self.push_mesh(mesh)?;
        self.variants.try_reserve(1)?;
        self.variants.insert(key, mesh);
        Ok(mesh)
    }

    fn skin_placements(
        &mut self,
        scene: &Scene,
        pose: &ScenePose,
        id: MeshInstanceId,
        bound: usize,
    ) -> Result<(), EvalError> {
        let instance = &scene[id];
        let source = &scene[instance.mesh];
        let options = self.options;
        let cancellation = options.cancellation.as_ref();
        // World-space skin vertices need a neutral host to preserve winding.
        let owner = if pose.worlds()[instance.node] == Mat4::IDENTITY {
            instance.node
        } else if let Some(root) = self.world_root {
            root
        } else {
            let root = NodeId::try_from(scene.nodes.len())
                .map_err(|_| EvalError::LimitExceeded("baked nodes"))?;
            self.attachments.try_reserve(1)?;
            self.attachments.push(Vec::new());
            self.world_root = Some(root);
            root
        };
        let locals = instance.instance_transforms.as_deref();
        let placements = locals
            .into_iter()
            .flatten()
            .copied()
            .map(Some)
            .chain(locals.is_none().then_some(None));
        let (mut duplicates, mut prepared) = (HashMap::new(), HashMap::new());
        let mut sampled_instance = None;
        for (placement, local) in placements.enumerate() {
            options.check()?;
            let key = local.map(|local| local.to_matrix().columns.map(|col| col.map(f32::to_bits)));
            let mesh = if let Some(mesh) = key.and_then(|key| duplicates.get(&key).copied()) {
                mesh
            } else {
                self.budget.charge_mesh(options)?;
                if placement == 0 {
                    prepared = options.at(
                        self.prepare_skin(source),
                        format_args!("mesh instance {id}, placement {placement}"),
                    )?;
                    self.unified |= !prepared.is_empty();
                }
                let mut mesh = mesh_shell(source);
                mesh.primitives.try_reserve_exact(bound)?;
                for (index, primitive) in source.primitives.iter().enumerate() {
                    options.check()?;
                    if primitive.influences.is_none() {
                        continue;
                    }
                    let primitive = prepared.get(&index).unwrap_or(primitive);
                    let result = (|| {
                        self.budget.charge_primitive(primitive, options)?;
                        if sampled_instance.is_none() {
                            sampled_instance =
                                Some(InstancePose::new(scene, pose, id, instance, cancellation)?);
                        }
                        let sampled = sampled_instance.as_ref().expect("prepared skin pose");
                        deform(
                            primitive,
                            sampled.place(primitive, local)?,
                            sampled.morphs(primitive)?,
                            true,
                            &mut self.evaluated,
                        )?;
                        materialize(primitive, &mut self.evaluated, (true, true), cancellation)
                    })();
                    mesh.primitives.push(options.at(
                        result,
                        format_args!(
                            "mesh instance {id}, placement {placement}, primitive {index}"
                        ),
                    )?);
                }
                let mesh = self.push_mesh(mesh)?;
                if let Some(key) = key {
                    duplicates.try_reserve(1)?;
                    duplicates.insert(key, mesh);
                }
                mesh
            };
            let mut baked = MeshInstance::new(mesh, owner);
            baked.metadata.clone_from(&instance.metadata);
            self.attach(baked)?;
        }
        Ok(())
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

    fn push_mesh(&mut self, mesh: LogicalMesh) -> Result<MeshId, EvalError> {
        let id = MeshId::try_from(self.meshes.len())
            .map_err(|_| EvalError::LimitExceeded("baked meshes"))?;
        self.meshes.try_reserve(1)?;
        self.meshes.push(mesh);
        Ok(id)
    }

    fn attach(&mut self, instance: MeshInstance) -> Result<(), EvalError> {
        let id = MeshInstanceId::try_from(self.instances.len())
            .map_err(|_| EvalError::LimitExceeded("baked mesh instances"))?;
        let attachments = &mut self.attachments[instance.node.index()];
        attachments.try_reserve(1)?;
        self.instances.try_reserve(1)?;
        attachments.push(id);
        self.instances.push(instance);
        Ok(())
    }

    fn finish(self, scene: &Scene, locals: &[AuthoredTransform]) -> Result<Scene, EvalError> {
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(self.attachments.len())?;
        for (index, instances) in self.attachments.into_iter().enumerate() {
            self.options.check()?;
            let mut node = scene.nodes.get(index).cloned().unwrap_or_default();
            if let Some(&local) = locals.get(index) {
                node.transform = local;
            }
            node.mesh_instances = instances;
            nodes.push(node);
        }
        let mut roots = scene.roots.clone();
        if let Some(root) = self.world_root {
            roots.try_reserve(1)?;
            roots.push(root);
        }
        let mut vrm = scene.vrm.clone();
        if let Some(vrm) = &mut vrm {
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
                    self.options.check()?;
                    expression.morph_target_binds.clear();
                }
            }
        }
        self.options.check()?;
        let output = Scene {
            name: scene.name.clone(),
            space: scene.space,
            roots,
            nodes,
            meshes: self.meshes,
            mesh_instances: self.instances,
            materials: scene.materials.clone(),
            material_variants: scene.material_variants.clone(),
            images: scene.images.clone(),
            samplers: scene.samplers.clone(),
            textures: scene.textures.clone(),
            cameras: scene.cameras.clone(),
            lights: scene.lights.clone(),
            metadata: scene.metadata.clone(),
            vrm,
            ..Scene::default()
        };
        let valid = if self.unified {
            output.validate()
        } else {
            Ok(())
        };
        self.options.check()?;
        valid?;
        Ok(output)
    }
}

fn mesh_shell(source: &LogicalMesh) -> LogicalMesh {
    let mut mesh = LogicalMesh::default();
    mesh.name.clone_from(&source.name);
    mesh.metadata.clone_from(&source.metadata);
    mesh
}

fn needs_vertex_frames(primitive: &Primitive) -> bool {
    primitive
        .normals
        .as_ref()
        .is_some_and(|attr| attr.domain != AttributeDomain::Vertex)
        || primitive
            .tangents
            .as_ref()
            .is_some_and(|attr| attr.domain != AttributeDomain::Vertex)
}

fn morph_channels(
    primitive: &Primitive,
    weights: &[f32],
    cancellation: Option<&CancellationToken>,
) -> Result<(bool, bool), EvalError> {
    let (mut positions, mut directions) = (false, false);
    for (index, (delta, &weight)) in primitive.morph_deltas.iter().zip(weights).enumerate() {
        checkpoint(cancellation, index)?;
        if weight != 0.0 {
            positions |= delta.positions.is_some();
            directions |= delta.normals.is_some() || delta.tangents.is_some();
        }
    }
    Ok((positions, directions))
}

fn materialize(
    source: &Primitive,
    evaluated: &mut EvaluatedPrimitive,
    (positions, directions): (bool, bool),
    cancellation: Option<&CancellationToken>,
) -> Result<Primitive, EvalError> {
    check_cancelled(cancellation)?;
    let mut primitive = Primitive::new(source.topology, Default::default());
    if positions {
        let mut bounds = None;
        for chunk in evaluated.positions.chunks(4096) {
            check_cancelled(cancellation)?;
            let chunk = Aabb::from_points(chunk.iter().copied().map(Vec3::from))
                .ok_or(EvalError::NonFinite("bounds position"))?;
            bounds = Some(bounds.map_or(chunk, |bounds: Aabb| bounds.union(chunk)));
        }
        primitive.bounds = bounds;
        primitive.positions = mem::take(&mut evaluated.positions).into();
    } else {
        primitive.bounds = source.bounds;
        primitive.positions = source.positions.clone();
    }
    if directions {
        if source.bitangents.is_some() {
            return Err(EvalError::Unsupported(
                "cannot bake explicit bitangents; use a signed vertex tangent basis",
            ));
        }
        if let Some(values) = evaluated.take_normals() {
            check_frames(
                &values,
                cancellation,
                "the sampled pose collapses a normal; choose another frame",
            )?;
            primitive.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, values));
        }
        if let Some(source) = &source.tangents {
            let values = evaluated.take_tangents().ok_or(EvalError::Unsupported(
                "cannot bake tangents without vertex normals and a signed vertex tangent basis",
            ))?;
            check_frames(
                &values,
                cancellation,
                "the sampled pose collapses a tangent; choose another frame",
            )?;
            primitive.tangents = Some(TangentAttribute::new(
                AttributeDomain::Vertex,
                values,
                source.basis,
            ));
        }
    } else {
        primitive.normals = source.normals.clone();
        primitive.tangents = source.tangents.clone();
        primitive.bitangents = source.bitangents.clone();
    }
    primitive.material = source.material;
    primitive.material_variants = source.material_variants.clone();
    primitive.indices = source.indices.clone();
    primitive.polygon_face_sizes = source.polygon_face_sizes.clone();
    primitive.texcoords = source.texcoords.clone();
    primitive.colors = source.colors.clone();
    primitive.smoothing_groups = source.smoothing_groups.clone();
    primitive.custom_attributes = source.custom_attributes.clone();
    primitive.metadata = source.metadata.clone();
    check_cancelled(cancellation)?;
    Ok(primitive)
}

fn check_frames<const N: usize>(
    values: &[[f32; N]],
    cancellation: Option<&CancellationToken>,
    error: &'static str,
) -> Result<(), EvalError> {
    for chunk in values.chunks(4096) {
        check_cancelled(cancellation)?;
        if chunk.contains(&[0.0; N]) {
            return Err(EvalError::InvalidData(error));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct MeshBudget {
    meshes: usize,
    vertices: usize,
    indices: usize,
}

impl MeshBudget {
    fn charge_mesh(&mut self, options: &BakeOptions<'_>) -> Result<(), EvalError> {
        options.charge(&mut self.meshes, 1, options.max_meshes, "baked meshes")
    }

    fn charge_primitive(
        &mut self,
        primitive: &Primitive,
        options: &BakeOptions<'_>,
    ) -> Result<(), EvalError> {
        let vertices = primitive.positions.len();
        let indices = primitive.indices.as_ref().map_or(0, Vec::len);
        options.charge(
            &mut self.vertices,
            vertices,
            options.max_vertices,
            "baked vertices",
        )?;
        options.charge(
            &mut self.indices,
            indices,
            options.max_indices,
            "baked indices",
        )
    }

    fn unify(
        &mut self,
        source: &Primitive,
        options: &BakeOptions<'_>,
    ) -> Result<Primitive, EvalError> {
        const NON_VERTEX_FRAMES: EvalError = EvalError::Unsupported(
            "baking deformed normals and tangents requires vertex-domain attributes",
        );
        let unify = options.unify.ok_or(NON_VERTEX_FRAMES)?;
        let primitive = unify(
            source,
            options.max_vertices - self.vertices,
            options.max_indices - self.indices,
        );
        options.check()?;
        let primitive = primitive?;
        if needs_vertex_frames(&primitive) {
            return Err(NON_VERTEX_FRAMES);
        }
        self.charge_primitive(&primitive, options)?;
        Ok(primitive)
    }
}
