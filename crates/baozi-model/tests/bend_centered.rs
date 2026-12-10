//! Center-anchored bending of vertices, sockets, and shading normals.

use baozi_model::CompileOptions;
use baozi_model::external::NoopAssetResolver;
use baozi_model::math::{Vec3D, add, cross, mul_scalar, normalize, sub};
use baozi_model::mesh::FaceId;
use baozi_model::ops::{Axis, DeformKind, deform_sockets, make_deform, slice_along_axis};
use baozi_model::primitives::make_box;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_model::recipe::{NodeDef, TemplateBudget};
use baozi_model::socket::Socket;
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn centered(angle_deg: f64) -> DeformKind {
    DeformKind::BendCentered {
        axis: Axis::X,
        bend_axis: Axis::Z,
        angle_deg,
    }
}

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn socket(origin: Vec3D) -> Socket {
    Socket {
        name: "probe".into(),
        origin,
        up: [0.0, 1.0, 0.0],
        forward: [1.0, 0.0, 0.0],
    }
}

fn near(actual: Vec3D, expected: Vec3D, tolerance: f64) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= tolerance),
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn centered_bend_fixes_the_middle_and_rotates_both_ends_with_the_mesh() {
    let mut source = make_box([8.0, 1.0, 1.0]).unwrap();
    for point in &mut source.positions {
        point[0] += 12.0;
    }
    let bounds = source.aabb().unwrap();
    let sliced = slice_along_axis(&source, Axis::X, 4, &mut ledger(), None).unwrap();

    for angle in [90.0_f64, -90.0, 0.0, 1e-5, -1e-5] {
        let kind = centered(angle);
        let mesh = make_deform(&sliced, kind, None, &mut ledger(), None).unwrap();
        let left = socket([8.0, 0.0, 0.0]);
        let right = socket([16.0, 0.0, 0.0]);
        let centerline = deform_sockets(&[left, right], bounds, kind).unwrap();
        let half = angle.to_radians() / 2.0;
        let (run, rise) = if angle == 0.0 {
            (4.0, 0.0)
        } else if angle.abs() < 1e-4 {
            (4.0, 2.0 * half)
        } else {
            let radius = 4.0 / half;
            (radius * half.sin(), radius * (1.0 - half.cos()))
        };
        near(centerline[0].origin, [12.0 - run, rise, 0.0], 3e-14);
        near(centerline[1].origin, [12.0 + run, rise, 0.0], 3e-14);

        let mut middle_count = 0;
        let probes: Vec<_> = sliced.positions.iter().copied().map(socket).collect();
        let frames = deform_sockets(&probes, bounds, kind).unwrap();
        for ((&point, &vertex), frame) in sliced.positions.iter().zip(&mesh.positions).zip(frames) {
            assert_eq!(frame.origin, vertex, "{point:?} at {angle} degrees");
            let (sin, cos) = (half * (point[0] - 12.0) / 4.0).sin_cos();
            near(frame.forward, [cos, sin, 0.0], 2e-15);
            near(frame.up, [-sin, cos, 0.0], 2e-15);
            if point[0] == 12.0 {
                middle_count += 1;
                assert_eq!(vertex, point);
                assert_eq!(frame, socket(point));
            }
            if point[0] == 8.0 || point[0] == 16.0 {
                let sign = (point[0] - 12.0).signum();
                near(
                    vertex,
                    [
                        12.0 + sign * run - point[1] * sin,
                        rise + point[1] * cos,
                        point[2],
                    ],
                    3e-14,
                );
            }
        }
        assert_eq!(middle_count, 4);
        if angle == 0.0 {
            assert_eq!(
                make_deform(&source, kind, Some(4), &mut ledger(), None).unwrap(),
                source
            );
        } else {
            let subdivided = make_deform(&source, kind, Some(4), &mut ledger(), None).unwrap();
            assert_eq!(subdivided.positions, mesh.positions);
        }
    }
}

#[test]
fn centered_bend_corner_normals_match_finite_differences() {
    let source = make_box([8.0, 1.0, 1.0]).unwrap();
    let bounds = source.aabb().unwrap();
    let mut sliced = slice_along_axis(&source, Axis::X, 4, &mut ledger(), None).unwrap();
    let (face, corner) = sliced
        .faces
        .iter()
        .enumerate()
        .find_map(|(i, face)| {
            let corner = face
                .corners
                .iter()
                .position(|c| sliced.positions[c.vertex.0 as usize] == [-2.0, 0.5, 0.5])?;
            Some((FaceId(i as u32), corner))
        })
        .unwrap();
    sliced
        .set_corner_normal(face, corner, [0.3, 1.0, 0.2])
        .unwrap();
    let n = sliced.corner_normal(face, corner).unwrap().map(f64::from);
    let tangent = normalize(cross(n, [0.0, 0.0, 1.0])).unwrap();
    let bitangent = cross(n, tangent);
    let p = [-2.0, 0.5, 0.5];
    for angle in [-90.0, 90.0] {
        let kind = centered(angle);
        let mapped = make_deform(&sliced, kind, None, &mut ledger(), None).unwrap();
        let actual = mapped.corner_normal(face, corner).unwrap().map(f64::from);
        let difference = |direction| {
            let offset = mul_scalar(direction, 1e-5);
            let probes = [socket(sub(p, offset)), socket(add(p, offset))];
            let frames = deform_sockets(&probes, bounds, kind).unwrap();
            sub(frames[1].origin, frames[0].origin)
        };
        let expected = normalize(cross(difference(tangent), difference(bitangent))).unwrap();
        near(actual, expected, 6e-8);
    }
}

#[test]
fn centered_bend_applies_the_source_domain_and_shared_bend_guards() {
    let source = make_box([8.0, 1.0, 1.0]).unwrap();
    let bounds = source.aabb().unwrap();
    for angle in [0.0, 90.0] {
        for x in [-4.0001, 4.0001] {
            let error =
                deform_sockets(&[socket([x, 0.0, 0.0])], bounds, centered(angle)).unwrap_err();
            assert!(
                error.message.contains("longitudinal deform domain"),
                "{error}"
            );
        }
    }
    let error = make_deform(&source, centered(90.0), None, &mut ledger(), None).unwrap_err();
    assert!(error.message.contains("2 uniform segments"), "{error}");
    let error = make_deform(&source, centered(90.0), Some(513), &mut ledger(), None).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);

    let k = 90.0_f64.to_radians() / 8.0;
    let u = (1.0 - 0.00009) / k;
    for sign in [-1.0, 1.0] {
        let kind = centered(sign * 90.0);
        let error = deform_sockets(&[socket([0.0, sign * u, 0.0])], bounds, kind).unwrap_err();
        assert!(
            error.message.contains("collapses the local Jacobian"),
            "{error}"
        );
        let wide = make_box([8.0, 2.0 * u, 1.0]).unwrap();
        let error = make_deform(&wide, kind, Some(4), &mut ledger(), None).unwrap_err();
        assert!(
            error.message.contains("collapses the local Jacobian"),
            "{error}"
        );
    }
}

#[test]
fn centered_bend_compiles_from_bzi_and_has_a_stable_serde_tag() {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let source = r#"bzi 1
body = box(8m, 1m, 1m)
bent = deform { source: body, kind: bend_centered, axis: x, bend_axis: z, angle: -90deg, segments: 4 }
node { source: bent }
"#;
    let parsed = parse_recipe_bzi(source, &budget, &limits, &TemplateBudget::default()).unwrap();
    let NodeDef::Deform { deform, .. } = &parsed.recipe().defs["bent"] else {
        panic!("expected deform node");
    };
    assert_eq!(*deform, centered(-90.0));
    let json = serde_json::to_string(deform).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"bend_centered","axis":"x","bend_axis":"z","angle_deg":-90.0}"#
    );
    let decoded: DeformKind = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, *deform);

    let compiled = baozi_model::compile_recipe(
        parsed.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        baozi_model::csg::CsgControl::default(),
    )
    .unwrap();
    assert_eq!(compiled.stats.mesh_count, 1);
}
