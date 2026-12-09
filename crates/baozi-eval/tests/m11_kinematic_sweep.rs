use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, FRAC_PI_3, TAU},
    time::{Duration, Instant},
};

use baozi_core::{
    AuthoredTransform, CancellationToken, CollisionRole, InfluenceRows, JointLimits, JointMimic,
    KinematicJoint, KinematicJointKind, LogicalMesh, Mat4, MeshInstanceId, MetadataValue, Node,
    NodeId, Primitive, Quat, RigidBodyKind, RigidBodyPhysics, Scene, Skin, TopologyKind, Vec3,
};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, EvalError, EvaluatedPrimitive, KinematicSweepConfig,
    SceneEvaluator, ScenePose, SweepCoverage, analyze_pose_contacts, analyze_scene_contacts,
    audit::{AuditConfig, analyze_kinematic_sweep, audit_scene, audit_scene_at_pose},
    evaluate_joint_pose,
    preview::{PreviewConfig, PreviewMode, PreviewView, render_pose_preview, render_scene_preview},
    visible_mesh_placements,
};

#[test]
fn rest_only_sweeps_warn_when_no_articulated_joints_are_available() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let leaf = scene.add_child_node(root, Node::new()).unwrap();
    for kind in [
        None,
        Some(KinematicJointKind::Fixed),
        Some(KinematicJointKind::Continuous),
    ] {
        scene[leaf].joint = kind.map(|kind| KinematicJoint::new("axis", kind, [1.0, 0.0, 0.0]));
        let report =
            analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), None).unwrap();
        assert!(report.passed);
        if kind == Some(KinematicJointKind::Continuous) {
            assert!(report.pose_evaluations > 1);
            assert!(report.no_joints_warning().is_none());
        } else {
            assert_eq!(report.pose_evaluations, 1);
            let finding = report.no_joints_warning().unwrap();
            assert_eq!(finding.severity, baozi_eval::audit::AuditSeverity::Warning);
            assert_eq!(finding.code, "kinematic_sweep.no_joints");
            assert!(finding.hint.unwrap().contains("--kinematic-sweep"));
        }
    }
}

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
fn contacts_fall_back_to_visuals_without_a_nonempty_proxy_placement() {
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

    let report = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    assert!(!report.incomplete);
    assert_eq!(report.body_count, 2);
    assert_eq!(report.bodies[0].instance, Some(visual));
    assert_eq!(report.status_counts.intersecting, 1);
}

#[test]
fn hidden_collision_attachments_follow_link_and_ancestor_visibility() {
    use baozi_core::GeometryRoleFilter;

    for (metadata, nested) in [
        (
            Some((
                "urdf.geometry.kind",
                MetadataValue::String("collision".into()),
            )),
            false,
        ),
        (Some(("mjcf.geom.group", MetadataValue::Int(3))), false),
        (
            Some((
                "urdf.geometry.kind",
                MetadataValue::String("collision".into()),
            )),
            true,
        ),
        (None, false),
    ] {
        let mut scene = Scene::new();
        let ancestor = scene.add_root_node(named_node("assembly"));
        let mut link = named_node("housing");
        link.rigid_body = Some(rigid_body());
        let link = scene.add_child_node(ancestor, link).unwrap();
        attach_box(&mut scene, link, [4.0; 3], [5.0; 3], CollisionRole::Visual);
        let mut attachment = named_node("collision attachment");
        attachment.visible = false;
        if let Some((key, value)) = metadata {
            attachment.metadata.insert(key.into(), value);
        }
        let attachment = scene.add_child_node(link, attachment).unwrap();
        let placement = if nested {
            let mut group = Node::new();
            group.visible = false;
            scene.add_child_node(attachment, group).unwrap()
        } else {
            attachment
        };
        let proxy = attach_box(
            &mut scene,
            placement,
            [0.0; 3],
            [1.0; 3],
            CollisionRole::Collision,
        );
        let obstacle = scene.add_root_node(named_node("obstacle"));
        let obstacle_proxy = attach_box(
            &mut scene,
            obstacle,
            [0.5; 3],
            [1.5; 3],
            CollisionRole::VisualAndCollision,
        );
        for filter in [None, Some(GeometryRoleFilter::CollisionOnly)] {
            let config = ContactAuditConfig::default().with_role_filter(filter);
            for hidden in [None, Some(link), Some(ancestor)] {
                scene[link].visible = hidden != Some(link);
                scene[ancestor].visible = hidden != Some(ancestor);
                let pose = ScenePose::from_rest(&scene).unwrap();
                let rest = analyze_scene_contacts(&scene, &config, None)
                    .unwrap()
                    .report;
                let sampled = analyze_pose_contacts(&scene, &pose, &config, None)
                    .unwrap()
                    .report;
                for report in [rest, sampled] {
                    assert!(!report.incomplete);
                    let bodies: Vec<_> = report
                        .bodies
                        .iter()
                        .map(|body| body.instance.unwrap())
                        .collect();
                    if hidden.is_none() {
                        assert_eq!(bodies, [proxy, obstacle_proxy]);
                        assert_eq!(report.status_counts.intersecting, 1);
                    } else {
                        assert_eq!(bodies, [obstacle_proxy]);
                        assert_eq!(report.status_counts.intersecting, 0);
                    }
                }
            }
        }
    }
}

#[test]
fn a_hidden_link_with_visual_and_collision_geometry_remains_hidden() {
    use baozi_core::GeometryRoleFilter;

    let mut scene = Scene::new();
    let root = scene.add_root_node(named_node("assembly"));
    let mut link = named_node("hidden link");
    link.visible = false;
    let link = scene.add_child_node(root, link).unwrap();
    attach_box(&mut scene, link, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    attach_box(
        &mut scene,
        link,
        [0.0; 3],
        [1.0; 3],
        CollisionRole::Collision,
    );
    for filter in [None, Some(GeometryRoleFilter::CollisionOnly)] {
        let config = ContactAuditConfig::default().with_role_filter(filter);
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        assert_eq!(report.body_count, 0);
        assert!(!report.incomplete);
    }
}

#[test]
fn sweep_respects_visual_only_attachments_on_imported_fixed_links() {
    for (key, value) in [
        ("urdf.geometry.kind", MetadataValue::String("visual".into())),
        ("mjcf.geom.group", MetadataValue::Int(0)),
    ] {
        let mut scene = Scene::new();
        let root = scene.add_root_node(named_node("root"));
        attach_box(
            &mut scene,
            root,
            [-3.0; 3],
            [-2.0; 3],
            CollisionRole::Collision,
        );
        let mut fixed = named_node("armor link");
        fixed.joint = Some(KinematicJoint::new(
            "armor mount",
            KinematicJointKind::Fixed,
            [0.0; 3],
        ));
        let fixed = scene.add_child_node(root, fixed).unwrap();
        let mut attachment = named_node("armor visual");
        attachment.metadata.insert(key.into(), value);
        let attachment = scene.add_child_node(fixed, attachment).unwrap();
        attach_box(
            &mut scene,
            attachment,
            [1.5, 0.0, 0.0],
            [2.5, 1.0, 1.0],
            CollisionRole::Visual,
        );

        let mut moving = named_node("slider");
        let mut joint =
            KinematicJoint::new("slide", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
        joint.limits = Some(JointLimits::new(0.0, 1.0));
        moving.joint = Some(joint);
        let moving = scene.add_child_node(root, moving).unwrap();
        attach_box(
            &mut scene,
            moving,
            [0.0; 3],
            [1.0; 3],
            CollisionRole::Collision,
        );

        let report =
            analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), None).unwrap();
        assert!(report.pose_evaluations > 1);
        assert!(report.passed, "{key}: {report:?}");
        assert!(report.collisions.is_empty());
    }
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

        let config = KinematicSweepConfig::default().with_samples_per_joint(3);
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
    let mut config = KinematicSweepConfig::default();
    config.samples_per_joint = 3;
    config.check_pairs = false;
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
fn sweep_checks_static_pairs_only_at_rest_and_retains_moving_pairs() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    let bracket = scene.add_root_node(named_node("bracket"));
    let guard = scene.add_root_node(named_node("guard"));
    for (node, min, max) in [
        (base, [0.0; 3], [1.0; 3]),
        (bracket, [0.5; 3], [1.5; 3]),
        (guard, [4.0; 3], [5.0; 3]),
    ] {
        attach_box(&mut scene, node, min, max, CollisionRole::Visual);
    }
    scene.collision_filter_pairs.push([base, guard]);

    let axis = [1.0, 0.0, 0.0];
    let mut slider = joint_node("slider", KinematicJointKind::Prismatic, axis);
    slider.joint.as_mut().unwrap().limits = Some(JointLimits::new(-2.0, 0.0));
    let slider = scene.add_child_node(base, slider).unwrap();
    let pad = scene.add_child_node(slider, named_node("pad")).unwrap();
    attach_box(
        &mut scene,
        pad,
        [2.25, 0.2, 0.2],
        [2.75, 0.7, 0.7],
        CollisionRole::Visual,
    );
    let mut follower = joint_node("follower", KinematicJointKind::Prismatic, axis);
    follower.joint.as_mut().unwrap().mimic = Some(JointMimic {
        joint: "slider".into(),
        multiplier: -1.0,
        offset: 0.0,
    });
    let follower = scene.add_child_node(base, follower).unwrap();
    let mount = scene
        .add_child_node(
            follower,
            joint_node("mount", KinematicJointKind::Fixed, axis),
        )
        .unwrap();
    attach_box(
        &mut scene,
        mount,
        [-1.6, 0.3, 0.3],
        [-1.1, 0.8, 0.8],
        CollisionRole::Visual,
    );

    let mut config = KinematicSweepConfig::default().with_samples_per_joint(2);
    // This admits the five moving candidates at the first sample. A duplicate
    // base/bracket test would consume one slot and leave a moving pair unexamined.
    config.contacts.max_candidate_pairs = 5;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed && !report.incomplete, "{report:?}");
    assert_eq!(report.pose_evaluations, 3);
    assert_eq!(report.filtered_pairs, 3);
    let hits: Vec<_> = report
        .collisions
        .iter()
        .map(|hit| (hit.pose_label.as_str(), hit.node_a, hit.node_b))
        .collect();
    let sample = "follower=2.0000,slider=-2.0000";
    assert_eq!(
        hits,
        [
            ("rest", base, bracket),
            (sample, base, slider),
            (sample, base, mount),
            (sample, bracket, slider),
            (sample, bracket, mount),
            (sample, slider, mount),
        ]
    );
    assert!(report.intersection_message.unwrap().contains("at rest"));

    config.contacts.max_candidate_pairs = 4;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    let reason = report.incomplete_reason.unwrap();
    assert!(reason.contains(sample), "{reason}");
    assert!(reason.contains("max_candidate_pairs"), "{reason}");
    assert!(reason.contains("1 unexamined pairs"), "{reason}");

    config.contacts.max_candidate_pairs = 5;
    config.contacts.max_triangle_checks = 0;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    let reason = report.incomplete_reason.unwrap();
    assert!(reason.contains("at rest"), "{reason}");
    assert!(reason.contains("max_triangle_checks"), "{reason}");
    assert!(reason.contains("0 triangle checks"), "{reason}");
}

#[test]
fn sweep_checks_rigid_link_pairs_only_at_rest_and_keeps_mimic_collisions() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    let panel = scene.add_root_node(joint_node("panel", KinematicJointKind::Fixed, [0.0; 3]));
    let mut torso = joint_node("torso", KinematicJointKind::Prismatic, [0.0, 0.0, 1.0]);
    torso.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.125, 0.25));
    let torso = scene.add_child_node(base, torso).unwrap();
    // A child can appear before its parent in the node arena.
    scene.roots.retain(|&root| root != panel);
    scene[panel].parent = Some(torso);
    scene[torso].children.push(panel);

    let mut brace = named_node("brace");
    brace.rigid_body = Some(rigid_body());
    let brace = scene.add_child_node(torso, brace).unwrap();
    let mut follower = joint_node("follower", KinematicJointKind::Prismatic, [0.0, 1.0, 0.0]);
    follower.joint.as_mut().unwrap().mimic = Some(JointMimic {
        joint: "torso".into(),
        multiplier: 1.0,
        offset: 0.0,
    });
    let follower = scene.add_child_node(torso, follower).unwrap();
    for (node, min, max) in [
        (panel, [0.0; 3], [1.0; 3]),
        (brace, [0.5; 3], [1.5; 3]),
        (follower, [-0.5, 0.125, 0.25], [0.25, 0.5, 0.75]),
    ] {
        attach_box(&mut scene, node, min, max, CollisionRole::Visual);
    }
    let config = KinematicSweepConfig::default().with_samples_per_joint(2);
    let all_poses = [
        "rest",
        "follower=0.1250,torso=0.1250",
        "follower=0.2500,torso=0.2500",
    ];
    for filters in [vec![], vec![[panel, brace]]] {
        let filtered = !filters.is_empty();
        scene.collision_filter_pairs = filters;
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(!report.passed && !report.incomplete, "{report:?}");
        assert_eq!(report.pose_evaluations, all_poses.len());
        assert_eq!(report.filtered_pairs, if filtered { 3 } else { 0 });
        let poses = |pair| {
            report
                .collisions
                .iter()
                .filter(|hit| [hit.node_a, hit.node_b] == pair || [hit.node_b, hit.node_a] == pair)
                .map(|hit| hit.pose_label.as_str())
                .collect::<Vec<_>>()
        };
        let rigid_pair_poses: &[_] = if filtered { &[] } else { &["rest"] };
        assert_eq!(poses([panel, brace]), rigid_pair_poses);
        assert_eq!(poses([panel, follower]), all_poses);
        assert_eq!(
            report.collisions.len(),
            rigid_pair_poses.len() + all_poses.len()
        );
    }
}

#[test]
fn sweep_keeps_skinned_geometry_on_a_static_node() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    let shell = scene.add_root_node(named_node("shell"));
    attach_box(&mut scene, base, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    let instance = attach_box(
        &mut scene,
        shell,
        [2.5, 0.25, 0.25],
        [3.5, 0.75, 0.75],
        CollisionRole::Visual,
    );
    let mut slider = joint_node("slider", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    slider.joint.as_mut().unwrap().limits = Some(JointLimits::new(-2.0, 0.0));
    let slider = scene.add_child_node(base, slider).unwrap();
    let mesh = scene[instance].mesh;
    scene[instance].skin = Some(scene.add_skin(Skin::new(vec![slider], vec![Mat4::IDENTITY])));
    scene[mesh].primitives[0].influences = Some(InfluenceRows::new(
        (0..=8).collect(),
        vec![0; 8],
        vec![1.0; 8],
    ));
    let config = KinematicSweepConfig::default().with_samples_per_joint(2);
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed && !report.incomplete, "{report:?}");
    let [hit] = report.collisions.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!((hit.node_a, hit.node_b), (base, shell));
    assert_eq!(hit.pose_label, "slider=-2.0000");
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
    let mut config = KinematicSweepConfig::default();
    config.samples_per_joint = 3;
    config.check_pairs = false;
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
    let mut config = KinematicSweepConfig::default().with_samples_per_joint(3);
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
}

#[test]
fn three_axis_sweep_honors_the_pose_budget_instead_of_the_pair_cap() {
    let (mut scene, base, _) = arm();
    scene
        .add_child_node(
            base,
            joint_node("spin", KinematicJointKind::Continuous, [0.0, 0.0, 1.0]),
        )
        .unwrap();
    let mut config = KinematicSweepConfig::default();
    config.max_joint_pairs = 1;
    config.max_pose_evaluations = 9;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 0);
    assert_eq!(
        report.incomplete_reason.as_deref(),
        Some("planned pose count (10) exceeds max_pose_evaluations (9)")
    );
    config.max_pose_evaluations = 13;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.incomplete && report.passed);
    assert_eq!(report.pose_evaluations, 13);
}

#[test]
fn hybrid_sweep_audits_authored_rest_before_clamping_to_joint_ranges() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("base"));
    attach_box(&mut scene, base, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    for name in ["first", "second", "third"] {
        let mut slider = joint_node(name, KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
        slider.joint.as_mut().unwrap().limits = Some(JointLimits::new(2.0, 3.0));
        let slider = scene.add_child_node(base, slider).unwrap();
        if name == "first" {
            attach_box(
                &mut scene,
                slider,
                [0.5; 3],
                [1.5; 3],
                CollisionRole::Visual,
            );
        }
    }
    let mut config = KinematicSweepConfig::default();
    config.max_pose_evaluations = 10;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert_eq!(report.pose_evaluations, 10);
    assert!(!report.passed && !report.incomplete, "{report:?}");
    let [hit] = report.collisions.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(hit.pose_label, "rest");
    assert!(hit.joint_values.is_empty());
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
    attach_box(
        &mut scene,
        base,
        [0.25, -0.25, -0.25],
        [0.75, 0.25, 0.25],
        CollisionRole::Visual,
    );
    let name = "j".repeat(32 * 1024);
    let mut spinner = joint_node(&name, KinematicJointKind::Continuous, [1.0, 0.0, 0.0]);
    spinner.name = Some("spinner".into());
    let spinner = scene.add_child_node(base, spinner).unwrap();
    // The moving part intersects even as it rotates, so sampled records use the long name.
    attach_box(
        &mut scene,
        spinner,
        [-0.5; 3],
        [0.5; 3],
        CollisionRole::Visual,
    );
    let mut config = KinematicSweepConfig::default().with_samples_per_joint(3);
    config.contacts.max_memory_bytes = 144 * 1024;

    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(report.incomplete);
    assert!(!report.passed);
    assert_eq!(report.pose_evaluations, 3, "{:?}", report.incomplete_reason);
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
    let mut config = KinematicSweepConfig::default();
    config.max_pose_evaluations = 1;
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
    let reason = report.incomplete_reason.unwrap();
    assert!(
        reason.contains("contact audit incomplete at rest"),
        "{reason}"
    );
    assert!(reason.contains("max_bodies"), "{reason}");

    config.contacts.max_bodies = 4096;
    config.contacts.max_memory_bytes = 4096;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    let reason = report.incomplete_reason.unwrap();
    assert!(
        reason.contains("contact audit incomplete at rest"),
        "{reason}"
    );
    assert!(reason.contains("max_memory_bytes"), "{reason}");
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
    let mut config = KinematicSweepConfig::default();
    config.samples_per_joint = 2;
    config.check_pairs = false;
    config.exempt_direct_joint_neighbors = true;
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
    let mut config = KinematicSweepConfig::default();
    config.samples_per_joint = 2;
    config.check_pairs = false;
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert_eq!(report.max_step_m, Some(0.005));

    for invalid in [1, 257] {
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

fn rigid_body() -> RigidBodyPhysics {
    RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    )
}

#[test]
fn intra_link_overlap_finds_mass_solids_and_ignores_flush_parts_and_proxies() {
    let mut scene = Scene::new();
    let mut housing = named_node("Housing");
    housing.rigid_body = Some(rigid_body());
    let housing = scene.add_root_node(housing);
    let wall = scene.add_child_node(housing, named_node("Wall")).unwrap();
    let insert = scene.add_child_node(housing, named_node("Insert")).unwrap();
    attach_box(&mut scene, wall, [0.0; 3], [1.0; 3], CollisionRole::Visual);
    attach_box(
        &mut scene,
        insert,
        [1.0, 0.0, 0.0],
        [2.0, 1.0, 1.0],
        CollisionRole::VisualAndCollision,
    );
    attach_box(
        &mut scene,
        housing,
        [0.2; 3],
        [0.8; 3],
        CollisionRole::Collision,
    );
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    let findings = |scene: &Scene| {
        audit_scene(scene, &config, None, None)
            .unwrap()
            .findings
            .into_iter()
            .filter(|finding| finding.code == "physics.overlapping_mass_solids")
            .collect::<Vec<_>>()
    };
    assert!(findings(&scene).is_empty());

    scene[insert].transform = translation([-0.2, 0.0, 0.0]);
    let overlap = findings(&scene);
    assert_eq!(overlap.len(), 1, "{overlap:?}");
    for label in ["Housing", "Wall", "Insert"] {
        assert!(overlap[0].message.contains(label), "{overlap:?}");
    }
}

#[test]
fn intra_link_mass_overlap_skips_static_links() {
    let mut scene = Scene::new();
    let [_, moving] = [
        ("Base", RigidBodyKind::Static, [0.0; 3]),
        ("Moving", RigidBodyKind::Dynamic, [10.0, 0.0, 0.0]),
    ]
    .map(|(name, kind, offset)| {
        let mut node = named_node(name);
        let mut body = rigid_body();
        body.kind = kind;
        node.rigid_body = Some(body);
        node.transform = translation(offset);
        let link = scene.add_root_node(node);
        attach_box(&mut scene, link, [0.0; 3], [2.0; 3], CollisionRole::Visual);
        attach_box(&mut scene, link, [1.0; 3], [3.0; 3], CollisionRole::Visual);
        link
    });
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    let mass_findings = |scene: &Scene, config: &AuditConfig| {
        audit_scene(scene, config, None, None)
            .unwrap()
            .findings
            .into_iter()
            .filter(|finding| {
                matches!(
                    finding.code,
                    "physics.overlapping_mass_solids" | "physics.mass_overlap_incomplete"
                )
            })
            .collect::<Vec<_>>()
    };
    let findings = mass_findings(&scene, &config);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, "physics.overlapping_mass_solids");
    assert!(findings[0].message.contains("Moving"));

    scene[moving].rigid_body = None;
    config.contacts.max_triangle_checks = 1;
    assert!(mass_findings(&scene, &config).is_empty());
}

#[test]
fn intra_link_overlap_names_shared_node_meshes_and_locates_witnesses_in_world_meters() {
    let mut scene = Scene::new();
    scene.space.unit_scale_to_meters = Some(0.01);
    let mut base = named_node("Base");
    base.rigid_body = Some(rigid_body());
    base.transform = translation([100.0, -50.0, 25.0]);
    let base = scene.add_root_node(base);
    let a = attach_box(&mut scene, base, [0.0; 3], [2.0; 3], CollisionRole::Visual);
    let b = attach_box(&mut scene, base, [1.0; 3], [3.0; 3], CollisionRole::Visual);
    for (instance, name) in [(a, "Foot"), (b, "Support")] {
        let mesh = scene[instance].mesh;
        scene[mesh].name = Some(name.into());
    }
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    let report = audit_scene(&scene, &config, None, None).unwrap();
    let message = &report
        .findings
        .iter()
        .find(|finding| finding.code == "physics.overlapping_mass_solids")
        .unwrap()
        .message;
    assert!(
        message.contains("Foot (mesh 0, instance 0, placement 0)"),
        "{message}"
    );
    assert!(
        message.contains("Support (mesh 1, instance 1, placement 0)"),
        "{message}"
    );
    let witnesses: Vec<_> = message.split("near world (").skip(1).collect();
    assert_eq!(witnesses.len(), 2, "{message}");
    for witness in witnesses {
        let (coords, _) = witness.split_once(") m").unwrap();
        let point: Vec<_> = coords
            .split(", ")
            .map(|value| value.parse::<f64>().unwrap())
            .collect();
        assert_eq!(point.len(), 3);
        assert!((1.01..=1.02).contains(&point[0]), "{message}");
        assert!((-0.49..=-0.48).contains(&point[1]), "{message}");
        assert!((0.26..=0.27).contains(&point[2]), "{message}");
    }
}

#[test]
fn mimic_fingers_share_one_sweep_axis_and_explicit_filters_exempt_the_pair() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named_node("gripper"));
    let axis = [1.0, 0.0, 0.0];
    let mut right = joint_node("right", KinematicJointKind::Prismatic, axis);
    right.transform = translation([1.0, 0.0, 0.0]);
    right.rigid_body = Some(rigid_body());
    right.joint.as_mut().unwrap().mimic = Some(JointMimic {
        joint: "left".into(),
        multiplier: -1.0,
        offset: 0.03125,
    });
    let right = scene.add_child_node(base, right).unwrap();
    let mut marker = joint_node("marker", KinematicJointKind::Prismatic, axis);
    marker.joint.as_mut().unwrap().mimic = Some(JointMimic {
        joint: "right".into(),
        multiplier: 0.5,
        offset: 0.125,
    });
    let marker = scene.add_child_node(base, marker).unwrap();
    let mut left = joint_node("left", KinematicJointKind::Prismatic, axis);
    left.transform = translation([-1.0, 0.0, 0.0]);
    left.rigid_body = Some(rigid_body());
    left.joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 1.0));
    let left = scene.add_child_node(base, left).unwrap();
    let pads = [left, right].map(|finger| {
        let pad = scene.add_child_node(finger, named_node("pad")).unwrap();
        attach_box(
            &mut scene,
            pad,
            [-0.1; 3],
            [0.1; 3],
            CollisionRole::VisualAndCollision,
        );
        pad
    });
    let pose = evaluate_joint_pose(
        &scene,
        &BTreeMap::from([("left", 0.75), ("right", 123.0)]),
        None,
    )
    .unwrap();
    for (id, x) in [(left, -0.25), (right, 0.28125), (marker, -0.234375)] {
        assert_point(
            pose.worlds()[id].transform_point3_f64([0.0; 3]),
            [x, 0.0, 0.0],
        );
    }
    let config = KinematicSweepConfig::default();
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert_eq!(report.movable_joints, ["left"]);
    assert_eq!(report.pose_evaluations, 10);
    assert!(!report.incomplete && !report.passed);
    for hit in &report.collisions {
        assert_eq!(
            hit.joint_values["right"],
            0.03125 - hit.joint_values["left"]
        );
        assert_eq!(
            hit.joint_values["marker"],
            0.5 * hit.joint_values["right"] + 0.125
        );
    }

    let closed = evaluate_joint_pose(&scene, &BTreeMap::from([("left", 1.0)]), None).unwrap();
    let contacts = analyze_pose_contacts(&scene, &closed, &config.contacts, None).unwrap();
    assert_eq!(contacts.report.status_counts.intersecting, 1);
    for pair in [[right, left], [left, right], [left, pads[1]]] {
        scene.collision_filter_pairs = vec![pair];
        let contacts = analyze_pose_contacts(&scene, &closed, &config.contacts, None).unwrap();
        assert_eq!(contacts.report.status_counts.intersecting, 0);
        assert_eq!(contacts.report.filtered_pairs, 1);
        assert!(contacts.report.pairs[0].exempted_filter);
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(report.passed && !report.incomplete && report.collisions.is_empty());
        assert_eq!(report.filtered_pairs, 10);
        let baked = SceneEvaluator::new().bake_pose(&scene, &closed).unwrap();
        assert_eq!(baked.collision_filter_pairs, [pair]);
        let contacts = analyze_scene_contacts(&baked, &config.contacts, None).unwrap();
        assert_eq!(contacts.report.filtered_pairs, 1);
        assert_eq!(contacts.report.status_counts.intersecting, 0);
    }
}

#[test]
fn six_axis_halton_sweep_is_deterministic_and_catches_a_multi_axis_collision() {
    let mut scene = Scene::new();
    let mut base = named_node("base");
    base.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let base = scene.add_root_node(base);
    let joint_names = ["j1", "j2", "j3", "j4", "j5", "j6"];
    let limits = JointLimits::new(-0.8, 0.9);
    let mut end = base;
    for (index, name) in joint_names.into_iter().enumerate() {
        let mut axis = [0.0; 3];
        axis[index % 3] = 1.0;
        let mut link = joint_node(name, KinematicJointKind::Revolute, axis);
        link.transform = translation([0.4, 0.03, 0.1]);
        link.rigid_body = Some(rigid_body());
        link.joint.as_mut().unwrap().limits = Some(limits);
        end = scene.add_child_node(end, link).unwrap();
    }
    let tip = [0.31, 0.02, 0.06];
    attach_box(
        &mut scene,
        end,
        tip.map(|v| v - 0.02),
        tip.map(|v| v + 0.02),
        CollisionRole::Visual,
    );
    let expected = BTreeMap::from_iter(
        joint_names.into_iter().zip(
            [2.0, 3.0, 5.0, 7.0, 11.0, 13.0]
                .map(|base| (limits.upper - limits.lower).mul_add(1.0 / base, limits.lower)),
        ),
    );
    let pose = evaluate_joint_pose(&scene, &expected, None).unwrap();
    let center = pose.worlds()[end].transform_point3_f64(tip);
    attach_box(
        &mut scene,
        base,
        center.map(|v| v - 0.012),
        center.map(|v| v + 0.012),
        CollisionRole::Visual,
    );

    let extrema = analyze_kinematic_sweep(
        &scene,
        &{
            let mut config = KinematicSweepConfig::default();
            config.max_pose_evaluations = 19;
            config
        },
        None,
    )
    .unwrap();
    assert!(extrema.passed && !extrema.incomplete);
    let config = KinematicSweepConfig::default();
    let started = Instant::now();
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    let elapsed = started.elapsed();
    eprintln!(
        "six-axis sweep evaluated {} poses in {elapsed:?}",
        report.pose_evaluations
    );
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
    assert!(!report.passed && !report.incomplete, "{report:?}");
    assert_eq!(report.pose_evaluations, 256);
    assert_eq!(report.movable_joints, joint_names);
    assert_eq!(
        report.collisions[0].joint_values,
        expected
            .into_iter()
            .map(|(name, q)| (name.into(), q))
            .collect()
    );
    assert_eq!(
        report,
        analyze_kinematic_sweep(&scene, &config, None).unwrap()
    );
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
    let config = KinematicSweepConfig::default().with_samples_per_joint(4);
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
