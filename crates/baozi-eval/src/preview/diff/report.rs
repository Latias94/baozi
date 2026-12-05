use std::collections::BTreeMap;

use crate::preview::{PreviewView, camera::Rect};
use crate::{EvalError, check_cancelled, checkpoint};

use super::admission::Layout;
use super::heatmap::Heatmap;
use super::metrics::measure;
use super::space::{union_bounds, validate_bounds};
use super::{
    Cancel, ComparisonCaptureCoverage, ComparisonPanelCapture, VisualDiffConfig, VisualDiffFailure,
    VisualDiffMode, VisualDiffOutput, VisualDiffThresholds, VisualDiffVerdict, VisualFraming,
    VisualPanelMetrics,
};

pub(super) fn compare(
    left: &[ComparisonPanelCapture],
    right: &[ComparisonPanelCapture],
    config: &VisualDiffConfig,
    layout: &Layout,
    cancel: Cancel<'_>,
) -> Result<VisualDiffOutput, EvalError> {
    let count = layout.viewports.panels.iter().flatten().count();
    if left.len() != count || right.len() != count {
        return Err(EvalError::InvalidData(
            "comparison capture count does not match the layout",
        ));
    }
    let independent_framing = config.framing == VisualFraming::PerSceneFit;
    let left_coverage = &left[0].coverage;
    let right_coverage = &right[0].coverage;
    for coverage in [left_coverage, right_coverage] {
        for bounds in [coverage.visible_bounds_m, coverage.full_bounds_m]
            .into_iter()
            .flatten()
        {
            validate_bounds(bounds)?;
        }
    }
    let union_radius_m = union_bounds(
        left_coverage.visible_bounds_m,
        right_coverage.visible_bounds_m,
    )
    .map_or(1.0, |bounds| bounds.radius());
    if !union_radius_m.is_finite() {
        return Err(EvalError::NonFinite("comparison bounds radius"));
    }
    let union_radius_m = if union_radius_m > 0.0 {
        union_radius_m
    } else {
        1.0
    };
    let mut heatmap = config
        .heatmap
        .then(|| Heatmap::new(config, union_radius_m, cancel))
        .transpose()?;
    let mut panels = Vec::new();
    panels.try_reserve_exact(count)?;
    let mut failure_reasons = Vec::new();
    failure_reasons.try_reserve_exact(count * 8 + 2)?;
    let thresholds = config.profile.thresholds();
    for ((left, right), (view, rect)) in left
        .iter()
        .zip(right)
        .zip(layout.viewports.panels.into_iter().flatten())
    {
        check_cancelled(cancel)?;
        if &left.coverage != left_coverage || &right.coverage != right_coverage {
            return Err(EvalError::InvalidData(
                "inconsistent coverage across comparison captures",
            ));
        }
        if !independent_framing && left.frustum != right.frustum {
            return Err(EvalError::InvalidData(
                "shared comparison captures must use identical frusta",
            ));
        }
        validate_panel(left, view, rect, cancel)?;
        validate_panel(right, view, rect, cancel)?;
        let (panel, samples) = measure(
            left,
            right,
            config.boundary_tolerance_px,
            union_radius_m,
            !independent_framing,
            cancel,
        )?;
        if let Some(heatmap) = &mut heatmap {
            heatmap.paint(rect, [&left.surface, &right.surface], &samples, cancel)?;
        }
        check_thresholds(&panel, thresholds, &mut failure_reasons);
        panels.push(panel);
    }
    let appearance = config.mode == VisualDiffMode::Albedo
        && [left_coverage, right_coverage].into_iter().any(|coverage| {
            coverage.uncomparable_appearance_faces != 0
                || coverage.blend_faces != 0
                || coverage.missing_texture_faces != 0
                || coverage.missing_material_faces != 0
        });
    let absent_coverage = panels.iter().all(|panel| panel.union_pixels == 0)
        && [left_coverage, right_coverage]
            .into_iter()
            .any(has_geometry);
    let verdict = if appearance || absent_coverage {
        if absent_coverage {
            failure_reasons.push(VisualDiffFailure::InconclusiveCoverage);
        }
        if appearance {
            failure_reasons.push(VisualDiffFailure::UncomparableAppearance);
        }
        VisualDiffVerdict::Inconclusive
    } else if failure_reasons.is_empty() {
        VisualDiffVerdict::Match
    } else {
        VisualDiffVerdict::Different
    };
    check_cancelled(cancel)?;
    Ok(VisualDiffOutput {
        verdict,
        equal: verdict.is_match(),
        mode: config.mode,
        layout: config.layout,
        profile: config.profile,
        independent_framing,
        union_radius_m,
        worst_panel: worst_panels(&panels),
        panels,
        left_coverage: left_coverage.clone(),
        right_coverage: right_coverage.clone(),
        failure_reasons,
        heatmap: heatmap.map(Heatmap::into_image),
    })
}

fn has_geometry(coverage: &ComparisonCaptureCoverage) -> bool {
    coverage.rendered_faces > 0
        || coverage.rendered_triangles > 0
        || coverage.skipped_point_primitives > 0
        || coverage.skipped_line_primitives > 0
        || coverage.skipped_empty_surface_primitives > 0
        || coverage.skipped_polygon_faces > 0
        || coverage.skipped_degenerate_triangles > 0
        || coverage.full_bounds_m.is_some()
        || coverage.visible_bounds_m.is_some()
}

fn validate_panel(
    panel: &ComparisonPanelCapture,
    view: PreviewView,
    rect: Rect,
    cancel: Cancel<'_>,
) -> Result<(), EvalError> {
    let frustum = panel.frustum;
    let surface = &panel.surface;
    if panel.view != view
        || frustum.view != view
        || surface.width as usize != rect.width
        || surface.height as usize != rect.height
        || frustum.viewport_width != surface.width
        || frustum.viewport_height != surface.height
    {
        return Err(EvalError::InvalidData(
            "comparison panel does not match its viewport",
        ));
    }
    if !frustum.origin_m.into_iter().all(f64::is_finite)
        || ![frustum.right, frustum.up, frustum.toward]
            .into_iter()
            .flatten()
            .all(f32::is_finite)
        || ![frustum.half_width_m, frustum.half_height_m]
            .into_iter()
            .all(|length| length.is_finite() && length > 0.0)
        || !frustum.near_m.is_finite()
        || !frustum.far_m.is_finite()
        || frustum.near_m >= frustum.far_m
        || !(frustum.far_m - frustum.near_m).is_finite()
    {
        return Err(EvalError::InvalidData("invalid comparison frustum"));
    }
    let pixels = rect.width * rect.height;
    if surface.rgba.len() != pixels
        || surface.depth_m.len() != pixels
        || surface.surface_mask.len() != pixels
        || surface.coplanar_tie_pixels > pixels as u64
    {
        return Err(EvalError::InvalidData("incorrect comparison buffer length"));
    }
    for (index, (&mask, &depth)) in surface
        .surface_mask
        .iter()
        .zip(&surface.depth_m)
        .enumerate()
    {
        checkpoint(cancel, index)?;
        let valid = match mask {
            0 => depth == f32::INFINITY,
            1 | 2 => (frustum.near_m..=frustum.far_m).contains(&depth),
            _ => false,
        };
        if !valid {
            return Err(EvalError::InvalidData(
                "invalid comparison surface mask or depth",
            ));
        }
    }
    Ok(())
}

fn check_thresholds(
    panel: &VisualPanelMetrics,
    limit: VisualDiffThresholds,
    failures: &mut Vec<VisualDiffFailure>,
) {
    use VisualDiffFailure as Failure;
    let view = panel.view;
    if (panel.left_covered_pixels == 0) != (panel.right_covered_pixels == 0) {
        failures.push(Failure::SingleSidedEmpty(view));
        return;
    }
    let conditions = [
        (
            panel.silhouette_iou < limit.min_silhouette_iou,
            Failure::SilhouetteIou(view),
        ),
        (
            panel.out_of_band_silhouette_ratio > limit.max_out_of_band_silhouette_ratio,
            Failure::OutOfBandSilhouetteRatio(view),
        ),
        (
            panel.max_out_of_band_component_pixels > limit.max_out_of_band_component_pixels,
            Failure::OutOfBandComponent(view),
        ),
        (
            panel
                .depth_delta_p99_fraction
                .is_some_and(|value| value > limit.max_depth_delta_p99_fraction),
            Failure::DepthDeltaP99Fraction(view),
        ),
        (
            panel.backface_xor_ratio > limit.max_backface_xor_ratio,
            Failure::BackfaceXorRatio(view),
        ),
        (
            panel
                .delta_e_p99
                .is_some_and(|value| value > limit.max_delta_e_p99),
            Failure::DeltaEP99(view),
        ),
        (
            panel
                .max_patch_delta_e
                .is_some_and(|value| value > limit.max_patch_delta_e),
            Failure::PatchDeltaE(view),
        ),
        (
            panel.ssim.is_some_and(|value| value < limit.min_ssim),
            Failure::Ssim(view),
        ),
    ];
    failures.extend(
        conditions
            .into_iter()
            .filter_map(|(failed, reason)| failed.then_some(reason)),
    );
}

fn worst_panels(panels: &[VisualPanelMetrics]) -> BTreeMap<&'static str, PreviewView> {
    let mut output = BTreeMap::new();
    macro_rules! metric {
        ($field:ident, $score:expr) => {
            let mut worst = None;
            for panel in panels {
                let score = ($score)(panel.$field);
                if let Some(score) = score
                    && worst.is_none_or(|(previous, _)| score > previous)
                {
                    worst = Some((score, panel.view));
                }
            }
            if let Some((_, view)) = worst {
                output.insert(stringify!($field), view);
            }
        };
    }
    metric!(silhouette_iou, |score: f32| Some(-score));
    metric!(out_of_band_silhouette_pixels, Some);
    metric!(out_of_band_silhouette_ratio, Some);
    metric!(max_out_of_band_component_pixels, Some);
    metric!(depth_delta_p95_m, std::convert::identity);
    metric!(depth_delta_p99_m, std::convert::identity);
    metric!(depth_delta_max_m, std::convert::identity);
    metric!(depth_delta_p99_fraction, std::convert::identity);
    metric!(backface_xor_pixels, Some);
    metric!(backface_xor_ratio, Some);
    metric!(delta_e_p95, std::convert::identity);
    metric!(delta_e_p99, std::convert::identity);
    metric!(delta_e_max, std::convert::identity);
    metric!(max_patch_delta_e, std::convert::identity);
    metric!(ssim, |score: Option<f32>| score.map(|score| -score));
    metric!(spatial_color_error_p99, std::convert::identity);
    output
}
