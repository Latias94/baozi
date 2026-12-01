use baozi_core::{
    AuthoredTransform, Mat4, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Quat, Scene,
    SceneFitError, WorldTransforms,
};

pub use baozi_core::NormalizeAnchor;

use super::pretransform::{BakedMeshes, deformable_meshes, protected_nodes};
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
    /// Rejects scenes with animation clips or skins. Morphed meshes and protected subtrees
    /// keep their placements under the fitted hierarchy.
    BakeGeometry,
}

/// Repositions authored base-pose geometry and optionally fits its longest side.
///
/// Add with [`crate::Pipeline::with_normalization`] to run after coordinate conversion.
/// Both modes divide any declared meters per scene unit by the fit scale to preserve
/// physical dimensions. Authored camera and light lengths scale with the geometry.
/// Animation channels, including glTF pointer values, retain their authored values.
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
            scale_optics(f64::from(scale), &mut cameras, &mut lights, ctx)?;
            Some((cameras, lights))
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
        let unplaced = unplaced_meshes(scene, ctx)?;
        match self.mode {
            NormalizeMode::RootTransform => root_transform(scene, root, unplaced, ctx)?,
            NormalizeMode::BakeGeometry => bake_geometry(scene, root, fit, &worlds, unplaced, ctx)?,
        }
        scene.space.unit_scale_to_meters = unit;
        if let Some((cameras, lights)) = optics {
            scene.cameras = cameras;
            scene.lights = lights;
        }
        Ok(())
    }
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
    replacements: Vec<Option<usize>>,
    additions: Vec<(MeshInstance, Option<usize>)>,
}

fn bake_geometry(
    scene: &mut Scene,
    root: Node,
    fit: Mat4,
    worlds: &WorldTransforms,
    unplaced: Vec<MeshId>,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let Some(protected) = protected_nodes(scene, ctx)? else {
        return Err(PostProcessError::invalid(
            "cannot bake normalization into an animated scene",
        ));
    };
    let deformable = deformable_meshes(scene, ctx)?;
    let root_id = arena_id(scene.nodes.len())?;
    let mut edits = BakeEdits {
        meshes: BakedMeshes::new(scene.meshes.len())?,
        replacements: filled(scene.mesh_instances.len(), None)?,
        additions: reserved(unplaced.len())?,
    };
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if instance.skin.is_some() {
            return Err(PostProcessError::invalid(
                "cannot bake normalization into a skinned scene",
            ));
        }
        if protected[instance.node.index()]
            || deformable[instance.mesh.index()]
            || instance.morph_weights.is_some()
            || instance
                .instance_transforms
                .as_ref()
                .is_some_and(Vec::is_empty)
        {
            edits.meshes.retain(instance.mesh);
            continue;
        }
        let world = worlds[instance.node];
        let locals = instance.instance_transforms.as_deref();
        let placements = locals
            .into_iter()
            .flatten()
            .map(Some)
            .chain(locals.is_none().then_some(None));
        for (placement, local) in placements.enumerate() {
            checkpoint(Some(ctx), placement)?;
            let world = local.map_or(world, |local| world * local.to_matrix());
            let variant = edits.stage_mesh(scene, instance.mesh, world, ctx)?;
            if placement == 0 {
                edits.replacements[index] = Some(variant);
            } else {
                edits.additions.try_reserve(1)?;
                let mut duplicate = MeshInstance::new(instance.mesh, root_id);
                duplicate.metadata = instance.metadata.clone();
                edits.additions.push((duplicate, Some(variant)));
            }
        }
    }
    for (index, mesh) in unplaced.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let variant = if deformable[mesh.index()] {
            None
        } else {
            Some(edits.stage_mesh(scene, mesh, fit, ctx)?)
        };
        edits.additions.try_reserve(1)?;
        edits
            .additions
            .push((MeshInstance::new(mesh, root_id), variant));
    }
    edits.commit(scene, root, root_id, ctx)
}

impl BakeEdits {
    fn stage_mesh(
        &mut self,
        scene: &Scene,
        mesh: MeshId,
        world: Mat4,
        ctx: &PassContext<'_>,
    ) -> Result<usize, PostProcessError> {
        self.meshes
            .stage(mesh, &scene[mesh], world, true, ctx)?
            .ok_or_else(|| {
                PostProcessError::invalid("normalized mesh transform is not finite and affine")
            })
    }

    fn commit(
        mut self,
        scene: &mut Scene,
        mut root: Node,
        root_id: NodeId,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mesh_ids = self.meshes.prepare_ids(scene, ctx)?;
        let mut baked_root = Node::new();
        for (index, variant) in self.replacements.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            if variant.is_some() {
                baked_root.mesh_instances.try_reserve(1)?;
                baked_root.mesh_instances.push(arena_id(index)?);
            }
        }
        for (index, (_, variant)) in self.additions.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let instances = if variant.is_some() {
                &mut baked_root.mesh_instances
            } else {
                &mut root.mesh_instances
            };
            instances.try_reserve(1)?;
            instances.push(next_instance_id(scene, index)?);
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
        scene
            .mesh_instances
            .try_reserve_exact(self.additions.len())?;
        ctx.check_cancelled()?;

        for node in &mut scene.nodes {
            node.mesh_instances.retain(|id| {
                self.replacements
                    .get(id.index())
                    .is_none_or(Option::is_none)
            });
        }
        for (instance, variant) in scene.mesh_instances.iter_mut().zip(self.replacements) {
            if let Some(variant) = variant {
                instance.node = baked_id;
                instance.mesh = mesh_ids[variant];
                instance.instance_transforms = None;
            }
        }
        scene
            .mesh_instances
            .extend(self.additions.into_iter().map(|(mut instance, variant)| {
                if let Some(variant) = variant {
                    instance.node = baked_id;
                    instance.mesh = mesh_ids[variant];
                }
                instance
            }));
        self.meshes.commit(scene, &mesh_ids);
        wrap_roots(scene, root, roots);
        if baked_id != root_id {
            scene.nodes.push(baked_root);
        }
        Ok(())
    }
}
