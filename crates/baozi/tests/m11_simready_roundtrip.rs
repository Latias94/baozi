#![forbid(unsafe_code)]
#![cfg(all(
    feature = "model",
    feature = "eval",
    feature = "postprocess",
    feature = "format-stl",
    feature = "format-gltf",
    feature = "format-urdf",
    feature = "format-mjcf",
    feature = "export-gltf",
    feature = "export-usd",
    feature = "export-urdf",
    feature = "export-mjcf",
))]

use std::{collections::BTreeMap, f64::consts::PI};

use baozi::export::{ExportMode, ExportedAssets, Exporter, util::is_portable_sidecar};
use baozi::formats::mjcf::{MjcfGeometryMode, MjcfImporter, MjcfOptions};
use baozi::formats::urdf::{UrdfGeometryMode, UrdfImporter, UrdfOptions};
use baozi::physics::{CollisionRole, KinematicJointKind, RigidBodyKind};
use baozi::{AssetPath, Importer, MemoryAssetIo, Pipeline, Scene, SceneSpace};
use baozi_core::NodeId;
use baozi_eval::audit::{KinematicSweepConfig, SweepCoverage, analyze_kinematic_sweep};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_model::{CompileOptions, ModelBudget, compile_recipe};

const ARM: &str = r#"bzi 1
option up_axis = +Y
material steel {
    density_kg_m3: 7800, static_friction: 0.6, dynamic_friction: 0.4, restitution: 0.1
}
base_shape = box(180mm, 120mm, 220mm)
arm_shape = box(200mm, 100mm, 400mm) | rotate_z(30deg) | translate(30mm, 70mm, 90mm)
slider_shape = box(90mm, 70mm, 50mm)
arm_proxy = collision_proxy(arm_shape, convex_hull(8))
slider_proxy = collision_proxy(slider_shape, convex_decomposition(4, 0.02, 8))
place {
    source: base_shape, name: base, rigid_body: {kind: static},
    children: [place {
        source: arm_shape, name: arm, material: steel, translate: [50mm, 650mm, 30mm],
        rigid_body: {kind: dynamic}, collision: arm_proxy,
        joint: {name: hinge, kind: revolute, axis: [1, 2, 3], limits: {lower: -35deg, upper: 65deg}},
        children: [place {
            source: slider_shape, name: slider, translate: [550mm, 70mm, 80mm],
            rigid_body: {kind: dynamic, mass_kg: 2}, collision: slider_proxy,
            joint: {name: rail, kind: prismatic, axis: [1, 2, 0], limits: {lower: -25mm, upper: 120mm}}
        }]
    }]
}
"#;

fn compile_arm() -> Scene {
    let budget = ModelBudget::default();
    let parsed = parse_recipe_bzi(
        ARM,
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    let scene = compile_recipe(
        parsed.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    scene.validate().unwrap();
    scene
}

fn assert_clean_sweep(scene: &Scene) {
    let sweep = analyze_kinematic_sweep(scene, &KinematicSweepConfig::default(), None).unwrap();
    assert!(sweep.passed && !sweep.incomplete, "{sweep:#?}");
    assert_eq!(sweep.coverage, SweepCoverage::Sampled);
    assert_eq!(sweep.movable_joints, ["hinge", "rail"]);
    assert_eq!(sweep.pose_evaluations, 28);
}

fn named(scene: &Scene, name: &str) -> NodeId {
    scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some(name))
        .unwrap()
        .0
}

fn assert_close<const N: usize>(actual: [f64; N], expected: [f64; N], tolerance: f64) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= tolerance, "{actual:?} != {expected:?}");
    }
}

fn load_bundle(assets: ExportedAssets, importer: Importer) -> Scene {
    let primary = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    let xml = std::str::from_utf8(&assets.primary).unwrap();
    assert_eq!(assets.sidecars.len(), 6);
    for (name, bytes) in assets.sidecars {
        assert!(
            is_portable_sidecar(&name) && name.ends_with(".stl"),
            "{name}"
        );
        assert_eq!(xml.matches(&format!("\"{name}\"")).count(), 1);
        let triangles = u32::from_le_bytes(bytes[80..84].try_into().unwrap());
        assert!(triangles > 0);
        assert_eq!(bytes.len(), 84 + triangles as usize * 50);
        io.insert(AssetPath::new(name).unwrap(), bytes);
    }
    io.insert(primary.clone(), assets.primary);
    let loaded = importer.read_asset(&io, &primary).unwrap();
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    loaded.scene.validate().unwrap();
    loaded.scene
}

fn assert_link(scene: &Scene, expected: &Scene, name: &str) {
    let id = named(scene, name);
    let link = &scene[id];
    let expected = &expected[named(expected, name)];
    let body = link.rigid_body.unwrap();
    let expected_body = expected.rigid_body.unwrap();
    assert_eq!(body.kind, RigidBodyKind::Dynamic);
    assert_close([body.mass_kg], [expected_body.mass_kg], 1e-9);
    assert_close(body.center_of_mass, expected_body.center_of_mass, 1e-10);
    assert_close(body.inertia_tensor, expected_body.inertia_tensor, 1e-10);
    let actual_matrix = link.transform.to_matrix().to_cols_array_2d();
    let expected_matrix = expected.transform.to_matrix().to_cols_array_2d();
    for (actual, expected) in actual_matrix.into_iter().zip(expected_matrix) {
        assert_close(actual.map(f64::from), expected.map(f64::from), 1e-7);
    }

    let joint = link.joint.as_ref().unwrap();
    let expected = expected.joint.as_ref().unwrap();
    assert_eq!(joint.kind, expected.kind);
    assert_eq!(joint.name, expected.name);
    assert_close(joint.axis, expected.axis, 1e-7);
    let limits = joint.limits.unwrap();
    assert_close(
        [limits.lower, limits.upper],
        match joint.kind {
            KinematicJointKind::Revolute => [-35.0 * PI / 180.0, 65.0 * PI / 180.0],
            KinematicJointKind::Prismatic => [-0.025, 0.12],
            _ => panic!("unexpected joint: {joint:?}"),
        },
        1e-12,
    );
    let mut roles = scene.mesh_instances.iter().filter_map(|instance| {
        (instance.node == id || scene[instance.node].parent == Some(id))
            .then_some(instance.collision_role)
    });
    assert_eq!(roles.next(), Some(CollisionRole::Visual));
    assert_eq!(roles.next(), Some(CollisionRole::Collision));
    assert_eq!(roles.next(), None);
}

#[test]
fn recipe_round_trips_typed_links_through_urdf_and_mjcf() {
    let scene = compile_arm();
    assert_clean_sweep(&scene);
    let mut expected = scene.clone();
    Pipeline::new()
        .with_target_space(SceneSpace::BLENDER)
        .run(&mut expected)
        .unwrap();
    let body = expected[named(&expected, "arm")].rigid_body.unwrap();
    assert_close([body.mass_kg], [62.4], 1e-9);
    // Local COM carries the f32 node-transform residual (~2.4e-8 m) so world COM stays f64-exact.
    assert_close(body.center_of_mass, [0.03, -0.09, 0.07], 1e-6);
    assert!(body.inertia_tensor[4].abs() > 0.01);

    for (name, importer) in [
        (
            "arm.urdf",
            Importer::default().with_format(UrdfImporter).with_option(
                UrdfOptions::default().with_geometry_mode(UrdfGeometryMode::VisualAndCollision),
            ),
        ),
        (
            "arm.mjcf",
            Importer::default()
                .with_format(MjcfImporter)
                .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms)),
        ),
    ] {
        let (assets, report) = Exporter::default().export_to_memory(name, &scene).unwrap();
        if name.ends_with(".urdf") {
            assert_eq!(report.diagnostics.len(), 2, "{:?}", report.diagnostics);
            assert!(
                report
                    .diagnostics
                    .iter()
                    .all(|diagnostic| { diagnostic.code == "urdf.joint_actuator_limits" })
            );
        } else {
            assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        }
        let imported = load_bundle(assets, importer);
        assert_eq!(imported.space, SceneSpace::BLENDER);
        let base = named(&imported, "base");
        let arm = named(&imported, "arm");
        let slider = named(&imported, "slider");
        assert_eq!(imported.roots, [base]);
        assert_eq!(imported[arm].parent, Some(base));
        assert_eq!(imported[slider].parent, Some(arm));
        assert_link(&imported, &expected, "arm");
        assert_link(&imported, &expected, "slider");
        assert_clean_sweep(&imported);
    }
}

#[test]
fn glb_keeps_only_the_three_visual_mesh_occurrences() {
    let scene = compile_arm();
    assert_eq!(scene.mesh_instances.len(), 5);
    let (bytes, _) = baozi::export_bytes("arm.glb", &scene).unwrap();
    let scene = baozi::load_bytes("arm.glb", &bytes).unwrap().scene;
    assert_eq!(scene.mesh_instances.len(), 3);
    for name in ["base", "arm", "slider"] {
        assert_eq!(scene[named(&scene, name)].mesh_instances.len(), 1);
    }
}

#[test]
fn imported_mjcf_joint_pivot_and_reference_survive_pose_evaluation() {
    let xml = br#"<mujoco model="pivot"><compiler angle="degree"/>
      <worldbody><body name="base"><body name="arm" pos="1 -2 0">
        <frame pos="0 0.5 0" euler="0 0 90">
          <joint name="pivot" type="hinge" pos="0.5 0 0" axis="0 0 1" range="-30 120" ref="30"/>
        </frame>
        <geom name="housing" type="box" size="0.5 0.25 0.25" pos="1 0 0" mass="3"/>
        <body name="tip" pos="2 0 0"/>
      </body></body></worldbody>
    </mujoco>"#;
    let scene = Importer::default()
        .with_format(MjcfImporter)
        .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms))
        .read_bytes("pivot.mjcf", xml)
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let arm = named(&scene, "arm");
    let base = named(&scene, "base");
    assert_eq!(scene[base].rigid_body.unwrap().kind, RigidBodyKind::Static);
    let limits = scene[arm].joint.as_ref().unwrap().limits.unwrap();
    assert_close([limits.lower, limits.upper], [-PI / 3.0, PI / 2.0], 1e-12);
    let body = scene[arm].rigid_body.unwrap();
    assert_eq!(body.mass_kg, 3.0);
    assert_close(body.center_of_mass, [1.0, -1.0, 0.0], 1e-6);
    let rest = baozi_eval::evaluate_joint_pose(&scene, &BTreeMap::new(), None).unwrap();
    let bent =
        baozi_eval::evaluate_joint_pose(&scene, &BTreeMap::from([("pivot", PI / 2.0)]), None)
            .unwrap();
    for (name, rest_point, bent_point) in [
        ("arm", [1.0, -1.0, 0.0], [1.0, -1.0, 0.0]),
        ("housing", [2.0, -2.0, 0.0], [2.0, 0.0, 0.0]),
        ("tip", [3.0, -2.0, 0.0], [2.0, 1.0, 0.0]),
    ] {
        let id = named(&scene, name);
        for (pose, expected) in [(&rest, rest_point), (&bent, bent_point)] {
            assert_close(
                pose.worlds()[id].transform_point3_f64([0.0; 3]),
                expected,
                1e-6,
            );
        }
    }
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let (_, report) = Exporter::default()
        .export_to_memory("pivot.urdf", &scene)
        .unwrap();
    assert!(report.has_losses());
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.message.contains("ref") && diagnostic.message.contains("pivot")
    }));
    assert!(strict.export_to_memory("pivot.urdf", &scene).is_err());

    let (mjcf, _) = Exporter::default()
        .export_to_memory("pivot.mjcf", &scene)
        .unwrap();
    let xml = std::str::from_utf8(&mjcf.primary).unwrap();
    let pivot = xml
        .lines()
        .find(|line| line.contains("<joint name=\"pivot\""))
        .unwrap();
    let reference = pivot
        .split_once("ref=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    assert_close([reference.parse().unwrap()], [PI / 6.0], 1e-12);
}

#[cfg(not(target_family = "wasm"))]
fn assert_usd_physics(text: &str) {
    for expected in [
        "def PhysicsScene",
        "PhysicsRigidBodyAPI",
        "PhysicsMassAPI",
        "PhysicsMaterialAPI",
        "PhysicsCollisionAPI",
        "PhysicsMeshCollisionAPI",
        "def PhysicsRevoluteJoint",
        "def PhysicsPrismaticJoint",
        "physics:body0",
        "physics:body1",
        "physics:centerOfMass",
        "physics:diagonalInertia",
        "physics:principalAxes",
        "purpose = \"guide\"",
        "PhysicsArticulationRootAPI",
    ] {
        assert!(text.contains(expected), "missing {expected}");
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn usd_encodings_preserve_physics_and_pass_available_pixar_tools() {
    use std::{io::ErrorKind, path::Path, process::Command};

    let scene = compile_arm();
    let dir = tempfile::tempdir().unwrap();
    for (name, magic) in [
        ("arm.usda", b"#usda 1.0\n".as_slice()),
        ("arm.usdc", b"PXR-USDC"),
        ("arm.usdz", b"PK\x03\x04"),
    ] {
        let (bytes, _) = baozi::export_bytes(name, &scene).unwrap();
        assert!(bytes.starts_with(magic), "{name}");
        if name.ends_with(".usda") {
            assert_usd_physics(std::str::from_utf8(&bytes).unwrap());
        }
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        for (system, command, flags) in [
            ("/usr/bin/usdchecker", "usdchecker", &["--strict"][..]),
            ("/usr/bin/usdcat", "usdcat", &[][..]),
        ] {
            let executable = if Path::new(system).is_file() {
                system
            } else {
                command
            };
            let output = match Command::new(executable).args(flags).arg(&path).output() {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            assert!(
                output.status.success(),
                "{command} {name}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            if command == "usdcat" {
                assert!(output.stderr.is_empty(), "{name}: {:?}", output.stderr);
                assert_usd_physics(std::str::from_utf8(&output.stdout).unwrap());
            }
        }
    }
}
