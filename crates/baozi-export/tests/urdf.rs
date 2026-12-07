use std::f64::consts::FRAC_PI_2;

use baozi_core::{AuthoredTransform, Node, Scene, SceneSpace, Vec3};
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

fn link<'a>(xml: &'a str, name: &str) -> &'a str {
    xml.split_once(&format!("<link name=\"{name}\">"))
        .unwrap()
        .1
        .split_once("</link>")
        .unwrap()
        .0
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
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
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
        assert_eq!(arm.matches("<visual>").count(), 2);
        assert_eq!(arm.matches("<collision>").count(), 1);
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
        assert!(!spin.contains("<limit "));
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
    assert!(text(&assets).contains("<link name=\"arm_\">"));
    assert!(text(&assets).contains("<link name=\"ARM__2\">"));
    assert_eq!(attr(joint(text(&assets), "joint_"), "type"), "continuous");
    assert_eq!(attr(joint(text(&assets), "joint__2"), "type"), "continuous");
    common::assert_unique_sidecars(&assets);
    common::assert_long_sidecar_names("urdf", "filename");
}

#[test]
fn cancellation_discards_the_unpublished_bundle() {
    common::assert_cancellation("robot.urdf");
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
