use baozi_core::{
    AuthoredTransform, Mat4, Material, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Quat,
    Scene, SceneFitError, WorldTransforms,
};

pub use baozi_core::NormalizeAnchor;

use super::pretransform::{
    BakedMeshes, deformable_meshes, mesh_local_material_lengths, preserves_lengths, protected_nodes,
};
use super::space::scale_optics;
use super::topology::checkpoint;
use super::vertex_map::{filled, reserved};
use crate::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};

/// How to apply a scene fit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum NormalizeMode {
    /// Add one TRS root above the existing hierarchy and any unplaced meshes.
    #[default]
    RootTransform,
    /// Flatten static placements into geometry at identity, sharing identical baked meshes.
    /// Expanded placements keep their order and may shift later mesh instance IDs.
    /// Rejects scenes with animation clips or skins. Morphed meshes, hidden or protected subtrees,
    /// and placements with material lengths affected by scale or shear stay under the fitted
    /// hierarchy. Explicit collision owners remain separate from other mesh attachments.
    BakeGeometry,
}

/// Repositions authored base-pose geometry and optionally fits its longest side.
///
/// Add with [`crate::Pipeline::with_normalization`] to run after coordinate conversion.
/// Both modes divide any declared meters per scene unit by the fit scale to preserve
/// physical dimensions. Authored camera, light, and world-space material volume attenuation
/// lengths scale with the geometry. Animation channels (including glTF pointer values) and
/// `Scene::vrm` spring physics parameters retain their authored space values.
/// Empty scenes are left unchanged, and coincident points use unit scale.
/// Invalid fits, cancellation, or bake errors leave the scene unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NormalizeScene {
    anchor: NormalizeAnchor,
    target_extent: Option<f32>,
    mode: NormalizeMode,
}

impl NormalizeScene {
    /// Fits using the given anchor without resizing or baking geometry.
    pub const fn new(anchor: NormalizeAnchor) -> Self {
        Self {
            anchor,
            target_extent: None,
            mode: NormalizeMode::RootTransform,
        }
    }

    /// Centers the scene on the origin without resizing.
    pub const fn center() -> Self {
        Self::new(NormalizeAnchor::Center)
    }

    /// Centers the scene across the ground plane and places its lowest side on it.
    pub const fn ground() -> Self {
        Self::new(NormalizeAnchor::GroundOnUpAxis)
    }

    /// Centers the scene and scales its longest side to one scene unit.
    pub const fn unit_box() -> Self {
        Self::center().with_target_extent(1.0)
    }

    /// Sets the longest side in normalized coordinates. The extent must be finite and positive.
    pub const fn with_target_extent(mut self, extent: f32) -> Self {
        self.target_extent = Some(extent);
        self
    }

    /// Selects how the fit is applied.
    pub const fn with_mode(mut self, mode: NormalizeMode) -> Self {
        self.mode = mode;
        self
    }
}

impl PostProcessPass for NormalizeScene {
    fn name(&self) -> &'static str {
        "normalize_scene"
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        if self
            .target_extent
            .is_some_and(|extent| !extent.is_finite() || extent <= 0.0)
        {
            return Err(fit_error(SceneFitError::InvalidTargetExtent));
        }
        if self.mode == NormalizeMode::BakeGeometry
            && (!scene.animations.is_empty() || !scene.skins.is_empty())
        {
            return Err(PostProcessError::invalid(
                "cannot bake normalization into an animated or skinned scene",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        if self.anchor == NormalizeAnchor::None && self.target_extent.is_none() {
            return Ok(());
        }
        let Some((fit, worlds)) = scene
            .try_fit_transform_with_worlds(self.anchor, self.target_extent, ctx.cancellation())
            .map_err(fit_error)?
        else {
            return Ok(());
        };

        let scale = fit.columns[0][0];
        let unplaced = unplaced_meshes(scene, ctx)?;
        if self.mode == NormalizeMode::RootTransform && fit == Mat4::IDENTITY && unplaced.is_empty()
        {
            return Ok(());
        }
        let unit = scene
            .space
            .unit_scale_to_meters
            .map(|unit| unit / f64::from(scale));
        if unit.is_some_and(|unit| !unit.is_finite() || unit <= 0.0) {
            return Err(PostProcessError::invalid(
                "normalized scene unit scale cannot be represented",
            ));
        }
        let optics = if scale != 1.0 {
            let mut cameras = reserved(scene.cameras.len())?;
            for camera in &scene.cameras {
                ctx.check_cancelled()?;
                cameras.push(camera.clone());
            }
            let mut lights = reserved(scene.lights.len())?;
            for light in &scene.lights {
                ctx.check_cancelled()?;
                lights.push(light.clone());
            }
            let mut materials = reserved(scene.materials.len())?;
            for material in &scene.materials {
                ctx.check_cancelled()?;
                materials.push(material.clone());
            }
            scale_optics(f64::from(scale), &mut cameras, &mut lights, ctx)?;
            scale_material_world_lengths(f64::from(scale), &mut materials, ctx)?;
            let vrm = if let Some(vrm) = scene.vrm.as_deref() {
                let mut cloned = vrm.clone();
                scale_vrm_world_lengths(f64::from(scale), &mut cloned, ctx)?;
                Some(Box::new(cloned))
            } else {
                None
            };
            Some((cameras, lights, materials, vrm))
        } else {
            None
        };
        let mut root = Node::new();
        let [x, y, z, _] = fit.columns[3];
        root.transform = AuthoredTransform::Trs {
            translation: [x, y, z].into(),
            rotation: Quat::IDENTITY,
            scale: [scale; 3].into(),
        };
        match self.mode {
            NormalizeMode::RootTransform => root_transform(scene, root, unplaced, ctx)?,
            NormalizeMode::BakeGeometry => {
                bake_geometry(scene, root, fit, &worlds, unplaced, ctx)?;
            }
        }
        scene.space.unit_scale_to_meters = unit;
        if let Some((cameras, lights, materials, vrm)) = optics {
            scene.cameras = cameras;
            scene.lights = lights;
            scene.materials = materials;
            if let Some(vrm) = vrm {
                scene.vrm = Some(vrm);
            }
        }
        Ok(())
    }
}

fn scale_material_world_lengths(
    scale: f64,
    materials: &mut [Material],
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    for material in materials {
        ctx.check_cancelled()?;
        if let Some(volume) = &mut material.volume
            && let Some(distance) = volume.attenuation_distance
        {
            let scaled = (f64::from(distance) * scale) as f32;
            if !scaled.is_finite() || scaled <= 0.0 {
                return Err(PostProcessError::invalid(
                    "invalid material volume attenuation distance after normalization",
                ));
            }
            volume.attenuation_distance = Some(scaled);
        }
        if let Some(toon) = &mut material.toon
            && toon.outline_width_mode == baozi_core::ToonOutlineWidthMode::WorldCoordinates
        {
            let scaled = (f64::from(toon.outline_width) * scale) as f32;
            if !scaled.is_finite() || scaled < 0.0 {
                return Err(PostProcessError::invalid(
                    "invalid toon outline width after normalization",
                ));
            }
            toon.outline_width = scaled;
        }
    }
    Ok(())
}

fn scale_vrm_world_lengths(
    scale: f64,
    vrm: &mut baozi_core::vrm::VrmData,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    // Node-local VRM colliders and look-at offsets inherit the fitted root transform scale
    // through their owning nodes, whereas SpringBone joint radii, stiffness, and gravity_power
    // are expressed directly in world scene length units.
    if let Some(spring_bone) = &mut vrm.spring_bone {
        for spring in &mut spring_bone.springs {
            ctx.check_cancelled()?;
            for joint in &mut spring.joints {
                for field in [
                    &mut joint.hit_radius,
                    &mut joint.stiffness,
                    &mut joint.gravity_power,
                ] {
                    let scaled = (f64::from(*field) * scale) as f32;
                    if !scaled.is_finite() || scaled < 0.0 {
                        return Err(PostProcessError::invalid(
                            "invalid VRM spring parameter after normalization",
                        ));
                    }
                    *field = scaled;
                }
            }
        }
    }
    Ok(())
}

fn fit_error(error: SceneFitError) -> PostProcessError {
    match error {
        SceneFitError::Cancelled => PostProcessErrorKind::Cancelled.into(),
        SceneFitError::Allocation(error) => error.into(),
        error => PostProcessError::invalid(error.to_string()),
    }
}

fn unplaced_meshes(scene: &Scene, ctx: &PassContext<'_>) -> Result<Vec<MeshId>, PostProcessError> {
    let mut referenced = filled(scene.meshes.len(), false)?;
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        referenced[instance.mesh.index()] = true;
    }
    let mut unplaced = Vec::new();
    for (index, referenced) in referenced.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if !referenced {
            unplaced.try_reserve(1)?;
            unplaced.push(arena_id(index)?);
        }
    }
    Ok(unplaced)
}

fn root_transform(
    scene: &mut Scene,
    mut root: Node,
    unplaced: Vec<MeshId>,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let root_id = arena_id(scene.nodes.len())?;
    let mut roots = reserved(1)?;
    roots.push(root_id);
    root.mesh_instances = reserved(unplaced.len())?;
    let mut additions = reserved(unplaced.len())?;
    for (index, mesh) in unplaced.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        root.mesh_instances.push(next_instance_id(scene, index)?);
        additions.push(MeshInstance::new(mesh, root_id));
    }
    scene.nodes.try_reserve_exact(1)?;
    scene.mesh_instances.try_reserve_exact(additions.len())?;
    ctx.check_cancelled()?;

    wrap_roots(scene, root, roots);
    scene.mesh_instances.extend(additions);
    Ok(())
}

fn wrap_roots(scene: &mut Scene, mut root: Node, roots: Vec<NodeId>) {
    let id = roots[0];
    root.children = std::mem::replace(&mut scene.roots, roots);
    for &child in &root.children {
        scene[child].parent = Some(id);
    }
    scene.nodes.push(root);
}

fn arena_id<Id: TryFrom<usize>>(index: usize) -> Result<Id, PostProcessError> {
    Id::try_from(index).map_err(|_| PostProcessError::invalid("scene arena exceeds u32 indices"))
}

fn next_instance_id(scene: &Scene, offset: usize) -> Result<MeshInstanceId, PostProcessError> {
    scene.mesh_instances.len().checked_add(offset).map_or_else(
        || {
            Err(PostProcessError::invalid(
                "mesh instance arena size overflows",
            ))
        },
        arena_id,
    )
}

struct BakeEdits {
    meshes: BakedMeshes,
    instances: Vec<InstanceEdit>,
    additions: Vec<AddedInstance>,
}

struct AddedInstance {
    mesh: MeshId,
    node: NodeId,
    source_instance: Option<usize>,
    collision_role: baozi_core::GeometryRoleFlags,
}

enum InstanceEdit {
    Original(Option<usize>),
    Added(Option<usize>),
}

fn bake_geometry(
    scene: &mut Scene,
    root: Node,
    fit: Mat4,
    worlds: &WorldTransforms,
    unplaced: Vec<MeshId>,
    ctx: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    // A sole mesh instance can have all its placements baked together without mixing owners.
    let preserve_collision_owners = scene.mesh_instances.len() > 1 || !unplaced.is_empty();
    let Some(protected) = protected_nodes(scene, preserve_collision_owners, ctx)? else {
        return Err(PostProcessError::invalid(
            "cannot bake normalization into an animated scene",
        ));
    };
    let deformable = deformable_meshes(scene, ctx)?;
    let material_lengths = mesh_local_material_lengths(scene, ctx)?;
    let root_id = arena_id(scene.nodes.len())?;
    let mut edits = BakeEdits {
        meshes: BakedMeshes::new(scene.meshes.len())?,
        instances: reserved(scene.mesh_instances.len())?,
        additions: reserved(unplaced.len())?,
    };
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if instance.skin.is_some() {
            return Err(PostProcessError::invalid(
                "cannot bake normalization into a skinned scene",
            ));
        }
        let world = worlds[instance.node];
        let locals = instance.instance_transforms.as_deref();
        let placements = || {
            locals
                .into_iter()
                .flatten()
                .map(|local| world * local.to_matrix())
                .chain(locals.is_none().then_some(world))
        };
        edits.instances.try_reserve(1)?;
        if protected[instance.node.index()]
            || deformable[instance.mesh.index()]
            || instance.morph_weights.is_some()
            || locals.is_some_and(<[_]>::is_empty)
            || material_lengths[instance.mesh.index()]
                && !placements_preserve_lengths(placements(), ctx)?
        {
            edits.meshes.retain(instance.mesh);
            edits.instances.push(InstanceEdit::Original(None));
            continue;
        }
        for (placement, world) in placements().enumerate() {
            checkpoint(Some(ctx), placement)?;
            let variant = edits.stage_mesh(instance.mesh, world, ctx)?;
            if placement == 0 {
                edits.instances.push(InstanceEdit::Original(Some(variant)));
            } else {
                edits.add_instance(
                    AddedInstance {
                        mesh: instance.mesh,
                        node: root_id,
                        source_instance: Some(index),
                        collision_role: instance.collision_role,
                    },
                    Some(variant),
                )?;
            }
        }
    }
    let fit_preserves_lengths = preserves_lengths(fit);
    for (index, mesh) in unplaced.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let variant = if deformable[mesh.index()]
            || material_lengths[mesh.index()] && !fit_preserves_lengths
        {
            None
        } else {
            Some(edits.stage_mesh(mesh, fit, ctx)?)
        };
        edits.add_instance(
            AddedInstance {
                mesh,
                node: root_id,
                source_instance: None,
                collision_role: baozi_core::GeometryRoleFlags::VISUAL,
            },
            variant,
        )?;
    }
    edits.commit(scene, root, root_id, ctx)
}

fn placements_preserve_lengths(
    placements: impl Iterator<Item = Mat4>,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    for (index, world) in placements.enumerate() {
        checkpoint(Some(ctx), index)?;
        if !preserves_lengths(world) {
            return Ok(false);
        }
    }
    Ok(true)
}

impl BakeEdits {
    fn add_instance(
        &mut self,
        instance: AddedInstance,
        variant: Option<usize>,
    ) -> Result<(), PostProcessError> {
        self.instances.try_reserve(1)?;
        self.additions.try_reserve(1)?;
        self.instances.push(InstanceEdit::Added(variant));
        self.additions.push(instance);
        Ok(())
    }

    fn stage_mesh(
        &mut self,
        mesh: MeshId,
        world: Mat4,
        ctx: &PassContext<'_>,
    ) -> Result<usize, PostProcessError> {
        self.meshes.stage(mesh, world, true, ctx)?.ok_or_else(|| {
            PostProcessError::invalid("normalized mesh transform is not finite and affine")
        })
    }

    fn commit(
        self,
        scene: &mut Scene,
        mut root: Node,
        root_id: NodeId,
        ctx: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut extra_memory = 0_usize;
        if ctx.budget().max_memory_bytes != usize::MAX {
            let mut cached_meta: Vec<Option<usize>> = vec![None; scene.mesh_instances.len()];
            for (index, addition) in self.additions.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                extra_memory = extra_memory
                    .checked_add(size_of::<MeshInstance>())
                    .ok_or_else(|| {
                        crate::PostProcessErrorKind::LimitExceeded(
                            "mesh baking memory budget exceeded".into(),
                        )
                    })?;
                if let Some(src) = addition.source_instance {
                    let meta_bytes = match cached_meta[src] {
                        Some(bytes) => bytes,
                        None => {
                            let bytes = super::clone_bytes::metadata(
                                &scene.mesh_instances[src].metadata,
                                &|| ctx.check_cancelled(),
                            )?;
                            cached_meta[src] = Some(bytes);
                            bytes
                        }
                    };
                    extra_memory = extra_memory.checked_add(meta_bytes).ok_or_else(|| {
                        crate::PostProcessErrorKind::LimitExceeded(
                            "mesh baking memory budget exceeded".into(),
                        )
                    })?;
                }
            }
        }
        let meshes = self
            .meshes
            .prepare_with_extra_memory(scene, extra_memory, ctx)?;
        let mut instances = reserved(self.instances.len())?;
        let mut retained_ids = reserved(scene.mesh_instances.len())?;
        let mut baked_root = Node::new();
        for (index, edit) in self.instances.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let id = arena_id(index)?;
            let links = match edit {
                InstanceEdit::Original(None) => {
                    retained_ids.push(Some(id));
                    continue;
                }
                InstanceEdit::Original(Some(_)) => {
                    retained_ids.push(None);
                    &mut baked_root.mesh_instances
                }
                InstanceEdit::Added(Some(_)) => &mut baked_root.mesh_instances,
                InstanceEdit::Added(None) => &mut root.mesh_instances,
            };
            links.try_reserve(1)?;
            links.push(id);
        }
        let mut roots = reserved(2)?;
        roots.push(root_id);
        let baked_id = if baked_root.mesh_instances.is_empty() {
            root_id
        } else {
            let id = root_id
                .index()
                .checked_add(1)
                .ok_or_else(|| PostProcessError::invalid("node arena size overflows"))?;
            let id = arena_id(id)?;
            roots.push(id);
            id
        };
        scene.nodes.try_reserve_exact(roots.len())?;
        ctx.check_cancelled()?;

        for node in &mut scene.nodes {
            node.mesh_instances.retain_mut(|id| {
                let Some(remapped) = retained_ids.get(id.index()) else {
                    return true;
                };
                if let Some(remapped) = remapped {
                    *id = *remapped;
                }
                remapped.is_some()
            });
        }
        let old_instances = std::mem::take(&mut scene.mesh_instances);
        let mut materialized = reserved(self.additions.len())?;
        for (index, addition) in self.additions.into_iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let mut instance = MeshInstance::new(addition.mesh, addition.node);
            instance.collision_role = addition.collision_role;
            if let Some(src) = addition.source_instance {
                instance.metadata = old_instances[src].metadata.clone();
            }
            materialized.push(instance);
        }
        let mut originals = old_instances.into_iter();
        let mut additions = materialized.into_iter();
        for edit in self.instances {
            let (instance, variant) = match edit {
                InstanceEdit::Original(variant) => (originals.next(), variant),
                InstanceEdit::Added(variant) => (additions.next(), variant),
            };
            let mut instance = instance.expect("staged placement has an instance");
            if let Some(variant) = variant {
                instance.node = baked_id;
                instance.mesh = meshes.ids[variant];
                instance.instance_transforms = None;
            }
            instances.push(instance);
        }
        scene.mesh_instances = instances;
        meshes.commit(scene, ctx);
        wrap_roots(scene, root, roots);
        if baked_id != root_id {
            scene.nodes.push(baked_root);
        }
        Ok(())
    }
}
