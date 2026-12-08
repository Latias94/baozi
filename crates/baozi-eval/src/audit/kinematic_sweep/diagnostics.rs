use super::KinematicSweepReport;
use crate::audit::{AuditFinding, AuditSeverity};

impl KinematicSweepReport {
    /// Returns the warning to show when the sweep could only evaluate the authored rest pose.
    ///
    /// Admission failures that prevented sampling are reported through `incomplete_reason`.
    pub fn no_joints_warning(&self) -> Option<AuditFinding> {
        (self.movable_joints.is_empty() && self.pose_evaluations > 0).then(|| AuditFinding {
            code: "kinematic_sweep.no_joints",
            severity: AuditSeverity::Warning,
            message: "The scene has no articulated joints to sweep".into(),
            subject: None,
            metric: None,
            hint: Some(
                "Run --kinematic-sweep on a .bzi, .usdz, .urdf, or .mjcf with movable joints."
                    .into(),
            ),
            witness_m: None,
        })
    }
}
