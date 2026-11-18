use crate::attribute::AttributeDomain;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::edit::selected::tests::EMPTY_DEFORMATION;
use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometrySelectionPlan, GeometrySelectionPlanError, SceneGeometryPlanScratch,
};
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryFixtureData, GeometryFixtures, GeometryReplacement as SceneGeometryReplacement,
    GeometrySelectionRow as SelectionRow, finish_geometry_edit, fixture_operation, generated_f32,
    generated_f64, geometry_facts,
};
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
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        self.completed += u64::from(bytes);
        Ok(action())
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

fn name(names: &mut Vec<u8>, text: &str) -> TextRange {
    let start = names.len();
    names.extend_from_slice(text.as_bytes());
    TextRange(TableRange::new(start, text.len()))
}

fn attribute(
    fixtures: &mut GeometryFixtures,
    attributes: &mut Vec<StoredAttribute>,
    semantic: Semantic,
    domain: AttributeDomain,
    lanes: u8,
    count: u32,
    payload: Payload,
) -> u32 {
    let index = attributes.len() as u32;
    attributes.push(StoredAttribute {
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
    geometry_with(fixtures, normal, tangent, |_, _, _| {})
}

fn geometry_with(
    fixtures: &mut GeometryFixtures,
    normal: bool,
    tangent: bool,
    configure: impl FnOnce(&mut GeometryFixtures, &mut [Vec<StoredAttribute>; 3], &mut [Vec<u8>; 3]),
) -> GeometryFixtureData {
    let mut storage = GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new(),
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
    let mut attributes = [Vec::new(), Vec::new(), Vec::new()];
    let mut names = [Vec::new(), Vec::new(), Vec::new()];
    attribute(
        fixtures,
        &mut attributes[0],
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ])),
    );
    attribute(
        fixtures,
        &mut attributes[1],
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
            &mut attributes[1],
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
            &mut attributes[1],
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
        &mut attributes[1],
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
        &mut attributes[1],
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
        &mut attributes[1],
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
    let wide = name(&mut names[1], "edit:a_dense_f64");
    attribute(
        fixtures,
        &mut attributes[1],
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
    let sparse = name(&mut names[1], "edit:b_sparse_i32");
    attribute(
        fixtures,
        &mut attributes[1],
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
    let unsigned = name(&mut names[1], "edit:c_dense_u32");
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Custom(unsigned),
        AttributeDomain::Face,
        1,
        2,
        Payload::DenseU32(vec![70, 71]),
    );
    let signed = name(&mut names[1], "edit:d_dense_i32");
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Custom(signed),
        AttributeDomain::Vertex,
        1,
        4,
        Payload::DenseI32(vec![-5, 0, 7, i32::MIN]),
    );
    attribute(
        fixtures,
        &mut attributes[2],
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
        &mut attributes[2],
        Semantic::Normal,
        AttributeDomain::Corner,
        3,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, 0.0, -1.0, 0.0, -0.0, -1.0, 0.0, 0.0, -1.0, -0.0, 0.0, -1.0,
        ])),
    );
    configure(fixtures, &mut attributes, &mut names);
    let [left_attributes, target_attributes, right_attributes] = attributes;
    let [left_names, target_names, right_names] = names;
    storage.primitives = vec![
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Authored(0),
            },
            None,
            None,
            left_attributes,
            left_names,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 4,
                corner_count: 6,
                face_count: 2,
                material: crate::MaterialAssignment::Authored(1),
            },
            Some(&[0, 1, 2, 0, 2, 3]),
            None,
            target_attributes,
            target_names,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::Polygons,
                vertex_count: 4,
                corner_count: 4,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
            },
            Some(&[3, 2, 1, 0]),
            Some(&[4]),
            right_attributes,
            right_names,
        ),
    ];
    let mesh_name = name(&mut storage.names, "shared mesh");
    storage.logical_meshes.push(StoredLogicalMesh {
        primitives: TableRange::new(0, 3),
        name: Some(mesh_name),
    });
    storage
}

#[test]
fn removing_tangents_compacts_primary_text_and_preserves_secondary_name_owners() {
    let mut fixtures = GeometryFixtures::new();
    let basis = "test:removed-basis";
    let encoding = "test:removed-sign";
    let removed_bytes = basis.len() + encoding.len();
    let mut original_names = Vec::new();
    let data = geometry_with(&mut fixtures, true, true, |_, attributes, names| {
        original_names = std::mem::take(&mut names[1]);
        names[1] = [
            basis.as_bytes(),
            encoding.as_bytes(),
            original_names.as_slice(),
        ]
        .concat();
        for attribute in &mut attributes[1] {
            if let Semantic::Custom(name) = &mut attribute.semantic {
                name.0 = TableRange::new(name.0.start() + removed_bytes, name.0.len());
            }
        }
        attributes[1]
            .iter_mut()
            .find(|attribute| attribute.semantic == Semantic::Tangent)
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
    });
    let source = fixtures.finish(data);
    let tangent_local = source.primitives()[1]
        .attributes()
        .iter()
        .position(|attribute| attribute.semantic == Semantic::Tangent)
        .unwrap();
    let secondary = source.primitives()[1].secondary().unwrap().as_ref();
    let secondary_owner = std::ptr::from_ref(secondary) as usize;
    let secondary_names_owner =
        std::ptr::from_ref(secondary.names_owner().unwrap().as_ref()) as usize;
    assert_eq!(
        source.validate_relations(
            &mut Control::default(),
            &relation_nodes(3),
            &relation_appearance(2)
        ),
        Ok(Ok(true))
    );
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(generated_f32(&mut operation, NORMALS.to_vec()));
    edit.remove_tangents = true;
    let generation = edit.target.generation();
    let mut rows = [SelectionRow::for_test(edit)];
    let mut plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        generation,
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(plan.mapping(0).primary_name_bytes, 0);

    let output = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let output_fields: Vec<_> = (0..source.primitives()[1].attributes().len() as u32)
        .map(|local| plan.output_attribute(1, local))
        .collect();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert_eq!(
        [
            output.logical_meshes().as_ptr() as usize,
            output.mesh_instances().as_ptr() as usize,
            output.names().as_ptr() as usize
        ],
        source.directory_backing
    );
    let output_backings = output.primitives()[1].field_backings();
    assert_ne!(output_backings[0], source.primitives()[1].fields_backing[0]);
    assert_ne!(output_backings[1], source.primitives()[1].fields_backing[1]);
    assert_eq!(
        output_backings[2..],
        source.primitives()[1].fields_backing[2..]
    );
    assert!(output.primitives()[1].primary().names().is_empty());
    assert!(output.primitives()[1].primary().names_owner().is_none());
    let secondary = output.primitives()[1].secondary().unwrap().as_ref();
    assert_eq!(std::ptr::from_ref(secondary) as usize, secondary_owner);
    assert_eq!(
        std::ptr::from_ref(secondary.names_owner().unwrap().as_ref()) as usize,
        secondary_names_owner
    );
    assert_eq!(secondary.names(), original_names);
    assert!(
        output.primitives()[1]
            .attributes()
            .iter()
            .all(|a| a.tangent_conventions.is_none())
    );
    for (source_local, output_local) in output_fields.into_iter().enumerate() {
        let Some(output_local) = output_local else {
            continue;
        };
        let (attribute, names) = output.primitives()[1]
            .attribute(output_local as usize)
            .unwrap();
        if let Semantic::Custom(name) = attribute.semantic {
            let (source_attribute, source_names) =
                source.primitives()[1].attribute(source_local).unwrap();
            let Semantic::Custom(source_name) = source_attribute.semantic else {
                unreachable!()
            };
            assert_eq!(name.get(names), source_name.get(source_names));
            assert_eq!(name, source_name);
            assert_eq!(
                names.as_ptr() as usize,
                source.primitives()[1].fields_backing[3]
            );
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
    assert_eq!(
        &source.primitives()[1].attribute(tangent_local).unwrap().1[..basis.len()],
        basis.as_bytes()
    );
    assert_eq!(
        output.logical_meshes()[0].name.unwrap().0.start(),
        source.logical_meshes()[0].name.unwrap().0.start()
    );
    drop(source);
    assert_eq!(
        output.primitives()[1].secondary().unwrap().as_ref().names(),
        original_names
    );
    assert_eq!(
        output.logical_meshes()[0].name.unwrap().get(output.names()),
        Some("shared mesh")
    );
}

#[test]
fn removing_target_tangent_preserves_other_primitive_tangent_conventions_and_names() {
    let mut fixtures = GeometryFixtures::new();
    let removed_basis = "test:removed-basis";
    let retained_basis = "test:retained-basis";
    let shared_encoding = "test:shared-sign";
    let retained_values = [
        1.0, -0.0, 0.0, -1.0, 0.0, 1.0, -0.0, 1.0, -0.0, 0.0, 1.0, -1.0, 1.0, 0.0, 0.0, 1.0,
    ];
    let mut original_names = Vec::new();
    let data = geometry_with(&mut fixtures, true, true, |fixtures, attributes, names| {
        original_names = std::mem::take(&mut names[1]);
        let removed = StoredTangentConventions {
            basis: StoredTangentBasis::Namespaced {
                name: name(&mut names[1], removed_basis),
                version: NonZeroU32::new(2).unwrap(),
            },
            encoding: StoredTangentEncoding::Namespaced {
                name: name(&mut names[1], shared_encoding),
                version: NonZeroU32::new(3).unwrap(),
            },
        };
        let removed_name_bytes = names[1].len();
        names[1].extend_from_slice(&original_names);
        let retained = StoredTangentConventions {
            basis: StoredTangentBasis::Namespaced {
                name: name(&mut names[2], retained_basis),
                version: NonZeroU32::new(5).unwrap(),
            },
            encoding: StoredTangentEncoding::Namespaced {
                name: name(&mut names[2], shared_encoding),
                version: NonZeroU32::new(7).unwrap(),
            },
        };
        for attribute in &mut attributes[1] {
            if let Semantic::Custom(name) = &mut attribute.semantic {
                name.0 = TableRange::new(name.0.start() + removed_name_bytes, name.0.len());
            }
        }
        attributes[1]
            .iter_mut()
            .find(|attribute| attribute.semantic == Semantic::Tangent)
            .unwrap()
            .tangent_conventions = Some(removed);
        let retained_attribute = attribute(
            fixtures,
            &mut attributes[2],
            Semantic::Tangent,
            AttributeDomain::Corner,
            4,
            4,
            Payload::DenseF32(FiniteScalarPool::fixture(&retained_values)),
        );
        attributes[2][retained_attribute as usize].tangent_conventions = Some(retained);
    });
    let removed_attribute = data.primitives[1]
        .attributes()
        .iter()
        .position(|attribute| attribute.semantic == Semantic::Tangent)
        .unwrap() as u32;
    let retained_attribute = 2;
    let right_attribute_count = data.primitives[2].attributes().len();
    let source = fixtures.finish(data);
    assert_eq!(
        source.validate_relations(
            &mut Control::default(),
            &relation_nodes(3),
            &relation_appearance(2)
        ),
        Ok(Ok(true))
    );
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(generated_f32(&mut operation, NORMALS.to_vec()));
    edit.remove_tangents = true;
    let generation = edit.target.generation();
    let mut rows = [SelectionRow::for_test(edit)];
    let mut plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        generation,
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(plan.output_attribute(1, removed_attribute), None);
    let output_attribute = plan.output_attribute(2, retained_attribute).unwrap();
    assert_eq!(output_attribute, retained_attribute);
    assert_eq!(plan.mapping(0).primary_name_bytes, 0);

    let output = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert_eq!(output.names(), source.names());
    assert!(output.primitives()[1].primary().names().is_empty());
    assert!(output.primitives()[1].primary().names_owner().is_none());
    assert_eq!(
        output.primitives()[1].secondary().unwrap().as_ref().names(),
        original_names
    );
    assert_eq!(
        output.primitives()[1].field_backings()[2..],
        source.primitives()[1].fields_backing[2..]
    );
    assert_eq!(
        output.primitives()[2].field_backings(),
        source.primitives()[2].fields_backing
    );
    let (row, names) = output.primitives()[2]
        .attribute(output_attribute as usize)
        .unwrap();
    assert_eq!(
        names,
        [retained_basis.as_bytes(), shared_encoding.as_bytes()].concat()
    );
    assert!(
        output.primitives()[1]
            .attributes()
            .iter()
            .all(|a| a.semantic != Semantic::Tangent && a.tangent_conventions.is_none())
    );
    assert_eq!(
        output.primitives()[2].attributes().len(),
        right_attribute_count
    );
    assert!(
        output.primitives()[2]
            .attributes()
            .get(output_attribute as usize)
            .is_some()
    );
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
    assert_eq!(basis.get(names), Some(retained_basis));
    assert_eq!(basis_version.get(), 5);
    assert_eq!(basis.0.start(), 0);
    assert_eq!(encoding.get(names), Some(shared_encoding));
    assert_eq!(encoding_version.get(), 7);
    assert_eq!(encoding.0.start(), retained_basis.len());
    assert!(std::ptr::eq(
        row.payload.as_ref(),
        source.primitives()[2].attributes()[retained_attribute as usize]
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
        (output.primitives().len() + output.mesh_instances().len()) as u64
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
            let mut operation = fixture_operation();
            let mut edit = SceneGeometryReplacement::new(target(1));
            let candidate = generated_f32(&mut operation, NORMALS.to_vec());
            let original_backing = match candidate.values() {
                super::VectorValues::F32(values) => values.as_ptr().cast::<f32>(),
                _ => unreachable!(),
            };
            edit.normals = Some(candidate);
            edit.remove_tangents = true;
            let generation = edit.target.generation();
            let mut rows = [SelectionRow::for_test(edit)];
            let mut plan = GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                generation,
                SceneGeometryPlanScratch::for_test(&mut rows),
                &mut Control::default(),
            )
            .unwrap();
            assert_eq!(plan.mapping(0).row, 1);
            assert_eq!(plan.mapping(0).output_normal, Some(1));
            assert_eq!(plan.mapping(0).normal, normal.then_some(1));
            if tangent {
                assert_eq!(plan.output_attribute(1, if normal { 2 } else { 1 }), None);
            }

            let output = operation
                .with_output_execution(|execution| {
                    execution.with_output_storage(|storage| plan.retain(storage))
                })
                .unwrap();
            let output_attribute_count =
                source.attribute_count() + usize::from(!normal) - usize::from(tangent);
            let planned_primary_name_bytes = plan.mapping(0).primary_name_bytes;
            let source_primary_name_bytes = source.primitives()[1].primary().names().len();
            let output_fields: Vec<Vec<_>> = source
                .primitives()
                .iter()
                .enumerate()
                .map(|(primitive, row)| {
                    (0..row.attributes().len() as u32)
                        .map(|local| plan.output_attribute(primitive as u32, local))
                        .collect()
                })
                .collect();
            let source_facts = geometry_facts(&source);
            let output = finish_geometry_edit(operation, source.data, output);
            let source = source_facts;
            let output = &output;
            let generated = output.primitives()[1]
                .attributes()
                .iter()
                .find(|attribute| attribute.semantic == Semantic::Normal)
                .unwrap();
            assert_eq!(generated.domain, AttributeDomain::Corner);
            let Payload::DenseF32(values) = generated.payload.as_ref() else {
                unreachable!()
            };
            assert_eq!(values.as_ptr(), original_backing);
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                NORMALS
                    .as_flattened()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>()
            );
            assert_eq!(output_attribute_count, output.attribute_count());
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
                (output.primitives().len() + output.mesh_instances().len()) as u64
            );
            assert_eq!(output.names(), source.names());
            assert_eq!(planned_primary_name_bytes, source_primary_name_bytes);
            assert_eq!(
                [
                    output.logical_meshes().as_ptr() as usize,
                    output.mesh_instances().as_ptr() as usize,
                    output.names().as_ptr() as usize
                ],
                source.directory_backing
            );
            let output_backings = output.primitives()[1].field_backings();
            assert_ne!(output_backings[0], source.primitives()[1].fields_backing[0]);
            assert_eq!(
                output_backings[1..],
                source.primitives()[1].fields_backing[1..]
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
                output.primitives()[0].field_backings(),
                source.primitives()[0].fields_backing
            );
            assert_eq!(
                std::ptr::from_ref(&output.primitives()[0]) as usize,
                source.primitives_backing
            );
            assert_eq!(output.primitives()[1].corner_count, 6);
            assert_eq!(output.primitives()[1].face_count, 2);
            assert_eq!(
                output.primitives()[2].field_backings(),
                source.primitives()[2].fields_backing
            );
            assert_eq!(output.primitives()[2].topology, TopologyKind::Polygons);
            let attributes = output.primitives()[1].attributes();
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
            let Payload::DenseF32(values) = attributes[1].payload.as_ref() else {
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
            for (primitive, fields) in output_fields.iter().enumerate() {
                assert_eq!(
                    std::ptr::from_ref(&output.primitives()[primitive]) as usize,
                    source.primitives()[primitive].owner_backing
                );
                assert_eq!(
                    output.primitives()[primitive]
                        .secondary()
                        .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                    source.primitives()[primitive].secondary_backing,
                );
                for (source_local, &output_local) in fields.iter().enumerate() {
                    let expected = if primitive != 1 || source_local == 0 {
                        Some(source_local as u32)
                    } else {
                        match source.primitives()[primitive].attributes()[source_local].semantic {
                            Semantic::Normal => Some(1),
                            Semantic::Tangent => None,
                            _ => Some(
                                (source_local + usize::from(!normal) - usize::from(tangent)) as u32,
                            ),
                        }
                    };
                    assert_eq!(output_local, expected);
                    let Some(output_local) = output_local else {
                        continue;
                    };
                    if primitive == 1 && output_local == 1 {
                        continue;
                    }
                    assert!(std::ptr::eq(
                        output.primitives()[primitive].attributes()[output_local as usize]
                            .payload
                            .as_ref(),
                        source.primitives()[primitive].attributes()[source_local]
                            .payload
                            .as_ref()
                    ));
                }
            }
            if normal {
                assert!(!std::ptr::eq(
                    output.primitives()[1].attributes()[1].payload.as_ref(),
                    source.primitives()[1].attributes()[1].payload.as_ref()
                ));
            }
            for primitive in [1, 2] {
                assert_eq!(
                    output.primitives()[primitive]
                        .topology_payload()
                        .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
                    source.primitives()[primitive].topology_backing,
                );
            }
            for (row, expected) in [
                (
                    (0, 0),
                    &[0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0][..],
                ),
                (
                    (1, 0),
                    &[0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0][..],
                ),
                (
                    (1, 2),
                    &[0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0][..],
                ),
                (
                    (2, 0),
                    &[2.0, 0.0, 0.0, 3.0, 0.0, 0.0, 3.0, 1.0, 0.0, 2.0, 1.0, 0.0][..],
                ),
                (
                    (2, 1),
                    &[
                        0.0, 0.0, -1.0, 0.0, -0.0, -1.0, 0.0, 0.0, -1.0, -0.0, 0.0, -1.0,
                    ][..],
                ),
            ] {
                let Payload::DenseF32(values) = output.primitives()[row.0]
                    .attributes()
                    .get(row.1)
                    .unwrap()
                    .payload
                    .as_ref()
                else {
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
            } = attributes[3].payload.as_ref()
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
            } = attributes[4].payload.as_ref()
            else {
                panic!("smoothing groups retain sparse U32")
            };
            assert_eq!(indices, &[1]);
            assert_eq!(values, &[9]);
            assert_eq!(default, &[0]);
            let Payload::DenseF64(values) = attributes[5].payload.as_ref() else {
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
            } = attributes[6].payload.as_ref()
            else {
                panic!("custom Corner fields retain sparse I32")
            };
            assert_eq!(indices, &[0, 4]);
            assert_eq!(values, &[0, -7, 99, -12]);
            assert_eq!(default, &[0, -7]);
            let Payload::DenseU32(values) = attributes[7].payload.as_ref() else {
                panic!("custom Face fields retain U32")
            };
            assert_eq!(values, &[70, 71]);
            let Payload::DenseI32(values) = attributes[8].payload.as_ref() else {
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
            for local in 0..attributes.len() {
                let (attribute, names) = output.primitives()[1].attribute(local).unwrap();
                if let Semantic::Custom(name) = attribute.semantic {
                    assert!(name.get(names).unwrap().starts_with("edit:"));
                }
            }
            let Payload::DenseF32(values) = attributes[0].payload.as_ref() else {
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
        let mut operation = fixture_operation();
        let candidate = generated_f64(&mut operation, normals.to_vec());
        let original_backing = match candidate.values() {
            super::VectorValues::F64(values) => values.as_ptr().cast::<f64>(),
            _ => unreachable!(),
        };
        assert!(candidate.is_f64());
        assert!(!candidate.is_empty());
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(candidate);
        edit.remove_tangents = true;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        let normal_row = plan.mapping(0).output_normal.unwrap() as usize;

        let output = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            })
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
        assert_eq!(
            output.primitives()[1].attributes()[normal_row].domain,
            AttributeDomain::Corner
        );
        let Payload::DenseF64(values) = output.primitives()[1]
            .attributes()
            .get(normal_row)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("generated normals retain F64")
        };
        assert_eq!(values.as_ptr(), original_backing);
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
            output.primitives()[1].attributes()[0].payload.as_ref(),
            source.primitives()[1].attributes()[0].payload.as_ref()
        ));
        if had_normal {
            assert!(!std::ptr::eq(
                output.primitives()[1].attributes()[normal_row]
                    .payload
                    .as_ref(),
                source.primitives()[1].attributes()[1].payload.as_ref()
            ));
        }
    }
}

#[test]
fn f64_normal_writes_use_f64_unit_tolerance_and_reject_nonfinite_candidates() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, false);
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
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
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(generated_f64(&mut operation, normals.to_vec()));
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();

        assert!(matches!(
            operation.with_output_execution(
                |execution| execution.with_output_storage(|storage| plan.retain(storage))
            ),
            Err(baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError::Runtime(StoreRuntimeError::ConstructionInvariantUnverified))
        ));
        let Payload::SparseF32 {
            indices,
            values,
            default,
        } = source.primitives()[1]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
        else {
            unreachable!()
        };
        assert_eq!(indices, &[2]);
        assert_eq!(values[1].to_bits(), (-0.0_f32).to_bits());
        assert_eq!(default[0].to_bits(), (-0.0_f32).to_bits());
        facts.assert_unchanged(&source);
    }
    for normal in [
        [1.0 / 3.0_f64.sqrt(); 3],
        [1.0 + 3.0 * f64::EPSILON, 0.0, 0.0],
    ] {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures, true, false);
        let source = fixtures.finish(data);
        let normals = [normal; 6];
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(generated_f64(&mut operation, normals.to_vec()));
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();

        let output = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            })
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
        let mut source_row = 0;
        let data = geometry_with(&mut fixtures, normal, tangent, |fixtures, attributes, _| {
            source_row = attributes[1]
                .iter()
                .position(|attribute| {
                    matches!(attribute.payload.as_ref(), Payload::SparseI32 { .. })
                })
                .unwrap();
            attributes[1][source_row].payload = fixtures.field(Payload::SparseF64 {
                indices: vec![0, 4],
                values: FiniteScalarPool::fixture(&explicit),
                default: FiniteScalarPool::fixture(&explicit[..2]),
            });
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
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(generated_f32(&mut operation, NORMALS.to_vec()));
        edit.remove_tangents = true;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        let output_row = plan.output_attribute(1, source_row as u32).unwrap() as usize;
        assert_eq!(
            output_row,
            source_row + usize::from(!normal) - usize::from(tangent)
        );

        let output = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            })
            .unwrap();
        let source_facts = geometry_facts(&source);
        let output = finish_geometry_edit(operation, source.data, output);
        let source = source_facts;
        let output = &output;
        assert!(std::ptr::eq(
            output.primitives()[1].attributes()[output_row]
                .payload
                .as_ref(),
            source.primitives()[1].attributes()[source_row]
                .payload
                .as_ref()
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
        } = output.primitives()[1]
            .attributes()
            .get(output_row)
            .unwrap()
            .payload
            .as_ref()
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
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target(0));
    edit.normals = Some(generated_f32(&mut operation, NORMALS[..3].to_vec()));
    let generation = edit.target.generation();
    let mut rows = [SelectionRow::for_test(edit)];
    let mut plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        generation,
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    let mapping = plan.mapping(0);
    assert_eq!(mapping.normal, None);
    assert_eq!(mapping.tangent, None);
    assert_eq!(mapping.output_normal, Some(1));
    assert!(plan.contains_output_attribute(0, 1));
    assert_eq!(plan.output_attribute(1, 0), Some(0));

    let output = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let source_facts = geometry_facts(&source);
    let output = finish_geometry_edit(operation, source.data, output);
    let source = source_facts;
    let output = &output;
    assert!(output.primitives()[0].indices().is_none());
    assert_eq!(
        output.primitives()[1].field_backings(),
        source.primitives()[1].fields_backing
    );
    assert_eq!(
        output.primitives()[1].attributes()[2].semantic,
        Semantic::Tangent
    );
    assert_eq!(
        output.primitives()[1].attributes()[2].tangent_conventions,
        source.primitives()[1].attributes()[2].tangent_conventions
    );
    assert!(std::ptr::eq(
        output.primitives()[1].attributes()[2].payload.as_ref(),
        source.primitives()[1].attributes()[2].payload.as_ref()
    ));
    let mut validation = Control::default();
    assert_eq!(
        output.validate_relations(&mut validation, &relation_nodes(3), &relation_appearance(2)),
        Ok(Ok(true))
    );
    assert_eq!(
        validation.completed,
        (output.primitives().len() + output.mesh_instances().len()) as u64
    );
}

#[test]
fn selection_checks_targets_and_cardinality_without_allocating() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, true);
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(generated_f32(&mut operation, NORMALS.to_vec()));
    edit.remove_tangents = true;
    let generation = edit.target.generation();
    let mut rows = [SelectionRow::for_test(edit)];
    let mut planned = false;
    let allocation = allocation_counter::measure(|| {
        planned = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .is_ok();
    });
    assert!(planned);
    assert_eq!(allocation.count_total, 0);
    assert_eq!(allocation.bytes_total, 0);
    for local in [2, 3, u32::MAX] {
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(local));
        edit.normals = Some(generated_f32(&mut operation, NORMALS.to_vec()));
        edit.remove_tangents = true;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let result = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        );
        if local == 2 {
            assert!(matches!(
                result,
                Err(GeometrySelectionPlanError::Build(
                    TypedStorageBuildError::Invariant
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(GeometrySelectionPlanError::InvalidTarget)
            ));
        }
        facts.assert_unchanged(&source);
    }
    for normals in [&NORMALS[..0], &NORMALS[..5], &[[0.0, 0.0, 1.0]; 7][..]] {
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(generated_f32(&mut operation, (normals).to_vec()));
        edit.remove_tangents = true;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        assert!(matches!(
            GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                generation,
                SceneGeometryPlanScratch::for_test(&mut rows),
                &mut Control::default()
            ),
            Err(GeometrySelectionPlanError::Build(
                TypedStorageBuildError::Invariant
            ))
        ));
        facts.assert_unchanged(&source);
    }
}

#[test]
fn f32_normal_writes_reject_invalid_vectors_and_accept_rounded_unit_vectors() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true, true);
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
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
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target(1));
        edit.normals = Some(generated_f32(&mut operation, normals.to_vec()));
        edit.remove_tangents = true;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            generation,
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();

        assert!(matches!(
            operation.with_output_execution(
                |execution| execution.with_output_storage(|storage| plan.retain(storage))
            ),
            Err(baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError::Runtime(StoreRuntimeError::ConstructionInvariantUnverified))
        ));
        assert_eq!(source.primitives()[1].corner_count, 6);
        assert_eq!(
            source.primitives()[1].attributes()[2].semantic,
            Semantic::Tangent
        );
        facts.assert_unchanged(&source);
    }
    let rounded = [[1.0_f32 / 3.0_f32.sqrt(); 3]; 6];
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target(1));
    edit.normals = Some(generated_f32(&mut operation, rounded.to_vec()));
    edit.remove_tangents = true;
    let generation = edit.target.generation();
    let mut rows = [SelectionRow::for_test(edit)];
    let mut plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        generation,
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();

    let output = operation
        .with_output_execution(|execution| {
            execution.with_output_storage(|storage| plan.retain(storage))
        })
        .unwrap();
    let _output = finish_geometry_edit(operation, source.data, output);
}
