#![cfg(all(feature = "format-gltf", feature = "postprocess"))]

use baozi::{
    Importer, MaterialAssignment, MetadataOwnerRef, SceneLookupError, SourceOriginLookupError,
    ValidatedScene,
    postprocess::{
        NormalOptions, PostProcessControl, PostProcessOutcome, TrianglePreparationOptions,
        prepare_triangles,
    },
};

const SOURCE: &[u8] = br#"{
    "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
    "nodes":[{"mesh":0}], "materials":[{}],
    "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}],
    "bufferViews":[{"buffer":0,"byteLength":36}],
    "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0},{"attributes":{"POSITION":0}}]}]
}"#;

fn default_material(scene: &ValidatedScene) -> baozi::MaterialRef<'_> {
    let mut primitives = scene.meshes().next().unwrap().primitives();
    assert!(matches!(
        primitives.next().unwrap().material_assignment(),
        MaterialAssignment::Authored(_)
    ));
    let primitive = primitives.next().unwrap();
    assert!(primitive.authored_material().is_none());
    let MaterialAssignment::ImplicitDefault(material) = primitive.material_assignment() else {
        panic!("source absence must remain distinguishable after an edit");
    };
    assert_eq!(primitive.effective_material().unwrap().id(), material.id());
    material
}

#[test]
fn selected_edit_preserves_implicit_assignment_without_inventing_a_source() {
    let report = Importer::new()
        .unwrap()
        .read_bytes("materials.gltf", SOURCE)
        .unwrap();
    let (mut scene, import_evidence) = report.into_parts();
    assert_eq!(scene.material_count(), 2);
    let material = default_material(&scene);
    let input_material = material.id();
    let input_owner = material.metadata_owner();
    assert!(scene.source_origin(input_owner).unwrap().is_none());
    let mut targets = Vec::new();
    for primitive in scene.meshes().next().unwrap().primitives() {
        targets.push(primitive.id());
    }
    let report = prepare_triangles(
        &mut scene,
        &targets,
        TrianglePreparationOptions {
            normals: Some(NormalOptions::default()),
            ..TrianglePreparationOptions::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();
    assert!(report.matches_scene(&scene));
    assert!(!import_evidence.matches_scene(&scene));
    let PostProcessOutcome::Geometry(preparation) = report.outcome() else {
        panic!("selected geometry must report its preparation");
    };
    assert_eq!(preparation.reconstructed_primitive_count(), targets.len());
    assert!(matches!(
        scene.material(input_material),
        Err(SceneLookupError::GenerationMismatch { .. })
    ));
    assert!(matches!(
        scene.source_origin(input_owner),
        Err(SourceOriginLookupError::GenerationMismatch { .. })
    ));
    let material = default_material(&scene);
    assert_ne!(material.id(), input_material);
    assert!(
        !scene
            .metadata_entries()
            .any(|entry| entry.owner() == MetadataOwnerRef::Entity(material.metadata_owner()))
    );
    assert!(
        scene
            .source_origin(material.metadata_owner())
            .unwrap()
            .is_none()
    );
}
