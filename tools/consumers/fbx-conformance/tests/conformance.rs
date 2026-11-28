use std::path::{Path, PathBuf};

use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::scene::AnimationClipId;
use baozi::{Aabb, Exporter, ImportMode, Importer, Pipeline, Scene, SceneSpace};
use serde::Deserialize;

const STATIC_REFERENCES: &[(&str, &str)] = &[
    ("box.fbx", include_str!("reference/box.fbx.json")),
    (
        "boxWithCompressedCTypeArray.FBX",
        include_str!("reference/boxWithCompressedCTypeArray.FBX.json"),
    ),
    (
        "cubes_with_mirroring_and_pivot.fbx",
        include_str!("reference/cubes_with_mirroring_and_pivot.fbx.json"),
    ),
];
const ANIMATED_REFERENCE: &str = include_str!("reference/animation_linear.fbx.json");
const TIMES: [f64; 3] = [0.0, 0.37, 0.73];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    draws: usize,
    faces: usize,
    unit_meters: f64,
    rest: [f64; 6],
    duration_seconds: Option<f64>,
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    fraction: f64,
    bounds: [f64; 6],
}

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
    for &(name, _) in STATIC_REFERENCES {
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
fn pinned_fbx_world_bounds_match_ufbx() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let cases = STATIC_REFERENCES
        .iter()
        .map(|&(name, reference)| (fixture(name), reference, &[][..]))
        .chain([(animated_fixture(), ANIMATED_REFERENCE, &TIMES[..])]);
    for (path, reference, fractions) in cases {
        let name = path.file_name().unwrap().to_str().unwrap();
        let reference: Reference =
            serde_json::from_str(reference).unwrap_or_else(|error| panic!("{name}: {error}"));
        let scene = importer
            .read_file(&path)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene;
        let (bounds, pose) = evaluated_bounds(&scene, None);
        assert_bounds(bounds, reference.rest, &format!("{name}, rest"));
        let placements = || scene.placements(pose.worlds());
        assert_eq!(placements().count(), reference.draws, "{name}: draws");
        let faces: usize = placements()
            .flat_map(|placed| &scene[placed.mesh].primitives)
            .map(baozi::scene::Primitive::face_count)
            .sum();
        assert_eq!(faces, reference.faces, "{name}: faces");
        assert!(
            (scene.space.unit_scale_to_meters.unwrap() - reference.unit_meters).abs() <= 1e-9,
            "{name}: unit scale differs"
        );

        assert_eq!(reference.frames.len(), fractions.len(), "{name}");
        if let Some(duration) = reference.duration_seconds {
            assert_eq!(scene.animations.len(), 1, "{name}: animation clips");
            assert!(
                (scene.animations[0].duration - duration).abs() <= 1e-9,
                "{name}: duration differs from {duration} s"
            );
        } else {
            assert!(fractions.is_empty(), "{name}: missing reference duration");
        }
        for (frame, &fraction) in reference.frames.iter().zip(fractions) {
            assert_eq!(frame.fraction, fraction, "{name}: reference fraction");
            let (bounds, _) = evaluated_bounds(&scene, Some(fraction));
            assert_bounds(
                bounds,
                frame.bounds,
                &format!("{name}, fraction {fraction}"),
            );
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
