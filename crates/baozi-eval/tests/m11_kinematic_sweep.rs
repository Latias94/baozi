use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, FRAC_PI_3, TAU},
};

use baozi_core::{
    AuthoredTransform, CancellationToken, CollisionRole, JointLimits, KinematicJoint,
    KinematicJointKind, LogicalMesh, MeshInstanceId, MetadataValue, Node, NodeId, Primitive, Quat,
    Scene, TopologyKind, Vec3,
};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, EvalError, EvaluatedPrimitive, KinematicSweepConfig,
    SceneEvaluator, ScenePose, SweepCoverage, analyze_pose_contacts, analyze_scene_contacts,
    audit::{AuditConfig, analyze_kinematic_sweep, audit_scene_at_pose},
    evaluate_joint_pose,
    preview::{PreviewConfig, PreviewMode, PreviewView, render_pose_preview, render_scene_preview},
    visible_mesh_placements,
};

fn named_node(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn attach_box(
    scene: &mut Scene,
    node: NodeId,
    [x0, y0, z0]: [f64; 3],
    [x1, y1, z1]: [f64; 3],
    role: CollisionRole,
) -> MeshInstanceId {
    let positions = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene.mesh_instances[instance.index()].collision_role = role;
    instance
}

fn preview_config() -> PreviewConfig {
    PreviewConfig::single(PreviewView::Iso)
        .with_width(144)
        .with_height(144)
        .with_show_grid(false)
        .with_show_overlay(false)
}

#[test]
fn collision_only_proxy_leaves_visual_pixels_and_occurrences_unchanged() {
    let mut scene = Scene::new();
    let part = scene.add_root_node(named_node("part"));
    let visual = attach_box(&mut scene, part, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    let config = preview_config();
    let baseline = render_scene_preview(&scene, &config, None).unwrap();
    assert_eq!(baseline.report.coverage.rendered_instances, 1);
    let proxy = attach_box(
        &mut scene,
        part,
        [-5.0, -2.0, -3.0],
        [5.0; 3],
        CollisionRole::Collision,
    );

    let preview = render_scene_preview(&scene, &config, None).unwrap();
    assert!(
        preview.image == baseline.image,
        "proxy changed rendered pixels"
    );
    assert_eq!(preview.report.coverage, baseline.report.coverage);
    let visible: Vec<_> = visible_mesh_placements(&scene, None, None)
        .unwrap()
        .map(|source| source.unwrap().1)
        .collect();
    assert_eq!(visible, [Some(visual)]);

    let pose = ScenePose::from_rest(&scene).unwrap();
    let baked = SceneEvaluator::new().bake_pose(&scene, &pose).unwrap();
    assert_eq!(baked[proxy].collision_role, CollisionRole::Collision);
    assert!(render_scene_preview(&baked, &config, None).unwrap().image == baseline.image);

    scene.mesh_instances[proxy.index()].collision_role = CollisionRole::VisualAndCollision;
    let preview = render_scene_preview(&scene, &config, None).unwrap();
    assert_eq!(preview.report.coverage.visible_mesh_instances, 2);
}

#[test]
fn contacts_prefer_explicit_proxies_per_node_and_fall_back_to_visuals() {
    let mut scene = Scene::new();
    let part = scene.add_root_node(named_node("part"));
    let obstacle = scene.add_root_node(named_node("obstacle"));
    let visual = attach_box(&mut scene, part, [4.0; 3], [5.0; 3], CollisionRole::Visual);
    let obstacle_visual = attach_box(
        &mut scene,
        obstacle,
        [0.0; 3],
        [1.0; 3],
        CollisionRole::Visual,
    );
    let config = ContactAuditConfig::default();
    let fallback = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(fallback.bodies[0].instance, Some(visual));
    assert_eq!(fallback.status_counts.disjoint, 1);

    for role in [CollisionRole::Collision, CollisionRole::VisualAndCollision] {
        let mut scene = scene.clone();
        let proxy = attach_box(&mut scene, part, [0.25, 0.0, 0.0], [1.25, 1.0, 1.0], role);
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        assert!(!report.incomplete);
        assert_eq!(report.body_count, 2);
        assert_eq!(report.bodies[0].instance, Some(obstacle_visual));
        assert_eq!(report.bodies[1].instance, Some(proxy));
        assert_eq!(report.body_label(1), Some("part"));
        assert_eq!(
            report.pairs[0].classification,
            ContactClassification::Intersecting
        );
    }
}

#[test]
fn contacts_fall_back_to_visuals_without_a_visible_proxy_placement() {
    let mut scene = Scene::new();
    let part = scene.add_root_node(named_node("part"));
    let other = scene.add_root_node(named_node("other"));
    let visual = attach_box(&mut scene, part, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    attach_box(&mut scene, other, [0.5; 3], [1.5; 3], CollisionRole::Visual);
    let empty = attach_box(
        &mut scene,
        part,
        [4.0; 3],
        [5.0; 3],
        CollisionRole::Collision,
    );
    scene[empty].instance_transforms = Some(Vec::new());

    let mut hidden = named_node("hidden proxy");
    hidden.visible = false;
    hidden.metadata.insert(
        "urdf.geometry.kind".into(),
        MetadataValue::String("collision".into()),
    );
    let hidden = scene.add_child_node(part, hidden).unwrap();
    attach_box(
        &mut scene,
        hidden,
        [4.0; 3],
        [5.0; 3],
        CollisionRole::Collision,
    );

    let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    assert!(!report.incomplete);
    assert_eq!(report.body_count, 2);
    assert_eq!(report.bodies[0].instance, Some(visual));
    assert_eq!(report.status_counts.intersecting, 1);
}

#[test]
fn dual_role_instances_on_one_plain_node_do_not_self_collide() {
    let mut scene = Scene::new();
    let part = scene.add_root_node(named_node("part"));
    let a = attach_box(&mut scene, part, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    let b = attach_box(&mut scene, part, [0.5; 3], [1.5; 3], CollisionRole::Visual);
    let config = ContactAuditConfig::default();
    let visuals = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(visuals.status_counts.intersecting, 1);

    scene[a].collision_role = CollisionRole::VisualAndCollision;
    scene[b].collision_role = CollisionRole::VisualAndCollision;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert!(!report.incomplete);
    assert_eq!(report.body_count, 2);
    assert_eq!(report.status_counts.intersecting, 0);
}

#[test]
fn contact_preview_does_not_paint_proxy_evidence_on_another_instance() {
    let mut scene = Scene::new();
    let part = scene.add_root_node(named_node("part"));
    let other = scene.add_root_node(named_node("other"));
    attach_box(&mut scene, part, [2.0; 3], [3.0; 3], CollisionRole::Visual);
    attach_box(&mut scene, other, [4.0; 3], [5.0; 3], CollisionRole::Visual);
    let config = preview_config().with_mode(PreviewMode::Contact);
    let baseline = render_scene_preview(&scene, &config, None).unwrap();

    let obstacle = scene.add_root_node(named_node("obstacle"));
    attach_box(
        &mut scene,
        part,
        [-1.0; 3],
        [1.0; 3],
        CollisionRole::Collision,
    );
    attach_box(
        &mut scene,
        obstacle,
        [-0.25; 3],
        [0.25; 3],
        CollisionRole::Collision,
    );
    let with_proxies = render_scene_preview(&scene, &config, None).unwrap();
    let contacts = with_proxies.report.contacts.unwrap();
    assert_eq!(contacts.status_counts.intersecting, 1);
    assert_eq!(contacts.body_label(1), Some("part"));
    assert_eq!(contacts.body_label(2), Some("obstacle"));
    assert!(with_proxies.image == baseline.image);
}

fn joint_node(name: &str, kind: KinematicJointKind, axis: [f64; 3]) -> Node {
    let mut node = named_node(name);
    node.joint = Some(KinematicJoint::new(name, kind, axis));
    node
}

fn translation(offset: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: offset.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

#[track_caller]
fn assert_point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "expected {expected}, got {actual}"
        );
    }
}

#[test]
fn joint_pose_composes_revolute_and_prismatic_motion_in_the_authored_link_frames() {
    let mut scene = Scene::new();
    let mut base = named_node("base");
    base.transform = translation([1.0, 2.0, 3.0]);
    let base = scene.add_root_node(base);
    let mut shoulder = joint_node("shoulder", KinematicJointKind::Revolute, [0.0, 0.0, 1.0]);
    shoulder.transform = translation([1.0, 0.0, 0.0]);
    shoulder.joint.as_mut().unwrap().limits = Some(JointLimits::new(-0.1, 0.1));
    let shoulder = scene.add_child_node(base, shoulder).unwrap();
    let mut slide = joint_node("slide", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    slide.transform = AuthoredTransform::Trs {
        translation: Vec3::new(2.0, 0.0, 0.0),
        rotation: Quat::from_xyzw(0.0, 0.0, 0.5, 0.5),
        scale: Vec3::ONE,
    };
    slide.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 0.1));
    let slide = scene.add_child_node(shoulder, slide).unwrap();
    attach_box(&mut scene, slide, [0.0; 3], [0.1; 3], CollisionRole::Visual);

    let values = BTreeMap::from([("shoulder", FRAC_PI_2), ("slide", 0.25)]);
    let pose = evaluate_joint_pose(&scene, &values, None).unwrap();
    assert_point(
        pose.worlds()[slide].transform_point3_f64([0.0; 3]),
        [1.75, 4.0, 3.0],
    );
    let preview = render_pose_preview(&scene, &pose, &preview_config(), None).unwrap();
    assert_eq!(preview.report.coverage.rendered_instances, 1);
    assert!(preview.report.coverage.covered_pixel_count > 0);

    let contacts =
        analyze_pose_contacts(&scene, &pose, &ContactAuditConfig::default(), None).unwrap();
    assert_eq!(contacts.report.bodies[0].node, Some(slide));
    let audit = audit_scene_at_pose(&scene, &pose, &AuditConfig::default(), None, None).unwrap();
    assert_point(audit.metrics.bounds_min_meters.unwrap(), [1.65, 3.9, 3.0]);
}

#[test]
fn prismatic_pose_preserves_small_motion_at_large_coordinates_in_wide_bounds() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    let mut slide = joint_node("slide", KinematicJointKind::Prismatic, [1.0005, 0.0, 0.0]);
    slide.transform = translation([16_777_216.0, 0.0, 0.0]);
    let slide = scene.add_child_node(base, slide).unwrap();
    attach_box(&mut scene, slide, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    let pose = evaluate_joint_pose(&scene, &BTreeMap::from([("slide", 0.25)]), None).unwrap();
    let bounds = SceneEvaluator::new()
        .compute_animated_bounds_f64_with_scratch(&scene, &pose, &mut EvaluatedPrimitive::default())
        .unwrap()
        .unwrap();
    assert_point(bounds.0, [16_777_216.25, 0.0, 0.0]);
}

#[test]
fn prismatic_pose_and_sweep_use_meters_under_both_normalization_layouts() {
    for baked in [false, true] {
        let mut scene = Scene::new();
        // Both modes keep the joint subtree under the fit and divide the unit scale by 1/4.
        scene.space.unit_scale_to_meters = Some(0.5);
        let mut fit = named_node("fit");
        fit.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: [0.25; 3].into(),
        };
        let fit = scene.add_root_node(fit);
        let mut base = named_node("base");
        base.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: [2.0, 4.0, 8.0].into(),
        };
        let base = scene.add_child_node(fit, base).unwrap();
        let mut slide = joint_node("slide", KinematicJointKind::Prismatic, [1.0005, 0.0, 0.0]);
        slide.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: [0.5, 1.0, 1.0].into(),
        };
        slide.joint.as_mut().unwrap().limits = Some(JointLimits::new(-8.0, 8.0));
        let slide = scene.add_child_node(base, slide).unwrap();
        attach_box(&mut scene, slide, [0.0; 3], [1.0; 3], CollisionRole::Visual);
        // BakeGeometry moves static geometry to an identity root with the fit in its vertices.
        let (owner, vertex_scale) = if baked {
            (scene.add_root_node(named_node("baked")), 0.25)
        } else {
            (fit, 1.0)
        };
        attach_box(
            &mut scene,
            owner,
            [8.5, 0.5, 0.5].map(|axis| axis * vertex_scale),
            [9.5, 1.5, 1.5].map(|axis| axis * vertex_scale),
            CollisionRole::Visual,
        );

        let pose = evaluate_joint_pose(&scene, &BTreeMap::from([("slide", 1.0)]), None).unwrap();
        let point_m = pose.worlds()[slide]
            .transform_point3_f64([0.0; 3])
            .map(|axis| axis * scene.space.unit_scale_to_meters.unwrap());
        assert_eq!(point_m, [1.0, 0.0, 0.0], "baked = {baked}");

        let config = KinematicSweepConfig {
            samples_per_joint: 3,
            ..Default::default()
        };
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(!report.incomplete, "{report:?}");
        assert_eq!(report.max_step_m, Some(1.0));
        let [hit] = report.collisions.as_slice() else {
            panic!("{report:?}");
        };
        assert_eq!(hit.joint_values, BTreeMap::from([("slide".into(), 1.0)]));
    }
}

#[test]
fn joint_pose_rejects_invalid_values_and_keeps_a_fixed_joint_at_zero() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    let mut fixed = joint_node("fixed", KinematicJointKind::Fixed, [0.0; 3]);
    fixed.transform = translation([1.0, 2.0, 3.0]);
    let fixed = scene.add_child_node(base, fixed).unwrap();
    scene
        .add_child_node(
            base,
            joint_node("spin", KinematicJointKind::Continuous, [0.0, 0.0, 1.0]),
        )
        .unwrap();

    for (name, value) in [("missing", 0.0), ("fixed", 0.1)] {
        assert!(matches!(
            evaluate_joint_pose(&scene, &BTreeMap::from([(name, value)]), None),
            Err(EvalError::InvalidData(_))
        ));
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            evaluate_joint_pose(&scene, &BTreeMap::from([("spin", value)]), None),
            Err(EvalError::NonFinite(_))
        ));
    }
    let pose = evaluate_joint_pose(&scene, &BTreeMap::from([("fixed", 0.0)]), None).unwrap();
    assert_eq!(pose.locals()[fixed.index()], scene[fixed].transform);
}

fn arm() -> (Scene, NodeId, NodeId) {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    attach_box(&mut scene, base, [-0.2; 3], [0.2; 3], CollisionRole::Visual);
    let mut shoulder = joint_node("shoulder", KinematicJointKind::Revolute, [0.0, 0.0, 1.0]);
    shoulder.joint.as_mut().unwrap().limits = Some(JointLimits::new(-FRAC_PI_3, FRAC_PI_3));
    let shoulder = scene.add_child_node(base, shoulder).unwrap();
    attach_box(
        &mut scene,
        shoulder,
        [1.8, -0.15, -0.15],
        [2.2, 0.15, 0.15],
        CollisionRole::Visual,
    );
    let mut slide = joint_node("slide", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    slide.transform = translation([3.0, 0.0, 0.0]);
    slide.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 0.5));
    let slide = scene.add_child_node(shoulder, slide).unwrap();
    attach_box(
        &mut scene,
        slide,
        [-0.1; 3],
        [0.1; 3],
        CollisionRole::Visual,
    );
    (scene, base, shoulder)
}

#[test]
fn clean_two_joint_arm_reports_sampled_coverage_and_grid_spacing() {
    let (scene, _, _) = arm();
    let report = analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), None).unwrap();
    assert!(report.passed, "{report:?}");
    assert!(!report.incomplete);
    assert_eq!(report.coverage, SweepCoverage::Sampled);
    assert_eq!(report.movable_joints, ["shoulder", "slide"]);
    assert_eq!(report.samples_per_joint, 9);
    assert_eq!(report.pose_evaluations, 1 + 2 * 9 + 3 * 3);
    assert!((report.max_step_rad.unwrap() - FRAC_PI_3 / 4.0).abs() < 1e-12);
    assert_eq!(report.max_step_m, Some(0.0625));
    assert!(report.collisions.is_empty());
}

#[test]
fn sweep_catches_a_collision_at_sixty_degrees_after_a_clear_rest_pose() {
    let (mut scene, base, shoulder) = arm();
    let obstacle = scene.add_child_node(base, named_node("obstacle")).unwrap();
    attach_box(
        &mut scene,
        obstacle,
        [0.9, 1.60, 0.02],
        [1.15, 1.85, 0.22],
        CollisionRole::Visual,
    );
    let config = KinematicSweepConfig {
        samples_per_joint: 3,
        check_pairs: false,
        ..Default::default()
    };
    let rest = analyze_scene_contacts(&scene, &config.contacts, None).unwrap();
    assert_eq!(rest.report.status_counts.intersecting, 0);

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(!report.incomplete, "{report:?}");
    let [hit] = report.collisions.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(hit.pose_label, "shoulder=1.0472");
    assert_eq!(
        hit.joint_values,
        BTreeMap::from([("shoulder".into(), FRAC_PI_3)])
    );
    assert_eq!((hit.node_a, hit.node_b), (shoulder, obstacle));
    assert_eq!(hit.label_a.as_deref(), Some("base/shoulder"));
    assert_eq!(hit.label_b.as_deref(), Some("base/obstacle"));
    assert!(!hit.is_direct_joint_neighbor);
    assert_eq!(hit.min_surface_distance_m, 0.0);
    assert_eq!(hit.classification, ContactClassification::Intersecting);
    let message = report.intersection_message.as_deref().unwrap();
    assert!(
        message.contains("shoulder=1.0472") && message.contains("base/shoulder <-> base/obstacle")
    );
}

#[test]
fn direct_joint_neighbors_require_an_explicit_exemption_and_remain_reported() {
    let (mut scene, base, shoulder) = arm();
    attach_box(
        &mut scene,
        base,
        [1.9, 0.02, 0.02],
        [2.3, 0.18, 0.18],
        CollisionRole::Collision,
    );
    scene.nodes[shoulder.index()].joint.as_mut().unwrap().limits = Some(JointLimits::new(0.5, 1.0));
    let mut config = KinematicSweepConfig {
        samples_per_joint: 3,
        check_pairs: false,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(!report.incomplete, "{report:?}");
    let rest = &report.collisions[0];
    assert_eq!(rest.pose_label, "rest");
    assert!(rest.joint_values.is_empty());
    assert_eq!((rest.node_a, rest.node_b), (shoulder, base));
    assert!(
        report
            .collisions
            .iter()
            .all(|hit| hit.is_direct_joint_neighbor)
    );

    config.exempt_direct_joint_neighbors = true;
    let exempt = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(exempt.passed);
    assert!(exempt.intersection_message.is_none());
    assert_eq!(exempt.collisions, report.collisions);
}

#[test]
fn pairwise_sweep_checks_combinations_and_honors_the_pair_cap() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    let mut x = joint_node("x", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    x.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 1.0));
    let x = scene.add_child_node(base, x).unwrap();
    let mut y = joint_node("y", KinematicJointKind::Prismatic, [0.0, 1.0, 0.0]);
    y.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 1.0));
    let y = scene.add_child_node(x, y).unwrap();
    attach_box(&mut scene, y, [0.0; 3], [0.2; 3], CollisionRole::Visual);
    let obstacle = scene.add_root_node(named_node("obstacle"));
    attach_box(
        &mut scene,
        obstacle,
        [1.1, 1.1, 0.1],
        [1.3, 1.3, 0.3],
        CollisionRole::Visual,
    );
    let mut config = KinematicSweepConfig {
        samples_per_joint: 3,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(!report.incomplete);
    let [hit] = report.collisions.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(hit.pose_label, "x=1.0000,y=1.0000");
    assert_eq!(
        hit.joint_values,
        BTreeMap::from([("x".into(), 1.0), ("y".into(), 1.0)])
    );

    config.max_joint_pairs = 0;
    let capped = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(capped.incomplete);
    assert!(!capped.passed);
    assert_eq!(capped.pose_evaluations, 0);
    assert_eq!(
        capped.incomplete_reason.as_deref(),
        Some("requested joint pair count (1) exceeds max_joint_pairs (0)")
    );

    config.check_pairs = false;
    let singles = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(singles.passed);
    assert!(!singles.incomplete);
    assert_eq!(singles.pose_evaluations, 1 + 2 * 3);

    for name in ["spin_1", "spin_2", "spin_3"] {
        scene
            .add_child_node(
                base,
                joint_node(name, KinematicJointKind::Continuous, [0.0, 0.0, 1.0]),
            )
            .unwrap();
    }
    config.check_pairs = true;
    config.max_joint_pairs = 6;
    let over_four = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(over_four.incomplete);
    assert!(!over_four.passed);
    assert_eq!(over_four.pose_evaluations, 0);

    config.max_joint_pairs = 10;
    let all_pairs = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!all_pairs.incomplete);
    assert!(!all_pairs.passed);
    assert_eq!(all_pairs.pose_evaluations, 1 + 5 * 3 + 10 * 9);
    assert_eq!(all_pairs.collisions, report.collisions);
}

#[test]
fn sweep_rejects_a_partial_pair_budget_for_three_movable_joints() {
    let (mut scene, base, _) = arm();
    scene
        .add_child_node(
            base,
            joint_node("spin", KinematicJointKind::Continuous, [0.0, 0.0, 1.0]),
        )
        .unwrap();
    let config = KinematicSweepConfig {
        max_joint_pairs: 1,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 0);
    assert_eq!(
        report.incomplete_reason.as_deref(),
        Some("requested joint pair count (3) exceeds max_joint_pairs (1)")
    );
}

#[test]
fn sweep_reports_collision_geometry_omitted_at_import() {
    let (mut scene, _, _) = arm();
    scene.metadata.insert(
        "baozi.robotics.collision_omitted".into(),
        MetadataValue::Bool(true),
    );
    let config = KinematicSweepConfig::default();
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 0);
    assert_eq!(
        report.incomplete_reason.as_deref(),
        Some("source robotics collision geometry was omitted during import")
    );
}

#[test]
fn sweep_rejects_joint_names_before_copying_them_over_budget() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    scene
        .add_child_node(
            base,
            joint_node(
                &"j".repeat(4096),
                KinematicJointKind::Continuous,
                [1.0, 0.0, 0.0],
            ),
        )
        .unwrap();
    let mut config = KinematicSweepConfig::default();
    config.contacts.max_memory_bytes = 1;

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 0);
    assert!(report.movable_joints.is_empty());
    assert!(report.collisions.is_empty());
    assert!(report.incomplete_reason.unwrap().contains("memory budget"));
}

#[test]
fn sweep_bounds_accumulated_collision_records_and_their_joint_names() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    let obstacle = scene.add_root_node(named_node("obstacle"));
    attach_box(&mut scene, base, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    attach_box(
        &mut scene,
        obstacle,
        [0.5; 3],
        [1.5; 3],
        CollisionRole::Visual,
    );
    let name = "j".repeat(32 * 1024);
    scene
        .add_child_node(
            base,
            joint_node(&name, KinematicJointKind::Continuous, [1.0, 0.0, 0.0]),
        )
        .unwrap();
    let mut config = KinematicSweepConfig {
        samples_per_joint: 3,
        ..Default::default()
    };
    config.contacts.max_memory_bytes = 144 * 1024;

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 3);
    assert_eq!(report.collisions.len(), 2);
    assert_eq!(report.collisions[0].pose_label, "rest");
    assert_eq!(
        report.collisions[1].joint_values.get(&name),
        Some(&-std::f64::consts::PI)
    );
    assert!(
        report
            .incomplete_reason
            .unwrap()
            .contains("collision records")
    );
}

#[test]
fn sweep_rejects_an_over_budget_plan_and_propagates_incomplete_contacts() {
    let (scene, _, _) = arm();
    let mut config = KinematicSweepConfig {
        max_pose_evaluations: 1,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(report.incomplete);
    assert_eq!(report.pose_evaluations, 0);
    assert!(
        report
            .incomplete_reason
            .unwrap()
            .contains("max_pose_evaluations")
    );

    config.max_pose_evaluations = 256;
    config.contacts.max_bodies = 1;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(report.incomplete);
    assert!(report.incomplete_reason.unwrap().contains("contact audit"));
}

#[test]
fn truncated_intersection_details_cannot_hide_a_failure() {
    let (mut scene, base, shoulder) = arm();
    let obstacle = scene.add_child_node(base, named_node("obstacle")).unwrap();
    attach_box(
        &mut scene,
        base,
        [1.9, 0.02, 0.02],
        [2.3, 0.18, 0.18],
        CollisionRole::Collision,
    );
    attach_box(
        &mut scene,
        obstacle,
        [1.9, -0.10, -0.05],
        [2.1, -0.01, 0.05],
        CollisionRole::Collision,
    );
    scene.nodes[shoulder.index()].joint.as_mut().unwrap().limits = Some(JointLimits::new(0.5, 1.0));
    let mut config = KinematicSweepConfig {
        samples_per_joint: 2,
        check_pairs: false,
        exempt_direct_joint_neighbors: true,
        ..Default::default()
    };
    config.contacts.max_reported_pairs = 1;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(report.incomplete);
    assert_eq!(
        report.incomplete_reason.as_deref(),
        Some("contact audit omitted intersection details at rest")
    );
    assert_eq!(report.collisions[0].pose_label, "rest");
    assert!(
        report
            .collisions
            .iter()
            .all(|hit| hit.is_direct_joint_neighbor)
    );

    config.contacts.max_reported_pairs = 2;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(!report.incomplete);
    assert!(report.collisions.iter().any(|hit| {
        hit.pose_label == "rest" && hit.node_b == obstacle && !hit.is_direct_joint_neighbor
    }));
}

#[test]
fn sweep_validates_config_and_reports_linear_steps_in_meters() {
    let (mut scene, _, _) = arm();
    scene.space.unit_scale_to_meters = Some(0.01);
    let mut config = KinematicSweepConfig {
        samples_per_joint: 2,
        check_pairs: false,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert_eq!(report.max_step_m, Some(0.005));

    for invalid in [1, 34] {
        config.samples_per_joint = invalid;
        assert!(matches!(
            analyze_kinematic_sweep(&scene, &config, None),
            Err(EvalError::InvalidData(_))
        ));
    }
    config.samples_per_joint = 9;
    config.max_pose_evaluations = 0;
    assert!(matches!(
        analyze_kinematic_sweep(&scene, &config, None),
        Err(EvalError::InvalidData(_))
    ));
    config.max_pose_evaluations = 256;
    config.contacts.contact_tolerance_meters = f64::NAN;
    assert!(matches!(
        analyze_kinematic_sweep(&scene, &config, None),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn sweep_reports_unbounded_prismatic_motion_and_samples_a_continuous_revolution() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    scene
        .add_child_node(
            base,
            joint_node("spin", KinematicJointKind::Continuous, [0.0, 0.0, 1.0]),
        )
        .unwrap();
    scene
        .add_child_node(
            base,
            joint_node("slide", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]),
        )
        .unwrap();
    let config = KinematicSweepConfig {
        samples_per_joint: 4,
        ..Default::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed);
    assert!(report.incomplete);
    assert_eq!(
        report.incomplete_reason.as_deref(),
        Some("prismatic joint slide has no limits")
    );
    assert_eq!(report.movable_joints, ["spin", "slide"]);
    assert_eq!(report.pose_evaluations, 5);
    assert_eq!(report.max_step_rad, Some(TAU / 4.0));
    assert_eq!(report.max_step_m, None);
}

#[test]
fn pre_cancelled_token_stops_joint_pose_and_sweep() {
    let (scene, _, _) = arm();
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        evaluate_joint_pose(&scene, &BTreeMap::new(), Some(&token)),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), Some(&token)),
        Err(EvalError::Cancelled)
    ));
}
