mod presets;

use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;

use baozi::export::formats::gltf::{GltfBufferLayout, GltfCompression, GltfImageLayout};
use baozi::export::formats::{ply::PlyEncoding, stl::StlEncoding};
use baozi::export::{ExportMode, Exporter, SidecarPolicy};
use baozi::formats::gltf::{GltfOptions, GltfSceneSelection};
use baozi::postprocess::{
    NormalizeAnchor, NormalizeScene, PassContext, PostProcessError, PostProcessPass,
    PostProcessProgress,
};
use baozi::{CancellationToken, ImportLimits, Scene, SceneSpace};
use clap::{Args, ValueEnum};

use self::presets::{Compression, Preset, PresetOptions, Supercompression, TextureFormat};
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
    /// Move the center of the base-pose bounds to the origin.
    #[arg(long, conflicts_with = "ground")]
    center: bool,
    /// Center across the ground plane and place the lowest side on it along the scene's up axis.
    #[arg(long)]
    ground: bool,
    /// Resize the longest side of the base-pose bounds in scene units.
    #[arg(long, value_name = "EXTENT", value_parser = positive_extent, allow_negative_numbers = true)]
    normalize_extent: Option<f32>,
    /// Geometry and texture processing preset.
    #[arg(long, value_enum, default_value_t = Preset::None)]
    preset: Preset,
    /// Reflect V when postprocessing does not set a target UV origin.
    #[arg(long)]
    flip_uvs: bool,
    /// Optimize materials, hierarchy, draw order, and vertex locality. Use --optimize=false to disable.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    optimize: Option<bool>,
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
    #[arg(long, value_enum)]
    compress: Option<Compression>,
    /// Texture encoding before export. Web, WebP, and KTX2 require glTF or GLB.
    #[arg(long, value_enum)]
    texture_format: Option<TextureFormat>,
    /// Generate a full KTX2 mip chain down to 1x1. Use --mipmaps=false for the base level only.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    mipmaps: Option<bool>,
    /// Maximum output texture width or height in pixels. KTX2 requires at least 4.
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(1..))]
    max_texture_size: Option<u32>,
    /// Supercompression for KTX2 textures. Defaults to zstd for KTX2.
    #[arg(long, value_enum)]
    ktx2_supercompression: Option<Supercompression>,
    /// JPEG quality from 1 to 100 when encoding or resizing JPEG textures. Defaults to 85.
    #[arg(long, value_name = "QUALITY", value_parser = clap::value_parser!(u8).range(1..=100))]
    jpeg_quality: Option<u8>,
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
    /// Maximum number of bytes in one input, embedded resource, or encoded texture source.
    #[arg(long)]
    max_file_bytes: Option<u64>,
    /// Maximum cumulative import bytes and ceiling for per-image texture decoding.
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

impl From<&Limits> for ImportLimits {
    fn from(overrides: &Limits) -> Self {
        let defaults = Self::default();
        defaults
            .with_max_file_bytes(overrides.max_file_bytes.unwrap_or(defaults.max_file_bytes))
            .with_max_total_bytes(
                overrides
                    .max_total_bytes
                    .unwrap_or(defaults.max_total_bytes),
            )
            .with_max_vertices(overrides.max_vertices.unwrap_or(defaults.max_vertices))
            .with_max_indices(overrides.max_indices.unwrap_or(defaults.max_indices))
            .with_max_meshes(overrides.max_meshes.unwrap_or(defaults.max_meshes))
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

impl From<Buffer> for GltfBufferLayout {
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

impl From<Images> for GltfImageLayout {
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

    fn normalization(&self) -> Option<NormalizeCoordinates> {
        let anchor = if self.center {
            NormalizeAnchor::Center
        } else if self.ground {
            NormalizeAnchor::GroundOnUpAxis
        } else {
            NormalizeAnchor::None
        };
        let pass = NormalizeScene::new(anchor);
        if let Some(extent) = self.normalize_extent {
            Some(NormalizeCoordinates(pass.with_target_extent(extent)))
        } else {
            (anchor != NormalizeAnchor::None).then_some(NormalizeCoordinates(pass))
        }
    }

    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        let options = PresetOptions::resolve(self);
        if options.gltf_output {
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
        } else if options.texture_format.requires_gltf() {
            return Err("Web, WebP, and KTX2 texture formats require .gltf or .glb output.");
        } else if !matches!(options.compress, Compression::None)
            || !matches!(self.gltf_buffer, Buffer::Embedded)
            || !matches!(self.gltf_images, Images::Embedded)
        {
            return Err("Compression and glTF resource placement require .gltf or .glb output.");
        }
        options.check_texture_flags(self)?;
        if self.stl_ascii && !self.writes("stl") {
            return Err("--stl-ascii requires .stl output.");
        }
        if self.ply_ascii && !self.writes("ply") {
            return Err("--ply-ascii requires .ply output.");
        }
        Ok(())
    }

    pub(crate) fn run(
        self,
        cancellation: &CancellationToken,
        stdout: &mut impl Write,
        stderr: &mut impl Write,
    ) -> Result<(), Box<dyn Error>> {
        let options = PresetOptions::resolve(&self);
        let limits = ImportLimits::from(&self.limits);
        let pipeline = options.pipeline(&self, limits);
        let mut importer = importer(self.strict, cancellation).with_limits(limits);
        if let Some(index) = self.scene {
            importer = importer.with_option(
                GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(index)),
            );
        }
        if self.progress {
            importer =
                importer.with_progress(|event| progress("import", event.stage, event.fraction));
        }
        let mut imported = read(&importer, &self.input, stderr)?;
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
            .with_option(GltfBufferLayout::from(self.gltf_buffer))
            .with_option(GltfCompression::from(options.compress))
            .with_option(GltfImageLayout::from(self.gltf_images));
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

struct NormalizeCoordinates(NormalizeScene);

impl PostProcessPass for NormalizeCoordinates {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        self.0.validate(scene)
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        // The CLI requests a resize in the output coordinate units.
        let unit = scene.space.unit_scale_to_meters.take();
        let result = self.0.run(scene, context);
        scene.space.unit_scale_to_meters = unit;
        result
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

fn positive_extent(value: &str) -> Result<f32, &'static str> {
    value
        .parse::<f32>()
        .ok()
        .filter(|extent| extent.is_finite() && *extent > 0.0)
        .ok_or("expected a finite positive extent")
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
