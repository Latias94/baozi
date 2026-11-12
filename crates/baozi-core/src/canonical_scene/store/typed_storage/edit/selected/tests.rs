use super::*;
use crate::canonical_scene::store::typed_storage::StoredAttributeSemantic;
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::geometry::relations::geometry_relation_work;
use crate::canonical_scene::store::typed_storage::tests::{relation_appearance, relation_nodes};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::identity::{LogicalMeshId, SceneGenerationId};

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
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action)
    }
}
impl TypedStorageValidationControl for Control {
    type Error = u64;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action).map(Some)
    }
}
fn source(count: usize, topology: TopologyKind) -> GeometryStorage {
    let mut geometry = GeometryStorage {
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, count),
            name: None,
        }],
        primitives: Vec::new().into(),
        attributes: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
        f32_values: FiniteScalarPool::fixture(&[]),
        f64_values: FiniteScalarPool::fixture(&[]),
        u32_values: Vec::new().into(),
        i32_values: Vec::new(),
    };
    let corners = if topology == TopologyKind::TriangleList {
        3
    } else {
        4
    };
    let mut f64_values = Vec::new();
    for _ in 0..count {
        let start = f64_values.len();
        f64_values.extend_from_slice(
            &[0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0][..corners * 3],
        );
        geometry.attributes.push(StoredAttribute {
            semantic: StoredAttributeSemantic::Position,
            tangent_conventions: None,
            domain: AttributeDomain::Vertex,
            lanes: 3,
            element_count: corners as u32,
            payload: Payload::DenseF64(TableRange::new(start, corners * 3)),
        });
        geometry.primitives.push(
            crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
                topology,
                vertex_count: corners as u32,
                corner_count: corners as u32,
                face_count: if topology == TopologyKind::TriangleList {
                    1
                } else {
                    2
                },
                polygon_boundaries: None,
                indices: None,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(geometry.attributes.len() - 1, 1),
            }
            .into(),
        );
    }
    geometry.f64_values = FiniteScalarPool::fixture(&f64_values);
    geometry
}
fn requests<'a>(count: usize) -> Vec<SceneGeometryReplacement<'a>> {
    let generation = SceneGenerationId::allocate().unwrap();
    (0..count)
        .map(|i| {
            SceneGeometryReplacement::new(PrimitiveId::new(
                LogicalMeshId::new(generation, 0),
                i as u32,
            ))
        })
        .collect()
}

#[test]
fn planning_admits_span_sizes_without_consuming_future_scalar_writes() {
    const CORNERS: usize = 3 * 1024;
    let mut source = source(1, TopologyKind::TriangleList);
    source.u32_values = [0, 1, 2].repeat(CORNERS / 3).into();
    source.primitives[0].indices = Some(TableRange::new(0, CORNERS));
    source.primitives[0].corner_count = CORNERS as u32;
    source.primitives[0].face_count = (CORNERS / 3) as u32;
    let normals = vec![[0.0_f64, -0.0, 1.0]; CORNERS];
    let mut edits = requests(1);
    edits[0].normals = Some(VectorValues::F64(&normals));
    let mut mappings = Vec::with_capacity(1);
    // Planning admits descriptors and lengths; generated vectors qualify at actual writes.
    let mut planning = Control {
        completed: 0,
        stop: Some(32),
    };
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::for_test(&mut mappings),
        &mut planning,
    )
    .expect("planning must not spend the later scalar-write allowance");
    assert_eq!(
        plan.capacities().map(|p| p.desired_capacity()),
        [1, 1, 2, 0, 0, 0, 9 + CORNERS * 3, CORNERS, 0]
    );
    let mut build = Control::default();
    let output = plan.materialize(&mut build).unwrap().0;
    // Inherited indices use at most 32 values; generated fields use at most eight vectors.
    assert_eq!(
        build.completed,
        (CORNERS.div_ceil(32) + CORNERS.div_ceil(GENERATED_VECTORS_PER_ACTION)) as u64 + 13
    );
    assert_eq!(build.completed, plan.work());
    assert!(planning.completed < build.completed);
    assert_eq!(output.u32_values.as_slice(), source.u32_values.as_slice());
    assert_eq!(
        output.f64_values[9..]
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        normals
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );
}

#[test]
fn selected_reconstruction_is_once_linear_and_bit_preserving_at_32_128_512() {
    let mut previous = None;
    for count in [32, 128, 512] {
        let source = source(count, TopologyKind::TriangleList);
        let mut edits = requests(count);
        for edit in &mut edits {
            edit.normals = Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3]));
        }
        let mut mappings = Vec::with_capacity(edits.len());
        let scratch = SceneGeometryPlanScratch::for_test(&mut mappings);
        let mut plan = None;
        let allocation = allocation_counter::measure(|| {
            plan = Some(
                GeometrySelectionPlan::try_new(&source, &edits, scratch, &mut Control::default())
                    .unwrap(),
            );
        });
        assert_eq!(allocation.count_total, 0);
        let plan = plan.unwrap();
        let mut build = Control::default();
        let output = plan.materialize(&mut build).unwrap().0;
        assert_eq!(build.completed, plan.work());
        let mut validation = Control::default();
        assert_eq!(
            output.validate_relations(&mut validation, &relation_nodes(1), &relation_appearance(0)),
            Ok(Ok(true))
        );
        assert_eq!(
            validation.completed,
            geometry_relation_work(&output).unwrap()
        );
        if let Some(work) = previous {
            assert!(plan.work() <= work * 4);
            assert!(plan.work() >= work * 4 - 16);
        }
        previous = Some(plan.work());
        for i in 0..count {
            let Payload::DenseF64(range) = output.attributes[2 * i].payload else {
                panic!()
            };
            assert_eq!(
                range
                    .get(&output.f64_values)
                    .unwrap()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>(),
                [0.0_f64, -0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f64::to_bits)
            );
            let Payload::DenseF64(range) = output.attributes[2 * i + 1].payload else {
                panic!("generated normals retain F64 width")
            };
            assert_eq!(
                range.get(&output.f64_values),
                Some(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0][..])
            );
        }
    }
}

#[test]
fn lowering_checks_exact_strip_parity_and_fan_origin_rotation() {
    for (topology, expected) in [
        (TopologyKind::TriangleStrip, [[0, 1, 2], [1, 3, 2]]),
        (TopologyKind::TriangleFan, [[1, 2, 0], [2, 3, 0]]),
    ] {
        let source = source(1, topology);
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &expected,
            face_offsets: &[0, 1, 2],
        });
        let mut mappings = Vec::with_capacity(edits.len());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let output = plan.materialize(&mut Control::default()).unwrap().0;
        assert!(source.primitives.topologies().contains(topology));
        assert!(
            output
                .primitives
                .topologies()
                .contains(TopologyKind::TriangleList)
        );
        assert!(!output.primitives.topologies().contains(topology));
        assert_eq!(
            output.primitives[0]
                .indices
                .unwrap()
                .get(&output.u32_values),
            Some(expected.as_flattened())
        );
        assert_eq!(
            output.validate_relations(
                &mut Control::default(),
                &relation_nodes(1),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let rotated = expected.map(|[a, b, c]| [b, c, a]);
        let mut invalid = requests(1);
        invalid[0].origins = Some(SceneTriangleOrigins {
            triangles: &rotated,
            face_offsets: &[0, 1, 2],
        });
        let mut invalid_mappings = Vec::with_capacity(invalid.len());
        assert!(
            GeometrySelectionPlan::try_new(
                &source,
                &invalid,
                SceneGeometryPlanScratch::for_test(&mut invalid_mappings),
                &mut Control::default()
            )
            .is_err()
        );
    }
}

#[test]
fn indexed_lowering_uses_source_vertex_indices_and_rejects_an_invalid_writer_value() {
    for bad in [None, Some(4), Some(u32::MAX)] {
        let mut source = source(1, TopologyKind::TriangleStrip);
        source.u32_values = vec![3, 0, 2, bad.unwrap_or(1)].into();
        source.primitives[0].indices = Some(TableRange::new(0, 4));
        let mut edits = requests(1);
        edits[0].origins = Some(SceneTriangleOrigins {
            triangles: &[[0, 1, 2], [1, 3, 2]],
            face_offsets: &[0, 1, 2],
        });
        let mut mappings = Vec::with_capacity(1);
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let output = plan.materialize(&mut Control::default());
        if bad.is_some() {
            // The fixture bypasses construction; remapped indices still check their vertex domain.
            assert!(matches!(output, Err(TypedStorageBuildError::Invariant)));
        } else {
            let output = output.unwrap().0;
            assert_eq!(
                output.primitives[0]
                    .indices
                    .unwrap()
                    .get(&output.u32_values),
                Some(&[3, 0, 2, 0, 1, 2][..])
            );

            assert_eq!(
                output.validate_relations(
                    &mut Control::default(),
                    &relation_nodes(1),
                    &relation_appearance(0)
                ),
                Ok(Ok(true))
            );
        }
        assert_eq!(source.u32_values.as_slice(), &[3, 0, 2, bad.unwrap_or(1)]);
    }
}

#[test]
fn every_materialization_action_is_cancellable_and_source_remains_unchanged() {
    let source = source(3, TopologyKind::TriangleList);
    let original: Vec<_> = source.f64_values.iter().map(|v| v.to_bits()).collect();
    let mut edits = requests(3);
    for edit in &mut edits {
        edit.normals = Some(VectorValues::F64(&[[0.0, 0.0, 1.0]; 3]));
    }
    let mut mappings = Vec::with_capacity(edits.len());
    let plan = GeometrySelectionPlan::try_new(
        &source,
        &edits,
        SceneGeometryPlanScratch::for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    for stop in 0..plan.work() {
        assert!(
            matches!(plan.materialize(&mut Control { completed: 0, stop: Some(stop) }), Err(TypedStorageBuildError::Control(actual)) if actual == stop)
        );
    }
    assert_eq!(
        source
            .f64_values
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        original
    );
    assert_eq!(source.attributes.len(), 3);
}

#[test]
fn generated_field_batches_check_invalid_rows_across_the_short_tail() {
    let mut source = source(1, TopologyKind::TriangleList);
    source.u32_values = [0, 1, 2].repeat(3).into();
    source.primitives[0].indices = Some(TableRange::new(0, 9));
    source.primitives[0].corner_count = 9;
    source.primitives[0].face_count = 3;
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
            let mut edits = requests(1);
            edits[0].normals = Some(VectorValues::F64(&normals));
            edits[0].tangents = Some(VectorValues::F64(&tangents));
            let mut mappings = Vec::with_capacity(1);
            let plan = GeometrySelectionPlan::try_new(
                &source,
                &edits,
                SceneGeometryPlanScratch::for_test(&mut mappings),
                &mut Control::default(),
            )
            .unwrap();
            let mut build = Control::default();
            let result = plan.materialize(&mut build);
            if invalid.is_some() {
                assert!(matches!(result, Err(TypedStorageBuildError::Invariant)));
            } else {
                let output = result.unwrap().0;
                assert_eq!(build.completed, plan.work());
                assert_eq!(output.u32_values.as_slice(), &[0, 1, 2, 0, 1, 2, 0, 1, 2]);
                let Payload::DenseF64(range) = output.attributes[2].payload else {
                    panic!("the generated tangent keeps its F64 width")
                };
                assert_eq!(
                    range
                        .get(&output.f64_values)
                        .unwrap()
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>(),
                    tangents
                        .as_flattened()
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
}

#[test]
fn generated_vector_writes_keep_only_complete_valid_batches_and_preserve_control_errors() {
    for f64_width in [false, true] {
        for invalid in [0, 7, 8] {
            for stop in [None, Some((invalid / GENERATED_VECTORS_PER_ACTION) as u64)] {
                let mut values = [[0.0_f64, -0.0, 1.0]; 9];
                values[invalid][2] = 0.5;
                let f32_values = values.map(|value| value.map(|value| value as f32));
                let mut capacities = [CapacityPlan::for_type::<u8>(0, 0, 0).unwrap(); 9];
                capacities[5] = CapacityPlan::for_type::<f32>(0, 0, 27).unwrap();
                capacities[6] = CapacityPlan::for_type::<f64>(0, 0, 27).unwrap();
                let mut output = source(0, TopologyKind::TriangleList);
                output.f32_values = FiniteScalarPool::allocate::<u64>(capacities[5]).unwrap();
                output.f64_values = FiniteScalarPool::allocate::<u64>(capacities[6]).unwrap();
                let mut control = Control { completed: 0, stop };
                let result = {
                    let mut writer =
                        Writer::new(Mode::Build(&mut output, &capacities), &mut control);
                    let mut result = Ok(());
                    for (batch, f32_batch) in values
                        .chunks(GENERATED_VECTORS_PER_ACTION)
                        .zip(f32_values.chunks(GENERATED_VECTORS_PER_ACTION))
                    {
                        result = if f64_width {
                            writer.f64_tuple(batch)
                        } else {
                            writer.f32_tuple(f32_batch)
                        };
                        if result.is_err() {
                            break;
                        }
                    }
                    result
                };
                if let Some(stop) = stop {
                    assert!(
                        matches!(result, Err(TypedStorageBuildError::Control(at)) if at == stop)
                    );
                    assert_eq!(control.completed, stop);
                } else {
                    assert!(matches!(result, Err(TypedStorageBuildError::Invariant)));
                    assert_eq!(
                        control.completed,
                        (invalid / GENERATED_VECTORS_PER_ACTION + 1) as u64
                    );
                }
                let retained =
                    invalid / GENERATED_VECTORS_PER_ACTION * GENERATED_VECTORS_PER_ACTION * 3;
                assert_eq!(
                    output.f64_values.len(),
                    if f64_width { retained } else { 0 }
                );
                assert_eq!(
                    output.f32_values.len(),
                    if f64_width { 0 } else { retained }
                );
                assert!(output.attributes.is_empty());
            }
        }
    }
}

#[test]
fn selected_sparse_writes_reject_invalid_selectors_before_they_reach_the_pool() {
    for (values, expected) in [
        (&[0, 0][..], &[0][..]),
        (&[2, 1][..], &[2][..]),
        (&[1, 3][..], &[1][..]),
    ] {
        for stop in [None, Some(1)] {
            let mut capacities = [CapacityPlan::for_type::<u8>(0, 0, 0).unwrap(); 9];
            capacities[7] = CapacityPlan::for_type::<u32>(0, 0, values.len()).unwrap();
            let mut output = source(0, TopologyKind::TriangleList);
            output.u32_values = GeometryU32Pool::allocate::<u64>(capacities[7]).unwrap();
            let mut control = Control { completed: 0, stop };
            let result = {
                let mut writer = Writer::new(Mode::Build(&mut output, &capacities), &mut control);
                let mut previous = None;
                values
                    .iter()
                    .try_for_each(|&value| writer.sparse_index(value, 3, &mut previous))
            };
            if stop.is_some() {
                assert!(matches!(result, Err(TypedStorageBuildError::Control(1))));
                assert_eq!(control.completed, 1);
            } else {
                assert!(matches!(result, Err(TypedStorageBuildError::Invariant)));
                assert_eq!(control.completed, 2);
            }
            assert_eq!(output.u32_values.as_slice(), expected);
        }
    }
}

#[test]
fn selected_polygon_boundary_writes_never_return_a_range_for_a_rejected_prefix() {
    for (values, corners, faces, expected) in [
        (&[3, 2, 4][..], 9, 3, &[3][..]),
        (&[u32::MAX, 3][..], u32::MAX, 2, &[u32::MAX][..]),
        (&[3, 3][..], 5, 2, &[3, 3][..]),
        (&[3, 3][..], 6, 3, &[3, 3][..]),
    ] {
        let mut geometry = source(1, TopologyKind::Polygons);
        geometry.u32_values = values.to_vec().into();
        geometry.primitives[0].corner_count = corners;
        geometry.primitives[0].face_count = faces;
        geometry.primitives[0].polygon_boundaries = Some(TableRange::new(0, values.len()));
        for stop in [None, Some(1)] {
            let mut capacities = [CapacityPlan::for_type::<u8>(0, 0, 0).unwrap(); 9];
            capacities[7] = CapacityPlan::for_type::<u32>(0, 0, values.len()).unwrap();
            let mut output = source(0, TopologyKind::TriangleList);
            output.u32_values = GeometryU32Pool::allocate::<u64>(capacities[7]).unwrap();
            let mut control = Control { completed: 0, stop };
            let result = {
                let mut writer = Writer::new(Mode::Build(&mut output, &capacities), &mut control);
                writer.boundaries(&geometry, &geometry.primitives[0])
            };
            if stop.is_some() {
                assert!(matches!(result, Err(TypedStorageBuildError::Control(1))));
                assert_eq!(output.u32_values.as_slice(), &values[..1]);
                assert_eq!(control.completed, 1);
            } else {
                assert!(matches!(result, Err(TypedStorageBuildError::Invariant)));
                assert_eq!(output.u32_values.as_slice(), expected);
                assert_eq!(control.completed, 2);
            }
            assert_eq!(geometry.u32_values.as_slice(), values);
        }
    }
}

#[test]
fn tangent_dependency_mapping_uses_the_selected_authored_normal_domain() {
    let mut source = source(1, TopologyKind::TriangleList);
    let mut f64_values = source.f64_values.to_vec();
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
        let start = f64_values.len();
        f64_values.extend_from_slice(&[0.0, 0.0, 1.0].repeat(count));
        source.attributes.push(StoredAttribute {
            semantic: Semantic::Normal,
            tangent_conventions: None,
            domain,
            lanes: 3,
            element_count: count as u32,
            payload: Payload::DenseF64(TableRange::new(start, count * 3)),
        });
    }
    let start = f64_values.len();
    f64_values.extend_from_slice(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    source.f64_values = FiniteScalarPool::fixture(&f64_values);
    source.attributes.push(StoredAttribute {
        semantic: Semantic::Texcoord(0),
        tangent_conventions: None,
        domain: AttributeDomain::Vertex,
        lanes: 2,
        element_count: 3,
        payload: Payload::DenseF64(TableRange::new(start, 6)),
    });
    source.primitives[0].attributes = TableRange::new(0, 5);
    for (domain, normal) in [
        (AttributeDomain::Vertex, 1),
        (AttributeDomain::Corner, 2),
        (AttributeDomain::Face, 3),
    ] {
        let mut edits = requests(1);
        edits[0].normal_domain = domain;
        edits[0].tangents = Some(VectorValues::F64(&[[1.0, 0.0, 0.0, 1.0]; 3]));
        let mut mappings = Vec::with_capacity(edits.len());
        let plan = GeometrySelectionPlan::try_new(
            &source,
            &edits,
            SceneGeometryPlanScratch::for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        assert_eq!(plan.mapping(0).normal, Some(normal));
        assert_eq!(plan.output_attribute(normal), Some(normal));
        let output = plan.materialize(&mut Control::default()).unwrap().0;
        assert_eq!(
            output.validate_relations(
                &mut Control::default(),
                &relation_nodes(1),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        assert_eq!(plan.mapping(0).output_tangent, Some(4));
        let Payload::DenseF64(range) = output.attributes[4].payload else {
            panic!("generated tangents retain F64 width")
        };
        assert_eq!(
            range.get(&output.f64_values),
            Some(&[1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0][..])
        );
    }
}
