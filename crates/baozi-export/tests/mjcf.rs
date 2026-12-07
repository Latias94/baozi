use std::f64::consts::FRAC_1_SQRT_2;

use baozi_core::{
    AuthoredTransform, JointLimits, KinematicJoint, KinematicJointKind, Node, Quat, RigidBodyKind,
    RigidBodyPhysics, Scene, SceneSpace, Vec3,
};
use baozi_export::{ExportErrorKind, Exporter};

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
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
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
            assert_eq!(attr(asset, "file"), format!("{name}.stl"));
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
    assert_eq!(attr(body(text(&assets), "arm_"), "name"), "arm_");
    assert_eq!(attr(body(text(&assets), "ARM__2"), "name"), "ARM__2");
    assert_eq!(attr(joint(text(&assets), "joint_"), "type"), "hinge");
    assert_eq!(attr(joint(text(&assets), "joint__2"), "type"), "hinge");
    common::assert_unique_sidecars(&assets);
    common::assert_long_sidecar_names("mjcf", "file");
}

#[test]
fn cancellation_discards_the_unpublished_bundle() {
    common::assert_cancellation("robot.mjcf");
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
    let mut moving = common::named_node("moving");
    moving.joint = Some(KinematicJoint::new(
        "hinge",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let moving = scene.add_child_node(root, moving).unwrap();
    let exporter = Exporter::default();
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
