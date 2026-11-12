use crate::canonical_scene::store::production::input::deformation::MorphTargetIdentity;
use crate::canonical_scene::store::typed_storage::deformation::{
    StoredInfluenceRows, StoredLogicalMorph, StoredMeshInstanceDeformation, StoredMorphDefinition,
    StoredMorphDelta, StoredMorphTarget, StoredMorphTargetIndex, StoredPrimitiveDeformation,
    StoredSkinIndex,
};
use crate::canonical_scene::store::typed_storage::finite::FiniteScalarPool;
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMesh, StoredLogicalMeshIndex, StoredMeshInstance, StoredPrimitiveView,
};
use crate::deform::{SkinMatrixCorrection, SkinMatrixSpace};
use crate::geometry::TopologyKind;

use super::*;

fn empty_storage() -> DeformationStorage {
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
    }
}

fn empty_geometry() -> GeometryStorage {
    GeometryStorage {
        logical_meshes: Vec::new(),
        primitives: Vec::new().into(),
        attributes: Vec::new(),
        mesh_instances: Vec::new(),
        names: Vec::new(),
        f32_values: FiniteScalarPool::fixture(&[]),
        f64_values: FiniteScalarPool::fixture(&[]),
        u32_values: Vec::new().into(),
        i32_values: Vec::new(),
    }
}

fn geometry_fixture() -> GeometryStorage {
    let mut geometry = empty_geometry();
    geometry.logical_meshes = vec![
        StoredLogicalMesh {
            primitives: TableRange::new(0, 1),
            name: None,
        },
        StoredLogicalMesh {
            primitives: TableRange::new(1, 2),
            name: None,
        },
    ];
    for vertex_count in [3, 0, 3] {
        geometry.primitives.push(
            StoredPrimitiveView {
                topology: TopologyKind::Points,
                vertex_count,
                corner_count: vertex_count,
                face_count: vertex_count,
                polygon_boundaries: None,
                indices: None,
                material: crate::MaterialAssignment::Unspecified,
                attributes: TableRange::new(0, 0),
            }
            .into(),
        );
    }
    geometry.mesh_instances = vec![
        StoredMeshInstance {
            owner_node: StoredNodeIndex(1),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
        StoredMeshInstance {
            owner_node: StoredNodeIndex(2),
            logical_mesh: StoredLogicalMeshIndex(1),
        },
        StoredMeshInstance {
            owner_node: StoredNodeIndex(3),
            logical_mesh: StoredLogicalMeshIndex(0),
        },
    ];
    geometry
}

fn fixture() -> (DeformationStorage, GeometryStorage) {
    let mut storage = empty_storage();
    let mut reflection_shear = Mat4::IDENTITY;
    reflection_shear.cols[0][0] = -1.0;
    reflection_shear.cols[0][1] = 0.25;
    reflection_shear.cols[0][3] = -0.0;
    reflection_shear.cols[1][0] = -0.0;
    let mut singular = Mat4::IDENTITY;
    singular.cols[2][2] = 0.0;
    singular.cols[2][1] = -0.0;
    let correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        reflection_shear,
    )
    .unwrap();
    let singular_correction = SkinMatrixCorrection::new(
        SkinMatrixSpace::LogicalMeshLocalBind,
        SkinMatrixSpace::MeshInstanceLocal,
        singular,
    )
    .unwrap();
    storage.skins = vec![
        StoredSkin {
            name: Some(TextRange(TableRange::new(0, 3))),
            joints: TableRange::new(0, 2),
            inverse_bind_matrices: TableRange::new(0, 2),
            skeleton_root: Some(StoredNodeIndex(1)),
            matrix_spaces: SkinMatrixSpaces::canonical().with_correction(correction),
        },
        StoredSkin {
            name: Some(TextRange(TableRange::new(3, 0))),
            joints: TableRange::new(2, 0),
            inverse_bind_matrices: TableRange::new(2, 0),
            skeleton_root: None,
            matrix_spaces: SkinMatrixSpaces::canonical().with_correction(singular_correction),
        },
    ];
    storage.joints = vec![StoredNodeIndex(1), StoredNodeIndex(3)];
    storage.inverse_bind_matrices = vec![reflection_shear, singular];
    storage.names = "sα".as_bytes().to_vec();
    storage.logical_morphs = vec![
        StoredLogicalMorph {
            definitions: TableRange::new(0, 2),
            default_weights: TableRange::new(0, 2),
        },
        StoredLogicalMorph {
            definitions: TableRange::new(2, 0),
            default_weights: TableRange::new(2, 0),
        },
    ];
    storage.morph_definitions = vec![
        StoredMorphDefinition {
            logical_mesh: StoredLogicalMeshIndex(0),
            target_ordinal: 0,
            stable_identity: MorphTargetIdentity::new(1),
            name: None,
        },
        StoredMorphDefinition {
            logical_mesh: StoredLogicalMeshIndex(0),
            target_ordinal: 1,
            stable_identity: MorphTargetIdentity::new(0),
            name: Some(TextRange(TableRange::new(3, 0))),
        },
    ];
    storage.primitives = vec![
        StoredPrimitiveDeformation {
            influences: Some(StoredInfluenceRows {
                vertex_offsets: TableRange::new(0, 4),
                influences: TableRange::new(0, 3),
            }),
            morph_targets: TableRange::new(0, 2),
        },
        StoredPrimitiveDeformation {
            influences: Some(StoredInfluenceRows {
                vertex_offsets: TableRange::new(4, 1),
                influences: TableRange::new(3, 0),
            }),
            morph_targets: TableRange::new(2, 0),
        },
        StoredPrimitiveDeformation {
            influences: None,
            morph_targets: TableRange::new(2, 0),
        },
    ];
    storage.influence_vertex_offsets = vec![0, 2, 2, 3, 0];
    storage.influence_joints = vec![1, 0, 1];
    storage.influence_weights = vec![0.25, -0.0, 0.75];
    storage.influence_source_orders = vec![1, 0, 0];
    storage.morph_targets = vec![
        StoredMorphTarget {
            primitive: 0,
            target_ordinal: 0,
            deltas: TableRange::new(0, 1),
        },
        StoredMorphTarget {
            primitive: 0,
            target_ordinal: 1,
            deltas: TableRange::new(1, 2),
        },
    ];
    storage.morph_deltas = vec![
        StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic: MorphDeltaSemantic::Position,
            payload: StoredMorphDeltaPayload::Dense(TableRange::new(0, 9)),
        },
        StoredMorphDelta {
            target: StoredMorphTargetIndex(1),
            semantic: MorphDeltaSemantic::Position,
            payload: StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(0, 1),
                values: TableRange::new(9, 3),
            },
        },
        StoredMorphDelta {
            target: StoredMorphTargetIndex(1),
            semantic: MorphDeltaSemantic::Normal,
            payload: StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(1, 0),
                values: TableRange::new(12, 0),
            },
        },
    ];
    storage.morph_values = vec![-0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, -0.0, 0.0, 0.0];
    storage.morph_sparse_indices = vec![1];
    storage.mesh_instances = vec![
        StoredMeshInstanceDeformation {
            skin: Some(StoredSkinIndex(0)),
            morph_weights: None,
        },
        StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: Some(TableRange::new(2, 0)),
        },
        StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: Some(TableRange::new(2, 2)),
        },
    ];
    storage.morph_weights = vec![-0.0, 0.75, 0.5, -0.0];
    (storage, geometry_fixture())
}

// Fixtures isolate checked reads and transcript projection from actual writer validation.
fn tables<'scene>(
    storage: &'scene DeformationStorage,
    geometry: &'scene GeometryStorage,
) -> NodeSceneDeformationTables<'scene> {
    NodeSceneDeformationTables::new(storage, geometry, 3)
}

fn explicit_defaults(geometry: &GeometryStorage) -> DeformationStorage {
    let mut storage = empty_storage();
    storage.logical_morphs = vec![
        StoredLogicalMorph {
            definitions: TableRange::new(0, 0),
            default_weights: TableRange::new(0, 0),
        };
        geometry.logical_meshes.len()
    ];
    storage.primitives = vec![
        StoredPrimitiveDeformation {
            influences: None,
            morph_targets: TableRange::new(0, 0),
        };
        geometry.primitives.len()
    ];
    storage.mesh_instances = vec![
        StoredMeshInstanceDeformation {
            skin: None,
            morph_weights: None,
        };
        geometry.mesh_instances.len()
    ];
    storage
}

#[test]
fn implicit_and_explicit_defaults_have_the_same_logical_reads_without_allocation() {
    let geometry = geometry_fixture();
    let implicit = empty_storage();
    let explicit = explicit_defaults(&geometry);
    let empty_geometry = empty_geometry();
    tables(&implicit, &empty_geometry)
        .into_cursor()
        .finish()
        .unwrap();

    let allocations = allocation_counter::measure(|| {
        for storage in [&implicit, &explicit] {
            let view = tables(storage, &geometry);
            assert_eq!(view.logical_morph_count(), 2);
            assert_eq!(view.primitive_count(), 3);
            assert_eq!(view.mesh_instance_count(), 3);
            for row in 0..2 {
                let mut logical = view.logical_morph_at(row).unwrap();
                assert_eq!(logical.source_index(), row);
                assert_eq!(logical.definition_offset(), 0);
                assert_eq!(logical.definition_count(), 0);
                let weights = logical.take_default_weights().unwrap().into_slice();
                assert!(weights.is_empty());
                assert!(std::ptr::eq(weights, storage.morph_weights.as_slice()));
            }
            for row in 0..3 {
                let mut primitive = view.primitive_at(row).unwrap();
                assert_eq!(primitive.source_index(), row);
                assert!(!primitive.influences_present());
                assert!(primitive.take_influences().is_none());
                assert_eq!(primitive.morph_target_offset(), 0);
                assert_eq!(primitive.morph_target_count(), 0);
                let mut instance = view.mesh_instance_at(row).unwrap();
                assert_eq!(instance.source_index(), row);
                assert_eq!(instance.skin(), None);
                assert!(!instance.morph_weights_present());
                assert!(instance.take_morph_weights().is_none());
            }
            assert!(view.logical_morph_at(2).is_err());
            assert!(view.primitive_at(3).is_err());
            assert!(view.mesh_instance_at(3).is_err());
            assert!(view.logical_morph_at(usize::MAX).is_err());
            assert!(view.primitive_at(usize::MAX).is_err());
            assert!(view.mesh_instance_at(usize::MAX).is_err());
            assert!(view.skin_at(0).is_err());
            assert!(view.morph_definition_at(0).is_err());
            assert!(view.morph_target_at(0).is_err());
            assert!(view.morph_delta_at(0).is_err());
        }
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}

#[test]
fn default_cursors_keep_logical_counts_phase_order_and_exhaustion() {
    let geometry = geometry_fixture();
    let implicit = empty_storage();
    let explicit = explicit_defaults(&geometry);
    for storage in [&implicit, &explicit] {
        let view = tables(storage, &geometry);
        assert!(view.into_cursor().finish().is_err());
        let mut cursor = view.into_cursor();
        assert_eq!(cursor.skin_count(), 0);
        assert_eq!(cursor.logical_morph_count(), 2);
        assert_eq!(cursor.morph_definition_count(), 0);
        assert_eq!(cursor.primitive_count(), 3);
        assert_eq!(cursor.morph_target_count(), 0);
        assert_eq!(cursor.morph_delta_count(), 0);
        assert_eq!(cursor.mesh_instance_count(), 3);
        assert!(cursor.next_primitive().is_err());
        assert!(cursor.next_skin().unwrap().is_none());
        for row in 0..2 {
            let mut logical = cursor.next_logical_morph().unwrap().unwrap();
            assert_eq!(logical.source_index(), row);
            assert_eq!(logical.definition_offset(), 0);
            assert_eq!(logical.definition_count(), 0);
            let mut weights = logical.take_default_weights().unwrap();
            assert_eq!(weights.declared_count(), 0);
            assert_eq!(weights.next().unwrap(), None);
            weights.finish().unwrap();
        }
        assert!(cursor.next_logical_morph().unwrap().is_none());
        assert!(cursor.next_morph_definition().unwrap().is_none());
        assert!(cursor.next_logical_morph().is_err());
        assert!(cursor.next_mesh_instance().is_err());
        for row in 0..3 {
            let mut primitive = cursor.next_primitive().unwrap().unwrap();
            assert_eq!(primitive.source_index(), row);
            assert!(primitive.take_influences().is_none());
            assert_eq!(primitive.morph_target_offset(), 0);
            assert_eq!(primitive.morph_target_count(), 0);
        }
        assert!(cursor.next_primitive().unwrap().is_none());
        assert!(cursor.next_morph_target().unwrap().is_none());
        assert!(cursor.next_morph_delta().unwrap().is_none());
        for row in 0..3 {
            let mut instance = cursor.next_mesh_instance().unwrap().unwrap();
            assert_eq!(instance.source_index(), row);
            assert_eq!(instance.skin(), None);
            assert!(instance.take_morph_weights().is_none());
        }
        assert!(cursor.next_mesh_instance().unwrap().is_none());
        cursor.finish().unwrap();
    }
}

#[test]
fn aligned_reads_obey_geometry_bounds_and_reject_missing_explicit_rows() {
    let geometry = geometry_fixture();
    let mut storage = explicit_defaults(&geometry);
    storage.logical_morphs.push(storage.logical_morphs[0]);
    storage.primitives.push(storage.primitives[0]);
    storage.mesh_instances.push(storage.mesh_instances[0]);
    let view = tables(&storage, &geometry);
    assert!(view.logical_morph_at(2).is_err());
    assert!(view.primitive_at(3).is_err());
    assert!(view.mesh_instance_at(3).is_err());

    storage.logical_morphs.truncate(1);
    storage.primitives.truncate(2);
    storage.mesh_instances.truncate(2);
    let view = tables(&storage, &geometry);
    assert_eq!(view.logical_morph_count(), 2);
    assert_eq!(view.primitive_count(), 3);
    assert_eq!(view.mesh_instance_count(), 3);
    assert!(view.logical_morph_at(0).is_ok());
    assert!(view.primitive_at(0).is_ok());
    assert!(view.mesh_instance_at(0).is_ok());
    assert!(view.logical_morph_at(1).is_err());
    assert!(view.primitive_at(2).is_err());
    assert!(view.mesh_instance_at(2).is_err());
    let mut cursor = view.into_cursor();
    assert!(cursor.next_logical_morph().unwrap().is_some());
    assert!(cursor.next_logical_morph().is_err());
    assert!(cursor.finish().is_err());
}

#[test]
fn direct_reads_select_one_row_without_reading_a_broken_prefix() {
    let (mut storage, geometry) = fixture();
    storage.skins[0].joints = TableRange::new(usize::MAX, 2);
    storage.morph_deltas[0].payload =
        StoredMorphDeltaPayload::Dense(TableRange::new(usize::MAX, 9));
    take_row_read_count_for_test();
    assert_eq!(
        tables(&storage, &geometry).skin_at(1).unwrap().name(),
        Some("")
    );
    assert_eq!(take_row_read_count_for_test(), 1);
    assert_eq!(
        tables(&storage, &geometry)
            .morph_delta_at(2)
            .unwrap()
            .into_payload()
            .explicit_count(),
        0
    );
    assert_eq!(take_row_read_count_for_test(), 1);
    assert!(tables(&storage, &geometry).skin_at(usize::MAX).is_err());
    assert!(tables(&storage, &geometry).logical_morph_at(2).is_err());
    assert!(tables(&storage, &geometry).morph_definition_at(2).is_err());
    assert!(tables(&storage, &geometry).primitive_at(3).is_err());
    assert!(tables(&storage, &geometry).morph_target_at(2).is_err());
    assert!(
        tables(&storage, &geometry)
            .morph_delta_at(usize::MAX)
            .is_err()
    );
    assert!(tables(&storage, &geometry).mesh_instance_at(3).is_err());
    assert_eq!(take_row_read_count_for_test(), 0);
    assert!(tables(&storage, &geometry).skin_at(0).is_err());
    assert!(tables(&storage, &geometry).morph_delta_at(0).is_err());
    assert_eq!(take_row_read_count_for_test(), 2);
}

#[test]
fn selected_rows_reject_unavailable_ranges_invalid_utf8_and_outside_source_nodes() {
    let skin_corruptions: [fn(&mut DeformationStorage); 5] = [
        |s| s.skins[0].inverse_bind_matrices = TableRange::new(usize::MAX, 2),
        |s| s.skins[0].name = Some(TextRange(TableRange::new(usize::MAX, 3))),
        |s| s.names[0] = 0xff,
        |s| s.skins[0].skeleton_root = Some(StoredNodeIndex(0)),
        |s| s.skins[0].skeleton_root = Some(StoredNodeIndex(4)),
    ];
    for corrupt in skin_corruptions {
        let (mut storage, geometry) = fixture();
        corrupt(&mut storage);
        assert!(tables(&storage, &geometry).skin_at(0).is_err());
    }
    let (mut storage, geometry) = fixture();
    storage.logical_morphs[0].default_weights = TableRange::new(usize::MAX, 2);
    assert!(tables(&storage, &geometry).logical_morph_at(0).is_err());
    storage.logical_morphs[1].definitions = TableRange::new(usize::MAX, 0);
    assert!(tables(&storage, &geometry).logical_morph_at(1).is_err());
    storage.morph_definitions[1].name = Some(TextRange(TableRange::new(2, 1)));
    assert!(tables(&storage, &geometry).morph_definition_at(1).is_err());
    storage.primitives[0]
        .influences
        .as_mut()
        .unwrap()
        .vertex_offsets = TableRange::new(usize::MAX, 4);
    assert!(tables(&storage, &geometry).primitive_at(0).is_err());
    storage.morph_targets[0].deltas = TableRange::new(usize::MAX, 1);
    assert!(tables(&storage, &geometry).morph_target_at(0).is_err());
    storage.morph_deltas[1].payload = StoredMorphDeltaPayload::Sparse {
        logical_count: 3,
        indices: TableRange::new(usize::MAX, 1),
        values: TableRange::new(9, 3),
    };
    assert!(tables(&storage, &geometry).morph_delta_at(1).is_err());
    storage.mesh_instances[2].morph_weights = Some(TableRange::new(usize::MAX, 2));
    assert!(tables(&storage, &geometry).mesh_instance_at(2).is_err());
}

#[test]
fn typed_joints_and_affine_matrices_preserve_source_indices_and_bits() {
    let (storage, geometry) = fixture();
    let mut skin = tables(&storage, &geometry).skin_at(0).unwrap();
    assert_eq!(skin.name(), Some("sα"));
    assert_eq!(skin.skeleton_root(), Some(0));
    let mut joints = skin.take_joints().unwrap();
    assert_eq!(joints.next().unwrap(), Some(0));
    assert_eq!(joints.next().unwrap(), Some(2));
    assert_eq!(joints.next().unwrap(), None);
    joints.finish().unwrap();
    let borrowed = tables(&storage, &geometry)
        .skin_at(0)
        .unwrap()
        .take_joints()
        .unwrap()
        .into_slice();
    assert!(std::ptr::eq(borrowed, storage.joints.as_slice()));

    let mut matrices = skin.take_inverse_bind_matrices().unwrap();
    let first = matrices.next().unwrap().unwrap();
    assert!(first.is_affine());
    assert_eq!(first, storage.inverse_bind_matrices[0]);
    assert_eq!(first.cols[0][0], -1.0);
    assert_eq!(first.cols[0][1], 0.25);
    assert_eq!(first.cols[0][3].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(first.cols[1][0].to_bits(), (-0.0_f32).to_bits());
    let second = matrices.next().unwrap().unwrap();
    assert!(second.is_affine());
    assert_eq!(second, storage.inverse_bind_matrices[1]);
    assert_eq!(second.cols[2][2], 0.0);
    assert_eq!(second.cols[2][1].to_bits(), (-0.0_f32).to_bits());
    matrices.finish().unwrap();
    let mut iter = tables(&storage, &geometry)
        .skin_at(0)
        .unwrap()
        .take_inverse_bind_matrices()
        .unwrap()
        .into_matrices();
    assert_eq!(iter.len(), 2);
    assert_eq!(iter.clone().next_back().unwrap().unwrap(), second);
    assert_eq!(iter.next().unwrap().unwrap(), first);
    assert_eq!(skin.matrix_spaces().correction().unwrap().matrix(), first);
    assert_eq!(
        skin.matrix_spaces().correction().unwrap().matrix().cols[0][3].to_bits(),
        (-0.0_f32).to_bits()
    );
    let singular_correction = tables(&storage, &geometry)
        .skin_at(1)
        .unwrap()
        .matrix_spaces()
        .correction()
        .unwrap()
        .matrix();
    assert_eq!(singular_correction, second);
    assert_eq!(
        singular_correction.cols[2][1].to_bits(),
        (-0.0_f32).to_bits()
    );

    let canonical = [StoredNodeIndex(0)];
    assert!(
        NodeSceneDeformationJointCursor::new(&canonical, 3)
            .next()
            .is_err()
    );
}

#[test]
fn borrowed_payloads_preserve_parallel_columns_optional_empties_and_morph_identity() {
    let (storage, geometry) = fixture();
    let allocations = allocation_counter::measure(|| {
        let (offsets, joints, weights, orders) = tables(&storage, &geometry)
            .primitive_at(0)
            .unwrap()
            .take_influences()
            .unwrap()
            .into_slices();
        assert!(std::ptr::eq(
            offsets,
            &storage.influence_vertex_offsets[..4]
        ));
        assert!(std::ptr::eq(joints, storage.influence_joints.as_slice()));
        assert!(std::ptr::eq(weights, storage.influence_weights.as_slice()));
        assert!(std::ptr::eq(
            orders,
            storage.influence_source_orders.as_slice()
        ));
        assert_eq!(weights[1].to_bits(), (-0.0_f32).to_bits());
        let mut rows = tables(&storage, &geometry)
            .primitive_at(0)
            .unwrap()
            .take_influences()
            .unwrap();
        for (vertex, expected) in [
            &[(1, 0.25_f32, 1), (0, -0.0, 0)][..],
            &[][..],
            &[(1, 0.75, 0)][..],
        ]
        .into_iter()
        .enumerate()
        {
            let row = rows.next_row().unwrap().unwrap();
            assert_eq!(row.vertex(), vertex);
            let mut influences = row.into_influences();
            for &(joint, weight, order) in expected {
                let influence = influences.next().unwrap().unwrap();
                assert_eq!(influence.palette_joint(), joint);
                assert_eq!(influence.weight().to_bits(), weight.to_bits());
                assert_eq!(influence.source_order(), order);
            }
            assert!(influences.next().unwrap().is_none());
            influences.finish().unwrap();
        }
        assert!(rows.next_row().unwrap().is_none());
        rows.finish().unwrap();
        assert_eq!(
            tables(&storage, &geometry)
                .primitive_at(1)
                .unwrap()
                .take_influences()
                .unwrap()
                .vertex_count(),
            0
        );
        assert!(
            !tables(&storage, &geometry)
                .primitive_at(2)
                .unwrap()
                .influences_present()
        );

        let dense = tables(&storage, &geometry)
            .morph_delta_at(0)
            .unwrap()
            .into_payload();
        assert_eq!(dense.logical_count(), 3);
        let NodeSceneDeformationMorphPayload::Dense { values, .. } = dense else {
            panic!("dense representation changed")
        };
        assert!(std::ptr::eq(
            values.into_slice(),
            &storage.morph_values[..9]
        ));
        let sparse = tables(&storage, &geometry)
            .morph_delta_at(1)
            .unwrap()
            .into_payload();
        assert_eq!(sparse.explicit_count(), 1);
        let NodeSceneDeformationMorphPayload::Sparse { values, .. } = sparse else {
            panic!("sparse representation changed")
        };
        let (indices, values) = values.into_slices();
        assert!(std::ptr::eq(
            indices,
            storage.morph_sparse_indices.as_slice()
        ));
        assert!(std::ptr::eq(values, &storage.morph_values[9..]));
        assert_eq!(values[0].to_bits(), (-0.0_f32).to_bits());
        let NodeSceneDeformationMorphPayload::Sparse {
            logical_count,
            values,
        } = tables(&storage, &geometry)
            .morph_delta_at(2)
            .unwrap()
            .into_payload()
        else {
            panic!("empty sparse representation changed")
        };
        assert_eq!(logical_count, 3);
        assert_eq!(values.declared_count(), 0);
        values.finish().unwrap();

        let first = tables(&storage, &geometry).morph_definition_at(0).unwrap();
        let second = tables(&storage, &geometry).morph_definition_at(1).unwrap();
        assert_eq!(
            (
                first.target_ordinal(),
                first.stable_identity(),
                first.name()
            ),
            (0, 1, None)
        );
        assert_eq!(
            (
                second.target_ordinal(),
                second.stable_identity(),
                second.name()
            ),
            (1, 0, Some(""))
        );
        let defaults = tables(&storage, &geometry)
            .logical_morph_at(0)
            .unwrap()
            .take_default_weights()
            .unwrap()
            .into_slice();
        assert!(std::ptr::eq(defaults, &storage.morph_weights[..2]));
        assert_eq!(defaults[0].to_bits(), (-0.0_f32).to_bits());
        assert!(
            tables(&storage, &geometry)
                .logical_morph_at(1)
                .unwrap()
                .take_default_weights()
                .unwrap()
                .into_slice()
                .is_empty()
        );
        assert!(
            !tables(&storage, &geometry)
                .mesh_instance_at(0)
                .unwrap()
                .morph_weights_present()
        );
        let mut empty = tables(&storage, &geometry).mesh_instance_at(1).unwrap();
        assert_eq!(empty.skin(), None);
        assert_eq!(empty.take_morph_weights().unwrap().into_slice(), &[]);
        let weights = tables(&storage, &geometry)
            .mesh_instance_at(2)
            .unwrap()
            .take_morph_weights()
            .unwrap()
            .into_slice();
        assert!(std::ptr::eq(weights, &storage.morph_weights[2..]));
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}

#[test]
fn exhaustive_traversal_consumes_every_table_and_borrowed_payload() {
    let (storage, geometry) = fixture();
    let mut cursor = tables(&storage, &geometry).into_cursor();
    take_row_read_count_for_test();
    while let Some(mut skin) = cursor.next_skin().unwrap() {
        let mut joints = skin.take_joints().unwrap();
        while joints.next().unwrap().is_some() {}
        joints.finish().unwrap();
        let mut matrices = skin.take_inverse_bind_matrices().unwrap();
        while matrices.next().unwrap().is_some() {}
        matrices.finish().unwrap();
    }
    while let Some(mut logical) = cursor.next_logical_morph().unwrap() {
        let mut weights = logical.take_default_weights().unwrap();
        while weights.next().unwrap().is_some() {}
        weights.finish().unwrap();
    }
    while cursor.next_morph_definition().unwrap().is_some() {}
    while let Some(mut primitive) = cursor.next_primitive().unwrap() {
        if let Some(mut rows) = primitive.take_influences() {
            while let Some(row) = rows.next_row().unwrap() {
                let mut influences = row.into_influences();
                while influences.next().unwrap().is_some() {}
                influences.finish().unwrap();
            }
            rows.finish().unwrap();
        }
    }
    while cursor.next_morph_target().unwrap().is_some() {}
    while let Some(delta) = cursor.next_morph_delta().unwrap() {
        match delta.into_payload() {
            NodeSceneDeformationMorphPayload::Dense { mut values, .. } => {
                while values.next().unwrap().is_some() {}
                values.finish().unwrap();
            }
            NodeSceneDeformationMorphPayload::Sparse { mut values, .. } => {
                while values.next().unwrap().is_some() {}
                values.finish().unwrap();
            }
        }
    }
    while let Some(mut instance) = cursor.next_mesh_instance().unwrap() {
        if let Some(mut weights) = instance.take_morph_weights() {
            while weights.next().unwrap().is_some() {}
            weights.finish().unwrap();
        }
    }
    cursor.finish().unwrap();
    assert_eq!(take_row_read_count_for_test(), 17);
}

#[test]
fn finish_rejects_each_unexhausted_phase_and_cannot_return_to_an_earlier_phase() {
    let (storage, geometry) = fixture();
    for phase in 0..7 {
        let mut cursor = tables(&storage, &geometry).into_cursor();
        if phase > 0 {
            while cursor.next_skin().unwrap().is_some() {}
        }
        if phase > 1 {
            while cursor.next_logical_morph().unwrap().is_some() {}
        }
        if phase > 2 {
            while cursor.next_morph_definition().unwrap().is_some() {}
        }
        if phase > 3 {
            while cursor.next_primitive().unwrap().is_some() {}
        }
        if phase > 4 {
            while cursor.next_morph_target().unwrap().is_some() {}
        }
        if phase > 5 {
            while cursor.next_morph_delta().unwrap().is_some() {}
        }
        assert!(cursor.finish().is_err(), "phase {phase} was not exhausted");
    }
    let mut cursor = tables(&storage, &geometry).into_cursor();
    assert!(cursor.next_logical_morph().is_err());
    while cursor.next_skin().unwrap().is_some() {}
    assert!(cursor.next_logical_morph().unwrap().is_some());
    assert!(cursor.next_skin().is_err());
}

#[test]
fn empty_storage_finishes_without_inventing_payloads() {
    tables(&empty_storage(), &empty_geometry())
        .into_cursor()
        .finish()
        .unwrap();
}

#[test]
fn payload_cursors_require_actual_row_and_scalar_exhaustion() {
    let weights = [-0.0, 0.75];
    let mut cursor = NodeSceneDeformationF32Cursor::new(&weights);
    assert_eq!(
        cursor.next().unwrap().unwrap().to_bits(),
        (-0.0_f32).to_bits()
    );
    assert!(cursor.finish().is_err());
    assert!(NodeSceneDeformationVec3Cursor::try_new(&[0.0, 1.0]).is_err());
    assert!(
        NodeSceneDeformationVec3Cursor::try_new(&[0.0; 3])
            .unwrap()
            .finish()
            .is_err()
    );
    let mut sparse = NodeSceneDeformationSparseDeltaCursor::try_new(&[0, 2], &[0.0; 6]).unwrap();
    assert_eq!(sparse.next().unwrap().unwrap().index(), 0);
    assert!(sparse.finish().is_err());
    let mut sparse = NodeSceneDeformationSparseDeltaCursor::try_new(&[1], &[0.0; 6]).unwrap();
    assert_eq!(sparse.next().unwrap().unwrap().index(), 1);
    assert!(sparse.next().unwrap().is_none());
    assert!(sparse.finish().is_err());
    let matrices = [Mat4::IDENTITY];
    assert!(
        NodeSceneDeformationMatrixCursor::new(&matrices)
            .finish()
            .is_err()
    );
    assert!(
        NodeSceneDeformationJointCursor::new(&[StoredNodeIndex(1)], 3)
            .finish()
            .is_err()
    );
    let mut rows =
        NodeSceneDeformationInfluenceRowsCursor::try_new(&[0, 1], &[0], &[1.0], &[0]).unwrap();
    let row = rows.next_row().unwrap().unwrap();
    assert!(row.into_influences().finish().is_err());
    rows.finish().unwrap();
    assert!(
        NodeSceneDeformationInfluenceRowsCursor::try_new(&[0, 0], &[], &[], &[])
            .unwrap()
            .finish()
            .is_err()
    );
}

#[test]
fn influence_cursor_checks_only_the_requested_vertex_range() {
    let mut rows = NodeSceneDeformationInfluenceRowsCursor::try_new(
        &[0, 1, 3, 2],
        &[1, 0],
        &[0.25, 0.75],
        &[1, 0],
    )
    .unwrap();
    let first = rows.next_row().unwrap().unwrap();
    assert_eq!(first.vertex(), 0);
    let mut influences = first.into_influences();
    assert_eq!(influences.next().unwrap().unwrap().source_order(), 1);
    influences.finish().unwrap();
    assert!(rows.next_row().is_err());
    assert!(rows.finish().is_err());
}
