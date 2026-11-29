#[allow(dead_code)]
#[path = "support/gltf_corpus.rs"]
mod gltf_corpus;

use std::path::Path;

use baozi::eval::quality::analyze_scene_quality;
use baozi::postprocess::canonical_geometry_hash;
use baozi::scene::Primitive;
use baozi::{ImportMode, Importer};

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
        }
        for (original, compressed) in original.meshes.iter().zip(&compressed.meshes) {
            for (original, compressed) in original.primitives.iter().zip(&compressed.primitives) {
                let left = referenced_points(original);
                let right = referenced_points(compressed);
                assert_covered(&left, &right);
                assert_covered(&right, &left);
            }
        }
    }
}

fn read_draco(path: &Path) -> baozi::Scene {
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

fn referenced_points(primitive: &Primitive) -> Vec<[f64; 3]> {
    let mut rows = (0..primitive.corner_count())
        .map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)))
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

fn assert_covered(points: &[[f64; 3]], reference: &[[f64; 3]]) {
    for point in points {
        let start =
            reference.partition_point(|ref_point| ref_point[0] < point[0] - POSITION_TOLERANCE);
        assert!(
            reference[start..]
                .iter()
                .take_while(|ref_point| { ref_point[0] <= point[0] + POSITION_TOLERANCE })
                .any(|ref_point| point
                    .iter()
                    .zip(ref_point)
                    .all(|(a, b)| (a - b).abs() <= POSITION_TOLERANCE)),
            "no reference vertex near {point:?}"
        );
    }
}
