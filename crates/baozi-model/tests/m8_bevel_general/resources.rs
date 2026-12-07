use baozi_core::CancellationToken;
use baozi_model::material::TagId;
use baozi_model::mesh::PolyMesh;
use baozi_model::ops::make_bevel_edges;
use baozi_model::primitives::{make_box, make_cylinder};
use baozi_model::selector::{EdgeSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

use super::support::{ledger, select_edges, tag, tagged_faces, triangles, validate};

fn skewed_eight_valence_corner() -> (PolyMesh, EdgeSelector) {
    let mut source = make_cylinder(3.0, 0.0, 8.0, 8).unwrap();
    let apex = source.positions.iter_mut().find(|p| p[1] > 0.0).unwrap();
    // Unequal spoke dihedrals rule out an equal-radius spherical corner.
    apex[0] += 0.3;
    let spokes = select_edges(&mut source, |ends| ends.iter().any(|p| p[1] > 0.0));
    validate(&source);
    (source, spokes)
}

#[test]
fn vertex_budget_rejects_an_eight_valence_corner_before_grid_allocation() {
    let (source, spokes) = skewed_eight_valence_corner();
    let mut tight_vertices = ModelLedger::new(&ModelBudget {
        max_vertices: 23,
        max_memory_bytes: 1024 * 1024,
        ..ModelBudget::default()
    });
    let err = make_bevel_edges(
        &source,
        &spokes,
        0.05,
        64,
        &SelectorAssertion::ExactCount(8),
        &mut tight_vertices,
        None,
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.starts_with("vertices:"), "{err}");
    assert!(tight_vertices.usage().memory_bytes < 8 * 32 * 32 * size_of::<[usize; 4]>());
}

#[test]
fn a_skewed_eight_valence_corner_at_64_segments_fits_the_default_budget() {
    let (source, spokes) = skewed_eight_valence_corner();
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
fn retained_face_tags_are_billed_once_per_copy() {
    const EXTRA_TAGS: usize = 256;
    let source = make_box([2.0; 3]).unwrap();
    for (selector, count) in [(EdgeSelector::Concave, 0), (tag("cap_top"), 4)] {
        let run = |source: &PolyMesh| {
            let mut usage = ledger();
            make_bevel_edges(
                source,
                &selector,
                0.15,
                1,
                &SelectorAssertion::ExactCount(count),
                &mut usage,
                None,
            )
            .unwrap();
            usage.usage().memory_bytes
        };
        let baseline = run(&source);
        for name in ["cap_bottom", "cap_top"] {
            let (id, _) = tagged_faces(&source, name).next().unwrap();
            let mut tagged = source.clone();
            let tag = tagged.tags.get(name).unwrap();
            tagged.faces[id.0 as usize]
                .meta
                .tags
                .extend([tag; EXTRA_TAGS]);
            assert_eq!(
                run(&tagged) - baseline,
                EXTRA_TAGS * size_of::<TagId>(),
                "{name}, {count} selected edges"
            );
        }
    }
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
