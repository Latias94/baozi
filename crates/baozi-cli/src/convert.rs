use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;

use baozi::export::formats::gltf::{GltfBuffer, GltfCompression, GltfImageStorage};
use baozi::export::formats::{ply::PlyEncoding, stl::StlEncoding};
use baozi::export::{ExportMode, Exporter, SidecarPolicy};
use baozi::formats::gltf::{GltfOptions, GltfSceneSelection};
use baozi::image_codec::TextureTranscoder;
use baozi::postprocess::{PassContext, PostProcessProgress, SimplifyMesh};
use baozi::{CancellationToken, ImportLimits, Pipeline, PostProcessFlags, SceneSpace};
use clap::{Args, ValueEnum};

use crate::{bake, finite_seconds, importer, read, write_import_diagnostics};

#[derive(Args)]
pub(crate) struct Convert {
    #[arg(value_name = "IN")]
    input: PathBuf,
    /// Output asset. Supports glTF, GLB, OBJ, PLY, STL, 3MF, USDA, USDC, and USDZ.
    #[arg(value_name = "OUT")]
    output: PathBuf,
    /// Target scene conventions before export. glTF and GLB accept only `gltf`.
    ///
    /// For glTF and GLB, `gltf` is equivalent to omitting this option.
    #[arg(long, value_enum)]
    space: Option<Space>,
    /// Target length unit. glTF and GLB use meters.
    #[arg(long, value_enum)]
    unit: Option<Unit>,
    /// Geometry processing preset.
    #[arg(long, value_enum, default_value_t = Preset::None)]
    preset: Preset,
    /// Reflect V when postprocessing does not set a target UV origin.
    #[arg(long)]
    flip_uvs: bool,
    /// Optimize materials, hierarchy, draw order, and vertex locality.
    #[arg(long)]
    optimize: bool,
    /// Import using Baozi's strict mode.
    #[arg(long)]
    strict: bool,
    /// Warn about export representation losses (lenient) or reject them (strict).
    #[arg(long, value_enum, default_value_t = LossPolicy::Lenient)]
    loss_policy: LossPolicy,
    /// Zero-based index of the glTF source scene.
    #[arg(long)]
    scene: Option<usize>,
    /// Geometry encoding for glTF or GLB.
    #[arg(long, value_enum, default_value_t = Compression::None)]
    compress: Compression,
    /// Texture encoding to apply before export. WebP and KTX2 require glTF or GLB.
    #[arg(long, value_enum, default_value_t = TextureFormat::Preserve)]
    texture_format: TextureFormat,
    /// Generate a full mip chain down to 1x1. Requires --texture-format ktx2.
    #[arg(long)]
    mipmaps: bool,
    /// Target fraction of triangles to keep, from 0 to 1.
    #[arg(long, value_parser = simplify_ratio)]
    simplify: Option<f32>,
    /// Sample the first animation at this time in seconds and write a static pose.
    #[arg(long, value_parser = finite_seconds, allow_negative_numbers = true)]
    bake_frame: Option<f64>,
    /// Buffer placement for .gltf output. GLB stores its buffer in a binary chunk.
    #[arg(long, value_enum, default_value_t = Buffer::Embedded)]
    gltf_buffer: Buffer,
    /// Image placement for glTF or GLB output.
    #[arg(long, value_enum, default_value_t = Images::Embedded)]
    gltf_images: Images,
    /// Write text STL instead of binary STL.
    #[arg(long)]
    stl_ascii: bool,
    /// Write text PLY instead of binary PLY.
    #[arg(long)]
    ply_ascii: bool,
    /// Allow replacement of conflicting regular sidecar files.
    #[arg(long)]
    overwrite: bool,
    /// Report stage progress to stderr.
    #[arg(long)]
    progress: bool,
    #[command(flatten)]
    limits: Limits,
}

#[derive(Args)]
struct Limits {
    /// Maximum number of bytes in one input or embedded resource.
    #[arg(long)]
    max_file_bytes: Option<u64>,
    /// Maximum cumulative input and decoder bytes.
    #[arg(long)]
    max_total_bytes: Option<u64>,
    /// Maximum number of vertices in the imported or baked scene.
    #[arg(long)]
    max_vertices: Option<usize>,
    /// Maximum number of explicit indices in the imported or baked scene.
    #[arg(long)]
    max_indices: Option<usize>,
    /// Maximum number of meshes in the imported or baked scene.
    #[arg(long)]
    max_meshes: Option<usize>,
}

impl From<Limits> for ImportLimits {
    fn from(overrides: Limits) -> Self {
        let defaults = Self::default();
        Self {
            max_file_bytes: overrides.max_file_bytes.unwrap_or(defaults.max_file_bytes),
            max_total_bytes: overrides
                .max_total_bytes
                .unwrap_or(defaults.max_total_bytes),
            max_vertices: overrides.max_vertices.unwrap_or(defaults.max_vertices),
            max_indices: overrides.max_indices.unwrap_or(defaults.max_indices),
            max_meshes: overrides.max_meshes.unwrap_or(defaults.max_meshes),
            ..defaults
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Space {
    Wgpu,
    Vulkan,
    Opengl,
    Directx,
    Unity,
    Unreal,
    Gltf,
    Blender,
}

impl From<Space> for SceneSpace {
    fn from(space: Space) -> Self {
        match space {
            Space::Wgpu => Self::WGPU,
            Space::Vulkan => Self::VULKAN,
            Space::Opengl => Self::OPENGL,
            Space::Directx => Self::DIRECTX,
            Space::Unity => Self::UNITY,
            Space::Unreal => Self::UNREAL,
            Space::Gltf => Self::GLTF,
            Space::Blender => Self::BLENDER,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LossPolicy {
    Lenient,
    Strict,
}

impl From<LossPolicy> for ExportMode {
    fn from(policy: LossPolicy) -> Self {
        match policy {
            LossPolicy::Lenient => Self::Lenient,
            LossPolicy::Strict => Self::Strict,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Preset {
    None,
    Fast,
    Quality,
    Max,
    Gpu,
}

#[derive(Clone, Copy, ValueEnum)]
enum Compression {
    None,
    Quantize,
    Meshopt,
}

impl From<Compression> for GltfCompression {
    fn from(compression: Compression) -> Self {
        match compression {
            Compression::None => Self::None,
            Compression::Quantize => Self::Quantized,
            Compression::Meshopt => Self::Meshopt,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum TextureFormat {
    Preserve,
    Png,
    Webp,
    Ktx2,
}

#[derive(Clone, Copy, ValueEnum)]
enum Unit {
    Mm,
    Cm,
    M,
    In,
}

impl Unit {
    const fn meters(self) -> f64 {
        match self {
            Self::Mm => 0.001,
            Self::Cm => 0.01,
            Self::M => 1.0,
            Self::In => 0.0254,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Buffer {
    Auto,
    Embedded,
    Separate,
}

impl From<Buffer> for GltfBuffer {
    fn from(buffer: Buffer) -> Self {
        match buffer {
            Buffer::Auto => Self::Auto,
            Buffer::Embedded => Self::Embedded,
            Buffer::Separate => Self::Separate,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Images {
    Embedded,
    Separate,
}

impl From<Images> for GltfImageStorage {
    fn from(images: Images) -> Self {
        match images {
            Images::Embedded => Self::EmbeddedInBuffer,
            Images::Separate => Self::SeparateFiles,
        }
    }
}

impl Convert {
    fn writes(&self, extension: &str) -> bool {
        self.output
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(extension))
    }

    fn is_gltf_output(&self) -> bool {
        self.writes("gltf") || self.writes("glb")
    }

    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        if self.mipmaps && !matches!(self.texture_format, TextureFormat::Ktx2) {
            return Err("--mipmaps requires --texture-format ktx2.");
        }
        if self.is_gltf_output() {
            if !matches!(self.space, None | Some(Space::Gltf)) {
                return Err(
                    "glTF and GLB outputs use glTF conventions. Omit --space or use --space gltf.",
                );
            }
            if !matches!(self.unit, None | Some(Unit::M)) {
                return Err("glTF and GLB use meters. Omit --unit or use --unit m.");
            }
            if self.writes("glb") && matches!(self.gltf_buffer, Buffer::Separate) {
                return Err("A separate glTF buffer requires .gltf output.");
            }
        } else if matches!(
            self.texture_format,
            TextureFormat::Webp | TextureFormat::Ktx2
        ) {
            return Err("WebP and KTX2 texture formats require .gltf or .glb output.");
        } else if !matches!(self.compress, Compression::None)
            || !matches!(self.gltf_buffer, Buffer::Embedded)
            || !matches!(self.gltf_images, Images::Embedded)
        {
            return Err("Compression and glTF resource placement require .gltf or .glb output.");
        }
        if self.stl_ascii && !self.writes("stl") {
            return Err("--stl-ascii requires .stl output.");
        }
        if self.ply_ascii && !self.writes("ply") {
            return Err("--ply-ascii requires .ply output.");
        }
        Ok(())
    }

    fn pipeline(&self) -> Option<Pipeline> {
        use PostProcessFlags as Flags;

        let gltf_output = self.is_gltf_output();
        let gpu_space =
            if gltf_output || ["usda", "usdc", "usdz"].iter().any(|ext| self.writes(ext)) {
                SceneSpace::GLTF
            } else if self.writes("3mf") {
                SceneSpace::BLENDER
            } else {
                SceneSpace::WGPU
            };
        let mut target_space = self.space.filter(|_| !gltf_output).map(SceneSpace::from);
        if !gltf_output && let Some(unit) = self.unit {
            target_space
                .get_or_insert(match self.preset {
                    Preset::Gpu => gpu_space,
                    _ => SceneSpace::UNKNOWN,
                })
                .unit_scale_to_meters = Some(unit.meters());
        }
        let mut flags = Flags::empty();
        flags.set(Flags::FLIP_UVS, self.flip_uvs);
        if self.optimize {
            flags.insert(
                Flags::REMOVE_REDUNDANT_MATERIALS
                    | Flags::OPTIMIZE_GRAPH
                    | Flags::OPTIMIZE_MESHES
                    | Flags::OPTIMIZE_VERTEX_CACHE
                    | Flags::OPTIMIZE_OVERDRAW
                    | Flags::OPTIMIZE_VERTEX_FETCH,
            );
        }
        flags.set(
            Flags::TRIANGULATE,
            self.simplify.is_some()
                || self.optimize && (gltf_output || self.writes("stl") || self.writes("3mf")),
        );
        let transcoder = match self.texture_format {
            TextureFormat::Preserve => None,
            TextureFormat::Png => Some(TextureTranscoder::png().with_native_passthrough(false)),
            TextureFormat::Webp => Some(TextureTranscoder::webp()),
            TextureFormat::Ktx2 => Some(TextureTranscoder::ktx2_uastc().with_mipmaps(self.mipmaps)),
        };
        let mut pipeline = match self.preset {
            Preset::None if flags.is_empty() && target_space.is_none() && transcoder.is_none() => {
                return None;
            }
            Preset::None => Pipeline::new(),
            Preset::Fast => Pipeline::realtime_fast(),
            Preset::Quality => Pipeline::realtime_quality(),
            Preset::Max => Pipeline::max_quality(),
            Preset::Gpu => Pipeline::for_gpu(target_space.take().unwrap_or(gpu_space)),
        }
        .with_flags(flags);
        if let Some(ratio) = self.simplify {
            pipeline = if ratio == 0.0 {
                pipeline.with_simplify(SimplifyMesh {
                    target_triangles: Some(0),
                    ..SimplifyMesh::default()
                })
            } else {
                pipeline.with_simplify_ratio(ratio)
            };
        }
        if let Some(space) = target_space {
            pipeline = pipeline.with_target_space(space);
        }
        if let Some(transcoder) = transcoder {
            pipeline = pipeline.with(transcoder.into_pass());
        }
        Some(pipeline)
    }

    pub(crate) fn run(
        self,
        cancellation: &CancellationToken,
        stdout: &mut impl Write,
        stderr: &mut impl Write,
    ) -> Result<(), Box<dyn Error>> {
        let pipeline = self.pipeline();
        let limits = self.limits.into();
        let mut importer = importer(self.strict, cancellation).with_limits(limits);
        if let Some(index) = self.scene {
            importer = importer.with_option(GltfOptions {
                scene_selection: GltfSceneSelection::Index(index),
                ..GltfOptions::default()
            });
        }
        if self.progress {
            importer =
                importer.with_progress(|event| progress("import", event.stage, event.fraction));
        }
        let mut imported = read(&importer, &self.input)?;
        write_import_diagnostics(&imported.diagnostics, stderr)?;
        if self.scene.is_some() && imported.format.id != "gltf" {
            return Err("--scene requires a glTF, GLB, or VRM input".into());
        }

        if let Some(seconds) = self.bake_frame {
            if self.progress {
                progress("bake", "evaluate", None);
            }
            bake::bake(&mut imported.scene, seconds, limits, cancellation)
                .map_err(|error| format!("bake {}: {error}", self.input.display()))?;
            if self.progress {
                progress("bake", "complete", Some(1.0));
            }
        }

        if let Some(pipeline) = pipeline {
            let report = |event: PostProcessProgress<'_>| {
                progress("postprocess", event.pass, Some(event.fraction))
            };
            let mut context = PassContext::default().with_cancellation(cancellation.clone());
            if self.progress {
                context = context.with_progress(&report);
            }
            let result = pipeline.run_with(&mut imported.scene, &mut context);
            for diagnostic in context.diagnostics() {
                writeln!(stderr, "postprocess: {diagnostic}")?;
            }
            result.map_err(|error| format!("postprocess {}: {error}", self.input.display()))?;
        }

        let mut exporter = Exporter::default()
            .with_cancellation(cancellation.clone())
            .with_mode(self.loss_policy.into())
            .with_option(GltfBuffer::from(self.gltf_buffer))
            .with_option(GltfCompression::from(self.compress))
            .with_option(GltfImageStorage::from(self.gltf_images));
        if self.overwrite {
            exporter = exporter.with_option(SidecarPolicy::Overwrite);
        }
        if self.stl_ascii {
            exporter = exporter.with_option(StlEncoding::Ascii);
        }
        if self.ply_ascii {
            exporter = exporter.with_option(PlyEncoding::Ascii);
        }
        if self.progress {
            exporter =
                exporter.with_progress(|event| progress("export", event.stage, event.fraction));
        }
        let exported = exporter
            .export_to_file(&self.output, &imported.scene)
            .map_err(|error| format!("export {}: {error}", self.output.display()))?;
        for diagnostic in exported.diagnostics {
            writeln!(stderr, "export: {diagnostic}")?;
        }
        writeln!(
            stdout,
            "Wrote {} ({})",
            self.output.display(),
            exported.format.name
        )?;
        Ok(())
    }
}

fn progress(operation: &str, stage: &str, fraction: Option<f32>) {
    let stderr = io::stderr();
    let mut writer = stderr.lock();
    if let Some(fraction) = fraction {
        let _ = writeln!(
            writer,
            "progress: {operation} {stage} {:.0}%",
            fraction * 100.0
        );
    } else {
        let _ = writeln!(writer, "progress: {operation} {stage}");
    }
}

fn simplify_ratio(value: &str) -> Result<f32, &'static str> {
    let ratio = value
        .parse::<f32>()
        .map_err(|_| "expected a ratio between 0 and 1")?;
    if (0.0..=1.0).contains(&ratio) {
        Ok(ratio)
    } else {
        Err("expected a ratio between 0 and 1")
    }
}
