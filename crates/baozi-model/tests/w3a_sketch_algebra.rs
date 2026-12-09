use std::f64::consts::PI;

use baozi_model::budget::ModelLedger;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::mesh::PolyMesh;
use baozi_model::primitives::extrude_profile;
use baozi_model::profile::{Profile2D, ProfileSet2D};
use baozi_model::recipe::NodeDef;
use baozi_model::recipe::text::{ParsedBziRecipe, TextError, parse_recipe_bzi};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelErrorKind};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_with_budget(source, &ModelBudget::default())
}

fn parse_with_budget(source: &str, budget: &ModelBudget) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(source, budget, &Default::default(), &Default::default())
}

fn compile(source: &str, parsed: &ParsedBziRecipe) -> Result<CompiledModel, TextError> {
    parsed.compile(
        source,
        &ModelBudget::default(),
        &CompileOptions::default().with_f32_export_precision_validation(true),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn extrusion_source(expression: &str) -> String {
    format!("bzi 1\nbody = extrude {{profile: {expression}, height: 6mm}}\nroot {{source: body}}\n")
}

fn profile(parsed: &ParsedBziRecipe) -> &Profile2D {
    let NodeDef::Extrude { profile, .. } = &parsed.recipe().defs["body"] else {
        panic!("expected an extrusion");
    };
    profile
}

fn mesh(parsed: &ParsedBziRecipe) -> PolyMesh {
    let NodeDef::Extrude {
        profile,
        height,
        top_chamfer,
        bottom_chamfer,
        ..
    } = &parsed.recipe().defs["body"]
    else {
        panic!("expected an extrusion");
    };
    extrude_profile(profile, *height, *top_chamfer, *bottom_chamfer).unwrap()
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "expected {expected}, got {actual}"
    );
}

fn area(ring: &[[f64; 2]]) -> f64 {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum::<f64>()
        / 2.0
}

fn bounds(ring: &[[f64; 2]]) -> [f64; 4] {
    ring.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |[min_x, min_y, max_x, max_y], &[x, y]| {
            [min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)]
        },
    )
}

fn check_bounds(ring: &[[f64; 2]], expected: [f64; 4]) {
    for (actual, expected) in bounds(ring).into_iter().zip(expected) {
        near(actual, expected, 1e-12);
    }
}

#[test]
fn bzi_profile_normalizes_both_windings() {
    let literal = r#"profile {
        outer: [[0, 0], [0, 20mm], [20mm, 20mm], [20mm, 0], [0, 0]],
        holes: [[[5mm, 5mm], [10mm, 5mm], [10mm, 10mm], [5mm, 10mm]]]
    }"#;
    let inline = extrusion_source(literal);
    let bound = extrusion_source("sketch").replacen(
        "bzi 1\n",
        &format!("bzi 1\nlet sketch = {literal}\n"),
        1,
    );
    for source in [inline, bound] {
        let parsed = parse(&source).unwrap();
        compile(&source, &parsed).unwrap();
        let profile = profile(&parsed);
        assert_eq!(profile.outer.len(), 4);
        near(area(&profile.outer), 0.0004, 1e-15);
        near(area(&profile.holes[0]), -0.000025, 1e-15);
        let volume = mesh(&parsed)
            .validate_closed_manifold()
            .unwrap()
            .signed_volume;
        near(volume, 2.25e-6, 1e-15);
    }
}

#[test]
fn auto_winding_removes_redundant_points_and_reports_crossing_edges() {
    let outer = vec![
        [0.0, 0.0],
        [0.0, 0.020],
        [0.010, 0.020 + 4e-13],
        [0.020, 0.020],
        [0.020 - 4e-13, 0.020],
        [0.020, 0.0],
        [0.0, 0.0],
    ];
    assert_eq!(
        Profile2D::from_loops(outer.clone(), vec![])
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidProfile,
    );
    let profile = Profile2D::from_loops_auto(outer, vec![]).unwrap();
    assert_eq!(profile.outer.len(), 4);
    near(area(&profile.outer), 0.0004, 1e-15);

    let source = r#"bzi 1
let crossed = profile {outer: [[0, 0], [10mm, 10mm], [0, 10mm], [10mm, 0]]}
body = extrude {profile: crossed, height: 6mm}
root {source: body}
"#;
    let error = parse(source).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidProfile);
    for edge in [
        "edges 0 ([0.0, 0.0] to [0.01, 0.01])",
        "2 ([0.0, 0.01] to [0.01, 0.0])",
    ] {
        assert!(error.error.message.contains(edge), "{error}");
    }
}

#[test]
fn bzi_primitives_build_valid_extrusions() {
    for (expression, vertices, holes) in [
        ("rect(20mm, 10mm)", 4, 0),
        ("rounded_rect(20mm, 10mm, 2mm)", 36, 0),
        ("rounded_rect(20mm, 10mm, [1mm, 2mm, 3mm, 0], 4)", 16, 0),
        ("circle(4mm)", 32, 0),
        ("circle(4mm, 12)", 12, 0),
        ("slot(12mm, 4mm)", 34, 0),
        ("slot(4mm, 4mm, 5)", 10, 0),
        ("regular_polygon(7, 4mm)", 7, 0),
        ("annulus(8mm, 3mm)", 32, 1),
        ("annulus(8mm, 3mm, 16)", 16, 1),
        ("trapezoid(20mm, 8mm, 10mm)", 4, 0),
        (
            "polygon_rounded([[0,0],[40mm,0,5mm],[40mm,30mm,5mm],[0,30mm]])",
            20,
            0,
        ),
    ] {
        let source = extrusion_source(expression);
        let parsed = parse(&source).unwrap_or_else(|error| panic!("{expression}: {error}"));
        compile(&source, &parsed).unwrap_or_else(|error| panic!("{expression}: {error}"));
        assert_eq!(profile(&parsed).outer.len(), vertices, "{expression}");
        assert_eq!(profile(&parsed).holes.len(), holes, "{expression}");
        assert!(
            mesh(&parsed)
                .validate_closed_manifold()
                .unwrap()
                .signed_volume
                > 0.0
        );
    }
}

#[test]
fn invalid_circle_segments_suggest_valid_counts() {
    let error = parse(&extrusion_source("circle(4mm, 6)")).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidProfile);
    assert_eq!(
        error.error.message,
        "circle segments must be a positive multiple of four (for example: 8, 12, 16, 24, 32)"
    );
}

#[test]
fn rounded_polygon_preserves_corner_radii_when_normalizing_winding() {
    let source =
        extrusion_source("polygon_rounded([[0,0],[0,30mm],[40mm,30mm,8mm],[40mm,0,5mm]], 4)");
    let parsed = parse(&source).unwrap();
    let ring = &profile(&parsed).outer;
    assert_eq!(ring.len(), 12);
    let corner_area = 1.0 - 2.0 * (PI / 8.0).sin();
    near(
        area(ring),
        0.040 * 0.030 - corner_area * (0.008_f64.powi(2) + 0.005_f64.powi(2)),
        1e-15,
    );
    for [x, y] in [[0.035, 0.0], [0.040, 0.005], [0.040, 0.022], [0.032, 0.030]] {
        assert!(ring.iter().any(|&[u, v]| (x - u).hypot(y - v) < 1e-12));
    }

    let source = extrusion_source("rounded_rect(20mm, 10mm, [6mm, 0, 0, 6mm])");
    let error = parse(&source).unwrap_err();
    assert_eq!(error.error.kind, ModelErrorKind::InvalidBevel);
    assert!(
        error
            .error
            .message
            .contains("corner radii overlap along edge")
    );
}

#[test]
fn transforms_preserve_profile_winding_and_use_metric_units() {
    let source = extrusion_source(
        "scale_2d(rotate_2d(translate_2d(rect(20mm,10mm), [6mm,8mm]), 1.5707963267948966rad), -2, 3)",
    );
    let parsed = parse(&source).unwrap();
    let ring = &profile(&parsed).outer;
    check_bounds(ring, [0.006, -0.012, 0.026, 0.048]);
    near(area(ring), 0.0012, 1e-15);

    let source = extrusion_source("scale_2d(annulus(7mm, 3mm, 20), 2)");
    let parsed = parse(&source).unwrap();
    check_bounds(&profile(&parsed).outer, [-0.014, -0.014, 0.014, 0.014]);
    check_bounds(&profile(&parsed).holes[0], [-0.006, -0.006, 0.006, 0.006]);
    assert!(area(&profile(&parsed).holes[0]) < 0.0);
}

#[test]
fn linear_pattern_cuts_four_slots_without_3d_booleans() {
    let source = r#"bzi 1
let tool = translate_2d(slot(12mm, 4mm), -30mm, 0mm)
let cutters = pattern_linear_2d(tool, 4, [20mm, 0mm])
let plate: profile = difference_2d(rounded_rect(100mm, 60mm, 6mm), cutters)
body = extrude {profile: plate, height: 6mm}
root {source: body}
"#;
    let parsed = parse(source).unwrap();
    let compiled = compile(source, &parsed).unwrap();
    assert_eq!(compiled.stats.usage.csg_ops, 0);
    let profile = profile(&parsed);
    assert_eq!(profile.holes.len(), 4);
    for (hole, center) in profile.holes.iter().zip([-0.030, -0.010, 0.010, 0.030]) {
        assert!(area(hole) < 0.0);
        check_bounds(hole, [center - 0.006, -0.002, center + 0.006, 0.002]);
    }
    let slot_area = 0.008 * 0.004 + 16.0 * 0.002_f64.powi(2) * (PI / 16.0).sin();
    let plate_area = 0.100 * 0.060 - 4.0 * 0.006_f64.powi(2) * (1.0 - 4.0 * (PI / 16.0).sin());
    let volume = mesh(&parsed)
        .validate_closed_manifold()
        .unwrap()
        .signed_volume;
    near(volume, (plate_area - 4.0 * slot_area) * 0.006, 2e-9);
}

#[test]
fn booleans_support_lists_variadic_operands_and_cutter_holes() {
    for (expression, expected) in [
        (
            "union_2d([rect(20mm, 10mm), translate_2d(rect(20mm, 10mm), 10mm, 0)])",
            [-0.010, -0.005, 0.020, 0.005],
        ),
        (
            "intersect_2d(rect(20mm, 10mm), translate_2d(rect(20mm, 10mm), 10mm, 0), rect(12mm, 8mm))",
            [0.0, -0.004, 0.006, 0.004],
        ),
        (
            "intersect_2d(difference_2d(rect(60mm, 40mm), annulus(10mm, 6mm)), circle(5mm))",
            [-0.005, -0.005, 0.005, 0.005],
        ),
    ] {
        let source = extrusion_source(expression);
        let parsed = parse(&source).unwrap_or_else(|error| panic!("{expression}: {error}"));
        check_bounds(&profile(&parsed).outer, expected);
        assert!(profile(&parsed).holes.is_empty());
        assert!(
            mesh(&parsed)
                .validate_closed_manifold()
                .unwrap()
                .signed_volume
                > 0.0
        );
    }

    let source = extrusion_source("difference_2d(rect(40mm, 20mm), rect(4mm, 30mm))");
    let error = parse(&source).unwrap_err();
    assert!(
        error.error.message.contains("single connected profile"),
        "{error}"
    );

    let source =
        extrusion_source("intersect_2d(rect(4mm, 4mm), translate_2d(rect(4mm, 4mm), 10mm, 0))");
    let error = parse(&source).unwrap_err();
    assert!(error.error.message.contains("sketch is empty"), "{error}");
}

#[test]
fn rust_booleans_are_deterministic_on_the_micrometer_grid() {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let a = ProfileSet2D::from(Profile2D::rect(0.020, 0.010).unwrap());
    let b = ProfileSet2D::from(
        Profile2D::rect(0.020, 0.010)
            .unwrap()
            .translate_2d([0.010_000_4, 0.0], &mut ledger)
            .unwrap(),
    );
    let union = ProfileSet2D::union_2d(&[a.clone(), b.clone()], &mut ledger).unwrap();
    assert_eq!(union, ProfileSet2D::union_2d(&[b, a], &mut ledger).unwrap());
    let ring = union.into_profile().unwrap().outer;
    assert_eq!(
        ring,
        vec![
            [-0.010, -0.005],
            [0.020, -0.005],
            [0.020, 0.005],
            [-0.010, 0.005]
        ]
    );
}

#[test]
fn offsets_and_fillets_have_the_expected_geometry() {
    for (expression, expected_area, tolerance) in [
        ("offset_2d(rect(20mm, 10mm), 2mm)", 0.000336, 1e-15),
        (
            "offset_2d(rect(20mm, 10mm), 2mm, \"chamfer\")",
            0.000328,
            1e-15,
        ),
        (
            "offset_2d(rect(20mm, 10mm), 2mm, \"round\")",
            0.000320 + PI * 4e-6,
            8e-8,
        ),
        (
            "offset_2d(rect(20mm, 10mm), -2mm, \"miter\")",
            0.000096,
            1e-15,
        ),
        (
            "fillet_corners_2d(rect(20mm, 10mm), 2mm, 8)",
            0.000200 - 16e-6 * (1.0 - 4.0 * (PI / 16.0).sin()),
            1e-15,
        ),
    ] {
        let source = extrusion_source(expression);
        let parsed = parse(&source).unwrap_or_else(|error| panic!("{expression}: {error}"));
        near(area(&profile(&parsed).outer), expected_area, tolerance);
        assert!(
            mesh(&parsed)
                .validate_closed_manifold()
                .unwrap()
                .signed_volume
                > 0.0
        );
    }

    let source = extrusion_source("offset_2d(annulus(15mm, 5mm), -2mm)");
    let parsed = parse(&source).unwrap();
    let profile = profile(&parsed);
    // A mitered offset moves the original polygon edges by the offset distance on the 1 um grid.
    let corner_offset = 0.002 / (PI / 32.0).cos();
    near(bounds(&profile.outer)[2], 0.015 - corner_offset, 1e-6);
    near(bounds(&profile.holes[0])[2], 0.005 + corner_offset, 1e-6);
}

#[test]
fn polar_pattern_accepts_partial_spans_and_variadic_cutters() {
    let source = extrusion_source(
        "difference_2d(circle(35mm), pattern_polar_2d(translate_2d(circle(3mm), 22mm, 0), 3, 180deg), circle(10mm))",
    );
    let parsed = parse(&source).unwrap();
    let holes = &profile(&parsed).holes;
    assert_eq!(holes.len(), 4);
    for (hole, expected) in holes.iter().zip([
        [-0.025, -0.003, -0.019, 0.003],
        [-0.010, -0.010, 0.010, 0.010],
        [-0.003, 0.019, 0.003, 0.025],
        [0.019, -0.003, 0.025, 0.003],
    ]) {
        check_bounds(hole, expected);
    }
}

#[test]
fn sketch_results_fit_sweep_and_loft_profile_slots() {
    let source = r#"bzi 1
option up_axis = +Y
fn section(width: length) -> profile { rounded_rect(width, 10mm, 2mm) }
rail = sweep {profile: section(20mm), path: path {points: [[0, 0, 0], [0, 30mm, 0]]}}
post = loft {sections: [
    {profile: section(20mm)},
    {profile: section(16mm), transform: {translate: [0, 20mm, 0]}}
]}
root {source: rail}
root {source: post}
"#;
    let parsed = parse(source).unwrap();
    assert_eq!(compile(source, &parsed).unwrap().stats.mesh_count, 2);
}

#[test]
fn patterns_primitives_and_booleans_are_bounded_by_the_model_ledger() {
    for (expression, budget, resource) in [
        (
            "circle(3mm, 64)",
            ModelBudget::default().with_max_segments(32),
            "segments",
        ),
        (
            "pattern_linear_2d(circle(3mm), 4, [8mm, 0mm])",
            {
                let mut budget = ModelBudget::default();
                budget.max_profile_points = 100;
                budget
            },
            "points",
        ),
        (
            "pattern_polar_2d(translate_2d(circle(3mm), 10mm, 0), 4)",
            {
                let mut budget = ModelBudget::default();
                budget.max_instances = 3;
                budget
            },
            "instances",
        ),
        (
            "union_2d(rect(20mm,10mm), circle(3mm))",
            {
                let mut budget = ModelBudget::default();
                budget.max_csg_ops = 0;
                budget
            },
            "CSG operations",
        ),
    ] {
        let error = parse_with_budget(&extrusion_source(expression), &budget).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::BudgetExceeded, "{error}");
        assert!(error.error.message.contains(resource), "{error}");
    }
}

#[test]
fn each_chamfer_cap_shrinks_the_outer_ring_and_expands_all_hole_mouths() {
    for (fields, top, bottom) in [
        (", top_chamfer: 0.8mm", 0.0008, 0.0),
        (", bottom_chamfer: 0.5mm", 0.0, 0.0005),
        (
            ", top_chamfer: 0.8mm, bottom_chamfer: 0.5mm",
            0.0008,
            0.0005,
        ),
    ] {
        let source = format!(
            "bzi 1\nlet bolt = translate_2d(circle(3mm), 22mm, 0mm)\n\
             let plate = difference_2d(annulus(35mm, 10mm), pattern_polar_2d(bolt, 4))\n\
             body = extrude {{profile: plate, height: 6mm{fields}}}\nroot {{source: body}}\n"
        );
        let parsed = parse(&source).unwrap();
        compile(&source, &parsed).unwrap();
        let plate = profile(&parsed);
        assert_eq!(plate.holes.len(), 5);
        let mesh = mesh(&parsed);
        let volume = mesh.validate_closed_manifold().unwrap().signed_volume;
        let profile_area =
            area(&plate.outer) + plate.holes.iter().map(|hole| area(hole)).sum::<f64>();
        assert!(volume > 0.0 && volume < profile_area * 0.006);

        let count: usize = plate.outer.len() + plate.holes.iter().map(Vec::len).sum::<usize>();
        let chamfer_tag = mesh.tags.get("chamfer").unwrap();
        let chamfers = usize::from(top > 0.0) + usize::from(bottom > 0.0);
        assert_eq!(mesh.positions.len(), count * (2 + chamfers));
        assert_eq!(
            mesh.faces
                .iter()
                .filter(|face| face.meta.tags.contains(&chamfer_tag))
                .count(),
            count * chamfers
        );
        for (cap, height, distance, shoulder) in [
            (&mesh.positions[..count], -0.003, bottom, -0.003 + bottom),
            (
                &mesh.positions[mesh.positions.len() - count..],
                0.003,
                top,
                0.003 - top,
            ),
        ] {
            let mut start = 0;
            for ring in std::iter::once(&plate.outer).chain(&plate.holes) {
                let mouth = &cap[start..start + ring.len()];
                for (index, (&[x, y], &[u, h, v])) in ring.iter().zip(mouth).enumerate() {
                    near(h, height, 1e-15);
                    let [p, q] = ring[(index + 1) % ring.len()];
                    let [dx, dy] = [p - x, q - y];
                    let left_offset = (-dy * (u - x) + dx * (v - y)) / dx.hypot(dy);
                    near(left_offset, distance, 1e-12);
                    assert!(mesh.positions.contains(&[x, shoulder, y]));
                }
                let mouth_area = area(&mouth.iter().map(|&[x, _, z]| [x, z]).collect::<Vec<_>>());
                if distance > 0.0 {
                    assert!(mouth_area < area(ring));
                }
                start += ring.len();
            }
        }
    }
}

#[test]
fn oversized_chamfers_explain_wall_and_web_failures() {
    for (cutter, field) in [
        ("translate_2d(circle(4mm), 14mm, 0)", "top_chamfer"),
        (
            "pattern_linear_2d(translate_2d(circle(4mm), -5mm, 0), 2, [10mm, 0])",
            "bottom_chamfer",
        ),
    ] {
        let source = format!(
            "bzi 1\nbody = extrude {{profile: difference_2d(rect(40mm,30mm), {cutter}), height: 6mm, {field}: 1.1mm}}\nroot {{source: body}}\n"
        );
        let parsed = parse(&source).unwrap();
        let error = compile(&source, &parsed).unwrap_err();
        assert_eq!(error.error.kind, ModelErrorKind::InvalidBevel, "{error}");
        for part in [field, "0.0011 m", "wall/web thickness"] {
            assert!(error.error.message.contains(part), "{error}");
        }
    }
}
