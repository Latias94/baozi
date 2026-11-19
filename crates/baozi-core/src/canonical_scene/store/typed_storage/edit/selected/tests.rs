use super::super::VectorValues;
use super::writer::append_selector;
use super::*;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    self, GeometryFixture, GeometryFixtureData, GeometryFixtures,
    GeometryReplacementFixture as SceneGeometryReplacement, geometry_fixture_rows,
};
use crate::canonical_scene::store::typed_storage::indices::GeometryU32Pool;
use crate::canonical_scene::store::typed_storage::tests::{relation_appearance, relation_nodes};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMesh, StoredPrimitiveView, TableRange, TextRange,
};
use crate::identity::{LogicalMeshId, SceneGenerationId};

mod morph;

pub(in crate::canonical_scene::store) const EMPTY_DEFORMATION: DeformationStorage =
    DeformationStorage {
        skins: Vec::new(),
        logical_morphs: Vec::new(),
        morph_definitions: Vec::new(),
        primitives: Vec::new(),
        morph_targets: Vec::new(),
        morph_deltas: Vec::new(),
        mesh_instances: Vec::new(),
        joints: Vec::new(),
        inverse_bind_matrices: Vec::new(),
        names: Vec::new(),
        influence_vertex_offsets: Vec::new(),
        influence_joints: Vec::new(),
        influence_weights: Vec::new(),
        influence_source_orders: Vec::new(),
        morph_weights: Vec::new(),
        morph_values: Vec::new(),
        morph_sparse_indices: Vec::new(),
    };

#[derive(Default)]
struct Control {
    completed: u64,
    stop: Option<u64>,
}
impl TypedStorageBuildControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        if self.stop == Some(self.completed) {
            return Err(self.completed);
        }
        let result = action();
        self.completed += 1;
        Ok(result)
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
            TypedStorageBuildControl::run_unit(self, || ())?;
        }
        TypedStorageBuildControl::run_unit(self, action)
    }
}
impl TypedStorageValidationControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action).map(Some)
    }
}

fn source_data(
    fixtures: &mut GeometryFixtures,
    count: usize,
    topology: TopologyKind,
) -> GeometryFixtureData {
    let mut geometry = GeometryFixtureData {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, count),
            name: None,
        }],
        primitives: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
    };
    let corners = if topology == TopologyKind::TriangleList {
        3
    } else {
        4
    };
    for _ in 0..count {
        let attributes = source_attributes(fixtures, topology);
        geometry.primitives.push(fixtures.primitive(
            StoredPrimitiveView {
                topology,
                vertex_count: corners as u32,
                corner_count: corners as u32,
                face_count: if matches!(
                    topology,
                    TopologyKind::TriangleList | TopologyKind::Polygons
                ) {
                    1
                } else {
                    2
                },
                material: crate::MaterialAssignment::Unspecified,
            },
            None,
            (topology == TopologyKind::Polygons).then_some(&[4][..]),
            attributes,
            Vec::new(),
        ));
    }
    geometry
}

fn source_attributes(
    fixtures: &mut GeometryFixtures,
    topology: TopologyKind,
) -> Vec<StoredAttribute> {
    let corners = if topology == TopologyKind::TriangleList {
        3
    } else {
        4
    };
    vec![StoredAttribute {
        source_origin: None,
        semantic: Semantic::Position,
        tangent_conventions: None,
        domain: AttributeDomain::Vertex,
        lanes: 3,
        element_count: corners as u32,
        payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(
            &[0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0][..corners * 3],
        ))),
    }]
}

fn source(count: usize, topology: TopologyKind) -> GeometryFixture {
    let mut fixtures = GeometryFixtures::new();
    let data = source_data(&mut fixtures, count, topology);
    fixtures.finish(data)
}

fn texcoords(fixtures: &mut GeometryFixtures, count: u32) -> StoredAttribute {
    StoredAttribute {
        source_origin: None,
        semantic: Semantic::Texcoord(0),
        tangent_conventions: None,
        domain: AttributeDomain::Vertex,
        lanes: 2,
        element_count: count,
        payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(&vec![
            0.0;
            count as usize
                * 2
        ]))),
    }
}

fn requests<'a>(count: usize) -> Vec<SceneGeometryReplacement<'a>> {
    let generation = SceneGenerationId::allocate().unwrap();
    (0..count)
        .map(|index| {
            SceneGeometryReplacement::new(PrimitiveId::new(
                LogicalMeshId::new(generation, 0),
                index as u32,
            ))
        })
        .collect()
}

// Sparse batch retention counts selected-row inspection, changed row pushes and payload writes.
// Publication swaps belong to the caller; invocation startup charges no work.
fn retain(
    mut plan: GeometrySelectionPlan<'_>,
    mut operation: fixtures::FixtureOperation,
) -> (GeometryChanges, u64) {
    let (output, work) = operation
        .with_output_execution(|execution| {
            let before = execution.consumed_work()?;
            assert_eq!(before, 0, "invocation startup must not charge work");
            let output = execution.with_output_storage(|storage| plan.retain(storage))?;
            Ok::<_, GeometryEditBuildError<fixtures::Dimension>>((
                output,
                execution.consumed_work()? - before,
            ))
        })
        .unwrap();
    let output = fixtures::finish_output(operation, output);
    (output, work)
}

fn check_relations(output: &GeometryStorage) {
    let mut validation = Control::default();
    assert_eq!(
        output.validate_relations(&mut validation, &relation_nodes(1), &relation_appearance(0),),
        Ok(Ok(true))
    );
    assert_eq!(
        validation.completed,
        (output.primitives().len() + output.mesh_instances().len()) as u64
    );
}

#[test]
fn planning_admits_only_changed_primitive_fields_without_future_scalar_writes() {
    const CORNERS: usize = 3 * 1024;
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
    let attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
    data.primitives[0] = fixtures.primitive(
        StoredPrimitiveView {
            corner_count: CORNERS as u32,
            face_count: (CORNERS / 3) as u32,
            ..data.primitives[0].view()
        },
        Some(&[0, 1, 2].repeat(CORNERS / 3)),
        None,
        attributes,
        Vec::new(),
    );
    let mut source = fixtures.finish(data);
    let normals = vec![[0.0_f64, -0.0, 1.0]; CORNERS];
    let mut operation = fixtures::fixture_operation();
    let mut edits = requests(1);
    edits[0].normals = Some(VectorValues::F64(&normals));
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let mut planning = Control {
        completed: 0,
        stop: Some(32),
    };
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut planning,
    )
    .expect("planning must not spend the later scalar-write allowance");
    assert!(plan.row_capacity.is_none());
    assert_eq!(plan.reconstructed_primitive_count(), 1);
    assert_eq!(plan.mapping(0).output_count, 2);
    let source_facts = fixtures::geometry_facts(&source);
    let (mut retained, work) = retain(plan, operation);
    let GeometryChanges::Single { row, fields, stats } = &retained else {
        panic!("one changed row retains its field groups")
    };
    assert_eq!(*row, 0);
    assert_eq!(fields.attribute_count(&source.primitives()[0]), 2);
    assert!(fields.primary.is_some());
    assert!(fields.secondary.is_none());
    assert!(fields.topology.is_none());
    assert_eq!(stats.attribute_count, 2);
    source_facts.assert_reversible(&mut source.data, &mut retained);
    let retained = fixtures::apply_geometry_changes(source.data, retained);
    let source = source_facts;
    let output = &retained;
    // Retention writes the Normal, its payload and the field-group change.
    assert_eq!(
        work,
        CORNERS.div_ceil(GENERATED_VECTORS_PER_ACTION) as u64 + 2
    );
    assert!(planning.completed < work);
    assert!(std::ptr::eq(
        output.primitives()[0].attributes()[0].payload.as_ref(),
        source.primitives()[0].attributes()[0].payload.as_ref()
    ));
    assert_eq!(
        output.primitives()[0]
            .topology_payload()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        source.primitives()[0].topology_backing,
    );
    assert_eq!(
        std::ptr::from_ref(&output.primitives()[0]) as usize,
        source.primitives()[0].owner_backing,
    );
    assert_eq!(
        &output.primitives()[0].field_backings()[1..],
        &source.primitives()[0].fields_backing[1..],
    );
    assert_eq!(
        output.primitives()[0].attributes()[1].domain,
        AttributeDomain::Corner
    );
    assert_eq!(
        output.primitives()[0].attributes()[1].element_count,
        CORNERS as u32
    );
    let Payload::DenseF64(values) = output.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        normals
            .as_flattened()
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
}

#[test]
fn generated_vertex_normals_keep_logical_cardinality_and_indexed_samples_after_source_drop() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
    attributes[0].payload = fixtures.field(Payload::SparseF64 {
        indices: vec![0, 2],
        values: FiniteScalarPool::fixture(&[0.0, -0.0, 0.0, 0.0, 1.0, 0.0]),
        default: FiniteScalarPool::fixture(&[1.0, 0.0, 0.0]),
    });
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Normal,
        tangent_conventions: None,
        domain: AttributeDomain::Corner,
        lanes: 3,
        element_count: 9,
        payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(
            &[0.0, 0.0, 1.0].repeat(9),
        ))),
    });
    data.primitives[0] = fixtures.primitive(
        StoredPrimitiveView {
            corner_count: 9,
            face_count: 3,
            ..data.primitives[0].view()
        },
        Some(&[2, 0, 1, 1, 0, 2, 0, 2, 1]),
        None,
        attributes,
        Vec::new(),
    );
    let source = fixtures.finish(data);
    let normals = [[1.0_f64, -0.0, 0.0], [0.0, 1.0, -0.0], [-0.0, 0.0, 1.0]];
    let mut operation = fixtures::fixture_operation();
    let mut edits = requests(1);
    edits[0].normal_domain = AttributeDomain::Vertex;
    edits[0].normals = Some(VectorValues::F64(&normals));
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(plan.mapping(0).normal, Some(1));
    assert_eq!(plan.mapping(0).output_normal, Some(1));
    assert_eq!(plan.output_attribute(0, 1), Some(1));
    assert!(plan.contains_output_attribute(0, 1));
    let position = std::ptr::from_ref(source.primitives()[0].attribute(0).unwrap().0);
    let source_facts = fixtures::geometry_facts(&source);
    let (retained, work) = retain(plan, operation);
    let retained = fixtures::apply_geometry_changes(source.data, retained);
    let source = source_facts;
    let output = &retained;
    assert_eq!(work, 3);
    assert_eq!(
        std::ptr::from_ref(output.primitives()[0].attribute(0).unwrap().0),
        position,
    );
    assert!(std::ptr::eq(
        output.primitives()[0].attributes()[0].payload.as_ref(),
        source.primitives()[0].attributes()[0].payload.as_ref()
    ));
    assert!(!std::ptr::eq(
        output.primitives()[0].attributes()[1].payload.as_ref(),
        source.primitives()[0].attributes()[1].payload.as_ref()
    ));
    assert_eq!(
        output.primitives()[0]
            .topology_payload()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        source.primitives()[0].topology_backing,
    );
    assert_eq!(
        source.primitives()[0].attributes()[1].domain,
        AttributeDomain::Corner
    );
    assert_eq!(source.primitives()[0].attributes()[1].element_count, 9);
    drop(source);
    assert_eq!(output.primitives()[0].attributes().len(), 2);
    assert_eq!(output.primitives()[0].attributes()[0].element_count, 3);
    assert_eq!(output.primitives()[0].vertex_count, 3);
    assert_eq!(output.primitives()[0].corner_count, 9);
    assert_eq!(
        output.primitives()[0].attributes()[1].domain,
        AttributeDomain::Vertex
    );
    assert_eq!(output.primitives()[0].attributes()[1].element_count, 3);
    let Payload::DenseF64(values) = output.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(values.len(), 9);
    let expected = [
        [-0.0_f64, 0.0, 1.0],
        [1.0, -0.0, 0.0],
        [0.0, 1.0, -0.0],
        [0.0, 1.0, -0.0],
        [1.0, -0.0, 0.0],
        [-0.0, 0.0, 1.0],
        [1.0, -0.0, 0.0],
        [-0.0, 0.0, 1.0],
        [0.0, 1.0, -0.0],
    ];
    let indices = output.primitives()[0].indices().unwrap();
    assert_eq!(indices, &[2, 0, 1, 1, 0, 2, 0, 2, 1]);
    for (corner, expected) in expected.into_iter().enumerate() {
        let start = indices[corner] as usize * 3;
        assert_eq!(
            values[start..start + 3]
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            expected.map(f64::to_bits)
        );
    }
    check_relations(output);
    drop(retained);
}

#[test]
fn generated_normals_keep_their_domain_when_lowering_indexed_topology() {
    let vertex_normals = [
        [1.0_f64, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [-1.0, 0.0, 0.0],
    ];
    let corner_normals = [
        [-1.0_f64, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let face_normals = [[0.0_f64, 0.0, 1.0], [0.0, 1.0, 0.0]];
    for (domain, normals) in [
        (AttributeDomain::Vertex, &vertex_normals[..]),
        (AttributeDomain::Corner, &corner_normals[..]),
        (AttributeDomain::Face, &face_normals[..]),
    ] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleStrip);
        let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleStrip);
        attributes.push(texcoords(&mut fixtures, 4));
        data.primitives[0] = fixtures.primitive(
            data.primitives[0].view(),
            Some(&[3, 0, 2, 1]),
            None,
            attributes,
            Vec::new(),
        );
        let source = fixtures.finish(data);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        });
        edits[0].normal_domain = domain;
        edits[0].normals = Some(VectorValues::F64(normals));
        edits[0].tangents = Some(VectorValues::F64(&[[1.0, 0.0, 0.0, 1.0]; 6]));
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        let source_facts = fixtures::geometry_facts(&source);
        let (retained, _) = retain(plan, operation);
        let retained = fixtures::apply_geometry_changes(source.data, retained);
        let source = source_facts;
        let output = &retained;
        assert_eq!(output.primitives()[0].topology, TopologyKind::TriangleList);
        assert_eq!(output.primitives()[0].vertex_count, 4);
        assert_eq!(output.primitives()[0].corner_count, 6);
        assert_eq!(output.primitives()[0].face_count, 2);
        assert_eq!(
            output.primitives()[0].indices(),
            Some(&[3, 0, 2, 0, 1, 2][..])
        );
        assert_eq!(output.primitives()[0].attributes()[1].domain, domain);
        assert_eq!(
            output.primitives()[0].attributes()[1].element_count as usize,
            normals.len()
        );
        assert_eq!(
            output.primitives()[0].attributes()[2].domain,
            AttributeDomain::Corner
        );
        assert_eq!(output.primitives()[0].attributes()[2].element_count, 6);
        let Payload::DenseF64(values) = output.primitives()[0]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!()
        };
        assert_eq!(&values[..], normals.as_flattened());
        assert_eq!(source.primitives()[0].topology, TopologyKind::TriangleStrip);
        assert_eq!(source.primitives()[0].corner_count, 4);
        assert_eq!(source.primitives()[0].indices(), Some(&[3, 0, 2, 1][..]));
        check_relations(output);
    }
}

#[test]
fn generated_face_normals_use_output_faces_while_authored_fields_follow_source_faces() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::Polygons);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::Polygons);
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Normal,
        tangent_conventions: None,
        domain: AttributeDomain::Face,
        lanes: 3,
        element_count: 2,
        payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(&[
            1.0, 0.0, 0.0, 1.0, 0.0, 0.0,
        ]))),
    });
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Color(0),
        tangent_conventions: None,
        domain: AttributeDomain::Face,
        lanes: 3,
        element_count: 2,
        payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(&[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]))),
    });
    data.primitives[0] = fixtures.primitive(
        StoredPrimitiveView {
            corner_count: 8,
            face_count: 2,
            ..data.primitives[0].view()
        },
        Some(&[0, 1, 3, 2, 0, 1, 3, 2]),
        Some(&[4, 4]),
        attributes,
        Vec::new(),
    );
    let source = fixtures.finish(data);
    let original = fixtures::geometry_facts(&source);
    let normals = [
        [0.0_f64, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    for count in [2, 4] {
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]],
            face_offsets: &[0, 2, 4],
        });
        edits[0].normal_domain = AttributeDomain::Face;
        edits[0].normals = Some(VectorValues::F64(&normals[..count]));
        let mut rows = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        );
        if count == 2 {
            assert!(matches!(
                plan,
                Err(GeometrySelectionPlanError::Build(
                    TypedStorageBuildError::Invariant
                ))
            ));
            original.assert_unchanged(&source);
            continue;
        }
        let plan = plan.unwrap();
        assert_eq!(plan.output_attribute(0, 1), Some(1));
        assert_eq!(plan.output_attribute(0, 2), Some(2));
        let (changes, _) = retain(plan, operation);
        let GeometryChanges::Single { fields, .. } = changes else {
            panic!("one primitive changes")
        };
        assert_eq!(fields.row.face_count, 4);
        assert_eq!(fields.row.corner_count, 12);
        let attributes = fields.primary.unwrap().attributes;
        let generated = &attributes[0];
        assert_eq!(generated.domain, AttributeDomain::Face);
        assert_eq!(generated.element_count, 4);
        assert!(generated.source_origin.is_none());
        let Payload::DenseF64(values) = generated.payload.as_ref() else {
            panic!("generated width is retained")
        };
        assert_eq!(&values[..], normals.as_flattened());
        let authored = &fields.secondary.as_ref().unwrap()[0];
        assert_eq!(authored.domain, AttributeDomain::Face);
        assert_eq!(authored.element_count, 4);
        let Payload::DenseF64(colors) = authored.payload.as_ref() else {
            panic!("authored width is retained")
        };
        assert_eq!(
            &colors[..],
            &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]
        );
        original.assert_unchanged(&source);
    }
}

#[test]
fn invalid_generated_domains_and_cardinalities_are_rejected_before_retention() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleStrip);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleStrip);
    attributes.push(texcoords(&mut fixtures, 4));
    data.primitives[0] = fixtures.primitive(
        data.primitives[0].view(),
        Some(&[3, 0, 2, 1]),
        None,
        attributes,
        Vec::new(),
    );
    let source = fixtures.finish(data);
    let facts = fixtures::geometry_facts(&source);

    let normals = [[0.0_f64, 0.0, 1.0]; 6];
    let tangents = [[1.0_f64, 0.0, 0.0, 1.0]; 6];
    for (domain, count, tangent_count) in [
        (AttributeDomain::Vertex, 3, None),
        (AttributeDomain::Vertex, 5, None),
        (AttributeDomain::Vertex, 6, None),
        (AttributeDomain::Corner, 4, None),
        (AttributeDomain::Face, 0, None),
        (AttributeDomain::Face, 1, None),
        (AttributeDomain::Face, 3, None),
        (AttributeDomain::Face, 6, None),
        (AttributeDomain::Vertex, 4, Some(4)),
        (AttributeDomain::Corner, 6, Some(4)),
    ] {
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        });
        edits[0].normal_domain = domain;
        edits[0].normals = Some(VectorValues::F64(&normals[..count]));
        edits[0].tangents = tangent_count.map(|count| VectorValues::F64(&tangents[..count]));
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        assert!(matches!(
            GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                edits[0].target.generation(),
                SceneGeometryPlanScratch::for_test(&mut rows),
                &mut Control::default(),
            ),
            Err(GeometrySelectionPlanError::Build(
                TypedStorageBuildError::Invariant
            ))
        ));

        assert_eq!(source.primitives()[0].vertex_count, 4);
        assert_eq!(source.primitives()[0].corner_count, 4);
        assert_eq!(source.primitives()[0].indices(), Some(&[3, 0, 2, 1][..]));
        facts.assert_unchanged(&source);
    }
}

#[test]
fn selected_reconstruction_is_once_linear_and_bit_preserving_at_32_128_512() {
    let mut previous = None;
    for count in [32, 128, 512] {
        let mut source = source(count, TopologyKind::TriangleList);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(count);
        for edit in &mut edits {
            edit.normals = Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3]));
        }
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let scratch = SceneGeometryPlanScratch::for_test(&mut rows);
        let mut plan = None;
        let allocations = allocation_counter::measure(|| {
            plan = Some(
                GeometrySelectionPlan::try_new(
                    &source,
                    &EMPTY_DEFORMATION,
                    edits[0].target.generation(),
                    scratch,
                    &mut Control::default(),
                )
                .unwrap(),
            );
        });
        assert_eq!(allocations.count_total, 0);
        let plan = plan.unwrap();
        assert_eq!(plan.reconstructed_primitive_count(), count);
        assert!(plan.row_capacity.is_some());
        let source_facts = fixtures::geometry_facts(&source);
        let (mut retained, work) = retain(plan, operation);
        let GeometryChanges::Bulk { fields, stats } = &retained else {
            panic!("complete changed coverage retains dense field groups")
        };
        assert_eq!(fields.len(), count);
        assert_eq!(fields.capacity(), count);
        assert_eq!(stats.attribute_count, count * 2);
        for field in fields {
            assert!(field.primary.is_some());
            assert!(field.secondary.is_none());
            assert!(field.topology.is_none());
        }
        source_facts.assert_reversible(&mut source.data, &mut retained);
        let retained = fixtures::apply_geometry_changes(source.data, retained);
        let source = source_facts;
        let output = &retained;
        // Each change writes the Normal payload, descriptor, change and bulk row.
        assert_eq!(work, 4 * count as u64);
        check_relations(output);
        if let Some(previous_work) = previous {
            assert!(work <= previous_work * 4);
            assert!(work >= previous_work * 4 - 16);
        }
        previous = Some(work);
        for index in 0..count {
            assert_eq!(
                std::ptr::from_ref(&output.primitives()[index]) as usize,
                source.primitives()[index].owner_backing,
            );
            assert_eq!(
                &output.primitives()[index].field_backings()[1..],
                &source.primitives()[index].fields_backing[1..],
            );
            assert!(std::ptr::eq(
                output.primitives()[index].attributes()[0].payload.as_ref(),
                source.primitives()[index].attributes()[0].payload.as_ref()
            ));
            let Payload::DenseF64(position) = output.primitives()[index]
                .attributes()
                .get(0)
                .unwrap()
                .payload
                .as_ref()
            else {
                panic!()
            };
            assert_eq!(
                position
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                [0.0_f64, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f64::to_bits)
            );
            let Payload::DenseF64(normals) = output.primitives()[index]
                .attributes()
                .get(1)
                .unwrap()
                .payload
                .as_ref()
            else {
                panic!()
            };
            assert_eq!(&normals[..], &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        }
    }
}

#[test]
fn lowering_checks_exact_strip_parity_and_fan_origin_rotation() {
    for (topology, expected) in [
        (TopologyKind::TriangleStrip, [[0, 1, 2], [1, 3, 2]]),
        (TopologyKind::TriangleFan, [[1, 2, 0], [2, 3, 0]]),
    ] {
        let mut source = source(1, topology);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &expected,
            face_offsets: &[0, 1, 2],
        });
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        let rotated = expected.map(|[a, b, c]| [b, c, a]);
        let mut invalid = requests(1);
        invalid[0].origins = Some(SceneTriangleOrigins {
            triangles: &rotated,
            face_offsets: &[0, 1, 2],
        });
        let mut invalid_rows: Vec<_> =
            geometry_fixture_rows(&mut operation, invalid.iter().copied());
        assert!(
            GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                invalid[0].target.generation(),
                SceneGeometryPlanScratch::for_test(&mut invalid_rows),
                &mut Control::default(),
            )
            .is_err()
        );
        assert!(source.primitives().topologies().contains(topology));
        let source_facts = fixtures::geometry_facts(&source);
        let (mut retained, _) = retain(plan, operation);
        source_facts.assert_reversible(&mut source.data, &mut retained);
        let retained = fixtures::apply_geometry_changes(source.data, retained);
        let source = source_facts;
        let output = &retained;
        // Changed field descriptors and index topology; the Position payload keeps its actual alias.
        assert!(
            output
                .primitives()
                .topologies()
                .contains(TopologyKind::TriangleList)
        );
        assert!(!output.primitives().topologies().contains(topology));
        assert_eq!(
            output.primitives()[0].indices(),
            Some(expected.as_flattened())
        );
        assert!(std::ptr::eq(
            source.primitives()[0].attributes()[0].payload.as_ref(),
            output.primitives()[0].attributes()[0].payload.as_ref()
        ));
        check_relations(output);
    }
}

#[test]
fn indexed_lowering_uses_source_indices_and_rejects_out_of_domain_writes() {
    for receiving_vertex_count in [None, Some(3), Some(0)] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleStrip);
        let attributes = source_attributes(&mut fixtures, TopologyKind::TriangleStrip);
        data.primitives[0] = fixtures.primitive(
            data.primitives[0].view(),
            Some(&[3, 0, 2, 1]),
            None,
            attributes,
            Vec::new(),
        );
        let source = fixtures.finish(data);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        });
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let mut plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();

        let source_facts = fixtures::geometry_facts(&source);
        if let Some(count) = receiving_vertex_count {
            let capacity = capacity::<u32, u64>(6).unwrap();
            let mut values = GeometryU32Pool::allocate::<u64>(capacity).unwrap();
            let indices = source.primitives()[0].indices().unwrap();
            let output = values.append_indices(
                capacity,
                0,
                count,
                edits[0]
                    .origins
                    .unwrap()
                    .triangles
                    .iter()
                    .flatten()
                    .map(|&corner| Ok((corner as usize, indices[corner as usize]))),
                &mut Control::default(),
            );
            assert!(matches!(output, Err(
                crate::canonical_scene::store::typed_storage::indices::GeometryIndexWriteError::OutOfRange(
                    GeometryIndexOutOfRange { primitive: 0, corner: 0, index: 3, vertex_count }
                )
            ) if vertex_count == count));
            assert!(values.is_empty());
        } else {
            let output = operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            });
            let output = fixtures::finish_geometry_edit(operation, source.data, output.unwrap());
            assert_eq!(
                output.primitives()[0].indices(),
                Some(&[3, 0, 2, 0, 1, 2][..])
            );
            check_relations(&output);
        }
        assert_eq!(source_facts.primitives()[0].vertex_count, 4);
        assert_eq!(
            source_facts.primitives()[0].indices(),
            Some(&[3, 0, 2, 1][..])
        );
    }
}

#[test]
fn every_planning_action_is_cancellable_and_source_remains_unchanged() {
    let source = source(3, TopologyKind::TriangleList);
    let facts = fixtures::geometry_facts(&source);
    let mut operation = fixtures::fixture_operation();
    let mut edits = requests(3);
    for edit in &mut edits {
        edit.normals = Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3]));
    }
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let mut control = Control::default();
    GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut control,
    )
    .unwrap();
    for stop in 0..control.completed {
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let result = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control {
                completed: 0,
                stop: Some(stop),
            },
        );
        assert!(matches!(
            result,
            Err(GeometrySelectionPlanError::Build(TypedStorageBuildError::Control(actual)))
                if actual == stop
        ));
        facts.assert_unchanged(&source);
    }
    assert_eq!(source.attribute_count(), 3);
    for attribute in source
        .primitives()
        .iter()
        .flat_map(StoredPrimitive::attributes)
    {
        let Payload::DenseF64(position) = attribute.payload.as_ref() else {
            panic!()
        };
        assert_eq!(position[1].to_bits(), (-0.0_f64).to_bits());
    }
}

#[test]
fn retention_cancellation_releases_private_fields_at_every_real_control_poll() {
    use baozi_operation::{
        CancellationOrigin, CancellationSignal, ControlCause, FinalProgress, OperationControl,
    };
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct CancelAtPoll {
        seen: Arc<AtomicU64>,
        stop: Arc<AtomicU64>,
    }
    impl CancellationSignal for CancelAtPoll {
        fn is_cancelled(&self) -> bool {
            self.seen.fetch_add(1, Ordering::SeqCst) >= self.stop.load(Ordering::SeqCst)
        }
    }

    let source = source(3, TopologyKind::TriangleList);
    let facts = fixtures::geometry_facts(&source);
    let mut edits = requests(3);
    for edit in &mut edits {
        edit.normals = Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3]));
    }
    let attempt = |stop_at: Option<u64>| {
        let polls = Cell::new(0);
        let completed = Cell::new(0);
        let generation_reserved = Cell::new(false);
        let allocations = allocation_counter::measure(|| {
            let seen = Arc::new(AtomicU64::new(0));
            let stop = Arc::new(AtomicU64::new(u64::MAX));
            let control = OperationControl::default().with_cancellation(CancelAtPoll {
                seen: Arc::clone(&seen),
                stop: Arc::clone(&stop),
            });
            let mut operation = fixtures::fixture_operation_with_control(control);
            let mut rows = geometry_fixture_rows(&mut operation, edits.iter().copied());
            let mut plan = GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                edits[0].target.generation(),
                SceneGeometryPlanScratch::for_test(&mut rows),
                &mut Control::default(),
            )
            .unwrap();
            seen.store(0, Ordering::SeqCst);
            stop.store(stop_at.unwrap_or(u64::MAX), Ordering::SeqCst);
            let result = operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            });
            if stop_at.is_some() {
                assert!(matches!(
                    &result,
                    Err(StoreOutputStorageBuildError::Runtime(
                        StoreRuntimeError::Control(ControlCause::Cancelled {
                            origin: CancellationOrigin::Signal,
                        })
                    ))
                ));
            } else {
                assert!(result.is_ok());
            }
            polls.set(seen.load(Ordering::SeqCst));
            drop(result);
            drop(rows);
            let finished = operation
                .finish_output::<(), ()>(
                    None,
                    Some(1),
                    FinalProgress::new(
                        crate::canonical_scene::store::construction::SceneConstructionPhase::Validation,
                        crate::canonical_scene::store::construction::SceneConstructionUnit::WorkUnits,
                        1,
                    ),
                    || {
                        generation_reserved.set(true);
                        Ok(())
                    },
                )
                .unwrap();
            assert!(finished.output.is_none());
            completed.set(finished.resources.consumed_work());
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
        assert!(!generation_reserved.get());
        facts.assert_unchanged(&source);
        (polls.get(), completed.get())
    };
    let (successful_polls, successful_work) = attempt(None);
    assert!(successful_polls > 0);
    assert!(successful_work > 0);
    for stop in 0..successful_polls {
        let (_, completed) = attempt(Some(stop));
        assert!(completed <= successful_work);
    }
    for attribute in source
        .primitives()
        .iter()
        .flat_map(StoredPrimitive::attributes)
    {
        let Payload::DenseF64(position) = attribute.payload.as_ref() else {
            panic!()
        };
        assert_eq!(position[1].to_bits(), (-0.0_f64).to_bits());
    }
}

#[test]
fn two_changed_rows_keep_owner_capacity_and_work_independent_of_unrelated_prefix() {
    let normals = [[-0.0_f64, f64::from_bits(1), 1.0]; 3];
    let mut baseline = [None, None];
    for prefix in [0, 257] {
        for inspect_unchanged in [false, true] {
            let count = prefix + 5;
            let mut source = source(count, TopologyKind::TriangleList);
            let all_edits = requests(count);
            let mut operation = fixtures::fixture_operation();
            let mut edits = vec![all_edits[prefix], all_edits[prefix + 3]];
            for edit in &mut edits {
                edit.normals = Some(VectorValues::F64(&normals));
            }
            if inspect_unchanged {
                edits.insert(1, all_edits[prefix + 1]);
            }
            let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
            let mut plan = None;
            let allocations = allocation_counter::measure(|| {
                plan = Some(
                    GeometrySelectionPlan::try_new(
                        &source,
                        &EMPTY_DEFORMATION,
                        edits[0].target.generation(),
                        SceneGeometryPlanScratch::for_test(&mut rows),
                        &mut Control::default(),
                    )
                    .unwrap(),
                );
            });
            assert_eq!(allocations.count_total, 0);
            let plan = plan.unwrap();
            assert_eq!(plan.len(), 2 + usize::from(inspect_unchanged));
            assert_eq!(plan.reconstructed_primitive_count(), 2);
            assert_eq!(plan.row_capacity.unwrap().desired_capacity(), 2);
            let original = fixtures::geometry_facts(&source);
            let (mut changes, work) = retain(plan, operation);
            let GeometryChanges::Batch { rows, stats } = &changes else {
                panic!("two changed rows retain only their indexed owners")
            };
            assert_eq!(rows.len(), 2);
            assert_eq!([rows[0].row, rows[1].row], [prefix, prefix + 3]);
            assert_eq!(stats.attribute_count, count + 2);
            assert_eq!(work, 10 + u64::from(inspect_unchanged));
            let measured = (rows.capacity(), work);
            let baseline = &mut baseline[usize::from(inspect_unchanged)];
            if let Some(baseline) = baseline {
                assert_eq!(measured, *baseline);
            } else {
                *baseline = Some(measured);
            }
            assert_eq!(rows.capacity(), 2);
            original.assert_reversible(&mut source.data, &mut changes);

            let output = fixtures::apply_geometry_changes(source.data, changes);
            assert_eq!(output.attribute_count(), count + 2);
            assert_eq!(
                std::ptr::from_ref(&output.primitives()[0]) as usize,
                original.primitives_backing
            );
            check_relations(&output);
            for (row, primitive) in output.primitives().iter().enumerate() {
                let changed = row == prefix || row == prefix + 3;
                assert_eq!(
                    std::ptr::from_ref(primitive) as usize,
                    original.primitives()[row].owner_backing,
                );
                assert_eq!(
                    &primitive.field_backings()[1..],
                    &original.primitives()[row].fields_backing[1..],
                );
                assert_eq!(primitive.attributes().len(), if changed { 2 } else { 1 });
                assert!(std::ptr::eq(
                    primitive.attributes()[0].payload.as_ref(),
                    original.primitives()[row].attributes()[0].payload.as_ref(),
                ));
                if !changed {
                    assert_eq!(
                        primitive.field_backings(),
                        original.primitives()[row].fields_backing
                    );
                    continue;
                }
                let attributes = primitive.attributes();
                let Payload::DenseF64(values) = attributes[1].payload.as_ref() else {
                    panic!("generated normals retain their width")
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    normals
                        .iter()
                        .flatten()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>()
                );
            }
        }
    }
}

#[test]
fn generated_field_batches_check_invalid_rows_across_the_short_tail() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
    attributes.push(texcoords(&mut fixtures, 3));
    data.primitives[0] = fixtures.primitive(
        StoredPrimitiveView {
            corner_count: 9,
            face_count: 3,
            ..data.primitives[0].view()
        },
        Some(&[0, 1, 2].repeat(3)),
        None,
        attributes,
        Vec::new(),
    );
    let source = fixtures.finish(data);
    let facts = fixtures::geometry_facts(&source);
    for invalid in [None, Some(0), Some(7), Some(8)] {
        for tangent in [false, true] {
            let mut normals = [[0.0_f64, -0.0, 1.0]; 9];
            let mut tangents = [[1.0_f64, 0.0, -0.0, -1.0]; 9];
            if let Some(row) = invalid {
                if tangent {
                    tangents[row][3] = 0.0;
                } else {
                    normals[row][0] = f64::NAN;
                }
            }
            let mut operation = fixtures::fixture_operation();
            let mut edits = requests(1);
            edits[0].normals = Some(VectorValues::F64(&normals));
            edits[0].tangents = Some(VectorValues::F64(&tangents));
            let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
            let mut plan = GeometrySelectionPlan::try_new(
                &source,
                &EMPTY_DEFORMATION,
                edits[0].target.generation(),
                SceneGeometryPlanScratch::for_test(&mut rows),
                &mut Control::default(),
            )
            .unwrap();

            let result = operation.with_output_execution(|execution| {
                execution.with_output_storage(|storage| plan.retain(storage))
            });
            if invalid.is_some() {
                assert!(matches!(
                    result,
                    Err(StoreOutputStorageBuildError::Runtime(
                        StoreRuntimeError::ConstructionInvariantUnverified
                    ))
                ));
            } else {
                let changes = result.unwrap();
                let GeometryChanges::Single { fields, .. } = changes.as_ref() else {
                    panic!("one changed row retains its field groups")
                };
                assert!(fields.topology.is_none());
                assert_eq!(
                    source.primitives()[0].indices(),
                    Some(&[0, 1, 2, 0, 1, 2, 0, 1, 2][..])
                );
                let Payload::DenseF64(values) = fields.primary.as_ref().unwrap().attributes[1]
                    .payload
                    .as_ref()
                else {
                    panic!()
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    tangents
                        .as_flattened()
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>()
                );
            }
            drop(operation);
            facts.assert_unchanged(&source);
        }
    }
}

#[test]
fn generated_vector_retention_rejects_invalid_batches_and_preserves_control_errors() {
    use super::writer::retain_generated;
    use baozi_operation::{CancellationSignal, ControlCause, OperationControl};
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    struct CancelAtPoll(Arc<AtomicU64>, Arc<AtomicU64>);
    impl CancellationSignal for CancelAtPoll {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst) >= self.1.load(Ordering::SeqCst)
        }
    }

    for f64_width in [false, true] {
        for invalid in [0, 7, 8] {
            let attempt = |stop_at: Option<u64>| {
                let seen = Arc::new(AtomicU64::new(0));
                let stop = Arc::new(AtomicU64::new(u64::MAX));
                let control = OperationControl::default()
                    .with_cancellation(CancelAtPoll(Arc::clone(&seen), Arc::clone(&stop)));
                let mut operation = fixtures::fixture_operation_with_control(control);
                let mut values = [[0.0_f64, -0.0, 1.0]; 9];
                values[invalid][2] = 0.5;
                let buffer = if f64_width {
                    fixtures::generated_f64(&mut operation, values.to_vec())
                } else {
                    fixtures::generated_f32(
                        &mut operation,
                        values.map(|value| value.map(|value| value as f32)).to_vec(),
                    )
                };
                seen.store(0, Ordering::SeqCst);
                stop.store(stop_at.unwrap_or(u64::MAX), Ordering::SeqCst);
                let result = operation.with_output_execution(|execution| {
                    execution.with_output_storage(|storage| retain_generated(buffer, storage))
                });
                if stop_at.is_some() {
                    assert!(matches!(
                        result,
                        Err(StoreRuntimeError::Control(ControlCause::Cancelled { .. }))
                    ));
                } else {
                    assert!(matches!(
                        result,
                        Err(StoreRuntimeError::ConstructionInvariantUnverified)
                    ));
                }
                seen.load(Ordering::SeqCst)
            };
            let polls = attempt(None);
            for stop in 0..polls {
                attempt(Some(stop));
            }
        }
    }
}

#[test]
fn selected_sparse_writes_reject_invalid_selectors_before_they_reach_the_field() {
    for (values, expected) in [
        (&[0, 0][..], &[0][..]),
        (&[2, 1][..], &[2][..]),
        (&[1, 3][..], &[1][..]),
    ] {
        for stop in [None, Some(1)] {
            let plan = CapacityPlan::for_type::<u32>(0, 0, values.len()).unwrap();
            let mut output = super::super::allocate::<u32, u64>(plan).unwrap();
            let mut control = Control { completed: 0, stop };
            let mut previous = None;
            let result = values.iter().try_for_each(|&value| {
                append_selector(&mut output, plan, value, 3, &mut previous, &mut control)
            });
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
}

#[test]
fn unchanged_topology_preserves_exact_presence_and_original_backings() {
    for (topology, indices, sizes) in [
        (TopologyKind::TriangleList, None, None),
        (TopologyKind::TriangleList, Some(&[][..]), None),
        (
            TopologyKind::Polygons,
            Some(&[0, 1, 2, 3][..]),
            Some(&[4][..]),
        ),
    ] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = source_data(&mut fixtures, 1, topology);
        let mut row = data.primitives[0].view();
        if indices.is_some_and(<[u32]>::is_empty) {
            row.corner_count = 0;
            row.face_count = 0;
        }
        let attributes = source_attributes(&mut fixtures, topology);
        data.primitives[0] = fixtures.primitive(row, indices, sizes, attributes, Vec::new());
        let source = fixtures.finish(data);
        let mut operation = fixtures::fixture_operation();
        let edits = requests(1);
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        assert_eq!(plan.reconstructed_primitive_count(), 0);
        let source_facts = fixtures::geometry_facts(&source);
        let (retained, work) = retain(plan, operation);
        assert!(matches!(&retained, GeometryChanges::Unchanged));
        let retained = fixtures::apply_geometry_changes(source.data, retained);
        let source = source_facts;
        let output = &retained;
        source.assert_unchanged(output);
        assert_eq!(work, 0);
        assert_eq!(
            std::ptr::from_ref(&output.primitives()[0]) as usize,
            source.primitives_backing
        );
        assert_eq!(
            output.primitives()[0].field_backings(),
            source.primitives()[0].fields_backing
        );
        assert_eq!(output.primitives()[0].indices(), indices);
        assert_eq!(output.primitives()[0].polygon_face_sizes(), sizes);
        assert_eq!(
            output.primitives()[0]
                .topology_payload()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            source.primitives()[0].topology_backing,
        );
        drop(source);
        assert_eq!(output.primitives()[0].indices(), indices);
        assert_eq!(output.primitives()[0].polygon_face_sizes(), sizes);
        drop(retained);
    }
}

#[test]
fn tangent_dependency_mapping_uses_the_selected_authored_normal_domain() {
    for (domain, normal) in [
        (AttributeDomain::Vertex, 1),
        (AttributeDomain::Corner, 2),
        (AttributeDomain::Face, 3),
    ] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
        let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
        for domain in [
            AttributeDomain::Vertex,
            AttributeDomain::Corner,
            AttributeDomain::Face,
        ] {
            let count = if domain == AttributeDomain::Face {
                1
            } else {
                3
            };
            attributes.push(StoredAttribute {
                source_origin: None,
                semantic: Semantic::Normal,
                tangent_conventions: None,
                domain,
                lanes: 3,
                element_count: count as u32,
                payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(
                    &[0.0, 0.0, 1.0].repeat(count),
                ))),
            });
        }
        attributes.push(StoredAttribute {
            source_origin: None,
            semantic: Semantic::Texcoord(0),
            tangent_conventions: None,
            domain: AttributeDomain::Vertex,
            lanes: 2,
            element_count: 3,
            payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(&[
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
            ]))),
        });
        data.primitives[0] = fixtures.primitive(
            data.primitives[0].view(),
            None,
            None,
            attributes,
            Vec::new(),
        );
        let source = fixtures.finish(data);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].normal_domain = domain;
        edits[0].tangents = Some(VectorValues::F64(&[[1.0, 0.0, 0.0, 1.0]; 3]));
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        assert_eq!(plan.mapping(0).normal, Some(normal));
        assert_eq!(plan.output_attribute(0, normal), Some(normal));
        assert_eq!(plan.mapping(0).output_tangent, Some(4));
        let source_facts = fixtures::geometry_facts(&source);
        let (retained, _) = retain(plan, operation);
        let retained = fixtures::apply_geometry_changes(source.data, retained);
        let source = source_facts;
        let output = &retained;
        // Changed field descriptors and Tangent payload; Position, three Normals, and UV keep actual aliases.
        check_relations(output);
        let Payload::DenseF64(values) = output.primitives()[0]
            .attributes()
            .get(4)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!()
        };
        assert_eq!(
            &values[..],
            &[1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0]
        );
        for index in 0..4 {
            assert!(std::ptr::eq(
                output.primitives()[0].attributes()[index].payload.as_ref(),
                source.primitives()[0].attributes()[index].payload.as_ref()
            ));
        }
        assert!(std::ptr::eq(
            output.primitives()[0].attributes()[5].payload.as_ref(),
            source.primitives()[0].attributes()[4].payload.as_ref()
        ));
    }
}

#[test]
fn lowering_shares_vertex_payloads_and_rebuilds_corner_face_fields_with_sparse_bits() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::Polygons);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::Polygons);
    let default = [-0.0_f64, f64::from_bits(1)];
    for (domain, count, semantic) in [
        (AttributeDomain::Vertex, 4, Semantic::Texcoord(0)),
        (AttributeDomain::Corner, 4, Semantic::Texcoord(1)),
    ] {
        attributes.push(StoredAttribute {
            source_origin: None,
            semantic,
            tangent_conventions: None,
            domain,
            lanes: 2,
            element_count: count,
            payload: fixtures.field(Payload::SparseF64 {
                indices: vec![0, 3],
                values: FiniteScalarPool::fixture(&[-0.0, f64::from_bits(1), 1.0e200, 0.0]),
                default: FiniteScalarPool::fixture(&default),
            }),
        });
    }
    let corner_name = TextRange(TableRange::new(0, 6));
    let face_name = TextRange(TableRange::new(6, 4));
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Custom(corner_name),
        tangent_conventions: None,
        domain: AttributeDomain::Corner,
        lanes: 1,
        element_count: 4,
        payload: fixtures.field(Payload::DenseU32(vec![7, 8, 9, 10])),
    });
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Custom(face_name),
        tangent_conventions: None,
        domain: AttributeDomain::Face,
        lanes: 1,
        element_count: 1,
        payload: fixtures.field(Payload::DenseI32(vec![-9])),
    });
    data.primitives[0] = fixtures.primitive(
        data.primitives[0].view(),
        None,
        Some(&[4]),
        attributes,
        b"cornerface".to_vec(),
    );
    let mut source = fixtures.finish(data);
    let mut operation = fixtures::fixture_operation();
    let mut edits = requests(1);
    edits[0].origins = Some(SceneTriangleOrigins {
        triangles: &[[0, 1, 2], [0, 2, 3]],
        face_offsets: &[0, 2],
    });
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    let output_fields: Vec<_> = (0..plan.mapping(0).source_count as u32)
        .map(|local| plan.output_attribute(0, local))
        .collect();
    let source_facts = fixtures::geometry_facts(&source);
    let (mut retained, _) = retain(plan, operation);
    source_facts.assert_reversible(&mut source.data, &mut retained);
    let retained = fixtures::apply_geometry_changes(source.data, retained);
    let source = source_facts;
    let output = &retained;
    assert_eq!(
        std::ptr::from_ref(&output.primitives()[0]) as usize,
        source.primitives()[0].owner_backing,
    );
    assert_eq!(
        output.primitives()[0]
            .secondary()
            .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
        source.primitives()[0].secondary_backing,
    );
    assert_eq!(
        output.primitives()[0].field_backings()[1],
        source.primitives()[0].fields_backing[1],
    );
    assert_eq!(
        output.primitives()[0].field_backings()[3],
        source.primitives()[0].fields_backing[3],
    );
    assert_ne!(
        output.primitives()[0].field_backings()[2],
        source.primitives()[0].fields_backing[2],
    );
    // Changed field descriptors, topology and three projected payloads; two Vertex fields keep their aliases.
    for index in 0..2 {
        assert!(std::ptr::eq(
            output.primitives()[0].attributes()[index].payload.as_ref(),
            source.primitives()[0].attributes()[index].payload.as_ref()
        ));
    }
    for (offset, output_field) in output_fields[2..5].iter().enumerate() {
        let index = offset + 2;
        assert!(!std::ptr::eq(
            output.primitives()[0].attributes()[index].payload.as_ref(),
            source.primitives()[0].attributes()[index].payload.as_ref()
        ));
        assert_eq!(*output_field, Some(index as u32));
    }
    let Payload::SparseF64 {
        indices,
        values,
        default: output_default,
    } = output.primitives()[0]
        .attributes()
        .get(2)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(indices, &[0, 3, 5]);
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        [
            -0.0_f64,
            f64::from_bits(1),
            -0.0,
            f64::from_bits(1),
            1.0e200,
            0.0
        ]
        .map(f64::to_bits)
    );
    assert_eq!(
        output_default
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        default.map(f64::to_bits)
    );
    let Payload::DenseU32(corner) = output.primitives()[0]
        .attributes()
        .get(3)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(corner, &[7, 8, 9, 7, 9, 10]);
    let Payload::DenseI32(face) = output.primitives()[0]
        .attributes()
        .get(4)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(face, &[-9, -9]);
    check_relations(output);
    drop(source);
    assert_eq!(output.primitives()[0].attributes()[2].element_count, 6);
    assert_eq!(values[0].to_bits(), (-0.0_f64).to_bits());
    drop(retained);
}

#[test]
fn repeated_normal_replacement_releases_obsolete_fields_and_preserves_directory() {
    let mut fixtures = GeometryFixtures::new();
    let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
    let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Normal,
        tangent_conventions: None,
        domain: AttributeDomain::Corner,
        lanes: 3,
        element_count: 3,
        payload: attributes[0].payload.share(),
    });
    attributes.push(StoredAttribute {
        source_origin: None,
        semantic: Semantic::Custom(TextRange(TableRange::new(0, 9))),
        tangent_conventions: None,
        domain: AttributeDomain::Vertex,
        lanes: 1,
        element_count: 3,
        payload: fixtures.field(Payload::DenseU32(vec![7, 11, 13])),
    });
    data.primitives[0] = fixtures.primitive(
        data.primitives[0].view(),
        None,
        None,
        attributes,
        b"keep:name".to_vec(),
    );
    let source = fixtures.finish(data);
    assert!(std::ptr::eq(
        source.primitives()[0].attributes()[0].payload.as_ref(),
        source.primitives()[0].attributes()[1].payload.as_ref(),
    ));
    let mut operation = fixtures::fixture_operation();
    let mut edits = requests(1);
    edits[0].normals = Some(VectorValues::F64(&[[0.0, 1.0, 0.0]; 3]));
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(plan.output_attribute(0, 1), Some(1));
    let source_facts = fixtures::geometry_facts(&source);
    let (first, _) = retain(plan, operation);
    let first = fixtures::apply_geometry_changes(source.data, first);
    let source = source_facts;
    assert!(!std::ptr::eq(
        first.primitives()[0].attributes()[1].payload.as_ref(),
        source.primitives()[0].attributes()[1].payload.as_ref()
    ));
    assert!(std::ptr::eq(
        first.primitives()[0].attributes()[0].payload.as_ref(),
        source.primitives()[0].attributes()[0].payload.as_ref()
    ));
    assert_eq!(
        [
            first.logical_meshes().as_ptr() as usize,
            first.mesh_instances().as_ptr() as usize,
            first.names().as_ptr() as usize
        ],
        source.directory_backing
    );
    assert_ne!(
        first.primitives()[0].field_backings(),
        source.primitives()[0].fields_backing
    );
    assert_eq!(
        &first.primitives()[0].field_backings()[1..],
        &source.primitives()[0].fields_backing[1..],
    );
    assert_eq!(
        std::ptr::from_ref(&first.primitives()[0]) as usize,
        source.primitives()[0].owner_backing,
    );

    drop(source);

    let mut operation = fixtures::fixture_operation();
    edits[0].normals = Some(VectorValues::F64(&[[1.0, 0.0, 0.0]; 3]));
    let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
    let plan = GeometrySelectionPlan::try_new(
        &first,
        &EMPTY_DEFORMATION,
        edits[0].target.generation(),
        SceneGeometryPlanScratch::for_test(&mut rows),
        &mut Control::default(),
    )
    .unwrap();
    let first_facts = fixtures::geometry_facts(&first);
    let (second, _) = retain(plan, operation);
    let second = fixtures::apply_geometry_changes(first, second);
    let first = first_facts;
    assert_eq!(
        [
            second.logical_meshes().as_ptr() as usize,
            second.mesh_instances().as_ptr() as usize,
            second.names().as_ptr() as usize
        ],
        first.directory_backing
    );
    assert_ne!(
        second.primitives()[0].field_backings(),
        first.primitives()[0].fields_backing
    );
    assert_eq!(
        &second.primitives()[0].field_backings()[1..],
        &first.primitives()[0].fields_backing[1..],
    );
    assert_eq!(
        std::ptr::from_ref(&second.primitives()[0]) as usize,
        first.primitives()[0].owner_backing,
    );

    drop(first);

    // Retired field backings and the replaced Normal payload are released; directory/Position stay.

    let Payload::DenseF64(position) = second.primitives()[0]
        .attributes()
        .get(0)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(position[1].to_bits(), (-0.0_f64).to_bits());
    let Payload::DenseF64(normals) = second.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
    else {
        panic!()
    };
    assert_eq!(&normals[..], &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let (custom, names) = second.primitives()[0].attribute(2).unwrap();
    let Semantic::Custom(name) = custom.semantic else {
        panic!("custom declaration changed");
    };
    assert_eq!(name.get(names), Some("keep:name"));
    let Payload::DenseU32(values) = custom.payload.as_ref() else {
        panic!("custom payload changed");
    };
    assert_eq!(values, &[7, 11, 13]);
    drop(second);
}

#[test]
fn selected_tangent_changes_release_or_borrow_the_primary_text_as_one_block() {
    for (replace, remove) in [(false, true), (true, false), (false, false)] {
        let mut fixtures = GeometryFixtures::new();
        let mut data = source_data(&mut fixtures, 1, TopologyKind::TriangleList);
        let mut attributes = source_attributes(&mut fixtures, TopologyKind::TriangleList);
        attributes.push(StoredAttribute {
            source_origin: None,
            semantic: Semantic::Normal,
            tangent_conventions: None,
            domain: AttributeDomain::Corner,
            lanes: 3,
            element_count: 3,
            payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(
                &[0.0, 0.0, 1.0].repeat(3),
            ))),
        });
        let basis = b"vendor:basis";
        let encoding = b"vendor:encoding";
        let custom = b"keep:name";
        let names = [basis.as_slice(), encoding.as_slice(), custom.as_slice()].concat();
        let version = std::num::NonZeroU32::new(1).unwrap();
        attributes.push(StoredAttribute {
            source_origin: None,
            semantic: Semantic::Tangent,
            tangent_conventions: Some(StoredTangentConventions {
                basis: StoredTangentBasis::Namespaced {
                    name: TextRange(TableRange::new(0, basis.len())),
                    version,
                },
                encoding: StoredTangentEncoding::Namespaced {
                    name: TextRange(TableRange::new(basis.len(), encoding.len())),
                    version,
                },
            }),
            domain: AttributeDomain::Corner,
            lanes: 4,
            element_count: 3,
            payload: fixtures.field(Payload::DenseF64(FiniteScalarPool::fixture(
                &[1.0, 0.0, 0.0, 1.0].repeat(3),
            ))),
        });
        attributes.push(StoredAttribute {
            source_origin: None,
            semantic: Semantic::Custom(TextRange(TableRange::new(
                basis.len() + encoding.len(),
                custom.len(),
            ))),
            tangent_conventions: None,
            domain: AttributeDomain::Vertex,
            lanes: 1,
            element_count: 3,
            payload: fixtures.field(Payload::DenseU32(vec![7, 11, 13])),
        });
        attributes.push(texcoords(&mut fixtures, 3));
        data.primitives[0] =
            fixtures.primitive(data.primitives[0].view(), None, None, attributes, names);
        let mut source = fixtures.finish(data);
        let mut operation = fixtures::fixture_operation();
        let mut edits = requests(1);
        edits[0].remove_tangents = remove;
        edits[0].tangents = replace.then_some(VectorValues::F64(&[[0.0, 1.0, 0.0, 1.0]; 3]));
        let preserves_names = !replace && !remove;
        if preserves_names {
            edits[0].origins = Some(SceneTriangleOrigins {
                triangles: &[[0, 1, 2]],
                face_offsets: &[0, 1],
            });
        }
        let mut rows: Vec<_> = geometry_fixture_rows(&mut operation, edits.iter().copied());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &EMPTY_DEFORMATION,
            edits[0].target.generation(),
            SceneGeometryPlanScratch::for_test(&mut rows),
            &mut Control::default(),
        )
        .unwrap();
        let custom_local = if remove { 2 } else { 3 };
        assert_eq!(plan.output_attribute(0, 2), (!remove).then_some(2));
        assert_eq!(plan.output_attribute(0, 3), Some(custom_local));
        let facts = fixtures::geometry_facts(&source);
        let (mut changes, _) = retain(plan, operation);
        facts.assert_reversible(&mut source.data, &mut changes);
        let output = fixtures::apply_geometry_changes(source.data, changes);
        let primitive = &output.primitives()[0];
        assert_eq!(
            std::ptr::from_ref(primitive) as usize,
            facts.primitives()[0].owner_backing,
        );
        assert_eq!(
            primitive
                .secondary()
                .map(|owner| std::ptr::from_ref(owner.as_ref()) as usize),
            facts.primitives()[0].secondary_backing,
        );
        if preserves_names {
            let (tangent, names) = primitive.attribute(2).unwrap();
            let Some(StoredTangentConventions {
                basis:
                    StoredTangentBasis::Namespaced {
                        name: basis_name, ..
                    },
                encoding:
                    StoredTangentEncoding::Namespaced {
                        name: encoding_name,
                        ..
                    },
            }) = tangent.tangent_conventions
            else {
                panic!("retained tangent conventions")
            };
            assert_eq!(basis_name.get(names), Some("vendor:basis"));
            assert_eq!(encoding_name.get(names), Some("vendor:encoding"));
            assert_eq!(
                names.as_ptr() as usize,
                facts.primitives()[0].fields_backing[1]
            );
        } else {
            assert!(primitive.primary().names().is_empty());
            assert!(primitive.primary().names_owner().is_none());
        }
        assert_eq!(
            &primitive.field_backings()[2..],
            &facts.primitives()[0].fields_backing[2..],
        );
        let (attribute, names) = primitive.attribute(custom_local as usize).unwrap();
        assert_eq!(names, custom);
        assert_eq!(
            names.as_ptr() as usize,
            facts.primitives()[0].fields_backing[3]
        );
        let Semantic::Custom(name) = attribute.semantic else {
            panic!("surviving custom semantic changed");
        };
        assert_eq!(name.0.start(), 0);
        assert_eq!(name.get(names), Some("keep:name"));
        assert!(std::ptr::eq(
            attribute.payload.as_ref(),
            facts.primitives()[0].attributes()[3].payload.as_ref(),
        ));
        check_relations(&output);
        drop(facts);
        let Payload::DenseU32(values) = attribute.payload.as_ref() else {
            panic!("surviving custom payload changed");
        };
        assert_eq!(values, &[7, 11, 13]);
        assert_eq!(name.get(names), Some("keep:name"));
    }
}
