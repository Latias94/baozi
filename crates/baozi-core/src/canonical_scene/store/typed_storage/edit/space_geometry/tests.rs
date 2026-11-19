use super::*;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    Dimension, GeometryFacts, GeometryFixture, GeometryFixtureData, GeometryFixtures,
    finish_geometry_edit, fixture_operation, geometry_facts,
};
use crate::canonical_scene::store::typed_storage::indices::PrimitiveFieldChanges;
use crate::canonical_scene::store::typed_storage::tests::{relation_appearance, relation_nodes};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance, StoredNodeIndex,
    StoredPrimitiveView, TableRange, TextRange,
};
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace};
use crate::space_conversion::TargetSpace;

mod rounded;

#[derive(Default)]
struct Control {
    completed: u64,
    reject_before: Option<u64>,
}
impl Control {
    fn step<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, u64> {
        if self.reject_before == Some(self.completed) {
            return Err(self.completed);
        }
        let result = action();
        self.completed += 1;
        Ok(result)
    }
}
impl TypedStorageBuildControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, u64> {
        self.step(action)
    }
    fn run_string_units<R>(&mut self, bytes: u16, action: impl FnOnce() -> R) -> Result<R, u64> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.step(|| ())?;
        }
        self.step(action)
    }
}
impl TypedStorageValidationControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, u64> {
        self.step(action).map(Some)
    }
}

fn values<T: Copy>(pool: &mut Vec<T>, values: &[T]) -> TableRange<T> {
    let start = pool.len();
    pool.extend_from_slice(values);
    TableRange::new(start, values.len())
}
fn empty() -> GeometryFixtureData {
    GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    }
}
fn fixture(build: impl FnOnce(&mut GeometryFixtures) -> GeometryFixtureData) -> GeometryFixture {
    let mut fixtures = GeometryFixtures::new();
    let data = build(&mut fixtures);
    fixtures.finish(data)
}
fn converted(
    source: GeometryFixture,
    conversion: SpaceConversion,
) -> (GeometryStorage, GeometryFacts) {
    let facts = geometry_facts(&source);
    let plan = GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
    let mut operation = fixture_operation();
    let value = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let output = finish_geometry_edit(operation, source.data, value);
    for (row, original) in output.primitives().iter().zip(facts.primitives()) {
        assert_eq!(std::ptr::from_ref(row) as usize, original.owner_backing);
        assert_eq!(
            row.secondary()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            original.secondary_backing,
        );
        assert_eq!(
            row.primary()
                .names_owner()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            original.names_owner_backing[0],
        );
        assert_eq!(
            row.secondary()
                .and_then(|owner| owner.as_ref().names_owner())
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            original.names_owner_backing[1],
        );
    }
    (output, facts)
}
fn attribute(
    fixtures: &mut GeometryFixtures,
    attributes: &mut Vec<StoredAttribute>,
    semantic: StoredAttributeSemantic,
    domain: AttributeDomain,
    lanes: u8,
    count: u32,
    payload: StoredAttributePayload,
) {
    attributes.push(StoredAttribute {
        source_origin: None,
        tangent_conventions: if semantic == StoredAttributeSemantic::Tangent {
            Some(crate::canonical_scene::store::typed_storage::StoredTangentConventions::UNKNOWN)
        } else {
            None
        },
        semantic,
        domain,
        lanes,
        element_count: count,
        payload: fixtures.field(payload),
    });
}
fn finish_fixture(
    fixtures: &mut GeometryFixtures,
    storage: &mut GeometryFixtureData,
    fields: (Vec<StoredAttribute>, Vec<u8>),
    topology: TopologyKind,
    shape: [u32; 3],
    boundaries: Option<&[u32]>,
    indices: Option<&[u32]>,
) {
    let (attributes, names) = fields;
    let [vertices, corners, faces] = shape;
    storage.primitives.push(fixtures.primitive(
        StoredPrimitiveView {
            topology,
            vertex_count: vertices,
            corner_count: corners,
            face_count: faces,
            material: crate::MaterialAssignment::Unspecified,
        },
        indices,
        boundaries,
        attributes,
        names,
    ));
    let name = TextRange(values(&mut storage.names, b"shared"));
    storage.logical_meshes.push(StoredLogicalMesh {
        primitives: TableRange::new(0, 1),
        name: Some(name),
    });
    storage.mesh_instances.extend([
        StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
        StoredMeshInstance {
            owner_node: StoredNodeIndex(2),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
    ]);
}
fn conversion(hand: Handedness, units: f64, winding: FrontFaceWinding) -> SpaceConversion {
    SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(hand, Axis::PositiveY, Axis::NegativeZ, units, winding).unwrap(),
        None,
    )
    .unwrap()
}
fn reflected() -> SpaceConversion {
    conversion(Handedness::Left, 0.5, FrontFaceWinding::CounterClockwise)
}
fn winding_only() -> SpaceConversion {
    conversion(Handedness::Right, 1.0, FrontFaceWinding::Clockwise)
}
fn triangle_data(fixtures: &mut GeometryFixtures, indexed: bool) -> GeometryFixtureData {
    triangle_data_with_fields(fixtures, indexed, |_, _, _| {})
}
fn triangle_data_with_fields(
    fixtures: &mut GeometryFixtures,
    indexed: bool,
    change: impl FnOnce(&mut GeometryFixtures, &mut Vec<StoredAttribute>, &mut Vec<u8>),
) -> GeometryFixtureData {
    let mut storage = empty();
    let mut attributes = Vec::new();
    let mut names = Vec::new();
    let vertices = if indexed { 4 } else { 6 };
    let positions = [
        [1.0, 2.0, 3.0],
        [4.0, 5.0, 6.0],
        [7.0, 8.0, 9.0],
        [10.0, 11.0, 12.0],
        [13.0, 14.0, 15.0],
        [16.0, 17.0, 18.0],
    ];
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        vertices,
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
            positions[..vertices as usize].as_flattened(),
        )),
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Normal,
        AttributeDomain::Vertex,
        3,
        vertices,
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
            vec![[2.0, 3.0, 5.0]; vertices as usize].as_flattened(),
        )),
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Normal,
        AttributeDomain::Corner,
        3,
        6,
        StoredAttributePayload::SparseF32 {
            indices: vec![1, 2, 4],
            values: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0, 7.0, 11.0, 13.0, 2.0, 3.0, 5.0]),
            default: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0]),
        },
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Tangent,
        AttributeDomain::Vertex,
        4,
        vertices,
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
            vec![[2.0, 3.0, 5.0, 1.0]; vertices as usize].as_flattened(),
        )),
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Tangent,
        AttributeDomain::Corner,
        4,
        6,
        StoredAttributePayload::SparseF32 {
            indices: vec![1, 2, 5],
            values: FiniteScalarPool::fixture(&[
                2.0, 3.0, 5.0, -0.0, 7.0, 11.0, 13.0, -1.0, 17.0, 19.0, 23.0, 1.0,
            ]),
            default: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0, -0.0]),
        },
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Texcoord(0),
        AttributeDomain::Corner,
        2,
        6,
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, 10.0, 1.0, 11.0, 2.0, 12.0, 3.0, 13.0, 4.0, 14.0, 5.0, 15.0,
        ])),
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::Color(0),
        AttributeDomain::Face,
        3,
        2,
        StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, -0.0, 1.0, 0.5, 1.0, -0.0,
        ])),
    );
    attribute(
        fixtures,
        &mut attributes,
        StoredAttributeSemantic::SmoothingGroup,
        AttributeDomain::Face,
        1,
        2,
        StoredAttributePayload::DenseU32(vec![u32::MAX, 0]),
    );
    change(fixtures, &mut attributes, &mut names);
    finish_fixture(
        fixtures,
        &mut storage,
        (attributes, names),
        TopologyKind::TriangleList,
        [vertices, 6, 2],
        None,
        indexed.then_some(&[0, 1, 2, 2, 1, 3][..]),
    );
    storage
}
fn triangles(indexed: bool) -> GeometryFixture {
    fixture(|fixtures| triangle_data(fixtures, indexed))
}
fn opaque() -> GeometryFixture {
    fixture(|fixtures| {
        let mut storage = empty();
        let mut attributes = Vec::new();
        let mut names = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            6,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[0.0; 18])),
        );
        for kind in 0..7 {
            let name = [b't', b'e', b's', b't', b':', b'a' + kind];
            let semantic = StoredAttributeSemantic::Custom(TextRange(values(&mut names, &name)));
            let payload = match kind {
                0 => StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[
                    -0.0,
                    f32::from_bits(1),
                    f32::MAX,
                    -1.0,
                    2.0,
                    3.0,
                ])),
                1 => StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&[
                    f64::from_bits(1),
                    -0.0,
                    f64::MAX,
                    -f64::MAX,
                    3.0,
                    4.0,
                ])),
                2 => StoredAttributePayload::DenseU32(vec![0, u32::MAX, 1, 2, 3, 4]),
                3 => StoredAttributePayload::DenseI32(vec![i32::MIN, -1, 0, 1, i32::MAX, 2]),
                4 => StoredAttributePayload::SparseF32 {
                    indices: vec![1, 2, 5],
                    values: FiniteScalarPool::fixture(&[7.0, -0.0, 11.0, 13.0, 7.0, -0.0]),
                    default: FiniteScalarPool::fixture(&[7.0, -0.0]),
                },
                5 => StoredAttributePayload::SparseU32 {
                    indices: vec![1, 2, 5],
                    values: vec![0, u32::MAX, 7, 11, 0, u32::MAX],
                    default: vec![0, u32::MAX],
                },
                _ => StoredAttributePayload::SparseI32 {
                    indices: vec![2, 4, 5],
                    values: vec![i32::MIN, -7, i32::MAX],
                    default: vec![-7],
                },
            };
            attribute(
                fixtures,
                &mut attributes,
                semantic,
                AttributeDomain::Corner,
                if matches!(kind, 4 | 5) { 2 } else { 1 },
                6,
                payload,
            );
        }
        finish_fixture(
            fixtures,
            &mut storage,
            (attributes, names),
            TopologyKind::TriangleList,
            [6, 6, 2],
            None,
            None,
        );
        storage
    })
}
fn topology_fixture(topology: TopologyKind, empty_primitive: bool) -> GeometryFixture {
    fixture(|fixtures| {
        let mut storage = empty();
        let mut attributes = Vec::new();
        let corners = if empty_primitive { 0 } else { 4 };
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            corners,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&vec![
                1.0;
                corners as usize * 3
            ])),
        );
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            2,
            corners,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&vec![
                2.0;
                corners as usize * 2
            ])),
        );
        let faces = if empty_primitive {
            0
        } else {
            match topology {
                TopologyKind::Points | TopologyKind::LineLoop => 4,
                TopologyKind::LineList
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan => 2,
                TopologyKind::LineStrip => 3,
                TopologyKind::Polygons => 1,
                _ => unreachable!(),
            }
        };
        let ids = [0, 1, 2, 3];
        finish_fixture(
            fixtures,
            &mut storage,
            (attributes, Vec::new()),
            topology,
            [corners, corners, faces],
            (topology == TopologyKind::Polygons).then_some(if empty_primitive {
                &[]
            } else {
                &[4]
            }),
            Some(&ids[..corners as usize]),
        );
        storage
    })
}
fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}
fn dense_f32(storage: &GeometryStorage, index: usize) -> &[f32] {
    dense_f32_attribute(storage.primitives()[0].attributes().get(index).unwrap())
}
fn dense_f32_attribute(attribute: &StoredAttribute) -> &[f32] {
    let StoredAttributePayload::DenseF32(values) = attribute.payload.as_ref() else {
        panic!("expected DenseF32")
    };
    values
}
fn assert_relations(storage: &GeometryStorage) {
    let mut control = Control::default();
    assert_eq!(
        storage.validate_relations(&mut control, &relation_nodes(3), &relation_appearance(0)),
        Ok(Ok(true))
    );
}
#[test]
fn space_conversion_checks_remapped_indices_at_the_actual_write_boundary() {
    for vertex_count in [0, 3] {
        let source = triangles(true);
        let indices = source.primitives()[0].indices().unwrap();
        let capacity = capacity::<u32>(indices.len()).unwrap();
        let mut values = GeometryU32Pool::allocate::<u64>(capacity).unwrap();
        let result = values.append_indices(
            capacity,
            0,
            vertex_count,
            (0..indices.len()).map(|corner| {
                let origin = corner_ordinal(corner, true).unwrap();
                Ok((origin, indices[origin]))
            }),
            &mut Control::default(),
        );
        let expected = if vertex_count == 0 { (0, 0) } else { (5, 3) };
        assert!(matches!(result, Err(GeometryIndexWriteError::OutOfRange(
            GeometryIndexOutOfRange { primitive: 0, corner, index, vertex_count: count }
        )) if (corner, index) == expected && count == vertex_count));
        assert_eq!(
            values.as_slice(),
            if vertex_count == 0 {
                &[][..]
            } else {
                &[0, 2, 1, 2][..]
            }
        );
        assert_eq!(source.primitives()[0].vertex_count, 4);
        assert_eq!(
            source.primitives()[0].indices(),
            Some(&[0, 1, 2, 2, 1, 3][..])
        );
    }
}

#[test]
fn sparse_selector_writes_check_the_receiving_domain_and_order_before_append() {
    for (ids, remap, expected) in [
        (&[0, 0][..], false, &[0][..]),
        (&[2, 1][..], false, &[2][..]),
        (&[1, 3][..], false, &[1][..]),
        (&[0, 3][..], true, &[0][..]),
    ] {
        for stop in [None, Some(1)] {
            let capacity = capacity::<u32>(ids.len()).unwrap();
            let mut output = allocate::<u32, u64>(capacity).unwrap();
            let mut control = Control {
                reject_before: stop,
                ..Control::default()
            };
            let result = copy_sparse_indices(ids, 3, remap, &mut output, capacity, &mut control);
            if stop.is_some() {
                assert!(matches!(result, Err(TypedStorageBuildError::Control(1))));
                assert_eq!(control.completed, 1);
            } else {
                assert!(matches!(result, Err(TypedStorageBuildError::Invariant)));
                assert_eq!(control.completed, 2);
            }
            assert_eq!(output.as_slice(), expected);
        }
    }
    let capacity = capacity::<u32>(2).unwrap();
    let mut output = allocate::<u32, u64>(capacity).unwrap();
    copy_sparse_indices(
        &[1, 2],
        3,
        true,
        &mut output,
        capacity,
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(output, [1, 2]);
}

#[test]
fn default_only_integer_attributes_keep_exact_values_and_empty_explicit_fields() {
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        let mut names = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[0.0; 9])),
        );
        let semantic =
            StoredAttributeSemantic::Custom(TextRange(values(&mut names, b"test:default")));
        attribute(
            fixtures,
            &mut attributes,
            semantic,
            AttributeDomain::Vertex,
            2,
            3,
            StoredAttributePayload::SparseU32 {
                indices: vec![],
                values: vec![],
                default: vec![0, u32::MAX],
            },
        );
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, names),
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    assert_relations(&source);
    let (output, source) = converted(source, winding_only());
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = output.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert!(indices.is_empty());
    assert!(values.is_empty());
    assert_eq!(default, &[0, u32::MAX]);
    assert!(std::ptr::eq(
        source.primitives()[0]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref(),
        output.primitives()[0]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
    ));
    assert_eq!(
        &output.primitives()[0].field_backings()[2..],
        &source.primitives()[0].fields_backing[2..]
    );
    assert_relations(&output);
}

#[test]
fn precision_contract_space_conversion_transports_f64_builtins_without_narrowing() {
    let next_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        for (semantic, lanes, tuple) in [
            (
                StoredAttributeSemantic::Position,
                3,
                &[16_777_217.0, -0.0, f64::from_bits(1)][..],
            ),
            (
                StoredAttributeSemantic::Normal,
                3,
                &[next_one, -0.0, 2.0][..],
            ),
            (
                StoredAttributeSemantic::Tangent,
                4,
                &[-0.0, 1.0, 0.0, -0.0][..],
            ),
            (
                StoredAttributeSemantic::Texcoord(0),
                2,
                &[16_777_217.0, f64::from_bits(1)][..],
            ),
        ] {
            attribute(
                fixtures,
                &mut attributes,
                semantic,
                AttributeDomain::Vertex,
                lanes,
                1,
                StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(tuple)),
            );
        }
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            TopologyKind::Points,
            [1, 1, 1],
            None,
            None,
        );
        source
    });
    let (output, _source) = converted(source, reflected());
    let expected = [
        &[-33_554_434.0, -0.0, f64::from_bits(2)][..],
        &[-next_one, -0.0, 2.0][..],
        &[0.0, 1.0, 0.0, 0.0][..],
        &[16_777_217.0, f64::from_bits(1)][..],
    ];
    for (attribute, expected) in output.primitives()[0].attributes().iter().zip(expected) {
        let StoredAttributePayload::DenseF64(values) = attribute.payload.as_ref() else {
            panic!("F64 width must survive")
        };
        assert!(
            values
                .iter()
                .map(|value| value.to_bits())
                .eq(expected.iter().map(|value| value.to_bits()))
        );
    }
    assert_relations(&output);
}

#[test]
fn precision_contract_space_conversion_rejects_true_f64_overflow_and_underflow() {
    for (point, conversion, expected) in [
        (
            [f64::MAX, 0.0, 0.0],
            reflected(),
            NumericConversionError::NonFiniteOutput,
        ),
        (
            [f64::from_bits(1), 0.0, 0.0],
            conversion(Handedness::Right, 2.0, FrontFaceWinding::CounterClockwise),
            NumericConversionError::UnderflowToZero,
        ),
    ] {
        let source = fixture(|fixtures| {
            let mut source = empty();
            let mut attributes = Vec::new();
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                1,
                StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&point)),
            );
            finish_fixture(
                fixtures,
                &mut source,
                (attributes, Vec::new()),
                TopologyKind::Points,
                [1, 1, 1],
                None,
                None,
            );
            source
        });
        let facts = geometry_facts(&source);
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(GeometrySpacePlanError::Numeric { attribute: 0, source }) if source == expected)
        );
        facts.assert_unchanged(&source);
    }
}

#[test]
fn precision_contract_sparse_f64_conversion_remaps_explicit_values_and_transforms_default() {
    let next_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&[
                1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
            ])),
        );
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Normal,
            AttributeDomain::Corner,
            3,
            3,
            StoredAttributePayload::SparseF64 {
                indices: vec![1, 2],
                values: FiniteScalarPool::fixture(&[
                    next_one,
                    -0.0,
                    2.0,
                    3.0,
                    0.0,
                    f64::from_bits(1),
                ]),
                default: FiniteScalarPool::fixture(&[-0.0, 1.0, f64::from_bits(1)]),
            },
        );
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            Some(&[0, 1, 2]),
        );
        source
    });
    let (output, _source) = converted(source, reflected());
    let StoredAttributePayload::SparseF64 {
        indices,
        values,
        default,
    } = output.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 2]);
    assert!(
        values.iter().map(|value| value.to_bits()).eq([
            -3.0_f64,
            0.0,
            f64::from_bits(1),
            -next_one,
            -0.0,
            2.0
        ]
        .map(f64::to_bits))
    );
    assert!(
        default
            .iter()
            .map(|value| value.to_bits())
            .eq([0.0_f64, 1.0, f64::from_bits(1)].map(f64::to_bits))
    );
    assert_relations(&output);
}

#[test]
fn face_normals_convert_in_place_order_while_secondary_face_fields_share_their_block() {
    for sparse in [false, true] {
        let source = fixture(|fixtures| {
            let mut source = empty();
            let mut attributes = Vec::new();
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                6,
                StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&[1.0; 18])),
            );
            let payload = if sparse {
                StoredAttributePayload::SparseF64 {
                    indices: vec![1],
                    values: FiniteScalarPool::fixture(&[7.0, 11.0, 13.0]),
                    default: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0]),
                }
            } else {
                StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&[
                    2.0, 3.0, 5.0, 7.0, 11.0, 13.0,
                ]))
            };
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Normal,
                AttributeDomain::Face,
                3,
                2,
                payload,
            );
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Color(0),
                AttributeDomain::Face,
                3,
                2,
                StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[
                    0.0, -0.0, 1.0, 0.5, 1.0, -0.0,
                ])),
            );
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::SmoothingGroup,
                AttributeDomain::Face,
                1,
                2,
                StoredAttributePayload::DenseU32(vec![u32::MAX, 0]),
            );
            finish_fixture(
                fixtures,
                &mut source,
                (attributes, Vec::new()),
                TopologyKind::TriangleList,
                [6, 6, 2],
                None,
                None,
            );
            source
        });
        assert_relations(&source);
        let (output, source) = converted(source, reflected());
        let primitive = &output.primitives()[0];
        assert_eq!(primitive.primary().attributes().len(), 2);
        assert_eq!(primitive.attributes().len(), 4);
        assert_eq!(primitive.indices(), Some(&[0, 2, 1, 3, 5, 4][..]));
        assert_ne!(
            primitive.field_backings()[0],
            source.primitives()[0].fields_backing[0]
        );
        assert_eq!(
            &primitive.field_backings()[2..],
            &source.primitives()[0].fields_backing[2..]
        );
        for local in [2, 3] {
            assert!(std::ptr::eq(
                primitive.attributes().get(local).unwrap().payload.as_ref(),
                source.primitives()[0].attributes()[local].payload.as_ref()
            ));
        }
        drop(source);
        match primitive.attributes().get(1).unwrap().payload.as_ref() {
            StoredAttributePayload::DenseF64(values) => {
                assert_eq!(&**values, &[-2.0, 3.0, 5.0, -7.0, 11.0, 13.0]);
            }
            StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } => {
                assert_eq!(indices, &[1]);
                assert_eq!(&**values, &[-7.0, 11.0, 13.0]);
                assert_eq!(&**default, &[-2.0, 3.0, 5.0]);
            }
            _ => panic!("expected original F64 face normal precision"),
        }
        assert_relations(&output);
    }
}

#[test]
fn geometry_conversion_retains_each_tangent_declaration_and_its_schema_ranges() {
    use crate::canonical_scene::store::typed_storage::{
        StoredTangentBasis, StoredTangentConventions, StoredTangentEncoding,
    };
    for conversion in [
        winding_only(),
        conversion(Handedness::Left, 1.0, FrontFaceWinding::Clockwise),
    ] {
        let source = fixture(|fixtures| {
            triangle_data_with_fields(fixtures, true, |fixtures, attributes, names| {
                if !conversion.changes_coordinates() {
                    let name = TextRange(values(names, b"test:tail"));
                    attribute(
                        fixtures,
                        attributes,
                        StoredAttributeSemantic::Custom(name),
                        AttributeDomain::Face,
                        1,
                        2,
                        StoredAttributePayload::DenseU32(vec![7, 11]),
                    );
                }
                let basis = TextRange(values(names, b"test:external-basis"));
                let encoding = TextRange(values(names, b"test:external-sign"));
                for attribute in attributes {
                    if attribute.semantic == StoredAttributeSemantic::Tangent {
                        attribute.tangent_conventions =
                            Some(if attribute.domain == AttributeDomain::Vertex {
                                StoredTangentConventions {
                                    basis: StoredTangentBasis::TriangleUvDerivative,
                                    encoding: StoredTangentEncoding::SignInW,
                                }
                            } else {
                                StoredTangentConventions {
                                    basis: StoredTangentBasis::Namespaced {
                                        name: basis,
                                        version: std::num::NonZeroU32::new(2).unwrap(),
                                    },
                                    encoding: StoredTangentEncoding::Namespaced {
                                        name: encoding,
                                        version: std::num::NonZeroU32::new(3).unwrap(),
                                    },
                                }
                            });
                    }
                }
            })
        });
        assert_relations(&source);
        let (output, source) = converted(source, conversion);
        assert_eq!(source.names(), output.names());
        let actual = &output.primitives()[0];
        let backings = actual.field_backings();
        assert_eq!(backings[1], source.primitives()[0].fields_backing[1]);
        assert_eq!(backings[3], source.primitives()[0].fields_backing[3]);
        if conversion.reverse_winding() {
            assert_ne!(backings[2], source.primitives()[0].fields_backing[2]);
        } else {
            assert_eq!(backings[2], source.primitives()[0].fields_backing[2]);
        }
        for (local, (source_attribute, actual_attribute)) in source.primitives()[0]
            .attributes()
            .iter()
            .zip(actual.attributes())
            .enumerate()
        {
            assert_eq!(
                source_attribute.tangent_conventions,
                actual_attribute.tangent_conventions
            );
            assert_eq!(
                source_attribute.source_origin,
                actual_attribute.source_origin
            );
            assert_eq!(
                source.primitives()[0].attribute(local).unwrap().1,
                actual.attribute(local).unwrap().1
            );
        }
        drop(source);
        let (tangent, names) = actual.attribute(4).unwrap();
        let StoredTangentConventions {
            basis: StoredTangentBasis::Namespaced { name: basis, .. },
            encoding: StoredTangentEncoding::Namespaced { name: encoding, .. },
        } = tangent.tangent_conventions.unwrap()
        else {
            panic!("expected namespaced tangent declarations")
        };
        assert_eq!(basis.get(names), Some("test:external-basis"));
        assert_eq!(encoding.get(names), Some("test:external-sign"));
        if !conversion.changes_coordinates() {
            let (attribute, names) = actual.attribute(8).unwrap();
            let StoredAttributeSemantic::Custom(name) = attribute.semantic else {
                panic!("expected secondary custom semantic")
            };
            assert_eq!(name.get(names), Some("test:tail"));
        }
        assert_relations(&output);
    }
}

#[test]
fn indexed_and_nonindexed_reflection_preserve_vertex_identity_and_pair_all_corner_payloads() {
    for indexed in [true, false] {
        let source = triangles(indexed);
        assert_relations(&source);
        let (output, source) = converted(source, reflected());
        let actual = &output;
        assert_relations(actual);
        assert_eq!(
            actual.primitives()[0].vertex_count,
            if indexed { 4 } else { 6 }
        );
        assert_eq!(actual.primitives()[0].corner_count, 6);
        assert_eq!(actual.primitives()[0].face_count, 2);
        assert_eq!(
            actual.primitives()[0].attributes().len(),
            source.primitives()[0].attributes().len()
        );
        assert_eq!(
            actual.logical_meshes()[0].primitives,
            source.logical_meshes()[0].primitives
        );
        assert_eq!(actual.names(), source.names());
        for (source, actual) in source.mesh_instances().iter().zip(actual.mesh_instances()) {
            assert_eq!(source.owner_node, actual.owner_node);
            assert_eq!(source.logical_mesh, actual.logical_mesh);
        }
        assert_eq!(
            actual.primitives()[0].indices(),
            Some(if indexed {
                &[0, 2, 1, 2, 3, 1][..]
            } else {
                &[0, 2, 1, 3, 5, 4][..]
            })
        );
        assert_eq!(
            &dense_f32(actual, 0)[..12],
            &[
                -2.0, 4.0, 6.0, -8.0, 10.0, 12.0, -14.0, 16.0, 18.0, -20.0, 22.0, 24.0
            ]
        );
        assert_eq!(&dense_f32(actual, 1)[..3], &[-2.0, 3.0, 5.0]);
        assert_eq!(&dense_f32(actual, 3)[..4], &[-2.0, 3.0, 5.0, -1.0]);
        assert_eq!(
            dense_f32(actual, 5),
            &[
                0.0, 10.0, 2.0, 12.0, 1.0, 11.0, 3.0, 13.0, 5.0, 15.0, 4.0, 14.0
            ]
        );
        assert_eq!(
            bits(dense_f32(actual, 6)),
            bits(dense_f32_attribute(&source.primitives()[0].attributes()[6]))
        );
        let StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } = actual.primitives()[0]
            .attributes()
            .get(2)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!()
        };
        assert_eq!(indices, &[1, 2, 5]);
        assert_eq!(
            &**values,
            &[-7.0, 11.0, 13.0, -2.0, 3.0, 5.0, -2.0, 3.0, 5.0]
        );
        assert_eq!(&**default, &[-2.0, 3.0, 5.0]);
        let StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } = actual.primitives()[0]
            .attributes()
            .get(4)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!()
        };
        assert_eq!(indices, &[1, 2, 4]);
        assert_eq!(
            bits(values),
            bits(&[
                -7.0, 11.0, 13.0, 1.0, -2.0, 3.0, 5.0, 0.0, -17.0, 19.0, 23.0, -1.0
            ])
        );
        assert_eq!(bits(default), bits(&[-2.0, 3.0, 5.0, 0.0]));
        let StoredAttributePayload::DenseU32(values) = actual.primitives()[0]
            .attributes()
            .get(7)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!()
        };
        assert_eq!(values, &[u32::MAX, 0]);
    }
}

#[test]
fn mixed_primitives_keep_topology_and_attribute_payloads_independent_and_preserve_empty_presence() {
    let source = fixture(|fixtures| {
        let mut source = empty();
        for (position, suffix) in [(1.0, b'a'), (2.0, b'b')] {
            let mut attributes = Vec::new();
            let mut names = Vec::new();
            attribute(
                fixtures,
                &mut attributes,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                3,
                StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[position; 9])),
            );
            let semantic = StoredAttributeSemantic::Custom(TextRange(values(
                &mut names,
                &[b't', b':', suffix],
            )));
            let payload = if suffix == b'a' {
                StoredAttributePayload::SparseU32 {
                    indices: vec![1, 2],
                    values: vec![10, 20],
                    default: vec![30],
                }
            } else {
                StoredAttributePayload::DenseU32(vec![7, 11, 13])
            };
            attribute(
                fixtures,
                &mut attributes,
                semantic,
                AttributeDomain::Corner,
                1,
                3,
                payload,
            );
            source.primitives.push(fixtures.primitive(
                StoredPrimitiveView {
                    topology: TopologyKind::TriangleList,
                    vertex_count: 3,
                    corner_count: 3,
                    face_count: 1,
                    material: crate::MaterialAssignment::Unspecified,
                },
                (suffix == b'b').then_some(&[2, 1, 0][..]),
                None,
                attributes,
                names,
            ));
        }
        source.primitives.push(fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Points,
                vertex_count: 0,
                corner_count: 0,
                face_count: 0,
                material: crate::MaterialAssignment::Unspecified,
            },
            Some(&[]),
            None,
            Vec::new(),
            Vec::new(),
        ));
        let name = TextRange(values(&mut source.names, b"mixed"));
        source.logical_meshes.push(StoredLogicalMesh {
            primitives: TableRange::new(0, 3),
            name: Some(name),
        });
        source
    });
    assert_relations(&source);
    let (output, source) = converted(source, winding_only());
    let actual = &output;
    assert_eq!(actual.primitives()[0].indices(), Some(&[0, 2, 1][..]));
    assert_eq!(actual.primitives()[1].indices(), Some(&[2, 0, 1][..]));
    assert_eq!(actual.primitives()[2].indices(), Some(&[][..]));
    for (row, expected) in [(0, "t:a"), (1, "t:b")] {
        let primitive = &actual.primitives()[row];
        let (attribute, names) = primitive.attribute(1).unwrap();
        let StoredAttributeSemantic::Custom(name) = attribute.semantic else {
            panic!("expected primitive-local custom semantic")
        };
        assert_eq!(name.get(names), Some(expected));
        assert_eq!(names, source.primitives()[row].attribute(1).unwrap().1);
        assert_eq!(
            primitive.field_backings()[3],
            source.primitives()[row].fields_backing[3]
        );
    }
    assert_eq!(
        actual.primitives()[2]
            .topology_payload()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        source.primitives()[2].topology_backing,
    );
    assert_eq!(
        source.primitives()[2].owner_backing,
        std::ptr::from_ref(&actual.primitives()[2]) as usize
    );
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = actual.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 2]);
    assert_eq!(values, &[20, 10]);
    assert_eq!(default, &[30]);
    let StoredAttributePayload::DenseU32(values) = actual.primitives()[1]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(values, &[7, 13, 11]);
    assert_relations(actual);
}

#[test]
fn reflection_with_opposite_target_winding_changes_tangent_w_without_corner_reordering() {
    let source = triangles(false);
    let conversion = conversion(Handedness::Left, 1.0, FrontFaceWinding::Clockwise);
    assert!(!conversion.reverse_winding());
    let (output, source) = converted(source, conversion);
    assert!(output.primitives()[0].indices().is_none());
    assert!(std::ptr::eq(
        source.primitives()[0].attributes()[5].payload.as_ref(),
        output.primitives()[0]
            .attributes()
            .get(5)
            .unwrap()
            .payload
            .as_ref()
    ));
    assert_eq!(
        &output.primitives()[0].field_backings()[2..],
        &source.primitives()[0].fields_backing[2..]
    );
    assert_eq!(
        bits(dense_f32(&output, 5)),
        bits(dense_f32_attribute(&source.primitives()[0].attributes()[5]))
    );
    assert_eq!(&dense_f32(&output, 3)[..4], &[-2.0, 3.0, 5.0, -1.0]);
    assert_relations(&output);
}

#[test]
fn winding_only_converts_all_seven_opaque_shapes_and_retains_explicit_defaults_and_scalar_bits() {
    let source = opaque();
    assert_relations(&source);
    let (output, source) = converted(source, winding_only());
    let actual = &output;
    assert_eq!(actual.names(), source.names());
    assert_eq!(
        actual.primitives()[0].attribute(1).unwrap().1,
        source.primitives()[0].attribute(1).unwrap().1
    );
    assert_ne!(
        actual.primitives()[0].field_backings()[2],
        source.primitives()[0].fields_backing[2]
    );
    assert_eq!(
        actual.primitives()[0].field_backings()[3],
        source.primitives()[0].fields_backing[3]
    );
    for local in 1..8 {
        let (attribute, names) = actual.primitives()[0].attribute(local).unwrap();
        let StoredAttributeSemantic::Custom(name) = attribute.semantic else {
            panic!("expected secondary custom semantic")
        };
        assert_eq!(
            name.get(names),
            Some(format!("test:{}", char::from(b'a' + local as u8 - 1)).as_str())
        );
    }
    assert_eq!(
        bits(dense_f32(actual, 1)),
        bits(&[-0.0, f32::MAX, f32::from_bits(1), -1.0, 3.0, 2.0])
    );
    let StoredAttributePayload::DenseF64(values) = actual.primitives()[0]
        .attributes()
        .get(2)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert!(
        values.iter().map(|v| v.to_bits()).eq([
            f64::from_bits(1),
            f64::MAX,
            -0.0,
            -f64::MAX,
            4.0,
            3.0
        ]
        .map(f64::to_bits))
    );
    let StoredAttributePayload::DenseU32(values) = actual.primitives()[0]
        .attributes()
        .get(3)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(values, &[0, 1, u32::MAX, 2, 4, 3]);
    let StoredAttributePayload::DenseI32(values) = actual.primitives()[0]
        .attributes()
        .get(4)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(values, &[i32::MIN, 0, -1, 1, 2, i32::MAX]);
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = actual.primitives()[0]
        .attributes()
        .get(5)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 2, 4]);
    assert_eq!(bits(values), bits(&[11.0, 13.0, 7.0, -0.0, 7.0, -0.0]));
    assert_eq!(bits(default), bits(&[7.0, -0.0]));
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = actual.primitives()[0]
        .attributes()
        .get(6)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 2, 4]);
    assert_eq!(values, &[7, 11, 0, u32::MAX, 0, u32::MAX]);
    assert_eq!(default, &[0, u32::MAX]);
    let StoredAttributePayload::SparseI32 {
        indices,
        values,
        default,
    } = actual.primitives()[0]
        .attributes()
        .get(7)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 4, 5]);
    assert_eq!(values, &[i32::MIN, i32::MAX, -7]);
    assert_eq!(default, &[-7]);
    assert_relations(actual);
}

#[test]
fn no_flip_preserves_strip_fan_polygon_and_linear_topology_backings() {
    for topology in [
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
        TopologyKind::Polygons,
        TopologyKind::Points,
        TopologyKind::LineList,
        TopologyKind::LineStrip,
        TopologyKind::LineLoop,
    ] {
        let source = topology_fixture(topology, false);
        assert_relations(&source);
        let conversion = conversion(Handedness::Left, 0.5, FrontFaceWinding::Clockwise);
        let (output, source) = converted(source, conversion);
        let actual = &output;
        assert_eq!(actual.primitives()[0].topology, topology);
        assert!(actual.primitives().topologies().contains(topology));
        assert_eq!(
            actual.primitives().topologies().has_surfaces(),
            matches!(
                topology,
                TopologyKind::TriangleStrip | TopologyKind::TriangleFan | TopologyKind::Polygons
            )
        );
        assert_eq!(
            actual.primitives()[0].polygon_face_sizes(),
            source.primitives()[0].polygon_face_sizes()
        );
        assert_eq!(
            actual.primitives()[0].indices(),
            source.primitives()[0].indices()
        );
        assert_eq!(
            actual.primitives()[0]
                .topology_payload()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            source.primitives()[0].topology_backing,
        );
        assert!(std::ptr::eq(
            source.primitives()[0].attributes()[1].payload.as_ref(),
            actual.primitives()[0]
                .attributes()
                .get(1)
                .unwrap()
                .payload
                .as_ref()
        ));
        assert_relations(actual);
    }
}

#[test]
fn reverse_winding_rejects_nonempty_unsupported_topologies_but_accepts_empty_and_linear_rows() {
    for topology in [
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
        TopologyKind::Polygons,
    ] {
        let source = topology_fixture(topology, false);
        let facts = geometry_facts(&source);
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()),
            Err(GeometrySpacePlanError::UnsupportedTopology { primitive: 0, topology: actual }) if actual == topology)
        );
        facts.assert_unchanged(&source);
        let source = topology_fixture(topology, true);
        let (output, _source) = converted(source, reflected());
        assert_relations(&output);
    }
    for topology in [
        TopologyKind::Points,
        TopologyKind::LineList,
        TopologyKind::LineStrip,
        TopologyKind::LineLoop,
    ] {
        let source = topology_fixture(topology, false);
        let (output, source) = converted(source, reflected());
        assert_eq!(
            output.primitives()[0].indices(),
            source.primitives()[0].indices()
        );
        assert_eq!(
            output.primitives()[0]
                .topology_payload()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            source.primitives()[0].topology_backing,
        );
        assert_relations(&output);
    }
}

#[test]
fn planning_rejects_actual_dense_or_sparse_numeric_errors() {
    for (value, conversion, expected) in [
        (
            f32::MAX,
            reflected(),
            NumericConversionError::NonFiniteOutput,
        ),
        (
            f32::from_bits(1),
            conversion(Handedness::Right, 2.0, FrontFaceWinding::CounterClockwise),
            NumericConversionError::UnderflowToZero,
        ),
    ] {
        let source = fixture(|fixtures| {
            triangle_data_with_fields(fixtures, true, |fixtures, attributes, _| {
                let mut positions = dense_f32_attribute(&attributes[0]).to_vec();
                positions[0] = value;
                attributes[0].payload = fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&positions),
                ));
            })
        });
        let facts = geometry_facts(&source);
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(GeometrySpacePlanError::Numeric { attribute: 0, source }) if source == expected)
        );
        facts.assert_unchanged(&source);
    }
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::SparseF32 {
                indices: vec![],
                values: FiniteScalarPool::fixture(&[]),
                default: FiniteScalarPool::fixture(&[f32::MAX, 0.0, 0.0]),
            },
        );
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    assert_relations(&source);
    let facts = geometry_facts(&source);
    assert!(matches!(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()),
        Err(GeometrySpacePlanError::Numeric {
            attribute: 0,
            source: NumericConversionError::NonFiniteOutput
        })
    ));
    facts.assert_unchanged(&source);
}

#[test]
fn planning_allocates_nothing_and_actual_writes_obey_work_admission() {
    let source = triangles(false);
    let facts = geometry_facts(&source);
    let mut planned = None;
    let mut preflight = Control::default();
    let allocations = allocation_counter::measure(|| {
        planned = Some(GeometrySpacePlan::try_new(&source, reflected(), &mut preflight).unwrap());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    let plan = planned.unwrap();
    assert_eq!(plan.changed_primitives, 1);
    assert!(plan.row_capacity.is_none());
    for stop in [0, preflight.completed / 2, preflight.completed - 1] {
        let mut control = Control {
            reject_before: Some(stop),
            ..Control::default()
        };
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, reflected(), &mut control), Err(GeometrySpacePlanError::Control(actual)) if actual == stop)
        );
        assert_eq!(control.completed, stop);
        facts.assert_unchanged(&source);
    }
    let mut operation = fixture_operation();
    let result = operation.with_output_execution(|execution| {
        execution.tighten_remaining_work(0)?;
        execution.with_output_storage(|storage| plan.retain(storage))
    });
    assert!(matches!(
        result,
        Err(StoreOutputStorageBuildError::Runtime(
            StoreRuntimeError::Ledger(_)
        ))
    ));
    assert_eq!(source.primitives()[0].indices(), None);
    facts.assert_unchanged(&source);

    let source = fixture(|fixtures| {
        triangle_data_with_fields(fixtures, true, |fixtures, attributes, _| {
            attributes[0].payload = fixtures.field(StoredAttributePayload::DenseF32(
                FiniteScalarPool::fixture(&[1.0; 12]),
            ));
        })
    });
    let conversion = SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveZ,
            Axis::NegativeX,
            1.0,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap();
    let facts = geometry_facts(&source);
    let plan = GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
    let mut operation = fixture_operation();
    let changes = operation
        .with_output_execution(|execution| {
            execution.tighten_remaining_work(55)?;
            let changes = execution.with_output_storage(|storage| plan.retain(storage))?;
            assert_eq!(execution.consumed_work()?, 54);
            Ok::<_, GeometryEditBuildError<Dimension>>(changes)
        })
        .unwrap();
    assert_eq!(
        bits(dense_f32(&source, 1)),
        bits(&[2.0, 3.0, 5.0].repeat(4))
    );
    let output = finish_geometry_edit(operation, source.data, changes);
    assert_eq!(bits(dense_f32(&output, 0)), bits(&[1.0; 12]));
    assert_eq!(
        bits(dense_f32(&output, 1)),
        bits(&[5.0, 2.0, 3.0].repeat(4))
    );
    assert_eq!(&dense_f32(&output, 3)[..4], &[5.0, 2.0, 3.0, 1.0]);
    for local in [0, 5, 6, 7] {
        assert!(std::ptr::eq(
            facts.primitives()[0].attributes()[local].payload.as_ref(),
            output.primitives()[0]
                .attributes()
                .get(local)
                .unwrap()
                .payload
                .as_ref()
        ));
    }
    assert_eq!(
        output.primitives()[0]
            .topology_payload()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        facts.primitives()[0].topology_backing,
    );
    assert_relations(&output);
}

#[test]
fn transformed_field_factories_preserve_exact_work_and_interrupted_prefixes() {
    let source = triangles(true);
    let facts = geometry_facts(&source);
    let plan = GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    for attribute in source.primitives()[0].attributes() {
        let remap = attribute.domain == AttributeDomain::Corner;
        let spatial = changed_spatial(attribute, reflected()).unwrap();
        let capacities = payload_capacities(attribute.payload.as_ref()).unwrap();
        let mut control = Control::default();
        let (_payload, _) = plan
            .copy_payload(attribute, remap, spatial, capacities, &mut control)
            .unwrap();
        let expected = control.completed;
        for stop in [0, expected / 2, expected - 1] {
            let mut control = Control {
                reject_before: Some(stop),
                ..Control::default()
            };
            assert!(
                matches!(plan.copy_payload(attribute, remap, spatial, capacities, &mut control),
                Err(TypedStorageBuildError::Control(actual)) if actual == stop)
            );
            assert_eq!(control.completed, stop);
            facts.assert_unchanged(&source);
        }
    }
}

#[test]
fn sparse_vertex_positions_scale_explicit_values_and_default_without_remapping_vertex_ids() {
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::SparseF32 {
                indices: vec![1],
                values: FiniteScalarPool::fixture(&[5.0, 7.0, 11.0]),
                default: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0]),
            },
        );
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    let (output, _source) = converted(source, reflected());
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = output.primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1]);
    assert_eq!(&**values, &[-10.0, 14.0, 22.0]);
    assert_eq!(&**default, &[-4.0, 6.0, 10.0]);
    assert_eq!(output.primitives()[0].indices(), Some(&[0, 2, 1][..]));
    assert_relations(&output);
}

#[test]
fn empty_geometry_and_zero_explicit_sparse_payloads_keep_presence_and_exact_work() {
    let source = fixture(|_| empty());
    let unit_conversion = conversion(Handedness::Right, 0.5, FrontFaceWinding::CounterClockwise);
    let (output, _source) = converted(source, unit_conversion);
    assert!(output.primitives().is_empty());
    assert_eq!(output.attribute_count(), 0);
    assert!(output.logical_meshes().is_empty());
    assert!(output.mesh_instances().is_empty());
    assert!(output.names().is_empty());
    assert_relations(&output);
    let source = fixture(|fixtures| {
        let mut source = empty();
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::SparseF32 {
                indices: vec![],
                values: FiniteScalarPool::fixture(&[]),
                default: FiniteScalarPool::fixture(&[2.0, 3.0, 5.0]),
            },
        );
        finish_fixture(
            fixtures,
            &mut source,
            (attributes, Vec::new()),
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    let plan =
        GeometrySpacePlan::try_new(&source, unit_conversion, &mut Control::default()).unwrap();
    assert_eq!(plan.changed_primitives, 1);
    assert!(plan.row_capacity.is_none());
    let (output, _source) = converted(source, unit_conversion);
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = output.primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert!(indices.is_empty());
    assert!(values.is_empty());
    assert_eq!(&**default, &[4.0, 6.0, 10.0]);
    assert_relations(&output);
}

#[test]
fn complete_space_conversion_retains_dense_field_groups_and_original_rows() {
    let mut source = fixture(|fixtures| {
        let mut source = triangle_data(fixtures, false);
        let mut second = triangle_data(fixtures, false);
        source.primitives.append(&mut second.primitives);
        source.logical_meshes[0].primitives = TableRange::new(0, 2);
        source
    });
    let plan = GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    assert_eq!(plan.changed_primitives, 2);
    let capacity = plan.row_capacity.unwrap();
    assert_eq!(capacity.desired_capacity(), 2);
    assert_eq!(
        capacity.envelope_delta_bytes().unwrap(),
        (2 * std::mem::size_of::<PrimitiveFieldChanges>()) as u64
    );
    let mut operation = fixture_operation();
    let mut retained = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let GeometryChanges::Bulk { fields, stats } = retained.as_ref() else {
        panic!("complete changed coverage retains dense field groups")
    };
    assert_eq!(fields.len(), 2);
    assert_eq!(fields.capacity(), 2);
    let expected_attributes = source.attribute_count();
    assert_eq!(stats.attribute_count, expected_attributes);
    let facts = geometry_facts(&source);
    facts.assert_reversible(&mut source.data, retained.as_mut());
    let output = finish_geometry_edit(operation, source.data, retained);
    assert_eq!(output.primitives().len(), 2);
    assert_eq!(output.attribute_count(), expected_attributes);
    assert_eq!(
        output.primitives()[0].attributes()[0].element_count,
        output.primitives()[1].attributes()[0].element_count
    );
    for (row, original) in output.primitives().iter().zip(facts.primitives()) {
        assert_eq!(std::ptr::from_ref(row) as usize, original.owner_backing);
        assert_eq!(
            row.secondary()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            original.secondary_backing,
        );
        assert_eq!(row.field_backings()[1], original.fields_backing[1]);
        assert_eq!(row.field_backings()[3], original.fields_backing[3]);
    }
    assert_relations(&output);
}

#[test]
fn unit_only_conversion_shares_numeric_fields_and_preserves_topology_after_facts_drop() {
    let source = fixture(|fixtures| {
        let mut source = triangle_data_with_fields(fixtures, true, |_, attributes, _| {
            attributes[1].payload = attributes[0].payload.share();
        });
        let mut attributes = Vec::new();
        attribute(
            fixtures,
            &mut attributes,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[0.0, -0.0, 0.0])),
        );
        source.primitives.push(fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Points,
                vertex_count: 1,
                corner_count: 1,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            None,
            attributes,
            Vec::new(),
        ));
        source.logical_meshes[0].primitives = TableRange::new(0, 2);
        source
    });
    assert!(std::ptr::eq(
        source.primitives()[0].attributes()[0].payload.as_ref(),
        source.primitives()[0].attributes()[1].payload.as_ref(),
    ));
    let conversion = conversion(Handedness::Right, 0.5, FrontFaceWinding::CounterClockwise);
    let (output, source) = converted(source, conversion);
    let actual = &output;
    assert_eq!(
        [
            actual.logical_meshes().as_ptr() as usize,
            actual.mesh_instances().as_ptr() as usize,
            actual.names().as_ptr() as usize
        ],
        source.directory_backing
    );
    assert_eq!(
        std::ptr::from_ref(&actual.primitives()[0]) as usize,
        source.primitives_backing
    );
    assert_ne!(
        actual.primitives()[0].field_backings()[0],
        source.primitives()[0].fields_backing[0]
    );
    assert_eq!(
        &actual.primitives()[0].field_backings()[2..],
        &source.primitives()[0].fields_backing[2..]
    );
    assert_eq!(
        std::ptr::from_ref(&actual.primitives()[1]) as usize,
        source.primitives()[1].owner_backing
    );
    assert_eq!(
        actual.primitives()[1].field_backings(),
        source.primitives()[1].fields_backing
    );
    assert_eq!(actual.attribute_count(), 9);
    for index in [1, 2, 3, 4, 5, 6, 7] {
        assert!(
            std::ptr::eq(
                source.primitives()[0].attributes()[index].payload.as_ref(),
                actual.primitives()[0]
                    .attributes()
                    .get(index)
                    .unwrap()
                    .payload
                    .as_ref()
            ),
            "field {index}"
        );
    }
    assert!(!std::ptr::eq(
        source.primitives()[0].attributes()[0].payload.as_ref(),
        actual.primitives()[0]
            .attributes()
            .get(0)
            .unwrap()
            .payload
            .as_ref()
    ));
    assert_eq!(
        actual.primitives()[0]
            .topology_payload()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        source.primitives()[0].topology_backing,
    );
    assert_relations(actual);
    drop(source);
    assert_eq!(
        actual.logical_meshes()[0].name.unwrap().get(actual.names()),
        Some("shared")
    );
    assert_eq!(&dense_f32(actual, 0)[..3], &[2.0, 4.0, 6.0]);
    assert_eq!(&dense_f32(actual, 1)[..3], &[1.0, 2.0, 3.0]);
    assert_eq!(
        actual.primitives()[0].indices(),
        Some(&[0, 1, 2, 2, 1, 3][..])
    );
    assert_relations(actual);
}
