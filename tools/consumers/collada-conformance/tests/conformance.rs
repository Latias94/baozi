use std::path::{Path, PathBuf};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{AnimationClipId, Primitive};
use baozi::{ImportMode, Importer, Scene};
use serde::Deserialize;

const ANIMATED: &str = "box_nested_animation.dae";
const ANIMATED_REFERENCE: &str = include_str!("reference/box_nested_animation.dae.json");
const LEGACY_STRIP: &str = "cube_tristrips.dae";
const FRACTIONS: [f64; 3] = [0.0, 0.37, 0.73];
const REFERENCES: &[(&str, &str)] = &[
    (ANIMATED, ANIMATED_REFERENCE),
    ("cameras.dae", include_str!("reference/cameras.dae.json")),
    (
        "cube_triangulate.dae",
        include_str!("reference/cube_triangulate.dae.json"),
    ),
    (
        LEGACY_STRIP,
        include_str!("reference/cube_tristrips.dae.json"),
    ),
    (
        "cube_with_2UVs.DAE",
        include_str!("reference/cube_with_2UVs.DAE.json"),
    ),
    ("lights.dae", include_str!("reference/lights.dae.json")),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    meshes: usize,
    placements: usize,
    faces: usize,
    cameras: usize,
    lights: usize,
    bones: usize,
    clips: usize,
    max_uv_sets: usize,
    rest_world_points: Vec<[f64; 3]>,
    duration_seconds: Option<f64>,
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    fraction: f64,
    world_points: Vec<[f64; 3]>,
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models/Collada")
        .join(name)
}

fn import(name: &str) -> Scene {
    let path = fixture(name);
    if name == LEGACY_STRIP {
        // Keep the active light definitions and remove the two empty duplicate IDs.
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace(r#"<light id="light"/>"#, "")
            .replace(r#"<light id="pointLightShape1"/>"#, "");
        let report = Importer::default()
            .with_mode(ImportMode::Lenient)
            .read_bytes(name, source.as_bytes())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            report
                .diagnostics
                .iter()
                .any(|item| item.code == "collada.xml_id"),
            "{name}: expected a diagnostic for the legacy node ID"
        );
        report.scene
    } else {
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_file(path)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene
    }
}

#[test]
fn pinned_collada_counts_and_rest_world_points_match_assimp() {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    for &(name, reference) in REFERENCES {
        let reference: Reference =
            serde_json::from_str(reference).unwrap_or_else(|error| panic!("{name}: {error}"));
        let scene = import(name);
        scene.validate().unwrap();
        evaluator.evaluate_rest(&scene, &mut pose).unwrap();
        let parts = || scene.meshes.iter().flat_map(|mesh| &mesh.primitives);
        let faces: usize = parts().map(Primitive::face_count).sum();
        let joints: usize = scene.skins.iter().map(|skin| skin.joints.len()).sum();
        let max_uv_sets = parts().map(|part| part.texcoords.len()).max().unwrap_or(0);
        assert_eq!(scene.meshes.len(), reference.meshes, "{name}: meshes");
        assert_eq!(
            scene.placements(pose.worlds()).count(),
            reference.placements,
            "{name}: placements"
        );
        assert_eq!(faces, reference.faces, "{name}: faces");
        assert_eq!(scene.cameras.len(), reference.cameras, "{name}: cameras");
        assert_eq!(scene.lights.len(), reference.lights, "{name}: lights");
        assert_eq!(joints, reference.bones, "{name}: joints");
        assert_eq!(scene.animations.len(), reference.clips, "{name}: clips");
        assert_eq!(max_uv_sets, reference.max_uv_sets, "{name}: UV sets");
        assert_world_points(
            world_points(&scene, &evaluator, &pose),
            &reference.rest_world_points,
            1e-5,
            name,
        );
    }
}

#[test]
fn pinned_collada_animated_skin_world_points_match_assimp() {
    let reference: Reference = serde_json::from_str(ANIMATED_REFERENCE).unwrap();
    let scene = import(ANIMATED);
    let duration = scene.animations[0].duration;
    let reference_duration = reference.duration_seconds.unwrap();
    assert!((duration - reference_duration).abs() <= 1e-6);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    assert_eq!(reference.frames.len(), FRACTIONS.len());
    for (frame, fraction) in reference.frames.iter().zip(FRACTIONS) {
        assert_eq!(frame.fraction, fraction);
        evaluator
            .evaluate_clip(
                &scene,
                AnimationClipId::new(0),
                fraction * duration,
                &mut pose,
            )
            .unwrap();
        assert_world_points(
            world_points(&scene, &evaluator, &pose),
            &frame.world_points,
            1e-5,
            &format!("{ANIMATED}, fraction {fraction}"),
        );
    }
}

fn world_points(scene: &Scene, evaluator: &SceneEvaluator, pose: &ScenePose) -> Vec<[f64; 3]> {
    let unit_meters = scene.space.unit_scale_to_meters.unwrap();
    let mut evaluated = EvaluatedPrimitive::default();
    let mut points = Vec::new();
    for (instance, source) in scene.mesh_instances_iter() {
        for (placement, _) in scene
            .instance_placements(instance, pose.worlds())
            .enumerate()
        {
            for primitive in 0..scene[source.mesh].primitives.len() {
                evaluator
                    .deform_positions_at(
                        scene,
                        pose,
                        instance,
                        placement,
                        primitive,
                        &mut evaluated,
                    )
                    .unwrap();
                points.extend(
                    evaluated
                        .positions
                        .iter()
                        .map(|row| row.map(|x| f64::from(x) * unit_meters)),
                );
            }
        }
    }
    assert!(
        points
            .iter()
            .flatten()
            .all(|component| component.is_finite())
    );
    points.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    points.dedup();
    points
}

fn assert_world_points(
    mut actual: Vec<[f64; 3]>,
    expected: &[[f64; 3]],
    tolerance: f64,
    label: &str,
) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{label}: distinct world points"
    );
    for expected in expected {
        let difference = |point: &[f64; 3]| {
            (0..3)
                .map(|axis| (point[axis] - expected[axis]).abs())
                .fold(0.0, f64::max)
        };
        let index = actual.iter().position(|point| difference(point) <= tolerance)
            .unwrap_or_else(|| {
                let nearest = actual.iter().min_by(|a, b| difference(a).total_cmp(&difference(b))).unwrap();
                panic!("{label}: expected {expected:?}, nearest {nearest:?}, maximum component error {} m", difference(nearest));
            });
        actual.swap_remove(index);
    }
}
