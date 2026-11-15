use crate::attribute::AttributeDomain;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometrySelectionPlan, LocalMapping, SceneGeometryPlanScratch, SceneGeometryReplacement,
};
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures, finish_geometry_edit, fixture_operation, geometry_facts,
};
use crate::canonical_scene::store::typed_storage::geometry::relations::geometry_relation_work;
use crate::canonical_scene::store::typed_storage::tests::{relation_appearance, relation_nodes};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{
    StoredAttribute, StoredAttributePayload as Payload, StoredAttributeSemantic as Semantic,
    StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance, StoredNodeIndex,
    StoredPrimitiveView, StoredTangentBasis, StoredTangentConventions, StoredTangentEncoding,
    TableRange, TextRange,
};
use crate::geometry::TopologyKind;
use crate::identity::{LogicalMeshId, PrimitiveId, SceneGenerationId};
use baozi_operation::StoreRuntimeError;
use std::num::NonZeroU32;

const NORMALS: [[f32; 3]; 6] = [
    [-0.0, 0.0, 1.0],
    [0.0, -0.0, 1.0],
    [0.0, 0.0, 1.0],
    [0.0, 1.0, 0.0],
    [0.0, 1.0, -0.0],
    [-0.0, 1.0, 0.0],
];

#[derive(Default)]
struct Control {
    completed: u64,
}

impl TypedStorageBuildControl for Control {
    type Error = std::convert::Infallible;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.completed += 1;
        Ok(action())
    }
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action)
    }
}
impl TypedStorageValidationControl for Control {
    type Error = std::convert::Infallible;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action).map(Some)
    }
}

fn target(local: u32) -> PrimitiveId {
    PrimitiveId::new(
        LogicalMeshId::new(SceneGenerationId::allocate().unwrap(), 0),
        local,
    )
}

fn name(storage: &mut GeometryFixtureData, text: &str) -> TextRange {
    let start = storage.names.len();
    storage.names.extend_from_slice(text.as_bytes());
    TextRange(TableRange::new(start, text.len()))
}

fn attribute(
    fixtures: &mut GeometryFixtures,
    storage: &mut GeometryFixtureData,
    semantic: Semantic,
    domain: AttributeDomain,
    lanes: u8,
    count: u32,
    payload: Payload,
) -> u32 {
    let index = storage.attributes.len() as u32;
    storage.attributes.push(StoredAttribute {
        source_origin: None,
        tangent_conventions: (semantic == Semantic::Tangent)
            .then_some(StoredTangentConventions::UNKNOWN),
        semantic,
        domain,
        lanes,
        element_count: count,
        payload: fixtures.field(payload),
    });
    index
}

/// The middle indexed primitive is selected; all fields have independently admitted owners.
fn geometry(fixtures: &mut GeometryFixtures, normal: bool, tangent: bool) -> GeometryFixtureData {
    let mut storage = GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new().into(),
        attributes: Vec::new(),
        mesh_instances: vec![
            StoredMeshInstance {
                owner_node: StoredNodeIndex(1),
                logical_mesh: StoredLogicalMeshIndex(0),
            },
            StoredMeshInstance {
                owner_node: StoredNodeIndex(2),
                logical_mesh: StoredLogicalMeshIndex(0),
            },
        ],
        names: Vec::new(),
    };
    attribute(
        fixtures,
        &mut storage,
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ])),
    );
    let target_start = storage.attributes.len();
    attribute(
        fixtures,
        &mut storage,
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
        ])),
    );
    if normal {
        attribute(
            fixtures,
            &mut storage,
            Semantic::Normal,
            AttributeDomain::Vertex,
            3,
            4,
            Payload::SparseF32 {
                indices: vec![2],
                values: FiniteScalarPool::fixture(&[0.0, -0.0, 1.0]),
                default: FiniteScalarPool::fixture(&[-0.0, 0.0, 1.0]),
            },
        );
    }
    if tangent {
        attribute(
            fixtures,
            &mut storage,
            Semantic::Tangent,
            AttributeDomain::Corner,
            4,
            6,
            Payload::SparseF32 {
                indices: vec![1, 5],
                values: FiniteScalarPool::fixture(&[1.0, -0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 1.0]),
                default: FiniteScalarPool::fixture(&[1.0, 0.0, -0.0, 1.0]),
            },
        );
    }
    attribute(
        fixtures,
        &mut storage,
        Semantic::Texcoord(0),
        AttributeDomain::Corner,
        2,
        6,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0,
        ])),
    );
    attribute(
        fixtures,
        &mut storage,
        Semantic::Color(0),
        AttributeDomain::Face,
        3,
        2,
        Payload::SparseF32 {
            indices: vec![1],
            values: FiniteScalarPool::fixture(&[-0.0, 0.5, 1.0]),
            default: FiniteScalarPool::fixture(&[-0.0, 0.5, 1.0]),
        },
    );
    attribute(
        fixtures,
        &mut storage,
        Semantic::SmoothingGroup,
        AttributeDomain::Face,
        1,
        2,
        Payload::SparseU32 {
            indices: vec![1],
            values: vec![9],
            default: vec![0],
        },
    );
    let wide = name(&mut storage, "edit:a_dense_f64");
    attribute(
        fixtures,
        &mut storage,
        Semantic::Custom(wide),
        AttributeDomain::Corner,
        2,
        6,
        Payload::DenseF64(FiniteScalarPool::fixture(&[
            1.0e250,
            -0.0,
            -1.0e250,
            0.0,
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            1.0,
            -1.0,
            2.0,
            -2.0,
            3.0,
            -3.0,
        ])),
    );
    let sparse = name(&mut storage, "edit:b_sparse_i32");
    attribute(
        fixtures,
        &mut storage,
        Semantic::Custom(sparse),
        AttributeDomain::Corner,
        2,
        6,
        Payload::SparseI32 {
            indices: vec![0, 4],
            values: vec![0, -7, 99, -12],
            default: vec![0, -7],
        },
    );
    let unsigned = name(&mut storage, "edit:c_dense_u32");
    attribute(
        fixtures,
        &mut storage,
        Semantic::Custom(unsigned),
        AttributeDomain::Face,
        1,
        2,
        Payload::DenseU32(vec![70, 71]),
    );
    let signed = name(&mut storage, "edit:d_dense_i32");
    attribute(
        fixtures,
        &mut storage,
        Semantic::Custom(signed),
        AttributeDomain::Vertex,
        1,
        4,
        Payload::DenseI32(vec![-5, 0, 7, i32::MIN]),
    );
    let target_end = storage.attributes.len();
    attribute(
        fixtures,
        &mut storage,
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            2.0, 0.0, 0.0, 3.0, 0.0, 0.0, 3.0, 1.0, 0.0, 2.0, 1.0, 0.0,
        ])),
    );
    attribute(
        fixtures,
        &mut storage,
        Semantic::Normal,
        AttributeDomain::Corner,
        3,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, 0.0, -1.0, 0.0, -0.0, -1.0, 0.0, 0.0, -1.0, -0.0, 0.0, -1.0,
        ])),
    );
    storage.primitives = vec![
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Authored(0),
                attributes: TableRange::new(0, target_start),
            },
            None,
            None,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 4,
                corner_count: 6,
                face_count: 2,
                material: crate::MaterialAssignment::Authored(1),
                attributes: TableRange::new(target_start, target_end - target_start),
            },
            Some(&[0, 1, 2, 0, 2, 3]),
            None,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Polygons,
                vertex_count: 4,
                corner_count: 4,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(target_end, storage.attributes.len() - target_end),
            },
            Some(&[3, 2, 1, 0]),
            Some(&[4]),
        ),
    ]
    .into();
    let mesh_name = name(&mut storage, "shared mesh");
    storage.logical_meshes.push(StoredLogicalMesh {
        primitives: TableRange::new(0, 3),
        name: Some(mesh_name),
    });
    storage
}

#[test]
fn removing_tangents_removes_only_their_schema_text_and_rebases_surviving_name_ranges() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = geometry(&mut fixtures, true, true);
    let original_names = data.names.clone();
    let basis = "test:removed-basis";
    let encoding = "test:removed-sign";
    let mut names = [basis.as_bytes(), encoding.as_bytes()].concat();
    let removed_bytes = names.len();
    names.extend_from_slice(&data.names);
    data.names = names;
    for attribute in &mut data.attributes {
        if let Semantic::Custom(name) = &mut attribute.semantic {
            name.0 = TableRange::new(name.0.start() + removed_bytes, name.0.len());
        }
    }
    for mesh in &mut data.logical_meshes {
        if let Some(name) = &mut mesh.name {
            name.0 = TableRange::new(name.0.start() + removed_bytes, name.0.len());
        }
    }
    data.attributes
        .iter_mut()
        .find(|a| a.semantic == Semantic::Tangent)
        .unwrap()
        .tangent_conventions = Some(StoredTangentConventions {
        basis: StoredTangentBasis::Namespaced {
            name: TextRange(TableRange::new(0, basis.len())),
            version: NonZeroU32::new(2).unwrap(),
        },
        encoding: StoredTangentEncoding::Namespaced {
            name: TextRange(TableRange::new(basis.len(), encoding.len())),
            version: NonZeroU32::new(3).unwrap(),
        },
    });
    let source = fixtures.finish(data);
    assert_eq!(
        source.validate_relations(
            &mut Control::default(),
            &relation_nodes(3),
            &relation_appearance(2)
        ),
        Ok(Ok(true))
    );
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(VectorValues::F32(&NORMALS));
    edit.remove_tangents = true;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::single_for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(plan.name_bytes(), original_names.len());
    let mut operation = fixture_operation();
    let output = operation
        .with_output_execution(|execution| plan.retain(execution))
        .unwrap();
    let output_sources: Vec<_> = (0..plan.output_attribute_count())
        .map(|row| super::source_attribute_for_output(plan, row))
        .collect();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert_ne!(
        [
            output.logical_meshes().as_ptr() as usize,
            output.mesh_instances().as_ptr() as usize,
            output.names().as_ptr() as usize
        ],
        source.directory_backing
    );
    assert_ne!(
        [
            output.primitives().as_ptr() as usize,
            output.attributes().as_ptr() as usize
        ],
        source.fields_backing
    );
    assert_eq!(output.names(), original_names);
    assert!(
        output
            .attributes()
            .iter()
            .all(|a| a.tangent_conventions.is_none())
    );
    for (output_row, attribute) in output.attributes().iter().enumerate() {
        if let Semantic::Custom(name) = attribute.semantic {
            let source_row = output_sources[(output_row as u32) as usize].unwrap() as usize;
            let Semantic::Custom(source_name) = source.attributes()[source_row].semantic else {
                unreachable!()
            };
            assert_eq!(name.get(output.names()), source_name.get(source.names()));
            assert_eq!(name.0.start() + removed_bytes, source_name.0.start());
        }
    }
    assert_eq!(
        output.logical_meshes()[0].name.unwrap().get(output.names()),
        Some("shared mesh")
    );
    assert_eq!(
        output.validate_relations(
            &mut Control::default(),
            &relation_nodes(3),
            &relation_appearance(2)
        ),
        Ok(Ok(true))
    );
    assert_eq!(&source.names()[..basis.len()], basis.as_bytes());
    assert_eq!(
        output.logical_meshes()[0].name.unwrap().0.start() + removed_bytes,
        source.logical_meshes()[0].name.unwrap().0.start()
    );
    drop(source);
    assert_eq!(output.names(), original_names);
    assert_eq!(
        output.logical_meshes()[0].name.unwrap().get(output.names()),
        Some("shared mesh")
    );
}

#[test]
fn removing_target_tangent_preserves_other_primitive_tangent_conventions_and_names() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = geometry(&mut fixtures, true, true);
    let original_names = std::mem::take(&mut data.names);
    let custom_name_bytes = data.logical_meshes[0].name.unwrap().0.start();
    let removed_basis = "test:removed-basis";
    let retained_basis = "test:retained-basis";
    let shared_encoding = "test:shared-sign";
    let removed = StoredTangentConventions {
        basis: StoredTangentBasis::Namespaced {
            name: name(&mut data, removed_basis),
            version: NonZeroU32::new(2).unwrap(),
        },
        encoding: StoredTangentEncoding::Namespaced {
            name: name(&mut data, shared_encoding),
            version: NonZeroU32::new(3).unwrap(),
        },
    };
    let removed_name_bytes = data.names.len();
    data.names
        .extend_from_slice(&original_names[..custom_name_bytes]);
    let retained = StoredTangentConventions {
        basis: StoredTangentBasis::Namespaced {
            name: name(&mut data, retained_basis),
            version: NonZeroU32::new(5).unwrap(),
        },
        encoding: StoredTangentEncoding::Namespaced {
            name: name(&mut data, shared_encoding),
            version: NonZeroU32::new(7).unwrap(),
        },
    };
    let retained_name_bytes = retained_basis.len() + shared_encoding.len();
    data.names
        .extend_from_slice(&original_names[custom_name_bytes..]);
    for a in &mut data.attributes {
        if let Semantic::Custom(name) = &mut a.semantic {
            name.0 = TableRange::new(name.0.start() + removed_name_bytes, name.0.len());
        }
    }
    for mesh in &mut data.logical_meshes {
        if let Some(name) = &mut mesh.name {
            name.0 = TableRange::new(
                name.0.start() + removed_name_bytes + retained_name_bytes,
                name.0.len(),
            );
        }
    }
    let removed_attribute = data.primitives[1]
        .attributes
        .checked(data.attributes.len())
        .unwrap()
        .find(|&i| data.attributes[i].semantic == Semantic::Tangent)
        .unwrap();
    data.attributes[removed_attribute].tangent_conventions = Some(removed);
    let retained_values = [
        1.0, -0.0, 0.0, -1.0, 0.0, 1.0, -0.0, 1.0, -0.0, 0.0, 1.0, -1.0, 1.0, 0.0, 0.0, 1.0,
    ];
    let retained_attribute = attribute(
        &mut fixtures,
        &mut data,
        Semantic::Tangent,
        AttributeDomain::Corner,
        4,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&retained_values)),
    );
    data.attributes[retained_attribute as usize].tangent_conventions = Some(retained);
    let right_attributes = data.primitives[2].attributes;
    data.primitives[2].attributes =
        TableRange::new(right_attributes.start(), right_attributes.len() + 1);
    let source = fixtures.finish(data);
    assert_eq!(
        source.validate_relations(
            &mut Control::default(),
            &relation_nodes(3),
            &relation_appearance(2)
        ),
        Ok(Ok(true))
    );
    let mut expected_names = original_names[..custom_name_bytes].to_vec();
    expected_names.extend_from_slice(retained_basis.as_bytes());
    expected_names.extend_from_slice(shared_encoding.as_bytes());
    expected_names.extend_from_slice(&original_names[custom_name_bytes..]);
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(VectorValues::F32(&NORMALS));
    edit.remove_tangents = true;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::single_for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(
        super::output_row_for_source(plan, removed_attribute as u32),
        None
    );
    let output_attribute = super::output_row_for_source(plan, retained_attribute).unwrap();
    assert_eq!(output_attribute, retained_attribute - 1);
    assert_eq!(
        super::source_attribute_for_output(plan, output_attribute),
        Some(retained_attribute)
    );
    assert_eq!(plan.name_bytes(), source.names().len() - removed_name_bytes);
    let mut operation = fixture_operation();
    let output = operation
        .with_output_execution(|execution| plan.retain(execution))
        .unwrap();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert_eq!(output.names(), expected_names);
    assert!(
        output.primitives()[1]
            .attributes
            .get(output.attributes())
            .unwrap()
            .iter()
            .all(|a| a.semantic != Semantic::Tangent && a.tangent_conventions.is_none())
    );
    assert_eq!(
        output.primitives()[2].attributes.len(),
        right_attributes.len() + 1
    );
    assert!(
        output.primitives()[2]
            .attributes
            .checked(output.attributes().len())
            .unwrap()
            .contains(&(output_attribute as usize))
    );
    let row = &output.attributes()[output_attribute as usize];
    assert_eq!(row.semantic, Semantic::Tangent);
    assert_eq!(row.domain, AttributeDomain::Corner);
    assert_eq!(row.lanes, 4);
    assert_eq!(row.element_count, 4);
    let Some(StoredTangentConventions {
        basis:
            StoredTangentBasis::Namespaced {
                name: basis,
                version: basis_version,
            },
        encoding:
            StoredTangentEncoding::Namespaced {
                name: encoding,
                version: encoding_version,
            },
    }) = row.tangent_conventions
    else {
        panic!("the sibling retains both schema declarations")
    };
    assert_eq!(basis.get(output.names()), Some(retained_basis));
    assert_eq!(basis_version.get(), 5);
    assert_eq!(basis.0.start(), custom_name_bytes);
    assert_eq!(encoding.get(output.names()), Some(shared_encoding));
    assert_eq!(encoding_version.get(), 7);
    assert_eq!(encoding.0.start(), custom_name_bytes + retained_basis.len());
    assert!(std::ptr::eq(
        row.payload.as_ref(),
        source.attributes()[retained_attribute as usize]
            .payload
            .as_ref()
    ));
    let Payload::DenseF32(values) = row.payload.as_ref() else {
        panic!("the sibling retains its tangent encoding")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        retained_values.map(f32::to_bits)
    );
    let mut validation = Control::default();
    assert_eq!(
        output.validate_relations(&mut validation, &relation_nodes(3), &relation_appearance(2)),
        Ok(Ok(true))
    );
    assert_eq!(
        validation.completed,
        geometry_relation_work(output).unwrap()
    );
}

#[test]
fn replace_and_add_keep_canonical_order_and_share_unchanged_fields() {
    for normal in [false, true] {
        for tangent in [false, true] {
            let mut fixtures = GeometryFixtures::new();
            let data = geometry(&mut fixtures, normal, tangent);
            let source = fixtures.finish(data);
            assert_eq!(
                source.validate_relations(
                    &mut Control::default(),
                    &relation_nodes(3),
                    &relation_appearance(2)
                ),
                Ok(Ok(true))
            );
            let mut edit = SceneGeometryReplacement::new(target(1));
            edit.normals = Some(VectorValues::F32(&NORMALS));
            edit.remove_tangents = true;
            let edits = [edit];
            let mut mappings = [LocalMapping::EMPTY];
            let plan = GeometrySelectionPlan::try_new(
                &source,
                &edits,
                SceneGeometryPlanScratch::single_for_test(&mut mappings),
                &mut Control::default(),
            )
            .unwrap();
            assert_eq!(plan.mapping(0).row, 1);
            assert_eq!(plan.mapping(0).output_normal, Some(2));
            assert_eq!(
                super::source_attribute_for_output(plan, 2),
                normal.then_some(2)
            );
            if tangent {
                assert_eq!(
                    super::output_row_for_source(plan, if normal { 3 } else { 2 }),
                    None
                );
            }
            let mut operation = fixture_operation();
            let output = operation
                .with_output_execution(|execution| plan.retain(execution))
                .unwrap();
            let output_attribute_count = plan.output_attribute_count();
            let planned_name_bytes = plan.name_bytes();
            let output_sources: Vec<_> = (0..plan.output_attribute_count())
                .map(|row| super::source_attribute_for_output(plan, row))
                .collect();
            let output_rows: Vec<_> = (0..source.attributes().len() as u32)
                .map(|row| super::output_row_for_source(plan, row))
                .collect();
            let source_facts = geometry_facts(&source);
            let output = finish_geometry_edit(operation, source.data, output);
            let source = source_facts;
            let output = &output;
            assert_eq!(output_attribute_count, output.attributes().len() as u32);
            let mut validation = Control::default();
            assert_eq!(
                output.validate_relations(
                    &mut validation,
                    &relation_nodes(3),
                    &relation_appearance(2)
                ),
                Ok(Ok(true))
            );
            assert_eq!(
                validation.completed,
                geometry_relation_work(output).unwrap()
            );
            assert_eq!(output.names(), source.names());
            assert_eq!(planned_name_bytes, 0);
            assert_eq!(
                [
                    output.logical_meshes().as_ptr() as usize,
                    output.mesh_instances().as_ptr() as usize,
                    output.names().as_ptr() as usize
                ],
                source.directory_backing
            );
            assert_ne!(
                [
                    output.primitives().as_ptr() as usize,
                    output.attributes().as_ptr() as usize
                ],
                source.fields_backing
            );
            assert_eq!(
                output.names().as_ptr() as usize,
                source.directory_backing[2]
            );
            assert_eq!(
                output.logical_meshes()[0].name,
                source.logical_meshes()[0].name
            );
            assert_eq!(
                output.primitives()[0].attributes,
                source.primitives()[0].attributes
            );
            assert_eq!(
                output.primitives()[1].attributes.start(),
                source.primitives()[1].attributes.start()
            );
            assert_eq!(output.primitives()[1].corner_count, 6);
            assert_eq!(output.primitives()[1].face_count, 2);
            assert_eq!(
                output.primitives()[2].attributes.start(),
                source.primitives()[2].attributes.start() + usize::from(!normal)
                    - usize::from(tangent)
            );
            assert_eq!(output.primitives()[2].topology, TopologyKind::Polygons);
            let attributes = output.primitives()[1]
                .attributes
                .get(output.attributes())
                .unwrap();
            assert_eq!(
                attributes
                    .iter()
                    .filter(|a| a.semantic == Semantic::Normal)
                    .count(),
                1
            );
            assert!(!attributes.iter().any(|a| a.semantic == Semantic::Tangent));
            assert_eq!(attributes[0].semantic, Semantic::Position);
            assert_eq!(attributes[1].semantic, Semantic::Normal);
            assert_eq!(attributes[2].semantic, Semantic::Texcoord(0));
            let Payload::DenseF32(values) = output.attributes()[2].payload.as_ref() else {
                panic!("generated normal is dense F32")
            };
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                NORMALS
                    .as_flattened()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>()
            );
            for (output_row, attribute) in output.attributes().iter().enumerate() {
                if output_row == 2 {
                    continue;
                }
                let source_row = output_sources[(output_row as u32) as usize].unwrap() as usize;
                assert_eq!(
                    output_rows[(source_row as u32) as usize],
                    Some(output_row as u32)
                );
                assert!(std::ptr::eq(
                    attribute.payload.as_ref(),
                    source.attributes()[source_row].payload.as_ref()
                ));
            }
            if normal {
                assert!(!std::ptr::eq(
                    output.attributes()[2].payload.as_ref(),
                    source.attributes()[2].payload.as_ref()
                ));
            }
            for primitive in [1, 2] {
                assert!(std::ptr::eq(
                    output.primitives()[primitive]
                        .topology_payload()
                        .unwrap()
                        .as_ref(),
                    source.primitives()[primitive]
                        .topology_payload()
                        .unwrap()
                        .as_ref()
                ));
            }
            for (row, expected) in [
                (0, &[0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0][..]),
                (
                    1,
                    &[0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0][..],
                ),
                (
                    3,
                    &[0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0][..],
                ),
                (
                    10,
                    &[2.0, 0.0, 0.0, 3.0, 0.0, 0.0, 3.0, 1.0, 0.0, 2.0, 1.0, 0.0][..],
                ),
                (
                    11,
                    &[
                        0.0, 0.0, -1.0, 0.0, -0.0, -1.0, 0.0, 0.0, -1.0, -0.0, 0.0, -1.0,
                    ][..],
                ),
            ] {
                let Payload::DenseF32(values) = output.attributes()[row].payload.as_ref() else {
                    panic!("inherited field retains dense F32")
                };
                assert_eq!(
                    values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    expected.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
                );
            }
            let Payload::SparseF32 {
                indices,
                values,
                default,
            } = output.attributes()[4].payload.as_ref()
            else {
                panic!("Face colors retain sparse F32")
            };
            assert_eq!(indices, &[1]);
            for values in [values, default] {
                assert_eq!(
                    values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    [-0.0_f32, 0.5, 1.0].map(f32::to_bits)
                );
            }
            let Payload::SparseU32 {
                indices,
                values,
                default,
            } = output.attributes()[5].payload.as_ref()
            else {
                panic!("smoothing groups retain sparse U32")
            };
            assert_eq!(indices, &[1]);
            assert_eq!(values, &[9]);
            assert_eq!(default, &[0]);
            let Payload::DenseF64(values) = output.attributes()[6].payload.as_ref() else {
                panic!("custom Corner fields retain F64")
            };
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                [
                    1.0e250_f64,
                    -0.0,
                    -1.0e250,
                    0.0,
                    f64::MIN_POSITIVE,
                    -f64::MIN_POSITIVE,
                    1.0,
                    -1.0,
                    2.0,
                    -2.0,
                    3.0,
                    -3.0
                ]
                .map(f64::to_bits)
            );
            let Payload::SparseI32 {
                indices,
                values,
                default,
            } = output.attributes()[7].payload.as_ref()
            else {
                panic!("custom Corner fields retain sparse I32")
            };
            assert_eq!(indices, &[0, 4]);
            assert_eq!(values, &[0, -7, 99, -12]);
            assert_eq!(default, &[0, -7]);
            let Payload::DenseU32(values) = output.attributes()[8].payload.as_ref() else {
                panic!("custom Face fields retain U32")
            };
            assert_eq!(values, &[70, 71]);
            let Payload::DenseI32(values) = output.attributes()[9].payload.as_ref() else {
                panic!("custom Vertex fields retain I32")
            };
            assert_eq!(values, &[-5, 0, 7, i32::MIN]);
            assert_eq!(
                output.primitives()[1].indices(),
                Some(&[0, 1, 2, 0, 2, 3][..])
            );
            assert_eq!(output.primitives()[2].polygon_face_sizes(), Some(&[4][..]));
            assert_eq!(output.primitives()[2].indices(), Some(&[3, 2, 1, 0][..]));
            drop(source);
            assert_eq!(
                output.logical_meshes()[0].name.unwrap().get(output.names()),
                Some("shared mesh")
            );
            assert_eq!(output.mesh_instances().len(), 2);
            for attribute in output.attributes() {
                if let Semantic::Custom(name) = attribute.semantic {
                    assert!(name.get(output.names()).unwrap().starts_with("edit:"));
                }
            }
            let Payload::DenseF32(values) = output.attributes()[1].payload.as_ref() else {
                unreachable!()
            };
            assert_eq!(values[1].to_bits(), (-0.0_f32).to_bits());
            assert_eq!(
                output.primitives()[1].indices(),
                Some(&[0, 1, 2, 0, 2, 3][..])
            );
        }
    }
}

#[test]
fn generated_f64_normals_have_independent_fields_and_preserve_candidate_bits() {
    let normals = [
        [1.0, f64::from_bits(1), -0.0],
        [f64::from_bits(0x3fef_ffff_ffff_ffff), -0.0, 0.0],
        [0.0, -0.0, 1.0],
        [0.0, 1.0, 0.0],
        [-0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    for (had_normal, had_tangent) in [(false, false), (true, true)] {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures, had_normal, had_tangent);
        let source = fixtures.finish(data);
        let candidate = VectorValues::F64(&normals);
        assert!(candidate.is_f64());
        assert!(!candidate.is_empty());
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(candidate);
        edit.remove_tangents = true;
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let normal_row = plan.mapping(0).output_normal.unwrap() as usize;
        let mut operation = fixture_operation();
        let output = operation
            .with_output_execution(|execution| plan.retain(execution))
            .unwrap();
        let source_facts = geometry_facts(&source);
        let output = finish_geometry_edit(operation, source.data, output);
        let source = source_facts;
        let output = &output;
        assert_eq!(
            output.validate_relations(
                &mut Control::default(),
                &relation_nodes(3),
                &relation_appearance(2)
            ),
            Ok(Ok(true))
        );
        let Payload::DenseF64(values) = output.attributes()[normal_row].payload.as_ref() else {
            panic!("generated normals retain F64")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            normals
                .as_flattened()
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
        assert_eq!(source.primitives()[1].corner_count, 6);
        assert!(std::ptr::eq(
            output.attributes()[1].payload.as_ref(),
            source.attributes()[1].payload.as_ref()
        ));
        if had_normal {
            assert!(!std::ptr::eq(
                output.attributes()[normal_row].payload.as_ref(),
                source.attributes()[2].payload.as_ref()
            ));
        }
    }
}

#[test]
fn f64_normal_writes_use_f64_unit_tolerance_and_reject_nonfinite_candidates() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, false);
    let source = fixtures.finish(data);
    for invalid in [
        [0.0; 3],
        [1.0 + 5.0 * f64::EPSILON, 0.0, 0.0],
        [1.0 + f64::from(f32::EPSILON) / 8.0, 0.0, 0.0],
        [f64::NAN, 0.0, 1.0],
        [f64::INFINITY, 0.0, 0.0],
        [0.0, f64::NEG_INFINITY, 1.0],
    ] {
        let mut normals = [[0.0, 0.0, 1.0]; 6];
        normals[5] = invalid;
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(VectorValues::F64(&normals));
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let mut operation = fixture_operation();
        assert!(matches!(
            operation.with_output_execution(|execution| plan.retain(execution)),
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
        ));
        let Payload::SparseF32 {
            indices,
            values,
            default,
        } = source.attributes()[2].payload.as_ref()
        else {
            unreachable!()
        };
        assert_eq!(indices, &[2]);
        assert_eq!(values[1].to_bits(), (-0.0_f32).to_bits());
        assert_eq!(default[0].to_bits(), (-0.0_f32).to_bits());
    }
    for normal in [
        [1.0 / 3.0_f64.sqrt(); 3],
        [1.0 + 3.0 * f64::EPSILON, 0.0, 0.0],
    ] {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures, true, false);
        let source = fixtures.finish(data);
        let normals = [normal; 6];
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(VectorValues::F64(&normals));
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let mut operation = fixture_operation();
        let output = operation
            .with_output_execution(|execution| plan.retain(execution))
            .unwrap();
        let _output = finish_geometry_edit(operation, source.data, output);
    }
}

#[test]
fn sparse_f64_is_shared_through_normal_addition_and_replacement() {
    let explicit = [
        -0.0,
        f64::from_bits(1),
        f64::from_bits(1.0_f64.to_bits() + 1),
        1.0e250,
    ];
    for (normal, tangent) in [(false, false), (true, true)] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = geometry(&mut fixtures, normal, tangent);
        let source_row = data
            .attributes
            .iter()
            .position(|a| matches!(a.payload.as_ref(), Payload::SparseI32 { .. }))
            .unwrap();
        data.attributes[source_row].payload = fixtures.field(Payload::SparseF64 {
            indices: vec![0, 4],
            values: FiniteScalarPool::fixture(&explicit),
            default: FiniteScalarPool::fixture(&explicit[..2]),
        });
        let source = fixtures.finish(data);
        assert_eq!(
            source.validate_relations(
                &mut Control::default(),
                &relation_nodes(3),
                &relation_appearance(2)
            ),
            Ok(Ok(true))
        );
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(VectorValues::F32(&NORMALS));
        edit.remove_tangents = true;
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let output_row = super::output_row_for_source(plan, source_row as u32).unwrap() as usize;
        assert_eq!(
            super::source_attribute_for_output(plan, output_row as u32),
            Some(source_row as u32)
        );
        let mut operation = fixture_operation();
        let output = operation
            .with_output_execution(|execution| plan.retain(execution))
            .unwrap();
        let source_facts = geometry_facts(&source);
        let output = finish_geometry_edit(operation, source.data, output);
        let source = source_facts;
        let output = &output;
        assert!(std::ptr::eq(
            output.attributes()[output_row].payload.as_ref(),
            source.attributes()[source_row].payload.as_ref()
        ));
        assert_eq!(
            output.validate_relations(
                &mut Control::default(),
                &relation_nodes(3),
                &relation_appearance(2)
            ),
            Ok(Ok(true))
        );
        drop(source);
        let Payload::SparseF64 {
            indices,
            values,
            default,
        } = output.attributes()[output_row].payload.as_ref()
        else {
            panic!("custom data remains sparse F64")
        };
        assert_eq!(indices, &[0, 4]);
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            explicit.map(f64::to_bits)
        );
        assert_eq!(
            default.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            explicit[..2]
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn add_at_end_of_position_only_range_preserves_later_primitives_and_their_tangents() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, true);
    let source = fixtures.finish(data);
    let mut edit = SceneGeometryReplacement::new(target(0));
    edit.normals = Some(VectorValues::F32(&NORMALS[..3]));
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::single_for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    let mapping = plan.mapping(0);
    assert_eq!(mapping.normal, None);
    assert_eq!(mapping.tangent, None);
    assert_eq!(mapping.position, Some(0));
    assert_eq!(mapping.smoothing, None);
    assert_eq!(mapping.output_normal, Some(1));
    assert_eq!(super::source_attribute_for_output(plan, 1), None);
    assert_eq!(super::output_row_for_source(plan, 1), Some(2));
    let mut operation = fixture_operation();
    let output = operation
        .with_output_execution(|execution| plan.retain(execution))
        .unwrap();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert!(output.primitives()[0].indices().is_none());
    assert_eq!(output.primitives()[1].attributes.start(), 2);
    assert_eq!(output.attributes()[4].semantic, Semantic::Tangent);
    assert_eq!(
        output.attributes()[4].tangent_conventions,
        source.attributes()[3].tangent_conventions
    );
    assert!(std::ptr::eq(
        output.attributes()[4].payload.as_ref(),
        source.attributes()[3].payload.as_ref()
    ));
    let mut validation = Control::default();
    assert_eq!(
        output.validate_relations(&mut validation, &relation_nodes(3), &relation_appearance(2)),
        Ok(Ok(true))
    );
    assert_eq!(
        validation.completed,
        geometry_relation_work(output).unwrap()
    );
}

#[test]
fn selection_checks_targets_and_cardinality_without_allocating() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, true);
    let source = fixtures.finish(data);
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(VectorValues::F32(&NORMALS));
    edit.remove_tangents = true;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
    let mut planned = false;
    let allocation = allocation_counter::measure(|| {
        planned = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .is_ok();
    });
    assert!(planned);
    assert_eq!(allocation.count_total, 0);
    assert_eq!(allocation.bytes_total, 0);
    for local in [2, 3, u32::MAX] {
        let mut edit = SceneGeometryReplacement::new(target(local));
        edit.normals = Some(VectorValues::F32(&NORMALS));
        edit.remove_tangents = true;
        let edits = [edit];
        assert!(matches!(
            GeometrySelectionPlan::try_new(
                &source,
                &edits,
                SceneGeometryPlanScratch::single_for_test(&mut mappings),
                &mut Control::default()
            ),
            Err(TypedStorageBuildError::Invariant)
        ));
    }
    for normals in [&NORMALS[..0], &NORMALS[..5], &[[0.0, 0.0, 1.0]; 7][..]] {
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(VectorValues::F32(normals));
        edit.remove_tangents = true;
        let edits = [edit];
        assert!(matches!(
            GeometrySelectionPlan::try_new(
                &source,
                &edits,
                SceneGeometryPlanScratch::single_for_test(&mut mappings),
                &mut Control::default()
            ),
            Err(TypedStorageBuildError::Invariant)
        ));
    }
}

#[test]
fn f32_normal_writes_reject_invalid_vectors_and_accept_rounded_unit_vectors() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, true);
    let source = fixtures.finish(data);
    for bad in [
        [0.0; 3],
        [0.0, 0.0, 0.999],
        [0.0, 0.0, 1.001],
        [1.0; 3],
        [f32::NAN, 0.0, 1.0],
        [f32::INFINITY, 0.0, 0.0],
        [0.0, f32::NEG_INFINITY, 0.0],
    ] {
        let mut normals = NORMALS;
        normals[3] = bad;
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(VectorValues::F32(&normals));
        edit.remove_tangents = true;
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let mut operation = fixture_operation();
        assert!(matches!(
            operation.with_output_execution(|execution| plan.retain(execution)),
            Err(StoreRuntimeError::ConstructionInvariantUnverified)
        ));
        assert_eq!(source.primitives()[1].corner_count, 6);
        assert_eq!(source.attributes()[3].semantic, Semantic::Tangent);
    }
    let rounded = [[1.0_f32 / 3.0_f32.sqrt(); 3]; 6];
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(VectorValues::F32(&rounded));
    edit.remove_tangents = true;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::single_for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    let mut operation = fixture_operation();
    let output = operation
        .with_output_execution(|execution| plan.retain(execution))
        .unwrap();
    let _output = finish_geometry_edit(operation, source.data, output);
}
