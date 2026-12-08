use super::*;
use crate::budget::ModelBudget;
use crate::material::MaterialSlotId;

const INK: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const BORDER: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const FILL: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const FRONT: Vec3D = [0.0, 0.0, 1.0];

fn planar(width_m: f64, height_m: f64) -> DecalProjection {
    DecalProjection::Planar {
        origin: [0.0; 3],
        u_axis: [1.0, 0.0, 0.0],
        v_axis: [0.0, 1.0, 0.0],
        width_m,
        height_m,
        max_depth_m: 0.25,
        front_facing_only: true,
    }
}

fn cylindrical() -> DecalProjection {
    DecalProjection::Cylindrical {
        axis_origin: [0.0; 3],
        axis_dir: [0.0, 1.0, 0.0],
        zero_angle_dir: [1.0, 0.0, 0.0],
        angular_span_deg: 180.0,
        height_m: 2.0,
        min_radius_m: 1.0,
        max_radius_m: 3.0,
        front_facing_only: true,
    }
}

fn label(text: &str, stroke_width: f32) -> DecalPattern {
    DecalPattern::Text {
        text: text.into(),
        color: INK,
        background: None,
        stroke_width,
    }
}

fn badge(text: &str, stroke_width: Option<f32>) -> DecalPattern {
    DecalPattern::Badge {
        text: text.into(),
        text_color: INK,
        border_color: BORDER,
        fill_color: FILL,
        stroke_width,
    }
}

#[test]
fn repertoire_includes_all_printable_ascii_and_engineering_symbols() {
    let projection = planar(1.0, 1.0);
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    for scalar in (' '..='~').chain("Ωμ±°⌀×".chars()) {
        assert!(supports_char(scalar), "{scalar:?}");
        let strokes = font::glyph(scalar);
        assert_eq!(strokes.is_empty(), scalar == ' ', "{scalar:?}");
        for &[x, y] in strokes.iter().flatten() {
            assert!((0..=5).contains(&x) && (-2..=8).contains(&y), "{scalar:?}");
        }
        let pattern = label(&scalar.to_string(), 0.08);
        let decal = Decal::new(&projection, &pattern, (128, None), &mut ledger, control).unwrap();
        let contains_ink = (0..16).any(|y| {
            (0..16).any(|x| {
                let point = [
                    (f64::from(x) + 0.5) / 16.0 - 0.5,
                    (f64::from(y) + 0.5) / 16.0 - 0.5,
                    0.0,
                ];
                decal
                    .sample(point, FRONT, None, &mut ledger, control)
                    .unwrap()
                    == Some(INK)
            })
        });
        assert_eq!(contains_ink, scalar != ' ', "{scalar:?}");
    }
    for scalar in '\0'..='\u{1f}' {
        assert_eq!(supports_char(scalar), scalar == '\n', "{scalar:?}");
    }
    for scalar in ['\u{7f}', 'é', '🚀'] {
        assert!(!supports_char(scalar), "{scalar:?}");
    }
    for scalar in 'a'..='z' {
        assert_ne!(
            font::glyph(scalar),
            font::glyph(scalar.to_ascii_uppercase()),
            "{scalar:?}"
        );
    }
    assert!(font::glyph('g').iter().flatten().any(|point| point[1] < 0));
}

#[test]
fn text_uses_equal_physical_scale_and_stroke_width_in_both_axes() {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let pattern = label("H", 0.1);
    for (projection, leg_x, cap_y) in [
        (planar(4.0, 2.0), 0.5, 0.8),
        (planar(2.0, 4.0), 0.8, 1.28),
        (cylindrical(), 0.5, 0.8),
    ] {
        let decal = Decal::new(&projection, &pattern, (128, None), &mut ledger, control).unwrap();
        for (x, y, expected) in [
            (0.0, 0.09, Some(INK)),
            (0.0, 0.11, None),
            (-leg_x - 0.09, 0.4, Some(INK)),
            (-leg_x - 0.11, 0.4, None),
            (leg_x, cap_y - 0.01, Some(INK)),
            (leg_x, cap_y + 0.11, None),
        ] {
            let (point, normal) = match projection {
                DecalProjection::Planar { .. } => ([x, y, 0.0], FRONT),
                DecalProjection::Cylindrical { .. } => {
                    let (sine, cosine) = (x * 0.5_f64).sin_cos();
                    ([2.0 * cosine, y, -2.0 * sine], [cosine, 0.0, -sine])
                }
            };
            assert_eq!(
                decal
                    .sample(point, normal, None, &mut ledger, control)
                    .unwrap(),
                expected,
                "{point:?}"
            );
        }
    }
}

#[test]
fn badge_border_is_uniform_and_explicit_stroke_controls_only_lettering() {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    for width in [2.0, 4.0] {
        let projection = planar(width, 2.0);
        for (stroke_width, near_text) in [(None, FILL), (Some(0.12), INK)] {
            let pattern = badge("H", stroke_width);
            let decal =
                Decal::new(&projection, &pattern, (128, None), &mut ledger, control).unwrap();
            for (point, expected) in [
                ([width * 0.5 - 0.11, 0.0, 0.0], BORDER),
                ([width * 0.5 - 0.13, 0.0, 0.0], FILL),
                ([0.0, 0.89, 0.0], BORDER),
                ([0.0, 0.87, 0.0], FILL),
                ([0.0, 0.05, 0.0], INK),
                ([0.0, 0.10, 0.0], near_text),
            ] {
                assert_eq!(
                    decal
                        .sample(point, FRONT, None, &mut ledger, control)
                        .unwrap(),
                    Some(expected)
                );
            }
        }
    }
}

#[test]
fn badge_stroke_width_is_optional_in_json() {
    let mut value = serde_json::json!({
        "kind": "badge", "text": "μ", "text_color": INK,
        "border_color": BORDER, "fill_color": FILL,
    });
    for stroke_width in [None, Some(0.125)] {
        if let Some(width) = stroke_width {
            value["stroke_width"] = serde_json::json!(width);
        }
        let pattern: DecalPattern = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(pattern, badge("μ", stroke_width));
        assert_eq!(serde_json::to_value(pattern).unwrap(), value);
    }
}

#[test]
fn long_labels_charge_bake_work_only_for_nearby_strokes() {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let projection = planar(448.0, 8.0);
    let pattern = label(&"H".repeat(64), 0.05);
    let decal = Decal::new(&projection, &pattern, (128, None), &mut ledger, control).unwrap();
    let before = ledger.usage();
    for x in [-176.4, 176.4] {
        assert_eq!(
            decal
                .sample([x, 0.0, 0.0], FRONT, None, &mut ledger, control)
                .unwrap(),
            Some(INK)
        );
    }
    let after = ledger.usage();
    assert_eq!(before.work_steps, after.work_steps);
    assert!((1..=32).contains(&(after.bake_compute_units - before.bake_compute_units)));
}

#[test]
fn thick_strokes_can_extend_into_the_next_glyph_cell() {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let projection = planar(2.0, 2.0);
    let pattern = label("H ", 0.4);
    let decal = Decal::new(&projection, &pattern, (128, None), &mut ledger, control).unwrap();
    for (x, expected) in [(0.2, Some(INK)), (0.3, None)] {
        assert_eq!(
            decal
                .sample([x, 0.4, 0.0], FRONT, None, &mut ledger, control)
                .unwrap(),
            expected,
        );
    }
}

fn triangle() -> SurfaceTriangle {
    SurfaceTriangle {
        face: 0,
        positions: [[-3.0, -1.0, 0.0], [3.0, -1.0, 0.0], [-3.0, 1.0, 0.0]],
        normal: FRONT,
        uv0: [[0.0, 0.0], [0.5, 0.5], [0.0, 0.5]],
        material: MaterialSlotId(0),
    }
}

#[test]
fn cap_height_uses_the_projector_v_gradient_in_atlas_space() {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let resolution = 128;
    let mut triangle = triangle();
    for projection in [planar(4.0, 2.0), cylindrical()] {
        for (pattern, cap_height) in [(label("H", 0.05), 0.8), (badge("H", None), 0.68)] {
            let decal = Decal::new(
                &projection,
                &pattern,
                (128, None),
                &mut ledger,
                CsgControl::default(),
            )
            .unwrap();
            let expected = cap_height * f64::from(resolution) / 8.0_f64.sqrt();
            let measured = decal.glyph_height_pixels(&triangle, resolution).unwrap();
            assert!(
                (measured - expected).abs() < 1e-10,
                "{measured} vs {expected}"
            );
        }
    }
    let projection = planar(4.0, 2.0);
    for pattern in [
        label("   ", 0.05),
        badge("", None),
        DecalPattern::CautionStripes {
            color_a: INK,
            color_b: FILL,
            count: 2,
            angle_deg: 0.0,
        },
    ] {
        let decal = Decal::new(
            &projection,
            &pattern,
            (128, None),
            &mut ledger,
            CsgControl::default(),
        )
        .unwrap();
        assert_eq!(decal.glyph_height_pixels(&triangle, resolution), None);
    }
    let badge = badge("H", None);
    let decal = Decal::new(
        &projection,
        &badge,
        (128, None),
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap();
    triangle.uv0[2] = triangle.uv0[1];
    assert_eq!(decal.glyph_height_pixels(&triangle, resolution), None);
}

#[test]
fn caution_stripes_preserve_the_physical_angle_and_projection_span() {
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let pattern = DecalPattern::CautionStripes {
        color_a: INK,
        color_b: FILL,
        count: 4,
        angle_deg: 45.0,
    };
    let strip = planar(0.080, 0.013);
    let decal = Decal::new(&strip, &pattern, (128, None), &mut ledger, control).unwrap();
    let mut color = |decal: &Decal<'_>, x, y| {
        decal
            .sample([x, y, 0.0], FRONT, None, &mut ledger, control)
            .unwrap()
    };
    // Each pair of samples lies along the same 45-degree stripe in meters.
    for (x, expected) in [(0.001, INK), (0.010, FILL), (0.020, INK)] {
        assert_eq!(color(&decal, x - 0.005, 0.005), Some(expected));
        assert_eq!(color(&decal, x + 0.005, -0.005), Some(expected));
    }
    let square = planar(0.080, 0.080);
    let decal = Decal::new(&square, &pattern, (128, None), &mut ledger, control).unwrap();
    for x in [-0.034, -0.002, 0.013, 0.027] {
        for y in [-0.033, -0.011, 0.009, 0.032] {
            let along = 0.5 + (x / 0.080 + y / 0.080) * std::f64::consts::FRAC_1_SQRT_2;
            let expected = if (along * 4.0).rem_euclid(1.0) < 0.5 {
                INK
            } else {
                FILL
            };
            assert_eq!(
                decal
                    .sample([x, y, 0.0], FRONT, None, &mut ledger, control)
                    .unwrap(),
                Some(expected)
            );
        }
    }
}

#[test]
fn planar_targeting_includes_boundary_overlap_and_checks_depth_and_facing() {
    let projection = planar(4.0, 2.0);
    let pattern = label("H", 0.05);
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let decal = Decal::new(
        &projection,
        &pattern,
        (128, None),
        &mut ledger,
        CsgControl::default(),
    )
    .unwrap();
    let mut triangle = triangle();
    assert!(decal.may_target(&triangle));
    for (offset, touches) in [(5.0, true), (5.01, false)] {
        triangle.positions = self::triangle()
            .positions
            .map(|[x, y, z]| [x + offset, y, z]);
        assert_eq!(decal.may_target(&triangle), touches);
    }
    triangle.positions = self::triangle().positions.map(|[x, y, _]| [x, y, 0.251]);
    assert!(!decal.may_target(&triangle));
    triangle.positions = self::triangle().positions;
    triangle.normal = [0.0, 0.0, -1.0];
    assert!(!decal.may_target(&triangle));
}
