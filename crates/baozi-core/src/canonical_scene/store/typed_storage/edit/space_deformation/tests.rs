use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::canonical_scene::store::production::input::deformation::MorphTargetIdentity;
use crate::canonical_scene::store::typed_storage::deformation::{
    StoredInfluenceRows, StoredLogicalMorph, StoredMeshInstanceDeformation, StoredMorphDefinition,
    StoredMorphDelta, StoredMorphTarget, StoredMorphTargetIndex, StoredPrimitiveDeformation,
    StoredSkinIndex,
};
use crate::canonical_scene::store::typed_storage::{
    StoredLogicalMeshIndex, StoredNodeIndex, TextRange,
};
use crate::deform::SkinMatrixSpace;
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace};
use crate::space_conversion::TargetSpace;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(u64);

#[derive(Default)]
struct Control {
    completed: u64,
    strings: u64,
    stop: Option<u64>,
    panic: Option<u64>,
}

impl Control {
    fn execute<R>(&mut self, string: bool, action: impl FnOnce() -> R) -> Result<R, Interrupted> {
        if self.stop == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.panic == Some(self.completed) {
            // Avoid global panic-hook/output-capture allocations in the release probe.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let result = action();
        self.completed += 1;
        self.strings += u64::from(string);
        Ok(result)
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.execute(false, action)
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
            self.execute(true, || ())?;
        }
        self.execute(true, action)
    }
}

fn reflected() -> SpaceConversion {
    // Q(x,y,z) = (-x,-z,y), det(Q) = -1, s = 2.
    SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveZ,
            Axis::PositiveY,
            0.5,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap()
}

fn units(target_units: f64) -> SpaceConversion {
    SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            target_units,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap()
}

fn correction(matrix: Mat4) -> SkinMatrixSpaces {
    SkinMatrixSpaces::canonical().with_correction(
        SkinMatrixCorrection::new(
            SkinMatrixSpace::LogicalMeshLocalBind,
            SkinMatrixSpace::MeshInstanceLocal,
            matrix,
        )
        .unwrap(),
    )
}

fn singular() -> Mat4 {
    Mat4 {
        cols: [
            [0.0, -0.0, 0.0, -0.0],
            [2.0, 3.0, 4.0, 0.0],
            [-5.0, 6.0, 7.0, -0.0],
            [8.0, -9.0, 10.0, 1.0],
        ],
    }
}

fn singular_expected() -> Mat4 {
    Mat4 {
        cols: [
            [0.0, 0.0, 0.0, 0.0],
            [-5.0, 7.0, -6.0, 0.0],
            [-2.0, -4.0, 3.0, 0.0],
            [-16.0, -20.0, -18.0, 1.0],
        ],
    }
}

fn mirrored() -> Mat4 {
    Mat4 {
        cols: [
            [-2.0, -0.0, 0.0, -0.0],
            [0.5, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, -0.0],
            [1.0, 2.0, 3.0, 1.0],
        ],
    }
}

fn fixture() -> DeformationStorage {
    let mut correction_matrix = mirrored();
    correction_matrix.cols[3] = [4.0, -0.0, -2.0, 1.0];
    DeformationStorage {
        skins: vec![
            StoredSkin {
                name: Some(TextRange(TableRange::new(0, 4))),
                joints: TableRange::new(0, 1),
                inverse_bind_matrices: TableRange::new(0, 1),
                skeleton_root: Some(StoredNodeIndex(2)),
                matrix_spaces: correction(correction_matrix),
            },
            StoredSkin {
                name: Some(TextRange(TableRange::new(4, 0))),
                joints: TableRange::new(1, 1),
                inverse_bind_matrices: TableRange::new(1, 1),
                skeleton_root: None,
                matrix_spaces: SkinMatrixSpaces::canonical(),
            },
        ],
        logical_morphs: vec![
            StoredLogicalMorph {
                definitions: TableRange::new(0, 2),
                default_weights: TableRange::new(0, 2),
            },
            StoredLogicalMorph {
                definitions: TableRange::new(2, 0),
                default_weights: TableRange::new(2, 0),
            },
        ],
        morph_definitions: vec![
            StoredMorphDefinition {
                logical_mesh: StoredLogicalMeshIndex(0),
                target_ordinal: 0,
                stable_identity: MorphTargetIdentity::new(1),
                name: Some(TextRange(TableRange::new(4, 0))),
            },
            StoredMorphDefinition {
                logical_mesh: StoredLogicalMeshIndex(0),
                target_ordinal: 1,
                stable_identity: MorphTargetIdentity::new(0),
                name: Some(TextRange(TableRange::new(4, 2))),
            },
        ],
        primitives: vec![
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
                morph_targets: TableRange::new(2, 2),
            },
            StoredPrimitiveDeformation {
                influences: None,
                morph_targets: TableRange::new(4, 0),
            },
        ],
        morph_targets: vec![
            StoredMorphTarget {
                primitive: 0,
                target_ordinal: 0,
                deltas: TableRange::new(0, 3),
            },
            StoredMorphTarget {
                primitive: 0,
                target_ordinal: 1,
                deltas: TableRange::new(3, 1),
            },
            StoredMorphTarget {
                primitive: 1,
                target_ordinal: 0,
                deltas: TableRange::new(4, 1),
            },
            StoredMorphTarget {
                primitive: 1,
                target_ordinal: 1,
                deltas: TableRange::new(5, 0),
            },
        ],
        morph_deltas: vec![
            StoredMorphDelta {
                target: StoredMorphTargetIndex(0),
                semantic: MorphDeltaSemantic::Position,
                payload: StoredMorphDeltaPayload::Dense(TableRange::new(0, 9)),
            },
            StoredMorphDelta {
                target: StoredMorphTargetIndex(0),
                semantic: MorphDeltaSemantic::Normal,
                payload: StoredMorphDeltaPayload::Sparse {
                    logical_count: 3,
                    indices: TableRange::new(0, 1),
                    values: TableRange::new(9, 3),
                },
            },
            StoredMorphDelta {
                target: StoredMorphTargetIndex(0),
                semantic: MorphDeltaSemantic::Tangent,
                payload: StoredMorphDeltaPayload::Dense(TableRange::new(12, 9)),
            },
            StoredMorphDelta {
                target: StoredMorphTargetIndex(1),
                semantic: MorphDeltaSemantic::Position,
                payload: StoredMorphDeltaPayload::Sparse {
                    logical_count: 3,
                    indices: TableRange::new(1, 0),
                    values: TableRange::new(21, 0),
                },
            },
            StoredMorphDelta {
                target: StoredMorphTargetIndex(2),
                semantic: MorphDeltaSemantic::Position,
                payload: StoredMorphDeltaPayload::Dense(TableRange::new(21, 0)),
            },
        ],
        mesh_instances: vec![
            StoredMeshInstanceDeformation {
                skin: Some(StoredSkinIndex(0)),
                morph_weights: Some(TableRange::new(2, 2)),
            },
            StoredMeshInstanceDeformation {
                skin: Some(StoredSkinIndex(1)),
                morph_weights: None,
            },
            StoredMeshInstanceDeformation {
                skin: None,
                morph_weights: Some(TableRange::new(4, 0)),
            },
            StoredMeshInstanceDeformation {
                skin: None,
                morph_weights: None,
            },
        ],
        joints: vec![StoredNodeIndex(3), StoredNodeIndex(1)],
        inverse_bind_matrices: vec![singular(), mirrored()],
        names: b"skin\xCE\xBC".to_vec(),
        influence_vertex_offsets: vec![0, 2, 2, 3, 0],
        influence_joints: vec![0, 0, 0],
        influence_weights: vec![0.25, -0.0, 2.0],
        influence_source_orders: vec![1, 0, 0],
        morph_weights: vec![-0.0, -2.0, 1.25, -0.0],
        morph_values: vec![
            1.0,
            2.0,
            3.0,
            -0.0,
            0.0,
            -2.0,
            f32::from_bits(1),
            -0.0,
            0.0, // Position
            -0.0,
            0.0,
            0.0, // sparse explicit zero Normal
            4.0,
            5.0,
            6.0,
            2.0,
            -3.0,
            0.0,
            -0.0,
            -0.0,
            0.0, // xyz Tangent
        ],
        morph_sparse_indices: vec![1],
    }
}

fn assert_float_bits(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    for (&actual, &expected) in actual.iter().zip(expected) {
        assert_eq!(actual.to_bits(), expected.to_bits());
    }
}

fn assert_matrix_bits(actual: Mat4, expected: Mat4) {
    assert_eq!(
        actual.cols.map(|column| column.map(f32::to_bits)),
        expected.cols.map(|column| column.map(f32::to_bits)),
    );
}

#[test]
fn reflection_units_and_axis_exchange_preserve_all_seventeen_buffers_and_exact_work() {
    let source = fixture();
    let mut preflight = Control::default();
    let plan = DeformationSpacePlan::try_new(&source, reflected(), &mut preflight).unwrap();
    assert_eq!(preflight.completed, 16); // 2 skins + 2 binds + 5 delta rows + 7 xyz tuples.
    assert_eq!(preflight.strings, 0);
    assert!(plan.changes_storage());
    assert_eq!(plan.name_bytes(), 6);
    assert_eq!(
        plan.capacities().unwrap().map(|p| p.desired_capacity()),
        [2, 2, 2, 3, 4, 5, 4, 2, 2, 6, 5, 3, 3, 3, 4, 21, 1],
    );
    let mut build = Control::default();
    let mut built = None;
    let observed = allocation_counter::measure(|| {
        built = Some(plan.materialize(&mut build).unwrap());
    });
    let (output, bytes) = built.unwrap();
    assert_eq!(bytes, u64::try_from(observed.bytes_current).unwrap());

    assert_eq!(build.completed, 72);
    assert_eq!(build.strings, 6);
    assert_matrix_bits(output.inverse_bind_matrices[0], singular_expected());
    assert_matrix_bits(
        output.inverse_bind_matrices[1],
        Mat4 {
            cols: [
                [-2.0, 0.0, 0.0, 0.0],
                [0.0, 4.0, -0.0, 0.0],
                [-0.5, -0.0, 3.0, 0.0],
                [-2.0, -6.0, 4.0, 1.0],
            ],
        },
    );
    let correction = output.skins[0].matrix_spaces.correction().unwrap();
    assert_eq!(correction.from(), SkinMatrixSpace::LogicalMeshLocalBind);
    assert_eq!(correction.to(), SkinMatrixSpace::MeshInstanceLocal);
    assert_matrix_bits(
        correction.matrix(),
        Mat4 {
            cols: [
                [-2.0, 0.0, 0.0, 0.0],
                [0.0, 4.0, -0.0, 0.0],
                [-0.5, -0.0, 3.0, 0.0],
                [-8.0, 4.0, -0.0, 1.0],
            ],
        },
    );
    assert!(output.skins[1].matrix_spaces.correction().is_none());
    assert_float_bits(
        &output.morph_values,
        &[
            -2.0,
            -6.0,
            4.0,
            0.0,
            4.0,
            0.0,
            -f32::from_bits(2),
            -0.0,
            -0.0,
            0.0,
            -0.0,
            0.0,
            -4.0,
            -6.0,
            5.0,
            -2.0,
            -0.0,
            -3.0,
            0.0,
            -0.0,
            -0.0,
        ],
    );
    assert_eq!(output.joints, source.joints);
    assert_eq!(output.names, source.names);
    assert_eq!(
        output.influence_vertex_offsets,
        source.influence_vertex_offsets
    );
    assert_eq!(output.influence_joints, source.influence_joints);
    assert_eq!(
        output.influence_source_orders,
        source.influence_source_orders
    );
    assert_float_bits(&output.influence_weights, &[0.25, -0.0, 2.0]);
    assert_float_bits(&output.morph_weights, &[-0.0, -2.0, 1.25, -0.0]);
    assert_eq!(output.morph_sparse_indices, [1]);
    assert!(matches!(output.morph_deltas[1].payload,
        StoredMorphDeltaPayload::Sparse { logical_count: 3, indices, values }
            if indices == TableRange::new(0, 1) && values == TableRange::new(9, 3)));
    assert!(matches!(output.morph_deltas[3].payload,
        StoredMorphDeltaPayload::Sparse { logical_count: 3, indices, values }
            if indices == TableRange::new(1, 0) && values == TableRange::new(21, 0)));
    assert!(matches!(output.morph_deltas[4].payload,
        StoredMorphDeltaPayload::Dense(values) if values == TableRange::new(21, 0)));
    assert!(output.morph_targets[3].deltas.is_empty());
    assert!(
        output.primitives[1]
            .influences
            .unwrap()
            .influences
            .is_empty()
    );
    assert!(output.primitives[2].influences.is_none());
    assert_eq!(
        output.mesh_instances[2].morph_weights,
        Some(TableRange::new(4, 0))
    );
    assert!(output.mesh_instances[3].morph_weights.is_none());
    assert_eq!(
        DeformationStorageShape::for_storage(&output).unwrap(),
        DeformationStorageShape::for_storage(&source).unwrap(),
    );
    assert_matrix_bits(source.inverse_bind_matrices[0], singular());
    assert_float_bits(&source.morph_values[..3], &[1.0, 2.0, 3.0]);
}

#[test]
fn a_singular_inline_correction_is_converted_without_decomposition_or_inversion() {
    let mut source = fixture();
    source.skins[0].matrix_spaces = correction(singular());
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    let output = plan.materialize(&mut Control::default()).unwrap().0;
    let matrix = output.skins[0].matrix_spaces.correction().unwrap().matrix();
    assert!(matrix.is_finite() && matrix.is_affine());
    assert_matrix_bits(matrix, singular_expected());
}

#[test]
fn identity_and_winding_only_are_bit_exact_and_planning_allocates_no_cache() {
    let source = fixture();
    let winding = SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            1.0,
            FrontFaceWinding::Clockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap();
    for conversion in [units(1.0), winding] {
        let mut plan = None;
        let allocations = allocation_counter::measure(|| {
            plan = Some(
                DeformationSpacePlan::try_new(&source, conversion, &mut Control::default())
                    .unwrap(),
            );
        });
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
        let plan = plan.unwrap();
        assert!(!plan.changes_storage());
        let output = plan.materialize(&mut Control::default()).unwrap().0;
        assert_float_bits(&output.morph_values, &source.morph_values);
        assert_float_bits(&output.morph_weights, &source.morph_weights);
        assert_eq!(output.joints, source.joints);
        assert_matrix_bits(output.inverse_bind_matrices[0], singular());
    }
}

fn vectors(semantic: MorphDeltaSemantic, values: Vec<f32>) -> DeformationStorage {
    let length = values.len();
    DeformationStorage {
        skins: Vec::new(),
        logical_morphs: vec![StoredLogicalMorph {
            definitions: TableRange::new(0, 1),
            default_weights: TableRange::new(0, 1),
        }],
        morph_definitions: vec![StoredMorphDefinition {
            logical_mesh: StoredLogicalMeshIndex(0),
            target_ordinal: 0,
            stable_identity: MorphTargetIdentity::new(0),
            name: None,
        }],
        primitives: vec![StoredPrimitiveDeformation {
            influences: None,
            morph_targets: TableRange::new(0, 1),
        }],
        morph_targets: vec![StoredMorphTarget {
            primitive: 0,
            target_ordinal: 0,
            deltas: TableRange::new(0, 1),
        }],
        morph_deltas: vec![StoredMorphDelta {
            target: StoredMorphTargetIndex(0),
            semantic,
            payload: StoredMorphDeltaPayload::Dense(TableRange::new(0, length)),
        }],
        mesh_instances: Vec::new(),
        joints: Vec::new(),
        inverse_bind_matrices: Vec::new(),
        names: Vec::new(),
        influence_vertex_offsets: Vec::new(),
        influence_joints: Vec::new(),
        influence_weights: Vec::new(),
        influence_source_orders: Vec::new(),
        morph_weights: vec![-2.0],
        morph_values: values,
        morph_sparse_indices: Vec::new(),
    }
}

#[test]
fn normal_and_three_lane_tangent_ignore_units_and_keep_authored_magnitudes() {
    for semantic in [MorphDeltaSemantic::Normal, MorphDeltaSemantic::Tangent] {
        let source = vectors(semantic, vec![f32::MAX, f32::from_bits(1), -0.0]);
        for target_units in [1.0e-300, 1.0e300] {
            let plan = DeformationSpacePlan::try_new(
                &source,
                units(target_units),
                &mut Control::default(),
            )
            .unwrap();
            assert!(!plan.changes_storage());
            let output = plan.materialize(&mut Control::default()).unwrap().0;
            assert_float_bits(&output.morph_values, &[f32::MAX, f32::from_bits(1), -0.0]);
        }
        let plan =
            DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
        let output = plan.materialize(&mut Control::default()).unwrap().0;
        assert_float_bits(&output.morph_values, &[-f32::MAX, 0.0, f32::from_bits(1)]);
        assert_float_bits(&output.morph_weights, &[-2.0]);
    }
}

#[test]
fn change_detection_includes_signed_zero_but_not_empty_or_unaffected_payloads() {
    let source = vectors(MorphDeltaSemantic::Normal, vec![0.0, 0.0, 0.0]);
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    assert!(plan.changes_storage());
    let output = plan.materialize(&mut Control::default()).unwrap().0;
    assert_float_bits(&output.morph_values, &[-0.0, -0.0, 0.0]);

    let mut source = vectors(MorphDeltaSemantic::Position, Vec::new());
    source.morph_deltas[0].payload = StoredMorphDeltaPayload::Sparse {
        logical_count: 0,
        indices: TableRange::new(0, 0),
        values: TableRange::new(0, 0),
    };
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    assert!(!plan.changes_storage());
    let output = plan.materialize(&mut Control::default()).unwrap().0;
    assert!(matches!(
        output.morph_deltas[0].payload,
        StoredMorphDeltaPayload::Sparse { .. }
    ));
}

#[test]
fn numeric_errors_name_the_correction_bind_or_explicit_delta_tuple_without_owner_search() {
    for (value, conversion, expected) in [
        (
            f32::MAX,
            units(0.5),
            NumericConversionError::NonFiniteOutput,
        ),
        (
            f32::from_bits(1),
            units(2.0),
            NumericConversionError::UnderflowToZero,
        ),
    ] {
        let mut source = fixture();
        let mut matrix = mirrored();
        matrix.cols[3][0] = value;
        source.skins[1].matrix_spaces = correction(matrix);
        assert!(matches!(
            DeformationSpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(DeformationSpacePlanError::Numeric {
                location: DeformationSpaceNumericLocation::SkinCorrection { skin: 1 },
                source,
            }) if source == expected
        ));
        let mut source = fixture();
        source.inverse_bind_matrices[1].cols[3][1] = value;
        assert!(matches!(
            DeformationSpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(DeformationSpacePlanError::Numeric {
                location: DeformationSpaceNumericLocation::InverseBind { matrix: 1 },
                source,
            }) if source == expected
        ));
        let source = vectors(
            MorphDeltaSemantic::Position,
            vec![0.0, 0.0, 0.0, 1.0, value, 2.0],
        );
        assert!(matches!(
            DeformationSpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(DeformationSpacePlanError::Numeric {
                location: DeformationSpaceNumericLocation::MorphDelta { delta: 0, tuple: 1 },
                source,
            }) if source == expected
        ));
    }
    let mut source = vectors(
        MorphDeltaSemantic::Position,
        vec![0.0, 0.0, 0.0, f32::MAX, 0.0, 0.0],
    );
    source.morph_deltas[0].payload = StoredMorphDeltaPayload::Sparse {
        logical_count: 20,
        indices: TableRange::new(0, 2),
        values: TableRange::new(0, 6),
    };
    source.morph_sparse_indices = vec![3, 17];
    assert!(matches!(
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()),
        Err(DeformationSpacePlanError::Numeric {
            location: DeformationSpaceNumericLocation::MorphDelta { delta: 0, tuple: 1 },
            ..
        })
    ));
    // Change detection must continue preflight after the first changed tuple.
    let source = vectors(
        MorphDeltaSemantic::Position,
        vec![1.0, 2.0, 3.0, f32::MAX, 0.0, 0.0],
    );
    assert!(matches!(
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()),
        Err(DeformationSpacePlanError::Numeric {
            location: DeformationSpaceNumericLocation::MorphDelta { delta: 0, tuple: 1 },
            ..
        })
    ));
}

#[test]
fn shape_and_compact_value_coverage_use_the_production_factory_and_checked_ranges() {
    let mut source = fixture();
    source.influence_weights.pop();
    let mut control = Control::default();
    assert!(matches!(
        DeformationSpacePlan::try_new(&source, reflected(), &mut control),
        Err(DeformationSpacePlanError::Plan(
            StorePlanError::InvalidStorageShape
        ))
    ));
    assert_eq!(control.completed, 0);
    for mutate in [
        (|s: &mut DeformationStorage| s.morph_values.extend_from_slice(&[0.0; 3]))
            as fn(&mut DeformationStorage),
        |s| s.morph_deltas[0].payload = StoredMorphDeltaPayload::Dense(TableRange::new(1, 9)),
        |s| s.morph_deltas[0].payload = StoredMorphDeltaPayload::Dense(TableRange::new(0, 8)),
        |s| {
            s.morph_deltas[1].payload = StoredMorphDeltaPayload::Sparse {
                logical_count: 3,
                indices: TableRange::new(0, 0),
                values: TableRange::new(9, 3),
            }
        },
    ] {
        let mut source = fixture();
        mutate(&mut source);
        assert!(matches!(
            DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()),
            Err(DeformationSpacePlanError::Invariant)
        ));
    }
}

#[test]
fn every_preflight_action_is_interruptible() {
    let source = fixture();
    let mut planning = Control::default();
    DeformationSpacePlan::try_new(&source, reflected(), &mut planning).unwrap();
    for before in 0..planning.completed {
        let mut control = Control {
            stop: Some(before),
            ..Control::default()
        };
        assert!(matches!(
            DeformationSpacePlan::try_new(&source, reflected(), &mut control),
            Err(DeformationSpacePlanError::Control(Interrupted(value))) if value == before
        ));
        assert_eq!(control.completed, before);
    }
}

#[test]
fn materialization_releases_all_partial_buffers_at_every_cancellation_and_unwind_prefix() {
    let source = fixture();
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    let mut completed = Control::default();
    plan.materialize(&mut completed).unwrap();
    for before in 0..completed.completed {
        let mut control = Control {
            stop: Some(before),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(matches!(
                plan.materialize(&mut control),
                Err(TypedStorageBuildError::Control(Interrupted(value))) if value == before
            ));
        });
        assert_eq!(control.completed, before);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);

        let mut control = Control {
            panic: Some(before),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            let result = catch_unwind(AssertUnwindSafe(|| plan.materialize(&mut control)));
            assert!(result.is_err());
            drop(result);
        });
        assert_eq!(control.completed, before);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
    assert_matrix_bits(source.inverse_bind_matrices[0], singular());
    assert_float_bits(&source.morph_values[..3], &[1.0, 2.0, 3.0]);
    assert_eq!(source.names, b"skin\xCE\xBC");
}

#[test]
fn converted_values_are_qualified_inside_real_writes_and_numeric_failures_release_buffers() {
    type Mutation = fn(&mut DeformationStorage);
    let cases: &[(&str, Mutation)] = &[
        ("inverse-bind nonfinite", |source| {
            source.inverse_bind_matrices[1].cols[3][1] = f32::NAN;
        }),
        ("inverse-bind projective row", |source| {
            source.inverse_bind_matrices[1].cols[0][3] = 0.5;
        }),
        ("inverse-bind homogeneous coordinate", |source| {
            source.inverse_bind_matrices[1].cols[3][3] = 2.0;
        }),
        ("inline correction nonfinite", |source| {
            let mut correction = source.skins[0].matrix_spaces.correction().unwrap();
            let mut matrix = correction.matrix();
            matrix.cols[0][0] = f32::INFINITY;
            correction.corrupt_matrix_for_test(matrix);
            source.skins[0].matrix_spaces =
                source.skins[0].matrix_spaces.with_correction(correction);
        }),
        ("inline correction projective row", |source| {
            let mut correction = source.skins[0].matrix_spaces.correction().unwrap();
            let mut matrix = correction.matrix();
            matrix.cols[2][3] = -0.25;
            correction.corrupt_matrix_for_test(matrix);
            source.skins[0].matrix_spaces =
                source.skins[0].matrix_spaces.with_correction(correction);
        }),
        ("converted position overflow", |source| {
            source.morph_values[6] = f32::MAX;
        }),
        ("converted tangent nonfinite", |source| {
            source.morph_values[20] = f32::NAN;
        }),
    ];
    let source = fixture();
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    let mut completed = Control::default();
    plan.materialize(&mut completed).unwrap();
    for &(name, mutate) in cases {
        let mut unqualified = fixture();
        mutate(&mut unqualified);
        // Only tests can replace the private immutable source. This isolates write qualification
        // from preflight; production binds both passes to the same accepted source borrow.
        let write = DeformationSpacePlan {
            source: &unqualified,
            ..plan
        };
        let mut control = Control::default();
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(
                    write.materialize(&mut control),
                    Err(TypedStorageBuildError::Invariant)
                ),
                "{name}"
            );
        });
        assert!(
            control.completed > 0 && control.completed <= completed.completed,
            "{name}"
        );
        assert_eq!(allocations.count_current, 0, "{name}");
        assert_eq!(allocations.bytes_current, 0, "{name}");
    }
    assert_matrix_bits(source.inverse_bind_matrices[0], singular());
    assert_float_bits(&source.morph_values[..3], &[1.0, 2.0, 3.0]);
}

#[test]
fn successful_build_owns_exactly_the_seventeen_nonempty_buffers() {
    let source = fixture();
    let plan =
        DeformationSpacePlan::try_new(&source, reflected(), &mut Control::default()).unwrap();
    let allocations = allocation_counter::measure(|| {
        let output = plan.materialize(&mut Control::default()).unwrap().0;
        drop(output);
    });
    assert_eq!(allocations.count_total, 17);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn empty_storage_needs_no_work_or_allocations_and_can_be_shared() {
    let mut source = vectors(MorphDeltaSemantic::Position, Vec::new());
    source.logical_morphs.clear();
    source.morph_definitions.clear();
    source.primitives.clear();
    source.morph_targets.clear();
    source.morph_deltas.clear();
    source.morph_weights.clear();
    let mut control = Control::default();
    let plan = DeformationSpacePlan::try_new(&source, reflected(), &mut control).unwrap();
    assert_eq!(control.completed, 0);
    assert_eq!(plan.name_bytes(), 0);
    assert!(!plan.changes_storage());
    let allocations = allocation_counter::measure(|| {
        let output = plan.materialize(&mut control).unwrap().0;
        assert!(output.skins.is_empty());
        assert!(output.morph_values.is_empty());
        drop(output);
    });
    assert_eq!(control.completed, 0);
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
}
