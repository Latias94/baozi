//! Arguments for compiling and publishing procedural models.

use std::path::{Path, PathBuf};

use baozi::model::csg::CsgEngineKind;
use clap::{Args, ValueEnum};

use super::delivery::NormalWeightingArg;
use super::{
    EngineTarget, FailOn, GltfStrictPresetArg, NormalHandedness, RenderLayout, RenderMode,
    RenderView, finite_seconds,
};

#[derive(Args)]
pub(crate) struct BuildArgs {
    /// Input Recipe v1 JSON or bzi 1 text file.
    #[arg(value_name = "RECIPE", required_unless_present = "session")]
    recipe: Option<PathBuf>,
    /// Session to read for --checkout-recipe.
    #[arg(long, value_name = "DIR", requires = "checkout_recipe", conflicts_with_all = [
        "recipe", "out", "params", "asset_root", "engine", "no_f32_precision_check", "check_overlap",
        "target", "normal_handedness", "strict", "lint", "check_contacts", "contact_tolerance", "near_gap",
        "embed_mating_metadata", "fail_on", "render", "modes", "layout", "view", "size", "pose_at", "pack_uvs",
        "normal_weighting", "ssao", "show_dimensions", "kinematic_sweep"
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
    /// Optional with --dry-run and --lint or --render.
    #[arg(short, long, value_name = "OUTPUT", required_unless_present_any = ["session", "dry_run"])]
    out: Option<PathBuf>,
    /// Root for kitbash assets and sidecars [default: recipe's canonical parent].
    ///
    /// FsAssetIo requires a stable directory tree during the build.
    #[arg(long, value_name = "DIR")]
    pub(crate) asset_root: Option<PathBuf>,
    /// Default Boolean engine for operations without an explicit engine.
    #[arg(long, value_enum, default_value_t = Engine::Auto)]
    engine: Engine,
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
    /// Reject recoverable import problems and export losses.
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
    /// Stop publication when lint reaches this severity [default: error with --lint].
    #[arg(long, value_enum)]
    pub(crate) fail_on: Option<FailOn>,
    /// PNG path for one mode. With multiple modes, use a prefix or a directory such as quad/.
    #[arg(long, value_name = "PATH")]
    pub(crate) render: Option<PathBuf>,
    /// One or more comma-separated modes [default with --render: clay].
    #[arg(long = "mode", value_enum, value_delimiter = ',')]
    pub(crate) modes: Option<Vec<RenderMode>>,
    /// Arrange four panels (default), or one panel.
    #[arg(long, value_enum)]
    pub(crate) layout: Option<RenderLayout>,
    /// Render a single view [default for single layout: iso].
    #[arg(long, value_enum)]
    view: Option<BuildView>,
    /// Output width and height [default: 1024 for quad, 512 for single].
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(2..=2048))]
    pub(crate) size: Option<u32>,
    /// Add depth-buffer ambient occlusion in supported preview modes.
    #[arg(long, requires = "render")]
    pub(crate) ssao: bool,
    /// Draw a metric scale bar and model dimensions.
    #[arg(long, requires = "render")]
    pub(crate) show_dimensions: bool,
    /// Audit and/or render the evaluated pose at this time in seconds.
    #[arg(long, value_name = "SECONDS", value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP")]
    pub(crate) clip: Option<String>,
    /// Encode and validate all outputs in memory without writing any files.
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
        } else if self.out.is_none() && !(self.dry_run && (self.lint || self.render.is_some())) {
            return Err("--out is required unless --dry-run is paired with --lint or --render.");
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
        if self.layout.is_some() && self.view.is_some() {
            return Err("--layout conflicts with --view.");
        }
        if self.render.is_none() && self.modes.is_some() {
            return Err("--mode requires --render.");
        }
        if self.render.is_none()
            && (self.layout.is_some() || self.view.is_some() || self.size.is_some())
        {
            return Err("--layout, --view and --size require --render.");
        }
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
                .is_some_and(|modes| modes.contains(&RenderMode::Contact))
    }

    pub(crate) fn engine(&self) -> CsgEngineKind {
        match self.engine {
            Engine::Auto => CsgEngineKind::Auto,
            Engine::Exact => CsgEngineKind::Exact,
            Engine::Robust => CsgEngineKind::Robust,
        }
    }

    pub(crate) fn view(&self) -> Option<RenderView> {
        self.view.map(|view| match view {
            BuildView::Iso => RenderView::Iso,
            BuildView::Front => RenderView::Front,
            BuildView::Side => RenderView::Right,
            BuildView::Top => RenderView::Top,
        })
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Engine {
    Auto,
    Exact,
    Robust,
}

#[derive(Clone, Copy, ValueEnum)]
enum BuildView {
    Iso,
    Front,
    Side,
    Top,
}
