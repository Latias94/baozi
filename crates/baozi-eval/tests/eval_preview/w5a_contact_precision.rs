use std::f64::consts::TAU;

use baozi_core::{
    AuthoredTransform, AuthoredTransform64, JointLimits, KinematicJoint, KinematicJointKind,
    LogicalMesh, Node, NodeId, Positions, Primitive, Quat, Scene, TopologyKind, Vec3,
};
use baozi_eval::ContactClassification::{self, Contact, Disjoint, Intersecting, NearGap, Unknown};
use baozi_eval::audit::{AuditConfig, analyze_kinematic_sweep, audit_scene};
use baozi_eval::{
    ContactAuditConfig, ContactUnknownReason, KinematicSweepConfig, analyze_scene_contacts,
};

fn add_box(
    scene: &mut Scene,
    [x0, y0, z0]: [f64; 3],
    [x1, y1, z1]: [f64; 3],
    narrow: bool,
) -> NodeId {
    let corners = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let positions = if narrow {
        Positions::F32(
            corners
                .map(|point| point.map(|value| value as f32))
                .to_vec(),
        )
    } else {
        Positions::F64(corners.to_vec())
    };
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions);
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    node
}

fn crossed_boxes(offset: f64, [left_f32, right_f32]: [bool; 2]) -> Scene {
    let mut scene = Scene::new();
    let long = 0.0625;
    let short = 0.015625;
    // The end faces overlap without projecting any corner into the opposite face.
    add_box(
        &mut scene,
        [-long, -long, -short],
        [0.0, long, short],
        left_f32,
    );
    add_box(
        &mut scene,
        [offset, -short, -long],
        [long, short, long],
        right_f32,
    );
    scene
}

#[track_caller]
fn assert_pair(scene: &Scene, expected: ContactClassification, distance: Option<f64>) {
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    let audit = audit_scene(scene, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.pairs.len(), 1, "{report:?}");
    let pair = &report.pairs[0];
    assert_eq!(pair.classification, expected, "{pair:?}");
    assert_eq!(pair.unknown_reason, None, "{pair:?}");
    assert!(!report.incomplete, "{report:?}");
    assert!(
        audit
            .findings
            .iter()
            .all(|finding| finding.code != "contact.unknown")
    );
    assert_eq!(pair.min_surface_distance_m, distance, "{pair:?}");
}

#[test]
fn f32_flush_roundoff_is_admitted_but_real_penetration_is_detected() {
    for storage in [[true, true], [true, false], [false, true]] {
        for overlap in [1.4e-9, 5e-7] {
            assert_pair(&crossed_boxes(-overlap, storage), Contact, Some(0.0));
        }
        assert_pair(&crossed_boxes(-1.5e-5, storage), Intersecting, Some(0.0));
    }
}

#[test]
fn an_overlap_at_the_f32_allowance_cap_is_intersecting() {
    let mut scene = crossed_boxes(-1e-5, [true, false]);
    for node in &mut scene.nodes {
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(0.0, 16.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
    }
    assert_pair(&scene, Intersecting, Some(0.0));
}

#[test]
fn f32_end_face_meets_an_exact_slider_origin_at_both_scales() {
    for face in [0.027, 1_024.000_080] {
        let mut scene = Scene::new();
        let base = add_box(
            &mut scene,
            [face - 0.0625, -0.0625, -0.015625],
            [face, 0.0625, 0.015625],
            true,
        );
        let slider = add_box(
            &mut scene,
            [0.0, -0.015625, -0.0625],
            [0.0625, 0.015625, 0.0625],
            false,
        );
        assert_eq!(scene.roots.pop(), Some(slider));
        scene[base].children.push(slider);
        scene[slider].parent = Some(base);
        let mut joint =
            KinematicJoint::new("slide", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
        joint.limits = Some(JointLimits::new(0.0, 0.01));
        scene[slider].joint = Some(joint);

        let pose = |translation| AuthoredTransform64::Trs {
            translation: [translation, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        };
        assert!(f64::from(face as f32) > face);
        scene[slider].set_transform_f64(pose(face));
        assert_pair(&scene, Contact, Some(0.0));
        let sweep =
            analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), None).unwrap();
        assert!(sweep.passed, "{sweep:?}");

        scene[slider].set_transform_f64(pose(face - 0.001));
        assert_pair(&scene, Intersecting, Some(0.0));
    }
}

#[test]
fn rotating_a_flush_pair_preserves_its_classification() {
    for (overlap, class) in [(5e-7, Contact), (1.5e-5, Intersecting)] {
        let mut scene = crossed_boxes(-overlap, [true; 2]);
        for node in &mut scene.nodes {
            node.transform = AuthoredTransform::Trs {
                translation: Vec3::ZERO,
                rotation: Quat::from_xyzw(0.2, -0.3, 0.1, 0.9),
                scale: Vec3::ONE,
            };
        }
        assert_pair(&scene, class, Some(0.0));
    }
}

#[test]
fn f64_retains_micrometer_intersection_detection() {
    assert_pair(&crossed_boxes(-5e-9, [false; 2]), Contact, Some(0.0));
    assert_pair(&crossed_boxes(-1e-6, [false; 2]), Intersecting, Some(0.0));
}

const SEATING_PLANE: f64 = 0.015;

fn washer([bottom, top]: [f64; 2], [inner, outer]: [f64; 2], phase: f64) -> Primitive {
    const SEGMENTS: u32 = 64;
    let mut profile = vec![[inner, top], [inner, bottom]];
    // Concentric loops on both caps reproduce the triangulated seating faces of CSG parts.
    profile.extend((1..=6).map(|step| [inner + (outer - inner) * f64::from(step) / 6.0, bottom]));
    profile.extend(
        (1..=6)
            .rev()
            .map(|step| [inner + (outer - inner) * f64::from(step) / 6.0, top]),
    );
    let positions = profile
        .iter()
        .flat_map(|&[radius, z]| {
            (0..SEGMENTS).map(move |step| {
                let (sin, cos) = (phase + TAU * f64::from(step) / f64::from(SEGMENTS)).sin_cos();
                [radius * cos, radius * sin, z]
            })
        })
        .collect::<Vec<_>>();
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    let rings = profile.len() as u32;
    primitive.indices = Some(
        (0..rings)
            .flat_map(|ring| {
                let next = (ring + 1) % rings;
                (0..SEGMENTS).flat_map(move |step| {
                    let after = (step + 1) % SEGMENTS;
                    let [a, b, c, d] = [
                        ring * SEGMENTS + step,
                        ring * SEGMENTS + after,
                        next * SEGMENTS + after,
                        next * SEGMENTS + step,
                    ];
                    [a, b, c, a, c, d]
                })
            })
            .collect(),
    );
    primitive
}

fn seated_washers(overlap: f64, upper_radii: [f64; 2], swapped: bool) -> Scene {
    let mut scene = Scene::new();
    let mut primitives = [
        washer([0.012, SEATING_PLANE], [0.003, 0.009], 0.0),
        washer([SEATING_PLANE - overlap, 0.017], upper_radii, 0.02),
    ];
    if swapped {
        primitives.swap(0, 1);
    }
    for primitive in primitives {
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    scene
}

#[test]
fn jittered_f64_washers_complete_within_a_small_triangle_budget() {
    let mut config = ContactAuditConfig::default();
    config.max_triangle_checks = 6_000;
    for (overlap, swapped) in [(1e-15, false), (1e-15, true), (1e-11, false)] {
        let scene = seated_washers(overlap, [0.0032, 0.0075], swapped);
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        let [pair] = report.pairs.as_slice() else {
            panic!("expected one washer pair, got {report:?}");
        };
        assert_eq!(pair.classification, Contact, "{pair:?}");
        assert!(!report.incomplete, "{report:?}");
        assert_eq!(pair.min_surface_distance_m, Some(0.0));
        let witness = pair.witness_a.unwrap();
        assert_eq!(pair.witness_b, Some(witness));
        assert!((SEATING_PLANE - overlap..=SEATING_PLANE).contains(&witness[2]));
        assert!((0.0031..=0.0076).contains(&witness[0].hypot(witness[1])));
        assert!(
            report.triangle_checks <= 6_000,
            "{overlap:e} m of overlap used {} triangle checks",
            report.triangle_checks
        );
    }
}

#[test]
fn ten_micrometer_washer_penetration_is_intersecting() {
    assert_pair(
        &seated_washers(1e-5, [0.0032, 0.0075], false),
        Intersecting,
        Some(0.0),
    );
}

#[test]
fn a_shallow_bounds_overlap_without_a_surface_witness_is_a_gap() {
    // The upper washer fits inside the flange bore, even though their bounds overlap.
    let scene = seated_washers(1e-15, [0.001, 0.002], false);
    let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    let pair = &report.pairs[0];
    assert_eq!(pair.classification, NearGap, "{pair:?}");
    assert!(pair.min_surface_distance_m.unwrap() > 0.0009);
    assert_ne!(pair.witness_a, pair.witness_b);
    assert!(!report.incomplete, "{report:?}");
}

#[test]
fn a_sub_flush_shell_fully_inside_another_body_is_intersecting() {
    let mut scene = Scene::new();
    add_box(&mut scene, [0.0; 3], [1.0; 3], false);
    add_box(&mut scene, [0.2, 0.2, 1e-9], [0.4, 0.4, 5e-9], false);
    assert_pair(&scene, Intersecting, None);
}

#[test]
fn a_static_root_batch_does_not_turn_flush_roundoff_into_penetration() {
    for (narrow, gap, expected) in [
        (true, 0.0, Contact),
        (false, 0.0, Contact),
        (true, -1e-5, Intersecting),
        (false, -1e-5, Intersecting),
    ] {
        let mut scene = Scene::new();
        let deck = add_box(&mut scene, [-0.5, -1.0, -1.0], [0.5, 1.0, 1.0], narrow);
        let post = add_box(
            &mut scene,
            [-1.2, -1.0, -0.5],
            [-1.06 + 0.16 - gap, 0.5, 0.5],
            narrow,
        );
        let other = add_box(&mut scene, [-0.8, 0.75, 0.75], [-0.7, 0.875, 0.875], narrow);
        let post_mesh = scene[scene[post].mesh_instances[0]].mesh;
        let other_mesh = scene[scene[other].mesh_instances[0]].mesh;
        let distant = scene[other_mesh].primitives[0].clone();
        scene[post_mesh].primitives.push(distant);
        scene.mesh_instances.pop();
        scene.nodes.pop();
        scene.meshes.pop();
        scene.roots.pop();

        // The batch's second component crosses the mating plane, but is
        // separated from the deck in Y and Z.
        scene[deck].set_transform_f64(AuthoredTransform64::Trs {
            translation: [if narrow { f64::from(-0.4_f32) } else { -0.4 }, -0.5, -0.5],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        });
        assert_pair(&scene, expected, Some(0.0));
    }
}

#[test]
fn exact_gap_thresholds_are_inclusive() {
    let near_gap = 5e-3_f64;
    let contact = 1e-4_f64;
    for (gap, class, distance) in [
        (near_gap, NearGap, Some(near_gap)),
        (contact, Contact, Some(contact)),
        (near_gap.next_up(), Disjoint, None),
        (contact.next_up(), NearGap, Some(contact.next_up())),
    ] {
        assert_pair(&crossed_boxes(gap, [false; 2]), class, distance);
    }
}

#[test]
fn sub_flush_positive_gaps_keep_measured_distances() {
    for gap in [1e-15, 1e-11] {
        let report = analyze_scene_contacts(
            &crossed_boxes(gap, [false; 2]),
            &ContactAuditConfig::default(),
            None,
        )
        .unwrap()
        .report;
        let pair = &report.pairs[0];
        assert_eq!(pair.classification, Contact, "{pair:?}");
        assert!(!report.incomplete, "{report:?}");
        let distance = pair.min_surface_distance_m.unwrap();
        // Allow rounding at the scale of the box coordinates.
        assert!(distance > 0.0 && (distance - gap).abs() <= 0.0625 * f64::EPSILON);
    }
}

#[test]
fn a_wide_interval_across_the_gap_threshold_remains_indeterminate() {
    let mut scene = crossed_boxes(5e-3, [false; 2]);
    let stretch = 2.0_f32.powi(26);
    for node in &mut scene.nodes {
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1.0, stretch, stretch),
        };
    }
    let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    let pair = &report.pairs[0];
    assert_eq!(pair.classification, Unknown, "{pair:?}");
    assert_eq!(
        pair.unknown_reason,
        Some(ContactUnknownReason::NumericIndeterminate)
    );
    assert!(pair.error_bound_m > 1e-9, "{pair:?}");
}
