use std::convert::Infallible;

use super::appearance::{AppearanceRows, StoredMaterial};
use super::build::TypedStorageBuildControl;
use super::finite::FiniteScalarPool;
use super::geometry::fixtures::{GeometryFixtureData, GeometryFixtures};
use super::geometry::relations::{GeometryRelationError, geometry_relation_work};
use super::node::build::NodeStorageShape;
use super::node::construction::NodeConstruction;
use super::spatial::construction::SpatialConstruction;
use super::validation::TypedStorageValidationControl;
use super::*;
use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence,
    SpatialAuthoringBatch,
};
use crate::{Mat4, SceneSpace, SceneValidationLimits, SceneValidationWork};

#[derive(Default)]
struct Control {
    completed: usize,
    reject_before: Option<usize>,
    skip_before: Option<usize>,
}

impl TypedStorageValidationControl for Control {
    type Error = ();

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, ()> {
        if self.reject_before == Some(self.completed) {
            return Err(());
        }
        if self.skip_before == Some(self.completed) {
            return Ok(None);
        }
        let value = action();
        self.completed += 1;
        Ok(Some(value))
    }
}

fn geometry() -> GeometryStorage {
    geometry_with(|_| {})
}

fn geometry_with(change: impl FnOnce(&mut GeometryFixtureData)) -> GeometryStorage {
    let mut fixtures = GeometryFixtures::new();
    let mut storage = GeometryFixtureData {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        }],
        primitives: vec![fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 4),
            },
            Some(&[0, 1, 2]),
            None,
        )]
        .into(),
        attributes: vec![
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Position,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 3,
                payload: fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
                )),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Normal,
                domain: AttributeDomain::Corner,
                lanes: 3,
                element_count: 3,
                payload: fixtures.field(StoredAttributePayload::SparseF32 {
                    indices: vec![0, 2],
                    values: FiniteScalarPool::fixture(&[0.0, 0.0, 1.0, 0.0, 1.0, 0.0]),
                    default: FiniteScalarPool::fixture(&[0.0, 0.0, 1.0]),
                }),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::SmoothingGroup,
                domain: AttributeDomain::Face,
                lanes: 1,
                element_count: 1,
                payload: fixtures.field(StoredAttributePayload::DenseU32(vec![7])),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Custom(TextRange(TableRange::new(0, 8))),
                domain: AttributeDomain::Vertex,
                lanes: 1,
                element_count: 3,
                payload: fixtures.field(StoredAttributePayload::DenseF64(
                    FiniteScalarPool::fixture(&[1.0e200, 2.0e200, 3.0e200]),
                )),
            },
        ],
        mesh_instances: vec![StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        }],
        names: b"ply:mass".to_vec(),
    };
    change(&mut storage);
    fixtures.finish(storage).data
}

fn f64_geometry() -> GeometryStorage {
    let mut fixtures = GeometryFixtures::new();
    let values: Vec<_> = (0..41)
        .map(|index| [-0.0, f64::from_bits(1), 16_777_217.0, f64::MAX][index % 4])
        .collect();
    let storage = GeometryFixtureData {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        }],
        primitives: vec![fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 4,
                corner_count: 6,
                face_count: 2,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 4),
            },
            Some(&[0, 1, 2, 0, 2, 3]),
            None,
        )]
        .into(),
        attributes: vec![
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Position,
                tangent_conventions: None,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 4,
                payload: fixtures.field(StoredAttributePayload::DenseF64(
                    FiniteScalarPool::fixture(&values[..12]),
                )),
            },
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Normal,
                tangent_conventions: None,
                domain: AttributeDomain::Corner,
                lanes: 3,
                element_count: 6,
                payload: fixtures.field(StoredAttributePayload::SparseF64 {
                    indices: vec![0, 3],
                    values: FiniteScalarPool::fixture(&values[12..18]),
                    default: FiniteScalarPool::fixture(&values[18..21]),
                }),
            },
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions::UNKNOWN),
                domain: AttributeDomain::Vertex,
                lanes: 4,
                element_count: 4,
                payload: fixtures.field(StoredAttributePayload::SparseF64 {
                    indices: vec![1],
                    values: FiniteScalarPool::fixture(&values[21..25]),
                    default: FiniteScalarPool::fixture(&values[25..29]),
                }),
            },
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Texcoord(0),
                tangent_conventions: None,
                domain: AttributeDomain::Corner,
                lanes: 2,
                element_count: 6,
                payload: fixtures.field(StoredAttributePayload::DenseF64(
                    FiniteScalarPool::fixture(&values[29..]),
                )),
            },
        ],
        mesh_instances: vec![],
        names: vec![],
    };
    fixtures.finish(storage).data
}

/// Actual target rows for geometry relation fixtures, including the synthetic root.
pub(super) fn relation_nodes(count: usize) -> NodeStorage {
    NodeStorage {
        nodes: (0..count)
            .map(|index| StoredNode {
                children: TableRange::new(
                    if index == 0 { 0 } else { count - 1 },
                    if index == 0 { count - 1 } else { 0 },
                ),
                transform: if index == 0 {
                    StoredTransform::Synthetic
                } else {
                    StoredTransform::from_authored(AuthoredTransform::identity_trs())
                },
                name: None,
                camera: None,
                light: None,
            })
            .collect(),
        children: (1..count)
            .map(|index| StoredNodeIndex(index as u32))
            .collect(),
        names: vec![],
    }
}

pub(super) fn relation_appearance(count: usize) -> AppearanceRows {
    AppearanceRows {
        images: vec![],
        samplers: vec![],
        textures: vec![],
        bindings: vec![],
        materials: (0..count)
            .map(|_| StoredMaterial {
                bindings: TableRange::new(0, 0),
                shading: crate::appearance::ShadingModel::Unspecified,
                alpha: crate::appearance::AlphaMode::Opaque,
                double_sided: false,
                factors: crate::appearance::MaterialFactors::default(),
                name: None,
            })
            .collect(),
    }
}

#[test]
fn geometry_relations_borrow_actual_targets_without_allocating_or_changing_scalar_bits() {
    let storage = geometry();
    let nodes = relation_nodes(2);
    let appearance = relation_appearance(0);
    let StoredAttributePayload::DenseF32(positions) = storage.attributes()[0].payload.as_ref()
    else {
        panic!("F32 positions")
    };
    let before = positions.as_ptr();
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            storage.validate_relations(&mut control, &nodes, &appearance),
            Ok(Ok(true))
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(control.completed, 2);
    assert_eq!(geometry_relation_work(&storage), Some(2));
    let StoredAttributePayload::DenseF32(positions) = storage.attributes()[0].payload.as_ref()
    else {
        panic!("F32 positions")
    };
    assert_eq!(positions.as_ptr(), before);
    let StoredAttributePayload::DenseF64(masses) = storage.attributes()[3].payload.as_ref() else {
        panic!("F64 custom values")
    };
    assert_eq!(&masses[..], &[1.0e200, 2.0e200, 3.0e200]);

    let storage = f64_geometry();
    let mut control = Control::default();
    assert_eq!(
        storage.validate_relations(&mut control, &nodes, &appearance),
        Ok(Ok(true))
    );
    assert_eq!(control.completed, 1);
    let StoredAttributePayload::DenseF64(positions) = storage.attributes()[0].payload.as_ref()
    else {
        panic!("F64 positions")
    };
    assert_eq!(positions[0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(positions[1].to_bits(), 1);
    assert_eq!(positions[2].to_bits(), 16_777_217.0_f64.to_bits());
}

#[test]
fn material_assignment_tags_close_against_actual_material_rows_with_typed_coordinates() {
    for assignment in [
        crate::MaterialAssignment::Authored(0),
        crate::MaterialAssignment::ImplicitDefault(0),
    ] {
        let storage = geometry_with(|storage| storage.primitives[0].material = assignment);
        let nodes = relation_nodes(2);
        assert_eq!(
            storage.validate_relations(&mut Control::default(), &nodes, &relation_appearance(0)),
            Ok(Err(GeometryRelationError::Material {
                primitive: 0,
                material: 0,
                appearance_material_count: 0,
            }))
        );
        assert_eq!(
            storage.validate_relations(&mut Control::default(), &nodes, &relation_appearance(1)),
            Ok(Ok(true))
        );
    }
    let storage = geometry();
    assert_eq!(
        storage.validate_relations(
            &mut Control::default(),
            &relation_nodes(2),
            &relation_appearance(0)
        ),
        Ok(Ok(true))
    );
}

#[test]
fn instance_relations_reject_synthetic_root_missing_node_and_missing_mesh() {
    let nodes = relation_nodes(2);
    let appearance = relation_appearance(0);
    for owner in [0, 2] {
        let storage =
            geometry_with(|storage| storage.mesh_instances[0].owner_node = StoredNodeIndex(owner));
        let mut control = Control::default();
        assert_eq!(
            storage.validate_relations(&mut control, &nodes, &appearance),
            Ok(Err(GeometryRelationError::InstanceOwner {
                instance: 0,
                owner,
                node_count: 2,
            }))
        );
        assert_eq!(control.completed, 2);
    }
    let storage =
        geometry_with(|storage| storage.mesh_instances[0].logical_mesh = StoredLogicalMeshIndex(1));
    assert_eq!(
        storage.validate_relations(&mut Control::default(), &nodes, &appearance),
        Ok(Err(GeometryRelationError::InstanceMesh {
            instance: 0,
            logical_mesh: 1,
            logical_mesh_count: 1,
        }))
    );
}

#[test]
fn relation_failures_recover_original_authoring_coordinates_only_on_failure() {
    use crate::canonical_scene::store::production::{
        AuthoringRange, GeometryAuthoringBatch, GeometryAuthoringSemanticError,
        GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
        LogicalMeshLocalId, MaterialLocalId, NodeLocalId, Presence,
    };
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 0),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::ImplicitDefault(MaterialLocalId::new(7)),
            AuthoringRange::new(0, 0),
        ),
    ];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(19),
        LogicalMeshLocalId::new(3),
    )];
    let input: GeometryAuthoringBatch<'_> =
        GeometryAuthoringBatch::new(&[], &primitives, &[], &instances);
    assert!(matches!(
        GeometryRelationError::Material {
            primitive: 1,
            material: 7,
            appearance_material_count: 2,
        }
        .into_authoring(input),
        Some(GeometryAuthoringSemanticError::MaterialOutOfRange {
            primitive: 1,
            material: 7,
            appearance_material_count: 2,
        })
    ));
    assert!(matches!(
        GeometryRelationError::InstanceMesh {
            instance: 0,
            logical_mesh: 3,
            logical_mesh_count: 1,
        }
        .into_authoring(input),
        Some(GeometryAuthoringSemanticError::InstanceMeshOutOfRange {
            instance: 0,
            logical_mesh: 3,
            logical_mesh_count: 1,
        })
    ));
    assert!(matches!(
        GeometryRelationError::InstanceOwner {
            instance: 0,
            owner: 27,
            node_count: 3,
        }
        .into_authoring(input),
        Some(GeometryAuthoringSemanticError::InstanceOwnerOutOfRange {
            instance: 0,
            owner: 19,
            node_count: 2,
        })
    ));
    assert!(
        GeometryRelationError::InstanceOwner {
            instance: 0,
            owner: 0,
            node_count: 3,
        }
        .into_authoring(input)
        .is_none()
    );
}

#[test]
fn every_geometry_relation_action_is_interruptible_before_observation() {
    let storage = geometry();
    let nodes = relation_nodes(2);
    let appearance = relation_appearance(0);
    for completed in 0..geometry_relation_work(&storage).unwrap() as usize {
        let mut control = Control {
            completed: 0,
            reject_before: Some(completed),
            ..Control::default()
        };
        assert_eq!(
            storage.validate_relations(&mut control, &nodes, &appearance),
            Err(())
        );
        assert_eq!(control.completed, completed);
        let mut control = Control {
            skip_before: Some(completed),
            ..Control::default()
        };
        assert_eq!(
            storage.validate_relations(&mut control, &nodes, &appearance),
            Ok(Ok(false))
        );
        assert_eq!(control.completed, completed);
    }
    let storage = geometry_with(|storage| {
        storage.primitives[0].material = crate::MaterialAssignment::Authored(8)
    });
    assert_eq!(
        storage.validate_relations(
            &mut Control {
                reject_before: Some(0),
                ..Control::default()
            },
            &nodes,
            &appearance,
        ),
        Err(())
    );
}

#[test]
fn ordered_typed_children_and_authored_transform_variants_remain_explicit() {
    struct ConstructionControl;

    impl CanonicalAuthoringControl for ConstructionControl {
        type Error = Infallible;
        type Reservation = u64;

        fn poll(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }

        fn run_unit<T>(
            &mut self,
            _: SceneValidationWork,
            mut action: impl FnMut() -> T,
        ) -> Result<T, Self::Error> {
            Ok(action())
        }

        fn reserve_scratch(&mut self, bytes: u64) -> Result<u64, Self::Error> {
            Ok(bytes)
        }

        fn validate_scratch(&mut self, _: &u64) -> Result<(), Self::Error> {
            Ok(())
        }

        fn resize_scratch(&mut self, reservation: &mut u64, bytes: u64) -> Result<(), Self::Error> {
            *reservation = bytes;
            Ok(())
        }
    }

    impl TypedStorageBuildControl for ConstructionControl {
        type Error = Infallible;

        fn run_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
            Ok(action())
        }

        fn run_string_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
            Ok(action())
        }
    }

    let limits = SceneValidationLimits::default();
    let mut control = ConstructionControl;
    let roots = [NodeLocalId::new(1), NodeLocalId::new(0)];
    let source_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(""),
    ];
    let construction = NodeConstruction::compile(
        NodeAuthoringBatch::new(Presence::Present(&roots), &source_nodes),
        limits,
        &mut control,
    )
    .unwrap();
    let spatial = SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        limits,
        &mut control,
    )
    .unwrap()
    .build(&mut control)
    .unwrap()
    .0;
    let (storage, bytes, allocations) = construction.build(&spatial, &mut control).unwrap();
    let shape = NodeStorageShape::for_storage(&storage).unwrap();
    assert_eq!(shape, construction.storage_shape());
    assert_eq!(
        shape
            .capacities()
            .map(|capacity| capacity.desired_capacity()),
        [3, 2, 0]
    );
    assert_eq!(
        shape.canonical_bytes().unwrap(),
        construction.canonical_bytes()
    );
    assert_eq!(
        bytes,
        (storage.nodes.capacity() * std::mem::size_of::<StoredNode>()
            + storage.children.capacity() * std::mem::size_of::<StoredNodeIndex>()) as u64
    );
    assert_eq!(allocations, 2);
    assert_eq!(construction.canonical_index_by_local(), [2, 1]);
    drop(construction);
    assert_eq!(
        storage.roots(),
        Some(&[StoredNodeIndex(1), StoredNodeIndex(2)][..])
    );
    assert!(matches!(
        storage.nodes[0].transform,
        StoredTransform::Synthetic
    ));
    let matrix = storage
        .source_node(0)
        .unwrap()
        .transform
        .authored()
        .unwrap();
    assert_eq!(matrix.authored_matrix(), Some(Mat4::IDENTITY));
    assert!(matrix.authored_trs().is_none());
    let trs = storage
        .source_node(1)
        .unwrap()
        .transform
        .authored()
        .unwrap();
    assert!(trs.authored_matrix().is_none());
    assert!(trs.has_same_authored_bits(AuthoredTransform::identity_trs()));
    assert_eq!(
        storage
            .source_node(0)
            .unwrap()
            .name
            .unwrap()
            .get(&storage.names),
        Some("")
    );
    assert!(storage.source_node(1).unwrap().name.is_none());
    for node in &storage.nodes[1..] {
        assert_eq!(node.children.get(&storage.children), Some(&[][..]));
    }
    assert!(storage.source_node(2).is_none());
    assert!(storage.source_node(usize::MAX).is_none());
}
