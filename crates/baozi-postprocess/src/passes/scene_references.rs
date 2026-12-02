use baozi_core::{
    AlphaMode, AnimationTarget, GltfAnimationPointer, GltfPointerHost, Material, MaterialId,
    MetadataMap, MetadataValue, NodeId, Primitive, Scene, TextureRole, ValidationError,
    vrm::VrmData,
};

use super::{
    topology::checkpoint,
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError};

/// Metadata key for keeping a node, material, or image during built-in post-processing.
pub const PIN_METADATA_KEY: &str = "baozi:pin";

/// Returns whether the entity sets [`PIN_METADATA_KEY`] to boolean `true`.
pub fn is_pinned(metadata: &MetadataMap) -> bool {
    matches!(
        metadata.get(PIN_METADATA_KEY),
        Some(MetadataValue::Bool(true))
    )
}

/// Returns whether the scene has any animation pointer channels.
pub fn has_pointer_animation(scene: &Scene) -> bool {
    animation_pointers(scene).next().is_some()
}

pub(super) fn animation_pointers(scene: &Scene) -> impl Iterator<Item = &str> {
    scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .filter_map(|channel| match &channel.target {
            AnimationTarget::Pointer(pointer) => Some(pointer.as_str()),
            _ => None,
        })
}

pub(super) fn has_opaque_pointer_animation(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    has_blocking_pointer_animation(scene, ctx, |_| true)
}

pub(super) fn has_blocking_geometry_pointer(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    has_blocking_pointer_animation(scene, ctx, |host| {
        matches!(
            host,
            GltfPointerHost::Node(_)
                | GltfPointerHost::Material(_)
                | GltfPointerHost::Camera(_)
                | GltfPointerHost::Light(_)
        )
    })
}

pub(super) fn has_blocking_pointer_animation(
    scene: &Scene,
    ctx: &PassContext<'_>,
    preserves_host: impl Fn(GltfPointerHost) -> bool,
) -> Result<bool, PostProcessError> {
    for (index, channel) in scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .enumerate()
    {
        checkpoint(Some(ctx), index)?;
        if let AnimationTarget::Pointer(pointer) = &channel.target
            && GltfAnimationPointer::parse(pointer)
                .is_none_or(|pointer| !preserves_host(pointer.host()))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Returns whether a material's static properties may require preserving draw order.
pub fn needs_draw_sorting(material: &Material) -> bool {
    matches!(material.alpha_mode, AlphaMode::Blend(_))
        || material
            .transmission
            .is_some_and(|factors| factors.factor > 0.0)
        || material
            .bindings
            .iter()
            .any(|binding| binding.role == TextureRole::Transmission)
}

pub(super) fn sortable_materials(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut materials = reserved(scene.materials.len())?;
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(Some(context), index)?;
        materials.push(needs_draw_sorting(material));
    }
    for (index, channel) in scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .enumerate()
    {
        checkpoint(Some(context), index)?;
        if let AnimationTarget::Pointer(text) = &channel.target
            && let Some(pointer) = GltfAnimationPointer::parse(text)
            && let GltfPointerHost::Material(material) = pointer.host()
            && pointer.parent_path() == "/extensions/KHR_materials_transmission"
            && pointer.property_name() == "transmissionFactor"
            && let Some(ordered) = materials.get_mut(material.index())
        {
            *ordered = true;
        }
    }
    Ok(materials)
}

pub(super) struct DrawOrder {
    materials: Vec<bool>,
    variant_count: usize,
}

impl DrawOrder {
    pub(super) fn for_scene(
        scene: &Scene,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        Ok(Self {
            materials: sortable_materials(scene, context)?,
            variant_count: scene.material_variants.len(),
        })
    }

    pub(super) fn requires_draw_order(
        &self,
        draw: &Primitive,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let material_needs_order = |id: MaterialId| {
            self.materials.get(id.index()).copied().ok_or_else(|| {
                PostProcessError::invalid(format!(
                    "primitive references out-of-bounds material {}",
                    id.0
                ))
            })
        };
        let mut ordered = draw
            .material
            .map(material_needs_order)
            .transpose()?
            .unwrap_or(false);
        for (index, &(variant, material)) in draw.material_variants.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if variant.index() >= self.variant_count {
                return Err(PostProcessError::invalid(format!(
                    "primitive references out-of-bounds material variant {}",
                    variant.0
                )));
            }
            ordered |= material_needs_order(material)?;
        }
        Ok(ordered)
    }
}

pub(super) fn transform_target(target: &AnimationTarget) -> Option<NodeId> {
    match *target {
        AnimationTarget::NodeTranslation(node)
        | AnimationTarget::NodeRotation(node)
        | AnimationTarget::NodeScale(node)
        | AnimationTarget::NodeEulerRotation { node, .. } => Some(node),
        _ => None,
    }
}

pub(super) fn node_pointer(path: &str) -> Option<(GltfAnimationPointer, NodeId)> {
    let pointer = GltfAnimationPointer::parse(path)?;
    let GltfPointerHost::Node(node) = pointer.host() else {
        return None;
    };
    Some((pointer, node))
}

pub(super) fn vrm_nodes(scene: &Scene) -> impl Iterator<Item = NodeId> + '_ {
    scene
        .vrm
        .as_deref()
        .into_iter()
        .flat_map(VrmData::referenced_nodes)
}

/// Marks transform-animated nodes, nodes referenced by VRM data, and their descendants.
/// The result has one entry per scene node. Invalid animation targets or child IDs cause an
/// error. VRM entries referring outside the node arena are ignored.
pub fn animated_node_subtrees(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    context.check_cancelled()?;
    let mut pending = Vec::new();
    let mut dynamic = filled(scene.nodes.len(), false)?;
    for (index, node) in vrm_nodes(scene).enumerate() {
        checkpoint(Some(context), index)?;
        if node.index() < dynamic.len() {
            pending.try_reserve(1)?;
            pending.push(node);
        }
    }
    let animation_nodes = scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .filter_map(|channel| transform_target(&channel.target));
    for (index, node) in animation_nodes.enumerate() {
        checkpoint(Some(context), index)?;
        pending.try_reserve(1)?;
        pending.push(node);
    }
    while let Some(node) = pending.pop() {
        context.check_cancelled()?;
        let slot = dynamic
            .get_mut(node.index())
            .ok_or(ValidationError::InvalidId {
                arena: "node",
                id: node.0,
            })?;
        if !std::mem::replace(slot, true) {
            let children = &scene[node].children;
            pending.try_reserve(children.len())?;
            pending.extend_from_slice(children);
        }
    }
    Ok(dynamic)
}
