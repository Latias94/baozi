use std::f64::consts::FRAC_1_SQRT_2;

use baozi_core::{
    AuthoredTransform, CollisionRole, JointActuator, JointActuatorMode, JointLimits, JointMimic,
    KinematicJoint, KinematicJointKind, LogicalMesh, MetadataValue, Node, NodeId, Primitive, Quat,
    RigidBodyKind, RigidBodyPhysics, Scene, SceneSpace, TopologyKind, ValidationError, Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, Exporter};

#[path = "common/robotics.rs"]
mod common;
use common::{assert_close, attr, find, robot, text, values};

#[test]
fn exports_multiple_world_bodies_by_extension() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_root_node(Node::new());
    scene.add_root_node(Node::new());

    let (bytes, report) = Exporter::default()
        .export_to_bytes("part.MJCF", &scene)
        .unwrap();
    assert_eq!(report.format.id, "mjcf");
    assert_eq!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .matches("<body ")
            .count(),
        2
    );
}

#[test]
fn explicit_proxy_keeps_rigid_descendants_massless_until_a_link_boundary() {
    for attachment in [false, true] {
        let scene = common::rigid_visual_descendants(attachment);
        let (assets, _) = Exporter::default()
            .export_to_memory("robot.mjcf", &scene)
            .unwrap();
        let xml = text(&assets);
        for name in ["armor", "cap"] {
            let mesh = format!("<geom type=\"mesh\" mesh=\"robot_{name}_visual\"");
            let visual = find(xml, &mesh);
            assert!(visual.contains("group=\"0\" contype=\"0\" conaffinity=\"0\""));
            assert!(visual.contains("mass=\"0\"") && !visual.contains("density="));
            assert!(!xml.contains(&format!("robot_{name}_collision")));
        }
        for name in ["base", "neighbor", "mount"] {
            let mesh = format!("<geom type=\"mesh\" mesh=\"robot_{name}_collision\"");
            let collider = find(xml, &mesh);
            assert!(collider.contains("group=\"3\" contype=\"1\" conaffinity=\"1\""));
            if name != "base" {
                assert!(collider.contains("density=\"1200\""));
            }
        }
    }
}

#[test]
fn concave_collision_fallback_is_a_loss_and_convex_proxies_avoid_it() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let mut link = common::named_node("channel");
    link.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let link = scene.add_root_node(link);
    let mut channel = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
            [0.5, 0.5, 0.5],
        ]
        .into(),
    );
    channel.indices = Some(vec![
        0, 2, 1, 0, 3, 2, 4, 5, 8, 5, 6, 8, 6, 7, 8, 7, 4, 8, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5,
        2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7,
    ]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![channel]));
    scene.add_mesh_instance(link, mesh).unwrap();
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let (_, report) = Exporter::default()
        .export_to_memory("channel.mjcf", &scene)
        .unwrap();
    assert!(report.has_losses());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "mjcf.concave_fallback");
    assert!(
        report.diagnostics[0].message.contains("channel")
            && report.diagnostics[0].message.contains("convex hull")
    );
    assert_eq!(
        strict
            .export_to_memory("channel.mjcf", &scene)
            .unwrap_err()
            .code(),
        "mjcf.concave_fallback"
    );

    let proxy = scene.add_mesh(LogicalMesh::new(vec![
        common::tetrahedron(0.1),
        common::tetrahedron(0.2),
    ]));
    let proxy = scene.add_mesh_instance(link, proxy).unwrap();
    scene[proxy].collision_role = CollisionRole::Collision;
    let (_, report) = strict.export_to_memory("channel.mjcf", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
}

#[test]
fn unpainted_proxy_inherits_friction_and_restitution() {
    let mut scene = robot(1.0);
    let proxy = scene.nodes[1].mesh_instances[2];
    let mesh = scene[proxy].mesh;
    let material = scene[mesh].primitives[0].material.take().unwrap();
    scene[material].physics.as_mut().unwrap().restitution = Some(0.5);
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    let geom = find(
        text(&assets),
        "<geom type=\"mesh\" mesh=\"robot_arm_collision\"",
    );
    assert_eq!(attr(geom, "friction"), "0.7 0.005 0.0001");
    let [time_constant, damping_ratio] = values(geom, "solref");
    assert_eq!(time_constant, 0.02);
    assert!(damping_ratio > 0.0 && damping_ratio < 1.0);
}

fn body<'a>(xml: &'a str, name: &str) -> &'a str {
    find(xml, &format!("<body name=\"{name}\""))
}

fn joint<'a>(xml: &'a str, name: &str) -> &'a str {
    find(xml, &format!("<joint name=\"{name}\""))
}

#[test]
fn exports_articulated_bodies_and_meter_space_sidecars() {
    for units in [1.0, 0.25] {
        let mut scene = robot(units);
        scene.nodes[1].joint.as_mut().unwrap().stiffness = Some(2.0);
        let exporter = Exporter::default();
        let (assets, report) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
        let xml = text(&assets);
        assert!(
            xml.contains(
                "<mujoco model=\"Arm &amp; &lt;fixture&gt; &quot;x&quot; &apos;y&apos;\">"
            )
        );
        assert!(xml.contains("<compiler angle=\"radian\" autolimits=\"true\"/>"));
        assert_eq!(xml.matches("<mesh ").count(), 7);
        assert_eq!(xml.matches("<material ").count(), 2);
        assert_eq!(xml.matches("<geom ").count(), 7);
        assert_eq!(xml.matches("<joint ").count(), 3);
        assert!(xml.ends_with("</worldbody>\n</mujoco>\n"));
        assert_eq!(report.format.id, "mjcf");
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "mjcf.joint_actuator_limits");
        assert!(report.diagnostics[0].message.contains("extension\""));
        assert_eq!(
            report.written_sidecars,
            assets
                .sidecars
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        );
        common::assert_sidecars(&assets, units, "file");
        assert_eq!(
            assets,
            exporter.export_to_memory("robot.mjcf", &scene).unwrap().0
        );

        let mut stack = Vec::new();
        let mut hierarchy = Vec::new();
        for line in xml.lines().map(str::trim) {
            if line.starts_with("<body ") {
                let name = attr(line, "name");
                hierarchy.push((name, stack.last().copied()));
                stack.push(name);
            } else if line == "</body>" {
                stack.pop().unwrap();
            }
        }
        assert!(stack.is_empty());
        assert_eq!(
            hierarchy,
            [
                ("base", None),
                ("arm", Some("base")),
                ("slider", Some("arm")),
                ("tool", Some("slider")),
                ("rotor", Some("arm")),
                ("sensor", Some("base"))
            ]
        );

        let arm = body(xml, "arm");
        assert_close(values(arm, "pos"), [units, -3.0 * units, 2.0 * units]);
        assert_close(
            values(arm, "quat"),
            [FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2],
        );
        let inertial = find(&xml[xml.find(arm).unwrap()..], "<inertial ");
        assert_eq!(attr(inertial, "mass"), "2.5");
        assert_close(
            values(inertial, "pos"),
            [0.25 * units, -0.75 * units, 0.5 * units],
        );
        assert_close(
            values(inertial, "fullinertia"),
            [4.0, 6.0, 5.0, 0.5, 0.25, -0.75].map(|value| value * units * units),
        );

        let shoulder = joint(xml, "shoulder");
        assert_eq!(attr(shoulder, "type"), "hinge");
        assert_eq!(attr(shoulder, "limited"), "true");
        assert_close(values(shoulder, "axis"), [0.0, -0.8, 0.6]);
        assert_close(values(shoulder, "range"), [-0.5, 1.25]);
        assert_eq!(attr(shoulder, "damping"), "0.125");
        assert_eq!(attr(shoulder, "frictionloss"), "0.25");
        assert_eq!(attr(shoulder, "stiffness"), "2");

        let slider = body(xml, "slider");
        assert_close(values(slider, "pos"), [-2.0 * units, -4.0 * units, units]);
        assert_close(
            values(slider, "quat"),
            [FRAC_1_SQRT_2, 0.0, -FRAC_1_SQRT_2, 0.0],
        );
        let extension = joint(xml, "extension");
        assert_eq!(attr(extension, "type"), "slide");
        assert_eq!(attr(extension, "limited"), "true");
        assert_close(values(extension, "axis"), [1.0, 0.0, 0.0]);
        assert_close(values(extension, "range"), [-2.0 * units, 4.0 * units]);

        let spin = joint(xml, "spin");
        assert_eq!(attr(spin, "type"), "hinge");
        assert_eq!(attr(spin, "limited"), "false");
        assert!(!spin.contains("range="));
        assert_close(values(spin, "axis"), [0.0, -1.0, 0.0]);
        assert!(!xml.contains("name=\"mount\""));
        assert!(!xml.contains("name=\"sensor_joint\""));

        let expected_roles = [
            ("robot_base_visual", "0"),
            ("robot_base_collision", "3"),
            ("robot_arm_visual_1", "0"),
            ("robot_arm_visual_2", "0"),
            ("robot_arm_collision", "3"),
            ("robot_slider_visual", "0"),
            ("robot_slider_collision", "3"),
        ];
        for (name, group) in expected_roles {
            let asset = find(xml, &format!("<mesh name=\"{name}\""));
            assert_eq!(attr(asset, "file"), format!("mjcf_{name}.stl"));
            let geom = find(xml, &format!("<geom type=\"mesh\" mesh=\"{name}\""));
            assert_eq!(attr(geom, "group"), group);
            let contact = if group == "0" { "0" } else { "1" };
            assert_eq!(attr(geom, "contype"), contact);
            assert_eq!(attr(geom, "conaffinity"), contact);
            if group == "0" {
                assert_eq!(attr(geom, "mass"), "0");
            }
        }
        let visual = find(xml, "<geom type=\"mesh\" mesh=\"robot_arm_visual_1\"");
        let material = find(
            xml,
            &format!("<material name=\"{}\"", attr(visual, "material")),
        );
        assert_eq!(attr(material, "rgba"), "1 0.25 0 0.5");
        let proxy = find(xml, "<geom type=\"mesh\" mesh=\"robot_arm_collision\"");
        assert_eq!(attr(proxy, "friction"), "0.7 0.005 0.0001");
        assert_eq!(attr(proxy, "density"), "1200");
    }
}

#[test]
fn preserves_root_pose_and_reflects_axial_joint_directions() {
    let mut scene = robot(1.0);
    scene.space = SceneSpace::UNITY;
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_xyzw(0.0, 0.0, 1.0, 1.0),
        scale: Vec3::ONE,
    };
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    let xml = text(&assets);
    let base = body(xml, "base");
    assert_close(values(base, "pos"), [-1.0, -3.0, 2.0]);
    assert_close(
        values(base, "quat"),
        [FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2, 0.0],
    );
    assert_close(values(joint(xml, "shoulder"), "axis"), [0.0, 0.8, -0.6]);
    assert_close(values(joint(xml, "extension"), "axis"), [-1.0, 0.0, 0.0]);
    common::assert_reflected_geometry(&assets);
}

#[test]
fn rejects_missing_space_invalid_link_transforms_and_malformed_trees() {
    common::assert_invalid_inputs("robot.mjcf");
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    assert!(
        matches!(Exporter::default().export_to_bytes("robot.mjcf", &scene).unwrap_err().kind(), ExportErrorKind::InvalidData(message) if message.contains("at least one root body"))
    );
}

#[test]
fn names_and_sidecar_references_are_unique_and_portable() {
    let scene = common::duplicate_names();
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    let xml = text(&assets);
    body(xml, "base &amp; / &lt;fixture&gt;");
    body(xml, "arm?");
    body(xml, "ARM*");
    assert_eq!(
        attr(joint(xml, "joint/ &amp; &quot;轴&quot;"), "type"),
        "hinge"
    );
    assert_eq!(attr(joint(xml, "joint?"), "type"), "hinge");
    let name = "mesh &amp; &quot;fixture&quot; / 轴";
    let mesh = find(xml, &format!("<mesh name=\"{name}\""));
    assert_eq!(attr(mesh, "file"), "mjcf_robot_arm__visual.stl");
    assert_eq!(xml.matches(&format!(" mesh=\"{name}\"")).count(), 1);
    for geom in xml
        .lines()
        .filter(|line| line.trim_start().starts_with("<geom "))
    {
        let reference = attr(geom, "mesh");
        assert_eq!(
            xml.matches(&format!("<mesh name=\"{reference}\"")).count(),
            1
        );
    }
    common::assert_unique_sidecars(&assets);
    common::assert_long_sidecar_names("mjcf", "file");
}

#[test]
fn cancellation_discards_the_unpublished_bundle() {
    common::assert_cancellation("robot.mjcf");
}

#[test]
fn requires_winding_only_for_stl_sidecars() {
    common::assert_explicit_sidecar_winding("robot.mjcf");
}

#[test]
fn reports_animation_on_exported_links_and_geometry() {
    common::assert_animation_loss("robot.mjcf");
}

#[test]
fn reports_unsupported_mjcf_joints_including_on_the_root_body() {
    for (is_root, joints) in [
        (true, &[("floating_base", "free")][..]),
        (false, &[("spherical_wrist", "ball")][..]),
        (false, &[("arm_hinge", "hinge"), ("arm_slide", "slide")][..]),
    ] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let mut body = common::named_node("declaring_body");
        let items = joints.iter().map(|&(name, kind)| {
            MetadataValue::Map(
                [
                    ("name".into(), MetadataValue::String(name.into())),
                    ("type".into(), MetadataValue::String(kind.into())),
                ]
                .into(),
            )
        });
        body.metadata.insert(
            "mjcf.joint.items".into(),
            MetadataValue::Array(items.collect()),
        );
        if is_root {
            scene.add_root_node(body);
        } else {
            let root = scene.add_root_node(common::named_node("base"));
            scene.add_child_node(root, body).unwrap();
        }
        let error = Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("robot.mjcf", &scene)
            .unwrap_err();
        assert_eq!(error.code(), "robotics.unsupported_joint");
        let message = error.to_string();
        assert!(message.contains("declaring_body"), "{message}");
        for &(name, kind) in joints {
            assert!(
                message.contains(name) && message.contains(kind),
                "{message}"
            );
        }

        let (bytes, report) = Exporter::default()
            .export_to_bytes("robot.mjcf", &scene)
            .unwrap();
        assert_eq!(report.diagnostics[0].code, "robotics.unsupported_joint");
        let xml = std::str::from_utf8(&bytes).unwrap();
        assert!(!xml.contains("<joint ") && !xml.contains("<freejoint"));
    }
}

fn moving_body(kind: KinematicJointKind) -> (Scene, NodeId) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(common::named_node("base"));
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let mut moving = common::named_node("moving_body");
    moving.joint = Some(KinematicJoint::new("drive", kind, [1.0, 0.0, 0.0]));
    moving.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    ));
    let node = scene.add_child_node(root, moving).unwrap();
    (scene, node)
}

#[test]
fn rejects_fullinertia_with_impossible_principal_moments() {
    let (mut scene, moving) = moving_body(KinematicJointKind::Continuous);
    let exporter = Exporter::default();
    for tensor in [
        [1.0, 1.0, 3.0, 0.0, 0.0, 0.0],
        [
            5.0 / 3.0,
            5.0 / 3.0,
            5.0 / 3.0,
            2.0 / 3.0,
            2.0 / 3.0,
            2.0 / 3.0,
        ],
        [1.500_004, 1.500_004, 1.0, 0.500_004, 0.0, 0.0],
    ] {
        scene[moving].rigid_body.as_mut().unwrap().inertia_tensor = tensor;
        let error = exporter.export_to_bytes("robot.mjcf", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::InvalidData(message) if message.contains("moving_body")
                && message.contains("principal moments")
        ));
    }

    let tensor = [1.500_001, 1.500_001, 1.0, 0.500_001, 0.0, 0.0];
    scene[moving].rigid_body.as_mut().unwrap().inertia_tensor = tensor;
    let (bytes, _) = exporter.export_to_bytes("robot.mjcf", &scene).unwrap();
    let inertial = find(std::str::from_utf8(&bytes).unwrap(), "<inertial ");
    assert_close(values(inertial, "fullinertia"), tensor);
}

#[test]
fn reports_unrepresented_actuator_effort_and_velocity() {
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    for (key, effort, velocity) in [("effort", Some(0.0), None), ("velocity", None, Some(3.25))] {
        let (mut bounded, drive) = moving_body(KinematicJointKind::Revolute);
        let mut limits = JointLimits::new(-1.0, 1.0);
        limits.effort = effort;
        limits.velocity = velocity;
        bounded[drive].joint.as_mut().unwrap().limits = Some(limits);

        let (mut continuous, drive) = moving_body(KinematicJointKind::Continuous);
        continuous[drive].metadata.insert(
            format!("urdf.joint.limit.{key}"),
            MetadataValue::Float(effort.or(velocity).unwrap()),
        );

        for scene in [bounded, continuous] {
            let error = strict.export_to_bytes("robot.mjcf", &scene).unwrap_err();
            assert_eq!(error.code(), "mjcf.joint_actuator_limits");
            let message = error.to_string();
            assert!(
                message.contains("drive") && message.contains(key),
                "{error}"
            );
            assert_eq!(message.contains("effort"), key == "effort");
            assert_eq!(message.contains("velocity"), key == "velocity");
        }
    }
}

#[test]
fn reports_only_the_limit_not_emitted_by_the_actuator() {
    let (mut scene, drive) = moving_body(KinematicJointKind::Revolute);
    let joint = scene[drive].joint.as_mut().unwrap();
    let mut limits = JointLimits::new(-1.0, 1.0);
    limits.effort = Some(10.0);
    limits.velocity = Some(0.0);
    joint.limits = Some(limits);
    joint.actuator = Some(JointActuator::new(JointActuatorMode::Velocity));

    let (assets, report) = Exporter::default()
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    let actuator = find(text(&assets), "<velocity ");
    assert_eq!(values(actuator, "forcerange"), [-10.0, 10.0]);
    assert!(!actuator.contains("ctrlrange"));
    assert_eq!(report.diagnostics.len(), 1);
    let loss = &report.diagnostics[0];
    assert_eq!(loss.code, "mjcf.joint_actuator_limits");
    assert!(loss.message.contains("velocity") && !loss.message.contains("effort"));
}

#[test]
fn keeps_legacy_mjcf_joint_references() {
    common::assert_mjcf_joint_reference("robot.mjcf");
}

#[test]
fn negative_gear_scales_position_gains_and_joint_effort_and_zero_gear_is_rejected() {
    let (mut scene, drive) = moving_body(KinematicJointKind::Revolute);
    let joint = scene[drive].joint.as_mut().unwrap();
    joint.limits = Some(JointLimits::new(-0.5, 1.2));
    let mut actuator = JointActuator::new(JointActuatorMode::Position);
    actuator.gear = Some(-10.0);
    actuator.kp = Some(250.0);
    actuator.kd = Some(50.0);
    actuator.effort = Some(40.0);
    joint.actuator = Some(actuator);

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let (assets, report) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
    assert!(report.is_lossless());
    let position = find(text(&assets), "<position ");
    assert_eq!(attr(position, "gear"), "-10");
    assert_eq!(attr(position, "ctrlrange"), "-12 5");
    assert_eq!(attr(position, "kp"), "2.5");
    assert_eq!(attr(position, "kv"), "0.5");
    assert_eq!(attr(position, "forcerange"), "-4 4");

    actuator.gear = Some(0.0);
    scene[drive].joint.as_mut().unwrap().actuator = Some(actuator);
    for mode in [ExportMode::Lenient, ExportMode::Strict] {
        assert!(matches!(
            Exporter::default().with_mode(mode).export_to_memory("robot.mjcf", &scene).unwrap_err().kind(),
            ExportErrorKind::Validation(ValidationError::InvalidJoint(id)) if *id == drive
        ));
    }
}

#[test]
fn negative_gearing_uses_absolute_position_controls_and_rest_relative_mimic() {
    let (mut scene, drive) = moving_body(KinematicJointKind::Prismatic);
    scene.space.unit_scale_to_meters = Some(0.25);
    let leader = scene[drive].joint.as_mut().unwrap();
    leader.qpos0 = Some(0.75);
    leader.limits = Some(JointLimits::new(-2.0, 4.0));
    let mut actuator = JointActuator::new(JointActuatorMode::Position);
    actuator.kp = Some(50.0);
    actuator.kd = Some(5.0);
    actuator.gear = Some(-2.0);
    actuator.effort = Some(8.0);
    leader.actuator = Some(actuator);

    let mut follower = common::named_node("follower_body");
    follower.rigid_body = scene[drive].rigid_body;
    let mut follower_joint =
        KinematicJoint::new("follower", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    follower_joint.qpos0 = Some(-0.25);
    follower_joint.mimic = Some(JointMimic {
        joint: "drive".into(),
        multiplier: -0.5,
        offset: 0.0625,
    });
    follower.joint = Some(follower_joint);
    scene.add_child_node(drive, follower).unwrap();

    let (assets, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    assert!(report.is_lossless());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "mjcf.mimic_rest_pose_mismatch");
    assert!(report.diagnostics[0].informational);
    let xml = text(&assets);
    assert_eq!(attr(joint(xml, "drive"), "ref"), "0.75");
    assert_eq!(values(joint(xml, "drive"), "range"), [0.25, 1.75]);
    assert_eq!(attr(joint(xml, "follower"), "ref"), "-0.25");
    let actuator = find(xml, "<position ");
    assert_eq!(attr(actuator, "kp"), "12.5");
    assert_eq!(attr(actuator, "kv"), "1.25");
    assert_eq!(attr(actuator, "gear"), "-2");
    assert_eq!(values(actuator, "forcerange"), [-4.0, 4.0]);
    assert_eq!(values(actuator, "ctrlrange"), [-3.5, -0.5]);
    let constraint = find(xml, "<joint joint1=\"follower\"");
    assert_eq!(
        values(constraint, "polycoef"),
        [-0.0625, -0.5, 0.0, 0.0, 0.0]
    );
}

#[test]
fn negative_gearing_keeps_velocity_and_motor_controls_ordered() {
    for (mode, element, control) in [
        (JointActuatorMode::Velocity, "<velocity ", [-6.0, 6.0]),
        (JointActuatorMode::Torque, "<motor ", [-4.0, 4.0]),
    ] {
        let (mut scene, drive) = moving_body(KinematicJointKind::Revolute);
        let joint = scene[drive].joint.as_mut().unwrap();
        let mut actuator = JointActuator::new(mode);
        actuator.gear = Some(-2.0);
        actuator.effort = Some(8.0);
        joint.actuator = Some(actuator);
        if mode == JointActuatorMode::Velocity {
            let mut limits = JointLimits::new(-1.0, 1.0);
            limits.velocity = Some(3.0);
            joint.limits = Some(limits);
        }

        let (assets, report) = Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_memory("robot.mjcf", &scene)
            .unwrap();
        let actuator = find(text(&assets), element);
        assert!(report.is_lossless());
        assert_eq!(values(actuator, "forcerange"), [-4.0, 4.0]);
        assert_eq!(values(actuator, "ctrlrange"), control);
    }
}

#[test]
fn mimic_follower_reports_omitted_actuation_and_retained_resistance() {
    let (mut scene, drive) = moving_body(KinematicJointKind::Revolute);
    let mut follower = common::named_node("follower_body");
    follower.rigid_body = scene[drive].rigid_body;
    let mut follower_joint =
        KinematicJoint::new("follower", KinematicJointKind::Revolute, [1.0, 0.0, 0.0]);
    follower_joint.mimic = Some(JointMimic {
        joint: "drive".into(),
        multiplier: 0.5,
        offset: 0.0,
    });
    follower_joint.actuator = Some(JointActuator::new(JointActuatorMode::Position));
    follower_joint.damping = Some(0.125);
    follower_joint.friction = Some(0.25);
    follower.joint = Some(follower_joint);
    let follower = scene.add_child_node(drive, follower).unwrap();

    let exporter = Exporter::default();
    let (assets, report) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 2);
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "mjcf.mimic_follower_actuator" && !diagnostic.informational
    }));
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "mjcf.mimic_follower_resistance" && diagnostic.informational
    }));
    let xml = text(&assets);
    assert!(!xml.contains("<actuator>"));
    assert_eq!(attr(joint(xml, "follower"), "damping"), "0.125");
    assert_eq!(attr(joint(xml, "follower"), "frictionloss"), "0.25");
    assert!(xml.contains("<joint joint1=\"follower\" joint2=\"drive\""));

    let strict = exporter.with_mode(ExportMode::Strict);
    assert_eq!(
        strict
            .export_to_memory("robot.mjcf", &scene)
            .unwrap_err()
            .code(),
        "mjcf.mimic_follower_actuator"
    );
    scene[follower].joint.as_mut().unwrap().actuator =
        Some(JointActuator::new(JointActuatorMode::Passive));
    let (_, report) = strict.export_to_memory("robot.mjcf", &scene).unwrap();
    assert!(report.is_lossless());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "mjcf.mimic_follower_resistance");
}

fn geom_node(name: &str, [contype, conaffinity]: [i64; 2]) -> Node {
    let mut node = common::named_node(name);
    node.metadata.extend([
        ("mjcf.geom.group".into(), MetadataValue::Int(0)),
        ("mjcf.geom.contype".into(), MetadataValue::Int(contype)),
        (
            "mjcf.geom.conaffinity".into(),
            MetadataValue::Int(conaffinity),
        ),
    ]);
    node
}

fn geom_masks(xml: &str) -> Vec<(&str, &str, &str)> {
    xml.lines()
        .filter(|line| line.trim_start().starts_with("<geom "))
        .map(|line| {
            (
                attr(line, "group"),
                attr(line, "contype"),
                attr(line, "conaffinity"),
            )
        })
        .collect()
}

#[test]
fn preserves_contact_masks_without_duplicating_active_geoms() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(common::named_node("base"));
    let visible = scene
        .add_child_node(root, geom_node("visible", [2, 4]))
        .unwrap();
    scene[visible].metadata.insert(
        "mjcf.geom.friction".into(),
        MetadataValue::Vec3([0.75, 0.125, 0.25]),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![common::tetrahedron(1.0)]));
    let first = scene.add_mesh_instance(visible, mesh).unwrap();
    scene[first].collision_role = CollisionRole::VisualAndCollision;
    let second = scene.add_mesh_instance(visible, mesh).unwrap();
    scene[second].collision_role = CollisionRole::VisualAndCollision;
    scene[second]
        .metadata
        .insert("mjcf.geom.contype".into(), MetadataValue::Int(8));
    let third = scene.add_mesh_instance(root, mesh).unwrap();
    scene[third].collision_role = CollisionRole::Collision;
    scene[third].metadata.extend([
        ("mjcf.geom.contype".into(), MetadataValue::Int(0)),
        ("mjcf.geom.conaffinity".into(), MetadataValue::Int(16)),
    ]);

    let (assets, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("robot.mjcf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        geom_masks(text(&assets)),
        [("0", "2", "4"), ("0", "8", "4"), ("3", "0", "16")]
    );
    assert_eq!(assets.sidecars.len(), 3);
    let geom = find(
        text(&assets),
        "<geom type=\"mesh\" mesh=\"robot_base_visual_1\"",
    );
    assert_eq!(attr(geom, "friction"), "0.75 0.125 0.25");
}

#[test]
fn excludes_explicitly_disabled_mjcf_geometry_from_collision_fallback() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(common::named_node("base"));
    let first = scene
        .add_child_node(root, geom_node("visual_only", [0, 0]))
        .unwrap();
    let second = scene
        .add_child_node(root, geom_node("dual_role", [0, 0]))
        .unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![common::tetrahedron(1.0)]));
    scene.add_mesh_instance(first, mesh).unwrap();
    let dual = scene.add_mesh_instance(second, mesh).unwrap();
    scene[dual].collision_role = CollisionRole::VisualAndCollision;
    let exporter = Exporter::default().with_mode(ExportMode::Strict);

    let (assets, _) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
    assert_eq!(geom_masks(text(&assets)), [("0", "0", "0"); 2]);
    assert_eq!(assets.sidecars.len(), 2);

    scene.add_mesh_instance(root, mesh).unwrap();
    let (assets, _) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
    assert_eq!(
        geom_masks(text(&assets)),
        [
            ("0", "0", "0"),
            ("0", "0", "0"),
            ("0", "0", "0"),
            ("3", "1", "1")
        ]
    );
    assert_eq!(assets.sidecars.len(), 4);
    assert_eq!(assets.sidecars[0].1, assets.sidecars[3].1);

    let mut hidden = Node::new();
    hidden.visible = false;
    let hidden = scene.add_child_node(first, hidden).unwrap();
    scene.add_mesh_instance(hidden, mesh).unwrap();
    let (assets, _) = exporter.export_to_memory("robot.mjcf", &scene).unwrap();
    let masks = geom_masks(text(&assets));
    assert_eq!(masks.len(), 5);
    assert_eq!(
        masks
            .iter()
            .filter(|&&mask| mask == ("3", "1", "1"))
            .count(),
        1
    );
}

#[test]
fn rejects_equal_limited_ranges() {
    for index in [1, 2] {
        let mut scene = robot(1.0);
        scene.nodes[index].joint.as_mut().unwrap().limits = Some(JointLimits::new(0.5, 0.5));
        let error = Exporter::default()
            .export_to_memory("robot.mjcf", &scene)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("strictly below"))
        );
    }
}

#[test]
fn moving_bodies_require_a_mass_source_in_their_welded_subtree() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(Node::new());
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let mut moving = common::named_node("moving");
    moving.joint = Some(KinematicJoint::new(
        "hinge",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let moving = scene.add_child_node(root, moving).unwrap();
    let exporter = Exporter::default();
    assert_eq!(
        exporter
            .export_to_bytes("robot.mjcf", &scene)
            .unwrap_err()
            .code(),
        "physics.joint_on_non_rigid_pivot"
    );
    scene[moving].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Kinematic,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let rejects_massless = |scene: &Scene| {
        let error = exporter.export_to_bytes("robot.mjcf", scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("moving body") && message.contains("mass properties"))
        );
    };
    rejects_massless(&scene);

    let mut child = common::named_node("payload");
    child.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    ));
    child.joint = Some(KinematicJoint::new(
        "independent",
        KinematicJointKind::Continuous,
        [0.0, 1.0, 0.0],
    ));
    let child = scene.add_child_node(moving, child).unwrap();
    rejects_massless(&scene);
    scene[child].joint = None;
    let (bytes, _) = exporter.export_to_bytes("robot.mjcf", &scene).unwrap();
    let xml = std::str::from_utf8(&bytes).unwrap();
    assert!(xml.contains("<joint name=\"hinge\""));
    assert!(xml.contains("<body name=\"payload\""));
    assert_eq!(xml.matches("<inertial ").count(), 1);
}
