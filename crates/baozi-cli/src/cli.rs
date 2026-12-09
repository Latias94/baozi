//! Command-line arguments and help shared by the CLI, completions, and manuals.

mod build;
mod delivery;
mod recipe_tooling;
pub(crate) mod session;

use std::path::PathBuf;

use baozi::ImportLimits;
use baozi::formats::gltf::GltfStrictPreset;
use baozi::session::GltfStrictPresetRecord;
use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum, builder::TypedValueParser as _};

pub(crate) use build::{
    AssetRenderArgs, BuildArgs, BuildQuality, RenderModeArg, RenderViewArg, cli_model_budget,
};
pub(crate) use delivery::{
    ContactArgs, EngineTarget, ExportFormatArg, FailOn, LintArgs, NormalHandedness, RenderLayout,
    RenderMode, RenderView, SweepArgs, UsdPhysicsDialectArg, is_usd_output,
};
pub(crate) use recipe_tooling::{CheckArgs, FmtArgs, param_pairs};
use session::{McpArgs, SessionArgs};

pub(crate) mod asset_render {
    use clap::ValueEnum;

    use super::RenderLayout as SessionLayout;

    #[derive(Clone, Copy, ValueEnum)]
    pub(crate) enum RenderLayout {
        Quad,
        #[value(alias = "ortho_quad")]
        OrthoQuad,
        Single,
    }

    impl RenderLayout {
        pub(super) fn legacy(self) -> SessionLayout {
            match self {
                Self::Quad | Self::OrthoQuad => SessionLayout::Quad,
                Self::Single => SessionLayout::Single,
            }
        }
    }
}

#[derive(Parser)]
#[command(
    name = "baozi",
    version,
    disable_help_subcommand = true,
    about = "Build, check, and work with 3D assets and procedural recipes",
    long_about = "Build and preview procedural models, check and convert 3D assets, and edit \
        recipes in persistent sessions. Use `baozi describe formats` to see the formats this \
        build can read and write.",
    after_help = "EXAMPLES:\n  baozi describe formats\n  baozi build model.bzi out.glb\n  baozi check model.bzi\n  baozi inspect model.glb --parts\n  baozi render model.bzi preview.png --mode shaded --vlm-hud\n\n\
        EXIT STATUS:\n  0  Success (or matching scenes)\n  1  Lint threshold reached or operation failed\n  2  Invalid command-line usage\n  3  Scenes differ\n  130  Interrupted"
)]
pub(crate) struct Cli {
    /// Color human output on a terminal. Never colors piped or JSON output.
    #[arg(long, global = true, value_enum, default_value_t = ColorChoice::Auto)]
    pub(crate) color: ColorChoice,
    /// Suppress human reports, non-error diagnostics, and progress.
    #[arg(short, long, global = true)]
    pub(crate) quiet: bool,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ColorChoice {
    /// Color on terminals unless disabled by the environment.
    Auto,
    /// Color on any terminal unless NO_COLOR is set.
    Always,
    /// Do not add color.
    Never,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Compile a Recipe v1 JSON or bzi 1 text file for preview or asset export.
    ///
    /// bzi 1 defaults to +Z up. JSON Recipe v1 defaults to +Y up.
    /// Use `option up_axis = +Y` for Y-up or `option up_axis = +Z` to specify Z-up explicitly.
    #[command(
        mut_arg("studio_ibl", |arg| arg.requires("render")),
        mut_arg("orbit", |arg| arg.conflicts_with(clap::builder::Resettable::Reset).requires("render")
            .help("Draw a single orbit view in degrees. Takes precedence over --view.")),
        mut_arg("focus_part", |arg| arg.requires("render")),
        mut_arg("ghost_alpha", |arg| arg.requires("render")),
        mut_arg("clip_plane", |arg| build::clip_plane_arg(arg).requires("render"))
    )]
    Build(BuildArgs),
    /// Check recipes or validate imported 3D assets.
    ///
    /// Check syntax, units, parameters, and references in .bzi and .json recipes or stdin (-).
    /// For asset files, import each input and validate its scene structure. Check recipes
    /// and assets in separate invocations. Use --strict to reject recoverable import problems.
    #[command(mut_arg("gltf_strict_preset", |arg| arg.requires(clap::builder::Resettable::Reset)))]
    Check(CheckArgs),
    /// Format bzi 1 source without evaluating it.
    Fmt(FmtArgs),
    /// Import an asset, apply requested passes, and export by file extension.
    ///
    /// Conversions are lenient by default. Use --strict for import and
    /// --loss-policy strict to reject export losses independently.
    #[command(
        after_help = "Use `baozi describe formats` to list the output formats, presets, and engine targets."
    )]
    Convert(ConvertArgs),
    /// Summarize an asset or list its scenes, dependencies, or focusable parts.
    ///
    /// Report bounds, geometry and resource counts, and coordinate conventions. JSON includes
    /// import diagnostics and visible occurrence labels. Use --scenes or --deps to discover
    /// source metadata without importing geometry.
    #[command(after_help = "Use `baozi inspect INPUT --scenes` to find indices for --scene.")]
    Inspect(InspectArgs),
    /// Audit geometry, physical contacts, kinematic sweeps, textures, and export losses.
    ///
    /// Findings include stable diagnostic codes and suggested fixes when available.
    /// The report is written even when findings meet the --fail-on threshold.
    Lint(LintArgs),
    /// Render diagnostic PNGs from an asset or a bzi 1 recipe on the CPU.
    ///
    /// Render geometry, material appearance, or physical contacts in orthographic views.
    /// JSON reports the geometry and pixel coverage for each output.
    Render(AssetRenderArgs),
    /// Compare two imported scenes. Returns status 3 when they differ.
    ///
    /// Compare scene summaries and mesh connectivity, and optionally evaluate
    /// both scenes at a given time. Numeric comparisons use an absolute tolerance.
    /// Add --visual for a comparison in shared metric space. An inconclusive visual
    /// comparison also returns status 3.
    #[command(after_help = "Use --pose-at with --clip to sample a clip other than the first.")]
    Diff(DiffArgs),
    /// Edit recipes and manage history in a persistent transactional session.
    #[command(
        after_help = "Use `baozi session apply RECIPE --session DIR --init` to start from a recipe."
    )]
    Session(SessionArgs),
    /// Serve a session over newline-delimited MCP on stdin and stdout.
    Mcp(McpArgs),
    /// Look up modeling and edit operations, standard BZI modules, and supported formats.
    #[command(mut_arg("topic", |arg| arg.value_parser(
        clap::builder::StringValueParser::new().map(described_operation)
    )))]
    Describe(DescribeArgs),
    /// Generate a shell completion script for baozi.
    #[command(
        hide = true,
        after_help = "Redirect stdout to the completion file used by your shell."
    )]
    Completions { shell: CompletionShell },
    /// Generate section 1 manual pages.
    ///
    /// Print baozi(1) to stdout, or use --out-dir to write the manual set.
    #[command(hide = true)]
    Man {
        /// Write the manual set to this directory, creating it if needed.
        #[arg(long, value_name = "DIR")]
        out_dir: Option<PathBuf>,
    },
}

impl Command {
    pub(crate) fn check_params(&self) -> Result<(), String> {
        let entries = match self {
            Self::Render(args) => &args.asset.params,
            Self::Inspect(args) => &args.params,
            Self::Lint(args) => &args.params,
            _ => return Ok(()),
        };
        param_pairs(entries).map(|_| ())
    }

    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        match self {
            Self::Convert(args) => args.check_flags(),
            Self::Render(args) => {
                args.asset.check_flags()?;
                recipe_flags(&args.asset.input, args.asset.scene, &args.asset.params)
            }
            Self::Inspect(args) => recipe_flags(&args.input, args.scene, &args.params),
            Self::Diff(args) => args.check_recipe_flags(),
            Self::Build(args) => args.check_flags(),
            Self::Fmt(args) => args.check_flags(),
            Self::Lint(args) => {
                recipe_flags(&args.input, args.scene, &args.params)?;
                args.contacts.check_flags(args.sweep.kinematic_sweep)
            }
            Self::Session(args) => args.command.check_flags(),
            Self::Mcp(args) if args.init && args.read_only => {
                Err("--init conflicts with --read-only")
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn is_json(&self) -> bool {
        match self {
            Self::Inspect(args) => args.json,
            Self::Diff(args) => args.json,
            Self::Lint(args) => args.json,
            Self::Render(args) => args.asset.json,
            Self::Build(args) => args.json,
            Self::Check(args) => args.json,
            Self::Fmt(args) => args.json,
            Self::Convert(args) => args.json,
            Self::Session(args) => args.command.is_json(),
            Self::Describe(args) => args.json,
            Self::Mcp(_) | Self::Completions { .. } | Self::Man { .. } => false,
        }
    }
}

pub(crate) fn is_recipe(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bzi") || ext.eq_ignore_ascii_case("json"))
}

fn recipe_flags(
    path: &std::path::Path,
    scene: Option<usize>,
    params: &[String],
) -> Result<(), &'static str> {
    if is_recipe(path) && scene.is_some() {
        return Err("--scene requires a glTF, GLB, or VRM input");
    }
    if !is_recipe(path) && !params.is_empty() {
        return Err("--param requires a .bzi or .json recipe input");
    }
    Ok(())
}

#[derive(Args)]
pub(crate) struct DescribeArgs {
    /// Operation or topic, such as primer, extrude, formats, std, or std/humanoid (humanoid).
    #[arg(value_name = "TOPIC")]
    pub(crate) topic: Option<String>,
    /// Limit results to a registry category.
    #[arg(long, value_enum)]
    pub(crate) category: Option<RegistryCategory>,
    /// Write the full description as JSON.
    #[arg(long)]
    pub(crate) json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "snake_case")]
pub(crate) enum RegistryCategory {
    Tools,
    EditOps,
    NodeOps,
}

impl RegistryCategory {
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Tools => "tools",
            Self::EditOps => "edit_ops",
            Self::NodeOps => "node_ops",
        }
    }
}

fn described_operation(name: String) -> String {
    match name.as_str() {
        "paint" => "paint_material",
        "translate" | "rotate" | "rotate_x" | "rotate_y" | "rotate_z" | "scale" => "transform",
        "union" | "difference" | "intersect" => "boolean",
        "set_material" => "upsert_material",
        "set_texture" => "upsert_texture",
        "mating"
        | "add_mating"
        | "add_root"
        | "node"
        | "placement"
        | "root"
        | "joint"
        | "rigid_body"
        | "mimic"
        | "virtual_inertia"
        | "disable_collision_with" => "upsert_root",
        "cut_on" | "boss_on" | "face_frame" => "face_feature",
        "polyline_3d" => "sweep",
        "mesh_card" => "project_decal",
        "top_fillet" | "bottom_fillet" => "extrude",
        "fasteners" => "std/fasteners",
        "humanoid" => "std/humanoid",
        "profiles" => "std/profiles",
        "bake" => "bake_surface_maps",
        "uv" => "auto_uv",
        "in_box" => "tag_faces",
        _ => return name,
    }
    .into()
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum CompletionShell {
    Bash,
    Zsh,
    Fish,
    Powershell,
    Elvish,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub(crate) enum GltfStrictPresetArg {
    /// Use the Khronos glTF Validator numeric tolerances.
    #[default]
    KhronosValidator,
    /// Use Baozi's 0.1.x numeric rules.
    Exact,
}

impl From<GltfStrictPresetArg> for GltfStrictPreset {
    fn from(preset: GltfStrictPresetArg) -> Self {
        match preset {
            GltfStrictPresetArg::KhronosValidator => Self::KhronosValidator,
            GltfStrictPresetArg::Exact => Self::Exact,
        }
    }
}

impl From<GltfStrictPresetArg> for GltfStrictPresetRecord {
    fn from(preset: GltfStrictPresetArg) -> Self {
        GltfStrictPreset::from(preset).into()
    }
}

#[derive(Args, Default)]
pub(crate) struct ImportArgs {
    /// Import using Baozi's strict mode.
    #[arg(long)]
    pub(crate) strict: bool,
    /// Numeric preset for strict glTF imports [default: khronos-validator].
    #[arg(long, value_enum, requires = "strict")]
    pub(crate) gltf_strict_preset: Option<GltfStrictPresetArg>,
    #[command(flatten)]
    pub(crate) limits: LimitsArgs,
}

#[derive(Args, Default)]
#[group(id = "import_limits")]
pub(crate) struct LimitsArgs {
    /// Maximum bytes in one input, embedded resource, or encoded texture source.
    #[arg(long, value_name = "BYTES")]
    max_file_bytes: Option<u64>,
    /// Maximum cumulative import bytes and ceiling for per-image texture decoding.
    #[arg(long, value_name = "BYTES")]
    max_total_bytes: Option<u64>,
    /// Maximum number of vertices in the imported, baked, or expanded preview geometry.
    #[arg(long, value_name = "COUNT")]
    pub(crate) max_vertices: Option<usize>,
    /// Maximum number of explicit indices in the imported or baked scene.
    #[arg(long, value_name = "COUNT")]
    max_indices: Option<usize>,
    /// Maximum number of meshes in the imported or baked scene.
    #[arg(long, value_name = "COUNT")]
    max_meshes: Option<usize>,
}

impl LimitsArgs {
    fn has_overrides(&self) -> bool {
        self.max_file_bytes.is_some()
            || self.max_total_bytes.is_some()
            || self.max_vertices.is_some()
            || self.max_indices.is_some()
            || self.max_meshes.is_some()
    }
}

impl From<&LimitsArgs> for ImportLimits {
    fn from(overrides: &LimitsArgs) -> Self {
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

#[derive(Args)]
#[command(group(ArgGroup::new("discovery").args(["scenes", "deps"]).conflicts_with_all([
    "tree", "features", "quality", "parts", "scene", "progress", "gltf_strict_preset", "import_limits"
])))]
pub(crate) struct InspectArgs {
    pub(crate) input: PathBuf,
    /// Override a declared recipe parameter.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Write JSON to stdout.
    #[arg(long)]
    pub(crate) json: bool,
    /// Report stage progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    /// Include the node hierarchy and its attachments.
    #[arg(long)]
    pub(crate) tree: bool,
    /// Include audited features and their arena IDs.
    #[arg(long)]
    pub(crate) features: bool,
    /// Include surface quality; optionally choose draft or production recipe compilation.
    #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "production")]
    pub(crate) quality: Option<BuildQuality>,
    /// List visible occurrence paths for --focus-part.
    #[arg(long)]
    pub(crate) parts: bool,
    /// List zero-based source scene indices and names without importing geometry.
    #[arg(long)]
    pub(crate) scenes: bool,
    /// List external dependencies without importing geometry.
    #[arg(long)]
    pub(crate) deps: bool,
    /// Select the zero-based source scene in a glTF, GLB, or VRM asset.
    #[arg(long, value_name = "INDEX")]
    pub(crate) scene: Option<usize>,
    /// Ignore node extras.baozi when importing glTF or GLB.
    #[arg(long)]
    pub(crate) ignore_baozi_extras: bool,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

#[derive(Args)]
#[command(group(clap::ArgGroup::new("visual_comparison").args(["visual", "visual_only"])))]
pub(crate) struct DiffArgs {
    pub(crate) left: PathBuf,
    pub(crate) right: PathBuf,
    /// Override a declared parameter on each recipe input.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Override a parameter on the left recipe, taking precedence over --param.
    #[arg(long = "left-param", value_name = "KEY=VALUE")]
    pub(crate) left_params: Vec<String>,
    /// Override a parameter on the right recipe, taking precedence over --param.
    #[arg(long = "right-param", value_name = "KEY=VALUE")]
    pub(crate) right_params: Vec<String>,
    /// Compare evaluated world-space positions at this time in seconds.
    #[arg(long, value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP", requires = "pose_at")]
    pub(crate) clip: Option<String>,
    /// Absolute numeric tolerance.
    #[arg(long, default_value_t = 1e-5, value_parser = nonnegative_tolerance)]
    pub(crate) tolerance: f32,
    /// Write one JSON report to stdout.
    #[arg(long)]
    pub(crate) json: bool,
    /// Report stage progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    /// Combine structural and visual comparison.
    #[arg(long, conflicts_with = "visual_only")]
    pub(crate) visual: bool,
    /// Compare captured surfaces without running structural diff.
    #[arg(long)]
    pub(crate) visual_only: bool,
    /// Surface data to compare [default: albedo].
    #[arg(long, value_enum, requires = "visual_comparison")]
    pub(crate) visual_mode: Option<VisualModeArg>,
    /// Compare a single view, or a quad of front, right, top, and iso [default: quad].
    #[arg(long, value_enum, requires = "visual_comparison")]
    pub(crate) visual_view: Option<VisualViewArg>,
    /// Full comparison layout edge length, in pixels [default: 512, max with --visual-out: 682].
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(2..=2048), requires = "visual_comparison")]
    pub(crate) visual_size: Option<u32>,
    /// Visual comparison tolerances [default: strict].
    #[arg(long, value_enum, requires = "visual_comparison")]
    pub(crate) visual_profile: Option<VisualProfileArg>,
    /// Write a left, right, and difference PNG in three columns.
    #[arg(long, value_name = "PATH", requires = "visual_comparison")]
    pub(crate) visual_out: Option<PathBuf>,
    /// Allow replacing an existing heatmap. Inputs and their sidecars remain protected.
    #[arg(long, requires = "visual_out")]
    pub(crate) overwrite: bool,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

impl DiffArgs {
    fn check_recipe_flags(&self) -> Result<(), &'static str> {
        let left = is_recipe(&self.left);
        let right = is_recipe(&self.right);
        if !left && !self.left_params.is_empty() {
            return Err("--left-param requires a left recipe input");
        }
        if !right && !self.right_params.is_empty() {
            return Err("--right-param requires a right recipe input");
        }
        if !left && !right && !self.params.is_empty() {
            return Err("--param requires a recipe input");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub(crate) enum VisualModeArg {
    #[default]
    Albedo,
    Clay,
    Normals,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub(crate) enum VisualViewArg {
    #[default]
    Quad,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Iso,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub(crate) enum VisualProfileArg {
    #[default]
    Strict,
    Lossy,
}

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

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Space {
    Wgpu,
    Vulkan,
    Opengl,
    Directx,
    Unity,
    Unreal,
    Gltf,
    Blender,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Preset {
    None,
    Fast,
    Quality,
    Max,
    Gpu,
    Web,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum LossPolicy {
    Lenient,
    Strict,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Unit {
    Mm,
    Cm,
    M,
    In,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Buffer {
    Auto,
    Embedded,
    Separate,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Images {
    Embedded,
    Separate,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Compression {
    None,
    Quantize,
    Meshopt,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum TextureFormat {
    Preserve,
    Png,
    Jpeg,
    Webp,
    Web,
    Ktx2,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Supercompression {
    None,
    Zstd,
}

fn finite_seconds(value: &str) -> Result<f64, &'static str> {
    value
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite())
        .ok_or("expected a finite time in seconds")
}

fn nonnegative_tolerance(value: &str) -> Result<f32, &'static str> {
    value
        .parse::<f32>()
        .ok()
        .filter(|tolerance| tolerance.is_finite() && *tolerance >= 0.0)
        .ok_or("expected a finite nonnegative tolerance")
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
