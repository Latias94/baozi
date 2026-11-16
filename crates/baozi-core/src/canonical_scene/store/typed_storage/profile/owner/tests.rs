use super::*;
use crate::canonical_scene::store::production::NodeLocalId;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures,
};
use crate::canonical_scene::store::typed_storage::{
    StoredAttribute, StoredAttributePayload, StoredAttributeSemantic, StoredLogicalMesh,
    StoredPrimitiveView, TableRange,
};
use crate::{AttributeDomain, TopologyKind};

#[test]
fn owner_membership_uses_direct_nodes_and_actual_primitive_fields() {
    let mut fixtures = GeometryFixtures::new();
    let attributes = [
        StoredAttributeSemantic::Position,
        StoredAttributeSemantic::Normal,
        StoredAttributeSemantic::Position,
    ]
    .map(|semantic| StoredAttribute {
        semantic,
        tangent_conventions: None,
        source_origin: None,
        domain: AttributeDomain::Vertex,
        lanes: 3,
        element_count: 0,
        payload: fixtures.field(StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
            &[],
        ))),
    });
    let mut attributes = attributes.into_iter();
    let primitives = [2, 1, 0].map(|count| {
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Points,
                vertex_count: 0,
                corner_count: 0,
                face_count: 0,
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            None,
            attributes.by_ref().take(count).collect(),
            Vec::new(),
        )
    });
    let geometry = fixtures.finish(GeometryFixtureData {
        logical_meshes: vec![
            StoredLogicalMesh {
                primitives: TableRange::new(0, 1),
                name: None,
            },
            StoredLogicalMesh {
                primitives: TableRange::new(1, 2),
                name: None,
            },
        ],
        primitives: Vec::from(primitives),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    });
    let layout = ProfileOwnerLayout::try_new(ProfileOwnerCounts {
        nodes: 3,
        cameras: 0,
        lights: 0,
        images: 0,
        samplers: 0,
        textures: 0,
        texture_bindings: 0,
        materials: 0,
        logical_meshes: 2,
        primitives: 3,
        mesh_instances: 0,
        skins: 0,
        morph_definitions: 0,
        morph_deltas: 0,
        animation_clips: 0,
        animation_channels: 0,
    })
    .unwrap();
    let catalog = ProfileOwnerCatalog::new(&geometry, layout);
    for (local, stored) in [(0, 1), (1, 2), (2, 3)] {
        assert_eq!(
            catalog
                .normalize(ProfileOwner::Node(NodeLocalId::new(local)))
                .unwrap(),
            CanonicalProfileOwner::Node(stored),
        );
    }
    for local in [3, u32::MAX] {
        let owner = ProfileOwner::Node(NodeLocalId::new(local));
        assert!(matches!(
            catalog.normalize(owner),
            Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
        ));
    }
    let empty_nodes = ProfileOwnerCatalog::new(
        &geometry,
        ProfileOwnerLayout::try_new(ProfileOwnerCounts {
            nodes: 0,
            ..layout.counts
        })
        .unwrap(),
    );
    let owner = ProfileOwner::Node(NodeLocalId::new(0));
    assert!(matches!(
        empty_nodes.normalize(owner),
        Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
    ));
    assert_eq!(
        empty_nodes.normalize(ProfileOwner::SyntheticRoot).unwrap(),
        CanonicalProfileOwner::SyntheticRoot,
    );
    for (primitive, local) in [(0, 0), (0, 1), (1, 0)] {
        assert_eq!(
            catalog
                .normalize(ProfileOwner::Attribute { primitive, local })
                .unwrap(),
            CanonicalProfileOwner::Attribute { primitive, local },
        );
    }
    for (primitive, local) in [
        (0, 2),
        (1, 1),
        (1, 2),
        (2, 0),
        (3, 0),
        (u32::MAX, 0),
        (0, u32::MAX),
    ] {
        let owner = ProfileOwner::Attribute { primitive, local };
        assert!(matches!(
            catalog.normalize(owner),
            Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
        ));
    }
}
