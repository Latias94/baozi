use super::*;

use crate::attribute::{AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::construction::SceneConstructionLimits;
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneConstructionTerminal, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LogicalMorphAuthoring,
    NodeAuthoringBatch, Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch,
    SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::{SceneSpace, SceneValidationLimits};

fn attribute_scene(data: AttributeData<'_>, count: u32) -> ValidatedScene {
    let semantic = AttributeSemantic::Custom(CustomAttributeSemantic::new("test:element").unwrap());
    let domain = AttributeDomain::Vertex;
    let authored = match data {
        AttributeData::DenseF32 { lanes, values } => {
            GeometryAttributeAuthoring::f32(semantic, domain, lanes, values, Presence::Absent)
        }
        AttributeData::DenseF64 { lanes, values } => {
            GeometryAttributeAuthoring::f64(semantic, domain, lanes, values)
        }
        AttributeData::DenseU32 { lanes, values } => {
            GeometryAttributeAuthoring::u32(semantic, domain, lanes, values)
        }
        AttributeData::DenseI32 { lanes, values } => {
            GeometryAttributeAuthoring::i32(semantic, domain, lanes, values)
        }
        AttributeData::SparseF32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => GeometryAttributeAuthoring::sparse_f32(
            semantic,
            domain,
            lanes,
            logical_count,
            indices,
            values,
            default,
        ),
        AttributeData::SparseF64 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => GeometryAttributeAuthoring::sparse_f64(
            semantic,
            domain,
            lanes,
            logical_count,
            indices,
            values,
            default,
        ),
        AttributeData::SparseU32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => GeometryAttributeAuthoring::sparse_u32(
            semantic,
            domain,
            lanes,
            logical_count,
            indices,
            values,
            default,
        ),
        AttributeData::SparseI32 {
            lanes,
            logical_count,
            indices,
            values,
            default,
        } => GeometryAttributeAuthoring::sparse_i32(
            semantic,
            domain,
            lanes,
            logical_count,
            indices,
            values,
            default,
        ),
    };
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(1, 2),
        ),
    ];
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            domain,
            3,
            &[],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            domain,
            3,
            count,
            &[],
            &[],
            &[0.0; 3],
        ),
        authored,
    ];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    );
    let terminal = NodeSceneTestTransaction::try_new(
        SceneConstructionLimits {
            operation_live_bytes: u64::MAX,
            dimension_live_bytes: u64::MAX,
            attempted_work: u64::MAX,
            consumed_work: u64::MAX,
        },
        input,
        // Large logical sparse ranges retain only their explicit values and defaults.
        SceneValidationLimits::default().with_max_payload_cells(u64::MAX),
    )
    .expect("attribute Scene input")
    .finish_draft()
    .expect("attribute Scene construction")
    .complete_for_test()
    .expect("attribute Scene publication");
    let NodeSceneConstructionTerminal::Success(parts) = terminal else {
        panic!("valid attribute Scene was rejected")
    };
    ValidatedScene::from_node_scene(parts.scene)
}

fn attribute(scene: &ValidatedScene) -> AttributeRef<'_> {
    let value = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .nth(1)
        .unwrap()
        .attribute(
            AttributeSemanticRef::Custom("test:element"),
            AttributeDomain::Vertex,
        )
        .expect("authored custom attribute");
    assert_eq!(value.metadata_owner().generation(), scene.generation());
    // The preceding primitive makes the canonical primitive row differ from the field's local row.
    assert_eq!(
        value.metadata_owner().descriptor(),
        crate::SceneProfileOwner::Attribute {
            primitive: 1,
            local: 1
        }
    );
    value
}

#[test]
fn attribute_handles_resolve_by_primitive_and_local_field() {
    let scene = attribute_scene(
        AttributeData::DenseF32 {
            lanes: 1,
            values: &[7.0, 11.0],
        },
        2,
    );
    let primitive = scene.meshes().next().unwrap().primitives().nth(1).unwrap();
    let field = attribute(&scene);
    let handle: crate::AttributeId = field.id();
    assert_eq!(handle.primitive(), primitive.id());
    assert_eq!(handle.generation(), scene.generation());
    assert_eq!(handle.local(), 1);
    let resolved = scene.attribute(handle).unwrap();
    assert_eq!(resolved.id(), handle);
    assert_eq!(
        resolved.semantic(),
        AttributeSemanticRef::Custom("test:element")
    );
    assert!(matches!(
        resolved.data(),
        AttributeData::DenseF32 { lanes: 1, values } if values == [7.0, 11.0]
    ));
    let first = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(first.positions().unwrap().id().local(), 0);
    assert_eq!(primitive.positions().unwrap().id().local(), 0);
    assert_ne!(
        first.positions().unwrap().id(),
        primitive.positions().unwrap().id()
    );
    let mut spatial = primitive.spatial_attributes();
    assert_eq!(spatial.len(), 1);
    assert_eq!(
        spatial.next_back().unwrap().id(),
        primitive.positions().unwrap().id()
    );
    assert!(spatial.next().is_none());
    let mut attributes = primitive.attributes();
    assert_eq!(attributes.len(), 2);
    let last = attributes.next_back().unwrap();
    assert_eq!(last.id(), handle);
    assert_eq!(last.semantic(), resolved.semantic());
    assert_eq!(last.data(), resolved.data());
    assert_eq!(attributes.len(), 1);
    assert_eq!(
        attributes.next().unwrap().id(),
        primitive.positions().unwrap().id()
    );
    assert!(attributes.next_back().is_none());
    assert_eq!(
        scene.attribute(primitive.id().attribute(2)).unwrap_err(),
        SceneLookupError::OutOfRange {
            kind: SceneEntityKind::Attribute,
            length: 2,
        }
    );
    let other = attribute_scene(
        AttributeData::DenseF32 {
            lanes: 1,
            values: &[7.0, 11.0],
        },
        2,
    );
    assert!(matches!(
        other.attribute(handle),
        Err(SceneLookupError::GenerationMismatch { expected, actual, .. })
        if expected == other.generation() && actual == scene.generation()
    ));
}

#[test]
fn dense_elements_borrow_all_four_scalar_types_without_changing_bits() {
    let floats = [-0.0, f32::from_bits(1), 0.5, 1.0, -2.0, f32::MAX];
    let doubles = [
        -0.0,
        f64::from_bits(1),
        f64::from_bits(0x3ff0_0000_0000_0001),
        f64::MAX,
    ];
    let unsigned = [0, u32::MAX];
    let signed = [i32::MIN, -1, 0, i32::MAX];
    let authored_floats = floats.map(f32::to_bits);
    let authored_doubles = doubles.map(f64::to_bits);
    let authored_unsigned = unsigned;
    let authored_signed = signed;
    let f32_scene = attribute_scene(
        AttributeData::DenseF32 {
            lanes: 3,
            values: &floats,
        },
        2,
    );
    let f64_scene = attribute_scene(
        AttributeData::DenseF64 {
            lanes: 2,
            values: &doubles,
        },
        2,
    );
    let u32_scene = attribute_scene(
        AttributeData::DenseU32 {
            lanes: 1,
            values: &unsigned,
        },
        2,
    );
    let i32_scene = attribute_scene(
        AttributeData::DenseI32 {
            lanes: 2,
            values: &signed,
        },
        2,
    );

    let f32s = attribute(&f32_scene);
    let f64s = attribute(&f64_scene);
    let u32s = attribute(&u32_scene);
    let i32s = attribute(&i32_scene);

    let AttributeData::DenseF32 { values: floats, .. } = f32s.data() else {
        panic!("stored F32 values")
    };
    let AttributeData::DenseF64 {
        values: doubles, ..
    } = f64s.data()
    else {
        panic!("stored F64 values")
    };
    let AttributeData::DenseU32 {
        values: unsigned, ..
    } = u32s.data()
    else {
        panic!("stored U32 values")
    };
    let AttributeData::DenseI32 { values: signed, .. } = i32s.data() else {
        panic!("stored I32 values")
    };
    assert!(
        floats
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_floats)
    );
    assert!(
        doubles
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_doubles)
    );
    assert_eq!(unsigned, authored_unsigned);
    assert_eq!(signed, authored_signed);

    let Some(AttributeElement::F32(first)) = f32s.element(0) else {
        panic!("F32 element")
    };
    let Some(AttributeElement::F32(last)) = f32s.element(1) else {
        panic!("F32 element")
    };
    assert!(std::ptr::eq(first, &floats[..3]));
    assert!(std::ptr::eq(last, &floats[3..]));
    assert_eq!(
        [first[0].to_bits(), first[1].to_bits()],
        [(-0.0_f32).to_bits(), 1]
    );

    let Some(AttributeElement::F64(first)) = f64s.element(0) else {
        panic!("F64 element")
    };
    let Some(AttributeElement::F64(last)) = f64s.element(1) else {
        panic!("F64 element")
    };
    assert!(std::ptr::eq(first, &doubles[..2]));
    assert!(std::ptr::eq(last, &doubles[2..]));
    assert_eq!(
        [first[0].to_bits(), first[1].to_bits()],
        [(-0.0_f64).to_bits(), 1]
    );
    assert_eq!(last[0].to_bits(), 0x3ff0_0000_0000_0001);
    assert!(
        matches!(u32s.element(1), Some(AttributeElement::U32(value)) if std::ptr::eq(value, &unsigned[1..]))
    );
    assert!(
        matches!(i32s.element(0), Some(AttributeElement::I32(value)) if std::ptr::eq(value, &signed[..2]))
    );
    assert!(
        matches!(i32s.element(1), Some(AttributeElement::I32(value)) if std::ptr::eq(value, &signed[2..]))
    );
    for value in [f32s, f64s, u32s, i32s] {
        assert_eq!(value.element(value.len()), None);
        assert_eq!(value.element(usize::MAX), None);
    }
}

#[test]
fn sparse_elements_borrow_explicit_or_default_sources_for_all_four_scalar_types() {
    let indices = [0, 2, 5];
    let floats = [0.0, -0.0, 0.25, -0.5, f32::from_bits(1), 1.0];
    let float_default = [0.0, -0.0];
    let doubles = [
        0.0,
        -0.0,
        16_777_217.0,
        f64::from_bits(1),
        f64::MAX,
        -f64::MAX,
    ];
    let double_default = [0.0, -0.0];
    let unsigned = [0, 9, u32::MAX];
    let unsigned_default = [0];
    let signed = [0, i32::MIN, i32::MAX];
    let signed_default = [0];
    let authored_floats = floats.map(f32::to_bits);
    let authored_float_default = float_default.map(f32::to_bits);
    let authored_doubles = doubles.map(f64::to_bits);
    let authored_double_default = double_default.map(f64::to_bits);
    let authored_unsigned = unsigned;
    let authored_unsigned_default = unsigned_default;
    let authored_signed = signed;
    let authored_signed_default = signed_default;
    let f32_scene = attribute_scene(
        AttributeData::SparseF32 {
            lanes: 2,
            logical_count: 7,
            indices: &indices,
            values: &floats,
            default: &float_default,
        },
        7,
    );
    let u32_scene = attribute_scene(
        AttributeData::SparseU32 {
            lanes: 1,
            logical_count: 7,
            indices: &indices,
            values: &unsigned,
            default: &unsigned_default,
        },
        7,
    );
    let f64_scene = attribute_scene(
        AttributeData::SparseF64 {
            lanes: 2,
            logical_count: 7,
            indices: &indices,
            values: &doubles,
            default: &double_default,
        },
        7,
    );
    let i32_scene = attribute_scene(
        AttributeData::SparseI32 {
            lanes: 1,
            logical_count: 7,
            indices: &indices,
            values: &signed,
            default: &signed_default,
        },
        7,
    );

    let f32s = attribute(&f32_scene);
    let f64s = attribute(&f64_scene);
    let u32s = attribute(&u32_scene);
    let i32s = attribute(&i32_scene);

    let AttributeData::SparseF32 {
        indices: float_indices,
        values: floats,
        default: float_default,
        ..
    } = f32s.data()
    else {
        panic!("stored sparse F32 values")
    };
    let AttributeData::SparseF64 {
        indices: double_indices,
        values: doubles,
        default: double_default,
        ..
    } = f64s.data()
    else {
        panic!("stored sparse F64 values")
    };
    let AttributeData::SparseU32 {
        values: unsigned,
        default: unsigned_default,
        ..
    } = u32s.data()
    else {
        panic!("stored sparse U32 values")
    };
    let AttributeData::SparseI32 {
        values: signed,
        default: signed_default,
        ..
    } = i32s.data()
    else {
        panic!("stored sparse I32 values")
    };
    assert!(
        floats
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_floats)
    );
    assert!(
        float_default
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_float_default)
    );
    assert!(
        doubles
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_doubles)
    );
    assert!(
        double_default
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_double_default)
    );
    assert_eq!(unsigned, authored_unsigned);
    assert_eq!(unsigned_default, authored_unsigned_default);
    assert_eq!(signed, authored_signed);
    assert_eq!(signed_default, authored_signed_default);
    assert_eq!(float_indices, indices);
    assert_eq!(double_indices, indices);

    for (index, explicit) in [(0, 0), (2, 1), (5, 2)] {
        assert!(
            matches!(f32s.element(index), Some(AttributeElement::F32(value)) if std::ptr::eq(value, &floats[explicit * 2..explicit * 2 + 2]))
        );
        assert!(
            matches!(f64s.element(index), Some(AttributeElement::F64(value)) if std::ptr::eq(value, &doubles[explicit * 2..explicit * 2 + 2]))
        );
        assert!(
            matches!(u32s.element(index), Some(AttributeElement::U32(value)) if std::ptr::eq(value, &unsigned[explicit..explicit + 1]))
        );
        assert!(
            matches!(i32s.element(index), Some(AttributeElement::I32(value)) if std::ptr::eq(value, &signed[explicit..explicit + 1]))
        );
    }
    for index in [1, 3, 4, 6] {
        assert!(
            matches!(f32s.element(index), Some(AttributeElement::F32(value)) if std::ptr::eq(value, float_default))
        );
        assert!(
            matches!(f64s.element(index), Some(AttributeElement::F64(value)) if std::ptr::eq(value, double_default))
        );
        assert!(
            matches!(u32s.element(index), Some(AttributeElement::U32(value)) if std::ptr::eq(value, unsigned_default))
        );
        assert!(
            matches!(i32s.element(index), Some(AttributeElement::I32(value)) if std::ptr::eq(value, signed_default))
        );
    }
    // Equal explicit/default zeros remain distinguishable through the original data slices.
    let Some(AttributeElement::F32(explicit)) = f32s.element(0) else {
        panic!("explicit zero")
    };
    let Some(AttributeElement::F32(default)) = f32s.element(1) else {
        panic!("default zero")
    };
    assert_eq!(explicit, default);
    assert!(!std::ptr::eq(explicit, default));
    assert_eq!(default[1].to_bits(), (-0.0_f32).to_bits());
    let AttributeData::SparseF32 {
        indices: retained_indices,
        values,
        default,
        ..
    } = f32s.data()
    else {
        panic!("sparse representation")
    };
    assert!(std::ptr::eq(retained_indices, float_indices));
    assert!(std::ptr::eq(values, floats));
    assert!(std::ptr::eq(default, float_default));
    let Some(AttributeElement::F64(explicit)) = f64s.element(0) else {
        panic!("explicit F64 zero")
    };
    let Some(AttributeElement::F64(default)) = f64s.element(1) else {
        panic!("default F64 zero")
    };
    assert_eq!(explicit, default);
    assert!(!std::ptr::eq(explicit, default));
    assert_eq!(default[1].to_bits(), (-0.0_f64).to_bits());
    let AttributeData::SparseF64 {
        indices: retained_indices,
        values,
        default,
        ..
    } = f64s.data()
    else {
        panic!("sparse F64 representation")
    };
    assert!(std::ptr::eq(retained_indices, double_indices));
    assert!(std::ptr::eq(values, doubles));
    assert!(std::ptr::eq(default, double_default));
    assert_eq!(values[2].to_bits(), 16_777_217.0_f64.to_bits());
    assert_eq!(values[3].to_bits(), 1);
    for value in [f32s, f64s, u32s, i32s] {
        assert_eq!(value.element(7), None);
        assert_eq!(value.element(usize::MAX), None);
    }
}

#[test]
fn maximum_lane_elements_use_the_complete_tuple_in_dense_and_sparse_data() {
    let values: [i32; 48] = std::array::from_fn(|index| index as i32 - 24);
    let default = [i32::MIN; 16];
    let authored_default = default;
    let indices = [0, 1, 3];
    let dense_scene = attribute_scene(
        AttributeData::DenseI32 {
            lanes: 16,
            values: &values,
        },
        3,
    );
    let sparse_scene = attribute_scene(
        AttributeData::SparseI32 {
            lanes: 16,
            logical_count: 4,
            indices: &indices,
            values: &values,
            default: &default,
        },
        4,
    );
    let dense = attribute(&dense_scene);
    let sparse = attribute(&sparse_scene);
    let AttributeData::DenseI32 {
        values: dense_values,
        ..
    } = dense.data()
    else {
        panic!("stored dense maximum-lane values")
    };
    let AttributeData::SparseI32 {
        values: sparse_values,
        default,
        ..
    } = sparse.data()
    else {
        panic!("stored sparse maximum-lane values")
    };
    assert_eq!(dense_values, values);
    assert_eq!(sparse_values, values);
    assert_eq!(default, authored_default);
    assert!(
        matches!(dense.element(2), Some(AttributeElement::I32(value)) if std::ptr::eq(value, &dense_values[32..48]))
    );
    assert!(
        matches!(sparse.element(3), Some(AttributeElement::I32(value)) if std::ptr::eq(value, &sparse_values[32..48]))
    );
    assert!(
        matches!(sparse.element(2), Some(AttributeElement::I32(value)) if std::ptr::eq(value, default))
    );
    assert_eq!(dense.element(3), None);
    assert_eq!(sparse.element(4), None);
    assert_eq!(dense.element(usize::MAX), None);
    assert_eq!(sparse.element(usize::MAX), None);
}

#[test]
fn empty_attributes_and_default_only_sparse_data_observe_the_logical_range() {
    let float_default = [-0.0; 3];
    let double_default = [-0.0_f64, f64::from_bits(1), 16_777_217.0];
    let authored_float_default = float_default.map(f32::to_bits);
    let authored_double_default = double_default.map(f64::to_bits);
    let unsigned_default = [u32::MAX];
    let signed_default = [i32::MIN];
    let empty = [
        AttributeData::DenseF32 {
            lanes: 3,
            values: &[],
        },
        AttributeData::DenseF64 {
            lanes: 1,
            values: &[],
        },
        AttributeData::DenseU32 {
            lanes: 1,
            values: &[],
        },
        AttributeData::DenseI32 {
            lanes: 1,
            values: &[],
        },
        AttributeData::SparseF32 {
            lanes: 3,
            logical_count: 0,
            indices: &[],
            values: &[],
            default: &float_default,
        },
        AttributeData::SparseF64 {
            lanes: 3,
            logical_count: 0,
            indices: &[],
            values: &[],
            default: &double_default,
        },
        AttributeData::SparseU32 {
            lanes: 1,
            logical_count: 0,
            indices: &[],
            values: &[],
            default: &unsigned_default,
        },
        AttributeData::SparseI32 {
            lanes: 1,
            logical_count: 0,
            indices: &[],
            values: &[],
            default: &signed_default,
        },
    ];
    for data in empty {
        let scene = attribute_scene(data, 0);
        let value = attribute(&scene);
        assert_eq!(value.element(0), None);
        assert_eq!(value.element(usize::MAX), None);
    }
    let default_scene = attribute_scene(
        AttributeData::SparseF32 {
            lanes: 3,
            logical_count: u32::MAX,
            indices: &[],
            values: &[],
            default: &float_default,
        },
        u32::MAX,
    );
    let defaults = attribute(&default_scene);
    let AttributeData::SparseF32 {
        default: float_default,
        ..
    } = defaults.data()
    else {
        panic!("stored F32 default")
    };
    assert!(
        float_default
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_float_default)
    );
    let last = u32::MAX as usize - 1;
    assert!(
        matches!(defaults.element(last), Some(AttributeElement::F32(value)) if std::ptr::eq(value, float_default))
    );
    assert_eq!(defaults.element(u32::MAX as usize), None);
    assert_eq!(defaults.element(usize::MAX), None);
    let default_scene = attribute_scene(
        AttributeData::SparseF64 {
            lanes: 3,
            logical_count: u32::MAX,
            indices: &[],
            values: &[],
            default: &double_default,
        },
        u32::MAX,
    );
    let defaults = attribute(&default_scene);
    let AttributeData::SparseF64 {
        default: double_default,
        ..
    } = defaults.data()
    else {
        panic!("stored F64 default")
    };
    assert!(
        double_default
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_double_default)
    );
    assert!(
        matches!(defaults.element(last), Some(AttributeElement::F64(value)) if std::ptr::eq(value, double_default))
    );
    assert_eq!(defaults.element(u32::MAX as usize), None);
    assert_eq!(defaults.element(usize::MAX), None);
}

#[test]
fn element_borrows_outlive_temporary_attribute_views() {
    fn borrow(scene: &ValidatedScene) -> &[f64] {
        let Some(AttributeElement::F64(value)) = attribute(scene).element(1) else {
            panic!("borrowed F64 element")
        };
        value
    }
    let values = [1.0, -0.0, f64::from_bits(1), f64::MAX];
    let authored_values = values.map(f64::to_bits);
    let scene = attribute_scene(
        AttributeData::DenseF64 {
            lanes: 2,
            values: &values,
        },
        2,
    );
    let element = borrow(&scene);
    let AttributeData::DenseF64 { values, .. } = attribute(&scene).data() else {
        panic!("stored F64 values")
    };
    assert!(
        values
            .iter()
            .map(|value| value.to_bits())
            .eq(authored_values)
    );
    assert!(std::ptr::eq(element, &values[2..]));
}

#[test]
fn dense_and_sparse_element_reads_allocate_nothing() {
    let floats = [-0.0, 0.5, 1.0, -1.0];
    let doubles = [-0.0, f64::from_bits(0x3ff0_0000_0000_0001)];
    let unsigned = [u32::MAX, 0];
    let signed = [i32::MIN, i32::MAX];
    let indices = [1];
    let scenes = [
        attribute_scene(
            AttributeData::DenseF32 {
                lanes: 2,
                values: &floats,
            },
            2,
        ),
        attribute_scene(
            AttributeData::DenseF64 {
                lanes: 1,
                values: &doubles,
            },
            2,
        ),
        attribute_scene(
            AttributeData::DenseU32 {
                lanes: 1,
                values: &unsigned,
            },
            2,
        ),
        attribute_scene(
            AttributeData::DenseI32 {
                lanes: 1,
                values: &signed,
            },
            2,
        ),
        attribute_scene(
            AttributeData::SparseF32 {
                lanes: 2,
                logical_count: 3,
                indices: &indices,
                values: &floats[..2],
                default: &floats[2..],
            },
            3,
        ),
        attribute_scene(
            AttributeData::SparseU32 {
                lanes: 1,
                logical_count: 3,
                indices: &indices,
                values: &unsigned[..1],
                default: &unsigned[1..],
            },
            3,
        ),
        attribute_scene(
            AttributeData::SparseF64 {
                lanes: 1,
                logical_count: 3,
                indices: &indices,
                values: &doubles[..1],
                default: &doubles[1..],
            },
            3,
        ),
        attribute_scene(
            AttributeData::SparseI32 {
                lanes: 1,
                logical_count: 3,
                indices: &indices,
                values: &signed[..1],
                default: &signed[1..],
            },
            3,
        ),
    ];
    let attributes = scenes.each_ref().map(attribute);
    let allocations = allocation_counter::measure(|| {
        for value in attributes {
            for index in 0..value.len() {
                assert!(std::hint::black_box(value.element(index)).is_some());
            }
            assert!(std::hint::black_box(value.element(value.len())).is_none());
            assert!(std::hint::black_box(value.element(usize::MAX)).is_none());
        }
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}
