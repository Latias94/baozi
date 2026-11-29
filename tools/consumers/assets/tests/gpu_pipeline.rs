use std::path::Path;

use baozi::formats::gltf::VrmMetadata;
use baozi::scene::{AttributeDomain, Scene, SceneSpace, ShadingModel, TopologyKind};
use baozi::{ImportMode, Importer, Pipeline};

#[test]
fn gpu_preset_prepares_the_geometry_of_eight_model_formats() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let assimp = fixtures.join("references/assimp/test/models");
    for (path, mode) in [
        (assimp.join("OBJ/concave_polygon.obj"), ImportMode::Strict),
        (
            assimp.join("PLY/cube_binary_starts_with_nl.ply"),
            ImportMode::Strict,
        ),
        (
            assimp.join("STL/triangle_with_two_solids.stl"),
            ImportMode::Lenient,
        ),
        (assimp.join("3MF/box.3mf"), ImportMode::Strict),
        (assimp.join("FBX/box.fbx"), ImportMode::Strict),
        (
            assimp.join("Collada/cube_triangulate.dae"),
            ImportMode::Strict,
        ),
        (
            fixtures.join("upstream/Models/BoxTextured/glTF/BoxTextured.gltf"),
            ImportMode::Strict,
        ),
        (
            fixtures.join("openusd/pixar-lbs-0.8.usdc"),
            ImportMode::Lenient,
        ),
    ] {
        let name = path.file_name().unwrap().to_str().unwrap();
        let report = gpu_importer(mode)
            .read_file(&path)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_gpu_geometry(&report.scene, name);
    }
}

#[test]
fn gpu_preset_preserves_vrm_projection_and_morph_targets() {
    let json = include_bytes!("../../../../fuzz/corpus/gltf_import/vrm_avatar.gltf");
    let chunk_len = json.len().next_multiple_of(4);
    let container_len = 20 + chunk_len;
    let mut bytes = b"glTF\x02\x00\x00\x00".to_vec();
    bytes.extend(u32::try_from(container_len).unwrap().to_le_bytes());
    bytes.extend(u32::try_from(chunk_len).unwrap().to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(json);
    bytes.resize(container_len, b' ');
    let report = gpu_importer(ImportMode::Strict)
        .read_bytes("avatar.vrm", &bytes)
        .unwrap();
    assert_gpu_geometry(&report.scene, "avatar.vrm");
    assert!(VrmMetadata::from_scene(&report.scene).is_some());
    assert!(!report.scene.meshes[0].morph_targets.is_empty());
}

fn gpu_importer(mode: ImportMode) -> Importer {
    Importer::default()
        .with_mode(mode)
        .with_postprocess(Pipeline::for_gpu(SceneSpace::WGPU))
}

fn assert_gpu_geometry(scene: &Scene, label: &str) {
    scene
        .validate()
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    assert_eq!(scene.space, SceneSpace::WGPU, "{label}");
    let mut triangles = 0;
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        assert_eq!(primitive.topology, TopologyKind::Triangles, "{label}");
        triangles += primitive.face_count();
        assert!(primitive.positions.as_f32().is_some(), "{label}");
        assert_eq!(
            primitive.normals.as_ref().map(|normals| normals.domain),
            Some(AttributeDomain::Vertex),
            "{label}",
        );
        let domains = primitive
            .tangents
            .iter()
            .map(|stream| stream.domain)
            .chain(primitive.bitangents.iter().map(|stream| stream.domain))
            .chain(primitive.texcoords.iter().map(|stream| stream.domain))
            .chain(primitive.colors.iter().map(|stream| stream.domain))
            .chain(
                primitive
                    .custom_attributes
                    .iter()
                    .map(|stream| stream.domain),
            );
        assert!(
            domains
                .into_iter()
                .all(|domain| domain == AttributeDomain::Vertex),
            "{label}"
        );
        if let Some(influences) = &primitive.influences {
            for vertex in 0..primitive.positions.len() {
                let (joints, weights) = influences.row(vertex).unwrap();
                assert!(joints.len() <= 4, "{label}");
                if !weights.is_empty() {
                    assert!(
                        (weights.iter().sum::<f32>() - 1.0).abs() < 1.0e-6,
                        "{label}"
                    );
                }
            }
        }
    }
    assert!(triangles > 0, "{label}");
    assert!(
        scene.materials.iter().all(|material| !matches!(
            material.shading_model,
            ShadingModel::LegacyPhong | ShadingModel::PbrSpecularGlossiness
        )),
        "{label}"
    );
}
