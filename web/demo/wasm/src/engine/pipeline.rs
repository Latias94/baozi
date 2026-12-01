use baozi::export::formats::{GltfBufferLayout, GltfCompression, UsdEncoding, UsdExportOptions};
use baozi::export::{ExportMode, ExportOptions, Exporter};
use baozi::image_codec::{DecodeLimits, TextureTranscoder};
use baozi::postprocess::{PassContext, Pipeline, PostProcessFlags, SimplifyMesh};
use baozi::scene::Scene;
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
    pub ktx2_mipmaps: bool,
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
            texture_target: "preserve".into(),
            ktx2_mipmaps: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    pub format: String,
    pub gltf_compression: String,
    pub strict: bool,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            format: "glb".into(),
            gltf_compression: "none".into(),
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
    let mut scene = original.clone();
    let before_counts = super::inspect::scene_counts(&scene);
    let before_image_bytes = total_image_bytes(&scene);

    let mut pipeline = Pipeline::new();
    match config.target_space.as_str() {
        "gltf" => pipeline = pipeline.for_gltf(),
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
    if config.optimize_gpu {
        flags |= PostProcessFlags::OPTIMIZE_VERTEX_CACHE
            | PostProcessFlags::OPTIMIZE_OVERDRAW
            | PostProcessFlags::OPTIMIZE_VERTEX_FETCH;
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

    match config.texture_target.as_str() {
        "png" => {
            let pass = TextureTranscoder::png()
                .with_limits(browser_decode_limits())
                .with_native_passthrough(false)
                .into_pass();
            pipeline = pipeline.with(pass);
        }
        "webp" => {
            let pass = TextureTranscoder::webp()
                .with_limits(browser_decode_limits())
                .into_pass();
            pipeline = pipeline.with(pass);
        }
        "ktx2_uastc" => {
            let pass = TextureTranscoder::ktx2_uastc()
                .with_limits(browser_decode_limits())
                .with_mipmaps(config.ktx2_mipmaps)
                .into_pass();
            pipeline = pipeline.with(pass);
        }
        _ => {}
    }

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

    let options = ExportOptions::default()
        .with_mode(ExportMode::Lenient)
        .with_option(GltfCompression::None);
    let (bytes, _) = Exporter::default()
        .export_to_bytes_with("preview.glb", &preview, &options)
        .map_err(|err| format!("preview GLB generation failed: {err}"))?;
    Ok(bytes)
}

pub fn export_scene(
    original: &Scene,
    stem: &str,
    pipe: &PipelineConfig,
    export: &ExportConfig,
) -> Result<ExportOutput, String> {
    let (processed, pipeline_summary) = run_pipeline(original, pipe)?;
    let mode = if export.strict {
        ExportMode::Strict
    } else {
        ExportMode::Lenient
    };

    let clean_stem = sanitize_stem(stem);
    let (primary_name, mime_type, options) = match export.format.as_str() {
        "glb" => {
            let compression = match export.gltf_compression.as_str() {
                "quantized" => GltfCompression::Quantized,
                "meshopt" => GltfCompression::Meshopt,
                _ => GltfCompression::None,
            };
            (
                format!("{clean_stem}.glb"),
                "model/gltf-binary".to_owned(),
                ExportOptions::default()
                    .with_mode(mode)
                    .with_option(compression),
            )
        }
        "gltf" => {
            let compression = match export.gltf_compression.as_str() {
                "quantized" => GltfCompression::Quantized,
                "meshopt" => GltfCompression::Meshopt,
                _ => GltfCompression::None,
            };
            (
                format!("{clean_stem}.gltf"),
                "model/gltf+json".to_owned(),
                ExportOptions::default()
                    .with_mode(mode)
                    .with_option(GltfBufferLayout::Embedded)
                    .with_option(compression),
            )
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
