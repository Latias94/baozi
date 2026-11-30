use std::path::{Path, PathBuf};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{AnimationClipId, TopologyKind};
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
const SKINNED_REFERENCE: &str = include_str!("reference/animated_skin.fbx.json");
const TIMES: [f64; 3] = [0.0, 0.37, 0.73];

type Point = [f64; 3];
type Polygon = Vec<Point>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    draws: usize,
    faces: usize,
    skinned_draws: usize,
    unit_meters: f64,
    rest: [f64; 6],
    rest_polygons: Vec<Polygon>,
    duration_seconds: Option<f64>,
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    fraction: f64,
    bounds: [f64; 6],
    polygons: Vec<Polygon>,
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
fn pinned_fbx_world_geometry_matches_ufbx() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let cases = STATIC_REFERENCES
        .iter()
        .map(|&(name, reference)| (fixture(name), reference, &[][..], 0))
        .chain([
            (animated_fixture(), ANIMATED_REFERENCE, &TIMES[..], 0),
            (
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/reference/fixtures/animated_skin.fbx"),
                SKINNED_REFERENCE,
                &TIMES[..],
                1,
            ),
        ]);
    for (path, reference, fractions, skinned_draws) in cases {
        let name = path.file_name().unwrap().to_str().unwrap();
        let reference: Reference =
            serde_json::from_str(reference).unwrap_or_else(|error| panic!("{name}: {error}"));
        let scene = importer
            .read_file(&path)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .scene;
        let (bounds, pose) = evaluated_bounds(&scene, None);
        let label = format!("{name}, rest");
        assert_bounds(bounds, reference.rest, &label);
        assert_polygons(&scene, &pose, &reference.rest_polygons, &label);
        let placements = || scene.placements(pose.worlds());
        assert_eq!(placements().count(), reference.draws, "{name}: draws");
        assert_eq!(
            reference.skinned_draws, skinned_draws,
            "{name}: ufbx skin count"
        );
        assert_eq!(
            placements()
                .filter(|placed| scene[placed.instance.unwrap()].skin.is_some())
                .count(),
            skinned_draws,
            "{name}: Baozi skin count"
        );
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
            let (bounds, pose) = evaluated_bounds(&scene, Some(fraction));
            let label = format!("{name}, fraction {fraction}");
            assert_bounds(bounds, frame.bounds, &label);
            assert_polygons(&scene, &pose, &frame.polygons, &label);
        }
    }
}

fn assert_polygons(scene: &Scene, pose: &ScenePose, expected: &[Polygon], label: &str) {
    let evaluator = SceneEvaluator::new();
    let mut draw = EvaluatedPrimitive::default();
    let mut actual = Vec::new();
    for (instance, _) in scene.mesh_instances_iter() {
        let placements = scene
            .instance_placements(instance, pose.worlds())
            .enumerate();
        for (placement_index, placement) in placements {
            for (primitive_index, primitive) in scene[placement.mesh].primitives.iter().enumerate()
            {
                evaluator
                    .deform_positions_at(
                        scene,
                        pose,
                        instance,
                        placement_index,
                        primitive_index,
                        &mut draw,
                    )
                    .unwrap_or_else(|error| {
                        panic!("{label}: {instance:?}, primitive {primitive_index}: {error}")
                    });
                let position =
                    |corner| draw.positions[primitive.vertex_index(corner)].map(f64::from);
                if primitive.topology == TopologyKind::Polygons {
                    let mut start = 0;
                    for &size in primitive.polygon_face_sizes.as_ref().unwrap() {
                        let end = start + size as usize;
                        actual.push((start..end).map(position).collect());
                        start = end;
                    }
                } else {
                    for face in 0..primitive.face_count() {
                        let corners = primitive.triangle_corners(face).unwrap_or_else(|| {
                            panic!("{label}: unsupported topology {:?}", primitive.topology)
                        });
                        actual.push(corners.map(position).into());
                    }
                }
            }
        }
    }
    assert_eq!(actual.len(), expected.len(), "{label}: polygons");
    if let Some(index) = unmatched_polygon(&actual, expected) {
        panic!(
            "{label}: no one-to-one oriented world-space polygon match for {:?}",
            actual[index]
        );
    }
}

fn cyclic_polygon_matches(actual: &[Point], expected: &[Point]) -> bool {
    actual.len() == expected.len()
        && (0..expected.len()).any(|start| {
            actual
                .iter()
                .zip(expected[start..].iter().chain(&expected[..start]))
                .all(|(actual, expected)| {
                    actual
                        .iter()
                        .zip(expected)
                        .all(|(actual, &expected)| (actual - expected).abs() <= tolerance(expected))
                })
        })
}

fn unmatched_polygon(actual: &[Polygon], expected: &[Polygon]) -> Option<usize> {
    let candidates: Vec<Vec<usize>> = actual
        .iter()
        .map(|polygon| {
            expected
                .iter()
                .enumerate()
                .filter_map(|(index, candidate)| {
                    cyclic_polygon_matches(polygon, candidate).then_some(index)
                })
                .collect()
        })
        .collect();
    let mut assigned = vec![None; expected.len()];
    let mut visited = vec![false; expected.len()];
    for index in 0..actual.len() {
        visited.fill(false);
        if !assign_polygon(index, &candidates, &mut assigned, &mut visited) {
            return Some(index);
        }
    }
    None
}

fn assign_polygon(
    actual: usize,
    candidates: &[Vec<usize>],
    assigned: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for &index in &candidates[actual] {
        if !std::mem::replace(&mut visited[index], true)
            && assigned[index]
                .is_none_or(|other| assign_polygon(other, candidates, assigned, visited))
        {
            assigned[index] = Some(actual);
            return true;
        }
    }
    false
}

#[test]
fn polygon_matching_reassigns_ambiguous_matches_and_preserves_multiplicity() {
    let origin = [0.0, 0.0, 0.0];
    let near = [1.5e-5, 0.0, 0.0];
    let ambiguous = [0.6e-5, 0.0, 0.0];
    let interior = [1.0, 0.0, 0.0];
    let far = [2.0, 0.0, 0.0];
    let triangle = |point| vec![point, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    assert_eq!(
        unmatched_polygon(
            &[far, ambiguous, origin, far].map(triangle),
            &[origin, near, far, far].map(triangle)
        ),
        None
    );
    assert_eq!(
        unmatched_polygon(
            &[origin, interior, far, far].map(triangle),
            &[origin, interior, interior, far].map(triangle)
        ),
        Some(3)
    );
}

fn separated_quads() -> [Polygon; 2] {
    let left = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let right = left
        .iter()
        .map(|&[coord_x, coord_y, coord_z]| [coord_x + 2.0, coord_y, coord_z])
        .collect();
    [left, right]
}

#[test]
fn polygon_matching_ignores_face_order_and_cyclic_start() {
    let expected = separated_quads();
    let mut actual = expected.clone();
    actual[0].rotate_left(1);
    actual[1].rotate_right(2);
    actual.swap(0, 1);
    assert_eq!(unmatched_polygon(&actual, &expected), None);
}

#[test]
fn polygon_matching_rejects_reversed_winding() {
    let expected = separated_quads();
    let mut actual = expected.clone();
    actual[0][1..].reverse();
    assert_eq!(unmatched_polygon(&actual, &expected), Some(0));
}

#[test]
fn polygon_matching_rejects_rewired_faces_with_the_same_corners() {
    let expected = separated_quads();
    let mut actual = expected.clone();
    let [left, right] = &mut actual;
    std::mem::swap(&mut left[2], &mut right[2]);
    assert_eq!(unmatched_polygon(&actual, &expected), Some(0));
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
        assert!(
            (actual - expected).abs() <= tolerance(expected),
            "{name}: {actual} differs from {expected}"
        );
    }
}

fn tolerance(expected: f64) -> f64 {
    1e-5 * expected.abs().max(1.0)
}

fn bounds_values(bounds: Aabb) -> [f64; 6] {
    let [x, y, z] = bounds.min.to_array().map(f64::from);
    let [a, b, c] = bounds.max.to_array().map(f64::from);
    [x, y, z, a, b, c]
}
