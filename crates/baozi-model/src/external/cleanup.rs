#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::ExternalCleanupStep;

/// Validates an external cleanup sequence and its authored step parameters.
///
/// Requires 1 to 32 steps. Returns an invalid-recipe error if a step's
/// parameters fall outside the supported ranges or specify conflicting targets.
pub fn validate_cleanup_steps(steps: &[ExternalCleanupStep]) -> Result<(), ModelError> {
    if !(1..=32).contains(&steps.len()) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "condition_external requires 1..=32 steps",
        ));
    }
    for (index, step) in steps.iter().enumerate() {
        let message = match *step {
            ExternalCleanupStep::Simplify {
                target_ratio,
                target_triangles,
                ..
            } if !matches!((target_ratio, target_triangles), (Some(ratio), None) if ratio > 0.0 && ratio <= 1.0)
                && !matches!((target_ratio, target_triangles), (None, Some(1..))) =>
            {
                "simplify requires target_ratio in (0, 1] or target_triangles >= 1, exclusively"
            }
            ExternalCleanupStep::Simplify {
                max_error: Some(error),
                ..
            } if !(0.0..=f64::from(f32::MAX)).contains(&error)
                || (error != 0.0 && error as f32 == 0.0) =>
            {
                "simplify max_error must be nonnegative and representable in f32 mesh-local units"
            }
            ExternalCleanupStep::RecomputeNormals {
                smooth_angle_deg: Some(angle),
                ..
            } if !(0.0..=180.0).contains(&angle) => {
                "recompute_normals smooth_angle_deg must be within 0..=180"
            }
            _ => continue,
        };
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            format!("condition_external step {index}: {message}"),
        ));
    }
    Ok(())
}

/// Cooperative interruption settings shared by the evaluator and the cleanup host.
#[derive(Debug, Clone, Copy)]
pub struct ExternalCleanupControl<'a> {
    /// Flag polled while preparing and running cleanup steps.
    pub cancellation: &'a CancellationToken,
    /// Optional monotonic deadline for the build on native targets.
    #[cfg(not(target_arch = "wasm32"))]
    pub deadline: Option<Instant>,
}

impl ExternalCleanupControl<'_> {
    /// Returns an interruption error when cancellation or deadline expiry is observed.
    pub fn check(&self) -> Result<(), ModelError> {
        CsgControl {
            cancel: Some(self.cancellation),
            #[cfg(not(target_arch = "wasm32"))]
            deadline: self.deadline,
            #[cfg(target_arch = "wasm32")]
            deadline: None,
        }
        .check()
    }
}

/// Results of a host cleanup operation, in authored step order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCleanupReport {
    /// Logical asset reference in the recipe.
    pub logical_ref: String,
    /// Name of the cleanup definition.
    pub def_name: String,
    /// Versioned identity supplied by the host cleanup implementation.
    pub adapter_tag: String,
    /// Individual step results in execution order.
    pub steps: Vec<ExternalCleanupStepReport>,
}

/// Counts and diagnostics reported directly by one cleanup step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCleanupStepReport {
    /// Zero-based step index within the cleanup definition.
    pub step_index: usize,
    /// Stable name of the authored cleanup step.
    pub step_name: String,
    /// Whether the pass ran and changed the source.
    pub status: ExternalCleanupStepStatus,
    /// Faces in triangle lists, strips, and fans before the step.
    pub triangles_before: usize,
    /// Faces in triangle lists, strips, and fans after the step.
    pub triangles_after: usize,
    /// Stored vertex positions before the step.
    pub vertices_before: usize,
    /// Stored vertex positions after the step.
    pub vertices_after: usize,
    /// Bounded diagnostics in pass order.
    pub diagnostics: Vec<ExternalCleanupDiagnostic>,
    /// Number of diagnostics omitted by the host's limit.
    pub dropped_diagnostics: usize,
    /// Highest severity among omitted diagnostics, when any were dropped.
    pub max_dropped_severity: Option<ExternalCleanupSeverity>,
}

/// Observed effect of a cleanup step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExternalCleanupStepStatus {
    /// Changed the applicable geometry.
    Applied,
    /// Ran successfully and found no changes to make.
    NoChange,
    /// Skipped the operation on the source geometry.
    Skipped,
    /// Ran on some geometry and skipped the rest.
    Partial,
}

/// Severity of a cleanup diagnostic, in increasing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExternalCleanupSeverity {
    /// Additional information about an operation.
    Info,
    /// A recoverable issue that may affect the result.
    Warning,
    /// A serious issue reported by a pass.
    Error,
}

/// A cleanup diagnostic with a stable code and optional source entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCleanupDiagnostic {
    /// Stable code identifying the condition reported by the pass.
    pub code: String,
    /// Severity of the observation.
    pub severity: ExternalCleanupSeverity,
    /// Human-readable description.
    pub message: String,
    /// Zero-based mesh arena index in the source scene, before append.
    pub source_mesh: Option<u32>,
    /// Zero-based primitive index within `source_mesh`, when applicable.
    pub source_primitive: Option<u32>,
}
