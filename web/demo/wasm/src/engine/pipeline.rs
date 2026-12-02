use baozi::export::formats::{GltfBufferLayout, GltfCompression, UsdEncoding, UsdExportOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::image_codec::{DecodeLimits, TextureTranscoder};
use baozi::postprocess::{PassContext, Pipeline, PostProcessFlags, SimplifyMesh};
use baozi::scene::{
    AnimationTarget, AuthoredTransform, GltfAnimationPointer, GltfPointerHost, MeshInstanceId,
    MetadataValue, Node, Scene, SceneSpace,
};
use serde::{Deserialize, Serialize};

use super::inspect::{DiagnosticDto, diagnostic_dto, total_image_bytes};
use super::zip_writer::write_stored_zip;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct PipelineConfig {
    pub target_space: String,
    pub triangulate: bool,
    pub generate_normals: bool,
    pub generate_tangents: bool,
    pub limit_bone_weights: bool,
    pub optimize_gpu: bool,
    pub pretransform_vertices: bool,
    pub simplify_ratio: f32,
    pub lock_borders: bool,
    pub preserve_seams: bool,
    pub texture_target: String,
    pub max_texture_size: Option<u32>,
    pub ktx2_mipmaps: Option<bool>,
    pub ktx2_supercompression: Ktx2Compression,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            target_space: "preserve".into(),
            triangulate: false,
            generate_normals: false,
            generate_tangents: false,
            limit_bone_weights: false,
            optimize_gpu: false,
            pretransform_vertices: false,
            simplify_ratio: 1.0,
            lock_borders: true,
            preserve_seams: true,
            texture_target: "auto".into(),
            max_texture_size: None,
            ktx2_mipmaps: None,
            ktx2_supercompression: Ktx2Compression::Zstd,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ktx2Compression {
    None,
    Zstd,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportPreset {
    #[default]
    None,
    Web,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    pub format: String,
    pub preset: ExportPreset,
    pub gltf_compression: String,
    pub strict: bool,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            format: "glb".into(),
            preset: ExportPreset::None,
            gltf_compression: "auto".into(),
            strict: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PipelineSummaryDto {
    pub before_triangles: usize,
    pub after_triangles: usize,
    pub before_vertices: usize,
    pub after_vertices: usize,
    pub before_image_bytes: usize,
    pub after_image_bytes: usize,
    pub diagnostics: Vec<DiagnosticDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportResultMetaDto {
    pub filename: String,
    pub mime_type: String,
    pub byte_len: usize,
    pub sidecar_count: usize,
    pub packaged_as_zip: bool,
    pub format_id: String,
    pub diagnostics: Vec<DiagnosticDto>,
    pub pipeline: PipelineSummaryDto,
}

pub struct ExportOutput {
    pub meta: ExportResultMetaDto,
    pub bytes: Vec<u8>,
}

pub fn browser_decode_limits() -> DecodeLimits {
    DecodeLimits::default()
        .with_max_dimension(4096)
        .with_max_pixel_bytes(64 * 1024 * 1024)
        .with_max_input_bytes(64 * 1024 * 1024)
}

pub fn run_pipeline(
    original: &Scene,
    config: &PipelineConfig,
) -> Result<(Scene, PipelineSummaryDto), String> {
    run_pipeline_for_export(original, config, None)
}

fn run_pipeline_for_export(
    original: &Scene,
    config: &PipelineConfig,
    export: Option<&ExportConfig>,
) -> Result<(Scene, PipelineSummaryDto), String> {
    let web_preset = export.filter(|settings| settings.preset == ExportPreset::Web);
    let transcoder = texture_transcoder(config, export, web_preset.is_some())?;
    let before_counts = super::inspect::scene_counts(original);
    let before_image_bytes = total_image_bytes(original);

    let mut pipeline = web_preset.map_or_else(Pipeline::new, |settings| {
        let space = match settings.format.as_str() {
            "glb" | "gltf" | "usdz" | "usda" | "usdc" => SceneSpace::GLTF,
            "3mf" => SceneSpace::BLENDER,
            _ => SceneSpace::WGPU,
        };
        Pipeline::realtime_quality().with_target_space(space)
    });
    let gltf_output =
        export.is_some_and(|settings| matches!(settings.format.as_str(), "glb" | "gltf"));
    match config.target_space.as_str() {
        // The glTF exporter handles unspecified conventions under its loss policy.
        "gltf" if !gltf_output => pipeline = pipeline.for_gltf(),
        "wgpu" => pipeline = pipeline.for_wgpu(),
        "vulkan" => pipeline = pipeline.for_vulkan(),
        "opengl" => pipeline = pipeline.for_opengl(),
        "directx" => pipeline = pipeline.for_directx(),
        "unity" => pipeline = pipeline.for_unity(),
        "unreal" => pipeline = pipeline.for_unreal(),
        "blender" => pipeline = pipeline.for_blender(),
        _ => {}
    }

    let mut flags = PostProcessFlags::empty();
    let need_triangulate = config.triangulate
        || config.generate_tangents
        || config.optimize_gpu
        || config.simplify_ratio < 0.999;

    if need_triangulate {
        flags |= PostProcessFlags::TRIANGULATE;
    }
    if config.generate_normals {
        flags |= PostProcessFlags::GENERATE_NORMALS;
    }
    if config.generate_tangents {
        flags |= PostProcessFlags::GENERATE_TANGENTS;
    }
    if config.limit_bone_weights {
        flags |= PostProcessFlags::LIMIT_BONE_WEIGHTS;
    }
    if config.pretransform_vertices {
        flags |= PostProcessFlags::PRE_TRANSFORM_VERTICES;
    }
    if config.optimize_gpu || web_preset.is_some() {
        flags |= PostProcessFlags::OPTIMIZE_VERTEX_CACHE
            | PostProcessFlags::OPTIMIZE_OVERDRAW
            | PostProcessFlags::OPTIMIZE_VERTEX_FETCH;
    }
    if web_preset.is_some() {
        flags |= PostProcessFlags::REMOVE_REDUNDANT_MATERIALS
            | PostProcessFlags::OPTIMIZE_GRAPH
            | PostProcessFlags::OPTIMIZE_MESHES;
    }
    if !flags.is_empty() {
        pipeline = pipeline.with_flags(flags);
    }

    if config.simplify_ratio < 0.999 {
        let ratio = config.simplify_ratio.clamp(0.05, 1.0);
        let simplify = SimplifyMesh::new(ratio)
            .with_lock_borders(config.lock_borders)
            .with_preserve_seams(config.preserve_seams);
        pipeline = pipeline
            .with_flags(PostProcessFlags::REMOVE_DEGENERATES)
            .with_simplify(simplify);
    }

    if let Some(transcoder) = transcoder {
        pipeline = pipeline.with(
            transcoder
                .into_pass()
                .with_max_output_bytes(64 * 1024 * 1024),
        );
    }

    let mut scene = original.clone();
    let mut ctx = PassContext::new();
    pipeline
        .run_with(&mut scene, &mut ctx)
        .map_err(|err| format!("postprocess pipeline failed: {err}"))?;

    let after_counts = super::inspect::scene_counts(&scene);
    let after_image_bytes = total_image_bytes(&scene);
    let diagnostics = ctx
        .diagnostics()
        .iter()
        .map(|d| diagnostic_dto(d))
        .collect();

    Ok((
        scene,
        PipelineSummaryDto {
            before_triangles: before_counts.triangles,
            after_triangles: after_counts.triangles,
            before_vertices: before_counts.vertices,
            after_vertices: after_counts.vertices,
            before_image_bytes,
            after_image_bytes,
            diagnostics,
        },
    ))
}

fn texture_transcoder(
    config: &PipelineConfig,
    export: Option<&ExportConfig>,
    web_preset: bool,
) -> Result<Option<TextureTranscoder>, String> {
    let gltf = export.is_some_and(|settings| matches!(settings.format.as_str(), "glb" | "gltf"));
    let max_size = config.max_texture_size.or(web_preset.then_some(2048));
    if config.texture_target == "ktx2_uastc" && max_size.is_some_and(|size| size < 4) {
        return Err("maximum texture size for KTX2 must be at least 4 pixels".into());
    }
    if max_size == Some(0) {
        return Err("maximum texture size must be positive".into());
    }
    let target = match config.texture_target.as_str() {
        "auto" if web_preset && gltf => "web",
        // The standard preview GLB uses browser-native raster textures.
        "ktx2_uastc" if export.is_none() => "preserve",
        "auto" => "preserve",
        explicit => explicit,
    };
    if export.is_some() && !gltf && matches!(target, "webp" | "web" | "ktx2_uastc") {
        return Err("Web, WebP, and KTX2 texture output requires glTF or GLB".into());
    }
    let transcoder = match target {
        "preserve" if max_size.is_none() => return Ok(None),
        "preserve" => TextureTranscoder::preserve(),
        "png" => TextureTranscoder::png().with_native_passthrough(false),
        "jpeg" => TextureTranscoder::jpeg(),
        "webp" => TextureTranscoder::webp(),
        "web" => TextureTranscoder::web(),
        "ktx2_uastc" => {
            let transcoder = match config.ktx2_supercompression {
                Ktx2Compression::None => TextureTranscoder::ktx2_uastc(),
                Ktx2Compression::Zstd => TextureTranscoder::ktx2_uastc_zstd(),
            };
            transcoder.with_mipmaps(config.ktx2_mipmaps.unwrap_or(web_preset))
        }
        other => return Err(format!("unsupported texture target: {other}")),
    };
    Ok(Some(
        transcoder
            .with_max_dimension(max_size)
            .with_limits(browser_decode_limits()),
    ))
}

/// Generates a browser-displayable standard GLB for the Three.js viewport.
pub fn build_preview_glb(scene: &Scene) -> Result<Vec<u8>, String> {
    let mut preview = scene.clone();

    let prep = Pipeline::from_flags(
        PostProcessFlags::TRIANGULATE | PostProcessFlags::CONVERT_MATERIALS_TO_METALLIC_ROUGHNESS,
    )
    .for_gltf();
    let _ = prep.run(&mut preview);

    let img_pipe = Pipeline::new().with(
        TextureTranscoder::png()
            .with_limits(browser_decode_limits())
            .with_native_passthrough(true)
            .into_pass(),
    );
    let _ = img_pipe.run(&mut preview);

    let retain = preview_attachment_mask(&preview);
    for instance in &mut preview.mesh_instances {
        if retain.get(instance.node.index()) == Some(&false) {
            // An empty placement list keeps the mesh from being exported as an unplaced root.
            instance.instance_transforms = Some(Vec::new());
        }
    }
    for (node, retain) in preview.nodes.iter_mut().zip(retain) {
        if !retain {
            node.lights.clear();
        }
    }

    for clip in &mut preview.animations {
        let mut extras = match clip.metadata.remove("extras") {
            Some(MetadataValue::Map(extras)) => extras,
            _ => Default::default(),
        };
        extras.insert(
            "baoziPreviewDuration".into(),
            MetadataValue::Float(clip.duration),
        );
        let omitted = clip.channels.iter().filter(|channel| {
            matches!(&channel.target, AnimationTarget::Pointer(path) if GltfAnimationPointer::parse(path).is_none())
        }).count();
        extras.insert(
            "baoziPreviewOmittedPointerTracks".into(),
            MetadataValue::Uint(omitted as u64),
        );
        clip.metadata
            .insert("extras".into(), MetadataValue::Map(extras));
    }

    expand_reflected_preview_instances(&mut preview);

    let options = ExportOptions::default()
        .with_mode(ExportMode::Lenient)
        .with_option(GltfCompression::None);
    let (bytes, _) = Exporter::default()
        .export_to_bytes_with("preview.glb", &preview, &options)
        .map_err(|err| format!("preview GLB generation failed: {err}"))?;
    Ok(bytes)
}

fn expand_reflected_preview_instances(scene: &mut Scene) {
    let mut skinned_expansions = Vec::new();
    for index in 0..scene.mesh_instances.len() {
        let is_skinned = scene.mesh_instances[index].skin.is_some();
        let Some(transforms) = scene.mesh_instances[index].instance_transforms.as_mut() else {
            continue;
        };
        if !transforms
            .iter()
            .any(|local| local.to_matrix().determinant3x3_f64() < 0.0)
        {
            continue;
        }
        if !is_skinned {
            // Non-TRS unskinned batches expand into ordinary glTF child nodes so Three.js
            // selects front-face winding per node instead of sharing one InstancedMesh culling mode.
            for local in transforms.iter_mut() {
                *local = AuthoredTransform::Matrix(local.to_matrix());
            }
        } else {
            let expanded = std::mem::take(transforms);
            let source_id = MeshInstanceId(index as u32);
            let source = scene.mesh_instances[index].clone();
            skinned_expansions.push((source_id, source, expanded));
        }
    }
    for (source_id, source, transforms) in skinned_expansions {
        let owner = source.node;
        let owner_weights_pointer = format!("/nodes/{}/weights", owner.index());
        let mut children = Vec::with_capacity(transforms.len());
        for local in transforms {
            let mut node = Node::new();
            node.transform = local;
            let Ok(child) = scene.add_child_node(owner, node) else {
                continue;
            };
            let Ok(instance_id) = scene.add_mesh_instance(child, source.mesh) else {
                continue;
            };
            scene[instance_id].skin = source.skin;
            scene[instance_id].morph_weights = source.morph_weights.clone();
            scene[instance_id].metadata = source.metadata.clone();
            children.push((child, instance_id));
        }
        if !children.is_empty() {
            for clip in &mut scene.animations {
                let mut cloned = Vec::new();
                for channel in &clip.channels {
                    match &channel.target {
                        AnimationTarget::MeshInstanceMorphWeights(id) if *id == source_id => {
                            for &(_, instance_id) in &children {
                                let mut next = channel.clone();
                                next.target =
                                    AnimationTarget::MeshInstanceMorphWeights(instance_id);
                                cloned.push(next);
                            }
                        }
                        AnimationTarget::SparseMorphWeight {
                            instance,
                            target_index,
                        } if *instance == source_id => {
                            for &(_, instance_id) in &children {
                                let mut next = channel.clone();
                                next.target = AnimationTarget::SparseMorphWeight {
                                    instance: instance_id,
                                    target_index: *target_index,
                                };
                                cloned.push(next);
                            }
                        }
                        AnimationTarget::Pointer(path) if path == &owner_weights_pointer => {
                            for &(child, _) in &children {
                                let mut next = channel.clone();
                                next.target = AnimationTarget::Pointer(format!(
                                    "/nodes/{}/weights",
                                    child.index()
                                ));
                                cloned.push(next);
                            }
                        }
                        _ => {}
                    }
                }
                clip.channels.extend(cloned);
            }
        }
    }
}

fn preview_attachment_mask(scene: &Scene) -> Vec<bool> {
    let mut retain = scene.compute_effective_visibility();
    let mut pending: Vec<_> = scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .filter_map(|channel| {
            let AnimationTarget::Pointer(path) = &channel.target else {
                return None;
            };
            let pointer = GltfAnimationPointer::parse(path)?;
            match pointer.host() {
                GltfPointerHost::Node(node) if pointer.is_bool() => Some(node),
                _ => None,
            }
        })
        .collect();
    let mut visited = vec![false; retain.len()];
    while let Some(id) = pending.pop() {
        let Some(node) = scene.node(id) else {
            continue;
        };
        if std::mem::replace(&mut visited[id.index()], true) {
            continue;
        }
        retain[id.index()] = true;
        pending.extend(node.children.iter().copied());
    }
    retain
}

pub fn export_scene(
    original: &Scene,
    stem: &str,
    pipe: &PipelineConfig,
    export: &ExportConfig,
) -> Result<ExportOutput, String> {
    if matches!(export.format.as_str(), "glb" | "gltf")
        && !matches!(pipe.target_space.as_str(), "preserve" | "gltf")
    {
        return Err(
            "glTF and GLB outputs use glTF conventions. Choose Auto or glTF as the Target Space."
                .into(),
        );
    }
    let (processed, pipeline_summary) = run_pipeline_for_export(original, pipe, Some(export))?;
    let mode = if export.strict {
        ExportMode::Strict
    } else {
        ExportMode::Lenient
    };

    let clean_stem = sanitize_stem(stem);
    let (primary_name, mime_type, options) = match export.format.as_str() {
        "glb" | "gltf" => {
            let compression = match export.gltf_compression.as_str() {
                "meshopt" => GltfCompression::Meshopt,
                "quantized" => GltfCompression::Quantized,
                "auto" if export.preset == ExportPreset::Web => GltfCompression::Meshopt,
                "auto" | "none" => GltfCompression::None,
                other => return Err(format!("unsupported glTF compression: {other}")),
            };
            let options = ExportOptions::default()
                .with_mode(mode)
                .with_option(compression);
            if export.format == "glb" {
                (
                    format!("{clean_stem}.glb"),
                    "model/gltf-binary".to_owned(),
                    options,
                )
            } else {
                (
                    format!("{clean_stem}.gltf"),
                    "model/gltf+json".to_owned(),
                    options.with_option(GltfBufferLayout::Embedded),
                )
            }
        }
        "usdz" => (
            format!("{clean_stem}.usdz"),
            "model/vnd.usdz+zip".to_owned(),
            ExportOptions::default()
                .with_mode(mode)
                .with_option(UsdExportOptions::new(UsdEncoding::Usdz)),
        ),
        "usda" => (
            format!("{clean_stem}.usda"),
            "text/plain;charset=utf-8".to_owned(),
            ExportOptions::default()
                .with_mode(mode)
                .with_option(UsdExportOptions::new(UsdEncoding::Usda)),
        ),
        "usdc" => (
            format!("{clean_stem}.usdc"),
            "application/octet-stream".to_owned(),
            ExportOptions::default()
                .with_mode(mode)
                .with_option(UsdExportOptions::new(UsdEncoding::Usdc)),
        ),
        "obj" => (
            format!("{clean_stem}.obj"),
            "text/plain;charset=utf-8".to_owned(),
            ExportOptions::default().with_mode(mode),
        ),
        "stl" => (
            format!("{clean_stem}.stl"),
            "model/stl".to_owned(),
            ExportOptions::default().with_mode(mode),
        ),
        "ply" => (
            format!("{clean_stem}.ply"),
            "application/octet-stream".to_owned(),
            ExportOptions::default().with_mode(mode),
        ),
        "3mf" => (
            format!("{clean_stem}.3mf"),
            "model/3mf".to_owned(),
            ExportOptions::default().with_mode(mode),
        ),
        other => return Err(format!("unsupported export format: {other}")),
    };

    let (assets, report) = Exporter::default()
        .export_to_memory_with(&primary_name, &processed, &options)
        .map_err(|err| format!("export failed: {err}"))?;

    let sidecar_count = assets.sidecars.len();
    let (filename, final_mime, bytes, packaged_as_zip) = if assets.sidecars.is_empty() {
        (assets.primary_name, mime_type, assets.primary, false)
    } else {
        let mut entries: Vec<(&str, &[u8])> = Vec::with_capacity(1 + sidecar_count);
        entries.push((&assets.primary_name, &assets.primary));
        for (name, data) in &assets.sidecars {
            entries.push((name, data));
        }
        let zipped = write_stored_zip(&entries);
        (
            format!("{clean_stem}-{}.zip", export.format),
            "application/zip".to_owned(),
            zipped,
            true,
        )
    };

    let diagnostics = report
        .diagnostics
        .iter()
        .map(|d| diagnostic_dto(d))
        .collect();

    Ok(ExportOutput {
        meta: ExportResultMetaDto {
            filename,
            mime_type: final_mime,
            byte_len: bytes.len(),
            sidecar_count,
            packaged_as_zip,
            format_id: report.format.id.to_owned(),
            diagnostics,
            pipeline: pipeline_summary,
        },
        bytes,
    })
}

fn sanitize_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("scene");
    let stem = base
        .rsplit_once('.')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
        .unwrap_or(base);
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "baozi_scene".into()
    } else {
        cleaned
    }
}
