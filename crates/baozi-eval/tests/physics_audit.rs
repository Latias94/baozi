#![forbid(unsafe_code)]

use baozi_core::{
    JointActuator, JointActuatorMode, JointMimic, KinematicJoint, KinematicJointKind, Node, NodeId,
    RigidBodyKind, RigidBodyPhysics, Scene, ValidationError,
};
use baozi_eval::audit::{AuditConfig, AuditFinding, AuditReport, AuditSeverity, audit_scene};

const UNIT_INERTIA: [f64; 6] = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0];

fn body_scene(kind: RigidBodyKind, mass: f64, inertia: [f64; 6]) -> Scene {
    let mut scene = Scene::new();
    let mut node = Node::new();
    node.name = Some("test link".into());
    node.rigid_body = Some(RigidBodyPhysics::new(kind, mass, [0.0; 3], inertia));
    scene.add_root_node(node);
    scene
}

fn mimic_scene(offset: f64) -> (Scene, NodeId, NodeId) {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let mut follower = Node::new();
    let mut joint = KinematicJoint::new("follower", KinematicJointKind::Revolute, [0.0, 0.0, 1.0]);
    joint.mimic = Some(JointMimic {
        joint: "leader".into(),
        multiplier: -2.0,
        offset,
    });
    follower.joint = Some(joint);
    let follower = scene.add_child_node(root, follower).unwrap();
    let mut leader = Node::new();
    leader.joint = Some(KinematicJoint::new(
        "leader",
        KinematicJointKind::Revolute,
        [0.0, 0.0, 1.0],
    ));
    let leader = scene.add_child_node(root, leader).unwrap();
    (scene, follower, leader)
}

fn audit(scene: &Scene) -> AuditReport {
    audit_scene(scene, &AuditConfig::default(), None, None).unwrap()
}

fn physics_findings(report: &AuditReport) -> Vec<&AuditFinding> {
    report
        .findings
        .iter()
        .filter(|finding| finding.code.starts_with("physics."))
        .collect()
}

#[test]
fn invalid_explicit_mass_and_principal_moments_are_reported_after_validation_failure() {
    for (mass, inertia, problem) in [
        (0.0, UNIT_INERTIA, "mass"),
        (-1.0, UNIT_INERTIA, "mass"),
        (f64::NAN, UNIT_INERTIA, "mass"),
        (f64::INFINITY, UNIT_INERTIA, "mass"),
        (1.0, [0.0; 6], "principal moments"),
        (1.0, [1.0, 1.0, 1.0, 1.0, 0.0, 0.0], "principal moments"),
        (1.0, [1.0, 1.0, 1.0, 1.25, 0.0, 0.0], "principal moments"),
        (
            1.0,
            [1.0, 1.0, 1.0, 0.0, f64::INFINITY, 0.0],
            "principal moments",
        ),
    ] {
        let scene = body_scene(RigidBodyKind::Dynamic, mass, inertia);
        assert!(matches!(
            scene.validate(),
            Err(ValidationError::InvalidRigidBody(NodeId(0)))
        ));
        let report = audit(&scene);
        assert!(
            report
                .findings
                .iter()
                .any(|finding| finding.code == "scene.invalid")
        );
        let physics = physics_findings(&report);
        assert_eq!(physics.len(), 1, "{:?}", report.findings);
        assert_eq!(physics[0].code, "physics.invalid_inertia");
        assert_eq!(physics[0].severity, AuditSeverity::Error);
        assert!(physics[0].message.contains("test link"));
        assert!(
            physics[0].message.contains(problem),
            "{}",
            physics[0].message
        );
    }
}

#[test]
fn inertia_triangle_inequality_uses_principal_moments_and_allows_usd_roundoff() {
    // The diagonals pass the triangle inequality. The largest principal moment is 2.125.
    let invalid = body_scene(
        RigidBodyKind::Dynamic,
        1.0,
        [1.5, 1.5, 0.5, 0.625, 0.0, 0.0],
    );
    invalid.validate().unwrap();
    let report = audit(&invalid);
    let physics = physics_findings(&report);
    assert_eq!(physics.len(), 1);
    assert_eq!(physics[0].code, "physics.invalid_inertia");
    assert_eq!(physics[0].severity, AuditSeverity::Error);
    assert!(physics[0].message.contains("triangle inequality"));

    for inertia in [
        [2.5, 2.5, 2.0, 0.5, 0.0, 0.0],
        [0.3 + 1e-11, 0.2, 0.1, 0.0, 0.0, 0.0],
    ] {
        let scene = body_scene(RigidBodyKind::Dynamic, 1.0, inertia);
        scene.validate().unwrap();
        assert!(physics_findings(&audit(&scene)).is_empty());
    }
}

#[test]
fn static_kinematic_site_and_massless_virtual_bodies_skip_inertia_lint() {
    for kind in [RigidBodyKind::Static, RigidBodyKind::Kinematic] {
        let scene = body_scene(kind, 1.0, [3.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        scene.validate().unwrap();
        assert!(physics_findings(&audit(&scene)).is_empty());
    }

    let mut scene = body_scene(RigidBodyKind::Dynamic, 0.0, [0.0; 6]);
    scene[NodeId(0)]
        .rigid_body
        .as_mut()
        .unwrap()
        .virtual_inertia = true;
    scene.validate().unwrap();
    assert!(physics_findings(&audit(&scene)).is_empty());

    let mut scene = body_scene(RigidBodyKind::Dynamic, 0.0, [0.0; 6]);
    scene[NodeId(0)].is_site = true;
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidSite(NodeId(0)))
    ));
    assert!(physics_findings(&audit(&scene)).is_empty());
}

#[test]
fn mimic_lints_report_frame_zero_coordinates_and_drive_even_in_a_rejected_scene() {
    let (mut scene, follower, leader) = mimic_scene(0.5);
    scene[leader].joint.as_mut().unwrap().qpos0 = Some(0.5);
    let follower_joint = scene[follower].joint.as_mut().unwrap();
    follower_joint.qpos0 = Some(0.25);
    follower_joint.actuator = Some(JointActuator::new(JointActuatorMode::Position));
    scene.validate().unwrap();

    let report = audit(&scene);
    let physics = physics_findings(&report);
    assert_eq!(physics.len(), 2);
    assert_eq!(physics[0].code, "physics.mimic_rest_pose_mismatch");
    assert_eq!(physics[0].severity, AuditSeverity::Warning);
    assert_eq!(physics[0].metric, Some(-0.75));
    for detail in ["follower", "leader", "frame 0", "qpos0", "0.5", "0.25"] {
        assert!(
            physics[0].message.contains(detail),
            "{}",
            physics[0].message
        );
    }
    assert_eq!(physics[1].code, "physics.mimic_follower_actuator");
    assert_eq!(physics[1].severity, AuditSeverity::Warning);
    assert_eq!(physics_findings(&audit(&scene)), physics);

    let root = scene.roots[0];
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        0.0,
        [0.0; 3],
        UNIT_INERTIA,
    ));
    let partial_report = audit(&scene);
    let partial_physics = physics_findings(&partial_report);
    assert_eq!(partial_physics.len(), 3);
    assert_eq!(partial_physics[0].code, "physics.invalid_inertia");
    assert_eq!(&partial_physics[1..], physics.as_slice());
}

#[test]
fn aligned_passive_followers_are_clean_until_positive_stiffness_is_authored() {
    let (mut scene, follower, leader) = mimic_scene(1.25);
    let leader = scene[leader].joint.as_mut().unwrap();
    leader.qpos0 = Some(0.5);
    leader.actuator = Some(JointActuator::new(JointActuatorMode::Torque));
    let joint = scene[follower].joint.as_mut().unwrap();
    joint.qpos0 = Some(0.25);
    joint.damping = Some(1.0);
    joint.stiffness = Some(0.0);
    joint.actuator = Some(JointActuator::new(JointActuatorMode::Passive));
    scene.validate().unwrap();
    assert!(physics_findings(&audit(&scene)).is_empty());

    scene[follower].joint.as_mut().unwrap().stiffness = Some(0.1);
    let report = audit(&scene);
    let physics = physics_findings(&report);
    assert_eq!(physics.len(), 1);
    assert_eq!(physics[0].code, "physics.mimic_follower_actuator");
    assert_eq!(physics[0].severity, AuditSeverity::Warning);
}

#[test]
fn mimic_rest_mismatch_requires_an_existing_leader_and_more_than_the_threshold() {
    let (scene, _, _) = mimic_scene(-1e-6);
    scene.validate().unwrap();
    assert!(physics_findings(&audit(&scene)).is_empty());

    let (mut scene, _, leader) = mimic_scene(0.5);
    scene[leader].joint = None;
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidJointMimic(_, _))
    ));
    assert!(physics_findings(&audit(&scene)).is_empty());
}
