use super::*;
use crate::{AttributeElement, AttributeSemanticRef, ValidatedScene};

fn build_face_scene(account: &PhysicalStorageAccount, key: &str, z: f32) -> NodeSceneSuccessParts {
    let positions = [0.0_f32; 18];
    let normals = [-0.0_f32, 0.0, z, 0.0, -0.0, -4.0];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Face,
            3,
            &normals,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::i32(
            AttributeSemantic::Custom(CustomAttributeSemantic::new(key).unwrap()),
            AttributeDomain::Face,
            1,
            &[i32::MIN, i32::MAX],
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    build_scene_with_geometry(
        account,
        &[],
        &[],
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
    )
}

#[test]
fn authored_f32_face_normals_and_exact_custom_keys_reach_readers_and_snapshot_identity() {
    let factory = factory();
    let account = account(&factory);
    let mut digests = Vec::new();
    for key in ["gltf:_TEMPERATURE", "gltf:_temperature", "gltf:Temperature"] {
        let parts = build_face_scene(&account, key, 2.0);
        let snapshot = capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None).unwrap();
        assert!(snapshot.preview.text.contains(key));
        digests.push(snapshot.digest);
        let scene = ValidatedScene::from_node_scene(parts.scene);
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let normal = primitive.normals(AttributeDomain::Face).unwrap();
        assert_eq!(normal.len(), 2);
        let Some(AttributeElement::F32(first)) = normal.element(0) else {
            panic!("source F32 Face normal");
        };
        assert_eq!(
            first.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [0x8000_0000, 0, 0x4000_0000]
        );
        assert_eq!(
            normal.element(1),
            Some(AttributeElement::F32(&[0.0, -0.0, -4.0]))
        );
        let custom = primitive
            .attribute(AttributeSemanticRef::Custom(key), AttributeDomain::Face)
            .unwrap();
        assert_eq!(custom.semantic().namespace(), Some("gltf"));
        assert_eq!(custom.element(0), Some(AttributeElement::I32(&[i32::MIN])));
        assert_eq!(custom.element(1), Some(AttributeElement::I32(&[i32::MAX])));
    }
    assert_ne!(digests[0], digests[1]);
    assert_ne!(digests[0], digests[2]);
    assert_ne!(digests[1], digests[2]);
    let changed = build_face_scene(&account, "gltf:_TEMPERATURE", 3.0);
    assert_ne!(
        digests[0],
        capture_node_scene(&changed.scene, snapshot_limits(0, 0), None)
            .unwrap()
            .digest
    );
}
