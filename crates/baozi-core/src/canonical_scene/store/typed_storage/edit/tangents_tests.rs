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

const GENERATED_CONVENTIONS: StoredTangentConventions = StoredTangentConventions {
    basis: StoredTangentBasis::TriangleUvDerivative,
    encoding: StoredTangentEncoding::SignInW,
};
const TANGENTS: [[f32; 4]; 6] = [
    [1.0, -0.0, 0.0, 1.0],
    [1.0, 0.0, -0.0, 1.0],
    [1.0, 0.0, 0.0, 1.0],
    [-0.0, 1.0, 0.0, -1.0],
    [0.0, 1.0, -0.0, -1.0],
    [0.0, 1.0, 0.0, -1.0],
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

fn target() -> PrimitiveId {
    PrimitiveId::new(
        LogicalMeshId::new(SceneGenerationId::allocate().unwrap(), 0),
        1,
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
) {
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic,
        tangent_conventions: (semantic == Semantic::Tangent)
            .then_some(StoredTangentConventions::UNKNOWN),
        domain,
        lanes,
        element_count: count,
        payload: fixtures.field(payload),
    });
}

fn external_conventions(names: &mut Vec<u8>, basis: &str) -> StoredTangentConventions {
    StoredTangentConventions {
        basis: StoredTangentBasis::Namespaced {
            name: name(names, basis),
            version: NonZeroU32::new(2).unwrap(),
        },
        encoding: StoredTangentEncoding::Namespaced {
            name: name(names, "test:encoding"),
            version: NonZeroU32::new(3).unwrap(),
        },
    }
}

/// The middle primitive has two Normal and UV domains; only its external tangent is replaced.
fn geometry(fixtures: &mut GeometryFixtures, tangent: bool) -> GeometryFixtureData {
    geometry_with(fixtures, tangent, |_, _| {})
}

fn geometry_with(
    fixtures: &mut GeometryFixtures,
    tangent: bool,
    configure: impl FnOnce(&mut GeometryFixtures, &mut Vec<StoredAttribute>),
) -> GeometryFixtureData {
    let mut source = GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new(),
        mesh_instances: vec![StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        }],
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
        Payload::DenseF32(FiniteScalarPool::fixture(&[0.0; 9])),
    );
    let conventions = external_conventions(&mut names[0], "test:retained_basis");
    attribute(
        fixtures,
        &mut attributes[0],
        Semantic::Tangent,
        AttributeDomain::Vertex,
        4,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[1.0, 0.0, 0.0, 1.0].repeat(3))),
    );
    attributes[0].last_mut().unwrap().tangent_conventions = Some(conventions);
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
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Normal,
        AttributeDomain::Corner,
        3,
        6,
        Payload::DenseF32(FiniteScalarPool::fixture(&[0.0, 0.0, 1.0].repeat(6))),
    );
    if tangent {
        let conventions = external_conventions(&mut names[1], "test:removed_basis");
        attribute(
            fixtures,
            &mut attributes[1],
            Semantic::Tangent,
            AttributeDomain::Vertex,
            4,
            4,
            Payload::SparseF32 {
                indices: vec![1, 3],
                values: FiniteScalarPool::fixture(&[1.0, 0.0, 0.0, -1.0].repeat(2)),
                default: FiniteScalarPool::fixture(&[1.0, -0.0, 0.0, 1.0]),
            },
        );
        attributes[1].last_mut().unwrap().tangent_conventions = Some(conventions);
    }
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Texcoord(7),
        AttributeDomain::Vertex,
        2,
        4,
        Payload::DenseF32(FiniteScalarPool::fixture(&[
            0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0,
        ])),
    );
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Texcoord(7),
        AttributeDomain::Corner,
        2,
        6,
        Payload::SparseF32 {
            indices: vec![1, 2, 4, 5],
            values: FiniteScalarPool::fixture(&[1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0]),
            default: FiniteScalarPool::fixture(&[-0.0, 0.0]),
        },
    );
    let custom = name(&mut names[1], "test:a_sparse");
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Custom(custom),
        AttributeDomain::Corner,
        1,
        6,
        Payload::SparseI32 {
            indices: vec![0, 5],
            values: vec![0, i32::MIN],
            default: vec![0],
        },
    );
    let custom = name(&mut names[1], "test:b_precise");
    attribute(
        fixtures,
        &mut attributes[1],
        Semantic::Custom(custom),
        AttributeDomain::Face,
        1,
        2,
        Payload::DenseF64(FiniteScalarPool::fixture(&[
            -0.0,
            f64::from_bits(0x3ff0_0000_0000_0001),
        ])),
    );
    attribute(
        fixtures,
        &mut attributes[2],
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[2.0; 9])),
    );
    configure(fixtures, &mut attributes[1]);
    let [left_attributes, target_attributes, right_attributes] = attributes;
    let [left_names, target_names, right_names] = names;
    source.primitives = vec![
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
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
                material: crate::MaterialAssignment::Unspecified,
            },
            Some(&[0, 1, 2, 0, 2, 3]),
            None,
            target_attributes,
            target_names,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            None,
            right_attributes,
            right_names,
        ),
    ];
    let mesh_name = name(&mut source.names, "mesh α");
    source.logical_meshes.push(StoredLogicalMesh {
        primitives: TableRange::new(0, 3),
        name: Some(mesh_name),
    });
    source
}

#[test]
fn add_and_replace_share_sparse_fields_and_preserve_exact_declaration_text() {
    for had_tangent in [false, true] {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures, had_tangent);
        let source = fixtures.finish(data);
        assert_eq!(
            source.validate_relations(
                &mut Control::default(),
                &relation_nodes(2),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        let candidate = generated_f32(&mut operation, TANGENTS.to_vec());
        let original_backing = match candidate.values() {
            super::VectorValues::F32(values) => values.as_ptr().cast::<f32>(),
            _ => unreachable!(),
        };
        edit.tangents = Some(candidate);
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
        let generation = edit.target.generation();
        let mut rows = [SelectionRow::for_test(edit)];
        let mut plan = None;
        let allocation = allocation_counter::measure(|| {
            plan = Some(
                GeometrySelectionPlan::try_new(
                    &source,
                    &EMPTY_DEFORMATION,
                    generation,
                    SceneGeometryPlanScratch::for_test(&mut rows),
                    &mut Control::default(),
                )
                .unwrap(),
            );
        });
        assert_eq!(allocation.count_total, 0);
        assert_eq!(allocation.bytes_total, 0);
        let mut plan = plan.unwrap();
        let mapping = plan.mapping(0);
        assert_eq!(mapping.output_tangent, Some(3));
        assert_eq!(mapping.normal, Some(1));
        assert_eq!(mapping.tangent, had_tangent.then_some(3));

        let output = operation
            .with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            })
            .unwrap();
        let planned_primary_name_bytes = plan.mapping(0).primary_name_bytes;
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
            .find(|attribute| attribute.semantic == Semantic::Tangent)
            .unwrap();
        assert_eq!(generated.domain, AttributeDomain::Corner);
        let Payload::DenseF32(values) = generated.payload.as_ref() else {
            unreachable!()
        };
        assert_eq!(values.as_ptr(), original_backing);
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            TANGENTS
                .as_flattened()
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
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
        if had_tangent {
            assert_ne!(output_backings[1], source.primitives()[1].fields_backing[1]);
        } else {
            assert_eq!(output_backings[1], source.primitives()[1].fields_backing[1]);
        }
        assert_eq!(
            &output_backings[2..],
            &source.primitives()[1].fields_backing[2..]
        );
        let mut validation = Control::default();
        assert_eq!(
            output.validate_relations(&mut validation, &relation_nodes(2), &relation_appearance(0)),
            Ok(Ok(true))
        );
        assert_eq!(
            validation.completed,
            (output.primitives().len() + output.mesh_instances().len()) as u64
        );
        assert_eq!(
            output.primitives()[0].field_backings(),
            source.primitives()[0].fields_backing
        );
        assert_eq!(
            std::ptr::from_ref(&output.primitives()[0]) as usize,
            source.primitives_backing
        );
        assert_eq!(
            output.primitives()[2].field_backings(),
            source.primitives()[2].fields_backing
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
                let expected =
                    source_local + usize::from(primitive == 1 && source_local >= 3 && !had_tangent);
                assert_eq!(output_local, Some(expected as u32));
                let destination = output_local.unwrap() as usize;
                if primitive == 1 && destination == 3 {
                    continue;
                }
                let (destination_attribute, destination_names) = output.primitives()[primitive]
                    .attribute(destination)
                    .unwrap();
                let (source_attribute, source_names) = source.primitives()[primitive]
                    .attribute(source_local)
                    .unwrap();
                assert!(std::ptr::eq(
                    destination_attribute.payload.as_ref(),
                    source_attribute.payload.as_ref()
                ));
                if let Semantic::Custom(source_name) = source_attribute.semantic {
                    assert_eq!(
                        destination_attribute.semantic,
                        Semantic::Custom(source_name)
                    );
                    assert_eq!(
                        source_name.get(destination_names),
                        Some(source_name.get(source_names).unwrap())
                    );
                }
            }
        }
        let (row, primary_names) = output.primitives()[1].attribute(3).unwrap();
        assert_eq!(row.domain, AttributeDomain::Corner);
        assert_eq!(row.tangent_conventions, Some(GENERATED_CONVENTIONS));
        assert!(primary_names.is_empty());
        if had_tangent {
            assert!(!std::ptr::eq(
                row.payload.as_ref(),
                source.primitives()[1].attributes()[3].payload.as_ref()
            ));
        }
        let Payload::DenseF32(values) = row.payload.as_ref() else {
            panic!("generated tangents are dense F32")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            TANGENTS
                .as_flattened()
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            output.primitives()[1].attribute(6).unwrap().1,
            b"test:a_sparsetest:b_precise"
        );
        assert_eq!(output.names(), "mesh α".as_bytes());
        let (sibling_tangent, sibling_names) = output.primitives()[0].attribute(1).unwrap();
        assert_eq!(sibling_names, b"test:retained_basistest:encoding");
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
        }) = sibling_tangent.tangent_conventions
        else {
            panic!("sibling tangent keeps declarations")
        };
        assert_eq!(basis.get(sibling_names), Some("test:retained_basis"));
        assert_eq!(basis_version.get(), 2);
        assert_eq!(encoding.get(sibling_names), Some("test:encoding"));
        assert_eq!(encoding_version.get(), 3);
        assert_eq!(
            output.primitives()[1].indices(),
            Some(&[0, 1, 2, 0, 2, 3][..])
        );
        assert_eq!(
            output.primitives()[1]
                .topology_payload()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            source.primitives()[1].topology_backing,
        );
        assert!(output.primitives()[0].indices().is_none());
        assert!(output.primitives()[2].indices().is_none());
        let Payload::SparseF32 {
            indices,
            values,
            default,
        } = output.primitives()[1]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("authored normals retain sparse F32")
        };
        assert_eq!(indices, &[2]);
        for (values, expected) in [(values, [0.0_f32, -0.0, 1.0]), (default, [-0.0, 0.0, 1.0])] {
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                expected.map(f32::to_bits)
            );
        }
        let Payload::SparseI32 {
            indices,
            values,
            default,
        } = output.primitives()[1]
            .attributes()
            .get(6)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("custom fields retain sparse I32")
        };
        assert_eq!(indices, &[0, 5]);
        assert_eq!(values, &[0, i32::MIN]);
        assert_eq!(default, &[0]);
        let Payload::DenseF64(values) = output.primitives()[1]
            .attributes()
            .get(7)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("custom Face fields retain F64")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [(-0.0_f64).to_bits(), 0x3ff0_0000_0000_0001]
        );
        let Payload::DenseF32(values) = output.primitives()[2]
            .attributes()
            .get(0)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("sibling positions retain F32")
        };
        assert_eq!(&values[..], &[2.0; 9]);
        let removed = if had_tangent {
            "test:removed_basis".len() + "test:encoding".len()
        } else {
            0
        };
        assert_eq!(
            planned_primary_name_bytes,
            source.primitives()[1].attribute(0).unwrap().1.len() - removed
        );
        assert_eq!(planned_primary_name_bytes, 0);
        drop(source);
        let Payload::DenseF64(values) = output.primitives()[1]
            .attributes()
            .get(7)
            .unwrap()
            .payload
            .as_ref()
        else {
            unreachable!()
        };
        assert_eq!(values[0].to_bits(), (-0.0_f64).to_bits());
        assert_eq!(
            output.primitives()[1].indices(),
            Some(&[0, 1, 2, 0, 2, 3][..])
        );
    }
}

#[test]
fn generated_f64_tangents_have_independent_fields_and_preserve_candidate_bits() {
    let tangents = [
        [1.0, f64::from_bits(1), -0.0, 1.0],
        [f64::from_bits(0x3fef_ffff_ffff_ffff), -0.0, 0.0, -1.0],
        [0.0, -0.0, 1.0, 1.0],
        [0.0, 1.0, 0.0, -1.0],
        [-0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, -1.0, -1.0],
    ];
    for had_tangent in [false, true] {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures, had_tangent);
        let source = fixtures.finish(data);
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        let candidate = generated_f64(&mut operation, tangents.to_vec());
        let original_backing = match candidate.values() {
            super::VectorValues::F64(values) => values.as_ptr().cast::<f64>(),
            _ => unreachable!(),
        };
        edit.tangents = Some(candidate);
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        let tangent_row = plan.mapping(0).output_tangent.unwrap() as usize;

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
                &relation_nodes(2),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let row = output.primitives()[1]
            .attributes()
            .get(tangent_row)
            .unwrap();
        assert_eq!(row.domain, AttributeDomain::Corner);
        assert_eq!(row.tangent_conventions, Some(GENERATED_CONVENTIONS));
        let Payload::DenseF64(values) = row.payload.as_ref() else {
            panic!("generated tangents retain F64")
        };
        assert_eq!(values.as_ptr(), original_backing);
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            tangents
                .as_flattened()
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
        assert!(std::ptr::eq(
            output.primitives()[1].attributes()[0].payload.as_ref(),
            source.primitives()[1].attributes()[0].payload.as_ref()
        ));
        if had_tangent {
            assert!(!std::ptr::eq(
                row.payload.as_ref(),
                source.primitives()[1].attributes()[3].payload.as_ref()
            ));
        }
        assert_eq!(source.primitives()[1].corner_count, 6);
    }
}

#[test]
fn f64_tangent_writes_check_unit_tolerance_handedness_and_finite_candidates() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true);
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
    for invalid in [
        [0.0; 4],
        [1.0 + 5.0 * f64::EPSILON, 0.0, 0.0, 1.0],
        [1.0 + f64::from(f32::EPSILON) / 8.0, 0.0, 0.0, 1.0],
        [f64::NAN, 0.0, 0.0, 1.0],
        [1.0, f64::INFINITY, 0.0, 1.0],
        [1.0, 0.0, 0.0, -0.0],
        [1.0, 0.0, 0.0, f64::NAN],
        [1.0, 0.0, 0.0, f64::INFINITY],
    ] {
        let mut tangents = [[1.0, 0.0, 0.0, 1.0]; 6];
        tangents[5] = invalid;
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(generated_f64(&mut operation, tangents.to_vec()));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        assert_eq!(
            source.primitives()[1].attributes()[3].domain,
            AttributeDomain::Vertex
        );
        assert_eq!(
            source.primitives()[1].indices(),
            Some(&[0, 1, 2, 0, 2, 3][..])
        );
        facts.assert_unchanged(&source);
    }
    let tangents = [[1.0 + 3.0 * f64::EPSILON, 0.0, 0.0, 1.0]; 6];
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(generated_f64(&mut operation, tangents.to_vec()));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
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

#[test]
fn sparse_f64_is_shared_through_tangent_addition_and_replacement() {
    let explicit = [
        -0.0,
        f64::from_bits(1),
        f64::from_bits(1.0_f64.to_bits() + 1),
        1.0e250,
    ];
    for had_tangent in [false, true] {
        let mut fixtures = GeometryFixtures::new();
        let mut source_row = 0;
        let data = geometry_with(&mut fixtures, had_tangent, |fixtures, attributes| {
            source_row = attributes
                .iter()
                .position(|attribute| {
                    matches!(attribute.payload.as_ref(), Payload::SparseI32 { .. })
                })
                .unwrap();
            attributes[source_row].lanes = 2;
            attributes[source_row].payload = fixtures.field(Payload::SparseF64 {
                indices: vec![0, 5],
                values: FiniteScalarPool::fixture(&explicit),
                default: FiniteScalarPool::fixture(&explicit[..2]),
            });
        });
        let source = fixtures.finish(data);
        assert_eq!(
            source.validate_relations(
                &mut Control::default(),
                &relation_nodes(2),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(generated_f32(&mut operation, TANGENTS.to_vec()));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        assert_eq!(output_row, source_row + usize::from(!had_tangent));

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
                &relation_nodes(2),
                &relation_appearance(0)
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
        assert_eq!(indices, &[0, 5]);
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
fn selection_rejects_duplicate_source_tangents() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry_with(&mut fixtures, true, |fixtures, attributes| {
        let payload = fixtures.field(Payload::DenseF32(FiniteScalarPool::fixture(
            &[1.0, 0.0, 0.0, 1.0].repeat(6),
        )));
        attributes.insert(
            4,
            StoredAttribute {
                source_origin: None,
                semantic: Semantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions::UNKNOWN),
                domain: AttributeDomain::Corner,
                lanes: 4,
                element_count: 6,
                payload,
            },
        );
    });
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(generated_f32(&mut operation, TANGENTS.to_vec()));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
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

#[test]
fn invalid_generated_tangent_values_and_counts_are_rejected() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true);
    let source = fixtures.finish(data);
    let facts = geometry_facts(&source);
    for value in [
        [0.0; 4],
        [2.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, -0.0],
        [1.0, 0.0, 0.0, f32::NAN],
        [f32::INFINITY, 0.0, 0.0, 1.0],
    ] {
        let mut tangents = TANGENTS;
        tangents[5] = value;
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(generated_f32(&mut operation, tangents.to_vec()));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        assert_eq!(
            source.primitives()[1].attributes()[3].domain,
            AttributeDomain::Vertex
        );
        facts.assert_unchanged(&source);
    }
    let mut operation = fixture_operation();
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(generated_f32(&mut operation, TANGENTS[..5].to_vec()));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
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
