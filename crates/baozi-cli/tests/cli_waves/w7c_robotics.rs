use std::{fs, process::Command};

use baozi::scene::{
    JointLimits, JointMimic, KinematicJoint, KinematicJointKind, Node, RigidBodyKind,
    RigidBodyPhysics,
};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Scene, SceneSpace};

#[test]
fn build_can_select_mjcf_for_a_generic_xml_output() {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("robot.bzi"),
        "bzi 1\nbody = box(10mm, 10mm, 10mm)\nnode { name: base, source: body }\n",
    )
    .unwrap();
    let build = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(temp.path())
            .args(["build", "robot.bzi", "robot.xml"])
            .args(options)
            .output()
            .unwrap()
    };
    let ambiguous = build(&[]);
    assert!(!ambiguous.status.success());
    let hint = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(
        hint.contains("--format mjcf") && hint.contains(".mjcf"),
        "{hint}"
    );
    let explicit = build(&["--format", "mjcf"]);
    assert!(
        explicit.status.success(),
        "{}",
        String::from_utf8_lossy(&explicit.stderr)
    );
    let xml = fs::read_to_string(temp.path().join("robot.xml")).unwrap();
    assert!(
        xml.contains("<mujoco") && xml.contains("</mujoco>"),
        "{xml}"
    );
}

#[test]
fn urdf_and_mjcf_round_trip_couplings_and_positive_virtual_inertia() {
    let mut scene = Scene::new();
    scene.space = SceneSpace {
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::BLENDER
    };
    let mut base = Node::new();
    base.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let root = scene.add_root_node(base);
    let add = |scene: &mut Scene, parent, name, kind, mimic| {
        let mut node = Node::new();
        node.name = Some(String::from(name));
        let mut body = RigidBodyPhysics::new(kind, 0.0, [0.0; 3], [0.0; 6]);
        body.virtual_inertia = true;
        node.rigid_body = Some(body);
        let mut joint = KinematicJoint::new(name, KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
        joint.limits = Some(JointLimits::new(-3.0, 4.0));
        joint.mimic = mimic;
        node.joint = Some(joint);
        scene.add_child_node(parent, node).unwrap()
    };
    let leader = add(
        &mut scene,
        root,
        "lead & slide",
        RigidBodyKind::Kinematic,
        None,
    );
    let coupling = JointMimic {
        joint: "lead & slide".into(),
        multiplier: -0.75,
        offset: 0.00125,
    };
    let follower = add(
        &mut scene,
        leader,
        "follower",
        RigidBodyKind::Dynamic,
        Some(coupling.clone()),
    );

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for encoding in ["urdf", "mjcf"] {
        let mut scene = scene.clone();
        if encoding == "urdf" {
            for id in [leader, follower] {
                let limits = scene[id].joint.as_mut().unwrap().limits.as_mut().unwrap();
                limits.effort = Some(100.0);
                limits.velocity = Some(10.0);
            }
        } else {
            scene.collision_filter_pairs = vec![[follower, leader], [leader, follower]];
        }
        let path = format!("robot.{encoding}");
        let (assets, report) = exporter.export_to_memory(&path, &scene).unwrap();
        assert!(report.is_lossless());
        let mut expected_codes = vec!["robotics.virtual_inertia"; 2];
        if encoding == "mjcf" {
            expected_codes.push("mjcf.mimic_rest_pose_mismatch");
        }
        let codes: Vec<_> = report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect();
        assert_eq!(codes, expected_codes, "{report:?}");
        assert!(
            report
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.informational)
        );
        let xml = std::str::from_utf8(&assets.primary).unwrap();
        if encoding == "urdf" {
            assert!(
                xml.contains(
                    r#"<mimic joint="lead &amp; slide" multiplier="-0.75" offset="0.00125"/>"#
                ),
                "{xml}"
            );
        } else {
            assert!(xml.contains(r#"<joint joint1="follower" joint2="lead &amp; slide" polycoef="0.00125 -0.75 0 0 0"/>"#), "{xml}");
            assert!(
                xml.contains(r#"<exclude body1="lead &amp; slide" body2="follower"/>"#),
                "{xml}"
            );
            assert_eq!(xml.matches("<exclude ").count(), 1);
        }
        let restored = importer.read_bytes(&path, &assets.primary).unwrap().scene;
        let find = |joint_name| {
            restored
                .nodes_iter()
                .find(|(_, node)| {
                    node.joint
                        .as_ref()
                        .is_some_and(|joint| joint.name == joint_name)
                })
                .unwrap()
                .0
        };
        let leader = find("lead & slide");
        let follower = find("follower");
        assert_eq!(restored[follower].parent, Some(leader));
        assert_eq!(
            restored[follower].joint.as_ref().unwrap().mimic.as_ref(),
            Some(&coupling)
        );
        for id in [leader, follower] {
            let body = restored[id].rigid_body.unwrap();
            assert_eq!(body.mass_kg, 1e-4);
            assert_eq!(body.center_of_mass, [0.0; 3]);
            assert_eq!(body.inertia_tensor, [1e-8, 1e-8, 1e-8, 0.0, 0.0, 0.0]);
            assert!(RigidBodyPhysics::inertia_is_positive_definite(
                body.inertia_tensor
            ));
        }
        if encoding == "mjcf" {
            assert_eq!(restored.collision_filter_pairs, [[leader, follower]]);
        }
    }
}

#[test]
fn lint_export_simulation_reports_virtual_inertia_as_info() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("virtual.usda");
    fs::write(
        &input,
        r#"#usda 1.0
(
    defaultPrim = "Link"
    metersPerUnit = 1
    upAxis = "Z"
)
def Xform "Link" (
    prepend apiSchemas = ["PhysicsRigidBodyAPI", "PhysicsMassAPI"]
)
{
    custom bool baozi:virtualInertia = true
}
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .arg("lint")
        .arg(&input)
        .args(["--for-export", "urdf", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["export_simulation"]["unexpected_loss_count"], 0);
    assert!(
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "robotics.virtual_inertia" && finding["severity"] == "info"
            })
    );
}
