use std::path::PathBuf;

use baozi::scene::ortho_camera::OrthoView;
use clap::Args;
use clap::builder::{StringValueParser, TypedValueParser};

use super::{
    Buffer, Compression, EngineTarget, Images, ImportArgs, LossPolicy, NormalHandedness, Preset,
    Space, Supercompression, TextureFormat, Unit, UsdPhysicsDialectArg, delivery, finite_seconds,
};

#[derive(Args)]
pub(crate) struct ConvertArgs {
    #[arg(value_name = "IN")]
    pub(crate) input: PathBuf,
    /// Output asset. Supports glTF, GLB, OBJ, PLY, STL, 3MF, USDA, USDC, USDZ, URDF, and MJCF.
    #[arg(value_name = "OUT")]
    pub(crate) output: PathBuf,
    /// Target scene conventions before export. glTF and GLB accept only `gltf`.
    ///
    /// For glTF and GLB, `gltf` is equivalent to omitting this option.
    #[arg(long, value_enum)]
    pub(crate) space: Option<Space>,
    /// Target length unit. glTF and GLB use meters.
    #[arg(long, value_enum)]
    pub(crate) unit: Option<Unit>,
    /// Move the center of the base-pose bounds to the origin.
    #[arg(long, conflicts_with = "ground")]
    pub(crate) center: bool,
    /// Center across the ground plane and place the lowest side on it along the scene's up axis.
    #[arg(long)]
    pub(crate) ground: bool,
    /// Resize the longest side of the base-pose bounds in scene units.
    #[arg(long, value_name = "EXTENT", value_parser = positive_extent, allow_negative_numbers = true)]
    pub(crate) normalize_extent: Option<f32>,
    /// Geometry and texture processing preset.
    #[arg(long, value_enum, default_value_t = Preset::None)]
    pub(crate) preset: Preset,
    /// Apply the engine's delivery profile, including geometry and texture conditioning.
    #[arg(long, value_enum)]
    pub(crate) target: Option<EngineTarget>,
    /// Convert tangent-space normal maps to the selected Y convention.
    #[arg(long, value_enum)]
    pub(crate) normal_handedness: Option<NormalHandedness>,
    #[command(flatten)]
    pub(crate) uv: delivery::UvPackArgs,
    #[command(flatten)]
    pub(crate) spatial: delivery::SpatialDeliveryArgs,
    /// Physics schema used to encode OpenUSD mimic joints.
    #[arg(long, value_enum, default_value = "core")]
    pub(crate) usd_physics_dialect: UsdPhysicsDialectArg,
    /// Reflect V when postprocessing does not set a target UV origin.
    #[arg(long)]
    pub(crate) flip_uvs: bool,
    /// Optimize materials, hierarchy, draw order, and vertex locality. Use --optimize=false to disable.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub(crate) optimize: Option<bool>,
    /// Warn about export representation losses (lenient) or reject them (strict).
    #[arg(long, value_enum, default_value_t = LossPolicy::Lenient)]
    pub(crate) loss_policy: LossPolicy,
    /// Select the zero-based source scene in a glTF, GLB, or VRM asset.
    #[arg(long, value_name = "INDEX")]
    pub(crate) scene: Option<usize>,
    /// Geometry encoding for glTF or GLB.
    #[arg(long, value_enum)]
    pub(crate) compress: Option<Compression>,
    /// Texture encoding before export. Web, WebP, and KTX2 require glTF or GLB.
    #[arg(long, value_enum)]
    pub(crate) texture_format: Option<TextureFormat>,
    /// Generate a full KTX2 mip chain down to 1x1. Use --mipmaps=false for the base level only.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub(crate) mipmaps: Option<bool>,
    /// Maximum output texture width or height in pixels. KTX2 requires at least 4.
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) max_texture_size: Option<u32>,
    /// Supercompression for KTX2 textures. Defaults to zstd for KTX2.
    #[arg(long, value_enum)]
    pub(crate) ktx2_supercompression: Option<Supercompression>,
    /// JPEG quality from 1 to 100 when encoding or resizing JPEG textures. Defaults to 85.
    #[arg(long, value_name = "QUALITY", value_parser = clap::value_parser!(u8).range(1..=100))]
    pub(crate) jpeg_quality: Option<u8>,
    /// Target fraction of triangles to keep, from 0 to 1.
    #[arg(long, value_parser = simplify_ratio)]
    pub(crate) simplify: Option<f32>,
    /// Project a PNG, JPEG, or WebP albedo image from front, back, left, right, top, or bottom.
    /// Use grid4 for a 2x2 sheet ordered front, left, back, right from top left in row order.
    #[arg(long, value_name = "VIEW=PATH", value_parser = projection_input())]
    pub(crate) project_albedo: Vec<ProjectionInput>,
    /// Project a camera-space normal image for a view with albedo. Also accepts grid4.
    #[arg(long, value_name = "VIEW=PATH", value_parser = projection_input())]
    pub(crate) project_normal: Vec<ProjectionInput>,
    /// Project roughness from the green channel for a view with albedo. Also accepts grid4.
    #[arg(long, value_name = "VIEW=PATH", value_parser = projection_input())]
    pub(crate) project_roughness: Vec<ProjectionInput>,
    /// Square projection atlas size in pixels, from 128 to 4096 [default: 1024].
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(128..=4096))]
    pub(crate) project_resolution: Option<u32>,
    /// Sample an animation at this time in seconds and write a static pose.
    #[arg(long, value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) bake_frame: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP", requires = "bake_frame")]
    pub(crate) bake_clip: Option<String>,
    /// Buffer placement for .gltf output. GLB stores its buffer in a binary chunk.
    #[arg(long, value_enum, default_value_t = Buffer::Embedded)]
    pub(crate) gltf_buffer: Buffer,
    /// Image placement for glTF or GLB output.
    #[arg(long, value_enum, default_value_t = Images::Embedded)]
    pub(crate) gltf_images: Images,
    /// Write text STL instead of binary STL.
    #[arg(long)]
    pub(crate) stl_ascii: bool,
    /// Write text PLY instead of binary PLY.
    #[arg(long)]
    pub(crate) ply_ascii: bool,
    /// Allow replacement of conflicting regular sidecar files.
    #[arg(short = 'f', long)]
    pub(crate) overwrite: bool,
    /// Encode and validate the export in memory without writing any files.
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Worker threads for import and postprocessing. Use 0 for automatic or 1 for serial.
    #[arg(long, value_name = "N", default_value_t = 1)]
    pub(crate) threads: usize,
    /// Report stage progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    /// Write one conversion report to stdout as JSON.
    #[arg(long)]
    pub(crate) json: bool,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectionInput {
    pub(crate) view: ProjectionInputView,
    pub(crate) path: PathBuf,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ProjectionInputView {
    Single(OrthoView),
    Grid4,
}

impl ProjectionInputView {
    pub(crate) fn views(&self) -> &[OrthoView] {
        use OrthoView::{Back, Front, Left, Right};

        match self {
            Self::Single(view) => std::slice::from_ref(view),
            Self::Grid4 => &[Front, Left, Back, Right],
        }
    }
}

fn projection_input() -> impl TypedValueParser<Value = ProjectionInput> {
    StringValueParser::new().try_map(|value| {
        let (view, path) = value.split_once('=').ok_or("expected VIEW=PATH")?;
        if path.is_empty() {
            return Err("expected a nonempty path in VIEW=PATH");
        }
        let view = match view {
            "front" => OrthoView::Front,
            "back" => OrthoView::Back,
            "left" => OrthoView::Left,
            "right" => OrthoView::Right,
            "top" => OrthoView::Top,
            "bottom" => OrthoView::Bottom,
            "grid4" => {
                return Ok(ProjectionInput {
                    view: ProjectionInputView::Grid4,
                    path: path.into(),
                });
            }
            _ => return Err("expected front, back, left, right, top, bottom, or grid4"),
        };
        Ok(ProjectionInput {
            view: ProjectionInputView::Single(view),
            path: path.into(),
        })
    })
}

fn positive_extent(value: &str) -> Result<f32, &'static str> {
    value
        .parse::<f32>()
        .ok()
        .filter(|extent| extent.is_finite() && *extent > 0.0)
        .ok_or("expected a finite positive extent")
}

fn simplify_ratio(value: &str) -> Result<f32, &'static str> {
    value
        .parse::<f32>()
        .ok()
        .filter(|ratio| (0.0..=1.0).contains(ratio))
        .ok_or("expected a ratio between 0 and 1")
}
