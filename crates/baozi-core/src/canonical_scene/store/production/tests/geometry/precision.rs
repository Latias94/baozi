use super::*;
use crate::canonical_scene::store::typed_storage::StoredAttributeSemantic;

#[test]
fn explicit_sharing_retains_sparse_native_values_defaults_and_selectors_in_one_owner() {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 6),
    )];
    let values = [f64::from_bits(1), 1.0e200, -f64::from_bits(1)];
    let default = [-0.0_f64, 0.0, 3.0];
    let custom = |name| AttributeSemantic::Custom(CustomAttributeSemantic::new(name).unwrap());
    let mut attributes = [
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            &[1],
            &values,
            &default,
        ),
        GeometryAttributeAuthoring::shared(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(0),
        ),
        GeometryAttributeAuthoring::sparse_u32(
            custom("test:a"),
            AttributeDomain::Vertex,
            2,
            3,
            &[2],
            &[u32::MAX, 0],
            &[1, 2],
        ),
        GeometryAttributeAuthoring::shared(
            custom("test:b"),
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(2),
        ),
        GeometryAttributeAuthoring::sparse_i32(
            custom("test:c"),
            AttributeDomain::Vertex,
            2,
            3,
            &[0],
            &[i32::MIN, i32::MAX],
            &[-1, 0],
        ),
        GeometryAttributeAuthoring::shared(
            custom("test:d"),
            AttributeDomain::Vertex,
            GeometryAttributeLocalId::new(4),
        ),
    ];
    assert_eq!(
        measure(GeometryAuthoringBatch::new(
            &meshes,
            &primitives,
            &mut attributes,
            &[]
        ))
        .semantic_cell_count(),
        2 * (7 + 5 + 5) + 24
    );
    let geometry = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        0,
        0,
    );
    let primitive = &geometry.primitives()[0];
    for definition in [0, 2, 4] {
        let original = primitive.attribute(definition).unwrap().0;
        let consumer = primitive.attribute(definition + 1).unwrap().0;
        assert_eq!(consumer.element_count, 3);
        assert_eq!(consumer.lanes, original.lanes);
        assert!(std::ptr::eq(
            original.payload.as_ref(),
            consumer.payload.as_ref(),
        ));
    }
    let StoredAttributePayload::SparseF64 {
        indices,
        values: retained,
        default: retained_default,
    } = primitive.attribute(1).unwrap().0.payload.as_ref()
    else {
        panic!("shared sparse F64 changed representation");
    };
    assert_eq!(indices, &[1]);
    assert_eq!(
        retained
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        values.map(f64::to_bits),
    );
    assert_eq!(
        retained_default
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        default.map(f64::to_bits),
    );
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = primitive.attribute(3).unwrap().0.payload.as_ref()
    else {
        panic!("shared sparse U32 changed representation");
    };
    assert_eq!(indices, &[2]);
    assert_eq!(values, &[u32::MAX, 0]);
    assert_eq!(default, &[1, 2]);
    let StoredAttributePayload::SparseI32 {
        indices,
        values,
        default,
    } = primitive.attribute(5).unwrap().0.payload.as_ref()
    else {
        panic!("shared sparse I32 changed representation");
    };
    assert_eq!(indices, &[0]);
    assert_eq!(values, &[i32::MIN, i32::MAX]);
    assert_eq!(default, &[-1, 0]);
}

#[test]
fn precision_contract_f64_builtins_reject_nonfinite_dense_sparse_and_default_writes() {
    let positions = [0.0_f32; 3];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let one_attribute = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let two_attributes = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    for (semantic, lanes) in [
        (AttributeSemantic::Position, 3),
        (AttributeSemantic::Normal, 3),
        (AttributeSemantic::Tangent, 4),
        (AttributeSemantic::Texcoord(1), 2),
        (AttributeSemantic::Color(0), 4),
    ] {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for location in 0..3 {
                let mut values = [1.0_f64; 4];
                let mut default = [0.0_f64; 4];
                let lane_count = usize::from(lanes);
                if location == 2 {
                    default[lane_count - 1] = invalid;
                } else {
                    values[lane_count - 1] = invalid;
                }
                let attribute = if location == 0 {
                    GeometryAttributeAuthoring::f64(
                        semantic.clone(),
                        AttributeDomain::Vertex,
                        lanes,
                        &values[..lane_count],
                    )
                } else {
                    GeometryAttributeAuthoring::sparse_f64(
                        semantic.clone(),
                        AttributeDomain::Vertex,
                        lanes,
                        1,
                        &[0],
                        &values[..lane_count],
                        &default[..lane_count],
                    )
                };
                let mut attributes = [
                    GeometryAttributeAuthoring::f32(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        &positions,
                        Presence::Absent,
                    ),
                    attribute,
                ];
                let (primitives, attributes, attribute_index) =
                    if semantic == AttributeSemantic::Position {
                        (&one_attribute, &mut attributes[1..], 0)
                    } else {
                        (&two_attributes, &mut attributes[..], 1)
                    };
                let scalar_index = if location == 2 {
                    2 * lane_count - 1
                } else {
                    lane_count - 1
                };
                assert_eq!(
                    reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                        &meshes,
                        primitives,
                        attributes,
                        &[],
                    )),
                    (attribute_index, scalar_index)
                );
            }
        }
    }
}

#[test]
fn precision_contract_f64_admission_keeps_builtin_lanes_and_domains() {
    let values = [0.0_f64; 5];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for (semantic, domain, lanes) in [
        (AttributeSemantic::Position, AttributeDomain::Corner, 3),
        (AttributeSemantic::Position, AttributeDomain::Vertex, 2),
        (AttributeSemantic::Normal, AttributeDomain::Face, 2),
        (AttributeSemantic::Normal, AttributeDomain::Vertex, 2),
        (AttributeSemantic::Tangent, AttributeDomain::Face, 4),
        (AttributeSemantic::Tangent, AttributeDomain::Corner, 3),
        (AttributeSemantic::Texcoord(0), AttributeDomain::Face, 2),
        (AttributeSemantic::Texcoord(0), AttributeDomain::Vertex, 4),
        (AttributeSemantic::Color(0), AttributeDomain::Vertex, 5),
        (AttributeSemantic::Color(0), AttributeDomain::Corner, 1),
        (AttributeSemantic::Color(0), AttributeDomain::Face, 2),
        (AttributeSemantic::SmoothingGroup, AttributeDomain::Face, 1),
    ] {
        for sparse in [false, true] {
            let mut attributes = [if sparse {
                GeometryAttributeAuthoring::sparse_f64(
                    semantic.clone(),
                    domain,
                    lanes,
                    1,
                    &[],
                    &[],
                    &values[..usize::from(lanes)],
                )
            } else {
                GeometryAttributeAuthoring::f64(
                    semantic.clone(),
                    domain,
                    lanes,
                    &values[..usize::from(lanes)],
                )
            }];
            assert!(matches!(
                reject_geometry(
                    GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
                    0
                ),
                GeometryAuthoringSemanticError::AttributeSchema { attribute: 0 }
            ));
        }
    }
}

#[test]
fn precision_contract_sparse_f64_checks_indices_tuple_shapes_and_domain_cardinality() {
    let positions = [0.0_f32; 9];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let values = [1.0_f64; 6];
    let default = [0.0_f64; 3];
    for case in 0..7 {
        let (logical_count, indices, values, default): (u32, &[u32], &[f64], &[f64]) = match case {
            0 => (3, &[0, 0], &values, &default),
            1 => (3, &[2, 1], &values, &default),
            2 => (3, &[3], &values[..3], &default),
            3 => (3, &[0, 1], &values[..3], &default),
            4 => (3, &[0], &values[..2], &default),
            5 => (3, &[0], &values[..3], &default[..2]),
            6 => (2, &[0], &values[..3], &default),
            _ => unreachable!(),
        };
        let mut attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Normal,
                AttributeDomain::Corner,
                3,
                logical_count,
                indices,
                values,
                default,
            ),
        ];
        let error = reject_geometry(
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            0,
        );
        match case {
            0 | 1 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SparseIndexOrder {
                    attribute: 1,
                    element: 1
                }
            )),
            2 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SparseIndexOutOfRange {
                    attribute: 1,
                    element: 0,
                    index: 3,
                    logical_count: 3
                }
            )),
            3 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SparseValueCount {
                    attribute: 1,
                    index_count: 2,
                    value_elements: 1
                }
            )),
            4 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::AttributeScalarShape {
                    attribute: 1,
                    lanes: 3
                }
            )),
            5 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::SparseDefaultShape {
                    attribute: 1,
                    lanes: 3,
                    actual: 2
                }
            )),
            6 => assert!(matches!(
                error,
                GeometryAuthoringSemanticError::AttributeCardinality {
                    attribute: 1,
                    domain: AttributeDomain::Corner,
                    expected: 3,
                    actual: 2
                }
            )),
            _ => unreachable!(),
        }
    }
}

#[test]
fn native_fields_retain_all_four_widths_and_exact_sparse_defaults() {
    let f32_values = [-0.0_f32, f32::from_bits(1), 16_777_216.0];
    let f64_values = [-0.0_f64, f64::from_bits(1), 1.0e200];
    let u32_values = [0, 16_777_217, u32::MAX];
    let i32_values = [i32::MIN, -1, i32::MAX];
    let name = |value| AttributeSemantic::Custom(CustomAttributeSemantic::new(value).unwrap());
    let mut attributes = [
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[1.0e200; 9],
        ),
        GeometryAttributeAuthoring::f32(
            name("ply:a"),
            AttributeDomain::Vertex,
            1,
            &f32_values,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f64(name("ply:b"), AttributeDomain::Corner, 1, &f64_values),
        GeometryAttributeAuthoring::u32(name("ply:c"), AttributeDomain::Face, 1, &u32_values),
        GeometryAttributeAuthoring::i32(name("ply:d"), AttributeDomain::Vertex, 1, &i32_values),
        GeometryAttributeAuthoring::sparse_f32(
            name("ply:e"),
            AttributeDomain::Vertex,
            1,
            3,
            &[2],
            &f32_values[1..2],
            &f32_values[..1],
        ),
        GeometryAttributeAuthoring::sparse_f64(
            name("ply:f"),
            AttributeDomain::Corner,
            1,
            3,
            &[1],
            &f64_values[2..],
            &f64_values[..1],
        ),
        GeometryAttributeAuthoring::sparse_u32(
            name("ply:g"),
            AttributeDomain::Face,
            1,
            3,
            &[2],
            &u32_values[2..],
            &u32_values[1..2],
        ),
        GeometryAttributeAuthoring::sparse_i32(
            name("ply:h"),
            AttributeDomain::Vertex,
            1,
            3,
            &[0],
            &i32_values[..1],
            &i32_values[2..],
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 9),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let retained = build_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        0,
        0,
    );
    let storage = &retained;
    let StoredAttributePayload::DenseF32(values) = storage.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("F32 dense")
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        f32_values.map(f32::to_bits)
    );
    let StoredAttributePayload::DenseF64(values) = storage.primitives()[0]
        .attributes()
        .get(2)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("F64 dense")
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        f64_values.map(f64::to_bits)
    );
    let StoredAttributePayload::DenseU32(values) = storage.primitives()[0]
        .attributes()
        .get(3)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("U32 dense")
    };
    assert_eq!(values, &u32_values);
    let StoredAttributePayload::DenseI32(values) = storage.primitives()[0]
        .attributes()
        .get(4)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("I32 dense")
    };
    assert_eq!(values, &i32_values);
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = storage.primitives()[0]
        .attributes()
        .get(5)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("F32 sparse")
    };
    assert_eq!(indices, &[2]);
    assert_eq!(values[0].to_bits(), 1);
    assert_eq!(default[0].to_bits(), (-0.0_f32).to_bits());
    let StoredAttributePayload::SparseF64 {
        indices,
        values,
        default,
    } = storage.primitives()[0]
        .attributes()
        .get(6)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("F64 sparse")
    };
    assert_eq!(indices, &[1]);
    assert_eq!(values[0].to_bits(), 1.0e200_f64.to_bits());
    assert_eq!(default[0].to_bits(), (-0.0_f64).to_bits());
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = storage.primitives()[0]
        .attributes()
        .get(7)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("U32 sparse")
    };
    assert_eq!(indices, &[2]);
    assert_eq!(values, &[u32::MAX]);
    assert_eq!(default, &[16_777_217]);
    let StoredAttributePayload::SparseI32 {
        indices,
        values,
        default,
    } = storage.primitives()[0]
        .attributes()
        .get(8)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!("I32 sparse")
    };
    assert_eq!(indices, &[0]);
    assert_eq!(values, &[i32::MIN]);
    assert_eq!(default, &[i32::MAX]);
    assert_eq!(storage.primitives()[0].attributes()[8].element_count, 3);
    assert_eq!(
        storage.primitives()[0]
            .secondary()
            .unwrap()
            .as_ref()
            .names(),
        b"ply:aply:bply:cply:dply:eply:fply:gply:h"
    );
    for (local, expected) in (1..9).zip([
        "ply:a", "ply:b", "ply:c", "ply:d", "ply:e", "ply:f", "ply:g", "ply:h",
    ]) {
        let (attribute, names) = storage.primitives()[0].attribute(local).unwrap();
        let StoredAttributeSemantic::Custom(name) = attribute.semantic else {
            panic!("custom field semantic")
        };
        assert_eq!(name.get(names), Some(expected));
    }
}

#[test]
fn sparse_f64_storage_depends_on_explicit_values_and_one_default_not_logical_count() {
    let default = [-0.0_f64, f64::from_bits(1), 1.0e200];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    for count in [0, u32::MAX] {
        let mut attributes = [GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            count,
            &[],
            &[],
            &default,
        )];
        let input = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
        let construction = measure(input);
        assert_eq!(construction.semantic_cell_count(), 3);
        let mut operation = fixture_operation();
        let (retained, completed) = operation
            .with_output_execution(|execution| {
                let before = execution.consumed_work()?;
                let storage =
                    execution.with_output_storage(|storage| construction.retain(storage, 0, 0))?;
                Ok::<
                    _,
                    StoreOutputStorageBuildError<
                        GeometryConstructionRejection<Infallible>,
                        Dimension,
                    >,
                >((storage, execution.consumed_work()? - before))
            })
            .unwrap();
        let retained = finish_output(operation, retained);
        let storage = &retained;
        let StoredAttributePayload::SparseF64 {
            indices,
            values,
            default: stored_default,
        } = storage.primitives()[0]
            .attributes()
            .get(0)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("empty sparse field")
        };
        assert!(indices.is_empty());
        assert!(values.is_empty());
        assert_eq!(stored_default.len(), 3);
        assert_eq!(storage.primitives()[0].vertex_count, count);
        assert_eq!(storage.primitives()[0].attributes()[0].element_count, count);
        assert_eq!(
            stored_default
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            default.map(f64::to_bits)
        );
        assert!(completed < 32);
        drop(retained);
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let invalid_default = [default[0], default[1], invalid];
            let mut attributes = [GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                count,
                &[],
                &[],
                &invalid_default,
            )];
            assert_eq!(
                reject_nonfinite_geometry(GeometryAuthoringBatch::new(
                    &meshes,
                    &primitives,
                    &mut attributes,
                    &[]
                )),
                (0, 2)
            );
        }
    }
}
