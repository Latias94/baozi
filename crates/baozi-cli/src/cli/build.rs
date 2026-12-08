//! Arguments for compiling and publishing procedural models.

use std::path::{Path, PathBuf};

use baozi::eval::preview::{PreviewClipPlane, SectionPlane};
use baozi::model::ModelBudget;
use baozi::model::csg::CsgEngineKind;
use baozi::scene::Axis;
use baozi::session::RenderClipPlane;
use clap::builder::{ArgPredicate, EnumValueParser, TypedValueParser as _};
use clap::{Arg, ArgAction, ArgMatches, Args, FromArgMatches, ValueEnum};

use super::asset_render::RenderLayout;
use super::delivery::{InspectionArgs, NormalWeightingArg, RenderArgs};
use super::{
    EngineTarget, FailOn, GltfStrictPresetArg, NormalHandedness, RenderMode, RenderView,
    finite_seconds,
};

const SECTION_PLANE_HELP: &str =
    "Cut along x, y, or z and hatch closed solids. Use [+-]AXIS=OFFSET in m, cm, or mm";

pub(crate) fn cli_model_budget() -> ModelBudget {
    ModelBudget {
        max_memory_bytes: 512 * 1024 * 1024,
        ..ModelBudget::default()
    }
}

#[derive(Args)]
pub(crate) struct CompileBudgetArgs {
    /// Maximum estimated recipe compilation memory in MiB [default: 512].
    #[arg(long, value_name = "MB", value_parser = clap::value_parser!(u32).range(1..=2048))]
    max_compile_memory_mb: Option<u32>,
    /// Maximum recipe work steps [default: 256000000].
    ///
    /// The compiler derives this limit from the triangle budget. An override
    /// sets that budget to one triangle per 128 steps, rounded down.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(4096..=2_000_000_000))]
    max_work_steps: Option<u32>,
}

impl CompileBudgetArgs {
    pub(crate) fn model_budget(&self) -> ModelBudget {
        let mut budget = cli_model_budget();
        if let Some(mib) = self.max_compile_memory_mb {
            budget.max_memory_bytes = mib as usize * 1024 * 1024;
        }
        if let Some(steps) = self.max_work_steps {
            // ModelLedger derives work from the triangle limit at 128 steps per triangle.
            budget.max_triangles = steps as usize / 128;
        }
        budget
    }
}

#[derive(Args)]
pub(crate) struct BuildArgs {
    /// Input Recipe v1 JSON or bzi 1 text file.
    #[arg(value_name = "RECIPE", required_unless_present = "session")]
    recipe: Option<PathBuf>,
    /// Session to read for --checkout-recipe.
    #[arg(long, value_name = "DIR", requires = "checkout_recipe", conflicts_with_all = [
        "recipe", "out", "params", "asset_root", "engine", "quality", "no_f32_precision_check", "check_overlap",
        "target", "normal_handedness", "strict", "lint", "check_contacts", "contact_tolerance", "near_gap",
        "embed_mating_metadata", "fail_on", "render", "modes", "layout", "view", "size", "pose_at", "pack_uvs",
        "normal_weighting", "ssao", "show_dimensions", "vlm_hud", "kinematic_sweep", "studio_ibl", "orbit",
        "focus_part", "ghost_alpha", "clip_plane", "section_plane", "no_grid", "no_overlay", "no_backface_highlight",
        "max_triangles", "max_vertices", "max_instances", "max_memory_mb", "max_compile_memory_mb", "max_work_steps"
    ])]
    pub(crate) session: Option<PathBuf>,
    /// Write a recipe revision from the session. The .bzi or .json suffix selects the format.
    #[arg(long, value_name = "FILE", requires = "session")]
    pub(crate) checkout_recipe: Option<PathBuf>,
    /// Export the attached template and parameter overrides.
    #[arg(long, requires = "checkout_recipe")]
    pub(crate) template: bool,
    /// Override a declared recipe parameter. Repeat once per key.
    #[arg(long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    #[command(flatten)]
    pub(crate) uv: super::delivery::UvPackArgs,
    /// Output asset (.glb, .gltf, .obj, .stl, .ply, .3mf, .usdz, .usda, .usdc, .urdf, or .mjcf).
    /// Optional with --render or --dry-run.
    #[arg(short, long, value_name = "OUTPUT", required_unless_present_any = ["session", "dry_run", "render"])]
    out: Option<PathBuf>,
    /// Root for kitbash assets and sidecars [default: recipe's canonical parent].
    ///
    /// FsAssetIo requires a stable directory tree during the build.
    #[arg(long, value_name = "DIR")]
    pub(crate) asset_root: Option<PathBuf>,
    /// Default Boolean engine for operations without an explicit engine.
    #[arg(long, value_enum, default_value_t = Engine::Auto)]
    engine: Engine,
    /// Surface bake and procedural texture quality.
    #[arg(long, value_enum, default_value = "production")]
    pub(crate) quality: BuildQuality,
    #[command(flatten)]
    pub(crate) compile_budget: CompileBudgetArgs,
    /// Weight normals by triangle area (default) or logical face area.
    #[arg(long, value_enum)]
    pub(crate) normal_weighting: Option<NormalWeightingArg>,
    /// Disable the single-precision export geometry check.
    #[arg(long)]
    pub(crate) no_f32_precision_check: bool,
    /// Report coarse bounding-box overlap between siblings.
    #[arg(long)]
    pub(crate) check_overlap: bool,
    /// Apply an engine delivery profile before linting, previewing, and exporting.
    #[arg(long, value_enum)]
    pub(crate) target: Option<EngineTarget>,
    /// Select tangent-space normal Y. DirectX inverts the green channel.
    #[arg(long, value_enum, default_value_t = NormalHandedness::Auto)]
    pub(crate) normal_handedness: NormalHandedness,
    /// Reject export format losses and recoverable asset import problems.
    #[arg(long)]
    pub(crate) strict: bool,
    /// Numeric preset for strict glTF imports [default: khronos-validator].
    #[arg(long, value_enum, requires = "strict")]
    pub(crate) gltf_strict_preset: Option<GltfStrictPresetArg>,
    /// Audit the final scene before publishing.
    #[arg(long)]
    pub(crate) lint: bool,
    #[command(flatten)]
    pub(crate) contacts: super::delivery::ContactArgs,
    #[command(flatten)]
    pub(crate) sweep: super::delivery::SweepArgs,
    /// Embed mating declarations in GLB/glTF extras for later contact audits.
    #[arg(long)]
    pub(crate) embed_mating_metadata: bool,
    /// Fail the build on lint findings at this severity or higher [default: error with --lint].
    #[arg(long, value_enum)]
    pub(crate) fail_on: Option<FailOn>,
    /// PNG path for one mode. With multiple modes, use a prefix or a directory such as quad/.
    #[arg(long, value_name = "PATH")]
    pub(crate) render: Option<PathBuf>,
    /// One or more comma-separated modes [default with --render: clay].
    #[arg(long = "mode", value_enum, value_delimiter = ',', requires = "render")]
    pub(crate) modes: Option<Vec<RenderModeArg>>,
    /// Arrange four panels (default), or one panel.
    #[arg(long, value_enum, requires = "render")]
    pub(crate) layout: Option<RenderLayout>,
    /// Render a single view [default for single layout: iso].
    #[arg(long, value_enum, requires = "render")]
    pub(crate) view: Option<RenderViewArg>,
    /// Output width and height [default: 1024 for quad, 512 for single].
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(2..=2048), requires = "render")]
    pub(crate) size: Option<u32>,
    /// Hide the ground grid.
    #[arg(long, requires = "render")]
    pub(crate) no_grid: bool,
    /// Hide panel labels, orientation axes, and the part legend.
    #[arg(long, requires = "render")]
    pub(crate) no_overlay: bool,
    /// Add depth-buffer ambient occlusion in supported preview modes.
    #[arg(long, requires = "render")]
    pub(crate) ssao: bool,
    /// Draw a metric scale bar and model dimensions.
    #[arg(long, requires = "render")]
    pub(crate) show_dimensions: bool,
    /// Draw metric rulers, scene X × Y × Z dimensions, and contact callouts in the preview.
    /// Contact lint can still write this preview when intersections block asset export.
    #[arg(long, requires = "render")]
    pub(crate) vlm_hud: bool,
    #[command(flatten)]
    pub(crate) inspection: InspectionArgs,
    #[arg(long, value_name = "SPEC", help = SECTION_PLANE_HELP, value_parser = parse_section_plane,
        allow_hyphen_values = true, requires = "render", conflicts_with = "clip_plane")]
    pub(crate) section_plane: Option<SectionPlane>,
    /// Disable crimson tinting of backfaces.
    #[arg(long, requires = "render")]
    pub(crate) no_backface_highlight: bool,
    /// Maximum candidate triangles across all preview placements.
    #[arg(long, value_name = "COUNT", requires = "render")]
    pub(crate) max_triangles: Option<usize>,
    /// Maximum vertices across all preview placements.
    #[arg(long, value_name = "COUNT", requires = "render")]
    pub(crate) max_vertices: Option<usize>,
    /// Maximum visible mesh placements in the preview.
    #[arg(long, value_name = "COUNT", requires = "render")]
    pub(crate) max_instances: Option<usize>,
    /// Maximum estimated preview working memory in MiB [default: 128].
    #[arg(long, value_name = "MB", requires = "render")]
    pub(crate) max_memory_mb: Option<usize>,
    /// Audit and/or render the evaluated pose at this time in seconds.
    #[arg(long, value_name = "SECONDS", value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP")]
    pub(crate) clip: Option<String>,
    /// Compile the recipe and validate any requested outputs without writing files.
    #[arg(long)]
    pub(crate) dry_run: bool,
    /// Replace existing output files. Input files are always protected.
    #[arg(long)]
    pub(crate) overwrite: bool,
    /// Write one build report to stdout as JSON.
    #[arg(long)]
    pub(crate) json: bool,
}

impl BuildArgs {
    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        if self.session.is_some() {
            let output = self
                .checkout_recipe
                .as_deref()
                .expect("parsed checkout path");
            if !output.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("bzi") || ext.eq_ignore_ascii_case("json")
            }) {
                return Err("--checkout-recipe requires a .bzi or .json output filename");
            }
        }
        if !self.lint && self.fail_on.is_some() {
            return Err("--fail-on requires --lint.");
        }
        if !self.lint && self.contacts.check_contacts {
            return Err("--check-contacts requires --lint.");
        }
        if !self.lint && self.sweep.kinematic_sweep {
            return Err("--kinematic-sweep requires --lint.");
        }
        self.contacts
            .check_flags(self.contact_preview() || self.sweep.kinematic_sweep)?;
        self.inspection
            .check_layout(self.layout.map(RenderLayout::legacy), self.view.is_some())?;
        if self.pose_at.is_some() && self.render.is_none() && !self.lint {
            return Err("--pose-at requires --render or --lint.");
        }
        if self.clip.is_some() && self.pose_at.is_none() {
            return Err("--clip requires --pose-at.");
        }
        if self.normal_handedness != NormalHandedness::Auto
            && self.target.is_none()
            && !self.is_gltf_output()
        {
            return Err("--normal-handedness requires glTF/GLB output or --target.");
        }
        Ok(())
    }

    pub(crate) fn recipe(&self) -> &Path {
        self.recipe.as_deref().expect("parsed recipe input")
    }

    pub(crate) fn out(&self) -> Option<&Path> {
        self.out.as_deref()
    }

    pub(crate) fn is_gltf_output(&self) -> bool {
        self.out()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("gltf") || ext.eq_ignore_ascii_case("glb"))
    }

    pub(crate) fn contact_preview(&self) -> bool {
        self.render.is_some()
            && self
                .modes
                .as_deref()
                .is_some_and(|modes| modes.contains(&RenderModeArg::Contact))
    }

    pub(crate) fn engine(&self) -> CsgEngineKind {
        match self.engine {
            Engine::Auto => CsgEngineKind::Auto,
            Engine::Exact => CsgEngineKind::Exact,
            Engine::Robust => CsgEngineKind::Robust,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Engine {
    Auto,
    Exact,
    Robust,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BuildQuality {
    /// Limit surface textures and AO samples for fast iteration.
    Draft,
    /// Use the authored bake and texture settings.
    #[default]
    Production,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RenderViewArg {
    Iso,
    /// Isometric view from the back-right corner.
    #[value(alias = "iso_back")]
    IsoBack,
    Front,
    Back,
    Left,
    #[value(alias = "side")]
    Right,
    Top,
    Bottom,
}

impl RenderViewArg {
    fn legacy(self) -> RenderView {
        match self {
            Self::Iso => RenderView::Iso,
            Self::IsoBack | Self::Back => RenderView::Back,
            Self::Front => RenderView::Front,
            Self::Left => RenderView::Left,
            Self::Right => RenderView::Right,
            Self::Top => RenderView::Top,
            Self::Bottom => RenderView::Bottom,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum RenderModeArg {
    Clay,
    /// World-space surface normals (also normal-map or normal_map).
    #[value(alias = "normal-map", alias = "normal_map")]
    Normals,
    Wireframe,
    Meshlets,
    Albedo,
    Shaded,
    Contact,
    #[value(alias = "part_id")]
    PartId,
    /// Clay with high-contrast silhouettes and depth breaks.
    #[value(alias = "edge_highlight")]
    EdgeHighlight,
}

impl RenderModeArg {
    pub(crate) fn legacy(self) -> RenderMode {
        match self {
            Self::Clay => RenderMode::Clay,
            Self::Normals => RenderMode::Normals,
            Self::Wireframe | Self::EdgeHighlight => RenderMode::Wireframe,
            Self::Meshlets => RenderMode::Meshlets,
            Self::Albedo => RenderMode::Albedo,
            Self::Shaded => RenderMode::Shaded,
            Self::Contact => RenderMode::Contact,
            Self::PartId => RenderMode::PartId,
        }
    }
}

/// Extends the asset renderer's selectors while leaving the session selectors on their wire types.
pub(crate) struct AssetRenderArgs {
    pub(crate) asset: RenderArgs,
    pub(crate) compile_budget: CompileBudgetArgs,
    pub(crate) modes: Vec<RenderModeArg>,
    pub(crate) view: Option<RenderViewArg>,
    pub(crate) layout: Option<RenderLayout>,
    pub(crate) vlm_hud: bool,
    pub(crate) quality: BuildQuality,
    pub(crate) section_plane: Option<SectionPlane>,
}

impl FromArgMatches for AssetRenderArgs {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        Self::from_arg_matches_mut(&mut matches.clone())
    }

    fn from_arg_matches_mut(matches: &mut ArgMatches) -> Result<Self, clap::Error> {
        let modes: Vec<_> = matches
            .get_raw("modes")
            .into_iter()
            .flatten()
            .map(parsed_enum)
            .collect();
        let view = matches
            .get_raw("view")
            .and_then(|mut raw| raw.next())
            .map(parsed_enum);
        let layout = matches
            .get_raw("layout")
            .and_then(|mut raw| raw.next())
            .map(parsed_enum);
        let out = matches.remove_one::<PathBuf>("out");
        let vlm_hud = matches.get_flag("vlm_hud");
        let section_plane = matches.remove_one::<SectionPlane>("section_plane");
        let quality = *matches
            .get_one::<BuildQuality>("quality")
            .expect("default quality");
        let compile_budget = CompileBudgetArgs::from_arg_matches_mut(matches)?;
        let mut asset = RenderArgs::from_arg_matches_mut(matches)?;
        if let Some(out) = out {
            asset.output = out;
        }
        Ok(Self {
            asset,
            compile_budget,
            modes,
            view,
            layout,
            vlm_hud,
            quality,
            section_plane,
        })
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        if let Some(modes) = matches.get_raw("modes") {
            self.modes = modes.map(parsed_enum).collect();
        }
        if let Some(view) = matches.get_raw("view").and_then(|mut raw| raw.next()) {
            self.view = Some(parsed_enum(view));
        }
        if let Some(layout) = matches.get_raw("layout").and_then(|mut raw| raw.next()) {
            self.layout = Some(parsed_enum(layout));
        }
        self.asset.update_from_arg_matches(matches)?;
        self.compile_budget.update_from_arg_matches(matches)?;
        if let Some(out) = matches.get_one::<PathBuf>("out") {
            self.asset.output.clone_from(out);
        }
        if matches.get_flag("vlm_hud") {
            self.vlm_hud = true;
        }
        if let Some(&quality) = matches.get_one::<BuildQuality>("quality") {
            self.quality = quality;
        }
        if let Some(&plane) = matches.get_one::<SectionPlane>("section_plane") {
            self.section_plane = Some(plane);
        }
        Ok(())
    }
}

impl Args for AssetRenderArgs {
    fn augment_args(command: clap::Command) -> clap::Command {
        let command = CompileBudgetArgs::augment_args(RenderArgs::augment_args(command));
        asset_render_selectors(command)
    }

    fn augment_args_for_update(command: clap::Command) -> clap::Command {
        let command = CompileBudgetArgs::augment_args_for_update(
            RenderArgs::augment_args_for_update(command),
        );
        asset_render_selectors(command)
    }
}

fn parsed_enum<T: ValueEnum>(value: &std::ffi::OsStr) -> T {
    T::from_str(value.to_str().expect("validated UTF-8 enum"), false).expect("validated enum value")
}

fn asset_render_selectors(command: clap::Command) -> clap::Command {
    command
        .arg(
            Arg::new("out")
                .short('o')
                .long("out")
                .value_name("OUTPUT")
                .value_parser(clap::value_parser!(PathBuf))
                .help("PNG output path, as an alternative to the positional output")
                .conflicts_with("output"),
        )
        .arg(
            Arg::new("vlm_hud")
                .long("vlm-hud")
                .action(ArgAction::SetTrue)
                .help("Draw metric rulers, scene X × Y × Z dimensions, and contact callouts"),
        )
        .arg(
            Arg::new("section_plane")
                .long("section-plane")
                .value_name("SPEC")
                .help(SECTION_PLANE_HELP)
                .value_parser(parse_section_plane)
                .allow_hyphen_values(true)
                .conflicts_with("clip_plane"),
        )
        .arg(
            Arg::new("overwrite")
                .long("overwrite")
                .action(ArgAction::SetTrue)
                .help("Allow replacing an existing PNG (enabled by default)"),
        )
        .arg(
            Arg::new("quality")
                .long("quality")
                .value_parser(EnumValueParser::<BuildQuality>::new())
                .default_value("production")
                .help("Surface bake and procedural texture quality for .bzi recipes"),
        )
        .mut_arg("input", |arg| arg.help("Input asset or .bzi recipe"))
        .mut_arg("output", |arg| {
            // RenderArgs expects a path. Replace this placeholder with --out after parsing.
            arg.required(false)
                .required_unless_present("out")
                .default_value_if("out", ArgPredicate::IsPresent, Some("."))
        })
        .mut_arg("layout", |arg| {
            arg.value_parser(EnumValueParser::<RenderLayout>::new().map(RenderLayout::legacy))
        })
        .mut_arg("modes", |arg| {
            arg.value_parser(EnumValueParser::<RenderModeArg>::new().map(RenderModeArg::legacy))
        })
        .mut_arg("view", |arg| {
            arg.value_parser(EnumValueParser::<RenderViewArg>::new().map(RenderViewArg::legacy))
        })
        .mut_arg("clip_plane", clip_plane_arg)
}

fn parse_section_plane(raw: &str) -> Result<SectionPlane, String> {
    const EXPECTED: &str =
        "expected [+-]x=offset, [+-]y=offset, or [+-]z=offset with a finite offset in m, cm, or mm";
    let (axis, offset) = raw.split_once('=').ok_or(EXPECTED)?;
    let axis = axis.trim();
    let keep_positive = !axis.starts_with('-');
    let axis = match axis.strip_prefix(['+', '-']).unwrap_or(axis) {
        "x" => Axis::PosX,
        "y" => Axis::PosY,
        "z" => Axis::PosZ,
        _ => return Err(EXPECTED.into()),
    };
    let offset = offset.trim();
    let (coord, divisor) = [("mm", 1000.0), ("cm", 100.0), ("m", 1.0)]
        .into_iter()
        .find_map(|(unit, divisor)| offset.strip_suffix(unit).map(|value| (value, divisor)))
        .unwrap_or((offset, 1.0));
    let coord = coord.trim().parse::<f64>().map_err(|_| EXPECTED)? / divisor;
    if !coord.is_finite() {
        return Err(EXPECTED.into());
    }
    Ok(SectionPlane {
        axis,
        coord,
        keep_positive,
    })
}

pub(super) fn clip_plane_arg(arg: clap::Arg) -> clap::Arg {
    arg.value_name("AXIS=OFFSET|NX,NY,NZ,OFFSET")
        .value_parser(parse_preview_clip_plane)
}

fn parse_preview_clip_plane(raw: &str) -> Result<RenderClipPlane, String> {
    const EXPECTED: &str = "expected x=offset, y=offset, z=offset or nx,ny,nz,offset";
    let (normal, offset_m) = if let Some((axis, offset)) = raw.split_once('=') {
        let normal = match axis.trim() {
            "x" => [1.0, 0.0, 0.0],
            "y" => [0.0, 1.0, 0.0],
            "z" => [0.0, 0.0, 1.0],
            _ => return Err(EXPECTED.into()),
        };
        (normal, offset.trim().parse().map_err(|_| EXPECTED)?)
    } else {
        let mut parts = raw.split(',');
        let mut values = [0.0; 4];
        for value in &mut values {
            *value = parts
                .next()
                .and_then(|part| part.trim().parse().ok())
                .ok_or(EXPECTED)?;
        }
        if parts.next().is_some() {
            return Err(EXPECTED.into());
        }
        let [x, y, z, offset_m] = values;
        ([x, y, z], offset_m)
    };
    PreviewClipPlane::new(normal, offset_m).map_err(|error| error.to_string())?;
    Ok(RenderClipPlane { normal, offset_m })
}
