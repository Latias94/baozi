use std::io::{self, Write};

use baozi::eval::preview::{
    ComparisonCaptureCoverage, PreviewLayout, PreviewView, VisualBounds, VisualDiffFailure,
    VisualDiffMode, VisualDiffProfile, VisualDiffVerdict, VisualOrthoFrustum, VisualPanelMetrics,
};
use serde_json::{Value, json};

use crate::output::OutputContext;

use super::Report;

impl Report {
    pub(in crate::commands::diff) fn json(&self) -> Value {
        let result = &self.result;
        let worst: Value = result
            .worst_panel
            .iter()
            .map(|(&metric, &view)| (metric.to_owned(), json!(view_name(view))))
            .collect::<serde_json::Map<_, _>>()
            .into();
        json!({
            "schema_version": 1,
            "verdict": verdict_name(result.verdict),
            "equal": result.equal,
            "mode": match result.mode {
                VisualDiffMode::Albedo => "albedo",
                VisualDiffMode::Clay => "clay",
                VisualDiffMode::Normals => "normals",
                _ => "unknown",
            },
            "layout": if result.layout == PreviewLayout::Quad { "quad" } else { "single" },
            "profile": match result.profile {
                VisualDiffProfile::Strict => "strict",
                VisualDiffProfile::Lossy => "lossy",
                _ => "unknown",
            },
            "independent_framing": result.independent_framing,
            "union_radius_m": result.union_radius_m,
            "worst_panel": worst,
            "panels": result.panels.iter().map(panel).collect::<Vec<_>>(),
            "coverage": {
                "left": coverage(&result.left_coverage),
                "right": coverage(&result.right_coverage),
            },
            "failure_reasons": result.failure_reasons.iter().map(|&failure| {
                let (code, view) = reason(failure);
                json!({"code": code, "panel": view.map(view_name)})
            }).collect::<Vec<_>>(),
            "output_path": self.output_path.as_ref().map(|path| path.to_string_lossy()),
        })
    }

    pub(in crate::commands::diff) fn write(&self, out: &mut OutputContext) -> io::Result<()> {
        let stream = out.stdout();
        writeln!(
            stream,
            "  Visual comparison: {}",
            verdict_name(self.result.verdict)
        )?;
        for &failure in &self.result.failure_reasons {
            let (code, view) = reason(failure);
            if let Some(view) = view {
                writeln!(stream, "    {}: {code}", view.label())?;
            } else {
                writeln!(stream, "    {code}")?;
            }
        }
        if let Some(path) = &self.output_path {
            writeln!(stream, "  Wrote heatmap {}", path.display())?;
        }
        Ok(())
    }
}

fn verdict_name(verdict: VisualDiffVerdict) -> &'static str {
    match verdict {
        VisualDiffVerdict::Match => "match",
        VisualDiffVerdict::Different => "different",
        VisualDiffVerdict::Inconclusive => "inconclusive",
        _ => "unknown",
    }
}

fn view_name(view: PreviewView) -> String {
    view.label().to_ascii_lowercase()
}

fn reason(failure: VisualDiffFailure) -> (&'static str, Option<PreviewView>) {
    use VisualDiffFailure as Failure;
    let (code, view) = match failure {
        Failure::SingleSidedEmpty(view) => ("single_sided_empty", view),
        Failure::SilhouetteIou(view) => ("silhouette_iou", view),
        Failure::OutOfBandSilhouetteRatio(view) => ("out_of_band_silhouette_ratio", view),
        Failure::OutOfBandComponent(view) => ("max_out_of_band_component_pixels", view),
        Failure::DepthDeltaP99Fraction(view) => ("depth_delta_p99_fraction", view),
        Failure::BackfaceXorRatio(view) => ("backface_xor_ratio", view),
        Failure::DeltaEP99(view) => ("delta_e_p99", view),
        Failure::PatchDeltaE(view) => ("max_patch_delta_e", view),
        Failure::Ssim(view) => ("ssim", view),
        Failure::InconclusiveCoverage => return ("inconclusive_coverage", None),
        Failure::UncomparableAppearance => return ("uncomparable_appearance", None),
        _ => return ("unknown", None),
    };
    (code, Some(view))
}

fn panel(p: &VisualPanelMetrics) -> Value {
    json!({
        "view": view_name(p.view),
        "left_frustum": frustum(&p.left_frustum),
        "right_frustum": frustum(&p.right_frustum),
        "left_covered_pixels": p.left_covered_pixels,
        "right_covered_pixels": p.right_covered_pixels,
        "union_pixels": p.union_pixels,
        "intersection_pixels": p.intersection_pixels,
        "silhouette_iou": p.silhouette_iou,
        "out_of_band_silhouette_pixels": p.out_of_band_silhouette_pixels,
        "out_of_band_silhouette_ratio": p.out_of_band_silhouette_ratio,
        "max_out_of_band_component_pixels": p.max_out_of_band_component_pixels,
        "interior_pixels": p.interior_pixels,
        "used_overlap_fallback": p.used_overlap_fallback,
        "depth_delta_p95_m": p.depth_delta_p95_m,
        "depth_delta_p99_m": p.depth_delta_p99_m,
        "depth_delta_max_m": p.depth_delta_max_m,
        "depth_delta_p99_fraction": p.depth_delta_p99_fraction,
        "backface_xor_pixels": p.backface_xor_pixels,
        "backface_xor_ratio": p.backface_xor_ratio,
        "left_backface_pixels": p.left_backface_pixels,
        "right_backface_pixels": p.right_backface_pixels,
        "delta_e_p95": p.delta_e_p95,
        "delta_e_p99": p.delta_e_p99,
        "delta_e_max": p.delta_e_max,
        "max_patch_delta_e": p.max_patch_delta_e,
        "valid_patch_windows": p.valid_patch_windows,
        "ssim": p.ssim,
        "spatial_color_error_p99": p.spatial_color_error_p99,
        "left_coplanar_tie_pixels": p.left_coplanar_tie_pixels,
        "right_coplanar_tie_pixels": p.right_coplanar_tie_pixels,
    })
}

fn frustum(frustum: &VisualOrthoFrustum) -> Value {
    json!({
        "origin_m": frustum.origin_m,
        "right": frustum.right,
        "up": frustum.up,
        "toward": frustum.toward,
        "half_width_m": frustum.half_width_m,
        "half_height_m": frustum.half_height_m,
        "near_m": frustum.near_m,
        "far_m": frustum.far_m,
        "viewport_width": frustum.viewport_width,
        "viewport_height": frustum.viewport_height,
        "view": view_name(frustum.view),
    })
}

fn coverage(coverage: &ComparisonCaptureCoverage) -> Value {
    let bounds = |bounds: VisualBounds| json!({"min": bounds.min, "max": bounds.max});
    let space = &coverage.space;
    json!({
        "rendered_faces": coverage.rendered_faces,
        "rendered_triangles": coverage.rendered_triangles,
        "reflected_faces": coverage.reflected_faces,
        "hidden_instances": coverage.hidden_instances,
        "skipped_point_primitives": coverage.skipped_point_primitives,
        "skipped_line_primitives": coverage.skipped_line_primitives,
        "skipped_empty_surface_primitives": coverage.skipped_empty_surface_primitives,
        "skipped_polygon_faces": coverage.skipped_polygon_faces,
        "skipped_degenerate_triangles": coverage.skipped_degenerate_triangles,
        "uncomparable_appearance_faces": coverage.uncomparable_appearance_faces,
        "missing_material_faces": coverage.missing_material_faces,
        "missing_texture_faces": coverage.missing_texture_faces,
        "blend_faces": coverage.blend_faces,
        "visible_bounds_m": coverage.visible_bounds_m.map(bounds),
        "full_bounds_m": coverage.full_bounds_m.map(bounds),
        "space": {
            "up_axis": space.up_axis,
            "front_axis": space.front_axis,
            "handedness": space.handedness,
            "front_face_winding": space.front_face_winding,
            "uv_origin": space.uv_origin,
            "unit_scale_to_meters": space.unit_scale_to_meters,
            "up_axis_inferred": space.up_axis_inferred,
            "front_axis_inferred": space.front_axis_inferred,
            "handedness_inferred": space.handedness_inferred,
            "front_face_winding_inferred": space.front_face_winding_inferred,
            "uv_origin_inferred": space.uv_origin_inferred,
            "unit_scale_inferred": space.unit_scale_inferred,
        },
    })
}
