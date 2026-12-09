use std::path::PathBuf;

use baozi::session::VerifySpec;
use clap::{ArgGroup, Args};

use super::super::{
    ContactArgs, EngineTarget, FailOn, NormalHandedness, RenderLayout, RenderMode, RenderView,
    UsdPhysicsDialectArg,
    delivery::{InspectionArgs, SpatialDeliveryArgs, SweepArgs, UvPackArgs, nonnegative_meters},
    finite_seconds,
};

#[derive(Args)]
#[command(group(ArgGroup::new("pose_time").multiple(true)))]
pub(crate) struct PoseArgs {
    /// Evaluate the selected animation at this time in seconds.
    #[arg(long, value_name = "SEC", value_parser = finite_seconds, allow_negative_numbers = true, group = "pose_time")]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP", requires = "pose_time")]
    pub(crate) clip: Option<String>,
}

#[derive(Args)]
pub(crate) struct VerifyArgs {
    #[command(flatten)]
    pub(crate) pose: PoseArgs,
    #[command(flatten)]
    pub(crate) contacts: ContactArgs,
    #[command(flatten)]
    pub(crate) sweep: SweepArgs,
    /// Return status 1 when a finding reaches this severity [default: error].
    #[arg(long, value_enum)]
    pub(crate) fail_on: Option<FailOn>,
    /// Reject export losses, truncated diagnostics, and exhausted preview texture budgets (default for verification).
    #[arg(long)]
    pub(crate) strict: bool,
    /// Allow export losses and disable strict handling of truncated diagnostics and preview texture budgets.
    #[arg(long, conflicts_with = "strict")]
    pub(crate) no_strict: bool,
}

impl VerifyArgs {
    pub(crate) fn strict(&self) -> bool {
        !self.no_strict && (self.strict || VerifySpec::default().strict)
    }

    pub(crate) fn check_flags(&self, contact_preview: bool) -> Result<(), &'static str> {
        self.contacts
            .check_flags(contact_preview || self.sweep.kinematic_sweep)
    }
}

#[derive(Args)]
pub(crate) struct InspectContactArgs {
    /// Maximum surface distance counted as contact, in meters.
    #[arg(long, value_name = "METERS", value_parser = nonnegative_meters, requires = "show_contacts")]
    pub(crate) contact_tolerance: Option<f64>,
    /// Maximum distance counted as a near gap, in meters.
    #[arg(long, value_name = "METERS", value_parser = nonnegative_meters, requires = "show_contacts")]
    pub(crate) near_gap: Option<f64>,
}

impl InspectContactArgs {
    pub(crate) fn check_flags(&self, enabled: bool) -> Result<(), &'static str> {
        let config = self.config(enabled);
        if config.contact_tolerance_meters > config.near_gap_threshold_meters {
            return Err("--contact-tolerance must not exceed --near-gap.");
        }
        Ok(())
    }

    pub(crate) fn config(&self, enabled: bool) -> baozi::session::ContactConfig {
        let mut config = baozi::session::ContactConfig::default();
        config.enabled = enabled;
        if let Some(tolerance) = self.contact_tolerance {
            config.contact_tolerance_meters = tolerance;
        }
        if let Some(gap) = self.near_gap {
            config.near_gap_threshold_meters = gap;
        }
        config
    }
}

#[derive(Args)]
#[command(group(ArgGroup::new("preview_inspection").multiple(true).requires("render")
    .args(["studio_ibl", "orbit", "focus_part", "ghost_alpha", "clip_plane"])))]
pub(crate) struct OutputsArgs {
    /// Export an asset to this path. Repeat for additional outputs.
    #[arg(long, value_name = "PATH")]
    pub(crate) out: Vec<PathBuf>,
    /// PNG path for one mode. With multiple modes, use a prefix or a directory such as quad/.
    #[arg(long, value_name = "PATH")]
    pub(crate) render: Option<PathBuf>,
    /// Comma-separated preview modes [default: clay].
    #[arg(long = "mode", value_enum, value_delimiter = ',', requires = "render")]
    pub(crate) modes: Vec<RenderMode>,
    /// Draw one view or four panels [default: quad, or single with --view or --orbit].
    #[arg(long, value_enum, requires = "render")]
    pub(crate) layout: Option<RenderLayout>,
    /// View for the single layout [default: iso].
    #[arg(long, value_enum, requires = "render")]
    pub(crate) view: Option<RenderView>,
    /// Preview width and height in pixels.
    #[arg(long, value_name = "PX", value_parser = clap::value_parser!(u32).range(2..=2048), requires = "render")]
    pub(crate) size: Option<u32>,
    /// Add depth-buffer ambient occlusion in supported preview modes.
    #[arg(long, requires = "render")]
    pub(crate) ssao: bool,
    /// Draw a metric scale bar and model dimensions.
    #[arg(long, requires = "render")]
    pub(crate) show_dimensions: bool,
    #[command(flatten)]
    pub(crate) inspection: InspectionArgs,
    /// Allow replacing differing output files.
    #[arg(long)]
    pub(crate) overwrite: bool,
    /// Verify, encode, and check output destinations without publishing changes.
    #[arg(long)]
    pub(crate) dry_run: bool,
}

impl OutputsArgs {
    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        self.inspection
            .check_layout(self.layout, self.view.is_some())
    }

    pub(crate) fn contact_preview(&self) -> bool {
        self.modes.contains(&RenderMode::Contact)
    }
}

#[derive(Args)]
pub(crate) struct DeliveryArgs {
    /// Apply the engine's delivery profile before encoding outputs.
    #[arg(long, value_enum)]
    pub(crate) target: Option<EngineTarget>,
    /// Select the tangent-space normal Y convention.
    #[arg(long, value_enum, default_value_t = NormalHandedness::Auto)]
    pub(crate) normal_handedness: NormalHandedness,
    #[command(flatten)]
    pub(crate) uv: UvPackArgs,
    #[command(flatten)]
    pub(crate) spatial: SpatialDeliveryArgs,
    /// Physics schema used to encode OpenUSD mimic joints.
    #[arg(long, value_enum, default_value = "core")]
    pub(crate) usd_physics_dialect: UsdPhysicsDialectArg,
    /// Sample and bake an animation at this time before exporting (requires --out).
    #[arg(long, value_name = "SEC", value_parser = finite_seconds, allow_negative_numbers = true, requires = "out", group = "pose_time")]
    pub(crate) bake_at: Option<f64>,
    /// Preserve remapped mating declarations in output metadata.
    #[arg(long)]
    pub(crate) embed_mating_metadata: bool,
}
