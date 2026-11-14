use super::*;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixture, GeometryFixtureData, GeometryFixtures, derived, finish_output,
};
use crate::canonical_scene::store::typed_storage::geometry::relations::geometry_relation_work;
use crate::canonical_scene::store::typed_storage::tests::{relation_appearance, relation_nodes};
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance, StoredNodeIndex,
    StoredPrimitiveView, TableRange, TextRange,
};
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace};
use crate::space_conversion::TargetSpace;

#[derive(Default)]
struct Control {
    completed: u64,
    reject_before: Option<u64>,
    omit_before: Option<u64>,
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
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, u64> {
        self.step(action)
    }
}
impl TypedStorageValidationControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, u64> {
        if self.omit_before == Some(self.completed) {
            return Ok(None);
        }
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
        primitives: Vec::new().into(),
        attributes: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    }
}
fn fixture(build: impl FnOnce(&mut GeometryFixtures) -> GeometryFixtureData) -> GeometryFixture {
    let mut fixtures = GeometryFixtures::new();
    let data = build(&mut fixtures);
    fixtures.finish(data)
}
fn converted(source: &GeometryFixture, conversion: SpaceConversion) -> GeometryStorage {
    let plan = GeometrySpacePlan::try_new(source, conversion, &mut Control::default()).unwrap();
    let mut operation = derived(&source.lineage);
    let value = operation
        .with_output_execution_from(&source.lineage, |execution| plan.retain(execution))
        .unwrap();
    finish_output(operation, value).0
}
fn attribute(
    fixtures: &mut GeometryFixtures,
    storage: &mut GeometryFixtureData,
    semantic: StoredAttributeSemantic,
    domain: AttributeDomain,
    lanes: u8,
    count: u32,
    payload: StoredAttributePayload,
) {
    storage.attributes.push(StoredAttribute {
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
    topology: TopologyKind,
    shape: [u32; 3],
    boundaries: Option<&[u32]>,
    indices: Option<&[u32]>,
) {
    let [vertices, corners, faces] = shape;
    storage.primitives.push(fixtures.primitive(
        StoredPrimitiveView {
            topology,
            vertex_count: vertices,
            corner_count: corners,
            face_count: faces,
            material: crate::MaterialAssignment::Unspecified,
            attributes: TableRange::new(0, storage.attributes.len()),
        },
        indices,
        boundaries,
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
    let mut storage = empty();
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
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
        &mut storage,
        StoredAttributeSemantic::SmoothingGroup,
        AttributeDomain::Face,
        1,
        2,
        StoredAttributePayload::DenseU32(vec![u32::MAX, 0]),
    );
    finish_fixture(
        fixtures,
        &mut storage,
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
        attribute(
            fixtures,
            &mut storage,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            6,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[0.0; 18])),
        );
        for kind in 0..7 {
            let name = [b't', b'e', b's', b't', b':', b'a' + kind];
            let semantic =
                StoredAttributeSemantic::Custom(TextRange(values(&mut storage.names, &name)));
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
                &mut storage,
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
        let corners = if empty_primitive { 0 } else { 4 };
        attribute(
            fixtures,
            &mut storage,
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
            &mut storage,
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
    dense_f32_attribute(&storage.attributes()[index])
}
fn dense_f32_attribute(attribute: &StoredAttribute) -> &[f32] {
    let StoredAttributePayload::DenseF32(values) = attribute.payload.as_ref() else {
        panic!("expected DenseF32")
    };
    values
}
fn assert_relations(storage: &GeometryStorage) -> u64 {
    let mut control = Control::default();
    assert_eq!(
        storage.validate_relations(&mut control, &relation_nodes(3), &relation_appearance(0)),
        Ok(Ok(true))
    );
    control.completed
}
fn assert_correspondence(plan: GeometrySpacePlan<'_>, output: &GeometryStorage) {
    let mut compared = Control::default();
    assert_eq!(
        plan.validate_correspondence(output, &mut compared),
        Ok(true)
    );
    assert_eq!(compared.completed, plan.correspondence_work());
    assert_eq!(
        assert_relations(output),
        geometry_relation_work(output).unwrap()
    );
}
fn copied_payload(source: &StoredAttributePayload) -> StoredAttributePayload {
    match source {
        StoredAttributePayload::DenseF32(v) => {
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(v))
        }
        StoredAttributePayload::DenseF64(v) => {
            StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(v))
        }
        StoredAttributePayload::DenseU32(v) => StoredAttributePayload::DenseU32(v.clone()),
        StoredAttributePayload::DenseI32(v) => StoredAttributePayload::DenseI32(v.clone()),
        StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } => StoredAttributePayload::SparseF32 {
            indices: indices.clone(),
            values: FiniteScalarPool::fixture(values),
            default: FiniteScalarPool::fixture(default),
        },
        StoredAttributePayload::SparseF64 {
            indices,
            values,
            default,
        } => StoredAttributePayload::SparseF64 {
            indices: indices.clone(),
            values: FiniteScalarPool::fixture(values),
            default: FiniteScalarPool::fixture(default),
        },
        StoredAttributePayload::SparseU32 {
            indices,
            values,
            default,
        } => StoredAttributePayload::SparseU32 {
            indices: indices.clone(),
            values: values.clone(),
            default: default.clone(),
        },
        StoredAttributePayload::SparseI32 {
            indices,
            values,
            default,
        } => StoredAttributePayload::SparseI32 {
            indices: indices.clone(),
            values: values.clone(),
            default: default.clone(),
        },
    }
}
fn copy_fixture(
    source: &GeometryStorage,
    change: impl FnOnce(&mut GeometryFixtures, &mut GeometryFixtureData),
) -> GeometryFixture {
    fixture(|fixtures| {
        let mut storage = empty();
        storage.logical_meshes = source.logical_meshes().to_vec();
        storage.mesh_instances = source.mesh_instances().to_vec();
        storage.names = source.names().to_vec();
        for source in source.attributes() {
            storage.attributes.push(StoredAttribute {
                source_origin: None,
                semantic: source.semantic,
                tangent_conventions: source.tangent_conventions,
                domain: source.domain,
                lanes: source.lanes,
                element_count: source.element_count,
                payload: fixtures.field(copied_payload(source.payload.as_ref())),
            });
        }
        for source in source.primitives() {
            storage.primitives.push(fixtures.primitive(
                source.view(),
                source.indices(),
                source.polygon_face_sizes(),
            ));
        }
        change(fixtures, &mut storage);
        storage
    })
}

#[test]
fn space_conversion_checks_remapped_indices_at_the_actual_write_boundary() {
    for vertex_count in [0, 3] {
        let source = fixture(|fixtures| {
            let mut source = triangle_data(fixtures, true);
            source.primitives[0].vertex_count = vertex_count;
            source
        });
        let plan =
            GeometrySpacePlan::try_new(&source, winding_only(), &mut Control::default()).unwrap();
        let mut operation = derived(&source.lineage);
        let result = operation
            .with_output_execution_from(&source.lineage, |execution| plan.retain(execution));
        assert!(matches!(
            result,
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
        ));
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
        attribute(
            fixtures,
            &mut source,
            StoredAttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[0.0; 9])),
        );
        let semantic =
            StoredAttributeSemantic::Custom(TextRange(values(&mut source.names, b"test:default")));
        attribute(
            fixtures,
            &mut source,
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
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    assert_relations(&source);
    let output = converted(&source, winding_only());
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = output.attributes()[1].payload.as_ref()
    else {
        panic!()
    };
    assert!(indices.is_empty());
    assert!(values.is_empty());
    assert_eq!(default, &[0, u32::MAX]);
    assert!(std::ptr::eq(
        source.attributes()[1].payload.as_ref(),
        output.attributes()[1].payload.as_ref()
    ));
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, winding_only(), &mut Control::default()).unwrap(),
        &output,
    );
}

#[test]
fn precision_contract_space_conversion_transports_f64_builtins_without_narrowing() {
    let next_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let source = fixture(|fixtures| {
        let mut source = empty();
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
                &mut source,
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
            TopologyKind::Points,
            [1, 1, 1],
            None,
            None,
        );
        source
    });
    let output = converted(&source, reflected());
    let expected = [
        &[-33_554_434.0, -0.0, f64::from_bits(2)][..],
        &[-next_one, -0.0, 2.0][..],
        &[0.0, 1.0, 0.0, 0.0][..],
        &[16_777_217.0, f64::from_bits(1)][..],
    ];
    for (attribute, expected) in output.attributes().iter().zip(expected) {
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
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
        &output,
    );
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
            attribute(
                fixtures,
                &mut source,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                1,
                StoredAttributePayload::DenseF64(FiniteScalarPool::fixture(&point)),
            );
            finish_fixture(
                fixtures,
                &mut source,
                TopologyKind::Points,
                [1, 1, 1],
                None,
                None,
            );
            source
        });
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(GeometrySpacePlanError::Numeric { attribute: 0, source }) if source == expected)
        );
    }
}

#[test]
fn precision_contract_sparse_f64_conversion_remaps_explicit_values_and_transforms_default() {
    let next_one = f64::from_bits(1.0_f64.to_bits() + 1);
    let source = fixture(|fixtures| {
        let mut source = empty();
        attribute(
            fixtures,
            &mut source,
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
            &mut source,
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
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            Some(&[0, 1, 2]),
        );
        source
    });
    let output = converted(&source, reflected());
    let StoredAttributePayload::SparseF64 {
        indices,
        values,
        default,
    } = output.attributes()[1].payload.as_ref()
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
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
        &output,
    );
}

#[test]
fn geometry_conversion_retains_each_tangent_declaration_and_its_schema_ranges() {
    use crate::canonical_scene::store::typed_storage::{
        StoredTangentBasis, StoredTangentConventions, StoredTangentEncoding,
    };
    let source = fixture(|fixtures| {
        let mut source = triangle_data(fixtures, true);
        let basis = "test:external-basis";
        let encoding = "test:external-sign";
        let mut names = [basis.as_bytes(), encoding.as_bytes()].concat();
        let schema_bytes = names.len();
        names.extend_from_slice(&source.names);
        source.names = names;
        for attribute in &mut source.attributes {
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
                                name: TextRange(TableRange::new(0, basis.len())),
                                version: std::num::NonZeroU32::new(2).unwrap(),
                            },
                            encoding: StoredTangentEncoding::Namespaced {
                                name: TextRange(TableRange::new(basis.len(), encoding.len())),
                                version: std::num::NonZeroU32::new(3).unwrap(),
                            },
                        }
                    });
            }
        }
        for mesh in &mut source.logical_meshes {
            if let Some(name) = &mut mesh.name {
                name.0 = TableRange::new(name.0.start() + schema_bytes, name.0.len());
            }
        }
        source
    });
    assert_relations(&source);
    let output = converted(&source, winding_only());
    assert_eq!(source.names(), output.names());
    for (source, actual) in source.attributes().iter().zip(output.attributes()) {
        assert_eq!(source.tangent_conventions, actual.tangent_conventions);
    }
    let plan =
        GeometrySpacePlan::try_new(&source, winding_only(), &mut Control::default()).unwrap();
    assert_correspondence(plan, &output);
    let changed = copy_fixture(&output, |_, storage| {
        storage
            .attributes
            .iter_mut()
            .find(|a| a.semantic == StoredAttributeSemantic::Tangent)
            .unwrap()
            .tangent_conventions
            .as_mut()
            .unwrap()
            .basis = StoredTangentBasis::Unknown;
    });
    assert_relations(&changed);
    assert_eq!(
        plan.validate_correspondence(&changed, &mut Control::default()),
        Ok(false)
    );
}

#[test]
fn indexed_and_nonindexed_reflection_preserve_vertex_identity_and_pair_all_corner_payloads() {
    for indexed in [true, false] {
        let source = triangles(indexed);
        assert_relations(&source);
        let output = converted(&source, reflected());
        let actual = &output;
        assert_correspondence(
            GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
            actual,
        );
        assert_eq!(
            actual.primitives()[0].vertex_count,
            if indexed { 4 } else { 6 }
        );
        assert_eq!(actual.primitives()[0].corner_count, 6);
        assert_eq!(actual.primitives()[0].face_count, 2);
        assert_eq!(
            actual.primitives()[0].attributes,
            source.primitives()[0].attributes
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
        assert_eq!(bits(dense_f32(actual, 6)), bits(dense_f32(&source, 6)));
        let StoredAttributePayload::SparseF32 {
            indices,
            values,
            default,
        } = actual.attributes()[2].payload.as_ref()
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
        } = actual.attributes()[4].payload.as_ref()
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
        let StoredAttributePayload::DenseU32(values) = actual.attributes()[7].payload.as_ref()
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
            attribute(
                fixtures,
                &mut source,
                StoredAttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                3,
                StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(&[position; 9])),
            );
            let semantic = StoredAttributeSemantic::Custom(TextRange(values(
                &mut source.names,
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
                &mut source,
                semantic,
                AttributeDomain::Corner,
                1,
                3,
                payload,
            );
        }
        for (attributes, vertices, corners, faces, indices, topology) in [
            (
                TableRange::new(0, 2),
                3,
                3,
                1,
                None,
                TopologyKind::TriangleList,
            ),
            (
                TableRange::new(2, 2),
                3,
                3,
                1,
                Some(&[2, 1, 0][..]),
                TopologyKind::TriangleList,
            ),
            (
                TableRange::new(4, 0),
                0,
                0,
                0,
                Some(&[][..]),
                TopologyKind::Points,
            ),
        ] {
            source.primitives.push(fixtures.primitive(
                StoredPrimitiveView {
                    topology,
                    vertex_count: vertices,
                    corner_count: corners,
                    face_count: faces,
                    attributes,
                    material: crate::MaterialAssignment::Unspecified,
                },
                indices,
                None,
            ));
        }
        let name = TextRange(values(&mut source.names, b"mixed"));
        source.logical_meshes.push(StoredLogicalMesh {
            primitives: TableRange::new(0, 3),
            name: Some(name),
        });
        source
    });
    assert_relations(&source);
    let output = converted(&source, winding_only());
    let actual = &output;
    assert_eq!(actual.primitives()[0].indices(), Some(&[0, 2, 1][..]));
    assert_eq!(actual.primitives()[1].indices(), Some(&[2, 0, 1][..]));
    assert_eq!(actual.primitives()[2].indices(), Some(&[][..]));
    assert!(std::ptr::eq(
        source.primitives()[2].topology_payload().unwrap().as_ref(),
        actual.primitives()[2].topology_payload().unwrap().as_ref()
    ));
    let StoredAttributePayload::SparseU32 {
        indices,
        values,
        default,
    } = actual.attributes()[1].payload.as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 2]);
    assert_eq!(values, &[20, 10]);
    assert_eq!(default, &[30]);
    let StoredAttributePayload::DenseU32(values) = actual.attributes()[3].payload.as_ref() else {
        panic!()
    };
    assert_eq!(values, &[7, 13, 11]);
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, winding_only(), &mut Control::default()).unwrap(),
        actual,
    );
}

#[test]
fn reflection_with_opposite_target_winding_changes_tangent_w_without_corner_reordering() {
    let source = triangles(false);
    let conversion = conversion(Handedness::Left, 1.0, FrontFaceWinding::Clockwise);
    assert!(!conversion.reverse_winding());
    let output = converted(&source, conversion);
    assert!(output.primitives()[0].indices().is_none());
    assert!(std::ptr::eq(
        source.attributes()[5].payload.as_ref(),
        output.attributes()[5].payload.as_ref()
    ));
    assert_eq!(bits(dense_f32(&output, 5)), bits(dense_f32(&source, 5)));
    assert_eq!(&dense_f32(&output, 3)[..4], &[-2.0, 3.0, 5.0, -1.0]);
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap(),
        &output,
    );
}

#[test]
fn winding_only_converts_all_seven_opaque_shapes_and_retains_explicit_defaults_and_scalar_bits() {
    let source = opaque();
    assert_relations(&source);
    let output = converted(&source, winding_only());
    let actual = &output;
    assert_eq!(actual.names(), source.names());
    assert_eq!(
        bits(dense_f32(actual, 1)),
        bits(&[-0.0, f32::MAX, f32::from_bits(1), -1.0, 3.0, 2.0])
    );
    let StoredAttributePayload::DenseF64(values) = actual.attributes()[2].payload.as_ref() else {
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
    let StoredAttributePayload::DenseU32(values) = actual.attributes()[3].payload.as_ref() else {
        panic!()
    };
    assert_eq!(values, &[0, 1, u32::MAX, 2, 4, 3]);
    let StoredAttributePayload::DenseI32(values) = actual.attributes()[4].payload.as_ref() else {
        panic!()
    };
    assert_eq!(values, &[i32::MIN, 0, -1, 1, 2, i32::MAX]);
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = actual.attributes()[5].payload.as_ref()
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
    } = actual.attributes()[6].payload.as_ref()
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
    } = actual.attributes()[7].payload.as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1, 4, 5]);
    assert_eq!(values, &[i32::MIN, i32::MAX, -7]);
    assert_eq!(default, &[-7]);
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, winding_only(), &mut Control::default()).unwrap(),
        actual,
    );
}

#[test]
fn no_flip_shares_strip_fan_polygon_and_linear_topologies_with_their_payloads() {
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
        let output = converted(&source, conversion);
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
        assert!(std::ptr::eq(
            source.primitives()[0].topology_payload().unwrap().as_ref(),
            actual.primitives()[0].topology_payload().unwrap().as_ref()
        ));
        assert!(std::ptr::eq(
            source.attributes()[1].payload.as_ref(),
            actual.attributes()[1].payload.as_ref()
        ));
        assert_correspondence(
            GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap(),
            actual,
        );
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
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()),
            Err(GeometrySpacePlanError::UnsupportedTopology { primitive: 0, topology: actual }) if actual == topology)
        );
        let source = topology_fixture(topology, true);
        let output = converted(&source, reflected());
        assert_correspondence(
            GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
            &output,
        );
    }
    for topology in [
        TopologyKind::Points,
        TopologyKind::LineList,
        TopologyKind::LineStrip,
        TopologyKind::LineLoop,
    ] {
        let source = topology_fixture(topology, false);
        let output = converted(&source, reflected());
        assert_eq!(
            output.primitives()[0].indices(),
            source.primitives()[0].indices()
        );
        assert!(std::ptr::eq(
            source.primitives()[0].topology_payload().unwrap().as_ref(),
            output.primitives()[0].topology_payload().unwrap().as_ref()
        ));
        assert_relations(&output);
    }
}

#[test]
fn planning_rejects_custom_spatial_semantics_and_actual_dense_or_sparse_numeric_errors() {
    let source = opaque();
    assert!(matches!(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()),
        Err(GeometrySpacePlanError::CustomAttribute { attribute: 1 })
    ));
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
            let mut source = triangle_data(fixtures, true);
            let mut positions = dense_f32_attribute(&source.attributes[0]).to_vec();
            positions[0] = value;
            source.attributes[0].payload = fixtures.field(StoredAttributePayload::DenseF32(
                FiniteScalarPool::fixture(&positions),
            ));
            source
        });
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(GeometrySpacePlanError::Numeric { attribute: 0, source }) if source == expected)
        );
    }
    let source = fixture(|fixtures| {
        let mut source = empty();
        attribute(
            fixtures,
            &mut source,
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
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    assert_relations(&source);
    assert!(matches!(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()),
        Err(GeometrySpacePlanError::Numeric {
            attribute: 0,
            source: NumericConversionError::NonFiniteOutput
        })
    ));
}

#[test]
fn planning_and_central_comparison_allocate_nothing_and_finish_at_exact_work() {
    let source = triangles(false);
    let mut planned = None;
    let mut preflight = Control::default();
    let allocations = allocation_counter::measure(|| {
        planned = Some(GeometrySpacePlan::try_new(&source, reflected(), &mut preflight).unwrap());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    let plan = planned.unwrap();
    assert_eq!(plan.capacities.len(), 2);
    assert_eq!(
        plan.capacities[0].desired_capacity(),
        source.primitives().len()
    );
    assert_eq!(
        plan.capacities[1].desired_capacity(),
        source.attributes().len()
    );
    let output = converted(&source, reflected());
    let mut compared = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            plan.validate_correspondence(&output, &mut compared),
            Ok(true)
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(compared.completed, plan.correspondence_work());
    for stop in [0, preflight.completed / 2, preflight.completed - 1] {
        let mut control = Control {
            reject_before: Some(stop),
            ..Control::default()
        };
        assert!(
            matches!(GeometrySpacePlan::try_new(&source, reflected(), &mut control), Err(GeometrySpacePlanError::Control(actual)) if actual == stop)
        );
        assert_eq!(control.completed, stop);
    }
    for stop in [
        0,
        plan.correspondence_work() / 2,
        plan.correspondence_work() - 1,
    ] {
        let mut control = Control {
            reject_before: Some(stop),
            ..Control::default()
        };
        assert_eq!(
            plan.validate_correspondence(&output, &mut control),
            Err(stop)
        );
        let mut control = Control {
            omit_before: Some(stop),
            ..Control::default()
        };
        assert_eq!(
            plan.validate_correspondence(&output, &mut control),
            Ok(false)
        );
        assert_eq!(control.completed, stop);
    }
    let mut operation = derived(&source.lineage);
    let result = operation.with_output_execution_from(&source.lineage, |execution| {
        execution.tighten_remaining_work(0)?;
        plan.retain(execution)
    });
    assert!(matches!(result, Err(StoreRuntimeError::Ledger(_))));
    assert_eq!(source.primitives()[0].indices(), None);
}

#[test]
fn transformed_field_factories_preserve_exact_work_and_interrupted_prefixes() {
    let source = triangles(true);
    let plan = GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    for attribute in source.attributes() {
        let remap = attribute.domain == AttributeDomain::Corner;
        let spatial = changed_spatial(attribute, reflected()).unwrap();
        let capacities = payload_capacities(attribute.payload.as_ref()).unwrap();
        let expected = attribute_work(attribute).unwrap();
        let mut control = Control::default();
        let (payload, _, _) = plan
            .copy_payload(attribute, remap, spatial, capacities, &mut control)
            .unwrap();
        assert_eq!(control.completed, expected);
        let mut compared = Control::default();
        assert_eq!(
            plan.compare_payload(attribute, &payload, true, &mut compared),
            Ok(true)
        );
        assert_eq!(compared.completed, expected);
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
        }
    }
}

#[test]
fn central_correspondence_rejects_changed_bits_field_shapes_owner_rows_and_foreign_source_results()
{
    let source = triangles(true);
    let plan = GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    let output = converted(&source, reflected());
    for fault in 0..10 {
        let changed = copy_fixture(&output, |fixtures, target| match fault {
            0 | 7 => {
                let mut positions = dense_f32_attribute(&target.attributes[0]).to_vec();
                if fault == 0 {
                    positions[0] = -positions[0];
                } else {
                    positions.pop();
                }
                target.attributes[0].payload = fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&positions),
                ));
            }
            1 => target.primitives[0].vertex_count += 1,
            2 => target.primitives[0].face_count += 1,
            3 => {
                target.primitives[0].attributes = TableRange::new(1, source.attributes().len() - 1)
            }
            4 => target.mesh_instances[0].owner_node = StoredNodeIndex(2),
            5 => target.logical_meshes[0].primitives = TableRange::new(0, 0),
            6 => target.names[0] ^= 1,
            8 => {
                let StoredAttributePayload::SparseF32 {
                    indices,
                    values,
                    default,
                } = target.attributes[4].payload.as_ref()
                else {
                    panic!()
                };
                let mut changed = default.to_vec();
                changed[3] = -changed[3];
                target.attributes[4].payload = fixtures.field(StoredAttributePayload::SparseF32 {
                    indices: indices.clone(),
                    values: FiniteScalarPool::fixture(values),
                    default: FiniteScalarPool::fixture(&changed),
                });
            }
            _ => {
                let mut indices = target.primitives[0].indices().unwrap().to_vec();
                indices[0] = 1;
                target.primitives[0] =
                    fixtures.primitive(target.primitives[0].view(), Some(&indices), None);
            }
        });
        assert_eq!(
            plan.validate_correspondence(&changed, &mut Control::default()),
            Ok(false),
            "fault {fault}"
        );
    }
    let foreign = fixture(|fixtures| {
        let mut target = triangle_data(fixtures, true);
        let mut positions = dense_f32_attribute(&target.attributes[0]).to_vec();
        positions[0] = 23.0;
        target.attributes[0].payload = fixtures.field(StoredAttributePayload::DenseF32(
            FiniteScalarPool::fixture(&positions),
        ));
        target
    });
    let foreign_output = converted(&foreign, reflected());
    assert_relations(&foreign_output);
    assert_eq!(
        plan.validate_correspondence(&foreign_output, &mut Control::default()),
        Ok(false)
    );
}

#[test]
fn sparse_vertex_positions_scale_explicit_values_and_default_without_remapping_vertex_ids() {
    let source = fixture(|fixtures| {
        let mut source = empty();
        attribute(
            fixtures,
            &mut source,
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
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    let output = converted(&source, reflected());
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = output.attributes()[0].payload.as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[1]);
    assert_eq!(&**values, &[-10.0, 14.0, 22.0]);
    assert_eq!(&**default, &[-4.0, 6.0, 10.0]);
    assert_eq!(output.primitives()[0].indices(), Some(&[0, 2, 1][..]));
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
        &output,
    );
}

#[test]
fn empty_geometry_and_zero_explicit_sparse_payloads_keep_presence_and_exact_work() {
    let source = fixture(|_| empty());
    let output = converted(&source, reflected());
    let plan = GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    assert_eq!(plan.correspondence_work(), 0);
    assert_correspondence(plan, &output);
    let source = fixture(|fixtures| {
        let mut source = empty();
        attribute(
            fixtures,
            &mut source,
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
            TopologyKind::TriangleList,
            [3, 3, 1],
            None,
            None,
        );
        source
    });
    let output = converted(&source, reflected());
    let StoredAttributePayload::SparseF32 {
        indices,
        values,
        default,
    } = output.attributes()[0].payload.as_ref()
    else {
        panic!()
    };
    assert!(indices.is_empty());
    assert!(values.is_empty());
    assert_eq!(&**default, &[-4.0, 6.0, 10.0]);
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap(),
        &output,
    );
}

#[test]
fn unit_only_conversion_shares_directions_face_fields_and_topology_after_source_drop() {
    let source = triangles(true);
    let conversion = conversion(Handedness::Right, 0.5, FrontFaceWinding::CounterClockwise);
    let output = converted(&source, conversion);
    let actual = &output;
    assert!(std::ptr::eq(
        actual.directory.as_ref(),
        source.directory.as_ref()
    ));
    assert!(!std::ptr::eq(
        actual.fields.as_ref(),
        source.fields.as_ref()
    ));
    for index in [1, 2, 3, 4, 5, 6, 7] {
        assert!(
            std::ptr::eq(
                source.attributes()[index].payload.as_ref(),
                actual.attributes()[index].payload.as_ref()
            ),
            "field {index}"
        );
    }
    assert!(!std::ptr::eq(
        source.attributes()[0].payload.as_ref(),
        actual.attributes()[0].payload.as_ref()
    ));
    assert!(std::ptr::eq(
        source.primitives()[0].topology_payload().unwrap().as_ref(),
        actual.primitives()[0].topology_payload().unwrap().as_ref()
    ));
    assert_correspondence(
        GeometrySpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap(),
        actual,
    );
    drop(source);
    assert_eq!(
        actual.logical_meshes()[0].name.unwrap().get(actual.names()),
        Some("shared")
    );
    assert_eq!(&dense_f32(actual, 0)[..3], &[2.0, 4.0, 6.0]);
    assert_eq!(&dense_f32(actual, 1)[..3], &[2.0, 3.0, 5.0]);
    assert_eq!(
        actual.primitives()[0].indices(),
        Some(&[0, 1, 2, 2, 1, 3][..])
    );
    assert_relations(actual);
}
