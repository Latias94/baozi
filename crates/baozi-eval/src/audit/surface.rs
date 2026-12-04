use crate::quality::MeshQualityReport;

use super::{AuditReport, AuditSeverity, QUALITY_HINT};

const MAX_HINT: &str = "baozi convert <in> <out> --preset max";
const MANIFOLD_HINT: &str = "Inspect and repair manifold topology in a DCC tool.";

pub(super) fn record(quality: MeshQualityReport, report: &mut AuditReport) {
    let metrics = &mut report.metrics;
    metrics.is_watertight = quality.is_watertight;
    metrics.boundary_edges = quality.boundary_edges;
    metrics.non_manifold_edges = quality.non_manifold_edges;
    metrics.non_manifold_vertices = quality.non_manifold_vertices;
    metrics.inconsistent_winding_edges = quality.inconsistent_winding_edges;
    metrics.degenerate_triangles = quality.degenerate_triangles;
    metrics.duplicate_triangles = quality.duplicate_triangles;
    metrics.surface_area = quality.surface_area;
    metrics.signed_volume = quality.signed_volume;

    for (count, code, description, hint) in [
        (
            quality.non_manifold_edges,
            "quality.non_manifold_edges",
            "non-manifold edges",
            MANIFOLD_HINT,
        ),
        (
            quality.non_manifold_vertices,
            "quality.non_manifold_vertices",
            "non-manifold vertices",
            MANIFOLD_HINT,
        ),
        (
            quality.inconsistent_winding_edges,
            "quality.inconsistent_winding_edges",
            "edges with inconsistent winding",
            MAX_HINT,
        ),
        (
            quality.degenerate_triangles,
            "quality.degenerate_triangles",
            "degenerate triangles",
            QUALITY_HINT,
        ),
        (
            quality.duplicate_triangles,
            "quality.duplicate_triangles",
            "duplicate triangles",
            QUALITY_HINT,
        ),
    ] {
        if count > 0 {
            report.push_finding(
                AuditSeverity::Warning,
                code,
                format!("The surface has {count} {description}."),
                Some(count as f64),
                Some(hint.into()),
            );
        }
    }
    if quality.is_watertight && quality.signed_volume < -1e-9 {
        report.push_finding(
            AuditSeverity::Warning,
            "quality.negative_signed_volume",
            "The closed surface has negative signed volume, indicating inverted (inside-out) winding.",
            Some(quality.signed_volume),
            Some(MAX_HINT.into()),
        );
    }
    if quality.triangle_count > 0 && !quality.is_watertight && quality.boundary_edges > 0 {
        let edges = quality.boundary_edges;
        report.push_finding(
            AuditSeverity::Info,
            "quality.open_surface",
            format!("The surface is open with {edges} boundary edges."),
            Some(edges as f64),
            None,
        );
    }
}
