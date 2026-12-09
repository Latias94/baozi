use baozi_core::{Axis, SceneSpace};

use crate::EvalError;

use super::{AuditConfig, AuditReport, AuditSeverity, AuditSourceFormat, AuditTarget, target_hint};

const GROUND_HINT: &str = "baozi convert <in> <out> --ground";
const NORMALIZE_HINT: &str = "baozi convert <in> <out> --unit m --normalize-extent 1.0";

pub(super) fn audit(
    extrema: Option<([f64; 3], [f64; 3])>,
    space: SceneSpace,
    config: &AuditConfig,
    report: &mut AuditReport,
) -> Result<(), EvalError> {
    let Some((min, max)) = extrema else {
        report.push_finding(
            AuditSeverity::Warning,
            "bounds.empty",
            "No finite bounds are available for the scene geometry.",
            None,
            None,
        );
        return Ok(());
    };
    let scale = report.metrics.unit_scale_to_meters;
    let min_meters = min.map(|value| value * scale);
    let max_meters = max.map(|value| value * scale);
    let extents = std::array::from_fn(|axis| {
        // Measure before scaling to preserve small extents far from the origin.
        let extent = max[axis] - min[axis];
        if extent.is_finite() {
            extent * scale
        } else {
            max_meters[axis] - min_meters[axis]
        }
    });
    if !min_meters
        .into_iter()
        .chain(max_meters)
        .chain(extents)
        .all(f64::is_finite)
    {
        return Err(EvalError::NonFinite("metric bounds"));
    }
    let longest = extents.into_iter().fold(0.0, f64::max);
    let up = space.up_axis.unwrap_or(match config.source_format {
        AuditSourceFormat::Stl => Axis::PosZ,
        _ => Axis::PosY,
    });
    let [vertical, horizontal_a, horizontal_b] = match up {
        Axis::PosX | Axis::NegX => [0, 1, 2],
        Axis::PosY | Axis::NegY => [1, 0, 2],
        Axis::PosZ | Axis::NegZ => [2, 0, 1],
    };
    let min_up = if up.components()[vertical] > 0 {
        min_meters[vertical]
    } else {
        -max_meters[vertical]
    };
    let metrics = &mut report.metrics;
    metrics.bounds_min_meters = Some(min_meters);
    metrics.bounds_max_meters = Some(max_meters);
    metrics.extents_meters = Some(extents);
    metrics.min_up_meters = Some(min_up);
    metrics.max_extent_meters = Some(longest);

    if min_up.abs() > config.ground_tolerance_meters {
        report.push_finding(
            AuditSeverity::Warning,
            "bounds.ungrounded",
            format!("The lowest bound along {up} is {min_up} m relative to the ground plane."),
            Some(min_up),
            Some(GROUND_HINT.into()),
        );
    }
    if longest > 0.0 && longest < config.min_extent_meters {
        report.push_finding(
            AuditSeverity::Warning,
            "bounds.tiny_extent",
            format!(
                "The longest extent of {longest} m is below the {} m minimum.",
                config.min_extent_meters
            ),
            Some(longest),
            Some(NORMALIZE_HINT.into()),
        );
    }
    if longest > config.max_extent_meters {
        report.push_finding(
            AuditSeverity::Warning,
            "bounds.huge_extent",
            format!(
                "The longest extent of {longest} m exceeds the {} m maximum.",
                config.max_extent_meters
            ),
            Some(longest),
            Some(NORMALIZE_HINT.into()),
        );
    }

    let center_a = min[horizontal_a].midpoint(max[horizontal_a]) * scale;
    let center_b = min[horizontal_b].midpoint(max[horizontal_b]) * scale;
    let distance = center_a.hypot(center_b);
    if distance > (longest * 10.0).max(100.0) {
        if !distance.is_finite() {
            return Err(EvalError::NonFinite("horizontal bounds distance"));
        }
        report.push_finding(
            AuditSeverity::Warning,
            "bounds.far_from_origin",
            format!("The bounds center is {distance} m from the origin on the ground plane."),
            Some(distance),
            Some(GROUND_HINT.into()),
        );
    }
    Ok(())
}

pub(super) fn audit_conventions(space: SceneSpace, report: &mut AuditReport) {
    let gltf = SceneSpace::GLTF;
    if matches!(
        report.target,
        AuditTarget::Bevy | AuditTarget::Godot | AuditTarget::Web
    ) && ((space.up_axis.is_some() && space.up_axis != gltf.up_axis)
        || (space.handedness.is_some() && space.handedness != gltf.handedness)
        || (space.unit_scale_to_meters.is_some()
            && space.unit_scale_to_meters != gltf.unit_scale_to_meters))
    {
        report.push_finding(
            AuditSeverity::Info,
            "space.non_gltf_conventions",
            "The scene declares an up axis, handedness, or length unit that differs from glTF's +Y, right-handed, meter conventions.",
            None,
            Some(target_hint(report.target)),
        );
    }
}
