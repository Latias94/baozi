use baozi_core::GeometryRoleFilter;
use baozi_eval::audit::{ContactAuditConfig, KinematicSweepConfig};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{FindingSeverity, error::invalid};

/// An authored pose or an animation sample evaluated independently for each scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum PoseRequest {
    /// Use the authored rest pose.
    Rest {},
    /// Evaluate one clip at the requested time.
    AtTime {
        /// Scene-independent clip selector.
        #[serde(default)]
        clip: ClipSelector,
        /// Sample time in seconds.
        time_seconds: f64,
    },
}

impl Default for PoseRequest {
    fn default() -> Self {
        Self::Rest {}
    }
}

/// Selects a clip by author name, source index, or the scene's first clip.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum ClipSelector {
    /// Select the first clip and fall back to rest for an unanimated scene.
    #[default]
    DefaultFirst,
    /// Select a zero-based clip index.
    Index(usize),
    /// Select an exact, unambiguous clip name.
    Name(String),
}

impl From<&PoseRequest> for baozi_eval::PoseRequest {
    fn from(value: &PoseRequest) -> Self {
        match value {
            PoseRequest::Rest {} => Self::Rest,
            PoseRequest::AtTime { clip, time_seconds } => Self::AtTime {
                clip: match clip {
                    ClipSelector::DefaultFirst => baozi_eval::ClipSelector::DefaultFirst,
                    ClipSelector::Index(index) => baozi_eval::ClipSelector::Index(*index),
                    ClipSelector::Name(name) => baozi_eval::ClipSelector::Name(name.clone()),
                },
                time_seconds: *time_seconds,
            },
        }
    }
}

/// Physical contact detection and resource limits used in verification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct ContactConfig {
    /// Includes physical contact findings in the audit.
    pub enabled: bool,
    /// Surface contact tolerance in meters.
    pub contact_tolerance_meters: f64,
    /// Maximum near-gap distance in meters.
    pub near_gap_threshold_meters: f64,
    /// Report non-exempted near gaps as warnings.
    pub warn_on_near_gap: bool,
    /// Reject classified unknown pairs. Budget exhaustion always rejects verification.
    pub fail_on_unknown: bool,
    /// Maximum number of visible bodies to extract.
    pub max_bodies: usize,
    /// Maximum number of narrow-phase candidate pairs.
    pub max_candidate_pairs: usize,
    /// Maximum number of triangle checks and separate mating work steps.
    pub max_triangle_checks: usize,
    /// Maximum number of detailed pair findings retained by the producer.
    pub max_reported_pairs: usize,
    /// Maximum memory used by contact analysis.
    pub max_memory_bytes: usize,
    /// Override automatic collider selection with the specified geometry roles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_filter: Option<GeometryRoleFilter>,
}

impl Default for ContactConfig {
    fn default() -> Self {
        Self::from(&ContactAuditConfig::default())
    }
}

impl From<&ContactAuditConfig> for ContactConfig {
    fn from(config: &ContactAuditConfig) -> Self {
        Self {
            enabled: config.enabled,
            contact_tolerance_meters: config.contact_tolerance_meters,
            near_gap_threshold_meters: config.near_gap_threshold_meters,
            warn_on_near_gap: config.warn_on_near_gap,
            fail_on_unknown: config.fail_on_unknown,
            max_bodies: config.max_bodies,
            max_candidate_pairs: config.max_candidate_pairs,
            max_triangle_checks: config.max_triangle_checks,
            max_reported_pairs: config.max_reported_pairs,
            max_memory_bytes: config.max_memory_bytes,
            role_filter: config.role_filter,
        }
    }
}

impl From<&ContactConfig> for ContactAuditConfig {
    fn from(value: &ContactConfig) -> Self {
        let mut config = Self::default().with_role_filter(value.role_filter);
        config.enabled = value.enabled;
        config.contact_tolerance_meters = value.contact_tolerance_meters;
        config.near_gap_threshold_meters = value.near_gap_threshold_meters;
        config.warn_on_near_gap = value.warn_on_near_gap;
        config.fail_on_unknown = value.fail_on_unknown;
        config.max_bodies = value.max_bodies;
        config.max_candidate_pairs = value.max_candidate_pairs;
        config.max_triangle_checks = value.max_triangle_checks;
        config.max_reported_pairs = value.max_reported_pairs;
        config.max_memory_bytes = value.max_memory_bytes;
        config
    }
}

/// Sampling options for articulated collision verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct KinematicSweepSpec {
    /// Samples per movable joint, between 2 and 33 inclusive.
    pub samples_per_joint: usize,
    /// Sample joint pairs when the scene has at most four movable joints.
    pub check_pairs: bool,
    /// Ignore intersections between direct joint neighbors for the pass/fail decision.
    pub exempt_direct_joint_neighbors: bool,
}

impl Default for KinematicSweepSpec {
    fn default() -> Self {
        let config = KinematicSweepConfig::default();
        Self {
            samples_per_joint: config.samples_per_joint,
            check_pairs: config.check_pairs,
            exempt_direct_joint_neighbors: config.exempt_direct_joint_neighbors,
        }
    }
}

impl KinematicSweepSpec {
    /// Exempts direct parent-child joint neighbors from the intersection gate.
    #[must_use]
    pub const fn with_exempt_direct_joint_neighbors(mut self, exempt: bool) -> Self {
        self.exempt_direct_joint_neighbors = exempt;
        self
    }
}

/// Verification policy shared by edit, lint, and build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct VerifySpec {
    /// Reject a finding at or above this severity.
    pub fail_on: FindingSeverity,
    /// Reject export losses, truncated diagnostics, and exhausted preview texture budgets.
    pub strict: bool,
    /// Override the target's suggested maximum texture dimension.
    pub max_texture_size: Option<u32>,
    /// Include an in-memory export attempt for the named format.
    pub for_export: Option<String>,
    /// Contact thresholds and limits.
    pub contact_config: ContactConfig,
    /// Pose for the audit and requested previews.
    pub pose: PoseRequest,
    /// Run a sampled joint sweep and reject non-exempt intersections or incomplete results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinematic_sweep: Option<KinematicSweepSpec>,
}

impl Default for VerifySpec {
    fn default() -> Self {
        Self {
            fail_on: FindingSeverity::Error,
            strict: true,
            max_texture_size: None,
            for_export: None,
            contact_config: ContactConfig::default(),
            pose: PoseRequest::default(),
            kinematic_sweep: None,
        }
    }
}

impl VerifySpec {
    /// Controls strict checks for output losses and incomplete diagnostics.
    #[must_use]
    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    pub(crate) fn build_default() -> Self {
        Self::default().with_strict(false)
    }

    pub(super) fn deserialize_build_lint<'de, D: Deserializer<'de>>(
        de: D,
    ) -> Result<Option<Self>, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "VerifySpec",
            default = "VerifySpec::build_default",
            deny_unknown_fields
        )]
        struct BuildVerify {
            fail_on: FindingSeverity,
            strict: bool,
            max_texture_size: Option<u32>,
            for_export: Option<String>,
            contact_config: ContactConfig,
            pose: PoseRequest,
            kinematic_sweep: Option<KinematicSweepSpec>,
        }

        #[derive(Deserialize)]
        #[serde(transparent)]
        struct BuildLint(#[serde(with = "BuildVerify")] VerifySpec);

        Ok(Option::<BuildLint>::deserialize(de)?.map(|BuildLint(verify)| verify))
    }

    pub(crate) fn validate(&self) -> Result<(), crate::SessionError> {
        let config = &self.contact_config;
        if self.max_texture_size == Some(0)
            || !config.contact_tolerance_meters.is_finite()
            || !config.near_gap_threshold_meters.is_finite()
            || config.contact_tolerance_meters < 0.0
            || config.near_gap_threshold_meters < config.contact_tolerance_meters
        {
            return Err(invalid("invalid contact thresholds or texture dimension"));
        }
        if let PoseRequest::AtTime { time_seconds, .. } = self.pose
            && !time_seconds.is_finite()
        {
            return Err(invalid("pose time must be finite"));
        }
        if self
            .kinematic_sweep
            .as_ref()
            .is_some_and(|sweep| !(2..=33).contains(&sweep.samples_per_joint))
        {
            return Err(invalid("kinematic sweep requires 2..=33 samples per joint"));
        }
        Ok(())
    }
}
