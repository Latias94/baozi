//! Contact reports shared by audits and contact previews.

use baozi::eval::{ContactAuditReport, ContactClassification, ContactUnknownReason};
use serde_json::{Value, json};

pub(super) fn body_label(index: usize, name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{name:?} (body {index})"),
        None => format!("body {index}"),
    }
}

pub(super) fn intersection_details(report: &ContactAuditReport) -> Option<String> {
    let label = |index| body_label(index, report.body_label(index));
    let details = report
        .pairs
        .iter()
        .filter(|pair| pair.classification == ContactClassification::Intersecting)
        .map(|pair| format!("{} intersects {}", label(pair.body_a), label(pair.body_b)))
        .collect::<Vec<_>>()
        .join("\n  ");
    (!details.is_empty()).then_some(details)
}

pub(super) fn report_json(report: &ContactAuditReport) -> Value {
    let counts = report.status_counts;
    json!({
        "body_count": report.body_count,
        "bodies": report.bodies.iter().map(|body| json!({
            "mesh": body.mesh.index(),
            "instance": body.instance.map(|id| id.index()),
            "node": body.node.map(|id| id.index()),
            "placement_index": body.placement_index,
            "deformed": body.deformed,
        })).collect::<Vec<_>>(),
        "pairs": report.pairs.iter().map(|pair| json!({
            "body_a": pair.body_a,
            "body_b": pair.body_b,
            "classification": classification(pair.classification),
            "min_surface_distance_m": pair.min_surface_distance_m,
            "containment_clearance_m": pair.containment_clearance_m,
            "witness_a": pair.witness_a,
            "witness_b": pair.witness_b,
            "exempted_mating": pair.exempted_mating,
            "exempted_filter": pair.exempted_filter,
            "unknown_reason": pair.unknown_reason.map(reason),
            "error_bound_m": pair.error_bound_m,
        })).collect::<Vec<_>>(),
        "status_counts": {
            "intersecting": counts.intersecting,
            "unknown": counts.unknown,
            "near_gap": counts.near_gap,
            "contact": counts.contact,
            "disjoint": counts.disjoint,
        },
        "filtered_pairs": report.filtered_pairs,
        "non_exempted_near_gaps": report.non_exempted_near_gaps,
        "unexamined_pairs": report.unexamined_pairs,
        "candidate_pairs": report.candidate_pairs,
        "triangle_checks": report.triangle_checks,
        "incomplete": report.incomplete,
        "diagnostics": {
            "invalid_mating_exemptions": report.diagnostics.invalid_mating_exemptions,
            "deformed_mating_pairs": report.diagnostics.deformed_mating_pairs,
        },
    })
}

fn classification(value: ContactClassification) -> &'static str {
    match value {
        ContactClassification::Disjoint => "disjoint",
        ContactClassification::Contact => "contact",
        ContactClassification::NearGap => "near_gap",
        ContactClassification::Unknown => "unknown",
        ContactClassification::Intersecting => "intersecting",
    }
}

fn reason(value: ContactUnknownReason) -> &'static str {
    match value {
        ContactUnknownReason::BudgetExceeded => "budget_exceeded",
        ContactUnknownReason::DegenerateGeometry => "degenerate_geometry",
        ContactUnknownReason::NumericIndeterminate => "numeric_indeterminate",
        ContactUnknownReason::UnsupportedPrimitive => "unsupported_primitive",
    }
}
