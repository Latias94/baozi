#![cfg(all(
    feature = "export",
    feature = "format-gltf",
    feature = "format-usd",
    feature = "postprocess"
))]

#[cfg(any(
    feature = "format-urdf",
    feature = "format-mjcf",
    all(feature = "format-bvh", feature = "eval")
))]
use baozi::{
    ImportMode, Importer, Scene, SceneSpace, Vec3,
    export::{ExportReport, Exporter, UsdExportOptions},
    postprocess::{PassContext, PostProcessPass, passes::ConvertSpace},
};

#[cfg(any(
    feature = "format-urdf",
    feature = "format-mjcf",
    all(feature = "format-bvh", feature = "eval")
))]
fn reimport(importer: &Importer, scene: &Scene, name: &str) -> (Scene, ExportReport) {
    // This round trip checks the visual profile supported by strict USD import.
    let (bytes, report) = Exporter::default()
        .with_option(UsdExportOptions::default().with_physics(false))
        .export_to_bytes(name, scene)
        .unwrap();
    let imported = importer.read_bytes(name, &bytes).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{name}: {:?}",
        imported.diagnostics
    );
    (imported.scene, report)
}

#[cfg(any(
    feature = "format-urdf",
    feature = "format-mjcf",
    all(feature = "format-bvh", feature = "eval")
))]
fn in_target_space(mut scene: Scene, target: SceneSpace) -> Scene {
    ConvertSpace::new(target)
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    scene
}

#[cfg(any(
    feature = "format-urdf",
    feature = "format-mjcf",
    all(feature = "format-bvh", feature = "eval")
))]
fn close(actual: Vec3, expected: Vec3, tolerance: f32) {
    assert!(
        (actual - expected).length() <= tolerance,
        "{actual:?} != {expected:?}"
    );
}

#[cfg(all(feature = "format-bvh", feature = "eval"))]
#[test]
fn bvh_to_glb_and_usdz_preserve_joint_world_motion_between_source_frames() {
    use baozi::eval::{SceneEvaluator, ScenePose};
    use baozi::scene::AnimationClipId;

    let input = include_bytes!("fixtures/motion.bvh");
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let scene = importer.read_bytes("motion.bvh", input).unwrap().scene;
    let joint = |scene: &Scene| {
        scene
            .nodes_iter()
            .find(|(_, node)| {
                node.name
                    .as_deref()
                    .is_some_and(|name| name.ends_with("Wrist"))
            })
            .expect("reimported wrist prim")
            .0
    };
    let evaluator = SceneEvaluator::new();
    let mut source_pose = ScenePose::default();
    let mut output_pose = ScenePose::default();
    for (name, code) in [
        ("motion.glb", "gltf.animation_euler"),
        ("motion.usdz", "usd.animation_euler"),
    ] {
        let (output, exported) = reimport(&importer, &scene, name);
        assert!(
            exported
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
        let source = in_target_space(scene.clone(), output.space);
        assert_eq!(source.animations[0].duration, output.animations[0].duration);
        let original = joint(&source);
        let roundtripped = joint(&output);
        for time in [0.0, 0.047, 0.125, 0.191, 0.25] {
            evaluator
                .evaluate_clip(&source, AnimationClipId(0), time, &mut source_pose)
                .unwrap();
            evaluator
                .evaluate_clip(&output, AnimationClipId(0), time, &mut output_pose)
                .unwrap();
            let a = source_pose.worlds()[original];
            let b = output_pose.worlds()[roundtripped];
            close(
                a.transform_point3(Vec3::ZERO),
                b.transform_point3(Vec3::ZERO),
                1e-3,
            );
            for axis in [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ] {
                close(a.transform_vector3(axis), b.transform_vector3(axis), 2e-3);
            }
        }
    }
}

#[cfg(feature = "format-urdf")]
#[test]
fn urdf_geometry_roundtrips_through_glb_and_usdz() {
    robot_geometry("hinge.urdf", include_bytes!("fixtures/hinge.urdf"));
}

#[cfg(feature = "format-mjcf")]
#[test]
fn mjcf_geometry_roundtrips_through_glb_and_usdz() {
    robot_geometry("arm.mjcf", include_bytes!("fixtures/arm.mjcf"));
}

#[cfg(any(feature = "format-urdf", feature = "format-mjcf"))]
fn robot_geometry(path: &str, input: &[u8]) {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let scene = importer.read_bytes(path, input).unwrap().scene;
    let bounds = scene.compute_bounds().unwrap();
    assert_eq!(scene.space, SceneSpace::BLENDER);
    for name in ["robot.glb", "robot.usdz"] {
        let (output, _) = reimport(&importer, &scene, name);
        let output = in_target_space(output, SceneSpace::BLENDER);
        let got = output.compute_bounds().unwrap();
        close(got.min, bounds.min, 2e-4);
        close(got.max, bounds.max, 2e-4);
        assert_eq!(output.mesh_instances.len(), scene.mesh_instances.len());
        assert_eq!(output.cameras.len(), scene.cameras.len());
        assert_eq!(output.lights.len(), scene.lights.len());
    }
}
