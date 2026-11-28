use std::path::{Path, PathBuf};
use std::process::Command;

use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::scene::AnimationClipId;
use baozi::{Aabb, Exporter, ImportMode, Importer, Pipeline, Scene, SceneSpace};

const FIXTURES: &[&str] = &[
    "box.fbx",
    "boxWithCompressedCTypeArray.FBX",
    "cubes_with_mirroring_and_pivot.fbx",
];
const TIMES: [f64; 3] = [0.0, 0.37, 0.73];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models/FBX")
        .join(name)
}

fn animated_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../crates/baozi-format-fbx/tests/fixtures/animation_linear.fbx")
}

#[test]
fn pinned_fbx_geometry_converts_to_strict_glb() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for &name in FIXTURES {
        let mut scene = importer
            .read_file(fixture(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene;
        let (glb, _) = Exporter::default()
            .export_to_bytes("result.glb", &scene)
            .unwrap();
        let roundtrip = importer.read_bytes("result.glb", &glb).unwrap().scene;
        Pipeline::new()
            .with_target_space(SceneSpace::GLTF)
            .run(&mut scene)
            .unwrap();
        assert_bounds(
            roundtrip.compute_bounds().unwrap(),
            bounds_values(scene.compute_bounds().unwrap()),
            name,
        );
    }
}

#[test]
fn animated_pivots_are_preserved_by_strict_glb_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let mut source = importer.read_file(animated_fixture()).unwrap().scene;
    let (glb, _) = Exporter::default()
        .export_to_bytes("result.glb", &source)
        .unwrap();
    let roundtrip = importer.read_bytes("result.glb", &glb).unwrap().scene;
    Pipeline::new()
        .with_target_space(SceneSpace::GLTF)
        .run(&mut source)
        .unwrap();
    assert_eq!(roundtrip.animations.len(), 1);
    assert_eq!(roundtrip.animations[0].duration, 2.0);
    for fraction in TIMES {
        let (expected, _) = evaluated_bounds(&source, Some(fraction));
        let (actual, _) = evaluated_bounds(&roundtrip, Some(fraction));
        assert_bounds(actual, bounds_values(expected), "animated readback");
    }
}

#[test]
#[ignore = "requires the pinned ufbx checkout and a native C compiler"]
fn pinned_fbx_world_bounds_match_ufbx() {
    let scratch = tempfile::tempdir().unwrap();
    let reference = std::env::var_os("BAOZI_UFBX_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../repo-ref/ufbx"),
        PathBuf::from,
    );
    let binary = scratch
        .path()
        .join(format!("ufbx-oracle{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new(std::env::var_os("CC").unwrap_or_else(|| "cc".into()))
        .arg("-O2")
        .arg("-I")
        .arg(&reference)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle.c"))
        .arg(reference.join("ufbx.c"))
        .args(["-lm", "-o"])
        .arg(&binary)
        .output()
        .expect("run the native C compiler");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let importer = Importer::default().with_mode(ImportMode::Strict);
    let animated_sources = [
        animated_fixture(),
        reference.join("data/maya_transformed_skin_7700_binary.fbx"),
        reference.join("data/maya_blend_shape_cube_7700_binary.fbx"),
    ];
    let paths = FIXTURES
        .iter()
        .map(|&name| (fixture(name), false))
        .chain(animated_sources.into_iter().map(|path| (path, true)));
    for (path, animated) in paths {
        let name = path.file_name().unwrap().to_str().unwrap();
        let scene = importer
            .read_file(&path)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene;
        for fraction in
            std::iter::once(None).chain(TIMES.into_iter().map(Some).filter(|_| animated))
        {
            let output = Command::new(&binary)
                .arg(&path)
                .args(fraction.map(|time| time.to_string()))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let text = std::str::from_utf8(&output.stdout).unwrap();
            let values: [f64; 9] = text
                .split_ascii_whitespace()
                .map(|x| x.parse().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            let [
                draws,
                faces,
                units,
                min_x,
                min_y,
                min_z,
                max_x,
                max_y,
                max_z,
            ] = values;
            let (bounds, pose) = evaluated_bounds(&scene, fraction);
            let worlds = pose.worlds();
            assert_eq!(scene.placements(worlds).count() as f64, draws, "{name}");
            let actual_faces: usize = scene
                .placements(worlds)
                .map(|placed| {
                    scene[placed.mesh]
                        .primitives
                        .iter()
                        .map(baozi::scene::Primitive::face_count)
                        .sum::<usize>()
                })
                .sum();
            assert_eq!(actual_faces as f64, faces, "{name}");
            assert!(
                (scene.space.unit_scale_to_meters.unwrap() - units).abs() <= 1e-9,
                "{name}"
            );
            assert_bounds(bounds, [min_x, min_y, min_z, max_x, max_y, max_z], name);
        }
    }
}

fn evaluated_bounds(scene: &Scene, fraction: Option<f64>) -> (Aabb, ScenePose) {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    if let Some(fraction) = fraction {
        evaluator
            .evaluate_clip(
                scene,
                AnimationClipId::new(0),
                scene.animations[0].duration * fraction,
                &mut pose,
            )
            .unwrap();
    } else {
        evaluator.evaluate_rest(scene, &mut pose).unwrap();
    }
    let bounds = evaluator
        .compute_animated_bounds(scene, &pose)
        .unwrap()
        .unwrap();
    (bounds, pose)
}

fn assert_bounds(bounds: Aabb, expected: [f64; 6], name: &str) {
    for (actual, expected) in bounds_values(bounds).into_iter().zip(expected) {
        let tolerance = 1e-5 * expected.abs().max(1.0);
        assert!(
            (actual - expected).abs() <= tolerance,
            "{name}: {actual} differs from {expected}"
        );
    }
}

fn bounds_values(bounds: Aabb) -> [f64; 6] {
    let [x, y, z] = bounds.min.to_array().map(f64::from);
    let [a, b, c] = bounds.max.to_array().map(f64::from);
    [x, y, z, a, b, c]
}
