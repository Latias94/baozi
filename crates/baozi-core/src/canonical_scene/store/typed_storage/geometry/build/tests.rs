use super::*;
use crate::canonical_scene::store::production::input::geometry::{
    AuthoringRange, GeometryAttributeLocalId, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring,
};
use crate::canonical_scene::store::production::{
    LogicalMeshLocalId, NodeLocalId, ScopedAuthoringControl,
};
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation, fixture_operation_with_work,
};
use std::mem::size_of;

#[derive(Default)]
struct Control {
    completed: u64,
    deny_before: Option<u64>,
    panic_before: Option<u64>,
    bounded_costs: Vec<u16>,
}

impl TypedStorageBuildControl for Control {
    type Error = u64;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.deny_before == Some(self.completed) {
            return Err(self.completed);
        }
        assert_ne!(
            self.panic_before,
            Some(self.completed),
            "injected action panic"
        );
        let value = action();
        self.completed += 1;
        Ok(value)
    }

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run_unit(|| ())?;
        }
        self.run_unit(action)
    }

    fn run_bounded_unit<R>(
        &mut self,
        cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        let value = self.run_unit(action)?;
        self.bounded_costs.push(cost);
        Ok(value)
    }
}

#[test]
fn explicit_references_alias_numeric_payloads_across_unique_attribute_blocks() {
    use crate::canonical_scene::store::production::SourceIdentityLocalId;

    let mut values = [1.0_f64; 66];
    values[0] = -0.0;
    values[32] = f64::from_bits(1);
    values[65] = 1.0e200;
    let reads = std::cell::RefCell::new(Vec::new());
    let reader = |offset: usize, destination: &mut [f64]| {
        reads.borrow_mut().push((offset, destination.len()));
        destination.copy_from_slice(&values[offset..offset + destination.len()]);
        Ok::<_, Infallible>(destination.len())
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let primitives = [0, 4].map(|offset| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(offset, 4),
        )
    });
    let mut attributes = [
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            22,
            &reader,
        )
        .with_source_origin(SourceIdentityLocalId::new(0)),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(0),
        )
        .with_source_origin(SourceIdentityLocalId::new(1)),
        GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            3,
            22,
            &reader,
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Texcoord(1),
            AttributeDomain::Corner,
            GeometryAttributeLocalId::new(2),
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(2),
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Normal,
            AttributeDomain::Face,
            GeometryAttributeLocalId::new(0),
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(2),
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Texcoord(1),
            AttributeDomain::Corner,
            GeometryAttributeLocalId::new(0),
        ),
    ];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| {
            let construction = GeometryConstruction::measure_with_source_count(
                input,
                2,
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            assert_eq!(construction.semantic_cell_count(), 8 * 66);
            assert!(reads.borrow().is_empty());
            execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
        })
        .unwrap();
    let geometry = finish_output(operation, geometry);
    assert_eq!(geometry.attribute_count(), 8);
    assert_eq!(
        *reads.borrow(),
        [(0, 32), (32, 32), (64, 2), (0, 32), (32, 32), (64, 2)],
    );
    let first = &geometry.primitives()[0];
    let second = &geometry.primitives()[1];
    assert_eq!(first.primary().attributes().len(), 1);
    assert_eq!(second.primary().attributes().len(), 1);
    for backing in [0, 2] {
        assert_ne!(
            first.field_backings()[backing],
            second.field_backings()[backing]
        );
    }
    assert!(!std::ptr::eq(
        first.secondary().unwrap().as_ref(),
        second.secondary().unwrap().as_ref(),
    ));
    let position = &first.attribute(0).unwrap().0.payload;
    let texcoord = &first.attribute(2).unwrap().0.payload;
    assert!(!std::ptr::eq(position.as_ref(), texcoord.as_ref()));
    for (primitive, local) in [(first, 1), (second, 1), (second, 3)] {
        assert!(std::ptr::eq(
            position.as_ref(),
            primitive.attribute(local).unwrap().0.payload.as_ref(),
        ));
    }
    for (primitive, local) in [(first, 3), (second, 0), (second, 2)] {
        assert!(std::ptr::eq(
            texcoord.as_ref(),
            primitive.attribute(local).unwrap().0.payload.as_ref(),
        ));
    }
    assert_eq!(
        first.attribute(0).unwrap().0.source_origin.unwrap().get(),
        1
    );
    assert_eq!(
        first.attribute(1).unwrap().0.source_origin.unwrap().get(),
        2
    );
    assert!(second.attribute(0).unwrap().0.source_origin.is_none());
    assert_eq!(second.vertex_count, 22);
    for payload in [position, texcoord] {
        let StoredAttributePayload::DenseF64(retained) = payload.as_ref() else {
            panic!("shared source changed precision");
        };
        assert_eq!(
            retained
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            values.map(f64::to_bits),
        );
    }
}

#[test]
fn completion_prefix_uses_scratch_only_for_explicit_references_and_drops_before_returning() {
    use baozi_operation::DimensionPolicy;

    use crate::canonical_scene::store::typed_storage::geometry::fixtures::Dimension;

    const PRIMITIVES: u32 = 4096;
    for shared in [false, true] {
        let reads = std::cell::Cell::new(0);
        let reader = |_: usize, destination: &mut [f32]| {
            reads.set(reads.get() + 1);
            destination.fill(-0.0);
            Ok::<_, Infallible>(destination.len())
        };
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
            0, PRIMITIVES,
        ))];
        let primitives = (0..PRIMITIVES)
            .map(|primitive| {
                let range = if primitive == 0 {
                    AuthoringRange::new(0, 2)
                } else {
                    AuthoringRange::new(primitive + 1, 1)
                };
                GeometryPrimitiveAuthoring::new(
                    GeometryTopologyAuthoring::Points,
                    Presence::Absent,
                    crate::MaterialAssignment::Unspecified,
                    range,
                )
            })
            .collect::<Vec<_>>();
        let mut attributes = vec![
            GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                1,
                &reader,
            ),
            if shared {
                GeometryAttributeAuthoring::shared(
                    AttributeSemantic::Normal,
                    AttributeDomain::Vertex,
                    GeometryAttributeLocalId::new(0),
                )
            } else {
                GeometryAttributeAuthoring::f32_source(
                    AttributeSemantic::Normal,
                    AttributeDomain::Vertex,
                    3,
                    1,
                    &reader,
                )
            },
        ];
        attributes.extend((1..PRIMITIVES).map(|_| {
            GeometryAttributeAuthoring::f32_source(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                1,
                &reader,
            )
        }));
        let scratch_bytes = if shared {
            std::mem::size_of::<SharedOutputStorage<StoredAttributePayload>>() as u64
        } else {
            0
        };
        let mut operation = fixture_operation();
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                execution.tighten_dimension_policy(
                    Dimension::Scratch as usize,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, scratch_bytes),
                )
            })
            .unwrap();
        let geometry = operation
            .with_output_execution(|execution| {
                let construction = GeometryConstruction::measure(
                    GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                    SceneValidationLimits::default().with_max_scratch_bytes(scratch_bytes),
                    &mut ScopedAuthoringControl::new(execution),
                )
                .unwrap();
                execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
            })
            .unwrap();
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                assert_eq!(
                    execution
                        .dimension_state(Dimension::Scratch as usize)?
                        .live_bytes(),
                    0,
                );
                assert!(
                    execution
                        .dimension_state(Dimension::Retained as usize)?
                        .live_bytes()
                        > 0
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(reads.get(), PRIMITIVES as usize + usize::from(!shared));
        let geometry = finish_output(operation, geometry);
        assert_eq!(geometry.attribute_count(), PRIMITIVES as usize + 1);
        let first = &geometry.primitives()[0];
        let a = first.attribute(0).unwrap().0.payload.as_ref();
        let b = first.attribute(1).unwrap().0.payload.as_ref();
        assert_eq!(std::ptr::eq(a, b), shared);
        let tail = &geometry.primitives()[PRIMITIVES as usize - 1];
        assert!(!std::ptr::eq(
            a,
            tail.attribute(0).unwrap().0.payload.as_ref()
        ));
    }
}

#[test]
fn completion_prefix_scratch_denial_precedes_every_numeric_source_callback() {
    use baozi_operation::{CounterClass, DimensionPolicy, FinalProgress, LedgerCause};

    use crate::canonical_scene::store::construction::{
        SceneConstructionPhase, SceneConstructionUnit,
    };
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::Dimension;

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
        let mut operation = fixture_operation();
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                execution.tighten_dimension_policy(
                    Dimension::Scratch as usize,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, 0),
                )
            })
            .unwrap();
        let rejected = operation.with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
        });
        assert!(matches!(
            rejected,
            Err(StoreOutputStorageBuildError::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    dimension: Dimension::Scratch,
                    value,
                    limit: 0,
                }
            ))) if value > 0
        ));
        let finished = operation
            .finish_without_output(
                None,
                FinalProgress::new(
                    SceneConstructionPhase::Publication,
                    SceneConstructionUnit::Scene,
                    1,
                ),
            )
            .expect("scratch denial must release the pending output root");
        assert!(finished.output.is_none());
        assert!(finished.control_cause.is_none());
    });
    assert_eq!(reads.get(), 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn cancellation_after_completed_aliases_releases_partial_geometry_and_prefix_storage() {
    use baozi_operation::{
        CancellationOrigin, CancellationToken, ControlCause, FinalProgress, OperationControl,
    };

    use crate::canonical_scene::store::construction::{
        SceneConstructionPhase, SceneConstructionUnit,
    };
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::fixture_operation_with_control;

    let cancellation = CancellationToken::new();
    let position_reads = std::cell::Cell::new(0);
    let later_reads = std::cell::Cell::new(0);
    let positions = |_: usize, destination: &mut [f32]| {
        position_reads.set(position_reads.get() + 1);
        destination.fill(0.0);
        Ok::<_, Infallible>(destination.len())
    };
    let later = |_: usize, destination: &mut [f32]| {
        later_reads.set(later_reads.get() + 1);
        destination.fill(0.0);
        cancellation.cancel();
        Ok::<_, Infallible>(destination.len())
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let primitives = [0, 2].map(|offset| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(offset, 2),
        )
    });
    let mut attributes = [
        GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1,
            &positions,
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(0),
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(0),
        ),
        GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Vertex,
            2,
            1,
            &later,
        ),
    ];
    let allocations = allocation_counter::measure(|| {
        let mut operation = fixture_operation_with_control(
            OperationControl::default().with_cancellation(cancellation.clone()),
        );
        let rejected = operation.with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
        });
        assert!(matches!(
            rejected,
            Err(StoreOutputStorageBuildError::Runtime(
                StoreRuntimeError::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                })
            ))
        ));
        let finished = operation
            .finish_without_output(
                None,
                FinalProgress::new(
                    SceneConstructionPhase::Publication,
                    SceneConstructionUnit::Scene,
                    1,
                ),
            )
            .expect("cancellation must release all completed and partial owners");
        assert!(finished.output.is_none());
        assert!(matches!(
            finished.control_cause,
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            })
        ));
    });
    assert_eq!(position_reads.get(), 1);
    assert_eq!(later_reads.get(), 1);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn instance_owners_use_checked_direct_node_rows_and_original_error_coordinates() {
    let meshes = [
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)),
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(1, 1)),
    ];
    let mut attributes = std::array::from_fn::<_, 2, _>(|_| {
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[0., 0., 0.],
            Presence::Absent,
        )
    });
    let primitives = std::array::from_fn::<_, 2, _>(|local| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(local as u32, 1),
        )
    });
    for (authored_node_count, owner, expected) in [
        (3, 0, Some(1)),
        (3, 2, Some(3)),
        (0, 0, None),
        (3, 3, None),
        (3, u32::MAX, None),
    ] {
        let instances = [GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(owner),
            LogicalMeshLocalId::new(1),
        )];
        let input: GeometryAuthoringBatch<'_, '_> =
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances);
        let mut operation = fixture_operation();
        let result = operation.with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                input,
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution
                .with_output_storage(|storage| construction.retain(storage, authored_node_count, 0))
        });
        if let Some(stored) = expected {
            let geometry = finish_output(operation, result.unwrap());
            assert_eq!(
                geometry.mesh_instances()[0].owner_node,
                StoredNodeIndex(stored),
            );
            assert_eq!(
                geometry.mesh_instances()[0].logical_mesh,
                StoredLogicalMeshIndex(1),
            );
        } else {
            assert!(matches!(
                result,
                Err(StoreOutputStorageBuildError::Rejected(
                    GeometryConstructionRejection::Semantic(
                        GeometryAuthoringSemanticError::InstanceOwnerOutOfRange {
                            instance: 0,
                            owner: actual,
                            node_count,
                        }
                    )
                )) if actual == owner && node_count == authored_node_count
            ));
        }
    }
}

#[test]
fn attribute_source_reference_is_checked_before_reading_numeric_values() {
    use crate::canonical_scene::store::production::SourceIdentityLocalId;

    for source_index in [0, 1, u32::MAX] {
        let reads = std::cell::Cell::new(0);
        let reader = |offset: usize, destination: &mut [f64]| {
            assert_eq!(offset, 0);
            reads.set(reads.get() + 1);
            destination.fill(-0.0);
            Ok::<_, Infallible>(destination.len())
        };
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let mut attributes = [GeometryAttributeAuthoring::f64_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1,
            &reader,
        )
        .with_source_origin(SourceIdentityLocalId::new(source_index))];
        let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
        let mut operation = fixture_operation();

        let result = operation.with_output_execution(|execution| {
            let construction = GeometryConstruction::measure_with_source_count(
                input,
                1,
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
        });
        if source_index == 0 {
            let geometry = result.unwrap();
            assert_eq!(reads.get(), 1);
            assert_eq!(
                geometry.as_ref().primitives()[0].attributes()[0]
                    .source_origin
                    .unwrap()
                    .get(),
                1
            );
            let geometry = finish_output(operation, geometry);
            drop(geometry);
        } else {
            assert!(matches!(result, Err(StoreOutputStorageBuildError::Rejected(
                GeometryConstructionRejection::Semantic(GeometryAuthoringSemanticError::SourceOriginOutOfRange {
                    primitive: 0,
                    local: 0, source_index: actual, source_count: 1,
                })
            )) if actual == source_index));
            assert_eq!(reads.get(), 0);
        }
    }
}

#[test]
fn fresh_primitive_owners_keep_names_and_descriptors_local() {
    use crate::attribute::CustomAttributeSemantic;

    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2)).with_name("mesh")];
    let first_positions = [-0.0_f64, f64::from_bits(1), 1.0e200];
    let primitives = [0, 2].map(|offset| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(offset, 2),
        )
    });
    let mut attributes = [
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &first_positions,
        ),
        GeometryAttributeAuthoring::u32(
            AttributeSemantic::Custom(CustomAttributeSemantic::new("test:first").unwrap()),
            AttributeDomain::Vertex,
            1,
            &[7],
        ),
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[1.0, 2.0, 3.0],
        ),
        GeometryAttributeAuthoring::u32(
            AttributeSemantic::Custom(CustomAttributeSemantic::new("test:second").unwrap()),
            AttributeDomain::Vertex,
            1,
            &[11],
        ),
    ];
    let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                input,
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            let geometry =
                execution.with_output_storage(|storage| construction.retain(storage, 0, 0))?;
            Ok::<_, StoreOutputStorageBuildError<GeometryConstructionRejection<Infallible>, _>>(
                geometry,
            )
        })
        .unwrap();
    let geometry = finish_output(operation, geometry);

    assert_eq!(geometry.attribute_count(), 4);
    assert_eq!(geometry.names(), b"mesh");
    let first = &geometry.primitives()[0];
    let second = &geometry.primitives()[1];
    assert_eq!(first.attribute(1).unwrap().1, b"test:first");
    assert_eq!(second.attribute(1).unwrap().1, b"test:second");
    assert_eq!(first.attributes().len(), 2);
    assert_eq!(second.attributes().len(), 2);
    let first_backings = first.field_backings();
    let second_backings = second.field_backings();
    for backing in [2, 3] {
        assert_ne!(first_backings[backing], second_backings[backing]);
    }
    assert!(!std::ptr::eq(
        first.position().unwrap(),
        second.position().unwrap(),
    ));
    for primitive in [first, second] {
        assert!(primitive.primary().attributes().is_empty());
        assert!(primitive.primary().names().is_empty());
        assert!(primitive.primary().names_owner().is_none());
        let secondary = primitive.secondary().unwrap().as_ref();
        assert_eq!(secondary.attributes().len(), 1);
        let (attribute, names) = primitive.attribute(1).unwrap();
        assert_eq!(
            secondary.names_owner().unwrap().as_ref().as_ptr(),
            names.as_ptr(),
        );
        assert!(std::ptr::eq(attribute, &secondary.attributes()[0]));
        let StoredAttributeSemantic::Custom(name) = attribute.semantic else {
            panic!("custom semantic changed representation");
        };
        assert_eq!(name.0.start(), 0);
        assert_eq!(name.0.len(), names.len());
    }
    let StoredAttributePayload::DenseF64(values) =
        first.attributes().get(0).unwrap().payload.as_ref()
    else {
        panic!("position changed precision");
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        first_positions.map(f64::to_bits),
    );
}

#[test]
fn complete_finite_field_uses_bounded_native_copies_and_preserves_literal_bits() {
    let mut source = [1.0_f64; 132];
    source[0] = -0.0;
    source[63] = f64::from_bits(1);
    source[64] = 1.0e200;
    source[131] = -f64::from_bits(1);
    let payload: GeometryAttributePayloadAuthoring<'_> =
        GeometryAttributePayloadAuthoring::DenseF64 {
            lanes: 3,
            values: &source,
        };
    let shape = attribute_shape(7, &payload).unwrap();
    let plans = payload_capacities(&payload, shape).unwrap();
    let mut control = Control::default();
    let (written, _) = write_payload(plans, &payload, 7, &mut control).unwrap();
    let StoredAttributePayload::DenseF64(values) = written else {
        panic!("dense field changed representation");
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        source.map(f64::to_bits)
    );
    assert_eq!(control.completed, 3);
    assert_eq!(control.bounded_costs, [64, 64, 4]);
}

#[test]
fn finite_block_rejection_preserves_global_scalar_coordinates_and_prior_blocks() {
    for invalid in [0, 63, 64, 131] {
        let mut source = [1.0_f32; 132];
        source[invalid] = f32::NAN;
        let plan = capacity::<f32>(132).unwrap();
        let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
        let mut control = Control::default();
        assert!(matches!(
            append_finite(&mut pool, plan, &source, 7, 6, &mut control),
            Err(GeometryStorageBuildError::Semantic(
                GeometryAuthoringSemanticError::NonFiniteAttributeValue { attribute: 7, scalar }
            )) if scalar == invalid + 6
        ));
        assert_eq!(pool.len(), (invalid / 64) * 64);
        assert!(pool.iter().all(|&v| v == 1.0));
        assert_eq!(control.completed, (invalid / 64 + 1) as u64);
    }
}

#[test]
fn nonfinite_write_returns_source_coordinates_and_completes_its_attempt() {
    let plan = capacity::<f32>(3).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut control = Control::default();
    assert!(matches!(
        append_finite(&mut pool, plan, &[1.0, f32::NAN, 2.0], 7, 6, &mut control),
        Err(GeometryStorageBuildError::Semantic(
            GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                attribute: 7,
                scalar: 7,
            }
        )),
    ));
    assert!(pool.is_empty());
    assert_eq!(control.completed, 1);
}

#[test]
fn denial_before_nonfinite_observation_preserves_the_control_cause() {
    let plan = capacity::<f64>(65).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut source = [1.0; 65];
    source[64] = f64::INFINITY;
    let mut control = Control {
        deny_before: Some(1),
        ..Control::default()
    };
    assert!(matches!(
        append_finite(&mut pool, plan, &source, 2, 0, &mut control),
        Err(GeometryStorageBuildError::Storage(
            TypedStorageBuildError::Control(1)
        )),
    ));
    assert_eq!(&*pool, &[1.0; 64]);
    assert_eq!(control.completed, 1);
}

#[test]
fn interrupted_write_preserves_only_the_completed_prefix() {
    let plan = capacity::<f32>(65).unwrap();
    let mut pool = FiniteScalarPool::allocate::<u64>(plan).unwrap();
    let mut control = Control {
        panic_before: Some(1),
        ..Control::default()
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        append_finite(&mut pool, plan, &[1.0; 65], 0, 0, &mut control)
    }));
    assert!(result.is_err());
    assert_eq!(&*pool, &[1.0; 64]);
    assert_eq!(control.completed, 1);
}

#[test]
fn sparse_selectors_check_bounds_and_strict_order_in_the_append_action() {
    for (indices, out_of_range) in [([0, 0], false), ([2, 1], false), ([0, 3], true)] {
        let plan = capacity::<u32>(2).unwrap();
        let mut pool = allocate::<u32, u64>(plan).unwrap();
        let mut control = Control::default();
        let error = append_sparse_indices(&mut pool, plan, 7, 3, &indices, &mut control);
        if out_of_range {
            assert!(matches!(
                error,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::SparseIndexOutOfRange {
                        attribute: 7,
                        element: 1,
                        index: 3,
                        logical_count: 3,
                    }
                ))
            ));
        } else {
            assert!(matches!(
                error,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::SparseIndexOrder {
                        attribute: 7,
                        element: 1
                    }
                ))
            ));
        }
        assert_eq!(pool.as_slice(), &indices[..1]);
        assert_eq!(control.completed, 2);

        let mut pool = allocate::<u32, u64>(plan).unwrap();
        let mut denied = Control {
            deny_before: Some(1),
            ..Control::default()
        };
        assert!(matches!(
            append_sparse_indices(&mut pool, plan, 7, 3, &indices, &mut denied),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(1)
            ))
        ));
        assert_eq!(pool.as_slice(), &indices[..1]);
        assert_eq!(denied.completed, 1);
    }
}

#[test]
fn polygon_boundaries_reject_the_first_small_face_or_overflow_before_appending_it() {
    for boundaries in [[3, 2], [u32::MAX, 3]] {
        let plan = capacity::<u32>(2).unwrap();
        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut control = Control::default();
        let result = append_boundaries(&mut pool, plan, 4, &boundaries, &mut control);
        if boundaries[1] == 2 {
            assert!(matches!(
                result,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::PolygonFaceTooSmall {
                        primitive: 4,
                        face: 1,
                        corner_count: 2
                    }
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(GeometryStorageBuildError::Semantic(
                    GeometryAuthoringSemanticError::PolygonCornerCountOverflow {
                        primitive: 4,
                        face: 1
                    }
                ))
            ));
        }
        assert_eq!(pool.as_slice(), &boundaries[..1]);
        assert_eq!(control.completed, 2);

        let mut pool = GeometryU32Pool::allocate::<u64>(plan).unwrap();
        let mut denied = Control {
            deny_before: Some(1),
            ..Control::default()
        };
        assert!(matches!(
            append_boundaries(&mut pool, plan, 4, &boundaries, &mut denied),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(1)
            ))
        ));
        assert_eq!(pool.as_slice(), &boundaries[..1]);
        assert_eq!(denied.completed, 1);
    }
}

#[test]
fn complete_projection_source_qualification_is_cancellable_before_observing_discarded_nan() {
    let mut values = [1.0_f32; 258];
    values[257] = f32::NAN;
    for selectors in [&[0_u32][..], &[][..]] {
        let payload: GeometryAttributePayloadAuthoring<'_> =
            GeometryAttributePayloadAuthoring::DenseF32 {
                lanes: 3,
                source_values: &values,
                source_indices: Presence::Present(selectors),
            };
        let plans = payload_capacities(&payload, attribute_shape(8, &payload).unwrap()).unwrap();
        let mut pool = FiniteScalarPool::allocate::<u64>(plans[0]).unwrap();
        let mut control = Control {
            deny_before: Some(8),
            ..Control::default()
        };
        assert!(matches!(
            append_projected_f32(&mut pool, plans[0], &values, selectors, 8, 3, &mut control),
            Err(GeometryStorageBuildError::Storage(
                TypedStorageBuildError::Control(8)
            ))
        ));
        assert_eq!(control.completed, 8);
        assert!(pool.is_empty());
        let mut observed = Control::default();
        assert!(matches!(
            append_projected_f32(&mut pool, plans[0], &values, selectors, 8, 3, &mut observed),
            Err(GeometryStorageBuildError::Semantic(
                GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                    attribute: 8,
                    scalar: 257,
                }
            ))
        ));
        assert_eq!(observed.completed, 9);
        assert!(pool.is_empty());
    }
}

#[test]
fn complete_projected_field_keeps_selector_order_and_original_scalar_bits() {
    let source = [-0.0_f32, f32::from_bits(1), 2.0, 3.0, 4.0, 5.0];
    let selectors = [1, 0, 1];
    let payload: GeometryAttributePayloadAuthoring<'_> =
        GeometryAttributePayloadAuthoring::DenseF32 {
            lanes: 3,
            source_values: &source,
            source_indices: Presence::Present(&selectors),
        };
    let shape = attribute_shape(7, &payload).unwrap();
    let plans = payload_capacities(&payload, shape).unwrap();
    let mut control = Control::default();
    let (written, bytes) = write_payload(plans, &payload, 7, &mut control).unwrap();
    let StoredAttributePayload::DenseF32(values) = written else {
        panic!("projected field changed scalar representation");
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [
            3.0_f32,
            4.0,
            5.0,
            -0.0,
            f32::from_bits(1),
            2.0,
            3.0,
            4.0,
            5.0
        ]
        .map(f32::to_bits),
    );
    assert_eq!(control.completed, 4);
    assert_eq!(
        bytes,
        (values.capacity() * std::mem::size_of::<f32>()) as u64
    );
}

#[test]
fn complete_sparse_field_retains_native_precision_and_all_three_actual_backings() {
    let source = [f64::from_bits(1), 1.0e200];
    let default = [-0.0_f64, -f64::from_bits(1)];
    let payload: GeometryAttributePayloadAuthoring<'_> =
        GeometryAttributePayloadAuthoring::SparseF64 {
            lanes: 2,
            logical_count: 4,
            indices: &[1],
            values: &source,
            default: &default,
        };
    let shape = attribute_shape(7, &payload).unwrap();
    let plans = payload_capacities(&payload, shape).unwrap();
    let mut control = Control::default();
    let (written, bytes) = write_payload(plans, &payload, 7, &mut control).unwrap();
    let StoredAttributePayload::SparseF64 {
        indices,
        values,
        default: written_default,
    } = written
    else {
        panic!("sparse field changed presence or scalar representation");
    };
    assert_eq!(indices, [1]);
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        source.map(f64::to_bits),
    );
    assert_eq!(
        written_default
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        default.map(f64::to_bits),
    );
    assert_eq!(control.completed, 3);
    assert_eq!(
        bytes,
        (indices.capacity() * std::mem::size_of::<u32>()
            + (values.capacity() + written_default.capacity()) * std::mem::size_of::<f64>())
            as u64,
    );
}

#[test]
fn retained_topology_distinguishes_absent_streams_from_present_empty_streams() {
    for (topology, indices, expected_indices, expected_polygons) in [
        (
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            None,
            None,
        ),
        (
            GeometryTopologyAuthoring::Points,
            Presence::Present(&[][..]),
            Some(&[][..]),
            None,
        ),
        (
            GeometryTopologyAuthoring::Polygons(&[]),
            Presence::Absent,
            None,
            Some(&[][..]),
        ),
    ] {
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let primitives: [GeometryPrimitiveAuthoring<'_>; 1] = [GeometryPrimitiveAuthoring::new(
            topology,
            indices,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 0),
        )];
        let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut [], &[]);
        let mut operation = fixture_operation();
        let geometry = operation
            .with_output_execution(|execution| {
                let construction = GeometryConstruction::measure(
                    input,
                    SceneValidationLimits::default(),
                    &mut ScopedAuthoringControl::new(execution),
                )
                .unwrap();
                execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
            })
            .unwrap();
        let geometry = finish_output(operation, geometry);
        let primitive = &geometry.primitives()[0];
        assert_eq!(primitive.indices(), expected_indices);
        assert_eq!(primitive.polygon_face_sizes(), expected_polygons);
        assert_eq!(
            primitive.topology_payload().is_some(),
            expected_indices.is_some() || expected_polygons.is_some(),
        );
        assert!(primitive.attributes().is_empty());
        assert!(primitive.primary().names().is_empty());
        assert!(primitive.primary().names_owner().is_none());
        assert!(primitive.secondary().is_none());
        assert_eq!(geometry.attribute_count(), 0);

        drop(geometry);
    }
}

#[test]
fn primitive_order_rejection_releases_the_root_and_previous_primitive_fields() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    for indices in [[0, 1, 2], [0, 1, 3]] {
        let mut attributes = [
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &[0.0; 9],
            ),
            GeometryAttributeAuthoring::shared(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                GeometryAttributeLocalId::new(0),
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Texcoord(0),
                AttributeDomain::Corner,
                2,
                &[1.0, 1.0, f32::NAN, 1.0],
                Presence::Present(&[0, 0, 0]),
            ),
        ];
        let primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&indices),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&[0, 1, 2]),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 2),
            ),
        ];
        let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
        let mut operation = fixture_operation();

        let rejected = operation.with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                input,
                SceneValidationLimits::default(),
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
        });
        if indices[2] == 3 {
            assert!(matches!(
                rejected,
                Err(StoreOutputStorageBuildError::Rejected(
                    GeometryConstructionRejection::Semantic(
                        GeometryAuthoringSemanticError::VertexIndexOutOfRange {
                            primitive: 0,
                            corner: 2,
                            index: 3,
                            vertex_count: 3,
                        }
                    ),
                )),
            ));
        } else {
            assert!(matches!(
                rejected,
                Err(StoreOutputStorageBuildError::Rejected(
                    GeometryConstructionRejection::Semantic(
                        GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                            attribute: 2,
                            scalar: 2
                        }
                    ),
                )),
            ));
        }
    }
}

#[test]
fn source_factory_admits_each_read_and_write_and_checks_bytes_before_callbacks() {
    use baozi_operation::__retained_store_integration::authority::StoreExecutionPolicy;
    use baozi_operation::{
        CounterClass, DimensionPolicy, FinalProgress, LedgerCause, LedgerLimits, OperationControl,
        StorePreparationFailureClass, StoreTerminalCause,
    };

    use crate::canonical_scene::store::construction::{
        SceneConstructionPhase, SceneConstructionUnit,
    };
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
        Dimension, FixtureOperation,
    };

    let reads = std::cell::Cell::new(0);
    let source = |_: usize, destination: &mut [f32]| {
        reads.set(reads.get() + 1);
        destination.fill(0.0);
        Ok::<_, Infallible>(destination.len())
    };
    let mut attribute = GeometryAttributeAuthoring::f32_source(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        32,
        &source,
    );
    let shape = attribute_shape(0, attribute.payload()).unwrap();
    let mut operation = fixture_operation_with_work(5);

    let result = operation.with_output_execution(|execution| {
        execution.with_output_storage(|storage| {
            retain_payload(attribute.payload_mut(), 0, shape, storage).map_err(map_geometry_build)
        })
    });
    assert!(matches!(
        result,
        Err(StoreOutputStorageBuildError::Runtime(
            StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                class: CounterClass::Attempted,
                dimension: Dimension::Work,
                value: 6,
                limit: 5,
            })
        ))
    ));
    assert_eq!(reads.get(), 3);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(
                SceneConstructionPhase::Publication,
                SceneConstructionUnit::Scene,
                1,
            ),
        )
        .expect("work denial must release its pending storage");
    assert!(finished.output.is_none());
    assert!(finished.control_cause.is_none());
    assert_eq!(finished.resources.attempted_work(), 6);
    assert_eq!(finished.resources.consumed_work(), 5);
    let required_retained = finished.resources.peak_live_bytes();
    assert!(required_retained > 0);
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Ledger
    ));

    reads.set(0);
    let allocations = allocation_counter::measure(|| {
        let mut operation = fixture_operation_with_work(6);
        operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                execution.tighten_dimension_policy(
                    Dimension::Retained as usize,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, required_retained),
                )
            })
            .unwrap();
        let retained = operation
            .with_output_execution(|execution| {
                let retained = execution.with_output_storage(|storage| {
                    retain_payload(attribute.payload_mut(), 0, shape, storage)
                        .map_err(map_geometry_build)
                })?;
                assert_eq!(execution.consumed_work()?, 6);
                Ok::<
                    _,
                    StoreOutputStorageBuildError<
                        GeometryConstructionRejection<Infallible>,
                        Dimension,
                    >,
                >(retained)
            })
            .unwrap();
        let actual_retained = operation
            .with_exclusive_execution::<_, StoreRuntimeError<Dimension>>(|execution| {
                Ok(execution
                    .dimension_state(Dimension::Retained as usize)?
                    .live_bytes())
            })
            .unwrap();
        assert!(actual_retained > 0);
        assert!(actual_retained <= required_retained);
        assert_eq!(reads.get(), 3);
        drop(finish_output(operation, retained));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    let retained_limit = required_retained
        .checked_sub(1)
        .expect("the real source payload must own physical backing");
    reads.set(0);

    let limits = LedgerLimits::new(
        u64::MAX,
        &[
            (
                Dimension::Work,
                DimensionPolicy::counter(u64::MAX, u64::MAX),
            ),
            (
                Dimension::Scratch,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
            ),
            (
                Dimension::Retained,
                DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, retained_limit),
            ),
        ],
    )
    .unwrap();
    let mut operation = FixtureOperation::try_new(
        OperationControl::default(),
        limits,
        StoreExecutionPolicy {
            work_dimension: Dimension::Work as usize,
            scratch_dimension: Dimension::Scratch as usize,
            retained_dimension: Dimension::Retained as usize,
            semantic_bytes_dimension: None,
        },
    )
    .unwrap();
    let allocations = allocation_counter::measure(|| {
        let result = operation.with_output_execution(|execution| {
            execution.with_output_storage(|storage| {
                retain_payload(attribute.payload_mut(), 0, shape, storage)
                    .map_err(map_geometry_build)
            })
        });
        assert!(matches!(
            result,
            Err(StoreOutputStorageBuildError::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    dimension: Dimension::Retained,
                    value,
                    limit,
                }
            ))) if value == required_retained && limit == retained_limit
        ));
    });
    assert_eq!(reads.get(), 0);
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    let finished = operation
        .finish_without_output(
            None,
            FinalProgress::new(
                SceneConstructionPhase::Publication,
                SceneConstructionUnit::Scene,
                1,
            ),
        )
        .expect("physical denial must release every pending reservation");
    assert!(finished.output.is_none());
    assert!(finished.control_cause.is_none());
    assert_eq!(finished.resources.attempted_work(), 0);
    assert_eq!(finished.resources.consumed_work(), 0);
    assert_eq!(finished.resources.peak_live_bytes(), 0);
    assert!(matches!(
        finished.terminal_cause,
        StoreTerminalCause::Failure(cause)
            if cause.class() == StorePreparationFailureClass::Ledger
    ));
}

#[test]
fn source_read_preserves_typed_error_and_next_write_requires_its_own_budget() {
    use baozi_operation::{CounterClass, FinalProgress, LedgerCause};

    use crate::canonical_scene::store::construction::{
        SceneConstructionPhase, SceneConstructionUnit,
    };
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::Dimension;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct ReadFailure(u32);

    for fail_read in [true, false] {
        let reads = std::cell::RefCell::new(Vec::new());
        let source = |offset: usize, destination: &mut [f32]| {
            reads.borrow_mut().push((offset, destination.len()));
            destination.fill(f32::NAN);
            if fail_read {
                Err(ReadFailure(73))
            } else {
                Ok(destination.len())
            }
        };
        let mut attribute = GeometryAttributeAuthoring::f32_source(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1,
            &source,
        );
        let shape = attribute_shape(0, attribute.payload()).unwrap();
        let mut operation = fixture_operation_with_work(1);
        let result = operation.with_output_execution(|execution| {
            execution.with_output_storage(|storage| {
                retain_payload(attribute.payload_mut(), 0, shape, storage)
                    .map_err(map_geometry_build)
            })
        });
        if fail_read {
            assert!(matches!(
                result,
                Err(StoreOutputStorageBuildError::Rejected(
                    GeometryConstructionRejection::Source(ReadFailure(73))
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(StoreOutputStorageBuildError::Runtime(
                    StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                        class: CounterClass::Attempted,
                        dimension: Dimension::Work,
                        value: 2,
                        limit: 1,
                    })
                ))
            ));
        }
        assert_eq!(&*reads.borrow(), &[(0, 3)]);
        let finished = operation
            .finish_without_output(
                None,
                FinalProgress::new(
                    SceneConstructionPhase::Publication,
                    SceneConstructionUnit::Scene,
                    1,
                ),
            )
            .unwrap();
        assert!(finished.output.is_none());
        assert!(finished.control_cause.is_none());
        assert_eq!(finished.resources.consumed_work(), 1);
        assert_eq!(
            finished.resources.attempted_work(),
            if fail_read { 1 } else { 2 },
        );
    }
}

#[test]
fn owned_dense_backing_keeps_capacity_bits_and_shared_lengths_after_consumption() {
    for triples in [false, true] {
        for count in [0, 22] {
            let mut operation = fixture_operation();
            let (owned, address, scalar_capacity) = if triples {
                let mut values = Vec::with_capacity(97);
                values.resize(count, [-0.0_f32, f32::from_bits(1), 3.0]);
                let address = values.as_ptr().cast::<f32>();
                let scalar_capacity = values.capacity() * 3;
                let backing = operation
                    .with_output_execution(|execution| {
                        execution
                            .reserve((scalar_capacity * size_of::<f32>()) as u64)
                            .map(|reservation| reservation.bind_storage(values))
                            .map_err(StoreRuntimeError::from)
                    })
                    .unwrap();
                (
                    GeometryAttributeAuthoring::owned_f32x3(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        backing,
                    ),
                    address,
                    scalar_capacity,
                )
            } else {
                let mut values = Vec::with_capacity(291);
                for _ in 0..count {
                    values.extend_from_slice(&[-0.0_f32, f32::from_bits(1), 3.0]);
                }
                let address = values.as_ptr();
                let scalar_capacity = values.capacity();
                let backing = operation
                    .with_output_execution(|execution| {
                        execution
                            .reserve((scalar_capacity * size_of::<f32>()) as u64)
                            .map(|reservation| reservation.bind_storage(values))
                            .map_err(StoreRuntimeError::from)
                    })
                    .unwrap();
                (
                    GeometryAttributeAuthoring::owned_f32(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        backing,
                    ),
                    address,
                    scalar_capacity,
                )
            };
            let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
            let primitives = [(0, 2), (2, 1)].map(|(offset, count)| {
                GeometryPrimitiveAuthoring::new(
                    GeometryTopologyAuthoring::Points,
                    Presence::Absent,
                    crate::MaterialAssignment::Unspecified,
                    AuthoringRange::new(offset, count),
                )
            });
            let mut attributes: [GeometryAttributeAuthoring<'_>; 3] = [
                owned,
                GeometryAttributeAuthoring::shared(
                    AttributeSemantic::Normal,
                    AttributeDomain::Vertex,
                    GeometryAttributeLocalId::new(0),
                ),
                GeometryAttributeAuthoring::shared(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    GeometryAttributeLocalId::new(0),
                ),
            ];
            let output = operation
                .with_output_execution(|execution| {
                    let construction = GeometryConstruction::measure(
                        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                        SceneValidationLimits::default(),
                        &mut ScopedAuthoringControl::new(execution),
                    )
                    .unwrap();
                    execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
                })
                .unwrap();
            let geometry = finish_output(operation, output);
            let defining = &geometry.primitives()[0].attributes()[0];
            let StoredAttributePayload::DenseF32(values) = defining.payload.as_ref() else {
                panic!("owned F32 changed its scalar representation");
            };
            assert_eq!(values.as_ptr(), address);
            assert_eq!(values.capacity(), scalar_capacity);
            assert_eq!(values.len(), count * 3);
            for tuple in values.chunks_exact(3) {
                assert_eq!(
                    [tuple[0], tuple[1], tuple[2]].map(f32::to_bits),
                    [(-0.0_f32).to_bits(), 1, 3.0_f32.to_bits()],
                );
            }
            for consumer in [
                &geometry.primitives()[0].attributes()[1],
                &geometry.primitives()[1].attributes()[0],
            ] {
                assert_eq!(consumer.element_count as usize, count);
                assert_eq!(consumer.lanes, 3);
                assert!(std::ptr::eq(
                    consumer.payload.as_ref(),
                    defining.payload.as_ref()
                ));
            }
            assert!(matches!(
                attributes[0].payload(),
                GeometryAttributePayloadAuthoring::OwnedF32 { backing: None, .. }
                    | GeometryAttributePayloadAuthoring::OwnedF32x3 { backing: None },
            ));
            let mut retry = fixture_operation();
            retry
                .with_output_execution(|execution| {
                    assert!(matches!(
                        GeometryConstruction::measure(
                            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                            SceneValidationLimits::default(),
                            &mut ScopedAuthoringControl::new(execution),
                        ),
                        Err(GeometryAuthoringFailure::Semantic(
                            GeometryAuthoringSemanticError::AttributeBackingConsumed {
                                attribute: 0
                            },
                        )),
                    ));
                    Ok::<_, StoreRuntimeError<super::super::fixtures::Dimension>>(())
                })
                .unwrap();
        }
    }
}

#[test]
fn owned_payload_admission_allocates_only_its_shared_header() {
    let mut operation = fixture_operation();
    let mut values = Vec::with_capacity(193);
    values.extend_from_slice(&[-0.0_f32, f32::from_bits(1), 2.0]);
    let address = values.as_ptr();
    let scalar_capacity = values.capacity();
    let backing = operation
        .with_output_execution(|execution| {
            execution
                .reserve((scalar_capacity * size_of::<f32>()) as u64)
                .map(|reservation| reservation.bind_storage(values))
                .map_err(StoreRuntimeError::from)
        })
        .unwrap();
    let mut attribute: GeometryAttributeAuthoring<'_> = GeometryAttributeAuthoring::owned_f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        backing,
    );
    let shape = attribute_shape(0, attribute.payload()).unwrap();
    let mut output = None;
    let allocations = allocation_counter::measure(|| {
        output = Some(
            operation
                .with_output_execution(|execution| {
                    execution.with_output_storage(|storage| {
                        retain_payload(attribute.payload_mut(), 0, shape, storage)
                            .map_err(map_geometry_build)
                    })
                })
                .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 1);
    let payload = finish_output(operation, output.unwrap());
    let StoredAttributePayload::DenseF32(values) = payload.as_ref() else {
        panic!("owned F32 changed its scalar representation");
    };
    assert_eq!(values.as_ptr(), address);
    assert_eq!(values.capacity(), scalar_capacity);
}

#[test]
fn owned_finite_checks_keep_original_scalar_coordinates_and_bounded_control() {
    let mut values = [[1.0_f32; 3]; 22];
    values[21][2] = f32::INFINITY;
    let mut control = Control::default();
    assert!(matches!(
        qualify_owned_f32::<_, Infallible>(values.as_flattened(), 7, &mut control),
        Err(GeometryConstructionError::Write(
            GeometryStorageBuildError::Semantic(
                GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                    attribute: 7,
                    scalar: 65,
                },
            )
        )),
    ));
    assert_eq!(control.bounded_costs, [64, 2]);
    let mut denied = Control {
        deny_before: Some(1),
        ..Control::default()
    };
    assert!(matches!(
        qualify_owned_f32::<_, Infallible>(values.as_flattened(), 7, &mut denied),
        Err(GeometryConstructionError::Write(
            GeometryStorageBuildError::Storage(TypedStorageBuildError::Control(1),)
        )),
    ));
    assert_eq!(denied.completed, 1);
    assert_eq!(denied.bounded_costs, [64]);
}

#[test]
fn owned_nonfinite_rejection_keeps_the_unadopted_backing_for_caller_cleanup() {
    use crate::canonical_scene::store::construction::{
        SceneConstructionPhase, SceneConstructionUnit,
    };

    for triples in [false, true] {
        let mut operation = fixture_operation();
        let mut attribute: GeometryAttributeAuthoring<'_> = if triples {
            let mut values = vec![[1.0_f32; 3]; 22];
            values[21][2] = f32::NAN;
            let backing = operation
                .with_output_execution(|execution| {
                    execution
                        .reserve((values.capacity() * size_of::<[f32; 3]>()) as u64)
                        .map(|reservation| reservation.bind_storage(values))
                        .map_err(StoreRuntimeError::from)
                })
                .unwrap();
            GeometryAttributeAuthoring::owned_f32x3(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                backing,
            )
        } else {
            let mut values = vec![1.0_f32; 66];
            values[65] = f32::NAN;
            let backing = operation
                .with_output_execution(|execution| {
                    execution
                        .reserve((values.capacity() * size_of::<f32>()) as u64)
                        .map(|reservation| reservation.bind_storage(values))
                        .map_err(StoreRuntimeError::from)
                })
                .unwrap();
            GeometryAttributeAuthoring::owned_f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                backing,
            )
        };
        let shape = attribute_shape(7, attribute.payload()).unwrap();
        let rejected = operation.with_output_execution(|execution| {
            execution.with_output_storage(|storage| {
                retain_payload(attribute.payload_mut(), 7, shape, storage)
                    .map_err(map_geometry_build)
            })
        });
        assert!(matches!(
            rejected,
            Err(StoreOutputStorageBuildError::Rejected(
                GeometryConstructionRejection::Semantic(
                    GeometryAuthoringSemanticError::NonFiniteAttributeValue {
                        attribute: 7,
                        scalar: 65,
                    },
                ),
            ))
        ));
        assert!(matches!(
            attribute.payload(),
            GeometryAttributePayloadAuthoring::OwnedF32 {
                backing: Some(_),
                ..
            } | GeometryAttributePayloadAuthoring::OwnedF32x3 { backing: Some(_) },
        ));
        drop(attribute);
        let completed = operation
            .finish_without_output(
                None,
                baozi_operation::FinalProgress::new(
                    SceneConstructionPhase::Publication,
                    SceneConstructionUnit::Scene,
                    1,
                ),
            )
            .expect("caller cleanup must release unadopted ordinary storage");
        assert!(completed.output.is_none());
        assert!(completed.control_cause.is_none());
    }
}

#[test]
fn zero_capacity_owned_fields_need_no_fabricated_reservation() {
    for triples in [false, true] {
        let mut attributes: [GeometryAttributeAuthoring<'_>; 1] = [if triples {
            GeometryAttributeAuthoring::owned_f32x3(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                baozi_operation::__retained_store_integration::authority::RetainedStorage::<
                    Vec<[f32; 3]>,
                >::empty(),
            )
        } else {
            GeometryAttributeAuthoring::owned_f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                baozi_operation::__retained_store_integration::authority::RetainedStorage::<Vec<f32>>::empty(),
            )
        }];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let mut operation = fixture_operation();
        let output = operation
            .with_output_execution(|execution| {
                let construction = GeometryConstruction::measure(
                    GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                    SceneValidationLimits::default(),
                    &mut ScopedAuthoringControl::new(execution),
                )
                .unwrap();
                execution.with_output_storage(|storage| construction.retain(storage, 0, 0))
            })
            .unwrap();
        let geometry = finish_output(operation, output);
        let attributes = geometry.primitives()[0].attributes();
        let StoredAttributePayload::DenseF32(values) = attributes[0].payload.as_ref() else {
            panic!("empty owned F32 changed its representation");
        };
        assert!(values.is_empty());
        assert_eq!(values.capacity(), 0);
    }
}
