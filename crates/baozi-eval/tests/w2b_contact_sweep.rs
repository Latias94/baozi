use baozi_core::{
    AuthoredTransform, JointLimits, KinematicJoint, KinematicJointKind, LogicalMesh, Node, NodeId,
    Primitive, Quat, RigidBodyKind, RigidBodyPhysics, Scene, TopologyKind, Vec3,
};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, KinematicSweepConfig, analyze_scene_contacts,
    audit::analyze_kinematic_sweep,
};

fn named_node(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn rigid_link(scene: &mut Scene, name: &str) -> NodeId {
    let mut node = named_node(name);
    node.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    scene.add_root_node(node)
}

fn box_mesh([x0, y0, z0]: [f64; 3], [x1, y1, z1]: [f64; 3]) -> LogicalMesh {
    let corners = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let mut primitive = Primitive::new(TopologyKind::Triangles, corners.into());
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    LogicalMesh::new(vec![primitive])
}

fn attach_mesh(scene: &mut Scene, node: NodeId, mesh: LogicalMesh) {
    let mesh = scene.add_mesh(mesh);
    scene.add_mesh_instance(node, mesh).unwrap();
}

fn box_pair(offset: f64, transform: AuthoredTransform) -> Scene {
    let mut scene = Scene::new();
    let mut rail = named_node("rail");
    rail.transform = transform;
    let rail = scene.add_root_node(rail);
    attach_mesh(&mut scene, rail, box_mesh([0.0; 3], [1.0; 3]));
    let mut carriage = named_node("carriage");
    carriage.transform = transform;
    let carriage = scene.add_root_node(carriage);
    attach_mesh(
        &mut scene,
        carriage,
        box_mesh([1.0 + offset, 0.0, 0.0], [2.0 + offset, 1.0, 1.0]),
    );
    scene
}

#[test]
fn flush_offsets_are_contacts_and_micrometer_overlaps_intersect() {
    let rotated = AuthoredTransform::Trs {
        translation: Vec3::new(3.0, -2.0, 4.0),
        rotation: Quat::from_xyzw(0.2, -0.3, 0.1, 0.9),
        scale: Vec3::ONE,
    };
    for transform in [AuthoredTransform::IDENTITY, rotated] {
        for (offset, expected) in [
            (-5e-16, ContactClassification::Contact),
            (5e-16, ContactClassification::Contact),
            (-5e-10, ContactClassification::Contact),
            (-1e-6, ContactClassification::Intersecting),
            (-1e-5, ContactClassification::Intersecting),
        ] {
            let scene = box_pair(offset, transform);
            let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
                .unwrap()
                .report;
            assert!(!report.incomplete, "{offset:e}, {transform:?}: {report:?}");
            assert_eq!(report.pairs.len(), 1);
            assert_eq!(
                report.pairs[0].classification, expected,
                "{offset:e}, {transform:?}: {report:?}"
            );
        }
    }
}

fn three_hull_link(first_x: f64) -> Scene {
    let mut scene = Scene::new();
    let link = rigid_link(&mut scene, "gripper");
    for (name, x) in [("palm", first_x), ("finger", 3.0), ("sensor", 5.0)] {
        let hull = scene.add_child_node(link, named_node(name)).unwrap();
        attach_mesh(
            &mut scene,
            hull,
            box_mesh([x, 0.0, 0.0], [x + 1.0, 1.0, 1.0]),
        );
    }
    scene
}

#[test]
fn connection_to_one_hull_connects_the_whole_link_without_pair_details() {
    let mut config = ContactAuditConfig::default();
    config.max_reported_pairs = 0;
    for (x, expected) in [(1.0, [1, 0, 0]), (1.001, [0, 1, 0]), (0.75, [0, 0, 1])] {
        let mut scene = three_hull_link(x);
        let base = rigid_link(&mut scene, "fixture");
        attach_mesh(&mut scene, base, box_mesh([0.0; 3], [1.0; 3]));
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        let counts = report.status_counts;
        assert_eq!(
            [counts.contact, counts.near_gap, counts.intersecting],
            expected
        );
        assert!(report.pairs.is_empty());
        assert!(report.floating_body_indices.is_empty(), "{x}: {report:?}");
        assert_eq!(report.floating_bodies_total, 0);
        assert!(!report.floating_incomplete);
    }
}

#[test]
fn a_sole_link_with_disconnected_hulls_has_no_floating_bodies() {
    let scene = three_hull_link(1.0);
    let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    assert_eq!(report.body_count, 3);
    assert!(report.pairs.is_empty());
    assert!(report.floating_body_indices.is_empty(), "{report:?}");
    assert!(!report.floating_incomplete);
}

#[test]
fn an_unresolved_hull_prevents_proving_its_link_is_floating() {
    let mut scene = three_hull_link(1.0);
    let base = rigid_link(&mut scene, "fixture");
    attach_mesh(&mut scene, base, box_mesh([0.0; 3], [1.0; 3]));
    let remote = rigid_link(&mut scene, "loose bracket");
    attach_mesh(&mut scene, remote, box_mesh([8.0; 3], [9.0; 3]));
    let mut config = ContactAuditConfig::default();
    config.max_reported_pairs = 0;
    config.max_candidate_pairs = 0;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(report.status_counts.unknown, 1);
    assert_eq!(report.floating_body_indices, [4]);
    assert_eq!(report.floating_bodies_total, 1);
    assert!(report.floating_incomplete);
}

#[track_caller]
fn assert_intersection(message: Option<&str>, pose: &str, a: &str, b: &str) {
    let message = message.expect("expected a non-exempt intersection diagnostic");
    for part in [pose, a, b] {
        assert!(message.contains(part), "missing {part:?} in {message:?}");
    }
}

#[test]
fn sweep_distinguishes_collisions_and_a_missing_prismatic_range() {
    for (offset, missing_range) in [(-0.25, false), (-0.25, true), (1.0, true)] {
        let mut scene = box_pair(offset, AuthoredTransform::IDENTITY);
        if missing_range {
            let parent = scene.roots[0];
            let mut slider = named_node("slider");
            slider.joint = Some(KinematicJoint::new(
                "travel",
                KinematicJointKind::Prismatic,
                [1.0, 0.0, 0.0],
            ));
            scene.add_child_node(parent, slider).unwrap();
        }
        let config = KinematicSweepConfig::default();
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(!report.passed);
        assert_eq!(report.incomplete, missing_range);
        assert_eq!(
            report.incomplete_reason.as_deref(),
            missing_range.then_some("prismatic joint travel has no limits")
        );
        if offset < 0.0 {
            assert_eq!(report.collisions.len(), 1);
            assert_intersection(
                report.intersection_message.as_deref(),
                "rest",
                "rail",
                "carriage",
            );
        } else {
            assert!(report.collisions.is_empty());
            assert!(report.intersection_message.is_none());
        }
    }
}

#[test]
fn omitted_pairs_keep_non_exempt_evidence_even_when_retained_pairs_are_exempt() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    attach_mesh(&mut scene, base, box_mesh([0.0; 3], [1.0; 3]));
    let mut jaw = named_node("jaw");
    jaw.joint = Some(KinematicJoint::new(
        "mount",
        KinematicJointKind::Fixed,
        [1.0, 0.0, 0.0],
    ));
    let jaw = scene.add_child_node(base, jaw).unwrap();
    attach_mesh(
        &mut scene,
        jaw,
        box_mesh([0.5, 0.25, 0.25], [1.5, 1.25, 1.25]),
    );
    let mut config = KinematicSweepConfig {
        exempt_direct_joint_neighbors: true,
        ..Default::default()
    };
    config.contacts.max_reported_pairs = 0;
    let exempt = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(exempt.incomplete);
    assert!(exempt.intersection_message.is_none());
    assert!(exempt.collisions.is_empty());

    let fixture = scene.add_root_node(named_node("fixture"));
    attach_mesh(
        &mut scene,
        fixture,
        box_mesh([1.25, 0.5, 0.5], [2.25, 1.5, 1.5]),
    );
    for limit in [0, 1] {
        config.contacts.max_reported_pairs = limit;
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(!report.passed);
        assert_eq!(
            report.incomplete_reason.as_deref(),
            Some("contact audit omitted intersection details at rest")
        );
        assert_eq!(report.collisions.len(), limit);
        assert!(
            report
                .collisions
                .iter()
                .all(|hit| hit.is_direct_joint_neighbor)
        );
        assert_intersection(
            report.intersection_message.as_deref(),
            "rest",
            "jaw",
            "fixture",
        );
    }
}

#[test]
fn sweep_diagnostic_recovers_authored_names_when_labels_are_missing_or_generic() {
    let mut scene = Scene::new();
    let assembly = scene.add_root_node(named_node(&"a".repeat(128 * 1024)));
    let jaw = scene
        .add_child_node(assembly, named_node("moving jaw"))
        .unwrap();
    attach_mesh(&mut scene, jaw, box_mesh([0.0; 3], [1.0; 3]));
    let stop = scene.add_root_node(Node::new());
    let mut mesh = box_mesh([0.5; 3], [1.5; 3]);
    mesh.name = Some("hard stop".into());
    attach_mesh(&mut scene, stop, mesh);
    let mut config = KinematicSweepConfig::default();
    config.contacts.max_memory_bytes = 64 * 1024;

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed && !report.incomplete, "{report:?}");
    assert_eq!(report.collisions.len(), 1);
    assert_eq!(report.collisions[0].label_a, None);
    assert_intersection(
        report.intersection_message.as_deref(),
        "rest",
        "moving jaw",
        "hard stop",
    );
}

#[test]
fn a_sampled_collision_remains_named_when_no_record_fits() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    attach_mesh(&mut scene, base, box_mesh([0.0; 3], [1.0; 3]));
    let mut slider = named_node("moving block");
    let mut joint = KinematicJoint::new(
        format!("travel-{}", "j".repeat(32 * 1024)),
        KinematicJointKind::Prismatic,
        [1.0, 0.0, 0.0],
    );
    joint.limits = Some(JointLimits::new(-1.5, -1.0));
    slider.joint = Some(joint);
    let slider = scene.add_child_node(base, slider).unwrap();
    attach_mesh(
        &mut scene,
        slider,
        box_mesh([2.0, 0.0, 0.0], [3.0, 1.0, 1.0]),
    );
    let mut config = KinematicSweepConfig::default();
    config.contacts.max_memory_bytes = 64 * 1024;

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed && report.incomplete);
    assert_eq!(report.pose_evaluations, 2);
    assert!(report.collisions.is_empty());
    assert!(
        report
            .incomplete_reason
            .unwrap()
            .contains("collision records")
    );
    let message = report.intersection_message.as_deref();
    assert_intersection(message, "=-1.5000", "base", "moving block");
    let message = message.unwrap();
    assert!(message.contains("travel-"));
    assert!(message.len() < 512);
}
