use std::convert::Infallible;

use baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError;
use baozi_operation::{CounterClass, LedgerCause, StoreRuntimeError};

use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::geometry::{
    AuthoringRange, GeometryAttributeAuthoring, GeometryAttributeLocalId, GeometryAuthoringBatch,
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
    Dimension, finish_output, fixture_operation, fixture_operation_with_work,
};
use crate::canonical_scene::store::typed_storage::{GeometryStorage, StoredAttributePayload};
use crate::geometry::TopologyKind;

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

    fn run_unit<R>(&mut self, mut action: impl FnMut() -> R) -> Result<R, Self::Error> {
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

fn measure<'rows, 'input>(
    input: GeometryAuthoringBatch<'rows, 'input>,
) -> GeometryConstruction<'rows, 'input> {
    GeometryConstruction::measure(
        input,
        SceneValidationLimits::default(),
        &mut MeasureControl::default(),
    )
    .unwrap()
}

fn build_geometry(
    input: GeometryAuthoringBatch<'_, '_>,
    authored_node_count: usize,
) -> GeometryStorage {
    let construction = measure(input);
    let mut operation = fixture_operation();
    let storage = operation
        .with_output_execution(|execution| {
            execution
                .with_output_storage(|storage| construction.retain(storage, authored_node_count))
        })
        .unwrap();
    finish_output(operation, storage)
}

fn reject_geometry(
    input: GeometryAuthoringBatch<'_, '_>,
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
    let mut operation = fixture_operation();
    match operation.with_output_execution(|execution| {
        execution.with_output_storage(|storage| construction.retain(storage, authored_node_count))
    }) {
        Err(StoreOutputStorageBuildError::Rejected(GeometryConstructionRejection::Semantic(
            error,
        ))) => error,
        Err(error) => panic!("expected semantic error, got {error:?}"),
        Ok(_) => panic!("expected checked geometry rejection"),
    }
}

fn reject_nonfinite_geometry(input: GeometryAuthoringBatch<'_, '_>) -> (usize, usize) {
    match reject_geometry(input, 0) {
        GeometryAuthoringSemanticError::NonFiniteAttributeValue { attribute, scalar } => {
            (attribute, scalar)
        }
        error => panic!("expected nonfinite source coordinates, got {error:?}"),
    }
}

#[test]
fn direct_attribute_references_reject_invalid_targets_without_reading_sources() {
    let reads = std::cell::Cell::new(0);
    let reader = |_: usize, destination: &mut [f32]| {
        reads.set(reads.get() + 1);
        destination.fill(0.0);
        Ok::<_, Infallible>(destination.len())
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    for (consumer, target) in [(0, 0), (0, 1), (0, u32::MAX), (1, 1), (1, 2), (2, 1)] {
        let mut attributes = [
            if consumer == 0 {
                GeometryAttributeAuthoring::shared(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    GeometryAttributeLocalId::new(target),
                )
            } else {
                GeometryAttributeAuthoring::f32_source(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    1,
                    &reader,
                )
            },
            GeometryAttributeAuthoring::shared(
                AttributeSemantic::Normal,
                AttributeDomain::Vertex,
                GeometryAttributeLocalId::new(if consumer == 1 { target } else { 0 }),
            ),
            GeometryAttributeAuthoring::shared(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Vertex,
                GeometryAttributeLocalId::new(if consumer == 2 { target } else { 0 }),
            ),
        ];
        assert!(matches!(
            GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default(),
                &mut MeasureControl::default(),
            ),
            Err(GeometryAuthoringFailure::Semantic(
                GeometryAuthoringSemanticError::AttributeReference { attribute, target: actual }
            )) if attribute == consumer && actual == target
        ));
    }
    assert_eq!(reads.get(), 0);
}

#[test]
fn shared_attributes_keep_the_consumers_schema_and_cardinality() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for (semantic, domain) in [
        (AttributeSemantic::Normal, AttributeDomain::Face),
        (AttributeSemantic::Tangent, AttributeDomain::Vertex),
        (AttributeSemantic::Color(0), AttributeDomain::Face),
    ] {
        let mut attributes = [
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &[0.0; 9],
            ),
            GeometryAttributeAuthoring::shared(semantic, domain, GeometryAttributeLocalId::new(0)),
        ];
        let error = reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            0,
        );
        if domain == AttributeDomain::Face {
            assert!(matches!(
                error,
                GeometryAuthoringSemanticError::AttributeCardinality {
                    attribute: 1,
                    domain: AttributeDomain::Face,
                    expected: 1,
                    actual: 3,
                }
            ));
        } else {
            assert!(matches!(
                error,
                GeometryAuthoringSemanticError::AttributeSchema { attribute: 1 }
            ));
        }
    }
}

#[test]
fn shared_projected_f32_keeps_the_definitions_projection_checks_on_each_consumer() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let projected_values = [-0.0, 1.0, 2.0, f32::from_bits(1)];
    for projected_domain in [AttributeDomain::Vertex, AttributeDomain::Corner] {
        let primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 2),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(2, 2),
            ),
        ];
        let mut attributes = [
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &[0.0; 6],
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Corner,
                2,
                &projected_values,
                Presence::Present(&[1, 0]),
            ),
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &[0.0; 9],
            ),
            GeometryAttributeAuthoring::shared(
                AttributeSemantic::Texcoord(0),
                projected_domain,
                GeometryAttributeLocalId::new(1),
            ),
        ];
        let error = reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            0,
        );
        if projected_domain == AttributeDomain::Vertex {
            assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SourceProjectionDomain { attribute: 3 }
            ));
        } else {
            assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SourceProjectionCardinality {
                    attribute: 3,
                    expected: 3,
                    actual: 2,
                }
            ));
        }
    }
}

#[test]
fn sharing_measurement_stays_allocation_free_and_counts_each_logical_payload() {
    let reads = std::cell::Cell::new(0);
    let reader = |_: usize, destination: &mut [f32]| {
        reads.set(reads.get() + 1);
        destination.fill(0.0);
        Ok::<_, Infallible>(destination.len())
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let mut attributes = [
        GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1,
            &reader,
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(0),
        ),
    ];
    let allocations = allocation_counter::measure(|| {
        let construction = GeometryConstruction::measure(
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            SceneValidationLimits::default().with_max_payload_cells(6),
            &mut MeasureControl::default(),
        )
        .unwrap();
        assert_eq!(construction.entity_count(), 4);
        assert_eq!(construction.edge_count(), 3);
        assert_eq!(construction.reference_count(), 3);
        assert_eq!(construction.semantic_cell_count(), 6);
        assert!(matches!(
            GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default().with_max_payload_cells(5),
                &mut MeasureControl::default(),
            ),
            Err(GeometryAuthoringFailure::Semantic(
                GeometryAuthoringSemanticError::LimitExceeded {
                    limit: GeometryAuthoringLimit::SemanticCells,
                    actual: 6,
                    maximum: 5,
                }
            ))
        ));
        assert!(matches!(
            GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default().with_max_scratch_bytes(0),
                &mut MeasureControl::default(),
            ),
            Err(GeometryAuthoringFailure::Semantic(
                GeometryAuthoringSemanticError::LimitExceeded {
                    limit: GeometryAuthoringLimit::ScratchBytes,
                    actual,
                    maximum: 0,
                }
            )) if actual > 0
        ));
    });
    assert_eq!(reads.get(), 0);
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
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
            let mut attributes = [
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
                    &mut attributes,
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
            let mut attributes = [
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
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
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
                    GeometryAuthoringBatch::new(&meshes, &primitives, &mut [attribute], &[]),
                    0
                ),
                GeometryAuthoringSemanticError::AttributeSchema { attribute: 0 }
            ));
        }
    }
}

#[test]
fn smoothing_vertex_requires_dense_vertex_u32_triples() {
    let semantic = AttributeSemantic::SmoothingVertex;
    let values = [0, 0, 1];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for attribute in [
        GeometryAttributeAuthoring::u32(semantic.clone(), AttributeDomain::Corner, 3, &values),
        GeometryAttributeAuthoring::u32(semantic.clone(), AttributeDomain::Vertex, 1, &[0]),
        GeometryAttributeAuthoring::f32(
            semantic.clone(),
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 1.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_u32(
            semantic,
            AttributeDomain::Vertex,
            3,
            1,
            &[0],
            &values,
            &values,
        ),
    ] {
        assert!(matches!(
            reject_geometry(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut [attribute], &[]),
                0
            ),
            GeometryAuthoringSemanticError::AttributeSchema { attribute: 0 }
        ));
    }
}

#[test]
fn malformed_indices_topology_and_projection_are_rejected_at_checked_writes() {
    let positions = [0.0_f32, 0.0, 0.0];
    let mut position = [GeometryAttributeAuthoring::f32(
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
            GeometryAuthoringBatch::new(&mesh, &indexed, &mut position, &[]),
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
            GeometryAuthoringBatch::new(&mesh, &incomplete_triangle, &mut position, &[]),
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
    let mut projected = [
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
            GeometryAuthoringBatch::new(&mesh, &projected_primitive, &mut projected, &[]),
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
            let mut attributes = [match location {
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
                    &mut attributes,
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
    let mut short_default_attributes = [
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
            GeometryAuthoringBatch::new(&mesh, &primitive, &mut short_default_attributes, &[]),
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
    let mut duplicate_attributes = [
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
            GeometryAuthoringBatch::new(&mesh, &primitive, &mut duplicate_attributes, &[]),
            0,
        ),
        GeometryAuthoringSemanticError::SparseIndexOrder {
            attribute: 1,
            element: 1,
        }
    ));
}

#[test]
fn empty_geometry_allocates_no_backing_and_has_no_measurement_scratch() {
    let mut control = MeasureControl::default();
    let construction = GeometryConstruction::measure(
        GeometryAuthoringBatch::empty(),
        SceneValidationLimits::default().with_max_scratch_bytes(0),
        &mut control,
    )
    .unwrap();
    let mut operation = fixture_operation();

    let mut storage = None;
    let allocations = allocation_counter::measure(|| {
        storage = Some(
            operation
                .with_output_execution(|execution| {
                    execution.with_output_storage(|storage| construction.retain(storage, 0))
                })
                .unwrap(),
        );
    });
    let storage = storage.unwrap();
    assert!(storage.as_ref().logical_meshes().is_empty());
    assert!(storage.as_ref().primitives().is_empty());
    assert!(storage.as_ref().primitives().topologies().is_empty());
    assert!(!storage.as_ref().primitives().topologies().has_surfaces());
    assert_eq!(storage.as_ref().attribute_count(), 0);
    assert!(storage.as_ref().mesh_instances().is_empty());
    assert!(storage.as_ref().names().is_empty());

    assert_eq!(allocations.count_total, 0);
    let storage = finish_output(operation, storage);
    drop(storage);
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
    let mut attributes = [GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[1.0, f64::NAN, 2.0],
    )];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
    let mut measured = MeasureControl::default();
    let construction =
        GeometryConstruction::measure(input, SceneValidationLimits::default(), &mut measured)
            .unwrap();
    // Shape, mesh name, primitive lengths, and the attribute declaration.
    assert_eq!(measured.completed, 4);
    let mut operation = fixture_operation();
    assert!(matches!(
        operation
            .with_output_execution(|execution| execution
                .with_output_storage(|storage| construction.retain(storage, 0))),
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
    let mut attributes = [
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
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
        3,
    );
    let storage = &retained;
    let primitive = &storage.primitives()[0];
    assert!(
        storage
            .primitives()
            .topologies()
            .contains(TopologyKind::TriangleList)
    );
    assert!(storage.primitives().topologies().has_surfaces());
    assert!(
        !storage
            .primitives()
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
    assert_eq!(storage.mesh_instances()[0].owner_node.0, 1);
    let StoredAttributePayload::DenseU32(groups) = storage.primitives()[0]
        .attributes()
        .get(3)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("face smoothing groups")
    };
    assert_eq!(groups, &[1, 0]);
    let StoredAttributePayload::DenseF32(values) = storage.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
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
    let StoredAttributePayload::DenseF32(values) = storage.primitives()[0]
        .attributes()
        .get(2)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("projected UV payload")
    };
    assert_eq!(
        &values[..],
        &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5, 0.5, 0.0, 1.0, 1.0, 0.0]
    );
    let StoredAttributePayload::DenseF32(values) = storage.primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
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
            let mut attributes = [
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
                    &mut attributes,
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
        let mut attributes = [GeometryAttributeAuthoring::f32(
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
                &mut attributes,
                &[]
            )),
            (0, scalar)
        );
    }
    let source = [1.0_f32; 258];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Normal,
        AttributeDomain::Corner,
        3,
        &source,
        Presence::Present(&[]),
    )];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
    let construction = measure(input);
    assert_eq!(construction.semantic_cell_count(), 0);
    let mut operation = fixture_operation();
    let (storage, completed) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            let storage =
                execution.with_output_storage(|storage| construction.retain(storage, 0))?;
            Ok::<
                _,
                StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, Dimension>,
            >((storage, execution.consumed_work()? - before))
        })
        .unwrap();
    let StoredAttributePayload::DenseF32(values) = storage.as_ref().primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("present empty projected field")
    };
    assert!(values.is_empty());
    assert_eq!(
        storage.as_ref().primitives()[0].attributes()[0].element_count,
        0
    );
    assert_eq!(storage.as_ref().primitives()[0].corner_count, 0);
    assert!(completed >= source.len().div_ceil(32) as u64);
    let storage = finish_output(operation, storage);
    drop(storage);
}

#[test]
fn capacity_limits_cover_names_and_complete_projection() {
    let positions = [0.0_f32; 9];
    let normals = [1.0_f32; 303];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)).with_name("模型")];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(&[0, 1, 2]),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let mut attributes = [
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
    let construction = measure(GeometryAuthoringBatch::new(
        &meshes,
        &primitives,
        &mut attributes,
        &[],
    ));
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
        .with_max_scratch_bytes(0);
    let mut measured = MeasureControl::default();
    let construction = GeometryConstruction::measure(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        limits,
        &mut measured,
    )
    .unwrap();
    let mut operation = fixture_operation();
    let storage = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| construction.retain(storage, 0))
        })
        .unwrap();
    let storage = finish_output(operation, storage);
    drop(storage);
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
    ] {
        assert!(
            matches!(GeometryConstruction::measure(GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]), limit, &mut MeasureControl::default()),
            Err(GeometryAuthoringFailure::Semantic(GeometryAuthoringSemanticError::LimitExceeded { limit, .. })) if limit == expected)
        );
    }
}

#[test]
fn actual_indices_keep_later_primitive_and_corner_coordinates() {
    let positions = [0.0_f32; 9];
    let mut attributes = [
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
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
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
    let mut attributes = [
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
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        0,
    );
    let storage = &retained;
    assert!(storage.primitives()[0].indices().is_none());
    assert_eq!(storage.primitives()[0].face_count, 1);
    assert_eq!(storage.primitives()[1].indices(), Some(&[][..]));
    assert_eq!(storage.primitives()[1].corner_count, 0);
    assert_eq!(storage.primitives()[1].vertex_count, 3);
}

#[test]
fn direct_node_owners_keep_original_producer_ids_and_defer_destination_relations() {
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(99)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
    ];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&[], &[], &mut [], &instances),
        2,
    );
    let storage = &retained;
    assert_eq!(storage.mesh_instances()[0].owner_node.0, 2);
    assert_eq!(storage.mesh_instances()[1].owner_node.0, 1);
    assert_eq!(storage.mesh_instances()[0].logical_mesh.0, 99);
    let mut operation = fixture_operation();
    assert!(matches!(
        operation.with_output_execution(|execution| execution.with_output_storage(|storage| {
            measure(GeometryAuthoringBatch::new(&[], &[], &mut [], &instances)).retain(storage, 1)
        })),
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
    let mut attributes = [GeometryAttributeAuthoring::f32(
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
            matches!(reject_geometry(GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]), 0),
            GeometryAuthoringSemanticError::MissingPosition { primitive: 0, vertex_count } if vertex_count == expected)
        );
    }
}

#[test]
fn actual_writer_rejects_unowned_ranges_bad_names_and_duplicate_keys() {
    let values = [0.0_f32; 3];
    let mut attributes = [GeometryAttributeAuthoring::f32(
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
            GeometryAuthoringBatch::new(&[], &primitives, &mut attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::UnownedPrimitives { unowned: 1 }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(&[], &[], &mut attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::UnownedAttributes { unowned: 1 }
    ));
    assert!(matches!(
        reject_geometry(
            GeometryAuthoringBatch::new(
                &[mesh.with_name("bad\tname")],
                &primitives,
                &mut attributes,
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
                &mut attributes,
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
                &mut attributes,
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
                &mut attributes,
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
            GeometryAuthoringBatch::new(&[mesh], &wrong_start, &mut attributes, &[]),
            0
        ),
        GeometryAuthoringSemanticError::PrimitiveAttributeRangeOrder {
            primitive: 0,
            expected: 0,
            actual: 1
        }
    ));
    let mut duplicate = [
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
            GeometryAuthoringBatch::new(&[mesh], &primitives, &mut duplicate, &[]),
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
            GeometryAuthoringBatch::new(&ordered, &primitives, &mut duplicate[..1], &[]),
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
    let mut attributes = [GeometryAttributeAuthoring::f32(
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
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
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
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        0,
    );
    let storage = &retained;
    assert_eq!(storage.primitives()[0].face_count, 1);
    assert_eq!(storage.primitives()[0].polygon_face_sizes(), Some(&[4][..]));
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
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut [], &[]),
            0,
        );
        let storage = &retained;
        assert_eq!(
            storage.primitives()[0].material,
            assignment.map(|id| id.index())
        );
    }
}

#[test]
fn build_and_measure_denial_preserve_original_runtime_causes_and_release_storage() {
    let values = [1.0_f32; 3];
    let mut attributes = [GeometryAttributeAuthoring::f32(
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
    let mut measured = MeasureControl::default();
    let construction = GeometryConstruction::measure(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        SceneValidationLimits::default(),
        &mut measured,
    )
    .unwrap();
    let mut operation = fixture_operation();
    let (storage, written) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            let storage =
                execution.with_output_storage(|storage| construction.retain(storage, 0))?;
            Ok::<
                _,
                StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, Dimension>,
            >((storage, execution.consumed_work()? - before))
        })
        .unwrap();
    let storage = finish_output(operation, storage);
    drop(storage);
    for denied in 0..measured.completed {
        let mut control = MeasureControl {
            deny_before: Some(denied),
            ..MeasureControl::default()
        };
        assert!(matches!(
            GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default(),
                &mut control
            ),
            Err(GeometryAuthoringFailure::Control(MeasureInterrupted))
        ));
        assert_eq!(control.completed, denied);
    }
    for denied in 0..written {
        let mut operation = fixture_operation_with_work(denied);

        let mut completed = 0;
        let rejected = operation.with_output_execution(|execution| {
            let result = execution.with_output_storage(|storage| {
                measure(GeometryAuthoringBatch::new(
                    &meshes,
                    &primitives,
                    &mut attributes,
                    &[],
                ))
                .retain(storage, 0)
            });
            completed = execution.consumed_work()?;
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
                ))) if *limit == denied && value > limit
            ),
            "denied={denied}, completed={completed}, rejection={:?}",
            rejected.as_ref().err()
        );
        assert!(completed <= denied);
    }
}
