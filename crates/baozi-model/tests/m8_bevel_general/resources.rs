use baozi_core::CancellationToken;
use baozi_model::ops::make_bevel_edges;
use baozi_model::primitives::{make_box, make_cylinder};
use baozi_model::selector::{EdgeSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

use super::support::{ledger, select_edges, tagged_faces, triangles, validate};

#[test]
fn a_skewed_eight_valence_corner_at_64_segments_fits_the_default_budget() {
    let mut source = make_cylinder(3.0, 0.0, 8.0, 8).unwrap();
    let apex = source.positions.iter_mut().find(|p| p[1] > 0.0).unwrap();
    // Unequal spoke dihedrals rule out an equal-radius spherical corner.
    apex[0] += 0.3;
    let spokes = select_edges(&mut source, |ends| ends.iter().any(|p| p[1] > 0.0));
    validate(&source);
    let run = |ledger: &mut ModelLedger| {
        make_bevel_edges(
            &source,
            &spokes,
            0.05,
            64,
            &SelectorAssertion::ExactCount(8),
            ledger,
            None,
        )
    };

    let mut tight_memory = ModelLedger::new(&ModelBudget {
        max_memory_bytes: 1024 * 1024,
        ..ModelBudget::default()
    });
    source
        .validate_surface_mesh(&mut tight_memory, None)
        .unwrap();
    let err = run(&mut tight_memory).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.starts_with("memory bytes:"));

    let mut tight_work = ledger();
    tight_work
        .charge_work(tight_work.max_work_steps() - 65_536)
        .unwrap();
    source.validate_surface_mesh(&mut tight_work, None).unwrap();
    let err = run(&mut tight_work).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.starts_with("work steps:"));

    let mut normal = ledger();
    let out = run(&mut normal).unwrap();
    assert!(out.signed_volume() < source.signed_volume());
    let quads = tagged_faces(&out, "bevel_corner")
        .filter(|(_, face)| face.corners.len() == 4)
        .count();
    assert_eq!(quads, 8 * 32 * 32);
    let corner_vertices = 8 * 32 * 33 + 1;
    assert!(out.positions.len() >= corner_vertices);
    assert_eq!(normal.usage().vertices, out.positions.len());
    assert_eq!(normal.usage().triangles, triangles(&out));
}

#[test]
fn a_valid_multi_segment_bevel_reports_each_resource_limit_verbatim() {
    let source = make_box([2.0; 3]).unwrap();
    let run = |budget: ModelBudget| {
        make_bevel_edges(
            &source,
            &EdgeSelector::All,
            0.15,
            4,
            &SelectorAssertion::ExactCount(12),
            &mut ModelLedger::new(&budget),
            None,
        )
    };
    validate(&run(ModelBudget::default()).unwrap());
    for (field, budget) in [
        (
            "vertices:",
            ModelBudget {
                max_vertices: 23,
                ..ModelBudget::default()
            },
        ),
        (
            "triangles:",
            ModelBudget {
                max_triangles: 40,
                ..ModelBudget::default()
            },
        ),
        (
            "memory bytes:",
            ModelBudget {
                max_memory_bytes: 128,
                ..ModelBudget::default()
            },
        ),
        (
            "segments:",
            ModelBudget {
                max_segments: 3,
                ..ModelBudget::default()
            },
        ),
    ] {
        let err = run(budget).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::BudgetExceeded, "{field} {err}");
        assert!(err.message.starts_with(field), "{field} {err}");
    }
}

#[test]
fn control_width_segment_budget_and_segment_bounds_keep_their_precedence() {
    let mut invalid = make_box([2.0; 3]).unwrap();
    invalid.faces[0].corners[0].uv0 = [f32::NAN, 0.0];
    let budget = ModelBudget {
        max_segments: 32,
        ..ModelBudget::default()
    };
    let run = |width, ledger: &mut ModelLedger, cancel| {
        make_bevel_edges(
            &invalid,
            &EdgeSelector::All,
            width,
            65,
            &SelectorAssertion::ExactCount(0),
            ledger,
            cancel,
        )
    };
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        run(f64::NAN, &mut ModelLedger::new(&budget), Some(&cancelled))
            .unwrap_err()
            .kind,
        ModelErrorKind::Cancelled
    );
    let width_err = run(f64::NAN, &mut ModelLedger::new(&budget), None).unwrap_err();
    assert_eq!(width_err.kind, ModelErrorKind::InvalidRecipe);
    assert!(width_err.message.contains("width"));
    assert_eq!(
        run(0.1, &mut ModelLedger::new(&budget), None)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(
        run(0.1, &mut ledger(), None).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
}
