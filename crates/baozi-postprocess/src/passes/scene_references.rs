use baozi_core::{
    AlphaMode, AnimationTarget, GltfAnimationPointer, GltfPointerHost, ImageId, Material,
    MaterialId, MetadataMap, MetadataValue, NodeId, Primitive, Scene, TextureRole, ValidationError,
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

/// Detects animation pointers that can prevent safe arena compaction or reordering.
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
    for (index, channel) in scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .enumerate()
    {
        checkpoint(Some(ctx), index)?;
        if let AnimationTarget::Pointer(pointer) = &channel.target
            && GltfAnimationPointer::parse(pointer).is_none()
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

pub(super) struct DrawOrder {
    materials: Vec<bool>,
    variant_count: usize,
}

impl DrawOrder {
    pub(super) fn for_scene(
        scene: &Scene,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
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
        Ok(Self {
            materials,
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

/// Marks transform-animated nodes, nodes referenced by VRM projection, and their descendants.
/// The result has one entry per scene node. Invalid animation targets or child IDs cause an
/// error. VRM entries referring outside the node arena are ignored.
pub fn animated_node_subtrees(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    context.check_cancelled()?;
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
    for (index, node) in vrm_nodes.chain(animation_nodes).enumerate() {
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

/// Maps old IDs to new IDs for one arena in the VRM projection.
///
/// ```compile_fail,E0308
/// use baozi_core::MaterialId;
/// use baozi_postprocess::util::references::VrmProjectionRemap;
///
/// let materials = [Some(MaterialId(0))];
/// let _ = VrmProjectionRemap::Nodes(&materials);
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum VrmProjectionRemap<'a> {
    /// Updates IDs in the `nodes` projection.
    Nodes(&'a [Option<NodeId>]),
    /// Updates IDs in the `materials` projection.
    Materials(&'a [Option<MaterialId>]),
    /// Updates IDs in the `images` projection.
    Images(&'a [Option<ImageId>]),
}

/// Updates projected VRM IDs under `metadata["vrm"]["projection"]` after arena compaction.
///
/// Each position of the mapping represents an old ID. Entries mapped to `None` or outside the
/// mapping are removed. Non-ID metadata is preserved. Call [`vrm_referenced`] before compaction
/// to protect projected IDs that should survive it.
pub fn remap_vrm_projection(metadata: &mut MetadataMap, remap: VrmProjectionRemap<'_>) {
    if let Some(MetadataValue::Map(vrm)) = metadata.get_mut("vrm")
        && let Some(MetadataValue::Map(projection)) = vrm.get_mut("projection")
    {
        match remap {
            VrmProjectionRemap::Nodes(remap) => remap_vrm_entries(projection, "nodes", remap),
            VrmProjectionRemap::Materials(remap) => {
                remap_vrm_entries(projection, "materials", remap)
            }
            VrmProjectionRemap::Images(remap) => remap_vrm_entries(projection, "images", remap),
        }
    }
}

fn remap_vrm_entries<Id: Copy + Into<u32>>(
    projection: &mut MetadataMap,
    arena: &str,
    remap: &[Option<Id>],
) {
    if let Some(MetadataValue::Map(ids)) = projection.get_mut(arena) {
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
            *id = u64::from(mapped.into());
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

/// Marks projected VRM IDs in the given arena as `true` in an existing keep mask.
/// The mask is indexed by old ID. Missing or malformed entries and IDs outside it are ignored.
pub fn vrm_referenced(metadata: &MetadataMap, arena: &str, keep: &mut [bool]) {
    for id in vrm_ids(metadata, arena) {
        if let Some(slot) = keep.get_mut(id as usize) {
            *slot = true;
        }
    }
}
