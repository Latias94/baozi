mod instance;
mod primitive;

use std::{collections::HashMap, fmt, ops::Range};

use baozi_core::{
    AnimationClipId, CancellationToken, LogicalMesh, MeshId, MeshInstance, MeshInstanceId, NodeId,
    Primitive, Scene,
};

use self::primitive::{MeshBudget, materialize, mesh_shell, morph_channels, needs_vertex_frames};
use crate::{
    EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, check_cancelled, checkpoint,
    deform::{Morphs, PlacedPrimitive, deform},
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
    /// Shared flag checked during validation, sampling, and materialization.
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

    fn validate_scene(&self, scene: &Scene) -> Result<(), EvalError> {
        if let Some(token) = &self.cancellation {
            scene.validate_with_cancellation(token)?;
        } else {
            scene.validate()?;
        }
        Ok(())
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
    /// transforms and local visibility, including any constraints already evaluated. Rigid and
    /// morph-only draws keep their authored placements. Skinning uses world-space geometry and adds
    /// identity hosts as needed. Relocated draws keep their sampled effective visibility.
    /// Mixed rigid and skinned draws are emitted in placement order and split into contiguous
    /// runs of primitives. Deformed positions are stored as `f32`.
    ///
    /// The output removes clips, skins, morph targets, VRM node constraints and expression
    /// morph bindings. glTF pointers other than node visibility remain at their authored values.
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
        options.validate_scene(scene)?;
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
        self.sample_and_bake(scene, clip, time_seconds, &BakeOptions::default())
    }

    /// Samples and bakes one clip with limits, cancellation, and optional vertex unification.
    /// Uses the same sampling rules as [`Self::evaluate_clip`] and geometry rules as
    /// [`Self::bake_pose_with`]. An error or cancellation leaves the source scene intact.
    pub fn bake_clip_with(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f32,
        options: &BakeOptions<'_>,
    ) -> Result<Scene, EvalError> {
        self.sample_and_bake(scene, clip, f64::from(time_seconds), options)
    }

    fn sample_and_bake(
        &self,
        scene: &Scene,
        clip: AnimationClipId,
        time_seconds: f64,
        options: &BakeOptions<'_>,
    ) -> Result<Scene, EvalError> {
        options.validate_scene(scene)?;
        let mut pose = ScenePose::default();
        self.evaluate_clip_with_cancellation(
            scene,
            clip,
            time_seconds,
            &mut pose,
            options.cancellation.as_ref(),
        )?;
        bake(scene, &pose, options)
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
    for (id, instance) in scene.mesh_instances_iter() {
        options.check()?;
        referenced[instance.mesh.index()] = true;
        output.bake_instance(scene, pose, id)?;
    }

    // Replaced source meshes must not become extra unattached draws.
    for (id, mesh) in scene.meshes_iter() {
        options.check()?;
        if !referenced[id.index()] {
            options.at(
                output.local_mesh(
                    mesh,
                    id,
                    &mesh.default_morph_weights,
                    0..mesh.primitives.len(),
                ),
                format_args!("unattached mesh {id}"),
            )?;
        }
    }
    output.finish(scene, pose)
}

type MeshKey = (MeshId, Range<usize>, Vec<u32>);

struct StaticScene<'a> {
    options: &'a BakeOptions<'a>,
    meshes: Vec<LogicalMesh>,
    variants: HashMap<MeshKey, MeshId>,
    instances: Vec<MeshInstance>,
    attachments: Vec<Vec<MeshInstanceId>>,
    world_roots: [Option<NodeId>; 2],
    effective_visibility: Option<Vec<bool>>,
    annotated_hosts: HashMap<NodeId, NodeId>,
    extra_roots: Vec<(NodeId, bool)>,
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
            world_roots: [None; 2],
            effective_visibility: None,
            annotated_hosts: HashMap::new(),
            extra_roots: Vec::new(),
            budget: MeshBudget::default(),
            evaluated: EvaluatedPrimitive::default(),
            unified: false,
        })
    }

    fn alloc_world_host(&mut self, visible: bool) -> Result<NodeId, EvalError> {
        let root = NodeId::try_from(self.attachments.len())
            .map_err(|_| EvalError::LimitExceeded("baked nodes"))?;
        self.attachments.try_reserve(1)?;
        self.extra_roots.try_reserve(1)?;
        self.attachments.push(Vec::new());
        self.extra_roots.push((root, visible));
        Ok(root)
    }

    fn local_mesh(
        &mut self,
        source: &LogicalMesh,
        id: MeshId,
        weights: &[f32],
        range: Range<usize>,
    ) -> Result<MeshId, EvalError> {
        if weights.len() != source.morph_targets.len() {
            return Err(EvalError::InvalidData(
                "pose morph weight count does not match the mesh",
            ));
        }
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
        let key = (id, range.clone(), bits);
        if let Some(&mesh) = self.variants.get(&key) {
            return Ok(mesh);
        }

        self.budget.charge_mesh(options)?;
        let mut mesh = mesh_shell(source);
        if !active && range.len() == source.primitives.len() {
            mesh.source_index = source.source_index;
        }
        mesh.primitives.try_reserve_exact(range.len())?;
        for index in range {
            options.check()?;
            let primitive = &source.primitives[index];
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
                        channels,
                        &mut self.evaluated,
                    ),
                    location,
                )?;
            }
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

    fn finish(self, scene: &Scene, pose: &ScenePose) -> Result<Scene, EvalError> {
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(self.attachments.len())?;
        for (index, instances) in self.attachments.into_iter().enumerate() {
            self.options.check()?;
            let mut node = scene.nodes.get(index).cloned().unwrap_or_default();
            if let Some(&local) = pose.locals().get(index) {
                if let Some(exact) = pose.exact_local(index, &node) {
                    node.set_transform_f64(exact);
                } else {
                    node.transform = local;
                    node.transform_f64 = None;
                }
                node.visible = pose.local_visibility()[index];
            }
            node.mesh_instances = instances;
            nodes.push(node);
        }
        let mut roots = scene.roots.clone();
        roots.try_reserve(self.extra_roots.len())?;
        for (root, visible) in self.extra_roots {
            self.options.check()?;
            nodes[root.index()].visible = visible;
            roots.push(root);
        }
        let mut vrm = scene.vrm.clone();
        if let Some(vrm) = &mut vrm {
            vrm.node_constraints.clear();
            if let Some(avatar) = vrm.avatar.as_mut() {
                if let Some(expressions) = avatar.expressions.as_mut() {
                    for expression in expressions
                        .preset
                        .values_mut()
                        .chain(expressions.custom.values_mut())
                    {
                        self.options.check()?;
                        expression.morph_target_binds.clear();
                    }
                }
                if !self.annotated_hosts.is_empty()
                    && let Some(first_person) = avatar.first_person.as_mut()
                {
                    let mut extra = Vec::new();
                    for annotation in &mut first_person.mesh_annotations {
                        self.options.check()?;
                        if let Some(&host) = self.annotated_hosts.get(&annotation.node) {
                            if nodes[annotation.node.index()].mesh_instances.is_empty() {
                                annotation.node = host;
                            } else {
                                let mut duplicate = annotation.clone();
                                duplicate.node = host;
                                extra.try_reserve(1)?;
                                extra.push(duplicate);
                            }
                        }
                    }
                    if !extra.is_empty() {
                        first_person.mesh_annotations.try_reserve(extra.len())?;
                        first_person.mesh_annotations.extend(extra);
                    }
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
            collision_filter_pairs: scene.collision_filter_pairs.clone(),
            ..Scene::default()
        };
        if self.unified {
            self.options.validate_scene(&output)?;
        }
        self.options.check()?;
        Ok(output)
    }
}
