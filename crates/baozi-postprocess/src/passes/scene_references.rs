use baozi_core::{
    AlphaMode, AnimationTarget, Material, MetadataMap, MetadataValue, NodeId, Scene, TextureRole,
    ValidationError,
};

use super::vertex_map::filled;
use crate::{PassContext, PostProcessError};

pub(super) fn has_pointer_animation(scene: &Scene) -> bool {
    scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .any(|channel| matches!(channel.target, AnimationTarget::Pointer(_)))
}

pub(super) fn needs_draw_sorting(material: &Material) -> bool {
    matches!(material.alpha_mode, AlphaMode::Blend(_))
        || material
            .transmission
            .is_some_and(|factors| factors.factor > 0.0)
        || material
            .bindings
            .iter()
            .any(|binding| binding.role == TextureRole::Transmission)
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

pub(super) fn animated_node_subtrees(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut pending = Vec::new();
    let vrm_nodes = vrm_ids(&scene.metadata, "nodes")
        .map(NodeId)
        .filter(|id| id.index() < scene.nodes.len());
    let mut dynamic = filled(scene.nodes.len(), false)?;
    let animation_nodes = scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .filter_map(|channel| transform_target(&channel.target));
    for node in vrm_nodes.chain(animation_nodes) {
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

fn vrm_projection<'a>(metadata: &'a MetadataMap, arena: &str) -> Option<&'a MetadataMap> {
    metadata_map(metadata.get("vrm")?)
        .and_then(|vrm| metadata_map(vrm.get("projection")?))
        .and_then(|projection| metadata_map(projection.get(arena)?))
}

pub(super) fn vrm_ids<'a>(
    metadata: &'a MetadataMap,
    arena: &str,
) -> impl Iterator<Item = u32> + 'a {
    vrm_projection(metadata, arena)
        .into_iter()
        .flat_map(|map| map.values())
        .filter_map(|value| match value {
            MetadataValue::Uint(id) => u32::try_from(*id).ok(),
            _ => None,
        })
}

pub(super) fn remap_vrm_projection(metadata: &mut MetadataMap, arena: &str, remap: &[Option<u32>]) {
    if let Some(MetadataValue::Map(vrm)) = metadata.get_mut("vrm")
        && let Some(MetadataValue::Map(projection)) = vrm.get_mut("projection")
        && let Some(MetadataValue::Map(ids)) = projection.get_mut(arena)
    {
        ids.retain(|_, value| {
            let MetadataValue::Uint(id) = value else {
                return true;
            };
            let Some(mapped) = usize::try_from(*id)
                .ok()
                .and_then(|id| remap.get(id).copied().flatten())
            else {
                return false;
            };
            *id = u64::from(mapped);
            true
        });
    }
}

pub(super) fn metadata_map(value: &MetadataValue) -> Option<&MetadataMap> {
    match value {
        MetadataValue::Map(map) => Some(map),
        _ => None,
    }
}

pub(super) fn vrm_referenced(metadata: &MetadataMap, arena: &str, keep: &mut [bool]) {
    for id in vrm_ids(metadata, arena) {
        if let Some(slot) = keep.get_mut(id as usize) {
            *slot = true;
        }
    }
}
