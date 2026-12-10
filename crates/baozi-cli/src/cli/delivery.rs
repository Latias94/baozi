//! Arguments for asset audits, geometry previews, and engine delivery profiles.

use std::path::PathBuf;

use baozi::eval::ContactAuditConfig;
use baozi::eval::preview::{PreviewClipPlane, PreviewInspection, PreviewView};
use baozi::export::UsdPhysicsDialect;
use baozi::model::NormalWeighting;
use baozi::postprocess::{PackUvs, UvPackDestination, UvPackScope, UvTexelDensity};
use baozi::scene::{GeometryRoleFilter, NormalMapHandedness};
use baozi::session::RenderClipPlane;
use clap::{Args, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};

use super::{ImportArgs, finite_seconds};

#[derive(Clone, Copy, Args)]
pub(crate) struct SpatialDeliveryArgs {
    /// Merge compatible placements within a world-space batch extent in meters.
    #[arg(long, value_name = "METERS", value_parser = positive_meters)]
    pub(crate) max_batch_extent: Option<f64>,
    /// Generate lightmap charts in UV1 where the channel is missing.
    #[arg(long)]
    pub(crate) lightmap_uv: bool,
}

fn positive_meters(raw: &str) -> Result<f64, &'static str> {
    match nonnegative_meters(raw) {
        Ok(value) if value > 0.0 => Ok(value),
        _ => Err("expected a finite positive distance in meters"),
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum UsdPhysicsDialectArg {
    #[default]
    Core,
    Newton,
    Physx,
}

impl From<UsdPhysicsDialectArg> for UsdPhysicsDialect {
    fn from(dialect: UsdPhysicsDialectArg) -> Self {
        match dialect {
            UsdPhysicsDialectArg::Core => Self::Core,
            UsdPhysicsDialectArg::Newton => Self::Newton,
            UsdPhysicsDialectArg::Physx => Self::Physx,
        }
    }
}

pub(crate) fn is_usd_output(extension: &str) -> bool {
    ["usd", "usda", "usdc", "usdz"]
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

#[derive(Clone, Copy, Args)]
pub(crate) struct UvPackArgs {
    /// Pack UV0 islands into an atlas before tangent generation.
    #[arg(long)]
    pack_uvs: bool,
    /// Padding on each side of an island in pixels [default: 4].
    #[arg(long, requires = "pack_uvs", value_name = "PX")]
    uv_padding: Option<u32>,
    /// Square atlas resolution in pixels [default: 1024].
    #[arg(long, requires = "pack_uvs", value_name = "PX", value_parser = clap::value_parser!(u32).range(1..))]
    uv_resolution: Option<u32>,
    /// Group islands by material or share one atlas across the scene [default: per-material].
    #[arg(long, requires = "pack_uvs", value_enum)]
    uv_scope: Option<AtlasScope>,
    /// Append an unbound UV set (auto or new:N), or replace an unbound set (replace:N).
    #[arg(long, visible_alias = "uv-dest", requires = "pack_uvs", value_parser = parse_destination,
          value_name = "auto|new:N|replace:N")]
    uv_destination: Option<UvPackDestination>,
}

#[derive(Clone, Copy, ValueEnum)]
enum AtlasScope {
    PerMaterial,
    Scene,
}

fn parse_destination(value: &str) -> Result<UvPackDestination, &'static str> {
    const EXPECTED: &str = "expected auto, new:N or replace:N with a zero-based UV set index";
    match value {
        "auto" => Ok(UvPackDestination::AutoNewSet),
        "replace0" => Ok(UvPackDestination::Replace(0)),
        _ => {
            let (policy, index) = value.split_once(':').ok_or(EXPECTED)?;
            let index = index.parse::<u32>().map_err(|_| EXPECTED)?;
            match policy {
                "new" => Ok(UvPackDestination::NewSet(index)),
                "replace" => Ok(UvPackDestination::Replace(index)),
                _ => Err(EXPECTED),
            }
        }
    }
}

impl UvPackArgs {
    pub(crate) fn apply_session(&self, delivery: &mut baozi::session::DeliverySpec) {
        use baozi::session::{UvAtlasScope, UvDestination};

        delivery.pack_uvs = self.pack_uvs;
        delivery.uv_padding = self.uv_padding;
        delivery.uv_resolution = self.uv_resolution;
        delivery.uv_scope = self.uv_scope.map(|scope| match scope {
            AtlasScope::PerMaterial => UvAtlasScope::PerMaterial,
            AtlasScope::Scene => UvAtlasScope::Scene,
        });
        delivery.uv_destination = self.uv_destination.map(|destination| match destination {
            UvPackDestination::AutoNewSet => UvDestination::Auto,
            UvPackDestination::NewSet(index) => UvDestination::New(index),
            UvPackDestination::Replace(index) => UvDestination::Replace(index),
            _ => unreachable!("only destinations accepted by parse_destination are stored here"),
        });
    }

    pub(crate) fn key_options(&self) -> Result<Option<Value>, &'static str> {
        self.pass().map(packing_key_options).transpose()
    }

    pub(crate) fn pass(&self) -> Option<PackUvs> {
        self.pack_uvs.then(|| {
            PackUvs::default()
                .with_padding_px(self.uv_padding.unwrap_or(4))
                .with_target_resolution(self.uv_resolution.unwrap_or(1024))
                .with_scope(match self.uv_scope.unwrap_or(AtlasScope::PerMaterial) {
                    AtlasScope::PerMaterial => UvPackScope::PerMaterial,
                    AtlasScope::Scene => UvPackScope::GlobalScene,
                })
                .with_destination(self.uv_destination.unwrap_or(UvPackDestination::AutoNewSet))
        })
    }
}

fn packing_key_options(pack: PackUvs) -> Result<Value, &'static str> {
    let destination = match pack.destination {
        UvPackDestination::AutoNewSet => "auto".to_string(),
        UvPackDestination::Replace(n) => format!("replace:{n}"),
        UvPackDestination::NewSet(n) => format!("new:{n}"),
        _ => return Err("unknown UV packing destination"),
    };
    let scope = match pack.scope {
        UvPackScope::GlobalScene => "scene",
        UvPackScope::PerMaterial => "per-material",
        _ => return Err("unknown UV packing scope"),
    };
    let density = match pack.texel_density {
        UvTexelDensity::NormalizeMeshLocalArea => "normalize-mesh-local-area",
        UvTexelDensity::PreserveRelative => "preserve-relative",
        _ => return Err("unknown UV texel density"),
    };
    Ok(json!({
        "algorithm_version": PackUvs::ALGORITHM_VERSION,
        "source_set": pack.source_set,
        "destination": destination,
        "padding_px": pack.padding_px,
        "target_resolution": pack.target_resolution,
        "scope": scope,
        "texel_density": density,
        "allow_rotation": pack.allow_rotation,
    }))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum EngineTarget {
    Unity,
    Unreal,
    Godot,
    Bevy,
    Web,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NormalHandedness {
    Auto,
    Opengl,
    Directx,
}

impl NormalHandedness {
    pub(crate) fn map_convention(self) -> Option<NormalMapHandedness> {
        match self {
            Self::Auto => None,
            Self::Opengl => Some(NormalMapHandedness::OpenGl),
            Self::Directx => Some(NormalMapHandedness::DirectX),
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum ExportFormatArg {
    Glb,
    Gltf,
    Usdz,
    Usda,
    Usdc,
    #[value(name = "3mf")]
    ThreeMf,
    Obj,
    Stl,
    Ply,
    Urdf,
    Mjcf,
}

impl ExportFormatArg {
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Glb => "glb",
            Self::Gltf => "gltf",
            Self::Usdz => "usdz",
            Self::Usda => "usda",
            Self::Usdc => "usdc",
            Self::ThreeMf => "3mf",
            Self::Obj => "obj",
            Self::Stl => "stl",
            Self::Ply => "ply",
            Self::Urdf => "urdf",
            Self::Mjcf => "mjcf",
        }
    }
}

#[derive(Clone, Copy, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FailOn {
    Error,
    Warning,
    Info,
}

#[derive(Args)]
pub(crate) struct ContactArgs {
    /// Audit physical contact, penetration, and clearance between visible bodies.
    #[arg(long)]
    check_contacts: bool,
    /// Audit contacts for these geometry roles [default: automatic collider selection].
    #[arg(long, value_enum)]
    contact_roles: Option<ContactRoles>,
    /// Maximum surface distance counted as contact [default: 0.0001 m].
    #[arg(long, value_name = "METERS", value_parser = nonnegative_meters)]
    contact_tolerance: Option<f64>,
    /// Maximum distance counted as a near gap [default: 0.005 m].
    #[arg(long, value_name = "METERS", value_parser = nonnegative_meters)]
    near_gap: Option<f64>,
    /// Raise non-exempted near gaps from info to warnings when auditing contacts.
    #[arg(long)]
    warn_on_near_gap: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum ContactRoles {
    All,
    Collider,
    Visual,
    Manufacturing,
    StructuralVisual,
}

impl From<ContactRoles> for GeometryRoleFilter {
    fn from(role: ContactRoles) -> Self {
        match role {
            ContactRoles::All => Self::All,
            ContactRoles::Collider => Self::CollisionOnly,
            ContactRoles::Visual => Self::VisualOnly,
            ContactRoles::Manufacturing => Self::Manufacturable,
            ContactRoles::StructuralVisual => Self::StructuralVisual,
        }
    }
}

impl ContactArgs {
    pub(crate) fn enabled(&self) -> bool {
        self.check_contacts || self.contact_roles.is_some()
    }

    pub(crate) fn check_flags(&self, uses_contact_config: bool) -> Result<(), &'static str> {
        if self.warn_on_near_gap && !self.enabled() {
            return Err("--warn-on-near-gap requires --check-contacts or --contact-roles.");
        }
        if !self.enabled()
            && !uses_contact_config
            && (self.contact_tolerance.is_some() || self.near_gap.is_some())
        {
            return Err(
                "--contact-tolerance and --near-gap require --check-contacts, --kinematic-sweep, or a contact preview.",
            );
        }
        let config = self.config();
        if config.contact_tolerance_meters > config.near_gap_threshold_meters {
            return Err("--contact-tolerance must not exceed --near-gap.");
        }
        Ok(())
    }

    pub(crate) fn config(&self) -> ContactAuditConfig {
        let mut config =
            ContactAuditConfig::default().with_role_filter(self.contact_roles.map(Into::into));
        config.enabled = self.enabled();
        if let Some(tolerance) = self.contact_tolerance {
            config.contact_tolerance_meters = tolerance;
        }
        if let Some(gap) = self.near_gap {
            config.near_gap_threshold_meters = gap;
        }
        config.warn_on_near_gap = self.warn_on_near_gap;
        config
    }
}

pub(super) fn nonnegative_meters(raw: &str) -> Result<f64, &'static str> {
    raw.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or("expected a finite nonnegative distance in meters")
}

#[derive(Args)]
pub(crate) struct SweepArgs {
    /// Check sampled joint poses for intersections.
    #[arg(long)]
    pub(crate) kinematic_sweep: bool,
    /// Samples per joint [default: 9, range: 2-33]. For build and lint sweeps with
    /// three or more axes, an explicit value scales the pose budget by the axis count.
    #[arg(long, value_parser = clap::value_parser!(u8).range(2..=33), requires = "kinematic_sweep")]
    pub(crate) sweep_samples: Option<u8>,
    /// Allow direct joint neighbors to intersect while retaining them in the report.
    #[arg(long, requires = "kinematic_sweep")]
    pub(crate) exempt_direct_joint_neighbors: bool,
}

#[derive(Args)]
pub(crate) struct LintArgs {
    /// Input asset or .bzi or .json recipe.
    pub(crate) input: PathBuf,
    /// Override a declared recipe parameter.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Surface bake and procedural texture quality for recipes.
    #[arg(long, value_enum, default_value = "production")]
    pub(crate) quality: super::BuildQuality,
    /// Write a structured audit report to stdout.
    #[arg(long)]
    pub(crate) json: bool,
    /// Select the engine's audit rules and texture budgets.
    #[arg(long, value_enum)]
    pub(crate) target: Option<EngineTarget>,
    /// Simulate export in memory and include its representation losses.
    #[arg(long, value_enum)]
    pub(crate) for_export: Option<ExportFormatArg>,
    /// Audit evaluated bounds, grounding, and enabled contacts at this time in seconds.
    #[arg(long, value_name = "SEC", value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP", requires = "pose_at")]
    pub(crate) clip: Option<String>,
    #[command(flatten)]
    pub(crate) contacts: ContactArgs,
    #[command(flatten)]
    pub(crate) sweep: SweepArgs,
    /// Return status 1 if a finding reaches this severity.
    #[arg(long, value_enum, default_value_t = FailOn::Error)]
    pub(crate) fail_on: FailOn,
    /// Override the maximum recommended texture width or height.
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) max_texture_size: Option<u32>,
    /// Select the zero-based source scene in a glTF, GLB, or VRM asset.
    #[arg(long, value_name = "INDEX")]
    pub(crate) scene: Option<usize>,
    /// Ignore node extras.baozi when importing glTF or GLB.
    #[arg(long)]
    pub(crate) ignore_baozi_extras: bool,
    /// Report stage progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RenderLayout {
    #[value(
        alias = "ortho-quad",
        alias = "ortho_quad",
        help = "Four orthographic views. Also accepts ortho-quad"
    )]
    Quad,
    Single,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum RenderView {
    Iso,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum RenderMode {
    Clay,
    Normals,
    Wireframe,
    Meshlets,
    Albedo,
    Shaded,
    Contact,
    PartId,
    /// Linear grayscale depth against an opaque black background.
    Depth,
}

#[derive(Clone, Copy, Default, ValueEnum)]
pub(crate) enum NormalWeightingArg {
    #[default]
    TriangleArea,
    FaceWeighted,
}

impl From<NormalWeightingArg> for NormalWeighting {
    fn from(weighting: NormalWeightingArg) -> Self {
        match weighting {
            NormalWeightingArg::TriangleArea => Self::TriangleArea,
            NormalWeightingArg::FaceWeighted => Self::FaceWeighted,
        }
    }
}

#[derive(Args)]
pub(crate) struct InspectionArgs {
    /// Use the studio environment for shaded previews.
    #[arg(long)]
    pub(crate) studio_ibl: bool,
    /// Draw a single orbit view with azimuth and elevation in degrees.
    #[arg(long, value_name = "AZ,EL", value_parser = parse_orbit, allow_hyphen_values = true, conflicts_with = "view")]
    pub(crate) orbit: Option<[f64; 2]>,
    /// Frame visible parts by occurrence label, subtree path, or node or mesh name.
    /// `baozi inspect --json` lists exact occurrence labels for assets.
    #[arg(long, value_name = "NAME")]
    pub(crate) focus_part: Option<String>,
    /// Set context opacity when focusing [default: 0.18].
    #[arg(long, value_name = "ALPHA", value_parser = parse_ghost_alpha, allow_hyphen_values = true)]
    pub(crate) ghost_alpha: Option<f64>,
    /// Keep the half-space dot(point, unit normal) <= offset in world meters.
    #[arg(long, value_name = "NX,NY,NZ,OFFSET", value_parser = parse_clip_plane, allow_hyphen_values = true)]
    pub(crate) clip_plane: Option<RenderClipPlane>,
}

impl InspectionArgs {
    pub(crate) fn check_layout(
        &self,
        layout: Option<RenderLayout>,
        view: bool,
    ) -> Result<(), &'static str> {
        if matches!(layout, Some(RenderLayout::Quad)) {
            if view {
                return Err("--view requires a single view. Omit --layout or use --layout single.");
            }
            if self.orbit.is_some() {
                return Err(
                    "--orbit requires a single view. Omit --layout or use --layout single.",
                );
            }
        }
        Ok(())
    }

    pub(crate) fn preview_inspection(&self) -> PreviewInspection {
        let mut inspection = PreviewInspection::default();
        inspection.focus_part.clone_from(&self.focus_part);
        if let Some(alpha) = self.ghost_alpha {
            inspection.ghost_alpha = alpha as f32;
        }
        inspection.clip_plane = self.clip_plane.map(|plane| PreviewClipPlane {
            normal: plane.normal,
            offset_m: plane.offset_m,
        });
        inspection
    }
}

fn comma_numbers<const N: usize>(raw: &str) -> Option<[f64; N]> {
    let mut values = [0.0; N];
    let mut parts = raw.split(',');
    for value in &mut values {
        *value = parts.next()?.trim().parse().ok()?;
    }
    parts.next().is_none().then_some(values)
}

fn parse_orbit(raw: &str) -> Result<[f64; 2], String> {
    let angles = comma_numbers(raw).ok_or("expected azimuth,elevation in degrees")?;
    let [azimuth, elevation] = angles;
    PreviewView::orbit_deg(azimuth, elevation).map_err(|error| error.to_string())?;
    Ok(angles)
}

fn parse_ghost_alpha(raw: &str) -> Result<f64, &'static str> {
    raw.parse::<f64>()
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or("expected an opacity in [0, 1]")
}

fn parse_clip_plane(raw: &str) -> Result<RenderClipPlane, String> {
    let [x, y, z, offset_m] = comma_numbers(raw).ok_or("expected nx,ny,nz,offset")?;
    let normal = [x, y, z];
    PreviewClipPlane::new(normal, offset_m).map_err(|error| error.to_string())?;
    Ok(RenderClipPlane { normal, offset_m })
}

#[derive(Args)]
pub(crate) struct RenderArgs {
    pub(crate) input: PathBuf,
    /// PNG path for one mode. With multiple modes, use a prefix or a directory such as quad/.
    pub(crate) output: PathBuf,
    /// Override a declared recipe parameter.
    #[arg(short = 'P', long = "param", value_name = "KEY=VALUE")]
    pub(crate) params: Vec<String>,
    /// Arrange four panels (default), or one panel when --view or --orbit is given.
    #[arg(long, value_enum)]
    pub(crate) layout: Option<RenderLayout>,
    /// View for the single layout [default: iso].
    #[arg(long, value_enum)]
    pub(crate) view: Option<RenderView>,
    /// One or more comma-separated render modes.
    #[arg(
        long = "mode",
        value_enum,
        value_delimiter = ',',
        default_value = "clay"
    )]
    pub(crate) modes: Vec<RenderMode>,
    /// Output width and height [default: 1024 for quad, 512 for single].
    #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(2..=2048))]
    pub(crate) size: Option<u32>,
    /// Hide the ground grid.
    #[arg(long)]
    pub(crate) no_grid: bool,
    /// Hide panel labels and orientation axes.
    #[arg(long)]
    pub(crate) no_overlay: bool,
    /// Add depth-buffer ambient occlusion in supported modes.
    #[arg(long)]
    pub(crate) ssao: bool,
    /// Draw a metric scale bar and model dimensions.
    #[arg(long)]
    pub(crate) show_dimensions: bool,
    #[command(flatten)]
    pub(crate) inspection: InspectionArgs,
    /// Disable crimson tinting of backfaces.
    #[arg(long)]
    pub(crate) no_backface_highlight: bool,
    /// Render the evaluated pose at this time in seconds.
    #[arg(long, value_name = "SEC", value_parser = finite_seconds, allow_negative_numbers = true)]
    pub(crate) pose_at: Option<f64>,
    /// Clip name or zero-based index [default: first]. Use name:0 for a numeric name.
    #[arg(long, value_name = "CLIP", requires = "pose_at")]
    pub(crate) clip: Option<String>,
    /// Maximum candidate triangles across all placements.
    #[arg(long, value_name = "COUNT")]
    pub(crate) max_triangles: Option<usize>,
    /// Maximum visible mesh placements.
    #[arg(long, value_name = "COUNT")]
    pub(crate) max_instances: Option<usize>,
    /// Maximum estimated preview working memory in MiB [default: 128].
    #[arg(long, value_name = "MB")]
    pub(crate) max_memory_mb: Option<usize>,
    /// Select the zero-based source scene in a glTF, GLB, or VRM asset.
    #[arg(long, value_name = "INDEX")]
    pub(crate) scene: Option<usize>,
    /// Report stage progress to stderr.
    #[arg(long)]
    pub(crate) progress: bool,
    /// Write a structured preview and coverage report to stdout.
    #[arg(long)]
    pub(crate) json: bool,
    #[command(flatten)]
    pub(crate) import: ImportArgs,
}

impl RenderArgs {
    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        self.inspection
            .check_layout(self.layout, self.view.is_some())?;
        if self.modes.is_empty() {
            return Err("--mode requires at least one render mode.");
        }
        Ok(())
    }
}
