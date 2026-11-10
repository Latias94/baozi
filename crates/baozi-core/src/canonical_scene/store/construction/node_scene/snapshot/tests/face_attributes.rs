use super::*;
use crate::{AttributeData, AttributeElement, AttributeSemanticRef, ValidatedScene};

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

fn color_scene(
    account: &PhysicalStorageAccount,
    domain: AttributeDomain,
    lanes: u8,
    sparse: bool,
    color: [f64; 4],
) -> NodeSceneSuccessParts {
    let count = if domain == AttributeDomain::Face {
        1
    } else {
        3
    };
    let values = color[..usize::from(lanes)].repeat(count);
    let color = if sparse {
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Color(0),
            domain,
            lanes,
            count as u32,
            &[0],
            &values[..usize::from(lanes)],
            &values[..usize::from(lanes)],
        )
    } else {
        GeometryAttributeAuthoring::f64(AttributeSemantic::Color(0), domain, lanes, &values)
    };
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[0.0; 9],
            Presence::Absent,
        ),
        color,
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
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
fn color_f64_rgb_rgba_reaches_owned_readers_and_bit_sensitive_snapshots_in_all_domains() {
    let factory = factory();
    let account = account(&factory);
    let color = [
        -0.0,
        f64::from_bits(0x3fb9_9999_9999_9999),
        f64::from_bits(0x3fb9_9999_9999_999b),
        1.0,
    ];
    for domain in [
        AttributeDomain::Vertex,
        AttributeDomain::Corner,
        AttributeDomain::Face,
    ] {
        for lanes in [3, 4] {
            for sparse in [false, true] {
                let parts = color_scene(&account, domain, lanes, sparse, color);
                let full =
                    capture_node_scene(&parts.scene, snapshot_limits(16_384, 64), None).unwrap();
                let bounded =
                    capture_node_scene(&parts.scene, snapshot_limits(0, 0), None).unwrap();
                assert_eq!(full.digest, bounded.digest);
                assert!(
                    full.preview
                        .text
                        .contains(&format!("scalar=f64 lanes={lanes}"))
                );
                let scene = ValidatedScene::from_node_scene(parts.scene);
                let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
                let attribute = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                assert_eq!(
                    matches!(attribute.data(), AttributeData::SparseF64 { .. }),
                    sparse
                );
                for element in 0..attribute.len() {
                    let Some(AttributeElement::F64(actual)) = attribute.element(element) else {
                        panic!("Color must retain its authored F64 width");
                    };
                    assert_eq!(
                        actual.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                        color[..usize::from(lanes)]
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
    let mut digests = Vec::new();
    for (zero, near) in [(-0.0, color[1]), (0.0, color[1]), (-0.0, color[2])] {
        let parts = color_scene(
            &account,
            AttributeDomain::Face,
            4,
            true,
            [zero, near, color[2], 1.0],
        );
        let snapshot = capture_node_scene(&parts.scene, snapshot_limits(0, 0), None).unwrap();
        assert!(!digests.contains(&snapshot.digest));
        digests.push(snapshot.digest);
    }
}
