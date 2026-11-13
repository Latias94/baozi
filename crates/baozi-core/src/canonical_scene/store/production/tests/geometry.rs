use std::convert::Infallible;

use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{CounterClass, LedgerCause, StoreRuntimeError};

use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::geometry::{
    AuthoringRange, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, LogicalMeshLocalId,
};
use crate::canonical_scene::store::production::{NodeLocalId, Presence};
use crate::canonical_scene::store::typed_storage::geometry::build::{
    GeometryConstruction, GeometryConstructionRejection,
};
use crate::canonical_scene::store::typed_storage::geometry::error::{
    GeometryAuthoringFailure, GeometryAuthoringLimit, GeometryAuthoringSemanticError,
};
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    Dimension, finish_output, fixture_operation,
};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, StoredAttributePayload};
use crate::geometry::TopologyKind;
use crate::{SceneValidationLimits, SceneValidationWork};

mod precision;
mod tangent;

#[derive(Debug, thiserror::Error)]
#[error("geometry measurement interrupted")]
struct MeasureInterrupted;

#[derive(Default)]
struct MeasureControl {
    completed: u64,
    polls: u64,
    deny_before: Option<u64>,
    cancel_on_poll: Option<u64>,
}

impl CanonicalAuthoringControl for MeasureControl {
    type Error = MeasureInterrupted;
    type Reservation = ();

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.polls += 1;
        if self.cancel_on_poll == Some(self.polls) {
            Err(MeasureInterrupted)
        } else {
            Ok(())
        }
    }

    fn run_unit<R>(
        &mut self,
        _: SceneValidationWork,
        mut action: impl FnMut() -> R,
    ) -> Result<R, Self::Error> {
        if self.deny_before == Some(self.completed) {
            return Err(MeasureInterrupted);
        }
        let result = action();
        self.completed += 1;
        Ok(result)
    }

    fn reserve_scratch(&mut self, _: u64) -> Result<(), Self::Error> {
        panic!("geometry measurement must not reserve scratch")
    }
    fn validate_scratch(&mut self, _: &()) -> Result<(), Self::Error> {
        panic!("geometry measurement has no scratch reservation")
    }
    fn resize_scratch(&mut self, _: &mut (), _: u64) -> Result<(), Self::Error> {
        panic!("geometry measurement must not resize scratch")
    }
}

fn measure<'input>(input: GeometryAuthoringBatch<'input>) -> GeometryConstruction<'input> {
    GeometryConstruction::measure(
        input,
        SceneValidationLimits::default(),
        &mut MeasureControl::default(),
    )
    .unwrap()
}

fn build_geometry(
    input: GeometryAuthoringBatch<'_>,
    map: &[u32],
) -> SharedRetainedStorage<GeometryStorage> {
    let construction = measure(input);
    let mut operation = fixture_operation();
    let storage = operation
        .with_output_execution(|execution| construction.retain(execution, map))
        .unwrap();
    finish_output(operation, storage).0
}

fn reject_geometry(
    input: GeometryAuthoringBatch<'_>,
    authored_node_count: usize,
) -> GeometryAuthoringSemanticError {
    let construction = match GeometryConstruction::measure(
        input,
        SceneValidationLimits::default(),
        &mut MeasureControl::default(),
    ) {
        Ok(construction) => construction,
        Err(GeometryAuthoringFailure::Semantic(error)) => return error,
        Err(error) => panic!("unexpected measure control failure: {error}"),
    };
    let map: Vec<_> = (1..=authored_node_count as u32).collect();
    let mut operation = fixture_operation();
    match operation.with_output_execution(|execution| construction.retain(execution, &map)) {
        Err(StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Semantic(
            error,
        ))) => error,
        Err(error) => panic!("expected semantic error, got {error:?}"),
        Ok(_) => panic!("expected checked geometry rejection"),
    }
}

fn reject_nonfinite_geometry(input: GeometryAuthoringBatch<'_>) -> (usize, usize) {
    match reject_geometry(input, 0) {
        GeometryAuthoringSemanticError::NonFiniteAttributeValue { attribute, scalar } => {
            (attribute, scalar)
        }
        error => panic!("expected nonfinite source coordinates, got {error:?}"),
    }
}

fn expected_geometry_bytes(
    rows: [usize; 4],
    scalars: [usize; 4],
    name_bytes: usize,
    topology_owners: usize,
) -> u64 {
    use crate::canonical_scene::store::typed_storage::indices::StoredTopologyPayload;
    use crate::canonical_scene::store::typed_storage::{
        StoredAttribute, StoredLogicalMesh, StoredMeshInstance, StoredPrimitive,
    };
    let field_headers = rows[2] * std::mem::size_of::<StoredAttributePayload>();
    let topology_headers = topology_owners * std::mem::size_of::<StoredTopologyPayload>();
    let rows = rows
        .into_iter()
        .zip([
            std::mem::size_of::<StoredLogicalMesh>(),
            std::mem::size_of::<StoredPrimitive>(),
            std::mem::size_of::<StoredAttribute>(),
            std::mem::size_of::<StoredMeshInstance>(),
        ])
        .map(|(count, width)| count * width)
        .sum::<usize>();
    let scalars = scalars
        .into_iter()
        .zip([4, 8, 4, 4])
        .map(|(count, width)| count * width)
        .sum::<usize>();
    (std::mem::size_of::<GeometryStorage>()
        + field_headers
        + topology_headers
        + rows
        + scalars
        + name_bytes) as u64
}

#[test]
fn f64_custom_attributes_reject_nonfinite_at_checked_writes_in_every_primitive_domain() {
    let positions = [0.0_f32; 9];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for domain in [
        AttributeDomain::Vertex,
        AttributeDomain::Corner,
        AttributeDomain::Face,
    ] {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let values = [1.0, 2.0, invalid];
            let attributes = [
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &positions,
                    Presence::Absent,
                ),
                GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Custom(CustomAttributeSemantic::new("ply:precise").unwrap()),
                    domain,
                    1,
                    &values,
                ),
            ];
            assert_eq!(
                reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                    &meshes,
                    &primitives,
                    &attributes,
                    &[],
                )),
                (1, 2)
            );
        }
    }
}

#[test]
fn f64_custom_attributes_enforce_lanes_shape_and_domain_cardinality() {
    let positions = [0.0_f32; 9];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for (lanes, values) in [
        (0, vec![]),
        (2, vec![1.0; 3]),
        (17, vec![1.0; 51]),
        (1, vec![1.0; 2]),
    ] {
        for domain in [
            AttributeDomain::Vertex,
            AttributeDomain::Corner,
            AttributeDomain::Face,
        ] {
            let attributes = [
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &positions,
                    Presence::Absent,
                ),
                GeometryAttributeAuthoring::f64(
                    AttributeSemantic::Custom(CustomAttributeSemantic::new("ply:precise").unwrap()),
                    domain,
                    lanes,
                    &values,
                ),
            ];
            let error = reject_geometry(
                GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
                0,
            );
            match lanes {
                0 => assert!(matches!(
                    error,
                    GeometryAuthoringSemanticError::ZeroAttributeLanes { attribute: 1 }
                )),
                2 => assert!(matches!(
                    error,
                    GeometryAuthoringSemanticError::AttributeScalarShape {
                        attribute: 1,
                        lanes: 2
                    }
                )),
                17 => assert!(matches!(
                    error,
                    GeometryAuthoringSemanticError::AttributeSchema { attribute: 1 }
                )),
                1 => assert!(
                    matches!(error, GeometryAuthoringSemanticError::AttributeCardinality { attribute: 1, domain: actual_domain, expected: 3, actual: 2 } if actual_domain == domain)
                ),
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn color_payloads_still_reject_integer_scalar_kinds() {
    let values = [0_u32; 4];
    let signed_values = [0_i32; 4];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for domain in [
        AttributeDomain::Vertex,
        AttributeDomain::Corner,
        AttributeDomain::Face,
    ] {
        for attribute in [
            GeometryAttributeAuthoring::u32(AttributeSemantic::Color(0), domain, 4, &values),
            GeometryAttributeAuthoring::sparse_u32(
                AttributeSemantic::Color(0),
                domain,
                4,
                1,
                &[0],
                &values,
                &values,
            ),
            GeometryAttributeAuthoring::i32(AttributeSemantic::Color(0), domain, 4, &signed_values),
            GeometryAttributeAuthoring::sparse_i32(
                AttributeSemantic::Color(0),
                domain,
                4,
                1,
                &[0],
                &signed_values,
                &signed_values,
            ),
        ] {
            assert!(matches!(
                reject_geometry(
                    GeometryAuthoringBatch::new(&meshes, &primitives, &[attribute], &[]),
                    0
                ),
                GeometryAuthoringSemanticError::AttributeSchema { attribute: 0 }
            ));
        }
    }
}

#[test]
fn malformed_indices_topology_and_projection_are_rejected_at_checked_writes() {
    let positions = [0.0_f32, 0.0, 0.0];
    let position = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let mesh = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];

    let bad_index = [1_u32];
    let indexed = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Present(&bad_index),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&mesh, &indexed, &position, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::VertexIndexOutOfRange {
            primitive: 0,
            corner: 0,
            index: 1,
            vertex_count: 1,
        }
    ));

    let incomplete_triangle = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&mesh, &incomplete_triangle, &position, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::ListCornerCount {
            primitive: 0,
            topology: TopologyKind::TriangleList,
            corner_count: 1,
            corners_per_face: 3,
        }
    ));

    let normal_source = [0.0_f32, 0.0, 1.0];
    let bad_projection = [1_u32];
    let projected = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Corner,
            3,
            &normal_source,
            Presence::Present(&bad_projection),
        ),
    ];
    let projected_primitive = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&mesh, &projected_primitive, &projected, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::SourceProjectionOutOfRange {
            attribute: 1,
            element: 0,
            index: 1,
            source_count: 1,
        }
    ));
}

#[test]
fn ordinary_f32_dense_sparse_values_and_defaults_reject_at_checked_writes() {
    let mesh = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let points = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for location in 0..5 {
            let mut values = [0.0_f32; 3];
            let mut default = [0.0_f32; 3];
            if location < 2 {
                values[0] = invalid;
            } else {
                default[0] = invalid;
            }
            let attributes = [match location {
                0 => GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &values,
                    Presence::Absent,
                ),
                1 | 2 => GeometryAttributeAuthoring::sparse_f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    1,
                    &[0],
                    &values,
                    &default,
                ),
                _ => GeometryAttributeAuthoring::sparse_f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    if location == 3 { 0 } else { u32::MAX },
                    &[],
                    &[],
                    &default,
                ),
            }];
            assert_eq!(
                reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                    &mesh,
                    &points,
                    &attributes,
                    &[],
                )),
                (0, if location == 2 { values.len() } else { 0 })
            );
        }
    }
}

#[test]
fn sparse_shape_order_and_defaults_are_rejected_before_publication() {
    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mesh = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitive = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let sparse_indices = [0_u32];
    let sparse_values = [1.0_f32, 0.5, 0.25];
    let short_default = [0.0_f32, 0.0];
    let short_default_attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Color(0),
            AttributeDomain::Face,
            3,
            2,
            &sparse_indices,
            &sparse_values,
            &short_default,
        ),
    ];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&mesh, &primitive, &short_default_attributes, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::SparseDefaultShape {
            attribute: 1,
            lanes: 3,
            actual: 2,
        }
    ));

    let duplicate_indices = [0_u32, 0];
    let duplicate_values = [1.0_f32, 0.5, 0.25, 0.25, 0.5, 1.0];
    let sparse_default = [0.0_f32, 0.0, 0.0];
    let duplicate_attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Color(0),
            AttributeDomain::Face,
            3,
            2,
            &duplicate_indices,
            &duplicate_values,
            &sparse_default,
        ),
    ];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&mesh, &primitive, &duplicate_attributes, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::SparseIndexOrder {
            attribute: 1,
            element: 1,
        }
    ));
}

#[test]
fn empty_geometry_uses_its_actual_header_and_no_measurement_scratch() {
    let bytes = expected_geometry_bytes([0; 4], [0; 4], 0, 0);
    let mut control = MeasureControl::default();
    let construction = GeometryConstruction::measure(
        GeometryAuthoringBatch::empty(),
        SceneValidationLimits::default()
            .with_max_canonical_bytes(bytes)
            .with_max_scratch_bytes(0),
        &mut control,
    )
    .unwrap();
    assert_eq!(construction.canonical_bytes(), bytes);
    assert_eq!(construction.scratch_bytes(), 0);
    let mut operation = fixture_operation();
    let before = operation.account().snapshot();
    let mut storage = None;
    let allocations = allocation_counter::measure(|| {
        storage = Some(
            operation
                .with_output_execution(|execution| construction.retain(execution, &[]))
                .unwrap(),
        );
    });
    let storage = storage.unwrap();
    assert!(storage.as_ref().logical_meshes.is_empty());
    assert!(storage.as_ref().primitives.is_empty());
    assert!(storage.as_ref().primitives.topologies().is_empty());
    assert!(!storage.as_ref().primitives.topologies().has_surfaces());
    assert!(storage.as_ref().attributes.is_empty());
    assert!(storage.as_ref().mesh_instances.is_empty());
    assert!(storage.as_ref().names.is_empty());
    let after = operation.account().snapshot();
    assert_eq!(
        after.live_retained_allocations() - before.live_retained_allocations(),
        1,
    );
    assert_eq!(
        after.live_retained_bytes() - before.live_retained_bytes(),
        allocations.bytes_total,
    );
    assert_eq!(allocations.count_total, 1);
    let (storage, lineage) = finish_output(operation, storage);
    drop((storage, lineage));
    assert!(matches!(
        GeometryConstruction::measure(
            GeometryAuthoringBatch::empty(),
            SceneValidationLimits::default().with_max_canonical_bytes(bytes - 1),
            &mut MeasureControl::default(),
        ),
        Err(GeometryAuthoringFailure::Semantic(GeometryAuthoringSemanticError::LimitExceeded {
            limit: GeometryAuthoringLimit::CanonicalBytes, actual, maximum,
        })) if actual == bytes && maximum + 1 == bytes
    ));
    let mut denied = MeasureControl::default();
    assert!(matches!(
        GeometryConstruction::measure(
            GeometryAuthoringBatch::empty(),
            SceneValidationLimits::default().with_max_work(0),
            &mut denied,
        ),
        Err(GeometryAuthoringFailure::Semantic(
            GeometryAuthoringSemanticError::LimitExceeded {
                limit: GeometryAuthoringLimit::Work,
                ..
            }
        ))
    ));
    assert_eq!(denied.completed, 0);
}

#[test]
fn measure_counts_only_descriptor_lengths_and_write_checks_original_float_values() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)).with_name("mesh")];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let attributes = [GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[1.0, f64::NAN, 2.0],
    )];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let mut measured = MeasureControl::default();
    let construction =
        GeometryConstruction::measure(input, SceneValidationLimits::default(), &mut measured)
            .unwrap();
    // One top-level shape, mesh name length, primitive lengths, and attribute lengths.
    assert_eq!(measured.completed, 4);
    let mut operation = fixture_operation();
    assert!(matches!(
        operation.with_output_execution(|execution| construction.retain(execution, &[])),
        Err(StoreOutputStorageBuildError::Rejected(
            GeometryConstructionRejection::Semantic(
                GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                    attribute: 0,
                    scalar: 1
                }
            )
        ))
    ));
}

#[test]
fn obj_projection_retains_shared_vertices_and_exact_field_and_corner_values() {
    let positions = [-0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let indices = [0, 1, 2, 0, 2, 1];
    let normals = [0.0, -0.0, 1.0, 0.0, 0.0, -1.0];
    let uv = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5, 0.5];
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
            AttributeDomain::Corner,
            3,
            &normals,
            Presence::Present(&[0, 0, 0, 1, 1, 1]),
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            2,
            &uv,
            Presence::Present(&[0, 1, 2, 3, 2, 1]),
        ),
        GeometryAttributeAuthoring::u32(
            AttributeSemantic::SmoothingGroup,
            AttributeDomain::Face,
            1,
            &[1, 0],
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(&indices),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 4),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances),
        &[3, 1, 2],
    );
    let storage = retained.as_ref();
    let primitive = &storage.primitives[0];
    assert!(
        storage
            .primitives
            .topologies()
            .contains(TopologyKind::TriangleList)
    );
    assert!(storage.primitives.topologies().has_surfaces());
    assert!(
        !storage
            .primitives
            .topologies()
            .contains(TopologyKind::Points)
    );
    assert_eq!(
        (
            primitive.vertex_count,
            primitive.corner_count,
            primitive.face_count
        ),
        (3, 6, 2)
    );
    assert_eq!(primitive.indices(), Some(&indices[..]));
    assert_eq!(storage.mesh_instances[0].owner_node.0, 3);
    let StoredAttributePayload::DenseU32(groups) = storage.attributes[3].payload.as_ref() else {
        panic!("face smoothing groups")
    };
    assert_eq!(groups, &[1, 0]);
    let StoredAttributePayload::DenseF32(values) = storage.attributes[1].payload.as_ref() else {
        panic!("projected normal payload")
    };
    let expected = [normals[..3].repeat(3), normals[3..].repeat(3)].concat();
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
    let StoredAttributePayload::DenseF32(values) = storage.attributes[2].payload.as_ref() else {
        panic!("projected UV payload")
    };
    assert_eq!(
        &values[..],
        &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0]
    );
    let StoredAttributePayload::DenseF32(values) = storage.attributes[0].payload.as_ref() else {
        panic!("shared vertex positions")
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        positions.map(f32::to_bits),
    );
}

#[test]
fn complete_projected_source_rejects_discarded_nan_before_selector_lookup() {
    let positions = [0.0_f32; 9];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for scalar in [3, 31, 32, 64, 257] {
        let mut source = [0.0_f32; 258];
        source[scalar] = f32::NAN;
        for projection in [[0, 0, 0], [86, 86, 86]] {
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
                    AttributeDomain::Corner,
                    3,
                    &source,
                    Presence::Present(&projection),
                ),
            ];
            assert_eq!(
                reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                    &meshes,
                    &primitives,
                    &attributes,
                    &[]
                )),
                (1, scalar)
            );
        }
    }
}

#[test]
fn present_empty_projection_qualifies_every_source_scalar_and_retains_no_scalars() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for scalar in [0, 31, 32, 64, 257] {
        let mut source = [0.0_f32; 258];
        source[scalar] = f32::NEG_INFINITY;
        let attributes = [GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Corner,
            3,
            &source,
            Presence::Present(&[]),
        )];
        assert_eq!(
            reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                &meshes,
                &primitives,
                &attributes,
                &[]
            )),
            (0, scalar)
        );
    }
    let source = [1.0_f32; 258];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Normal,
        AttributeDomain::Corner,
        3,
        &source,
        Presence::Present(&[]),
    )];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let construction = measure(input);
    assert_eq!(construction.semantic_cell_count(), 0);
    assert_eq!(
        construction.canonical_bytes(),
        expected_geometry_bytes([1, 1, 1, 0], [0; 4], 0, 0)
    );
    let mut operation = fixture_operation();
    let (storage, completed) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            let storage = construction.retain(execution, &[])?;
            Ok::<
                _,
                StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, Dimension>,
            >((storage, execution.consumed_work()? - before))
        })
        .unwrap();
    let StoredAttributePayload::DenseF32(values) = storage.as_ref().attributes[0].payload.as_ref()
    else {
        panic!("present empty projected field")
    };
    assert!(values.is_empty());
    assert_eq!(storage.as_ref().attributes[0].element_count, 0);
    assert_eq!(storage.as_ref().primitives[0].corner_count, 0);
    assert!(completed >= source.len().div_ceil(32) as u64);
    let (storage, lineage) = finish_output(operation, storage);
    drop((storage, lineage));
}

#[test]
fn work_limits_cover_actual_measure_writes_names_and_complete_projection() {
    let positions = [0.0_f32; 9];
    let normals = [1.0_f32; 303];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)).with_name("模型")];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(&[0, 1, 2]),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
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
            AttributeDomain::Corner,
            3,
            &normals,
            Presence::Present(&[100, 0, 100]),
        ),
    ];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let construction = measure(input);
    let work = construction.construction_work();
    let bytes = expected_geometry_bytes([1, 1, 2, 0], [18, 0, 3, 0], "模型".len(), 1);
    assert_eq!(construction.canonical_bytes(), bytes);
    assert_eq!(construction.entity_count(), 4);
    assert_eq!(
        (construction.edge_count(), construction.reference_count()),
        (3, 3)
    );
    let cells = 21 + "模型".len() as u64;
    let limits = SceneValidationLimits::default()
        .with_max_entities(4)
        .with_max_edges(3)
        .with_max_references(3)
        .with_max_payload_cells(cells)
        .with_max_canonical_bytes(bytes)
        .with_max_work(work)
        .with_max_scratch_bytes(0);
    let mut measured = MeasureControl::default();
    let construction = GeometryConstruction::measure(input, limits, &mut measured).unwrap();
    let mut operation = fixture_operation();
    let (storage, written) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            let storage = construction.retain(execution, &[])?;
            Ok::<
                _,
                StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, Dimension>,
            >((storage, execution.consumed_work()? - before))
        })
        .unwrap();
    // Core's construction limit covers measurement and actual retained writes.
    assert_eq!(measured.completed + written, work);
    let (storage, lineage) = finish_output(operation, storage);
    drop((storage, lineage));
    for (limit, expected) in [
        (
            limits.with_max_entities(3),
            GeometryAuthoringLimit::Entities,
        ),
        (limits.with_max_edges(2), GeometryAuthoringLimit::Edges),
        (
            limits.with_max_references(2),
            GeometryAuthoringLimit::References,
        ),
        (
            limits.with_max_payload_cells(cells - 1),
            GeometryAuthoringLimit::SemanticCells,
        ),
        (
            limits.with_max_canonical_bytes(bytes - 1),
            GeometryAuthoringLimit::CanonicalBytes,
        ),
        (limits.with_max_work(work - 1), GeometryAuthoringLimit::Work),
    ] {
        assert!(
            matches!(GeometryConstruction::measure(input, limit, &mut MeasureControl::default()),
            Err(GeometryAuthoringFailure::Semantic(GeometryAuthoringSemanticError::LimitExceeded { limit, .. })) if limit == expected)
        );
    }
}

#[test]
fn actual_indices_keep_later_primitive_and_corner_coordinates() {
    let positions = [0.0_f32; 9];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
    ];
    let mut indices = [0; 300];
    indices[257] = 3;
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Present(&indices),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(1, 1),
        ),
    ];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::VertexIndexOutOfRange {
            primitive: 1,
            corner: 257,
            index: 3,
            vertex_count: 3
        }
    ));
}

#[test]
fn absent_and_present_empty_indices_keep_different_draw_cardinalities() {
    let positions = [0.0_f32; 9];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
    ];
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&[]),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(1, 1),
        ),
    ];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        &[],
    );
    let storage = retained.as_ref();
    assert!(storage.primitives[0].indices().is_none());
    assert_eq!(storage.primitives[0].face_count, 1);
    assert_eq!(storage.primitives[1].indices(), Some(&[][..]));
    assert_eq!(storage.primitives[1].corner_count, 0);
    assert_eq!(storage.primitives[1].vertex_count, 3);
}

#[test]
fn source_owner_mapping_keeps_original_producer_ids_and_defers_destination_relations() {
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(99)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
    ];
    let input = GeometryAuthoringBatch::new(&[], &[], &[], &instances);
    let retained = build_geometry(input, &[2, 1]);
    let storage = retained.as_ref();
    assert_eq!(storage.mesh_instances[0].owner_node.0, 1);
    assert_eq!(storage.mesh_instances[1].owner_node.0, 2);
    assert_eq!(storage.mesh_instances[0].logical_mesh.0, 99);
    let mut operation = fixture_operation();
    assert!(matches!(
        operation.with_output_execution(|execution| measure(input).retain(execution, &[1])),
        Err(StoreOutputStorageBuildError::Rejected(
            GeometryConstructionRejection::Semantic(
                GeometryAuthoringSemanticError::InstanceOwnerOutOfRange {
                    instance: 0,
                    owner: 1,
                    node_count: 1,
                }
            )
        ))
    ));
}

#[test]
fn missing_position_reconstructs_attempted_vertices_only_on_the_failure_path() {
    let normals = [1.0_f32; 3];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Normal,
        AttributeDomain::Vertex,
        3,
        &normals,
        Presence::Absent,
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    for indices in [Presence::Absent, Presence::Present(&[0, 7][..])] {
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            indices,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let expected = if matches!(indices, Presence::Absent) {
            1
        } else {
            8
        };
        assert!(
            matches!(reject_geometry(GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]), 0),
            GeometryAuthoringSemanticError::MissingPosition { primitive: 0, vertex_count } if vertex_count == expected)
        );
    }
}

#[test]
fn actual_writer_rejects_unowned_ranges_bad_names_and_duplicate_keys() {
    let values = [0.0_f32; 3];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &values,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let mesh = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&[], &primitives, &attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::UnownedPrimitives { unowned: 1 }
    ));
    assert!(matches!(
        reject_geometry(GeometryAuthoringBatch::new(&[], &[], &attributes, &[]), 0),
        GeometryAuthoringSemanticError::UnownedAttributes { unowned: 1 }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(
                &[mesh.with_name("bad\tname")],
                &primitives,
                &attributes,
                &[]
            ),
            0
        ),
        GeometryAuthoringSemanticError::InvalidLogicalMeshName {
            logical_mesh: 0,
            ..
        }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(
                &[GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 0))],
                &primitives,
                &attributes,
                &[]
            ),
            0
        ),
        GeometryAuthoringSemanticError::EmptyLogicalMesh { logical_mesh: 0 }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(
                &[GeometryLogicalMeshAuthoring::new(AuthoringRange::new(1, 1))],
                &primitives,
                &attributes,
                &[]
            ),
            0
        ),
        GeometryAuthoringSemanticError::LogicalMeshRangeOrder {
            logical_mesh: 0,
            expected: 0,
            actual: 1
        }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(
                &[GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))],
                &primitives,
                &attributes,
                &[]
            ),
            0
        ),
        GeometryAuthoringSemanticError::LogicalMeshRangeOutOfBounds {
            logical_mesh: 0,
            primitive_count: 1
        }
    ));
    let wrong_start = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(1, 0),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&[mesh], &wrong_start, &attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::PrimitiveAttributeRangeOrder {
            primitive: 0,
            expected: 0,
            actual: 1
        }
    ));
    let duplicate = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &values,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &values,
            Presence::Absent,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&[mesh], &primitives, &duplicate, &[]),
            0
        ),
        GeometryAuthoringSemanticError::DuplicateAttributeKey {
            primitive: 0,
            attribute: 1
        }
    ));
    let ordered = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(1, 1))];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&ordered, &primitives, &duplicate[..1], &[]),
            0
        ),
        GeometryAuthoringSemanticError::PrimitiveAttributeRangeOutOfBounds {
            primitive: 0,
            attribute_count: 1
        }
    ));
}

#[test]
fn polygon_sum_must_match_the_draw_before_a_primitive_is_attached() {
    let positions = [0.0_f32; 12];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Polygons(&[3]),
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::PolygonCornerCountMismatch {
            primitive: 0,
            boundary_corners: 3,
            corner_count: 4
        }
    ));
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Polygons(&[4]),
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]),
        &[],
    );
    let storage = retained.as_ref();
    assert_eq!(storage.primitives[0].face_count, 1);
    assert_eq!(storage.primitives[0].polygon_face_sizes(), Some(&[4][..]));
}

#[test]
fn material_assignment_presence_and_origin_tags_survive_checked_writing() {
    use crate::canonical_scene::store::production::input::appearance::MaterialLocalId;
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    for assignment in [
        crate::MaterialAssignment::Unspecified,
        crate::MaterialAssignment::Authored(MaterialLocalId::new(u32::MAX)),
        crate::MaterialAssignment::ImplicitDefault(MaterialLocalId::new(u32::MAX)),
    ] {
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            assignment,
            AuthoringRange::new(0, 0),
        )];
        let retained = build_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &[], &[]),
            &[],
        );
        let storage = retained.as_ref();
        assert_eq!(
            storage.primitives[0].material,
            assignment.map(|id| id.index())
        );
    }
}

#[test]
fn build_and_measure_denial_preserve_original_runtime_causes_and_release_storage() {
    let values = [1.0_f32; 3];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &values,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)).with_name("mesh")];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let mut measured = MeasureControl::default();
    let construction =
        GeometryConstruction::measure(input, SceneValidationLimits::default(), &mut measured)
            .unwrap();
    let mut operation = fixture_operation();
    let (storage, written) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            let storage = construction.retain(execution, &[])?;
            Ok::<
                _,
                StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, Dimension>,
            >((storage, execution.consumed_work()? - before))
        })
        .unwrap();
    let (storage, lineage) = finish_output(operation, storage);
    drop((storage, lineage));
    for denied in 0..measured.completed {
        let mut control = MeasureControl {
            deny_before: Some(denied),
            ..MeasureControl::default()
        };
        assert!(matches!(
            GeometryConstruction::measure(input, SceneValidationLimits::default(), &mut control),
            Err(GeometryAuthoringFailure::Control(MeasureInterrupted))
        ));
        assert_eq!(control.completed, denied);
    }
    for denied in 0..written {
        let mut operation = fixture_operation();
        let before = operation.account().snapshot();
        let mut initial_work = 0;
        let mut completed = 0;
        let rejected = operation.with_output_execution(|execution| {
            initial_work = execution.consumed_work()?;
            execution.tighten_remaining_work(denied)?;
            let result = measure(input).retain(execution, &[]);
            completed = execution.consumed_work()? - initial_work;
            result
        });
        assert!(
            matches!(
                &rejected,
                Err(StoreOutputStorageBuildError::Runtime(StoreRuntimeError::Ledger(
                    LedgerCause::LimitExceeded {
                        class: CounterClass::Attempted,
                        dimension: Dimension::Work,
                        value,
                        limit,
                    }
                ))) if *limit == initial_work + denied && value > limit
            ),
            "denied={denied}, completed={completed}, rejection={:?}",
            rejected.as_ref().err()
        );
        assert!(completed <= denied);
        let after = operation.account().snapshot();
        assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            before.live_retained_allocations(),
        );
    }
}
