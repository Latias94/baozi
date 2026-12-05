use super::ContactAuditConfig;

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

/// Delivery target and thresholds for scene audit findings.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct AuditConfig {
    /// Delivery target for this audit. Defaults to [`AuditTarget::None`].
    pub target: AuditTarget,
    /// Maximum image width or height in pixels. Defaults to 2048 for Web and 4096 otherwise.
    pub max_texture_dimension: Option<u32>,
    /// Maximum payload bytes for one image. Defaults to 4 MiB.
    pub max_single_image_bytes: Option<usize>,
    /// Maximum combined image payload bytes. Defaults to 16 MiB for Web and 64 MiB otherwise.
    pub max_total_image_bytes: Option<usize>,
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
            max_texture_dimension: None,
            max_single_image_bytes: None,
            max_total_image_bytes: None,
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

    /// Overrides the image dimension limit in pixels. Pass `None` to use the target default.
    #[must_use]
    pub fn with_max_texture_dimension(mut self, limit: impl Into<Option<u32>>) -> Self {
        self.max_texture_dimension = limit.into();
        self
    }

    /// Overrides the per-image budget in bytes. Pass `None` to use the default.
    #[must_use]
    pub fn with_max_single_image_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_single_image_bytes = limit.into();
        self
    }

    /// Overrides the combined image budget in bytes. Pass `None` to use the target default.
    #[must_use]
    pub fn with_max_total_image_bytes(mut self, limit: impl Into<Option<usize>>) -> Self {
        self.max_total_image_bytes = limit.into();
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
        self.max_single_image_bytes.unwrap_or(4 * 1024 * 1024)
    }

    pub(super) fn total_image_byte_limit(&self) -> usize {
        self.max_total_image_bytes
            .unwrap_or(if self.target == AuditTarget::Web {
                16 * 1024 * 1024
            } else {
                64 * 1024 * 1024
            })
    }
}
