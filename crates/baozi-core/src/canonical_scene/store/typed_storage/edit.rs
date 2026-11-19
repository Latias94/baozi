use baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError;
use baozi_operation::{CapacityPlan, CapacityPlanError};

#[cfg(test)]
use crate::attribute::AttributeDomain;
#[cfg(test)]
use crate::geometry::TopologyKind;

use super::build::{TypedStorageBuildControl, TypedStorageBuildError};
use super::indices::GeometryIndexOutOfRange;
use super::{GeometryStorage, StoredAttribute, StoredAttributePayload, StoredPrimitive};

#[cfg(test)]
#[path = "edit/normals/tests.rs"]
mod normals_tests;
pub(in crate::canonical_scene::store) mod selected;
pub(in crate::canonical_scene::store) mod space;
pub(in crate::canonical_scene::store) mod space_animation;
pub(in crate::canonical_scene::store) mod space_appearance;
pub(in crate::canonical_scene::store) mod space_deformation;
pub(in crate::canonical_scene::store) mod space_geometry;
pub(in crate::canonical_scene::store) mod space_nodes;
pub(in crate::canonical_scene::store) mod space_spatial;
#[cfg(test)]
#[path = "edit/tangents_tests.rs"]
mod tangents_tests;

type EditResult<T, E> = Result<T, TypedStorageBuildError<E>>;

mod generated;
pub use generated::SceneGeneratedVectorBuffer;

pub(in crate::canonical_scene::store) type GeometryEditBuildError<D> =
    StoreOutputStorageBuildError<GeometryIndexOutOfRange, D>;

/// Readonly vectors at their selected output width.
#[derive(Debug, Clone, Copy)]
pub enum VectorValues<'a, const N: usize> {
    F32(&'a [[f32; N]]),
    F64(&'a [[f64; N]]),
}

impl<const N: usize> VectorValues<'_, N> {
    pub const fn len(self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
        }
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    pub const fn is_f64(self) -> bool {
        matches!(self, Self::F64(_))
    }

    const fn unit_length_tolerance(self) -> f64 {
        if self.is_f64() {
            8.0 * f64::EPSILON
        } else {
            4.0 * f32::EPSILON as f64
        }
    }
}

fn capacity<T, E>(count: usize) -> EditResult<CapacityPlan, E> {
    CapacityPlan::for_type::<T>(0, 0, count).map_err(TypedStorageBuildError::Capacity)
}

fn allocate<T, E>(plan: CapacityPlan) -> EditResult<Vec<T>, E> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| TypedStorageBuildError::AllocationFailed)?;
    plan.finish(0, values.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok(values)
}

fn overflow<E>() -> TypedStorageBuildError<E> {
    TypedStorageBuildError::Capacity(CapacityPlanError::CapacityOverflow)
}

#[cfg(test)]
mod tests {
    use super::super::TableRange;
    use super::selected::tests::EMPTY_DEFORMATION;
    use super::selected::{
        GeometrySelectionPlan, GeometrySelectionPlanError, SceneGeometryPlanScratch,
        SceneTriangleOrigins,
    };
    use super::*;
    use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
    use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
        GeometryFixtureData, GeometryFixtures,
        GeometryReplacementFixture as SceneGeometryReplacement, finish_geometry_edit,
        fixture_operation, geometry_facts, geometry_fixture_rows,
    };
    use crate::canonical_scene::store::typed_storage::tests::{
        relation_appearance, relation_nodes,
    };
    use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
    use crate::canonical_scene::store::typed_storage::{
        StoredAttributeSemantic, StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance,
        StoredNodeIndex, StoredPrimitiveView, StoredTangentBasis, StoredTangentConventions,
        StoredTangentEncoding, TextRange,
    };
    use crate::identity::{LogicalMeshId, PrimitiveId, SceneGenerationId};

    const TRIANGLES: [[u32; 3]; 3] = [[0, 1, 2], [0, 2, 3], [4, 5, 6]];
    const FACE_OFFSETS: [u32; 3] = [0, 2, 3];
    const CORNER_ORIGINS: [usize; 9] = [0, 1, 2, 0, 2, 3, 4, 5, 6];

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
            0,
        )
    }

    fn origins() -> SceneTriangleOrigins<'static> {
        SceneTriangleOrigins {
            triangles: &TRIANGLES,
            face_offsets: &FACE_OFFSETS,
        }
    }

    fn name(names: &mut Vec<u8>, text: &str) -> TextRange {
        let first = names.len();
        names.extend_from_slice(text.as_bytes());
        TextRange(TableRange::new(first, text.len()))
    }

    /// Two source faces and an unrelated implicit triangle, with independent field owners.
    fn geometry(fixtures: &mut GeometryFixtures) -> GeometryFixtureData {
        geometry_with(fixtures, |_, _| {})
    }

    fn geometry_with(
        fixtures: &mut GeometryFixtures,
        configure: impl FnOnce(&mut GeometryFixtures, &mut Vec<StoredAttribute>),
    ) -> GeometryFixtureData {
        let mut names = Vec::new();
        let corner_f64 = name(&mut names, "edit:corner_f64");
        let corner_sparse = name(&mut names, "edit:corner_sparse");
        let face_dense = name(&mut names, "edit:face_dense");
        let mut directory_names = Vec::new();
        let mesh_name = name(&mut directory_names, "original mesh");
        let corner_normals: Vec<_> = (0..7)
            .flat_map(|corner| [corner as f32, -(corner as f32), 1.0])
            .collect();
        let mut attributes = vec![
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Position,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 5,
                payload: fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&[
                        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0,
                    ]),
                )),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Normal,
                domain: AttributeDomain::Corner,
                lanes: 3,
                element_count: 7,
                payload: fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&corner_normals),
                )),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::SmoothingGroup,
                domain: AttributeDomain::Face,
                lanes: 1,
                element_count: 2,
                payload: fixtures.field(StoredAttributePayload::SparseU32 {
                    indices: vec![1],
                    values: vec![7],
                    default: vec![0],
                }),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Custom(corner_f64),
                domain: AttributeDomain::Corner,
                lanes: 2,
                element_count: 7,
                payload: fixtures.field(StoredAttributePayload::DenseF64(
                    FiniteScalarPool::fixture(&[
                        1.0e200, -0.0, 2.0e200, 0.0, 3.0e200, -0.0, 4.0e200, 0.0, 5.0e200, -0.0,
                        6.0e200, 0.0, 7.0e200, -0.0,
                    ]),
                )),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Custom(corner_sparse),
                domain: AttributeDomain::Corner,
                lanes: 1,
                element_count: 7,
                payload: fixtures.field(StoredAttributePayload::SparseI32 {
                    indices: vec![0, 3, 6],
                    values: vec![0, -30, 60],
                    default: vec![0],
                }),
            },
            StoredAttribute {
                source_origin: None,
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Custom(face_dense),
                domain: AttributeDomain::Face,
                lanes: 1,
                element_count: 2,
                payload: fixtures.field(StoredAttributePayload::DenseU32(vec![41, 42])),
            },
        ];
        let right_attributes = vec![StoredAttribute {
            source_origin: None,
            tangent_conventions: None,
            semantic: StoredAttributeSemantic::Position,
            domain: AttributeDomain::Vertex,
            lanes: 3,
            element_count: 3,
            payload: fixtures.field(StoredAttributePayload::DenseF32(FiniteScalarPool::fixture(
                &[2.0, 0.0, 0.0, 3.0, 0.0, 0.0, 2.0, 1.0, 0.0],
            ))),
        }];
        configure(fixtures, &mut attributes);
        GeometryFixtureData {
            logical_meshes: vec![StoredLogicalMesh {
                primitives: TableRange::new(0, 2),
                name: Some(mesh_name),
            }],
            primitives: vec![
                fixtures.primitive(
                    StoredPrimitiveView {
                        topology: TopologyKind::Polygons,
                        vertex_count: 5,
                        corner_count: 7,
                        face_count: 2,
                        material: crate::MaterialAssignment::Authored(0),
                    },
                    Some(&[0, 1, 2, 3, 0, 3, 4]),
                    Some(&[4, 3]),
                    attributes,
                    names,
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
                    Vec::new(),
                ),
            ],
            mesh_instances: vec![StoredMeshInstance {
                owner_node: StoredNodeIndex(1),
                logical_mesh: StoredLogicalMeshIndex(0),
            }],
            names: directory_names,
        }
    }

    #[test]
    fn rewrite_preserves_vertex_identity_f64_bits_and_explicit_sparse_defaults() {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures);
        let source = fixtures.finish(data);
        assert_eq!(
            source.validate_relations(
                &mut Control::default(),
                &relation_nodes(2),
                &relation_appearance(1)
            ),
            Ok(Ok(true))
        );
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        edit.origins = Some(origins());
        let generation = edit.target.generation();
        let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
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
        let source_facts = geometry_facts(&source);
        drop(rows);
        let output = finish_geometry_edit(operation, source.data, output);
        let source = source_facts;
        let output = &output;
        let mut validation = Control::default();
        assert_eq!(
            output.validate_relations(&mut validation, &relation_nodes(2), &relation_appearance(1)),
            Ok(Ok(true))
        );
        assert_eq!(validation.completed, 3);
        assert_eq!(output.primitives()[0].topology, TopologyKind::TriangleList);
        assert_eq!(
            output.primitives()[0].material,
            source.primitives()[0].material
        );
        assert_eq!(output.primitives()[0].vertex_count, 5);
        assert_eq!(output.primitives()[0].face_count, 3);
        assert_eq!(output.primitives()[0].corner_count, 9);
        assert_eq!(
            output.primitives()[0].indices(),
            Some(&[0, 1, 2, 0, 2, 3, 0, 3, 4][..])
        );
        assert!(output.primitives()[0].polygon_face_sizes().is_none());
        assert!(output.primitives()[1].indices().is_none());
        assert!(output.primitives()[1].topology_payload().is_none());
        assert_eq!(output.names(), source.names());
        assert_eq!(output.logical_meshes()[0].primitives, TableRange::new(0, 2));
        assert_eq!(
            output.mesh_instances()[0].owner_node,
            source.mesh_instances()[0].owner_node
        );
        for primitive in [0, 1] {
            assert!(std::ptr::eq(
                output.primitives()[primitive].attributes()[0]
                    .payload
                    .as_ref(),
                source.primitives()[primitive].attributes()[0]
                    .payload
                    .as_ref()
            ));
        }
        let StoredAttributePayload::DenseF32(normals) = output.primitives()[0]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("authored corner normals must remain dense F32");
        };
        let StoredAttributePayload::DenseF32(source_normals) =
            source.primitives()[0].attributes()[1].payload.as_ref()
        else {
            unreachable!()
        };
        for (destination, &origin) in CORNER_ORIGINS.iter().enumerate() {
            assert_eq!(
                &normals[destination * 3..destination * 3 + 3],
                &source_normals[origin * 3..origin * 3 + 3]
            );
        }
        let StoredAttributePayload::DenseF64(values) = output.primitives()[0]
            .attributes()
            .get(3)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("custom F64 data retains its scalar kind")
        };
        let StoredAttributePayload::DenseF64(source_values) =
            source.primitives()[0].attributes()[3].payload.as_ref()
        else {
            unreachable!()
        };
        for (destination, &origin) in CORNER_ORIGINS.iter().enumerate() {
            for lane in 0..2 {
                assert_eq!(
                    values[destination * 2 + lane].to_bits(),
                    source_values[origin * 2 + lane].to_bits()
                );
            }
        }
        let StoredAttributePayload::SparseI32 {
            indices,
            values,
            default,
        } = output.primitives()[0]
            .attributes()
            .get(4)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("sparse Corner data remains sparse")
        };
        assert_eq!(indices, &[0, 3, 5, 8]);
        assert_eq!(values, &[0, 0, -30, 60]);
        assert_eq!(default, &[0]);
        let StoredAttributePayload::SparseU32 {
            indices,
            values,
            default,
        } = output.primitives()[0]
            .attributes()
            .get(2)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("sparse Face data remains sparse")
        };
        assert_eq!(indices, &[2]);
        assert_eq!(values, &[7]);
        assert_eq!(default, &[0]);
        let StoredAttributePayload::DenseU32(values) = output.primitives()[0]
            .attributes()
            .get(5)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("Face data retains its encoding")
        };
        assert_eq!(values, &[41, 41, 42]);
        assert_eq!(source.primitives()[0].topology, TopologyKind::Polygons);
        assert_eq!(
            source.primitives()[0].indices(),
            Some(&[0, 1, 2, 3, 0, 3, 4][..])
        );
        drop(source);
        assert_eq!(
            output.primitives()[0].indices(),
            Some(&[0, 1, 2, 0, 2, 3, 0, 3, 4][..])
        );
        let StoredAttributePayload::DenseF32(position) = output.primitives()[0]
            .attributes()
            .get(0)
            .unwrap()
            .payload
            .as_ref()
        else {
            unreachable!()
        };
        assert_eq!(position.len(), 15);
        assert_eq!(position[12], -1.0);
    }

    #[test]
    fn sparse_f64_projection_preserves_bits_explicit_defaults_and_vertex_sharing() {
        let tuples = [
            [-0.0, f64::from_bits(1)],
            [f64::from_bits(1.0_f64.to_bits() + 1), 1.0e250],
            [0.0, -f64::from_bits(1)],
        ];
        for (domain, row, count, source_indices, expected_indices, expected_tuples) in [
            (
                AttributeDomain::Corner,
                4,
                7,
                &[0, 3, 6][..],
                &[0, 3, 5, 8][..],
                &[0, 0, 1, 2][..],
            ),
            (
                AttributeDomain::Vertex,
                4,
                5,
                &[0, 3, 4][..],
                &[0, 3, 4][..],
                &[0, 1, 2][..],
            ),
            (
                AttributeDomain::Face,
                5,
                2,
                &[0, 1][..],
                &[0, 1, 2][..],
                &[0, 0, 1][..],
            ),
        ] {
            let mut fixtures = GeometryFixtures::new();
            let data = geometry_with(&mut fixtures, |fixtures, attributes| {
                attributes[row].domain = domain;
                attributes[row].lanes = 2;
                attributes[row].element_count = count;
                attributes[row].payload = fixtures.field(StoredAttributePayload::SparseF64 {
                    indices: source_indices.to_vec(),
                    values: FiniteScalarPool::fixture(
                        &tuples.as_flattened()[..source_indices.len() * 2],
                    ),
                    default: FiniteScalarPool::fixture(&tuples[0]),
                });
            });
            let source = fixtures.finish(data);
            assert_eq!(
                source.validate_relations(
                    &mut Control::default(),
                    &relation_nodes(2),
                    &relation_appearance(1)
                ),
                Ok(Ok(true))
            );
            let mut operation = fixture_operation();
            let mut edit = SceneGeometryReplacement::new(target());
            edit.origins = Some(origins());
            let generation = edit.target.generation();
            let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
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
            let source_facts = geometry_facts(&source);
            drop(rows);
            let output = finish_geometry_edit(operation, source.data, output);
            let source = source_facts;
            let output = &output;
            let mut validation = Control::default();
            assert_eq!(
                output.validate_relations(
                    &mut validation,
                    &relation_nodes(2),
                    &relation_appearance(1)
                ),
                Ok(Ok(true))
            );
            assert_eq!(validation.completed, 3);
            assert_eq!(
                output.primitives()[0].attributes()[row].semantic,
                source.primitives()[0].attributes()[row].semantic
            );
            assert_eq!(output.primitives()[0].attributes()[row].domain, domain);
            assert_eq!(output.primitives()[0].attributes()[row].lanes, 2);
            assert_eq!(
                std::ptr::eq(
                    output.primitives()[0].attributes()[row].payload.as_ref(),
                    source.primitives()[0].attributes()[row].payload.as_ref()
                ),
                domain == AttributeDomain::Vertex
            );
            let StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } = output.primitives()[0]
                .attributes()
                .get(row)
                .unwrap()
                .payload
                .as_ref()
            else {
                panic!("sparse F64 retains its encoding")
            };
            assert_eq!(indices, expected_indices);
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                expected_tuples
                    .iter()
                    .flat_map(|&index| tuples[index].map(f64::to_bits))
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                default.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                tuples[0].map(f64::to_bits)
            );
            let StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } = source.primitives()[0].attributes()[row].payload.as_ref()
            else {
                unreachable!()
            };
            assert_eq!(indices, source_indices);
            assert_eq!(
                values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                tuples.as_flattened()[..source_indices.len() * 2]
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                default.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                tuples[0].map(f64::to_bits)
            );
        }
    }

    #[test]
    fn origin_planning_allocates_nothing_and_rejects_cross_face_or_incomplete_relations() {
        let mut fixtures = GeometryFixtures::new();
        let data = geometry(&mut fixtures);
        let source = fixtures.finish(data);
        let mut edit = SceneGeometryReplacement::new(target());
        edit.origins = Some(origins());
        let generation = edit.target.generation();
        let mut operation = fixture_operation();
        let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
        let mut planned = false;
        let allocations = allocation_counter::measure(|| {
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
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
        for triangles in [
            [[0, 1, 4], [0, 2, 3], [4, 5, 6]],
            [[0, 1, 1], [0, 2, 3], [4, 5, 6]],
            [[0, 1, 2], [0, 2, 3], [4, 5, 7]],
        ] {
            let mut edit = SceneGeometryReplacement::new(target());
            edit.origins = Some(SceneTriangleOrigins {
                triangles: &triangles,
                face_offsets: &FACE_OFFSETS,
            });
            let generation = edit.target.generation();
            let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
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
        }
        for offsets in [[1, 2, 3], [0, 1, 3], [0, 3, 2], [0, 2, 4]] {
            let mut edit = SceneGeometryReplacement::new(target());
            edit.origins = Some(SceneTriangleOrigins {
                triangles: &TRIANGLES,
                face_offsets: &offsets,
            });
            let generation = edit.target.generation();
            let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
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
        }
    }

    #[test]
    fn triangulation_projects_tangent_fields_and_preserves_declaration_text() {
        let mut fixtures = GeometryFixtures::new();
        let basis = "test:polygon-basis";
        let encoding = "test:polygon-sign";
        let declarations = Some(StoredTangentConventions {
            basis: StoredTangentBasis::Namespaced {
                name: TextRange(TableRange::new(0, basis.len())),
                version: std::num::NonZeroU32::new(2).unwrap(),
            },
            encoding: StoredTangentEncoding::Namespaced {
                name: TextRange(TableRange::new(basis.len(), encoding.len())),
                version: std::num::NonZeroU32::new(3).unwrap(),
            },
        });
        let tangents = [
            [1.0_f32, -0.0, 0.0, -1.0],
            [0.0, 1.0, -0.0, 1.0],
            [-0.0, 0.0, 1.0, -1.0],
            [1.0, 0.0, 0.0, 1.0],
        ];
        let attributes = vec![
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Position,
                tangent_conventions: None,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 4,
                payload: fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(&[0.0; 12]),
                )),
            },
            StoredAttribute {
                source_origin: None,
                semantic: StoredAttributeSemantic::Tangent,
                tangent_conventions: declarations,
                domain: AttributeDomain::Corner,
                lanes: 4,
                element_count: 4,
                payload: fixtures.field(StoredAttributePayload::DenseF32(
                    FiniteScalarPool::fixture(tangents.as_flattened()),
                )),
            },
        ];
        let data = GeometryFixtureData {
            logical_meshes: vec![StoredLogicalMesh {
                primitives: TableRange::new(0, 1),
                name: None,
            }],
            primitives: vec![fixtures.primitive(
                StoredPrimitiveView {
                    topology: TopologyKind::Polygons,
                    vertex_count: 4,
                    corner_count: 4,
                    face_count: 1,
                    material: crate::MaterialAssignment::Unspecified,
                },
                Some(&[0, 1, 2, 3]),
                Some(&[4]),
                attributes,
                [basis.as_bytes(), encoding.as_bytes()].concat(),
            )],
            mesh_instances: vec![],
            names: Vec::new(),
        };
        let source = fixtures.finish(data);
        assert_eq!(
            source.validate_relations(
                &mut Control::default(),
                &relation_nodes(1),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let triangles = [[0, 1, 2], [0, 2, 3]];
        let offsets = [0, 2];
        let mut operation = fixture_operation();
        let mut edit = SceneGeometryReplacement::new(target());
        edit.origins = Some(SceneTriangleOrigins {
            triangles: &triangles,
            face_offsets: &offsets,
        });
        let generation = edit.target.generation();
        let mut rows = geometry_fixture_rows(&mut operation, std::iter::once(edit));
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
        let source_facts = geometry_facts(&source);
        drop(rows);
        let output = finish_geometry_edit(operation, source.data, output);
        let source = source_facts;
        let output = &output;
        assert_eq!(output.primitives()[0].attributes()[1].element_count, 6);
        assert_eq!(
            output.primitives()[0].attributes()[1].tangent_conventions,
            declarations
        );
        assert_eq!(output.names(), source.names());
        assert_eq!(
            output.primitives()[0].attribute(1).unwrap().1,
            source.primitives()[0].attribute(1).unwrap().1
        );
        assert_eq!(
            output.primitives()[0].field_backings()[1],
            source.primitives()[0].fields_backing[1]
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
            output.validate_relations(
                &mut Control::default(),
                &relation_nodes(1),
                &relation_appearance(0)
            ),
            Ok(Ok(true))
        );
        let StoredAttributePayload::DenseF32(values) = output.primitives()[0]
            .attributes()
            .get(1)
            .unwrap()
            .payload
            .as_ref()
        else {
            panic!("authored tangents retain F32 width")
        };
        assert_eq!(
            values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            [
                tangents[0],
                tangents[1],
                tangents[2],
                tangents[0],
                tangents[2],
                tangents[3]
            ]
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
        );
    }
}
