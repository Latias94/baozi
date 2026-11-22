use super::*;
use crate::AttributeDomain::{Corner, Vertex};
use crate::TopologyKind;
use crate::canonical_scene::store::production::NodeLocalId;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures,
};
use crate::canonical_scene::store::typed_storage::{
    StoredAttribute, StoredAttributePayload, StoredAttributeSemantic, StoredLogicalMesh,
    StoredPrimitiveView, StoredTangentConventions, TableRange,
};

#[test]
fn owner_membership_uses_direct_nodes_and_actual_primitive_fields() {
    use PrimitiveAttributeSlot as Slot;
    use StoredAttributeSemantic as Semantic;

    let mut fixtures = GeometryFixtures::new();
    let attributes = [
        (Semantic::Position, Vertex, 3),
        (Semantic::Normal, Vertex, 3),
        (Semantic::Normal, Corner, 3),
        (Semantic::Tangent, Vertex, 4),
        (Semantic::Tangent, Corner, 4),
        (Semantic::Texcoord(0), Vertex, 2),
        (Semantic::Texcoord(2), Vertex, 2),
        (Semantic::Tangent, Vertex, 4),
        (Semantic::Texcoord(0), Vertex, 2),
    ]
    .map(|(semantic, domain, lanes)| StoredAttribute {
        semantic,
        tangent_conventions: (semantic == Semantic::Tangent)
            .then_some(StoredTangentConventions::UNKNOWN),
        source_origin: None,
        domain,
        lanes,
        element_count: 0,
        payload: fixtures.field(StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
            &[],
        ))),
    });
    let mut attributes = attributes.into_iter();
    let primitives = [7, 2, 0].map(|count| {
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
    let counts = ProfileOwnerCounts {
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
    };
    let catalog = ProfileOwnerCatalog::new(&geometry, counts);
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
    let empty_nodes =
        ProfileOwnerCatalog::new(&geometry, ProfileOwnerCounts { nodes: 0, ..counts });
    let owner = ProfileOwner::Node(NodeLocalId::new(0));
    assert!(matches!(
        empty_nodes.normalize(owner),
        Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
    ));
    assert_eq!(
        empty_nodes.normalize(ProfileOwner::SyntheticRoot).unwrap(),
        CanonicalProfileOwner::SyntheticRoot,
    );
    let mut previous = None;
    for (primitive, local, slot) in [
        (0, 0, Slot::Position),
        (0, 1, Slot::Normal(0)),
        (0, 2, Slot::Normal(1)),
        (0, 3, Slot::Tangent(0)),
        (0, 4, Slot::Tangent(1)),
        (0, 5, Slot::Secondary(0)),
        (0, 6, Slot::Secondary(1)),
        (1, 0, Slot::Tangent(0)),
        (1, 1, Slot::Secondary(0)),
    ] {
        let owner = ProfileOwner::Attribute { primitive, local };
        let canonical = CanonicalProfileOwner::Attribute { primitive, local };
        assert_eq!(catalog.normalize(owner).unwrap(), canonical);
        let stored = catalog
            .normalize_metadata(MetadataAuthoringOwner::Entity(owner), 0, 0)
            .unwrap();
        assert_eq!(
            stored,
            StoredMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                primitive,
                local: slot,
            }),
        );
        assert_eq!(
            stored.canonical(&geometry),
            Some(CanonicalMetadataOwner::Entity(canonical)),
        );
        assert!(previous.is_none_or(|previous| previous < stored));
        previous = Some(stored);
    }
    for (primitive, local) in [(0, 7), (1, 2), (2, 0), (3, 0), (u32::MAX, 0), (0, u32::MAX)] {
        let owner = ProfileOwner::Attribute { primitive, local };
        assert!(matches!(
            catalog.normalize(owner),
            Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
        ));
        assert!(matches!(
            catalog.normalize_metadata(MetadataAuthoringOwner::Entity(owner), 0, 0),
            Err(ProfileAuthoringSemanticError::OwnerOutOfRange { owner: actual }) if actual == owner
        ));
    }
    for (primitive, slot) in [
        (0, Slot::Normal(2)),
        (0, Slot::Tangent(2)),
        (0, Slot::Secondary(2)),
        (1, Slot::Position),
    ] {
        let stored = StoredMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
            primitive,
            local: slot,
        });
        assert_eq!(stored.canonical(&geometry), None);
    }
}
