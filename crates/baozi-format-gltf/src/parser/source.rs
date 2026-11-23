//! Selection-aware checks over typed declarations and declaration-owned raw payloads.

use baozi_import::ParseContext;

use super::{GltfFailure, NodeGraph, ResourceClosure, Result, animation};
use crate::document::{
    KHR_LIGHTS_PUNCTUAL, KHR_MATERIALS_CLEARCOAT, KHR_MATERIALS_EMISSIVE_STRENGTH,
    KHR_MATERIALS_SHEEN, KHR_MATERIALS_UNLIT, KHR_TEXTURE_TRANSFORM,
};
use crate::source_map::{
    KHR_TEXTURE_BASISU, SourceEntityId, SourceEntityKind, SourceExtensionKind, SourcePayload,
    SourcePayloadKind, SourcePayloadSite,
};
use baozi_import::ImportWorkClass;

pub(super) fn preflight<'scope>(
    ctx: &mut ParseContext<'scope, '_>,
    document: &crate::document::Document<'scope>,
    graph: &NodeGraph<'_, '_>,
    closure: &ResourceClosure<'_>,
    animations: &animation::AnimationContracts<'_, '_>,
) -> Result<()> {
    let tables = document.tables();
    for (index, image) in tables.images.iter().enumerate() {
        let image_selected = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            closure.images.as_slice()[index]
        };
        if !image_selected {
            continue;
        }
        if image.uri.is_some() == image.buffer_view.is_some() {
            return Err(GltfFailure::invalid_document(
                "selected glTF image requires exactly one URI or bufferView source",
            )
            .into());
        }
        if image.buffer_view.is_some() && image.mime_type.is_none() {
            return Err(GltfFailure::invalid_document(
                "selected glTF bufferView image requires mimeType",
            )
            .into());
        }
    }
    if document.source_payloads().is_empty() {
        ctx.poll()?;
        return Ok(());
    }

    // Payload ownership comes from the same schema scopes that construct typed declarations.
    let mut unlit_declared = false;
    let mut strength_declared = false;
    let mut clearcoat_declared = false;
    let mut sheen_declared = false;
    let mut transform_declared = false;
    let mut basisu_declared = false;
    let mut lights_declared = false;
    for name in &tables.extensions_used {
        let name = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
            name.as_str()
        };
        match name {
            KHR_MATERIALS_UNLIT => unlit_declared = true,
            KHR_MATERIALS_EMISSIVE_STRENGTH => strength_declared = true,
            KHR_MATERIALS_CLEARCOAT => clearcoat_declared = true,
            KHR_MATERIALS_SHEEN => sheen_declared = true,
            KHR_TEXTURE_TRANSFORM => transform_declared = true,
            KHR_TEXTURE_BASISU => basisu_declared = true,
            KHR_LIGHTS_PUNCTUAL => lights_declared = true,
            _ => {}
        }
    }
    let mut extras = super::extras::ExtrasPreflight::default();
    document.visit_source_ids(ctx, |entity, ctx| {
        let entity_selected = selected(entity, document, graph, closure, animations);
        // A channel without a core node can carry a targeting extension. Inspect its
        // extension payloads even in an omitted clip, without retaining its extras.
        let channel_without_core_node = entity.kind == SourceEntityKind::AnimationChannel
            && entity
                .parent_index
                .and_then(|animation| document.tables().animations.get(animation))
                .and_then(|animation| animation.channels.get(entity.source_index))
                .is_some_and(|channel| channel.target.node().is_none());
        if !entity_selected && !channel_without_core_node {
            return Ok(());
        }
        // Every payload occupies primary bytes, so the byte length bounds both searches even
        // though the declaration handler keeps its payload storage private.
        let comparisons = u64::from(usize::BITS - ctx.primary_bytes().len().leading_zeros()) + 1;
        let payloads = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, 2 * comparisons)])?;
            document.source_payloads().payloads_for(entity)
        };
        for payload in payloads {
            let range = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                payload.value_range
            };
            let fail = |subject, reason| {
                GltfFailure::unsupported_at(subject, range.byte_offset, range.byte_length, reason)
            };
            match payload.kind {
                SourcePayloadKind::Extras => {
                    if entity_selected {
                        extras.add(ctx, payload)?;
                    }
                }
                SourcePayloadKind::Extensions => {
                    let offset = usize::try_from(range.byte_offset).ok();
                    if offset.and_then(|offset| ctx.primary_bytes().get(offset)) != Some(&b'{') {
                        return Err(GltfFailure::invalid_json(
                            "extensions",
                            range.byte_offset,
                            range.byte_length,
                            "glTF extensions must be an object",
                        )
                        .into());
                    }
                }
                SourcePayloadKind::Extension(SourceExtensionKind::KhrAnimationPointer)
                    if entity.kind == SourceEntityKind::AnimationChannel
                        && payload.site == SourcePayloadSite::AnimationChannelTarget =>
                {
                    // The document already checked the optional target and declaration.
                }
                SourcePayloadKind::Extension(SourceExtensionKind::KhrTextureTransform)
                    if entity.kind == SourceEntityKind::Material
                        && matches!(
                            payload.site,
                            SourcePayloadSite::BaseColorTexture
                                | SourcePayloadSite::MetallicRoughnessTexture
                                | SourcePayloadSite::NormalTexture
                                | SourcePayloadSite::OcclusionTexture
                                | SourcePayloadSite::EmissiveTexture
                                | SourcePayloadSite::ClearcoatTexture
                                | SourcePayloadSite::ClearcoatRoughnessTexture
                                | SourcePayloadSite::ClearcoatNormalTexture
                                | SourcePayloadSite::SheenColorTexture
                                | SourcePayloadSite::SheenRoughnessTexture
                        ) =>
                {
                    validate_extension_payload(
                        ctx,
                        payload,
                        KHR_TEXTURE_TRANSFORM,
                        transform_declared,
                    )?;
                }
                SourcePayloadKind::Extension(SourceExtensionKind::KhrTextureBasisu)
                    if entity.kind == SourceEntityKind::Texture
                        && payload.site == SourcePayloadSite::Entity =>
                {
                    // Resource closure already qualified this texture's core image source.
                    validate_extension_payload(ctx, payload, KHR_TEXTURE_BASISU, basisu_declared)?;
                }
                SourcePayloadKind::Extension(SourceExtensionKind::KhrLightsPunctual)
                    if matches!(
                        entity.kind,
                        SourceEntityKind::Document | SourceEntityKind::Node
                    ) && payload.site == SourcePayloadSite::Entity =>
                {
                    validate_extension_payload(ctx, payload, KHR_LIGHTS_PUNCTUAL, lights_declared)?;
                }
                SourcePayloadKind::Extension(kind)
                    if entity.kind == SourceEntityKind::Material
                        && payload.site == SourcePayloadSite::Entity =>
                {
                    let (name, declared) = match kind {
                        SourceExtensionKind::KhrMaterialsUnlit => {
                            (KHR_MATERIALS_UNLIT, unlit_declared)
                        }
                        SourceExtensionKind::KhrMaterialsEmissiveStrength => {
                            (KHR_MATERIALS_EMISSIVE_STRENGTH, strength_declared)
                        }
                        SourceExtensionKind::KhrMaterialsClearcoat => {
                            (KHR_MATERIALS_CLEARCOAT, clearcoat_declared)
                        }
                        SourceExtensionKind::KhrMaterialsSheen => {
                            (KHR_MATERIALS_SHEEN, sheen_declared)
                        }
                        _ => {
                            return Err(fail(
                                "extension-payload",
                                "glTF extension payload is outside the admitted profile",
                            )
                            .into());
                        }
                    };
                    validate_extension_payload(ctx, payload, name, declared)?;
                }
                SourcePayloadKind::ExtensionProperty => {
                    return Err(fail(
                        "extension-property",
                        "glTF extension property is outside the admitted profile",
                    )
                    .into());
                }
                SourcePayloadKind::Extension(_) => {
                    return Err(fail(
                        "extension-payload",
                        "glTF extension payload is outside the admitted profile",
                    )
                    .into());
                }
            }
        }
        Ok(())
    })
}

fn validate_extension_payload(
    ctx: &mut ParseContext<'_, '_>,
    payload: &SourcePayload,
    name: &'static str,
    declared: bool,
) -> Result<()> {
    let range = payload.value_range;
    let offset = usize::try_from(range.byte_offset).ok();
    if offset.and_then(|offset| ctx.primary_bytes().get(offset)) != Some(&b'{') {
        return Err(GltfFailure::invalid_json(
            name,
            range.byte_offset,
            range.byte_length,
            format_args!("glTF {name} must be an object"),
        )
        .into());
    }
    if !declared {
        return Err(GltfFailure::invalid_json(
            name,
            range.byte_offset,
            range.byte_length,
            format_args!("glTF {name} must be declared in extensionsUsed"),
        )
        .into());
    }
    Ok(())
}

pub(super) fn selected(
    entity: SourceEntityId,
    document: &crate::document::Document<'_>,
    graph: &NodeGraph<'_, '_>,
    closure: &ResourceClosure<'_>,
    animations: &animation::AnimationContracts<'_, '_>,
) -> bool {
    let index = entity.source_index;
    let at = |selection: &[bool]| selection.get(index).copied().unwrap_or(false);
    match entity.kind {
        SourceEntityKind::Document => true,
        SourceEntityKind::Scene => graph.selection_outcome.selected_scene_index() == Some(index),
        SourceEntityKind::Node => at(graph.selected.as_slice()),
        SourceEntityKind::Mesh => at(closure.meshes.as_slice()),
        SourceEntityKind::Primitive => entity.parent_index.is_some_and(|mesh| {
            closure
                .meshes
                .as_slice()
                .get(mesh)
                .copied()
                .unwrap_or(false)
        }),
        SourceEntityKind::Material => at(closure.materials.as_slice()),
        SourceEntityKind::Texture => at(closure.textures.as_slice()),
        SourceEntityKind::Image => at(closure.images.as_slice()),
        SourceEntityKind::Sampler => at(closure.samplers.as_slice()),
        SourceEntityKind::Skin => at(closure.skins.as_slice()),
        SourceEntityKind::Buffer => at(closure.buffers.as_slice()),
        SourceEntityKind::BufferView => at(closure.buffer_views.as_slice()),
        SourceEntityKind::Accessor => at(closure.accessors.as_slice()),
        SourceEntityKind::Camera => at(closure.cameras.as_slice()),
        SourceEntityKind::Light => at(closure.lights.as_slice()),
        SourceEntityKind::Animation => at(animations.selected_animations.as_slice()),
        SourceEntityKind::AnimationChannel => entity.parent_index.is_some_and(|animation| {
            let selected_clip = animations
                .selected_animations
                .as_slice()
                .get(animation)
                .copied()
                .unwrap_or(false);
            selected_clip
                && document
                    .tables()
                    .animations
                    .get(animation)
                    .and_then(|clip| clip.channels.get(index))
                    .and_then(|channel| channel.target.node())
                    .and_then(|node| graph.selected.as_slice().get(node.value()))
                    .copied()
                    .unwrap_or(false)
        }),
        SourceEntityKind::AnimationSampler => entity
            .parent_index
            .and_then(|animation| closure.animation_sampler_ranges.as_slice().get(animation))
            .and_then(|range| range.start.checked_add(index))
            .and_then(|index| closure.animation_samplers.as_slice().get(index))
            .copied()
            .unwrap_or(false),
    }
}
