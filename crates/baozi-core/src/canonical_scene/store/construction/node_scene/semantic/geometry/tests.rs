use super::*;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures,
};
use crate::canonical_scene::store::typed_storage::{
    StoredAttribute, StoredLogicalMesh, StoredPrimitiveView, TableRange,
};

#[test]
fn empty_primitive_attribute_reads_remain_cancellable_and_resume_at_the_later_field() {
    let mut fixtures = GeometryFixtures::new();
    let mut primitives = Vec::new();
    for _ in 0..129 {
        primitives.push(fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Points,
                vertex_count: 0,
                corner_count: 0,
                face_count: 0,
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            None,
            Vec::new(),
            Vec::new(),
        ));
    }
    let payload = fixtures.field(StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(
        &[-0.0, 1.0, 2.0],
    )));
    primitives.push(fixtures.primitive(
        StoredPrimitiveView {
            topology: TopologyKind::Points,
            vertex_count: 1,
            corner_count: 1,
            face_count: 1,
            material: crate::MaterialAssignment::Unspecified,
        },
        None,
        None,
        vec![StoredAttribute {
            semantic: StoredAttributeSemantic::Position,
            tangent_conventions: None,
            source_origin: None,
            domain: AttributeDomain::Vertex,
            lanes: 3,
            element_count: 1,
            payload,
        }],
        Vec::new(),
    ));
    let storage = fixtures.finish(GeometryFixtureData {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, primitives.len()),
            name: None,
        }],
        primitives,
        mesh_instances: Vec::new(),
        names: Vec::new(),
    });
    let mut cursor = NodeSceneGeometryTables::new(&storage).into_cursor();
    while cursor.next_logical_mesh().unwrap().is_some() {}
    while cursor.next_primitive().unwrap().is_some() {}
    let mut visits = 0;
    let rejected = cursor.next_attribute(|| {
        visits += 1;
        if visits == 2 {
            Err(invariant("empty primitive read denied"))
        } else {
            Ok(())
        }
    });
    assert!(matches!(rejected, Err(error) if error.reason() == "empty primitive read denied"));
    assert_eq!(visits, 2);
    let attribute = cursor
        .next_attribute::<super::super::NodeSceneSemanticError>(|| Ok(()))
        .unwrap()
        .unwrap();
    assert_eq!(attribute.source_index(), 0);
    assert_eq!(
        attribute.semantic(),
        NodeSceneGeometryAttributeSemantic::Position
    );
    assert_eq!(attribute.element_count(), 1);
    assert_eq!(attribute.scalar_kind(), NodeSceneGeometryScalarKind::F64);
    assert!(
        cursor
            .next_attribute::<super::super::NodeSceneSemanticError>(|| Ok(()))
            .unwrap()
            .is_none()
    );
    while cursor.next_mesh_instance().unwrap().is_some() {}
    cursor.finish().unwrap();
}
