use std::f64::consts::FRAC_PI_2;

use baozi_core::{
    AuthoredTransform, KinematicJoint, KinematicJointKind, LogicalMesh, MetadataValue, Node, Scene,
    SceneSpace, Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, Exporter};

#[path = "common/robotics.rs"]
mod common;
use common::{assert_close, attr, find, robot, text, values};

#[test]
fn exports_a_single_root_link_by_extension() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_root_node(Node::new());

    let (bytes, report) = Exporter::default()
        .export_to_bytes("part.URDF", &scene)
        .unwrap();
    assert_eq!(report.format.id, "urdf");
    assert!(std::str::from_utf8(&bytes).unwrap().contains("<link "));
}

#[test]
fn unpainted_proxy_inherits_surface_properties_in_urdf_extensions() {
    let mut scene = robot(1.0);
    let limits = scene.nodes[1]
        .joint
        .as_mut()
        .unwrap()
        .limits
        .as_mut()
        .unwrap();
    limits.effort = Some(100.0);
    limits.velocity = Some(10.0);
    for (name, value) in [("effort", 100.0), ("velocity", 10.0)] {
        scene.nodes[4].metadata.insert(
            format!("urdf.joint.limit.{name}"),
            MetadataValue::Float(value),
        );
    }
    let proxy = scene.nodes[1].mesh_instances[2];
    let mesh = scene[proxy].mesh;
    let material = scene[mesh].primitives[0].material.take().unwrap();
    scene[material].physics.as_mut().unwrap().restitution = Some(0.5);
    let (assets, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("robot.urdf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let xml = text(&assets);
    let arm = link(xml, "arm");
    assert!(arm.contains("<drake:mu_static value=\"0.9\"/>"));
    assert!(arm.contains("<drake:mu_dynamic value=\"0.7\"/>"));
    let gazebo = xml
        .split_once("<gazebo reference=\"arm\">")
        .unwrap()
        .1
        .split_once("</gazebo>")
        .unwrap()
        .0;
    assert!(gazebo.contains("<restitution_coefficient>0.5</restitution_coefficient>"));
    assert!(gazebo.contains("<mu>0.7</mu><mu2>0.7</mu2>"));
}

fn link<'a>(xml: &'a str, name: &str) -> &'a str {
    xml.split_once(&format!("<link name=\"{name}\">"))
        .unwrap()
        .1
        .split_once("</link>")
        .unwrap()
        .0
}

#[test]
fn explicit_proxy_keeps_rigid_descendants_visual_only_until_a_link_boundary() {
    for attachment in [false, true] {
        let scene = common::rigid_visual_descendants(attachment);
        let (assets, _) = Exporter::default()
            .export_to_memory("robot.urdf", &scene)
            .unwrap();
        let xml = text(&assets);
        for name in ["armor", "cap"] {
            let visual = link(xml, name);
            assert_eq!(visual.matches("<visual").count(), 1, "{visual}");
            assert!(!visual.contains("<collision"), "{visual}");
            assert!(
                !assets
                    .sidecars
                    .iter()
                    .any(|(key, _)| { key.contains(&format!("_{name}_collision")) })
            );
        }
        for name in ["base", "neighbor", "mount"] {
            assert_eq!(link(xml, name).matches("<collision").count(), 1);
        }
    }
}

fn joint<'a>(xml: &'a str, name: &str) -> &'a str {
    let start = xml.find(&format!("<joint name=\"{name}\"")).unwrap();
    xml[start..].split_once("</joint>").unwrap().0
}

#[test]
fn exports_articulated_links_and_meter_space_sidecars() {
    for units in [1.0, 0.25] {
        let scene = robot(units);
        let exporter = Exporter::default();
        let (assets, report) = exporter.export_to_memory("robot.urdf", &scene).unwrap();
        let xml = text(&assets);
        assert!(
            xml.contains("<robot name=\"Arm &amp; &lt;fixture&gt; &quot;x&quot; &apos;y&apos;\">")
        );
        assert_eq!(xml.matches("<link ").count(), 6);
        assert_eq!(xml.matches("<joint ").count(), 5);
        assert!(xml.ends_with("</robot>\n"));
        assert_eq!(report.format.id, "urdf");
        assert_eq!(report.diagnostics.len(), 2, "{:?}", report.diagnostics);
        assert!(report.diagnostics.iter().all(|diagnostic| {
            diagnostic.code == "urdf.joint_actuator_limits"
                && ["shoulder", "spin"]
                    .iter()
                    .any(|name| diagnostic.message.contains(name))
        }));
        assert_eq!(
            report.written_sidecars,
            assets
                .sidecars
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        );
        common::assert_sidecars(&assets, units, "filename");
        assert_eq!(
            assets,
            exporter.export_to_memory("robot.urdf", &scene).unwrap().0
        );

        let arm = link(xml, "arm");
        assert_eq!(arm.matches("<visual ").count(), 2);
        assert_eq!(arm.matches("<collision ").count(), 1);
        assert!(arm.contains("<color rgba=\"1 0.25 0 0.5\"/>"));
        assert!(arm.contains("<color rgba=\"0 0.5 0.75 1\"/>"));
        assert_close(
            values(find(arm, "<origin "), "xyz"),
            [0.25 * units, -0.75 * units, 0.5 * units],
        );
        assert_eq!(attr(find(arm, "<origin "), "rpy"), "0 0 0");
        assert_eq!(attr(find(arm, "<mass "), "value"), "2.5");
        let inertia = find(arm, "<inertia ");
        for (name, expected) in [
            ("ixx", 4.0),
            ("iyy", 6.0),
            ("izz", 5.0),
            ("ixy", 0.5),
            ("ixz", 0.25),
            ("iyz", -0.75),
        ] {
            assert_close(values(inertia, name), [expected * units * units]);
        }

        let shoulder = joint(xml, "shoulder");
        assert_eq!(attr(shoulder, "type"), "revolute");
        assert_eq!(attr(find(shoulder, "<parent "), "link"), "base");
        assert_eq!(attr(find(shoulder, "<child "), "link"), "arm");
        assert_close(
            values(find(shoulder, "<origin "), "xyz"),
            [units, -3.0 * units, 2.0 * units],
        );
        assert_close(
            values(find(shoulder, "<origin "), "rpy"),
            [0.0, 0.0, FRAC_PI_2],
        );
        assert_close(values(find(shoulder, "<axis "), "xyz"), [0.0, -0.8, 0.6]);
        assert!(
            shoulder.contains(
                "<limit lower=\"-0.5\" upper=\"1.25\" effort=\"100.0\" velocity=\"10.0\"/>"
            )
        );
        assert!(shoulder.contains("<dynamics damping=\"0.125\" friction=\"0.25\"/>"));

        let slide = joint(xml, "extension");
        assert_eq!(attr(slide, "type"), "prismatic");
        assert_eq!(attr(find(slide, "<parent "), "link"), "arm");
        assert_eq!(attr(find(slide, "<child "), "link"), "slider");
        assert_close(
            values(find(slide, "<origin "), "xyz"),
            [-2.0 * units, -4.0 * units, units],
        );
        assert_close(
            values(find(slide, "<origin "), "rpy"),
            [0.0, -FRAC_PI_2, 0.0],
        );
        assert_close(values(find(slide, "<axis "), "xyz"), [1.0, 0.0, 0.0]);
        let limits = find(slide, "<limit ");
        assert_close(values(limits, "lower"), [-2.0 * units]);
        assert_close(values(limits, "upper"), [4.0 * units]);
        assert_close(values(limits, "effort"), [20.0]);
        assert_close(values(limits, "velocity"), [8.0 * units]);

        let spin = joint(xml, "spin");
        assert_eq!(attr(spin, "type"), "continuous");
        assert!(spin.contains("<limit effort=\"100.0\" velocity=\"10.0\"/>"));
        assert_close(values(find(spin, "<axis "), "xyz"), [0.0, -1.0, 0.0]);
        for (name, parent, child) in [
            ("mount", "slider", "tool"),
            ("sensor_joint", "base", "sensor"),
        ] {
            let fixed = joint(xml, name);
            assert_eq!(attr(fixed, "type"), "fixed");
            assert_eq!(attr(find(fixed, "<parent "), "link"), parent);
            assert_eq!(attr(find(fixed, "<child "), "link"), child);
            assert!(!fixed.contains("<axis "));
        }
    }
}

#[test]
fn reflects_rotational_axes_and_triangle_winding() {
    let mut scene = robot(1.0);
    scene.space = SceneSpace::UNITY;
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.urdf", &scene)
        .unwrap();
    let xml = text(&assets);
    let shoulder = joint(xml, "shoulder");
    assert_close(values(find(shoulder, "<axis "), "xyz"), [0.0, 0.8, -0.6]);
    assert_close(
        values(find(shoulder, "<origin "), "rpy"),
        [0.0, 0.0, -FRAC_PI_2],
    );
    assert_close(
        values(find(joint(xml, "extension"), "<axis "), "xyz"),
        [-1.0, 0.0, 0.0],
    );
    common::assert_reflected_geometry(&assets);
}

#[test]
fn rejects_missing_space_invalid_link_transforms_and_malformed_trees() {
    common::assert_invalid_inputs("robot.urdf");
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let exporter = Exporter::default();
    for roots in [0, 2] {
        for _ in scene.roots.len()..roots {
            scene.add_root_node(Node::new());
        }
        let error = exporter.export_to_bytes("robot.urdf", &scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("exactly one root link"))
        );
    }
}

#[test]
fn names_and_sidecar_references_are_unique_and_portable() {
    let scene = common::duplicate_names();
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.urdf", &scene)
        .unwrap();
    let xml = text(&assets);
    let root = "base &amp; / &lt;fixture&gt;";
    link(xml, root);
    for (name, child) in [("joint/ &amp; &quot;轴&quot;", "arm?"), ("joint?", "ARM*")] {
        let geometry = link(xml, child);
        assert_eq!(attr(find(geometry, "<visual "), "name"), child);
        assert_eq!(attr(find(geometry, "<collision "), "name"), child);
        let joint = joint(xml, name);
        assert_eq!(attr(joint, "type"), "continuous");
        assert_eq!(attr(find(joint, "<parent "), "link"), root);
        assert_eq!(attr(find(joint, "<child "), "link"), child);
    }
    common::assert_unique_sidecars(&assets);
    common::assert_long_sidecar_names("urdf", "filename");
}

#[test]
fn geometry_names_follow_prefixed_links_sharing_a_mesh() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(common::named_node("base"));
    let mut mesh = LogicalMesh::new(vec![common::tetrahedron(0.01)]);
    mesh.name = Some("bolt_ne_shcs_bolt".into());
    let mesh = scene.add_mesh(mesh);
    let names = [
        ("bolt_ne_shcs_bolt", "bolt_ne_shcs_bolt"),
        ("bolt_nw_shcs_bolt", "bolt_nw_shcs_bolt"),
        ("bolt_ne_shcs_bolt_2", "bolt_ne_shcs_bolt_2"),
        ("bolt_sw & \"washer\"", "bolt_sw &amp; &quot;washer&quot;"),
    ];
    for (index, (name, _)) in names.into_iter().enumerate() {
        let node = scene
            .add_child_node(root, common::named_node(name))
            .unwrap();
        scene.add_mesh_instance(node, mesh).unwrap();
        if index == 0 {
            scene.add_mesh_instance(node, mesh).unwrap();
        }
    }
    let (assets, _) = Exporter::default()
        .export_to_memory("robot.urdf", &scene)
        .unwrap();
    let xml = text(&assets);
    for role in ["visual", "collision"] {
        let tag = format!("<{role} ");
        for (index, (_, name)) in names.into_iter().enumerate() {
            let names = link(xml, name)
                .lines()
                .filter(|line| line.trim_start().starts_with(&tag))
                .map(|line| attr(line, "name"))
                .collect::<Vec<_>>();
            if index == 0 {
                assert_eq!(names, [name, "bolt_ne_shcs_bolt_3"], "{role}");
            } else {
                assert_eq!(names, [name], "{role}");
            }
        }
    }
}

#[test]
fn cancellation_discards_the_unpublished_bundle() {
    common::assert_cancellation("robot.urdf");
}

#[test]
fn requires_winding_only_for_stl_sidecars() {
    common::assert_explicit_sidecar_winding("robot.urdf");
}

#[test]
fn reports_animation_on_exported_links_and_geometry() {
    common::assert_animation_loss("robot.urdf");
}

#[test]
fn reports_omitted_authored_joint_reference() {
    common::assert_mjcf_joint_reference("robot.urdf");
}

#[test]
fn reports_unsupported_urdf_joint_declarations_before_fixing_links() {
    for (name, kind) in [
        ("floating_joint", "floating"),
        ("planar_joint", "planar"),
        ("follower_joint", "revolute"),
    ] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let root = scene.add_root_node(common::named_node("base"));
        let mut child = common::named_node("moving_link");
        child.metadata.extend([
            ("urdf.joint.name".into(), MetadataValue::String(name.into())),
            ("urdf.joint.type".into(), MetadataValue::String(kind.into())),
        ]);
        if name == "follower_joint" {
            child.metadata.insert(
                "urdf.joint.mimic".into(),
                MetadataValue::Map(
                    [("joint".into(), MetadataValue::String("driver".into()))].into(),
                ),
            );
        }
        scene.add_child_node(root, child).unwrap();
        let error = Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("robot.urdf", &scene)
            .unwrap_err();
        assert_eq!(error.code(), "robotics.unsupported_joint");
        let message = error.to_string();
        assert!(
            message.contains(name) && message.contains("moving_link"),
            "{message}"
        );
        if name == "follower_joint" {
            assert!(message.contains("driver"), "{message}");
        }

        let (bytes, report) = Exporter::default()
            .export_to_bytes("robot.urdf", &scene)
            .unwrap();
        assert_eq!(report.diagnostics[0].code, "robotics.unsupported_joint");
        let xml = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(attr(joint(xml, name), "type"), "fixed");
    }
}

#[test]
fn emits_continuous_actuator_limits_without_motion_bounds() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let base = scene.add_root_node(common::named_node("base"));
    let mut rotor = common::named_node("rotor");
    rotor.joint = Some(KinematicJoint::new(
        "spin",
        KinematicJointKind::Continuous,
        [0.0, 0.0, 1.0],
    ));
    for (key, value) in [("lower", -2.0), ("upper", 2.0), ("effort", 12.500000000001)] {
        rotor.metadata.insert(
            format!("urdf.joint.limit.{key}"),
            MetadataValue::Float(value),
        );
    }
    let rotor = scene.add_child_node(base, rotor).unwrap();
    let exporter = Exporter::default();
    for (velocity, expected) in [(Some(0.0), "0"), (None, "10.0")] {
        if let Some(velocity) = velocity {
            scene[rotor].metadata.insert(
                "urdf.joint.limit.velocity".into(),
                MetadataValue::Float(velocity),
            );
        } else {
            scene[rotor].metadata.remove("urdf.joint.limit.velocity");
        }
        let (bytes, report) = exporter.export_to_bytes("robot.urdf", &scene).unwrap();
        let spin = joint(std::str::from_utf8(&bytes).unwrap(), "spin");
        assert_eq!(attr(spin, "type"), "continuous");
        let limits = find(spin, "<limit ");
        assert_eq!(
            attr(limits, "effort").parse::<f64>().unwrap(),
            12.500000000001
        );
        assert_eq!(attr(limits, "velocity"), expected);
        assert!(!limits.contains("lower=") && !limits.contains("upper="));
        if velocity.is_some() {
            assert!(report.diagnostics.is_empty());
        } else {
            assert_eq!(report.diagnostics[0].code, "urdf.joint_actuator_limits");
            let error = Exporter::default()
                .with_mode(ExportMode::Strict)
                .export_to_bytes("robot.urdf", &scene)
                .unwrap_err();
            assert_eq!(error.code(), "urdf.joint_actuator_limits");
        }
    }
}

#[test]
fn reports_root_pose_and_missing_bounds_according_to_loss_policy() {
    let mut scene = robot(1.0);
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Default::default(),
        scale: Vec3::ONE,
    };
    scene.nodes[1].joint.as_mut().unwrap().limits = None;
    let (assets, report) = Exporter::default()
        .export_to_memory("robot.urdf", &scene)
        .unwrap();
    assert!(
        joint(text(&assets), "shoulder")
            .contains("<limit lower=\"0\" upper=\"0\" effort=\"100.0\" velocity=\"10.0\"/>")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "urdf.root_pose")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "urdf.joint_limits")
    );
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("robot.urdf", &scene)
        .unwrap_err();
    assert_eq!(error.code(), "urdf.root_pose");
    scene.nodes[0].transform = AuthoredTransform::IDENTITY;
    assert_eq!(
        Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_memory("robot.urdf", &scene)
            .unwrap_err()
            .code(),
        "urdf.joint_limits"
    );
}
