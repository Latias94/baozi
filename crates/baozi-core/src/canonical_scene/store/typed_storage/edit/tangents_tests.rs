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

fn target() -> PrimitiveId {
    PrimitiveId::new(
        LogicalMeshId::new(SceneGenerationId::allocate().unwrap(), 0),
        1,
    )
}

fn name(source: &mut GeometryFixtureData, text: &str) -> TextRange {
    let start = source.names.len();
    source.names.extend_from_slice(text.as_bytes());
    TextRange(TableRange::new(start, text.len()))
}

fn attribute(
    fixtures: &mut GeometryFixtures,
    source: &mut GeometryFixtureData,
    semantic: Semantic,
    domain: AttributeDomain,
    lanes: u8,
    count: u32,
    payload: Payload,
) {
    source.attributes.push(StoredAttribute {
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

fn external_conventions(source: &mut GeometryFixtureData, basis: &str) -> StoredTangentConventions {
    StoredTangentConventions {
        basis: StoredTangentBasis::Namespaced {
            name: name(source, basis),
            version: NonZeroU32::new(2).unwrap(),
        },
        encoding: StoredTangentEncoding::Namespaced {
            name: name(source, "test:encoding"),
            version: NonZeroU32::new(3).unwrap(),
        },
    }
}

/// The middle primitive has two Normal and UV domains; only its external tangent is replaced.
fn geometry(fixtures: &mut GeometryFixtures, tangent: bool) -> GeometryFixtureData {
    let mut source = GeometryFixtureData {
        logical_meshes: Vec::new(),
        primitives: Vec::new().into(),
        attributes: Vec::new(),
        mesh_instances: vec![StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        }],
        names: Vec::new(),
    };
    attribute(
        fixtures,
        &mut source,
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[0.0; 9])),
    );
    let conventions = external_conventions(&mut source, "test:retained_basis");
    attribute(
        fixtures,
        &mut source,
        Semantic::Tangent,
        AttributeDomain::Vertex,
        4,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[1.0, 0.0, 0.0, 1.0].repeat(3))),
    );
    source.attributes.last_mut().unwrap().tangent_conventions = Some(conventions);
    let target_start = source.attributes.len();
    attribute(
        fixtures,
        &mut source,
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
        &mut source,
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
        &mut source,
        Semantic::Normal,
        AttributeDomain::Corner,
        3,
        6,
        Payload::DenseF32(FiniteScalarPool::fixture(&[0.0, 0.0, 1.0].repeat(6))),
    );
    if tangent {
        let conventions = external_conventions(&mut source, "test:removed_basis");
        attribute(
            fixtures,
            &mut source,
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
        source.attributes.last_mut().unwrap().tangent_conventions = Some(conventions);
    }
    attribute(
        fixtures,
        &mut source,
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
        &mut source,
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
    let custom = name(&mut source, "test:a_sparse");
    attribute(
        fixtures,
        &mut source,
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
    let custom = name(&mut source, "test:b_precise");
    attribute(
        fixtures,
        &mut source,
        Semantic::Custom(custom),
        AttributeDomain::Face,
        1,
        2,
        Payload::DenseF64(FiniteScalarPool::fixture(&[
            -0.0,
            f64::from_bits(0x3ff0_0000_0000_0001),
        ])),
    );
    let target_end = source.attributes.len();
    attribute(
        fixtures,
        &mut source,
        Semantic::Position,
        AttributeDomain::Vertex,
        3,
        3,
        Payload::DenseF32(FiniteScalarPool::fixture(&[2.0; 9])),
    );
    source.primitives = vec![
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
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
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(target_start, target_end - target_start),
            },
            Some(&[0, 1, 2, 0, 2, 3]),
            None,
        ),
        fixtures.primitive(
            StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(target_end, source.attributes.len() - target_end),
            },
            None,
            None,
        ),
    ]
    .into();
    let mesh_name = name(&mut source, "mesh α");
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
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(VectorValues::F32(&TANGENTS));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let mut plan = None;
        let allocation = allocation_counter::measure(|| {
            plan = Some(
                GeometrySelectionPlan::try_new(
                    &source,
                    &edits,
                    SceneGeometryPlanScratch::single_for_test(&mut mappings),
                    &mut Control::default(),
                )
                .unwrap(),
            );
        });
        assert_eq!(allocation.count_total, 0);
        assert_eq!(allocation.bytes_total, 0);
        let plan = plan.unwrap();
        let mapping = plan.mapping(0);
        assert_eq!(mapping.output_tangent, Some(5));
        assert_eq!(mapping.position, Some(2));
        assert_eq!(mapping.normal, Some(3));
        assert_eq!(mapping.uv, Some(6 + u32::from(had_tangent)));
        assert_eq!(mapping.tangent, had_tangent.then_some(5));
        let mut operation = fixture_operation();
        let output = operation
            .with_output_execution(|execution| plan.retain(execution))
            .unwrap();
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
        assert_eq!(
            ([
                output.logical_meshes().as_ptr() as usize,
                output.mesh_instances().as_ptr() as usize,
                output.names().as_ptr() as usize
            ] == source.directory_backing),
            !had_tangent
        );
        assert_ne!(
            [
                output.primitives().as_ptr() as usize,
                output.attributes().as_ptr() as usize
            ],
            source.fields_backing
        );
        let mut validation = Control::default();
        assert_eq!(
            output.validate_relations(&mut validation, &relation_nodes(2), &relation_appearance(0)),
            Ok(Ok(true))
        );
        assert_eq!(
            validation.completed,
            geometry_relation_work(output).unwrap()
        );
        assert_eq!(
            output.primitives()[0].attributes,
            source.primitives()[0].attributes
        );
        assert_eq!(
            output.primitives()[1].attributes.start(),
            source.primitives()[1].attributes.start()
        );
        assert_eq!(
            output.primitives()[2].attributes.start(),
            source.primitives()[2].attributes.start() + usize::from(!had_tangent)
        );
        for source_row in 0..source.attributes().len() as u32 {
            let destination = output_rows[(source_row) as usize].unwrap();
            assert_eq!(output_sources[(destination) as usize], Some(source_row));
            if destination == 5 {
                continue;
            }
            assert!(std::ptr::eq(
                output.attributes()[destination as usize].payload.as_ref(),
                source.attributes()[source_row as usize].payload.as_ref()
            ));
        }
        let row = &output.attributes()[5];
        assert_eq!(row.domain, AttributeDomain::Corner);
        assert_eq!(row.tangent_conventions, Some(GENERATED_CONVENTIONS));
        if had_tangent {
            assert!(!std::ptr::eq(
                row.payload.as_ref(),
                source.attributes()[5].payload.as_ref()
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
            output.names(),
            "test:retained_basistest:encodingtest:a_sparsetest:b_precisemesh α".as_bytes()
        );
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
        }) = output.attributes()[1].tangent_conventions
        else {
            panic!("sibling tangent keeps declarations")
        };
        assert_eq!(basis.get(output.names()), Some("test:retained_basis"));
        assert_eq!(basis_version.get(), 2);
        assert_eq!(encoding.get(output.names()), Some("test:encoding"));
        assert_eq!(encoding_version.get(), 3);
        assert_eq!(
            output.primitives()[1].indices(),
            Some(&[0, 1, 2, 0, 2, 3][..])
        );
        assert!(std::ptr::eq(
            output.primitives()[1].topology_payload().unwrap().as_ref(),
            source.primitives()[1].topology_payload().unwrap().as_ref()
        ));
        assert!(output.primitives()[0].indices().is_none());
        assert!(output.primitives()[2].indices().is_none());
        let Payload::SparseF32 {
            indices,
            values,
            default,
        } = output.attributes()[3].payload.as_ref()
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
        } = output.attributes()[8].payload.as_ref()
        else {
            panic!("custom fields retain sparse I32")
        };
        assert_eq!(indices, &[0, 5]);
        assert_eq!(values, &[0, i32::MIN]);
        assert_eq!(default, &[0]);
        let Payload::DenseF64(values) = output.attributes()[9].payload.as_ref() else {
            panic!("custom Face fields retain F64")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [(-0.0_f64).to_bits(), 0x3ff0_0000_0000_0001]
        );
        let Payload::DenseF32(values) = output.attributes()[10].payload.as_ref() else {
            panic!("sibling positions retain F32")
        };
        assert_eq!(&values[..], &[2.0; 9]);
        let removed = if had_tangent {
            "test:removed_basis".len() + "test:encoding".len()
        } else {
            0
        };
        assert_eq!(
            planned_name_bytes,
            if removed == 0 {
                0
            } else {
                source.names().len() - removed
            }
        );
        drop(source);
        let Payload::DenseF64(values) = output.attributes()[9].payload.as_ref() else {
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
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(VectorValues::F64(&tangents));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
        let edits = [edit];
        let mut mappings = [LocalMapping::EMPTY];
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::single_for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let tangent_row = plan.mapping(0).output_tangent.unwrap() as usize;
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
                &relation_nodes(2),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let row = &output.attributes()[tangent_row];
        assert_eq!(row.tangent_conventions, Some(GENERATED_CONVENTIONS));
        let Payload::DenseF64(values) = row.payload.as_ref() else {
            panic!("generated tangents retain F64")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            tangents
                .as_flattened()
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>()
        );
        assert!(std::ptr::eq(
            output.attributes()[2].payload.as_ref(),
            source.attributes()[2].payload.as_ref()
        ));
        if had_tangent {
            assert!(!std::ptr::eq(
                row.payload.as_ref(),
                source.attributes()[5].payload.as_ref()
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
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(VectorValues::F64(&tangents));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        assert_eq!(source.attributes()[5].domain, AttributeDomain::Vertex);
        assert_eq!(
            source.primitives()[1].indices(),
            Some(&[0, 1, 2, 0, 2, 3][..])
        );
    }
    let tangents = [[1.0 + 3.0 * f64::EPSILON, 0.0, 0.0, 1.0]; 6];
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(VectorValues::F64(&tangents));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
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
        let mut data = geometry(&mut fixtures, had_tangent);
        let source_row = data
            .attributes
            .iter()
            .position(|a| matches!(a.payload.as_ref(), Payload::SparseI32 { .. }))
            .unwrap();
        data.attributes[source_row].lanes = 2;
        data.attributes[source_row].payload = fixtures.field(Payload::SparseF64 {
            indices: vec![0, 5],
            values: FiniteScalarPool::fixture(&explicit),
            default: FiniteScalarPool::fixture(&explicit[..2]),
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
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(VectorValues::F32(&TANGENTS));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        } = output.attributes()[output_row].payload.as_ref()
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
    let mut data = geometry(&mut fixtures, true);
    let payload = fixtures.field(Payload::DenseF32(FiniteScalarPool::fixture(
        &[1.0, 0.0, 0.0, 1.0].repeat(6),
    )));
    data.attributes.insert(
        6,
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
    let range = data.primitives[1].attributes;
    data.primitives[1].attributes = TableRange::new(range.start(), range.len() + 1);
    let range = data.primitives[2].attributes;
    data.primitives[2].attributes = TableRange::new(range.start() + 1, range.len());
    let source = fixtures.finish(data);
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(VectorValues::F32(&TANGENTS));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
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

#[test]
fn invalid_generated_tangent_values_and_counts_are_rejected() {
    let mut fixtures = GeometryFixtures::new();
    let data = geometry(&mut fixtures, true);
    let source = fixtures.finish(data);
    for value in [
        [0.0; 4],
        [2.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, -0.0],
        [1.0, 0.0, 0.0, f32::NAN],
        [f32::INFINITY, 0.0, 0.0, 1.0],
    ] {
        let mut tangents = TANGENTS;
        tangents[5] = value;
        let mut edit = SceneGeometryReplacement::new(target());
        edit.tangents = Some(VectorValues::F32(&tangents));
        edit.normal_domain = AttributeDomain::Vertex;
        edit.uv_set = 7;
        edit.uv_domain = AttributeDomain::Corner;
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
        assert_eq!(source.attributes()[5].domain, AttributeDomain::Vertex);
    }
    let mut edit = SceneGeometryReplacement::new(target());
    edit.tangents = Some(VectorValues::F32(&TANGENTS[..5]));
    edit.normal_domain = AttributeDomain::Vertex;
    edit.uv_set = 7;
    edit.uv_domain = AttributeDomain::Corner;
    let edits = [edit];
    let mut mappings = [LocalMapping::EMPTY];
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
