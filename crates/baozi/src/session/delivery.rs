use baozi_eval::ContactMatingExemption;
use baozi_import::DiagnosticSubject;
use baozi_postprocess::{
    GenerateBakedTextureTangents, PackUvs, PostProcessDiagnosticSubject, UvPackDestination,
    UvPackScope,
};

use crate::PostProcessFlags as Flags;
use crate::importer::import_severity;
use crate::scene::NormalMapHandedness;
use crate::{
    Diagnostic, PassContext, Pipeline, PostProcessError, PostProcessErrorKind, Scene, SceneSpace,
};

use super::{
    DeliverySpec, DeliveryTarget, HostDiagnostics, NormalHandedness, SessionControl, SessionError,
    SessionErrorKind, UvAtlasScope, UvDestination, eval_error, mating,
};

pub(super) fn condition_scene(
    scene: &mut Scene,
    delivery: &DeliverySpec,
    relations: &mut Vec<ContactMatingExemption>,
    control: &SessionControl,
) -> Result<HostDiagnostics, SessionError> {
    control.check()?;
    let pipeline = pipeline(scene, delivery)?;
    let had_metadata = mating::has_metadata(scene);
    let mut dropped = 0;
    if relations.is_empty() && had_metadata {
        let gltf_provenance = scene.space == SceneSpace::GLTF
            && scene.nodes.iter().any(|node| node.source_index.is_some());
        (*relations, dropped) =
            mating::read_metadata(scene, gltf_provenance, &control.cancellation)
                .map_err(eval_error)?;
    }

    let mut context = PassContext::new().with_cancellation(control.cancellation.clone());
    if let Some(pipeline) = pipeline {
        warn_target_profile(delivery, &mut context);
        dropped += mating::run_pipeline(&pipeline, scene, &mut context, relations)
            .map_err(postprocess_error)?;
    }
    control.check()?;
    if had_metadata || delivery.embed_mating_metadata {
        mating::update_metadata(scene, relations);
    }
    if let Some(message) = mating::unmapped_message(dropped) {
        context.warn_with_code("contact", mating::UNMAPPED_CODE, message);
    }
    control.check()?;
    let diagnostics_truncated = context.diagnostics_truncated();
    Ok(HostDiagnostics {
        diagnostics_truncated,
        max_dropped_diagnostic_severity: context.max_dropped_severity().map(import_severity),
        diagnostics: context
            .into_diagnostics()
            .into_iter()
            .map(|diagnostic| {
                let mut mapped = Diagnostic::warning(diagnostic.code, diagnostic.message);
                mapped.severity = import_severity(diagnostic.severity);
                match diagnostic.subject {
                    Some(PostProcessDiagnosticSubject::Primitive { mesh, primitive }) => {
                        mapped.with_subject(DiagnosticSubject::Primitive { mesh, primitive })
                    }
                    _ => mapped,
                }
            })
            .collect(),
    })
}

fn pipeline(scene: &Scene, delivery: &DeliverySpec) -> Result<Option<Pipeline>, SessionError> {
    let packing = uv_packing(delivery)?;
    let has_target = delivery.target != DeliveryTarget::None;
    let web = delivery.target == DeliveryTarget::Web;
    let gltf = delivery.is_gltf_output();
    let normal_target = match delivery.normal_handedness {
        NormalHandedness::Auto if delivery.target == DeliveryTarget::Unreal && !gltf => {
            Some(NormalMapHandedness::DirectX)
        }
        NormalHandedness::Auto if has_target => Some(NormalMapHandedness::OpenGl),
        NormalHandedness::Opengl => Some(NormalMapHandedness::OpenGl),
        NormalHandedness::Directx => Some(NormalMapHandedness::DirectX),
        NormalHandedness::Auto => None,
        _ => return Err(invalid("unsupported normal map handedness")),
    };
    let texture_size = delivery.max_texture_size.or(web.then_some(2048));
    if texture_size == Some(0) {
        return Err(invalid("max_texture_size must be greater than zero"));
    }
    if !cfg!(feature = "image-codec") {
        check_codec_requirements(scene, delivery, texture_size)?;
    }

    let space = match (delivery.target, gltf) {
        (DeliveryTarget::None, true) if delivery.max_batch_extent.is_some() => {
            Some(SceneSpace::GLTF)
        }
        (DeliveryTarget::None, _) => None,
        (DeliveryTarget::Unity, false) => Some(SceneSpace::UNITY),
        (DeliveryTarget::Unreal, false) => Some(SceneSpace::UNREAL),
        _ => Some(SceneSpace::GLTF),
    };
    let optimize = delivery.optimize.unwrap_or(has_target);
    let mut flags = Flags::empty();
    if has_target {
        flags.insert(
            Flags::TRIANGULATE
                | Flags::GENERATE_NORMALS
                | Flags::UNIFY_AND_JOIN_VERTICES
                | Flags::REMOVE_DEGENERATES
                | Flags::SANITIZE_INVALID_DATA
                | Flags::LIMIT_BONE_WEIGHTS
                | Flags::GENERATE_BOUNDS,
        );
    }
    if optimize {
        flags.insert(
            Flags::REMOVE_REDUNDANT_MATERIALS
                | Flags::OPTIMIZE_GRAPH
                | Flags::OPTIMIZE_MESHES
                | Flags::OPTIMIZE_VERTEX_CACHE
                | Flags::OPTIMIZE_OVERDRAW
                | Flags::OPTIMIZE_VERTEX_FETCH,
        );
        if gltf
            || delivery.output_format.as_deref().is_some_and(|format| {
                format.eq_ignore_ascii_case("stl") || format.eq_ignore_ascii_case("3mf")
            })
        {
            flags.insert(Flags::TRIANGULATE);
        }
    }

    if flags.is_empty()
        && packing.is_none()
        && normal_target.is_none()
        && texture_size.is_none()
        && !delivery.lightmap_uv
        && delivery.max_batch_extent.is_none()
    {
        return Ok(None);
    }
    let mut pipeline = Pipeline::from_flags(flags);
    if let Some(space) = space {
        pipeline = pipeline.with_target_space(space);
    }
    if has_target {
        pipeline = pipeline.insert_after(Flags::GENERATE_TANGENTS, GenerateBakedTextureTangents);
    }
    if let Some(pack) = packing {
        pipeline = pipeline.insert_before(Flags::GENERATE_TANGENTS, pack);
    }
    if let Some(meters) = delivery.max_batch_extent {
        if !meters.is_finite() || meters <= 0.0 {
            return Err(invalid("max_batch_extent must be finite and positive"));
        }
        pipeline = pipeline.with_max_batch_extent_meters(meters);
    }
    if delivery.lightmap_uv {
        pipeline = pipeline.with_lightmap_uv();
    }
    #[cfg(feature = "image-codec")]
    let pipeline = with_image_passes(pipeline, delivery.target, gltf, normal_target, texture_size);
    #[cfg(not(feature = "image-codec"))]
    if let Some(target) = normal_target {
        pipeline = pipeline.with(baozi_postprocess::FlipNormalGreen::to_handedness(target));
    }
    Ok(Some(pipeline))
}

fn uv_packing(delivery: &DeliverySpec) -> Result<Option<PackUvs>, SessionError> {
    if !delivery.pack_uvs {
        if delivery.uv_padding.is_some()
            || delivery.uv_resolution.is_some()
            || delivery.uv_scope.is_some()
            || delivery.uv_destination.is_some()
        {
            return Err(invalid("UV atlas settings require pack_uvs"));
        }
        return Ok(None);
    }
    let resolution = delivery.uv_resolution.unwrap_or(1024);
    if resolution == 0 {
        return Err(invalid("uv_resolution must be greater than zero"));
    }
    let scope = match delivery.uv_scope.unwrap_or_default() {
        UvAtlasScope::PerMaterial => UvPackScope::PerMaterial,
        UvAtlasScope::Scene => UvPackScope::GlobalScene,
        _ => return Err(invalid("unsupported UV atlas scope")),
    };
    let destination = match delivery.uv_destination.unwrap_or_default() {
        UvDestination::Auto => UvPackDestination::AutoNewSet,
        UvDestination::New(index) => UvPackDestination::NewSet(index),
        UvDestination::Replace(index) => UvPackDestination::Replace(index),
        _ => return Err(invalid("unsupported UV atlas destination")),
    };
    Ok(Some(
        PackUvs::default()
            .with_padding_px(delivery.uv_padding.unwrap_or(4))
            .with_target_resolution(resolution)
            .with_scope(scope)
            .with_destination(destination),
    ))
}

#[cfg(feature = "image-codec")]
fn with_image_passes(
    mut pipeline: Pipeline,
    target: DeliveryTarget,
    gltf: bool,
    normal_target: Option<NormalMapHandedness>,
    texture_size: Option<u32>,
) -> Pipeline {
    use crate::image_codec::{DecodeLimits, FlipNormalGreen, PackPbrChannels, TextureTranscoder};

    let limits = DecodeLimits::from_import_limits(crate::ImportLimits::default());
    let web = target == DeliveryTarget::Web;
    if target != DeliveryTarget::None {
        let pack = if target == DeliveryTarget::Unity && !gltf {
            PackPbrChannels::unity_metallic_smoothness()
        } else {
            PackPbrChannels::orm()
        };
        pipeline = pipeline.insert_before(
            Flags::REMOVE_REDUNDANT_MATERIALS,
            pack.with_keep_smaller_source(web).with_limits(limits),
        );
    }
    if let Some(target) = normal_target {
        pipeline = pipeline.with(FlipNormalGreen::to_handedness(target).with_limits(limits));
    }
    if texture_size.is_some() {
        let transcoder = if web && gltf {
            TextureTranscoder::web().with_keep_smaller_source(true)
        } else {
            TextureTranscoder::preserve()
        };
        let transcoder = transcoder
            .with_limits(limits)
            .with_max_dimension(texture_size);
        pipeline = pipeline.with(transcoder.into_pass());
    }
    pipeline
}

fn check_codec_requirements(
    scene: &Scene,
    delivery: &DeliverySpec,
    texture_size: Option<u32>,
) -> Result<(), SessionError> {
    use crate::scene::TextureRole;

    if delivery.max_texture_size.is_some()
        || texture_size.is_some() && !scene.images.is_empty()
        || delivery.target != DeliveryTarget::None
            && scene.materials.iter().any(|material| {
                material.bindings.iter().any(|binding| match binding.role {
                    TextureRole::Metallic
                    | TextureRole::Roughness
                    | TextureRole::MetallicRoughness => true,
                    TextureRole::Occlusion => {
                        delivery.target != DeliveryTarget::Unity || delivery.is_gltf_output()
                    }
                    _ => false,
                })
            })
    {
        return Err(SessionError::new(
            SessionErrorKind::UnsupportedFeature,
            "delivery texture conditioning requires the image-codec feature",
        ));
    }
    Ok(())
}

fn warn_target_profile(delivery: &DeliverySpec, context: &mut PassContext<'_>) {
    if !delivery.is_gltf_output() {
        return;
    }
    let (code, message) = match delivery.target {
        DeliveryTarget::Unity => (
            "target.unity_gltf_profile",
            "Unity glTF and GLB use glTF coordinates and standard ORM texture packing",
        ),
        DeliveryTarget::Unreal => (
            "target.unreal_gltf_profile",
            "Unreal glTF and GLB use glTF coordinates and OpenGL normal maps by default",
        ),
        _ => return,
    };
    context.warn_with_code("delivery", code, message);
}

fn invalid(message: &str) -> SessionError {
    SessionError::new(SessionErrorKind::InvalidRequest, message)
}

pub(super) fn postprocess_error(error: PostProcessError) -> SessionError {
    let kind = match error.kind() {
        PostProcessErrorKind::Cancelled => SessionErrorKind::Cancelled,
        PostProcessErrorKind::Allocation(_) | PostProcessErrorKind::LimitExceeded(_) => {
            SessionErrorKind::BudgetExceeded
        }
        _ => SessionErrorKind::ValidationFailed,
    };
    SessionError::new(kind, error)
}
