use super::build::{NodeStoragePlan, TypedStorageBuildControl, TypedStorageBuildError};
use super::finite::FiniteScalarPool;
use super::validation::TypedStorageValidationControl;
use super::*;

#[derive(Default)]
struct Control {
    completed: usize,
    reject_before: Option<usize>,
}

impl TypedStorageValidationControl for Control {
    type Error = ();

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, ()> {
        if self.reject_before == Some(self.completed) {
            return Err(());
        }
        let value = action();
        self.completed += 1;
        Ok(Some(value))
    }
}

impl TypedStorageBuildControl for &mut Control {
    type Error = ();

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, ()> {
        TypedStorageValidationControl::run_unit(*self, action)?.ok_or(())
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, ()> {
        TypedStorageBuildControl::run_unit(self, action)
    }
}

fn geometry() -> GeometryStorage {
    GeometryStorage {
        integer_attribute_scalar_count: 1,
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        }],
        primitives: vec![
            crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                polygon_boundaries: None,
                indices: Some(TableRange::new(3, 3)),
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 4),
            }
            .into(),
        ],
        attributes: vec![
            StoredAttribute {
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Position,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 3,
                payload: StoredAttributePayload::DenseF32(TableRange::new(0, 9)),
            },
            StoredAttribute {
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Normal,
                domain: AttributeDomain::Corner,
                lanes: 3,
                element_count: 3,
                payload: StoredAttributePayload::SparseF32 {
                    indices: TableRange::new(0, 2),
                    values: TableRange::new(9, 6),
                    default: TableRange::new(15, 3),
                },
            },
            StoredAttribute {
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::SmoothingGroup,
                domain: AttributeDomain::Face,
                lanes: 1,
                element_count: 1,
                payload: StoredAttributePayload::DenseU32(TableRange::new(2, 1)),
            },
            StoredAttribute {
                tangent_conventions: None,
                semantic: StoredAttributeSemantic::Custom(TextRange(TableRange::new(0, 8))),
                domain: AttributeDomain::Vertex,
                lanes: 1,
                element_count: 3,
                payload: StoredAttributePayload::DenseF64(TableRange::new(0, 3)),
            },
        ],
        mesh_instances: vec![StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        }],
        names: b"ply:mass".to_vec(),
        f32_values: FiniteScalarPool::fixture(&[
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0,
            1.0,
        ]),
        f64_values: FiniteScalarPool::fixture(&[1.0e200, 2.0e200, 3.0e200]),
        u32_values: vec![0, 2, 7, 0, 1, 2].into(),
        i32_values: vec![],
    }
}

fn tangent_geometry() -> GeometryStorage {
    GeometryStorage {
        integer_attribute_scalar_count: 0,
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        }],
        primitives: vec![
            crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 3,
                corner_count: 3,
                face_count: 1,
                polygon_boundaries: None,
                indices: None,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 3),
            }
            .into(),
        ],
        attributes: vec![
            StoredAttribute {
                semantic: StoredAttributeSemantic::Position,
                tangent_conventions: None,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 3,
                payload: StoredAttributePayload::DenseF32(TableRange::new(0, 9)),
            },
            StoredAttribute {
                semantic: StoredAttributeSemantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions::UNKNOWN),
                domain: AttributeDomain::Vertex,
                lanes: 4,
                element_count: 3,
                payload: StoredAttributePayload::DenseF32(TableRange::new(9, 12)),
            },
            StoredAttribute {
                semantic: StoredAttributeSemantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions {
                    basis: StoredTangentBasis::Namespaced {
                        name: TextRange(TableRange::new(0, 10)),
                        version: std::num::NonZeroU32::new(2).unwrap(),
                    },
                    encoding: StoredTangentEncoding::Namespaced {
                        name: TextRange(TableRange::new(10, 9)),
                        version: std::num::NonZeroU32::new(3).unwrap(),
                    },
                }),
                domain: AttributeDomain::Corner,
                lanes: 4,
                element_count: 3,
                payload: StoredAttributePayload::DenseF32(TableRange::new(21, 12)),
            },
        ],
        mesh_instances: vec![],
        names: b"test:basistest:sign".to_vec(),
        f32_values: FiniteScalarPool::fixture(&[0.0; 33]),
        f64_values: FiniteScalarPool::fixture(&[]),
        u32_values: vec![].into(),
        i32_values: vec![],
    }
}

fn f64_geometry() -> GeometryStorage {
    GeometryStorage {
        integer_attribute_scalar_count: 0,
        logical_meshes: vec![StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        }],
        primitives: vec![
            crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
                topology: TopologyKind::TriangleList,
                vertex_count: 4,
                corner_count: 6,
                face_count: 2,
                polygon_boundaries: None,
                indices: Some(TableRange::new(3, 6)),
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 4),
            }
            .into(),
        ],
        attributes: vec![
            StoredAttribute {
                semantic: StoredAttributeSemantic::Position,
                tangent_conventions: None,
                domain: AttributeDomain::Vertex,
                lanes: 3,
                element_count: 4,
                payload: StoredAttributePayload::DenseF64(TableRange::new(0, 12)),
            },
            StoredAttribute {
                semantic: StoredAttributeSemantic::Normal,
                tangent_conventions: None,
                domain: AttributeDomain::Corner,
                lanes: 3,
                element_count: 6,
                payload: StoredAttributePayload::SparseF64 {
                    indices: TableRange::new(0, 2),
                    values: TableRange::new(12, 6),
                    default: TableRange::new(18, 3),
                },
            },
            StoredAttribute {
                semantic: StoredAttributeSemantic::Tangent,
                tangent_conventions: Some(StoredTangentConventions::UNKNOWN),
                domain: AttributeDomain::Vertex,
                lanes: 4,
                element_count: 4,
                payload: StoredAttributePayload::SparseF64 {
                    indices: TableRange::new(2, 1),
                    values: TableRange::new(21, 4),
                    default: TableRange::new(25, 4),
                },
            },
            StoredAttribute {
                semantic: StoredAttributeSemantic::Texcoord(0),
                tangent_conventions: None,
                domain: AttributeDomain::Corner,
                lanes: 2,
                element_count: 6,
                payload: StoredAttributePayload::DenseF64(TableRange::new(29, 12)),
            },
        ],
        mesh_instances: vec![],
        names: vec![],
        f32_values: FiniteScalarPool::fixture(&[]),
        f64_values: FiniteScalarPool::fixture(
            &(0..41)
                .map(|index| [-0.0, f64::from_bits(1), 16_777_217.0, f64::MAX][index % 4])
                .collect::<Vec<_>>(),
        ),
        u32_values: vec![0, 3, 1, 0, 1, 2, 0, 2, 3].into(),
        i32_values: vec![],
    }
}

#[test]
fn precision_contract_central_f64_validation_is_allocation_free_and_interruptible() {
    let storage = f64_geometry();
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(storage.validate(&mut control, [1, 1, 4, 0], 1, 0), Ok(true));
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(control.completed, 10);
    assert_eq!(
        control.completed,
        storage.validation_work().unwrap() as usize
    );
    assert_eq!(storage.f64_values[0].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(storage.f64_values[1].to_bits(), 1);
    assert_eq!(storage.f64_values[2].to_bits(), 16_777_217.0_f64.to_bits());
    for completed in 0..control.completed {
        let mut control = Control {
            completed: 0,
            reject_before: Some(completed),
        };
        assert_eq!(storage.validate(&mut control, [1, 1, 4, 0], 1, 0), Err(()));
        assert_eq!(control.completed, completed);
    }
}

#[test]
fn precision_contract_central_f64_validation_rejects_corrupt_sparse_ranges_and_schema() {
    let corruptions: [fn(&mut GeometryStorage); 13] = [
        |s| s.attributes[0].payload = StoredAttributePayload::DenseF64(TableRange::new(1, 12)),
        |s| s.attributes[0].domain = AttributeDomain::Corner,
        |s| s.attributes[1].domain = AttributeDomain::Face,
        |s| s.attributes[1].element_count = 5,
        |s| {
            s.attributes[1].payload = StoredAttributePayload::SparseF64 {
                indices: TableRange::new(0, 2),
                values: TableRange::new(12, 5),
                default: TableRange::new(17, 3),
            }
        },
        |s| {
            s.attributes[1].payload = StoredAttributePayload::SparseF64 {
                indices: TableRange::new(0, 2),
                values: TableRange::new(12, 6),
                default: TableRange::new(18, 2),
            }
        },
        |s| {
            s.attributes[1].payload = StoredAttributePayload::SparseF64 {
                indices: TableRange::new(0, 2),
                values: TableRange::new(12, 6),
                default: TableRange::new(19, 3),
            }
        },
        |s| s.u32_values[1] = 0,
        |s| s.u32_values[1] = 6,
        |s| s.attributes[2].tangent_conventions = None,
        |s| s.attributes[2].lanes = 3,
        |s| s.attributes[3].semantic = StoredAttributeSemantic::Color(0),
        |s| {
            let mut values = s.f64_values.to_vec();
            values.push(1.0);
            s.f64_values = FiniteScalarPool::fixture(&values);
        },
    ];
    for corrupt in corruptions {
        let mut storage = f64_geometry();
        corrupt(&mut storage);
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 4, 0], 1, 0),
            Ok(false)
        );
    }
}

#[test]
fn precision_contract_central_sparse_f64_default_only_validation_does_not_expand_logical_count() {
    for count in [0, u32::MAX] {
        let mut storage = f64_geometry();
        storage.primitives[0] = crate::canonical_scene::store::typed_storage::StoredPrimitiveView {
            topology: TopologyKind::Points,
            vertex_count: count,
            corner_count: count,
            face_count: count,
            polygon_boundaries: None,
            indices: None,
            material: crate::MaterialAssignment::Unspecified,
            attributes: TableRange::new(0, 1),
        }
        .into();
        storage.attributes.truncate(1);
        storage.attributes[0].element_count = count;
        storage.attributes[0].payload = StoredAttributePayload::SparseF64 {
            indices: TableRange::new(0, 0),
            values: TableRange::new(0, 0),
            default: TableRange::new(0, 3),
        };
        storage.f64_values = FiniteScalarPool::fixture(&storage.f64_values[..3]);
        storage.u32_values.clear();
        let mut control = Control::default();
        let allocations = allocation_counter::measure(|| {
            assert_eq!(storage.validate(&mut control, [1, 1, 1, 0], 1, 0), Ok(true));
        });
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
        assert_eq!(control.completed, 4);
    }
}

#[test]
fn material_assignment_tags_share_effective_range_validation() {
    for assignment in [
        crate::MaterialAssignment::Authored(0),
        crate::MaterialAssignment::ImplicitDefault(0),
    ] {
        let mut storage = f64_geometry();
        storage.primitives[0].material = assignment;
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 4, 0], 1, 0),
            Ok(false)
        );
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 4, 0], 1, 1),
            Ok(true)
        );
    }
    let mut storage = f64_geometry();
    storage.primitives[0].material = crate::MaterialAssignment::Unspecified;
    assert_eq!(
        storage.validate(&mut Control::default(), [1, 1, 4, 0], 1, 0),
        Ok(true)
    );
}

#[test]
fn tangent_declarations_are_inline_and_central_validation_closes_their_exact_text_ranges() {
    let storage = tangent_geometry();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 3, 0], 1, 0),
            Ok(true)
        );
    });
    assert_eq!(allocations.count_total, 0);
    let corruptions: [fn(&mut GeometryStorage); 7] = [
        |s| s.attributes[0].tangent_conventions = Some(StoredTangentConventions::UNKNOWN),
        |s| s.attributes[1].tangent_conventions = None,
        |s| {
            s.attributes[1].tangent_conventions.as_mut().unwrap().basis =
                StoredTangentBasis::MikkTspace
        },
        |s| {
            s.attributes[2].tangent_conventions.as_mut().unwrap().basis =
                StoredTangentBasis::Namespaced {
                    name: TextRange(TableRange::new(1, 9)),
                    version: std::num::NonZeroU32::new(2).unwrap(),
                };
        },
        |s| {
            s.attributes[2]
                .tangent_conventions
                .as_mut()
                .unwrap()
                .encoding = StoredTangentEncoding::Namespaced {
                name: TextRange(TableRange::new(0, 9)),
                version: std::num::NonZeroU32::new(3).unwrap(),
            };
        },
        |s| s.names[0] = b'T',
        |s| s.names.push(b'x'),
    ];
    for corrupt in corruptions {
        let mut storage = tangent_geometry();
        corrupt(&mut storage);
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 3, 0], 1, 0),
            Ok(false)
        );
    }
}

#[test]
fn validation_borrows_vertex_corner_face_sparse_and_f64_tables_without_allocating() {
    let storage = geometry();
    let before = storage.f32_values.as_ptr();
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(storage.validate(&mut control, [1, 1, 4, 1], 2, 0), Ok(true));
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.completed, 10);
    assert_eq!(storage.f32_values.as_ptr(), before);
    assert_eq!(&storage.f64_values[..], &[1.0e200, 2.0e200, 3.0e200]);
}

#[test]
fn every_geometry_validation_action_is_interruptible_before_its_effect() {
    let storage = geometry();
    for completed in 0..storage.validation_work().unwrap() as usize {
        let mut control = Control {
            completed: 0,
            reject_before: Some(completed),
        };
        assert_eq!(storage.validate(&mut control, [1, 1, 4, 1], 2, 0), Err(()));
        assert_eq!(control.completed, completed);
    }
}

#[test]
fn typed_ranges_reject_foreign_domain_targets_and_uncovered_payloads() {
    let mut storage = geometry();
    storage.mesh_instances[0].owner_node = StoredNodeIndex(0);
    assert_eq!(
        storage.validate(&mut Control::default(), [1, 1, 4, 1], 2, 0),
        Ok(false)
    );
    storage.mesh_instances[0].owner_node = StoredNodeIndex(1);
    storage.u32_values[1] = 0;
    assert_eq!(
        storage.validate(&mut Control::default(), [1, 1, 4, 1], 2, 0),
        Ok(false)
    );
    storage.u32_values[1] = 2;
    let mut values = storage.f32_values.to_vec();
    values.push(17.0);
    storage.f32_values = FiniteScalarPool::fixture(&values);
    assert_eq!(
        storage.validate(&mut Control::default(), [1, 1, 4, 1], 2, 0),
        Ok(false)
    );
}

#[test]
fn typed_geometry_rejects_invalid_ranges_cardinality_schema_and_counts() {
    let corruptions: [fn(&mut GeometryStorage); 7] = [
        |storage| storage.primitives[0].attributes = TableRange::new(usize::MAX, 2),
        |storage| storage.attributes[1].element_count = 2,
        |storage| storage.attributes[0].domain = AttributeDomain::Corner,
        |storage| {
            storage.attributes[3].payload = StoredAttributePayload::DenseF64(TableRange::new(0, 2))
        },
        |storage| storage.names[7] = b'\n',
        |storage| storage.integer_attribute_scalar_count = 0,
        |storage| storage.integer_attribute_scalar_count = u64::MAX,
    ];
    for corrupt in corruptions {
        let mut storage = geometry();
        corrupt(&mut storage);
        assert_eq!(
            storage.validate(&mut Control::default(), [1, 1, 4, 1], 2, 0),
            Ok(false),
        );
    }
}

#[test]
fn ordered_typed_children_and_authored_transform_variants_remain_explicit() {
    let mut storage = NodeStorage {
        transform_scalar_count: 26,
        nodes: vec![
            StoredNode {
                children: TableRange::new(0, 2),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            StoredNode {
                children: TableRange::new(2, 0),
                transform: StoredTransform::Matrix(Mat4::IDENTITY),
                name: Some(TextRange(TableRange::new(0, 0))),
                camera: None,
                light: None,
            },
            StoredNode {
                children: TableRange::new(2, 0),
                transform: StoredTransform::from_authored(AuthoredTransform::identity_trs())
                    .unwrap(),
                name: None,
                camera: None,
                light: None,
            },
        ],
        children: vec![StoredNodeIndex(1), StoredNodeIndex(2)],
        names: vec![],
    };
    assert_eq!(
        storage.validate(&mut Control::default(), 3, 2, 0, &mut [], &mut []),
        Ok(true)
    );
    assert_eq!(
        storage
            .source_node(0)
            .unwrap()
            .name
            .unwrap()
            .get(&storage.names),
        Some("")
    );
    assert!(storage.source_node(1).unwrap().name.is_none());
    storage.children.swap(0, 1);
    assert_eq!(
        storage.validate(&mut Control::default(), 3, 2, 0, &mut [], &mut []),
        Ok(false)
    );
}

struct BuildControl;
impl TypedStorageBuildControl for BuildControl {
    type Error = ();
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, ()> {
        Ok(action())
    }
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, ()> {
        Ok(action())
    }
}

#[test]
fn matrix_trs_replacement_reuses_one_node_layout_and_retains_name_and_child_ranges() {
    let source = NodeStorage {
        transform_scalar_count: 16,
        nodes: vec![
            StoredNode {
                children: TableRange::new(0, 1),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            StoredNode {
                children: TableRange::new(1, 0),
                transform: StoredTransform::Matrix(Mat4::IDENTITY),
                name: Some(TextRange(TableRange::new(0, 4))),
                camera: None,
                light: None,
            },
        ],
        children: vec![StoredNodeIndex(1)],
        names: b"name".to_vec(),
    };
    let replacement = AuthoredTransform::identity_trs();
    let plan = NodeStoragePlan::for_storage(&source).unwrap();
    let rewritten = plan.rewrite(&source, 1, replacement, BuildControl).unwrap();
    assert_eq!(rewritten.transform_scalar_count, 10);
    assert!(
        rewritten.nodes[1]
            .transform
            .authored()
            .unwrap()
            .has_same_authored_bits(replacement)
    );
    assert!(matches!(
        source.nodes[1].transform,
        StoredTransform::Matrix(_)
    ));
    assert_eq!(
        rewritten.nodes[1].name.unwrap().get(&rewritten.names),
        Some("name")
    );
    assert_eq!(rewritten.roots(), source.roots());
    assert_eq!(
        rewritten.validate(&mut Control::default(), 2, 1, 4, &mut [], &mut []),
        Ok(true)
    );

    // Interrupt every row, child, and UTF-8 copy action. Partially built vectors must
    // be released even when the central control refuses the next action.
    for reject_before in 0..usize::try_from(plan.work().unwrap()).unwrap() {
        let mut control = Control {
            completed: 0,
            reject_before: Some(reject_before),
        };
        let allocations = allocation_counter::measure(|| {
            assert!(matches!(
                plan.rewrite(&source, 1, replacement, &mut control),
                Err(TypedStorageBuildError::Control(())),
            ));
        });
        assert_eq!(control.completed, reject_before);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}
