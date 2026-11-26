use std::path::PathBuf;

use baozi::scene::{AttributeDomain, SceneSpace, TangentBasis};
use baozi_asset_consumer::{evaluate, load_for_render};

const MODELS: &[&str] = &[
    "BoxTextured",
    "BoxInterleaved",
    "SimpleMeshes",
    "SimpleSkin",
    "RiggedSimple",
    "AnimatedMorphCube",
    "MorphPrimitivesTest",
    "CesiumMan",
];

fn sample(model: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/upstream/Models")
        .join(model)
        .join("glTF")
        .join(format!("{model}.gltf"))
}

#[test]
fn all_khronos_samples_load_and_prepare_with_default_import_settings() {
    for &model in MODELS {
        let scene =
            load_for_render(sample(model)).unwrap_or_else(|error| panic!("{model}: {error}"));
        assert_eq!(scene.space, SceneSpace::WGPU, "{model}");
        assert!(!scene.mesh_instances.is_empty(), "{model}");
        let draws = evaluate(&scene, None, 0.0)
            .unwrap_or_else(|error| panic!("{model}: {error}"))
            .draws;
        assert!(!draws.is_empty(), "{model}");
        for draw in draws {
            let p = &scene[scene[draw.instance].mesh].primitives[draw.primitive];
            assert!(p.indices.is_some(), "{model}");
            assert_eq!(draw.positions.len(), p.positions.len(), "{model}");
            if let Some(n) = &p.normals {
                assert_eq!(n.domain, AttributeDomain::Vertex, "{model}");
            }
            if let Some(t) = &p.tangents {
                assert_eq!(t.domain, AttributeDomain::Vertex, "{model}");
            }
            if model == "BoxTextured" {
                assert_eq!(p.tangents.as_ref().unwrap().basis, TangentBasis::MikkTSpace);
                assert!(!scene.images.is_empty());
            }
        }
    }
}

#[test]
fn real_skin_and_morph_animations_change_evaluated_world_positions() {
    for model in ["SimpleSkin", "AnimatedMorphCube", "CesiumMan"] {
        let scene = load_for_render(sample(model)).unwrap();
        let end = scene.animations[0].duration;
        let pose = evaluate(&scene, Some(0), 0.0).unwrap();
        let changed = [end * 0.25, end * 0.5, end * 0.75].into_iter().any(|time| {
            evaluate(&scene, Some(0), time)
                .unwrap()
                .draws
                .iter()
                .zip(&pose.draws)
                .any(|(a, b)| a.positions != b.positions)
        });
        assert!(changed, "{model}");
    }
}
