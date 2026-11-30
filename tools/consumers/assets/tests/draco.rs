#[allow(dead_code)]
#[path = "support/gltf_corpus.rs"]
mod gltf_corpus;

use std::path::Path;

use baozi::eval::quality::analyze_scene_quality;
use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::postprocess::canonical_geometry_hash;
use baozi::scene::{AnimationClipId, AttributeDomain, MeshInstanceId, Primitive, TexcoordValues};
use baozi::{ImportMode, Importer, Scene};

const POSITION_TOLERANCE: f64 = 0.002;

#[test]
fn khronos_draco_matches_the_uncompressed_surfaces() {
    for name in ["Box", "CesiumMan"] {
        let original = gltf_corpus::import_khronos(name);
        let path = gltf_corpus::fixtures()
            .join("upstream/Models")
            .join(name)
            .join("glTF-Draco")
            .join(format!("{name}.gltf"));
        let compressed = read_draco(&path);
        let reference = analyze_scene_quality(&original).unwrap();
        let actual = analyze_scene_quality(&compressed).unwrap();
        assert_eq!(actual.triangle_count, reference.triangle_count, "{name}");
        assert!(
            (actual.surface_area / reference.surface_area - 1.0).abs() < 0.003,
            "{name}: {reference:?} vs {actual:?}"
        );
        if name == "Box" {
            assert_eq!(
                canonical_geometry_hash(&compressed, 1e-5).unwrap(),
                canonical_geometry_hash(&original, 1e-5).unwrap(),
            );
        } else {
            assert_skinned_samples_match(&original, &compressed);
        }
        assert_eq!(original.meshes.len(), compressed.meshes.len(), "{name}");
        for (original, compressed) in original.meshes.iter().zip(&compressed.meshes) {
            assert_eq!(
                original.primitives.len(),
                compressed.primitives.len(),
                "{name}"
            );
            for (original, compressed) in original.primitives.iter().zip(&compressed.primitives) {
                let left =
                    referenced_samples(original, |vertex| original.positions.get_f64(vertex));
                let right =
                    referenced_samples(compressed, |vertex| compressed.positions.get_f64(vertex));
                assert_covered(&left, &right, [POSITION_TOLERANCE; 3], name);
                assert_covered(&right, &left, [POSITION_TOLERANCE; 3], name);
            }
        }
    }
}

fn assert_skinned_samples_match(plain: &Scene, draco: &Scene) {
    assert_eq!(plain.skins, draco.skins);
    assert_eq!(plain.animations, draco.animations);
    let clip = AnimationClipId::new(0);
    let duration = plain[clip].duration;
    let tolerances = [0.003, 0.003, 0.003, 0.04, 0.04, 0.04, 0.002, 0.002];
    for fraction in [0.0, 0.37, 0.73] {
        let time = duration * fraction;
        let left = skinned_samples(plain, clip, time);
        let right = skinned_samples(draco, clip, time);
        let context = format!("CesiumMan at {time:.3} s");
        assert_covered(&left, &right, tolerances, &context);
        assert_covered(&right, &left, tolerances, &context);
    }
}

fn skinned_samples(scene: &Scene, clip: AnimationClipId, time: f64) -> Vec<[f64; 8]> {
    let instance = MeshInstanceId::new(0);
    assert_eq!(scene.mesh_instances.len(), 1);
    let placement = &scene[instance];
    assert!(placement.skin.is_some());
    let primitives = &scene[placement.mesh].primitives;
    assert_eq!(primitives.len(), 1);
    let primitive = &primitives[0];
    let channel = &primitive.texcoords[0];
    assert_eq!(channel.domain, AttributeDomain::Vertex);
    let TexcoordValues::Vec2(uvs) = &channel.values else {
        panic!("CesiumMan must have 2D UVs");
    };
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(scene, clip, time, &mut pose)
        .unwrap();
    let mut result = EvaluatedPrimitive::default();
    evaluator
        .deform_primitive(scene, &pose, instance, 0, &mut result)
        .unwrap();
    let normals = result.normals().unwrap();
    referenced_samples(primitive, |vertex| {
        let [x, y, z] = result.positions[vertex];
        let [nx, ny, nz] = normals[vertex];
        let [u, v] = uvs[vertex];
        [x, y, z, nx, ny, nz, u, v].map(f64::from)
    })
}

fn read_draco(path: &Path) -> Scene {
    let strict = Importer::default().with_mode(ImportMode::Strict);
    let error = strict.read_file(path).unwrap_err();
    assert!(error.to_string().contains("min/max disagrees"), "{error}");
    let report = strict
        .with_mode(ImportMode::Lenient)
        .read_file(path)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-draco-accessor-bounds"),
        "{:?}",
        report.diagnostics
    );
    report.scene
}

fn referenced_samples<const N: usize>(
    primitive: &Primitive,
    sample: impl Fn(usize) -> [f64; N],
) -> Vec<[f64; N]> {
    let mut rows = (0..primitive.corner_count())
        .map(|corner| sample(primitive.vertex_index(corner)))
        .collect::<Vec<_>>();
    rows.sort_unstable_by(|left, right| {
        left.iter()
            .zip(right)
            .find_map(|(left, right)| {
                let order = left.total_cmp(right);
                (!order.is_eq()).then_some(order)
            })
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows.dedup();
    rows
}

fn assert_covered<const N: usize>(
    points: &[[f64; N]],
    reference: &[[f64; N]],
    tolerance: [f64; N],
    context: &str,
) {
    for point in points {
        let start = reference.partition_point(|ref_point| ref_point[0] < point[0] - tolerance[0]);
        assert!(
            reference[start..]
                .iter()
                .take_while(|ref_point| ref_point[0] <= point[0] + tolerance[0])
                .any(|ref_point| point
                    .iter()
                    .zip(ref_point)
                    .zip(tolerance)
                    .all(|((left, right), tolerance)| (left - right).abs() <= tolerance)),
            "{context}: no reference sample near {point:?}"
        );
    }
}
