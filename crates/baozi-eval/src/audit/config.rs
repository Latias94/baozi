use super::ContactAuditConfig;

const DEFAULT_SINGLE_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Delivery target whose texture budgets and asset conventions guide the audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum AuditTarget {
    /// Apply general delivery checks.
    #[default]
    None,
    /// Unity delivery.
    Unity,
    /// Unreal Engine delivery.
    Unreal,
    /// Godot delivery.
    Godot,
    /// Bevy delivery.
    Bevy,
    /// Web delivery with smaller default texture budgets.
    Web,
}

impl AuditTarget {
    /// Returns the stable lowercase target name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Unity => "unity",
            Self::Unreal => "unreal",
            Self::Godot => "godot",
            Self::Bevy => "bevy",
            Self::Web => "web",
        }
    }
}

/// Source formats with specific scene audit conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[non_exhaustive]
pub enum AuditSourceFormat {
    /// Apply ordinary geometry checks, using known source metadata when available.
    #[default]
    Other,
    /// 3MF derives normals from triangle winding.
    ThreeMf,
    /// STL stores facet normals and defaults to `+Z` for bounds audits when up is unspecified.
    Stl,
    /// OpenUSD can carry tangent frames in `primvars:tangents`.
    Usd,
    /// Wavefront OBJ has no standard vertex tangent attribute.
    Obj,
}

/// Delivery target and thresholds for scene audit findings.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AuditConfig {
    /// Delivery target for this audit. Defaults to [`AuditTarget::None`].
    pub target: AuditTarget,
    /// Source format's geometry conventions. Defaults to [`AuditSourceFormat::Other`].
    pub source_format: AuditSourceFormat,
    /// Maximum image width or height in pixels. Defaults to 2048 for Web and 4096 otherwise.
    pub max_texture_dimension: Option<u32>,
    /// Maximum payload bytes for one image. Defaults to 4 MiB.
    pub max_single_image_bytes: Option<usize>,
    /// Maximum combined image payload bytes. Defaults to 16 MiB for Web and 64 MiB otherwise.
    pub max_total_image_bytes: Option<usize>,
    /// Maximum estimated base-level RGBA8 GPU bytes for one image. Defaults to 4 MiB or
    /// a larger explicit `max_single_image_bytes`. Only non-KTX2 images with known positive
    /// dimensions count.
    pub max_single_image_gpu_bytes: Option<usize>,
    /// Maximum combined estimated base-level RGBA8 GPU bytes. Defaults to 16 MiB for Web
    /// and 64 MiB otherwise, or a larger explicit `max_total_image_bytes`.
    pub max_total_image_gpu_bytes: Option<usize>,
    /// Maximum absolute distance from the ground plane, in meters. Defaults to 0.01.
    pub ground_tolerance_meters: f64,
    /// Minimum recommended longest bound extent in meters. Defaults to 0.01.
    pub min_extent_meters: f64,
    /// Maximum recommended longest bound extent in meters. Defaults to 100.
    pub max_extent_meters: f64,
    /// Opt-in narrow-phase contact audit settings. Disabled by default.
    pub contacts: ContactAuditConfig,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            target: AuditTarget::None,
            source_format: AuditSourceFormat::Other,
            max_texture_dimension: None,
            max_single_image_bytes: None,
            max_total_image_bytes: None,
            max_single_image_gpu_bytes: None,
            max_total_image_gpu_bytes: None,
            ground_tolerance_meters: 0.01,
            min_extent_meters: 0.01,
            max_extent_meters: 100.0,
            contacts: ContactAuditConfig::default(),
        }
    }
}

impl AuditConfig {
    /// Creates an audit configuration with the selected target's default thresholds.
    pub fn for_target(target: AuditTarget) -> Self {
        Self::default().with_target(target)
    }

    /// Selects the delivery target and its defaults for unset image thresholds.
    #[must_use]
    pub fn with_target(mut self, target: AuditTarget) -> Self {
        self.target = target;
        self
    }

    /// Sets the source format used to interpret missing geometry attributes and bounds conventions.
    #[must_use]
    pub fn with_source_format(mut self, format: AuditSourceFormat) -> Self {
        self.source_format = format;
        self
    }

    /// Overrides the image dimension limit in pixels. Pass `None` to use the target default.
    #[must_use]
    pub fn with_max_texture_dimension(mut self, limit: impl Into<Option<u32>>) -> Self {
        self.max_texture_dimension = limit.into();
        self
    }

    /// Overrides the per-image payload budget in bytes. Pass `None` to use the default.
    /// A larger limit also raises the GPU default unless the GPU budget is set explicitly.
    #[must_use]
    pub fn with_max_single_image_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_single_image_bytes = limit.into();
        self
    }

    /// Overrides the combined image payload budget in bytes. Pass `None` to use the target default.
    /// A larger limit also raises the GPU default unless the GPU budget is set explicitly.
    #[must_use]
    pub fn with_max_total_image_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_total_image_bytes = limit.into();
        self
    }

    /// Overrides the estimated GPU budget per image. Pass `None` to restore its default.
    #[must_use]
    pub fn with_max_single_image_gpu_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_single_image_gpu_bytes = limit.into();
        self
    }

    /// Overrides the combined estimated GPU budget. Pass `None` to restore its target default.
    #[must_use]
    pub fn with_max_total_image_gpu_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_total_image_gpu_bytes = limit.into();
        self
    }

    /// Sets the maximum absolute distance from the ground plane in meters.
    #[must_use]
    pub fn with_ground_tolerance_meters(mut self, tolerance: f64) -> Self {
        self.ground_tolerance_meters = tolerance;
        self
    }

    /// Sets the minimum recommended longest bound extent in meters.
    #[must_use]
    pub fn with_min_extent_meters(mut self, extent: f64) -> Self {
        self.min_extent_meters = extent;
        self
    }

    /// Sets the maximum recommended longest bound extent in meters.
    #[must_use]
    pub fn with_max_extent_meters(mut self, extent: f64) -> Self {
        self.max_extent_meters = extent;
        self
    }

    pub(super) fn texture_dimension_limit(&self) -> u32 {
        self.max_texture_dimension
            .unwrap_or(if self.target == AuditTarget::Web {
                2048
            } else {
                4096
            })
    }

    pub(super) fn single_image_byte_limit(&self) -> usize {
        self.max_single_image_bytes
            .unwrap_or(DEFAULT_SINGLE_IMAGE_BYTES)
    }

    pub(super) fn total_image_byte_limit(&self) -> usize {
        self.max_total_image_bytes
            .unwrap_or(self.default_total_image_byte_limit())
    }

    pub(super) fn single_image_gpu_byte_limit(&self) -> usize {
        self.max_single_image_gpu_bytes
            .unwrap_or(DEFAULT_SINGLE_IMAGE_BYTES.max(self.single_image_byte_limit()))
    }

    pub(super) fn total_image_gpu_byte_limit(&self) -> usize {
        self.max_total_image_gpu_bytes.unwrap_or(
            self.default_total_image_byte_limit()
                .max(self.total_image_byte_limit()),
        )
    }

    fn default_total_image_byte_limit(&self) -> usize {
        if self.target == AuditTarget::Web {
            16 * 1024 * 1024
        } else {
            64 * 1024 * 1024
        }
    }
}

/// Sampling and contact limits for a kinematic sweep.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct KinematicSweepConfig {
    /// Number of samples per movable joint in Cartesian grids, in `2..=256`. Defaults to nine.
    pub samples_per_joint: usize,
    /// Samples joint combinations, using pair grids for two axes and Halton sampling for more.
    /// Enabled by default.
    pub check_pairs: bool,
    /// Maximum number of pairs for the two-axis grid. Defaults to six.
    pub max_joint_pairs: usize,
    /// Maximum number of pose evaluations to admit, including rest. Defaults to 256.
    pub max_pose_evaluations: usize,
    /// Allows direct parent-child joint neighbors to intersect while retaining their evidence.
    /// Disabled by default.
    pub exempt_direct_joint_neighbors: bool,
    /// Contact tolerances and mating exemptions, with memory shared by the sweep and each audit.
    pub contacts: ContactAuditConfig,
}

impl Default for KinematicSweepConfig {
    fn default() -> Self {
        Self {
            samples_per_joint: 9,
            check_pairs: true,
            max_joint_pairs: 6,
            max_pose_evaluations: 256,
            exempt_direct_joint_neighbors: false,
            contacts: ContactAuditConfig::default(),
        }
    }
}

impl KinematicSweepConfig {
    /// Sets the grid density for each movable joint.
    #[must_use]
    pub fn with_samples_per_joint(mut self, samples: usize) -> Self {
        self.samples_per_joint = samples;
        self
    }

    /// Sets the contact audit used at each sampled pose.
    #[must_use]
    pub fn with_contacts(mut self, contacts: ContactAuditConfig) -> Self {
        self.contacts = contacts;
        self
    }
}
