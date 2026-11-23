use std::convert::Infallible;

use super::{
    Action, Buffer, Error, Input, Mode, PositionSource, VertexIds, WorkEvent, Workspace,
    face_cross, generate, unit,
};
use crate::precision::Estimate3;

fn cross_slot(value: f64) -> Estimate3 {
    Estimate3 {
        value: [value; 3],
        abs_error: [0.0; 3],
    }
}

fn record_event(events: &mut Vec<WorkEvent>, event: WorkEvent) {
    match event {
        WorkEvent::Begin(_) | WorkEvent::Checkpoint => {
            assert!(
                !matches!(events.last(), Some(WorkEvent::Begin(_))),
                "nested work event"
            );
        }
        WorkEvent::Complete => {
            assert!(
                matches!(events.last(), Some(WorkEvent::Begin(_))),
                "no active action"
            );
        }
    }
    events.push(event);
}

const POSITIONS: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
];
const IDS: [u32; 6] = [0, 1, 2, 0, 3, 1];
const Z: [f32; 3] = [0.0, 0.0, 1.0];
const Y: [f32; 3] = [0.0, 1.0, 0.0];
const YZ: [f32; 3] = [
    0.0,
    std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
];

fn indexed<'a>(positions: &'a [[f32; 3]], ids: &'a [u32], groups: Option<&'a [u32]>) -> Input<'a> {
    Input {
        positions,
        vertex_ids: VertexIds::Indexed(ids),
        smoothing_groups: groups,
    }
}

fn run_direct<E>(
    input: Input<'_, impl PositionSource>,
    mut output: super::Output<'_>,
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<baozi_core::AttributeDomain, Error<E>> {
    use super::direct::{self, Finish, VertexSum};

    let mut states = vec![VertexSum::default(); input.positions.len()];
    match direct::generate_into(input, &mut states, &mut output, &mut control)? {
        Finish::Complete(domain) => Ok(domain),
        Finish::Replay(pending) => {
            let mut order = vec![u32::MAX; input.corner_count()];
            let mut ends = vec![u32::MAX; states.len()];
            direct::replay_into(
                input,
                &mut states,
                &mut output,
                pending,
                &mut order,
                &mut ends,
                &mut control,
            )
        }
    }
}

fn run(input: Input<'_>, mode: Mode) -> Result<Vec<[f32; 3]>, Error<Infallible>> {
    let corners = input.corner_count();
    let direct_candidate = super::direct::candidate(input, mode);
    if direct_candidate && super::direct::eligible(input, &mut |_| Ok::<_, Infallible>(()))? {
        let mut output = vec![[f32::NAN; 3]; input.positions.len()];
        run_direct(input, super::Output::F32(&mut output), |_| Ok(()))?;
        return Ok((0..corners)
            .map(|corner| output[input.vertex(corner)])
            .collect());
    }
    let grouping = input.needs_grouping(mode);
    let mut output = vec![[f32::NAN; 3]; if grouping { corners } else { corners / 3 }];
    let mut order = vec![u32::MAX; if grouping { corners } else { 0 }];
    let mut cursors = vec![
        u32::MAX;
        if usize::BITS == 32 && direct_candidate {
            0
        } else {
            input.vertex_cursor_count(mode)
        }
    ];
    let mut crosses = vec![cross_slot(f64::NAN); if grouping { corners / 3 } else { 0 }];
    generate(
        input,
        mode,
        &mut output,
        Workspace {
            corner_order: &mut order,
            vertex_cursors: (!cursors.is_empty()).then_some(cursors.as_mut_slice()),
            face_crosses: &mut crosses,
        },
        |_| Ok::<(), Infallible>(()),
    )?;
    Ok(output)
}

fn assert_normal(actual: [f32; 3], expected: [f32; 3]) {
    for axis in 0..3 {
        assert!(actual[axis].is_finite(), "{actual:?}");
        assert!(
            (actual[axis] - expected[axis]).abs() < 2.0e-6,
            "normal {actual:?}, expected {expected:?}"
        );
    }
    let length_squared: f64 = actual.iter().map(|&v| f64::from(v).powi(2)).sum();
    assert!((length_squared - 1.0).abs() < 2.0e-6, "{actual:?}");
}

fn assert_normals(actual: &[[f32; 3]], expected: &[[f32; 3]]) {
    assert_eq!(actual.len(), expected.len());
    for (&actual, &expected) in actual.iter().zip(expected) {
        assert_normal(actual, expected);
    }
}

#[test]
fn smooth_replay_keeps_the_small_component_sign_under_face_reordering() {
    let h = 2.0_f32.powi(-53);
    let k = 5.0 * 2.0_f32.powi(-52);
    let large = 2.0_f32.powi(54);
    let positions = [
        [0.0; 3],
        [1.0, 1.0, -k],
        [h, 1.0, -k * h],
        [2.0 * h, 1.0, -2.0 * k * h],
        [h / 2.0, 0.0, -k * h / 2.0],
        [0.0, large, 0.0],
        [large, 2.0 * large, -k * large],
    ];
    let faces = [[0, 1, 5], [0, 6, 1], [0, 1, 2], [0, 3, 1], [0, 1, 4]];
    for order in [[0, 1, 2, 3, 4], [0, 2, 1, 3, 4]] {
        let indices = order.map(|face| faces[face]);
        let indices = indices.as_flattened();
        let rows = run(indexed(&positions, indices, None), Mode::Smooth).unwrap();
        // The exact area sum at vertices 0 and 1 is (k*h/2, 0, h/2).
        for (&vertex, row) in indices.iter().zip(rows) {
            if vertex < 2 {
                assert_eq!(row, [k, 0.0, 1.0], "face order {order:?}");
            }
        }
    }
}

#[test]
fn winding_controls_flat_and_smooth_orientation() {
    let positions = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 1.0]];
    let forward = [0, 1, 2];
    let reverse = [0, 2, 1];
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for (ids, expected) in [
        (&forward, [0.0, -diagonal, diagonal]),
        (&reverse, [0.0, diagonal, -diagonal]),
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            let normals = run(indexed(&positions, ids, None), mode).unwrap();
            assert_normals(&normals, &[expected]);
        }
    }
}

#[test]
fn flat_and_smooth_differ_at_a_shared_fold() {
    let input = indexed(&POSITIONS, &IDS, None);
    assert_normals(&run(input, Mode::Flat).unwrap(), &[Z, Y]);
    assert_normals(&run(input, Mode::Smooth).unwrap(), &[YZ, YZ, Z, YZ, Y, YZ]);
}

#[test]
fn smooth_normals_weight_unnormalized_face_areas() {
    let mut positions = POSITIONS;
    positions[3][2] = 2.0;
    let shared = [0.0, 2.0 / 5.0_f32.sqrt(), 1.0 / 5.0_f32.sqrt()];
    assert_normals(
        &run(indexed(&positions, &IDS, None), Mode::Smooth).unwrap(),
        &[shared, shared, Z, shared, Y, shared],
    );
}

#[test]
fn group_zero_is_hard_even_between_two_zero_group_faces() {
    assert_normals(
        &run(indexed(&POSITIONS, &IDS, Some(&[0, 0])), Mode::Smooth).unwrap(),
        &[Z, Z, Z, Y, Y, Y],
    );
}

#[test]
fn equal_nonzero_groups_smooth_shared_identities() {
    for group in [1, 7, u32::MAX] {
        assert_normals(
            &run(
                indexed(&POSITIONS, &IDS, Some(&[group, group])),
                Mode::Smooth,
            )
            .unwrap(),
            &[YZ, YZ, Z, YZ, Y, YZ],
        );
    }
}

#[test]
fn differing_groups_and_mixed_hard_groups_do_not_mix() {
    for groups in [[7, 9], [0, 7], [7, 0], [1, u32::MAX]] {
        assert_normals(
            &run(indexed(&POSITIONS, &IDS, Some(&groups)), Mode::Smooth).unwrap(),
            &[Z, Z, Z, Y, Y, Y],
        );
    }
}

#[test]
fn interleaved_faces_merge_only_the_same_group_and_vertex() {
    let ids = [0, 1, 2, 0, 3, 1, 0, 2, 3];
    let x = [1.0, 0.0, 0.0];
    let xz = [
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    assert_normals(
        &run(indexed(&POSITIONS, &ids, Some(&[5, 6, 5])), Mode::Smooth).unwrap(),
        &[xz, Z, xz, Y, Y, Y, xz, xz, x],
    );
}

#[test]
fn a_corner_uv_seam_keeps_shared_vertex_normal_smoothing() {
    // These two faces have distinct Corner UVs at the same vertex identities.
    let corner_uvs = [
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        [0.5, 0.5],
        [1.0, 1.0],
        [0.0, 0.5],
    ];
    assert_eq!(IDS[0], IDS[3]);
    assert_eq!(IDS[1], IDS[5]);
    assert_ne!(corner_uvs[0], corner_uvs[3]);
    assert_ne!(corner_uvs[1], corner_uvs[5]);
    let normals = run(indexed(&POSITIONS, &IDS, None), Mode::Smooth).unwrap();
    assert_normal(normals[0], YZ);
    assert_normal(normals[3], YZ);
    assert_normal(normals[1], YZ);
    assert_normal(normals[5], YZ);
}

#[test]
fn coincident_positions_with_different_ids_are_not_welded() {
    let positions = [
        POSITIONS[0],
        POSITIONS[1],
        POSITIONS[2],
        POSITIONS[0],
        POSITIONS[3],
        POSITIONS[1],
    ];
    let ids = [0, 1, 2, 3, 4, 5];
    assert_eq!(positions[0], positions[3]);
    assert_normals(
        &run(indexed(&positions, &ids, None), Mode::Smooth).unwrap(),
        &[Z, Z, Z, Y, Y, Y],
    );
}

#[test]
fn nonindexed_corners_have_distinct_vertex_identity() {
    let positions = [
        POSITIONS[0],
        POSITIONS[1],
        POSITIONS[2],
        POSITIONS[0],
        POSITIONS[3],
        POSITIONS[1],
    ];
    for groups in [
        None,
        Some([7, 7].as_slice()),
        Some([0, 0].as_slice()),
        Some([0, 7].as_slice()),
        Some([7, 0].as_slice()),
        Some([7, 9].as_slice()),
    ] {
        let input = Input {
            positions: positions.as_slice(),
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: groups,
        };
        for mode in [Mode::Flat, Mode::Smooth] {
            assert_normals(&run(input, mode).unwrap(), &[Z, Y]);
        }
    }
}

#[test]
fn ungrouped_smooth_keeps_analytic_normals_across_source_and_output_widths() {
    use baozi_core::AttributeData;

    let narrow = [
        -0.0_f32, 0.0, -0.0, 2.0, 0.0, 0.0, 0.0, 3.0, 4.0, -0.0, 0.0, -0.0, 0.0, 0.0, 3.0, 4.0,
        0.0, 0.0,
    ];
    let wide = narrow.map(f64::from);
    let sparse_narrow = [
        2.0_f32, 0.0, 0.0, 0.0, 3.0, 4.0, 0.0, 0.0, 3.0, 4.0, 0.0, 0.0,
    ];
    let sparse_wide = sparse_narrow.map(f64::from);
    for data in [
        AttributeData::DenseF32 {
            lanes: 3,
            values: &narrow,
        },
        AttributeData::DenseF64 {
            lanes: 3,
            values: &wide,
        },
        AttributeData::SparseF32 {
            lanes: 3,
            logical_count: 6,
            indices: &[1, 2, 4, 5],
            values: &sparse_narrow,
            default: &[-0.0, 0.0, -0.0],
        },
        AttributeData::SparseF64 {
            lanes: 3,
            logical_count: 6,
            indices: &[1, 2, 4, 5],
            values: &sparse_wide,
            default: &[-0.0, 0.0, -0.0],
        },
    ] {
        let positions = super::BoundPositions { count: 6, data };
        for (vertex_ids, sign) in [
            (VertexIds::NonIndexed, 1.0),
            (VertexIds::Indexed(&[0, 1, 2]), 1.0),
            (VertexIds::Indexed(&[1, 2, 0]), 1.0),
            (VertexIds::Indexed(&[2, 0, 1]), 1.0),
            (VertexIds::Indexed(&[0, 2, 1]), -1.0),
            (VertexIds::Indexed(&[2, 1, 0]), -1.0),
            (VertexIds::Indexed(&[1, 0, 2]), -1.0),
        ] {
            for groups in [
                None,
                Some([0, 0].as_slice()),
                Some([0, 7].as_slice()),
                Some([7, 0].as_slice()),
                Some([7, 7].as_slice()),
                Some([7, 9].as_slice()),
            ] {
                let corners = match vertex_ids {
                    VertexIds::NonIndexed => 6,
                    VertexIds::Indexed(_) => 3,
                };
                let input = Input {
                    positions,
                    vertex_ids,
                    smoothing_groups: groups.map(|groups| &groups[..corners / 3]),
                };
                assert!(!input.needs_grouping(Mode::Smooth));
                assert_eq!(input.vertex_cursor_count(Mode::Smooth), 0);
                assert!(!super::direct::candidate(input, Mode::Smooth));
                let faces = corners / 3;
                for wide_output in [false, true] {
                    let mut narrow_output = [[73.0_f32; 3]; 2];
                    let mut wide_values = [[73.0_f64; 3]; 2];
                    let mut events = Vec::new();
                    super::generate_into(
                        input,
                        Mode::Smooth,
                        if wide_output {
                            super::Output::F64(&mut wide_values[..faces])
                        } else {
                            super::Output::F32(&mut narrow_output[..faces])
                        },
                        Workspace {
                            corner_order: &mut [],
                            vertex_cursors: Some(&mut []),
                            face_crosses: &mut [],
                        },
                        |event| {
                            record_event(&mut events, event);
                            Ok::<_, Infallible>(())
                        },
                    )
                    .unwrap();
                    for face in 0..faces {
                        let expected = if face == 0 {
                            [0.0, -0.8 * sign, 0.6 * sign]
                        } else {
                            [0.0, 1.0, 0.0]
                        };
                        if wide_output {
                            assert_eq!(
                                wide_values[face].map(f64::to_bits),
                                expected.map(f64::to_bits)
                            );
                        } else {
                            assert_eq!(
                                narrow_output[face].map(f32::to_bits),
                                expected.map(|value| (value as f32).to_bits())
                            );
                        }
                    }
                    let mut expected_events = vec![WorkEvent::Checkpoint];
                    if positions.is_f64() {
                        expected_events.extend([
                            WorkEvent::Begin(if positions.is_sparse() {
                                Action::StoredPositionMagnitude
                            } else {
                                Action::PositionMagnitude { sparse: false }
                            }),
                            WorkEvent::Complete,
                            WorkEvent::Begin(Action::PrimitiveScale),
                            WorkEvent::Complete,
                        ]);
                    }
                    expected_events.extend([
                        WorkEvent::Checkpoint,
                        WorkEvent::Begin(Action::FaceEvaluate {
                            sparse: positions.is_sparse(),
                            wide: positions.is_f64(),
                            emit: true,
                        }),
                        WorkEvent::Complete,
                        WorkEvent::Checkpoint,
                    ]);
                    assert_eq!(events, expected_events);
                }
            }
        }
    }
}

#[test]
fn ungrouped_f32_sources_keep_exact_product_arithmetic_with_f64_output() {
    let epsilon = f32::from_bits(1);
    let positions = [
        [1.0, 1.0, -0.0],
        [epsilon, 0.0, epsilon],
        [0.0, epsilon, 0.0],
    ];
    let expected = [
        1.0 / 6.0_f64.sqrt(),
        -1.0 / 6.0_f64.sqrt(),
        -2.0 / 6.0_f64.sqrt(),
    ];
    for vertex_ids in [VertexIds::NonIndexed, VertexIds::Indexed(&[2, 0, 1])] {
        let mut output = [[73.0_f64; 3]; 1];
        super::generate_into(
            Input {
                positions: positions.as_slice(),
                vertex_ids,
                smoothing_groups: Some(&[0]),
            },
            Mode::Smooth,
            super::Output::F64(&mut output),
            Workspace {
                corner_order: &mut [],
                vertex_cursors: None,
                face_crosses: &mut [],
            },
            |_| Ok::<_, Infallible>(()),
        )
        .unwrap();
        for normal in output {
            for axis in 0..3 {
                assert!(
                    (normal[axis] - expected[axis]).abs() <= 8.0 * f64::EPSILON,
                    "{normal:?}, expected {expected:?}"
                );
            }
        }
    }
}

#[test]
fn ungrouped_later_degeneracy_keeps_source_errors_and_completion_priority() {
    use baozi_core::AttributeData;

    let narrow = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0,
        0.0,
    ];
    let wide = narrow.map(f64::from);
    for data in [
        AttributeData::DenseF32 {
            lanes: 3,
            values: &narrow,
        },
        AttributeData::DenseF64 {
            lanes: 3,
            values: &wide,
        },
    ] {
        let positions = super::BoundPositions { count: 6, data };
        for groups in [None, Some([0, 0].as_slice()), Some([7, 0].as_slice())] {
            for wide_output in [false, true] {
                for reject_completion in [false, true] {
                    let mut narrow_output = [[73.0_f32; 3]; 2];
                    let mut wide_values = [[73.0_f64; 3]; 2];
                    let mut active = None;
                    let mut events = Vec::new();
                    let result = super::generate_into(
                        Input {
                            positions,
                            vertex_ids: VertexIds::NonIndexed,
                            smoothing_groups: groups,
                        },
                        Mode::Smooth,
                        if wide_output {
                            super::Output::F64(&mut wide_values)
                        } else {
                            super::Output::F32(&mut narrow_output)
                        },
                        Workspace {
                            corner_order: &mut [],
                            vertex_cursors: None,
                            face_crosses: &mut [],
                        },
                        |event| {
                            record_event(&mut events, event);
                            match event {
                                WorkEvent::Begin(action) => active = Some(action),
                                WorkEvent::Complete => {
                                    if matches!(active.take(), Some(Action::FaceEvaluate { .. }))
                                        && reject_completion
                                    {
                                        return Err("face completion rejected");
                                    }
                                }
                                WorkEvent::Checkpoint => assert!(active.is_none()),
                            }
                            Ok(())
                        },
                    );
                    assert_eq!(
                        result,
                        Err(if reject_completion {
                            Error::Control("face completion rejected")
                        } else if positions.is_f64() {
                            Error::Numerical {
                                face: 1,
                                issue: crate::GeometryNumericIssue::ExactDegenerateFace,
                            }
                        } else {
                            Error::DegenerateFace { face: 1 }
                        })
                    );
                    assert_eq!(events.last(), Some(&WorkEvent::Complete));
                    assert_eq!(
                        events
                            .iter()
                            .filter(|event| {
                                matches!(
                                    event,
                                    WorkEvent::Begin(Action::FaceEvaluate { emit: true, .. })
                                )
                            })
                            .count(),
                        1
                    );
                    if wide_output {
                        assert_eq!(wide_values, [[0.0, 0.0, 1.0], [73.0; 3]]);
                    } else {
                        assert_eq!(narrow_output, [[0.0, 0.0, 1.0], [73.0; 3]]);
                    }
                }
            }
        }
    }
}

#[test]
fn source_position_bits_ids_and_groups_are_preserved() {
    let mut positions = POSITIONS;
    positions[0] = [-0.0, 0.0, -0.0];
    let ids = IDS;
    let groups = [7, 7];
    let position_bits = positions.map(|position| position.map(f32::to_bits));
    for mode in [Mode::Flat, Mode::Smooth] {
        run(indexed(&positions, &ids, Some(&groups)), mode).unwrap();
        assert_eq!(positions.map(|p| p.map(f32::to_bits)), position_bits);
        assert_eq!(ids, IDS);
        assert_eq!(groups, [7, 7]);
    }
}

#[test]
fn empty_triangle_lists_succeed() {
    for input in [
        indexed(&[], &[], None),
        indexed(&POSITIONS, &[], Some(&[])),
        Input {
            positions: &[],
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: None,
        },
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            assert!(run(input, mode).unwrap().is_empty());
        }
    }
}

#[test]
fn malformed_triangle_cardinality_is_rejected() {
    for count in [1, 2, 4, 5] {
        for input in [
            indexed(&POSITIONS, &IDS[..count], None),
            Input {
                positions: &[[0.0; 3]; 5][..count],
                vertex_ids: VertexIds::NonIndexed,
                smoothing_groups: None,
            },
        ] {
            for mode in [Mode::Flat, Mode::Smooth] {
                assert_eq!(run(input, mode), Err(Error::CornerCount { actual: count }));
            }
        }
    }
    let max_corners = u32::MAX as usize;
    if let Some(overflow) = max_corners.checked_add(3) {
        for (count, expected) in [
            (max_corners, Ok(max_corners / 3)),
            (overflow, Err(Error::CornerCount { actual: overflow })),
        ] {
            let input = Input {
                positions: super::BoundPositions {
                    count,
                    data: baozi_core::AttributeData::SparseF32 {
                        lanes: 3,
                        logical_count: u32::MAX,
                        indices: &[],
                        values: &[],
                        default: &[0.0; 3],
                    },
                },
                vertex_ids: VertexIds::NonIndexed,
                smoothing_groups: None,
            };
            assert_eq!(super::check_input::<Infallible>(input), expected);
        }
    }
}

#[test]
fn out_of_bounds_ids_report_original_corner_and_vertex() {
    for corner in 0..IDS.len() {
        for bad_id in [POSITIONS.len() as u32, u32::MAX] {
            let mut ids = IDS;
            ids[corner] = bad_id;
            for mode in [Mode::Flat, Mode::Smooth] {
                assert_eq!(
                    run(indexed(&POSITIONS, &ids, None), mode),
                    Err(Error::VertexOutOfBounds {
                        corner,
                        vertex: bad_id as usize,
                        vertex_count: POSITIONS.len(),
                    })
                );
            }
        }
    }
    assert_eq!(
        run(indexed(&[], &[0, 1, 2], None), Mode::Smooth),
        Err(Error::VertexOutOfBounds {
            corner: 0,
            vertex: 0,
            vertex_count: 0,
        })
    );
}

#[test]
fn repeated_collinear_and_coincident_triangles_are_rejected() {
    let collinear = [[0.0; 3], [1.0, 2.0, 3.0], [2.0, 4.0, 6.0]];
    let coincident = [[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]];
    for input in [
        indexed(&POSITIONS, &[0, 0, 1], None),
        indexed(&collinear, &[0, 1, 2], None),
        indexed(&coincident, &[0, 1, 2], None),
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            assert_eq!(run(input, mode), Err(Error::DegenerateFace { face: 0 }));
        }
    }
    for mode in [Mode::Flat, Mode::Smooth] {
        assert_eq!(
            run(indexed(&POSITIONS, &[0, 1, 2, 0, 0, 1], None), mode),
            Err(Error::DegenerateFace { face: 1 })
        );
    }
}

#[test]
fn cancelling_face_sums_are_errors_without_a_fallback_normal() {
    let ids = [0, 1, 2, 0, 2, 1];
    for groups in [None, Some([9, 9].as_slice())] {
        let mut output = [[73.0; 3]; 6];
        let mut order = [u32::MAX; 6];
        let mut crosses = [cross_slot(f64::NAN); 2];
        assert_eq!(
            generate(
                indexed(&POSITIONS, &ids, groups),
                Mode::Smooth,
                &mut output,
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: None,
                    face_crosses: &mut crosses,
                },
                |_| Ok::<(), Infallible>(()),
            ),
            Err(Error::InvalidSmoothSum {
                vertex: 0,
                group: groups.map(|g| g[0]),
                corner: 0,
            })
        );
        assert_eq!(output, [[73.0; 3]; 6]);
    }
    for groups in [None, Some([0, 0].as_slice()), Some([3, 4].as_slice())] {
        let input = indexed(&POSITIONS, &ids, groups);
        let expected = [
            Z,
            Z,
            Z,
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -1.0],
        ];
        assert_normals(&run(input, Mode::Flat).unwrap(), &[Z, [0.0, 0.0, -1.0]]);
        if groups.is_some() {
            assert_normals(&run(input, Mode::Smooth).unwrap(), &expected);
        }
    }
}

#[test]
fn group_cardinality_is_exact_in_both_modes() {
    for count in [0, 1, 3] {
        let groups = vec![7; count];
        for mode in [Mode::Flat, Mode::Smooth] {
            assert_eq!(
                run(indexed(&POSITIONS, &IDS, Some(&groups)), mode),
                Err(Error::GroupCount {
                    expected: 2,
                    actual: count,
                })
            );
        }
    }
}

#[test]
fn output_and_workspace_shapes_are_exact() {
    for mode in [Mode::Flat, Mode::Smooth] {
        let expected_output = if mode == Mode::Smooth { 6 } else { 2 };
        let expected_order = if mode == Mode::Smooth { 6 } else { 0 };
        let expected_crosses = if mode == Mode::Smooth { 2 } else { 0 };
        let mut cases = vec![
            (Buffer::Output, expected_output - 1),
            (Buffer::Output, expected_output + 1),
            (Buffer::FaceCrosses, 1),
            (Buffer::FaceCrosses, 3),
            (Buffer::CornerOrder, expected_order + 1),
        ];
        if mode == Mode::Smooth {
            cases.extend([
                (Buffer::FaceCrosses, 0),
                (Buffer::CornerOrder, 0),
                (Buffer::CornerOrder, 5),
            ]);
        } else {
            cases.push((Buffer::Output, 6));
            cases.push((Buffer::FaceCrosses, 2));
        }
        for (buffer, actual) in cases {
            let output_count = if buffer == Buffer::Output {
                actual
            } else {
                expected_output
            };
            let order_count = if buffer == Buffer::CornerOrder {
                actual
            } else {
                expected_order
            };
            let cross_count = if buffer == Buffer::FaceCrosses {
                actual
            } else {
                expected_crosses
            };
            let mut output = vec![[73.0; 3]; output_count];
            let mut order = vec![u32::MAX; order_count];
            let mut crosses = vec![cross_slot(73.0); cross_count];
            let mut events = Vec::new();
            assert_eq!(
                generate(
                    indexed(&POSITIONS, &IDS, None),
                    mode,
                    &mut output,
                    Workspace {
                        corner_order: &mut order,
                        vertex_cursors: None,
                        face_crosses: &mut crosses,
                    },
                    |event| {
                        events.push(event);
                        Ok::<(), Infallible>(())
                    },
                ),
                Err(Error::BufferLength {
                    buffer,
                    expected: match buffer {
                        Buffer::Output => expected_output,
                        Buffer::CornerOrder => expected_order,
                        Buffer::FaceCrosses => expected_crosses,
                        Buffer::VertexCursors | Buffer::VertexAccumulators => POSITIONS.len(),
                    },
                    actual,
                })
            );
            assert_eq!(events, [WorkEvent::Checkpoint]);
            assert_eq!(output, vec![[73.0; 3]; output_count]);
            assert_eq!(order, vec![u32::MAX; order_count]);
            assert!(
                crosses
                    .iter()
                    .all(|cross| { cross.value == [73.0; 3] && cross.abs_error == [0.0; 3] })
            );
        }
    }
}

#[test]
fn finite_extreme_triangles_do_not_overflow_or_underflow_f32_edges() {
    let max = f32::MAX;
    let min = f32::from_bits(1);
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for (positions, expected) in [
        ([[-max, -max, 0.0], [max, -max, 0.0], [-max, max, 0.0]], Z),
        (
            [[-max, -max, -max], [max, -max, -max], [-max, max, max]],
            [0.0, -diagonal, diagonal],
        ),
        ([[0.0; 3], [min, 0.0, 0.0], [0.0, min, 0.0]], Z),
        (
            [
                [0.0; 3],
                [f32::MIN_POSITIVE, 0.0, 0.0],
                [0.0, f32::MIN_POSITIVE, 0.0],
            ],
            Z,
        ),
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            assert_normals(
                &run(indexed(&positions, &[0, 1, 2], None), mode).unwrap(),
                &[expected],
            );
        }
    }
}

#[test]
fn widely_separated_coordinates_preserve_direction_under_cyclic_permutation() {
    for exponent in [-30, -60, -100, -149] {
        let epsilon = 2.0_f64.powi(exponent) as f32;
        let positions = [
            [1.0, 1.0, 0.0],
            [epsilon, 0.0, epsilon],
            [0.0, epsilon, 0.0],
        ];
        // Exact cross is epsilon * (1 - epsilon, -1, epsilon - 2).
        let epsilon = f64::from(epsilon);
        let forward = unit([1.0 - epsilon, -1.0, epsilon - 2.0]).unwrap();
        for (ids, expected) in [
            ([0, 1, 2], forward),
            ([1, 2, 0], forward),
            ([2, 0, 1], forward),
            ([0, 2, 1], forward.map(|value| -value)),
            ([2, 1, 0], forward.map(|value| -value)),
            ([1, 0, 2], forward.map(|value| -value)),
        ] {
            for mode in [Mode::Flat, Mode::Smooth] {
                assert_normals(
                    &run(indexed(&positions, &ids, None), mode).unwrap(),
                    &[expected],
                );
            }
        }
    }
}

#[test]
fn f32_determinants_keep_rounding_cancellation_and_signed_zero_bits() {
    let tiny = f64::from(f32::from_bits(0x3200_0000));
    let largest = f64::from(f32::MAX);
    let smallest = f64::from(f32::from_bits(1));
    for (triangle, expected) in [
        (
            [[0.0; 3], [1.0, tiny * 2.0, 0.0], [-tiny, 1.0, 0.0]],
            0x3ff0_0000_0000_0000_u64,
        ),
        (
            [[0.0; 3], [1.0, tiny * 6.0, 0.0], [-tiny, 1.0, 0.0]],
            0x3ff0_0000_0000_0002,
        ),
        (
            [
                [0.0, -2.0_f64.powi(-53), 0.0],
                [1.0, 0.0, 0.0],
                [-2.0_f64.powi(-60), 1.0, 0.0],
            ],
            1.0_f64.next_up().to_bits(),
        ),
        (
            [
                [0.0; 3],
                [largest, smallest, 0.0],
                [-smallest, largest, 0.0],
            ],
            (largest * largest).to_bits(),
        ),
        (
            [[0.0; 3], [smallest, 0.0, 0.0], [0.0, smallest, 0.0]],
            (smallest * smallest).to_bits(),
        ),
        ([[0.0; 3], [1.0, 1.0, 0.0], [1.0, 1.0, 0.0]], 0),
    ] {
        for (order, reversed) in [
            ([0, 1, 2], false),
            ([1, 2, 0], false),
            ([2, 0, 1], false),
            ([0, 2, 1], true),
            ([2, 1, 0], true),
            ([1, 0, 2], true),
        ] {
            let actual = super::determinant(
                triangle[order[0]],
                triangle[order[1]],
                triangle[order[2]],
                0,
                1,
            );
            let expected = if expected == 0 {
                0
            } else {
                expected | (u64::from(reversed) << 63)
            };
            assert_eq!(actual.to_bits(), expected);
        }
    }
    for signs in 0_u16..512 {
        let mut triangle = [[0.0; 3]; 3];
        for (ordinal, value) in triangle.as_flattened_mut().iter_mut().enumerate() {
            *value = if signs & (1 << ordinal) == 0 {
                0.0
            } else {
                -0.0
            };
        }
        for (left, right) in [(1, 2), (2, 0), (0, 1)] {
            assert_eq!(
                super::determinant(triangle[0], triangle[1], triangle[2], left, right).to_bits(),
                0
            );
        }
    }
}

#[test]
fn exact_collinearity_survives_widely_separated_coordinates() {
    let epsilon = 2.0_f32.powi(-60);
    let positions = [[1.0; 3], [epsilon; 3], [0.0; 3]];
    for ids in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        for mode in [Mode::Flat, Mode::Smooth] {
            assert_eq!(
                run(indexed(&positions, &ids, None), mode),
                Err(Error::DegenerateFace { face: 0 })
            );
        }
    }
}

#[test]
fn opposite_face_permutations_cancel_without_estimate_rounding_noise() {
    let positions = [
        [
            f32::from_bits(0xbc40_0000),
            f32::from_bits(0xdcf0_0000),
            0.0,
        ],
        [
            f32::from_bits(0x5580_0000),
            f32::from_bits(0x28a0_0000),
            0.0,
        ],
        [
            f32::from_bits(0xdd80_0000),
            f32::from_bits(0xca00_0000),
            0.0,
        ],
    ];
    let expected = face_cross::<Infallible>(indexed(&positions, &[0, 1, 2], None), 0).unwrap();
    for (ids, expected) in [
        ([0, 1, 2], expected),
        ([1, 2, 0], expected),
        ([2, 0, 1], expected),
        ([0, 2, 1], expected.map(|value| -value)),
        ([2, 1, 0], expected.map(|value| -value)),
        ([1, 0, 2], expected.map(|value| -value)),
    ] {
        let actual = face_cross::<Infallible>(indexed(&positions, &ids, None), 0).unwrap();
        assert_eq!(actual, expected);
    }
    let ids = [1, 2, 0, 0, 2, 1];
    for groups in [None, Some([9, 9].as_slice())] {
        assert_eq!(
            run(indexed(&positions, &ids, groups), Mode::Smooth),
            Err(Error::InvalidSmoothSum {
                vertex: 0,
                group: groups.map(|groups| groups[0]),
                corner: 2,
            })
        );
    }
}

#[test]
fn smoothing_handles_extreme_finite_face_areas() {
    for scale in [f32::MAX, f32::MIN_POSITIVE, f32::from_bits(1)] {
        let positions = [
            [0.0; 3],
            [scale, 0.0, 0.0],
            [0.0, scale, 0.0],
            [0.0, 0.0, scale],
        ];
        assert_normals(
            &run(indexed(&positions, &IDS, None), Mode::Smooth).unwrap(),
            &[YZ, YZ, Z, YZ, Y, YZ],
        );
    }
}

#[test]
fn small_face_survives_large_opposing_area_contributions() {
    for small in [1.0, f32::from_bits(1)] {
        let large = f32::MAX;
        let positions = [
            [0.0; 3],
            [large, 0.0, 0.0],
            [0.0, large, 0.0],
            [small, 0.0, 0.0],
            [0.0, small, 0.0],
            [0.0, large, 0.0],
            [large, 0.0, 0.0],
        ];
        // The shared vertex spans direct face chunks. Its tiny middle contribution
        // must survive the opposing sums across those control boundaries.
        let mut ids = [0, 1, 2].repeat(32);
        ids.extend([0, 3, 4]);
        ids.extend([0, 5, 6].repeat(32));
        let output = run(indexed(&positions, &ids, None), Mode::Smooth).unwrap();
        for (&vertex, normal) in ids.iter().zip(output) {
            if vertex == 0 {
                assert_eq!(normal.map(f32::to_bits), Z.map(f32::to_bits));
            } else {
                assert_normal(normal, if vertex < 5 { Z } else { [0.0, 0.0, -1.0] });
            }
        }
    }
}

#[test]
fn normalization_rejects_zero_and_nonfinite_vectors() {
    assert_eq!(unit([0.0, -0.0, 0.0]), None);
    for axis in 0..3 {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut vector = [1.0; 3];
            vector[axis] = invalid;
            assert_eq!(unit(vector), None);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stop {
    call: usize,
    marker: &'static str,
}

#[test]
fn every_work_event_error_stops_immediately_in_all_paths_without_nesting() {
    let nonindexed = [
        POSITIONS[0],
        POSITIONS[1],
        POSITIONS[2],
        POSITIONS[0],
        POSITIONS[3],
        POSITIONS[1],
    ];
    for input in [
        indexed(&POSITIONS, &IDS, None),
        indexed(&POSITIONS, &IDS, Some(&[7, 7])),
        indexed(&POSITIONS, &IDS, Some(&[0, 7])),
        indexed(&POSITIONS, &IDS, Some(&[7, 0])),
        indexed(&POSITIONS, &IDS, Some(&[7, 9])),
        indexed(&POSITIONS, &[2, 0, 1], None),
        indexed(&POSITIONS, &[2, 0, 1], Some(&[0])),
        indexed(&POSITIONS, &[2, 0, 1], Some(&[7])),
        Input {
            positions: nonindexed.as_slice(),
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: Some(&[7, 7]),
        },
        Input {
            positions: nonindexed.as_slice(),
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: Some(&[0, 7]),
        },
        Input {
            positions: &[],
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: Some(&[]),
        },
        indexed(&[], &[], None),
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            let corners = input.corner_count();
            let grouping = input.needs_grouping(mode);
            let output_rows = if grouping { corners } else { corners / 3 };
            let mut output = vec![[73.0; 3]; output_rows];
            let mut order = vec![u32::MAX; if grouping { corners } else { 0 }];
            let mut cursors = vec![u32::MAX; input.vertex_cursor_count(mode)];
            let mut crosses = vec![cross_slot(73.0); if grouping { corners / 3 } else { 0 }];
            let mut events = Vec::new();
            generate(
                input,
                mode,
                &mut output,
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: (!cursors.is_empty()).then_some(cursors.as_mut_slice()),
                    face_crosses: &mut crosses,
                },
                |event| {
                    record_event(&mut events, event);
                    Ok::<(), Stop>(())
                },
            )
            .unwrap();
            let expected = output.clone();
            let total = events.len();
            assert!(total >= 2);
            assert_eq!(events.first(), Some(&WorkEvent::Checkpoint));
            assert_eq!(events.last(), Some(&WorkEvent::Checkpoint));
            for fail_at in 1..=total + 1 {
                output.fill([73.0; 3]);
                order.fill(u32::MAX);
                cursors.fill(u32::MAX);
                crosses.fill(cross_slot(73.0));
                let mut calls = 0;
                let mut observed = Vec::new();
                let result = generate(
                    input,
                    mode,
                    &mut output,
                    Workspace {
                        corner_order: &mut order,
                        vertex_cursors: (!cursors.is_empty()).then_some(cursors.as_mut_slice()),
                        face_crosses: &mut crosses,
                    },
                    |event| {
                        record_event(&mut observed, event);
                        calls += 1;
                        if calls == fail_at {
                            Err(Stop {
                                call: calls,
                                marker: "exact control error",
                            })
                        } else {
                            Ok(())
                        }
                    },
                );
                if fail_at <= total {
                    assert_eq!(
                        result,
                        Err(Error::Control(Stop {
                            call: fail_at,
                            marker: "exact control error",
                        })),
                        "mode={mode:?}, threshold={fail_at}"
                    );
                    assert_eq!(calls, fail_at);
                    assert!(output.iter().flatten().all(|v| v.is_finite()));
                    if fail_at == 1 {
                        assert_eq!(output, vec![[73.0; 3]; output_rows]);
                        assert!(order.iter().all(|&corner| corner == u32::MAX));
                        assert!(cursors.iter().all(|&cursor| cursor == u32::MAX));
                        assert!(crosses.iter().all(|cross| cross.value == [73.0; 3]));
                    }
                    if fail_at == total {
                        assert_eq!(output, expected);
                    }
                } else {
                    assert_eq!(result, Ok(()));
                    assert_eq!(calls, total);
                    assert_eq!(output, expected);
                }
                assert_eq!(observed, events[..fail_at.min(total)]);
            }
        }
    }
}

fn run_f64(
    positions: &[[f64; 3]],
    ids: &[u32],
    mode: Mode,
) -> Result<Vec<[f64; 3]>, Error<Infallible>> {
    let input = Input {
        positions,
        vertex_ids: VertexIds::Indexed(ids),
        smoothing_groups: None,
    };
    if super::direct::candidate(input, mode)
        && super::direct::eligible(input, &mut |_| Ok::<_, Infallible>(()))?
    {
        let mut output = vec![[73.0; 3]; positions.len()];
        run_direct(input, super::Output::F64(&mut output), |_| Ok(()))?;
        return Ok(ids.iter().map(|&vertex| output[vertex as usize]).collect());
    }
    let grouping = input.needs_grouping(mode);
    let mut output = vec![[73.0; 3]; if grouping { ids.len() } else { ids.len() / 3 }];
    let mut order = vec![u32::MAX; if grouping { ids.len() } else { 0 }];
    let mut cursors = vec![u32::MAX; input.vertex_cursor_count(mode)];
    let mut crosses = vec![cross_slot(f64::NAN); if grouping { ids.len() / 3 } else { 0 }];
    super::generate_into(
        input,
        mode,
        super::Output::F64(&mut output),
        Workspace {
            corner_order: &mut order,
            vertex_cursors: (!cursors.is_empty()).then_some(cursors.as_mut_slice()),
            face_crosses: &mut crosses,
        },
        |_| Ok::<_, Infallible>(()),
    )?;
    Ok(output)
}

#[test]
fn f64_cross_bounds_reject_smooth_cancellation() {
    let positions = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    assert_eq!(
        run_f64(&positions, &[1, 2, 0, 0, 2, 1], Mode::Smooth),
        Err(Error::SmoothNumerical {
            vertex: 0,
            group: None,
            corner: 2,
            issue: crate::GeometryNumericIssue::UncertainDirection,
        })
    );
}

#[test]
fn f64_area_weights_remain_analytic_and_stop_at_every_callback() {
    let positions = [
        [0.0; 3],
        [0.5, 0.0, 0.0],
        [0.0, 0.5, 0.0],
        [0.0, 0.0, 0.25],
        [0.25, 0.0, 0.0],
    ];
    let ids = [0, 1, 2, 0, 3, 4];
    let expected = run_f64(&positions, &ids, Mode::Smooth).unwrap();
    assert!((expected[0][1] - 1.0 / 17.0_f64.sqrt()).abs() <= 8.0 * f64::EPSILON);
    assert!((expected[0][2] - 4.0 / 17.0_f64.sqrt()).abs() <= 8.0 * f64::EPSILON);
    for mode in [Mode::Flat, Mode::Smooth] {
        let run_at = |fail_at| {
            let mut output = [[73.0; 3]; 6];
            let mut calls = 0;
            let mut events = Vec::new();
            let input = Input {
                positions: positions.as_slice(),
                vertex_ids: VertexIds::Indexed(&ids),
                smoothing_groups: None,
            };
            let mut control = |event| {
                record_event(&mut events, event);
                calls += 1;
                if calls == fail_at { Err(calls) } else { Ok(()) }
            };
            let result = if mode == Mode::Smooth {
                run_direct(input, super::Output::F64(&mut output[..5]), &mut control)
            } else {
                super::generate_into(
                    input,
                    mode,
                    super::Output::F64(&mut output[..2]),
                    Workspace {
                        corner_order: &mut [],
                        vertex_cursors: None,
                        face_crosses: &mut [],
                    },
                    &mut control,
                )
            };
            (result, calls)
        };
        let (baseline, total) = run_at(usize::MAX);
        baseline.unwrap();
        for fail_at in 1..=total {
            let (result, calls) = run_at(fail_at);
            assert_eq!(calls, fail_at);
            assert_eq!(result, Err(Error::Control(fail_at)));
        }
    }
}

#[test]
fn pure_sparse_lookup_preserves_hit_miss_defaults_and_storage_errors() {
    let indices = [1, 3, 5, 7, 9, 11, 13];
    for (vertex, expected) in [
        (7, Some(3)),
        (3, Some(1)),
        (1, Some(0)),
        (13, Some(6)),
        (0, None),
        (14, None),
    ] {
        assert_eq!(
            super::sparse_index::<Infallible>(&indices, vertex),
            Ok(expected)
        );
    }
    assert_eq!(super::sparse_index::<Infallible>(&[], 0), Ok(None));
    let indices = [1, 3, 5];
    let values = [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    let default = [10.0, 11.0, 12.0];
    for (vertex, expected) in [(3, [4.0, 5.0, 6.0]), (0, default)] {
        for invalid in [false, true] {
            let data = baozi_core::AttributeData::SparseF64 {
                lanes: 3,
                logical_count: 6,
                indices: &indices,
                values: if invalid { &[] } else { &values },
                default: if invalid { &[] } else { &default },
            };
            assert_eq!(
                super::read_position_data::<Infallible>(data, vertex),
                if invalid {
                    Err(Error::InvalidPositionStorage { vertex })
                } else {
                    Ok(expected)
                }
            );
        }
    }
    if usize::BITS > 32 {
        let vertex = usize::try_from(u64::from(u32::MAX) + 1).unwrap();
        assert_eq!(
            super::sparse_index::<Infallible>(&[], vertex),
            Err(Error::InvalidPositionStorage { vertex })
        );
    }
}

#[test]
fn rejected_begin_prevents_the_compound_body_and_has_no_completion() {
    let writes = std::cell::Cell::new(0);
    let mut events = Vec::new();
    let result = super::run_action(
        &mut |event| {
            record_event(&mut events, event);
            assert_eq!(writes.get(), 0);
            Err("admission rejected")
        },
        Action::OutputElement,
        || {
            writes.set(1);
            Ok(())
        },
    );
    assert_eq!(result, Err(Error::Control("admission rejected")));
    assert_eq!(writes.get(), 0);
    assert_eq!(events, [WorkEvent::Begin(Action::OutputElement)]);
}

#[test]
fn output_corner_groups_keep_width_bits() {
    let corners = [4, 1, 3];
    for x in [0.0, f64::MIN_POSITIVE] {
        let normal = [x, -0.0, 1.0];
        let expected = [
            [73.0; 3],
            [x, 0.0, 1.0],
            [73.0; 3],
            [x, 0.0, 1.0],
            [x, 0.0, 1.0],
            [73.0; 3],
        ];
        let mut narrow = [[73.0_f32; 3]; 6];
        super::Output::F32(&mut narrow).write_rows(corners, normal);
        assert_eq!(
            narrow.map(|row| row.map(f32::to_bits)),
            expected.map(|row| row.map(|value| (value as f32).to_bits()))
        );
        let mut wide = [[73.0_f64; 3]; 6];
        super::Output::F64(&mut wide).write_rows(corners, normal);
        assert_eq!(
            wide.map(|row| row.map(f64::to_bits)),
            expected.map(|row| row.map(f64::to_bits))
        );
    }
}

#[test]
fn panicking_action_does_not_emit_completion_during_unwind() {
    let writes = std::cell::Cell::new(0);
    let mut events = Vec::new();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::run_action(
            &mut |event| {
                record_event(&mut events, event);
                Ok::<_, Infallible>(())
            },
            Action::OutputElement,
            || -> Result<(), Error<Infallible>> {
                writes.set(1);
                panic!("injected physical action panic");
            },
        )
    }));
    assert!(result.is_err());
    assert_eq!(writes.get(), 1);
    assert_eq!(events, [WorkEvent::Begin(Action::OutputElement)]);
}

#[test]
fn magnitude_admission_and_storage_error_have_distinct_completions() {
    let positions = POSITIONS.map(|position| position.map(f64::from));
    for reject_begin in [false, true] {
        let mut events = Vec::new();
        let result = super::run_action(
            &mut |event| {
                record_event(&mut events, event);
                if reject_begin && matches!(event, WorkEvent::Begin(_)) {
                    Err("read rejected")
                } else {
                    Ok(())
                }
            },
            Action::PositionMagnitude { sparse: false },
            || positions.as_slice().read(4),
        );
        if reject_begin {
            assert_eq!(result, Err(Error::Control("read rejected")));
            assert_eq!(events.len(), 1);
        } else {
            assert_eq!(result, Err(Error::InvalidPositionStorage { vertex: 4 }));
            assert_eq!(events.len(), 2);
            assert_eq!(events[1], WorkEvent::Complete);
        }
    }
}

#[test]
fn sparse_magnitude_retains_full_domain_values_without_unused_defaults() {
    for (logical_count, indices, values, default, expected) in [
        (0, &[][..], &[][..], [f64::MAX; 3], 0.0),
        (9, &[][..], &[][..], [-0.0, -7.0, 2.0], 7.0),
        (
            3,
            &[0, 1, 2][..],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0][..],
            [f64::MAX; 3],
            1.0,
        ),
        (
            8,
            &[0, 2, 7][..],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -f64::MAX, 0.0][..],
            [3.0; 3],
            f64::MAX,
        ),
        (
            8,
            &[0, 2, 7][..],
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0][..],
            [-7.0, 0.0, 0.0],
            7.0,
        ),
    ] {
        let positions = super::BoundPositions {
            count: logical_count,
            data: baozi_core::AttributeData::SparseF64 {
                lanes: 3,
                logical_count: logical_count as u32,
                indices,
                values,
                default: &default,
            },
        };
        let mut events = Vec::new();
        let maximum = positions
            .maximum_magnitude(&mut |event| {
                record_event(&mut events, event);
                Ok::<_, Infallible>(())
            })
            .unwrap();
        assert_eq!(maximum.to_bits(), expected.to_bits());
        assert_eq!(
            maximum.to_bits(),
            super::logical_maximum_magnitude(positions, &mut |_| Ok::<_, Infallible>(()))
                .unwrap()
                .to_bits()
        );
        assert_eq!(
            events,
            if logical_count == 0 {
                Vec::new()
            } else {
                vec![
                    WorkEvent::Begin(Action::StoredPositionMagnitude),
                    WorkEvent::Complete,
                ]
            }
        );
    }
}

#[test]
fn sparse_magnitude_default_obeys_chunk_admission_and_logical_error_coordinates() {
    let action = Action::StoredPositionMagnitude;
    assert_eq!(action.chunk_len(), 64);
    assert_eq!(
        usize::from(action.control_cost()),
        baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS
    );
    let indices: Vec<u32> = (0..64).collect();
    let values = [1.0; 64 * 3];
    for (indices, logical_count, expected_vertex, expected_actions) in [
        (indices.as_slice(), 65, 64, 2),
        ([0, 2, 4].as_slice(), 8, 1, 1),
        ([1, 3, 5].as_slice(), 8, 0, 1),
    ] {
        for rejected_event in [
            None,
            Some(WorkEvent::Begin(action)),
            Some(WorkEvent::Complete),
        ] {
            let mut events = Vec::new();
            let mut begins = 0;
            let result = super::sparse_maximum_magnitude(
                logical_count,
                indices,
                &values[..indices.len() * 3],
                &[0.0, f64::INFINITY, 0.0],
                &mut |event| {
                    record_event(&mut events, event);
                    if matches!(event, WorkEvent::Begin(_)) {
                        begins += 1;
                    }
                    if begins == expected_actions && Some(event) == rejected_event {
                        Err("magnitude rejected")
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(begins, expected_actions);
            assert_eq!(
                result,
                Err(if rejected_event.is_some() {
                    Error::Control("magnitude rejected")
                } else {
                    Error::PositionNumerical {
                        vertex: expected_vertex,
                        component: 1,
                        issue: crate::GeometryNumericIssue::NonFiniteInput,
                    }
                })
            );
            assert_eq!(
                events.last().copied(),
                Some(if rejected_event == Some(WorkEvent::Begin(action)) {
                    WorkEvent::Begin(action)
                } else {
                    WorkEvent::Complete
                })
            );
        }
    }
}

#[test]
fn degenerate_face_returns_one_completed_semantic_invocation() {
    let mut events = Vec::new();
    let kind = Action::FaceEvaluate {
        sparse: false,
        wide: false,
        emit: true,
    };
    let result = super::run_action(
        &mut |event| {
            events.push(event);
            Ok::<_, Infallible>(())
        },
        kind,
        || {
            super::read_face_cross(
                indexed(&POSITIONS, &[0, 0, 1], None),
                0,
                None,
                false,
                std::convert::identity,
            )
        },
    );
    assert!(matches!(result, Err(Error::DegenerateFace { face: 0 })));
    assert_eq!(events, [WorkEvent::Begin(kind), WorkEvent::Complete]);
}

/// Counts reads of a fixed, finite F32 domain without changing its logical values or width.
#[derive(Clone, Copy)]
struct CountedPositions<'a> {
    reads: &'a std::cell::Cell<usize>,
    panic_at: Option<usize>,
}

impl PositionSource for CountedPositions<'_> {
    fn len(&self) -> usize {
        3
    }
    fn is_f64(&self) -> bool {
        false
    }
    fn is_sparse(&self) -> bool {
        false
    }
    fn read<E>(&self, vertex: usize) -> Result<[f64; 3], Error<E>> {
        let count = self.reads.get() + 1;
        self.reads.set(count);
        assert_ne!(self.panic_at, Some(count), "injected pure read panic");
        let positions = &POSITIONS[..3];
        positions.read(vertex)
    }
}

#[test]
fn face_denial_and_internal_unwind_never_fabricate_a_face_completion() {
    for mode in [Mode::Flat, Mode::Smooth] {
        for vertex_ids in [VertexIds::Indexed(&[0, 1, 2]), VertexIds::NonIndexed] {
            for panic_at in [None, Some(2)] {
                let reads = std::cell::Cell::new(0);
                let mut output = [[73.0; 3]; 1];
                let mut began = 0;
                let mut completed = 0;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    super::generate_into(
                        Input {
                            positions: CountedPositions {
                                reads: &reads,
                                panic_at,
                            },
                            vertex_ids,
                            smoothing_groups: None,
                        },
                        mode,
                        super::Output::F32(&mut output),
                        Workspace {
                            corner_order: &mut [],
                            vertex_cursors: None,
                            face_crosses: &mut [],
                        },
                        |event| {
                            if let WorkEvent::Begin(kind) = event {
                                began += 1;
                                if matches!(kind, Action::FaceEvaluate { .. }) && panic_at.is_none()
                                {
                                    return Err("face denied");
                                }
                            }
                            completed += usize::from(event == WorkEvent::Complete);
                            Ok(())
                        },
                    )
                }));
                if panic_at.is_some() {
                    assert!(result.is_err());
                    assert_eq!(reads.get(), 2);
                } else {
                    assert_eq!(result.unwrap(), Err(Error::Control("face denied")));
                    assert_eq!(reads.get(), 0);
                }
                assert_eq!((began, completed), (1, 0));
                assert_eq!(output, [[73.0; 3]; 1]);
            }
        }
    }
}

#[test]
fn ungrouped_output_admission_and_completion_failures_keep_the_literal_prefix() {
    // F32 starts with chunks of at most25 faces, including one output row per face.
    // Denying the second face chunk or the first chunk's completion keeps the same25 rows.
    let ids = [0, 1, 2].repeat(26);
    let positions = POSITIONS[..3].repeat(26);
    let nonindexed = Input {
        positions: positions.as_slice(),
        vertex_ids: VertexIds::NonIndexed,
        smoothing_groups: None,
    };
    for (input, mode) in [
        (indexed(&POSITIONS[..3], &ids, None), Mode::Flat),
        (nonindexed, Mode::Flat),
        (nonindexed, Mode::Smooth),
    ] {
        for reject_begin in [true, false] {
            let mut output = [[73.0; 3]; 26];
            let mut begins = 0;
            let mut completes = 0;
            let result = generate(
                input,
                mode,
                &mut output,
                Workspace {
                    corner_order: &mut [],
                    vertex_cursors: None,
                    face_crosses: &mut [],
                },
                |event| {
                    begins += usize::from(matches!(event, WorkEvent::Begin(_)));
                    completes += usize::from(event == WorkEvent::Complete);
                    if (reject_begin && matches!(event, WorkEvent::Begin(_)) && begins == 2)
                        || (!reject_begin && event == WorkEvent::Complete && completes == 1)
                    {
                        Err("output boundary rejected")
                    } else {
                        Ok(())
                    }
                },
            );
            assert_eq!(result, Err(Error::Control("output boundary rejected")));
            assert_eq!(output[..25], [Z; 25]);
            assert_eq!(output[25..], [[73.0; 3]; 1]);
            assert_eq!(completes, 1);
            assert_eq!(begins, if reject_begin { 2 } else { 1 });
        }
    }
}

#[test]
fn face_actions_have_literal_costs_for_grouping_and_emission() {
    for (sparse, wide, emit, chunk, cost) in [
        (false, false, false, 28, 252),
        (false, false, true, 25, 250),
        (false, true, false, 13, 247),
        (false, true, true, 13, 247),
        (true, false, false, 2, 216),
        (true, false, true, 2, 218),
        (true, true, false, 2, 236),
        (true, true, true, 2, 236),
    ] {
        let action = Action::FaceEvaluate { sparse, wide, emit };
        assert_eq!(action.chunk_len(), chunk);
        assert_eq!(action.control_cost(), cost);
        assert!(usize::from(cost) <= baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    }
}

#[test]
fn face_unit_failure_keeps_width_specific_first_error_and_completion_priority() {
    for wide in [false, true] {
        for reject_completion in [false, true] {
            let mut events = Vec::new();
            let kind = Action::FaceEvaluate {
                sparse: false,
                wide,
                emit: true,
            };
            let result = super::run_action(
                &mut |event| {
                    events.push(event);
                    if reject_completion && event == WorkEvent::Complete {
                        Err("complete failed")
                    } else {
                        Ok(())
                    }
                },
                kind,
                || {
                    super::finish_face(
                        Estimate3 {
                            value: [0.0; 3],
                            abs_error: [0.0; 3],
                        },
                        7,
                        wide,
                        true,
                    )
                },
            );
            let semantic = if wide {
                Error::Numerical {
                    face: 7,
                    issue: crate::GeometryNumericIssue::ZeroVector,
                }
            } else {
                Error::InvalidFaceCross { face: 7 }
            };
            assert_eq!(
                result,
                Err(if reject_completion {
                    Error::Control("complete failed")
                } else {
                    semantic
                })
            );
            assert_eq!(events, [WorkEvent::Begin(kind), WorkEvent::Complete]);
        }
    }
}

#[test]
fn direct_faces_stop_before_denied_reads_and_never_retry() {
    let ids = [0, 1, 2].repeat(19);
    for reject_begin in [true, false] {
        let reads = std::cell::Cell::new(0);
        let mut states = [super::direct::VertexSum::default(); 3];
        let mut output = [[73.0; 3]; 3];
        let mut active = None;
        let mut faces = 0;
        let mut completions = 0;
        let result = super::direct::generate_into(
            Input {
                positions: CountedPositions {
                    reads: &reads,
                    panic_at: None,
                },
                vertex_ids: VertexIds::Indexed(&ids),
                smoothing_groups: None,
            },
            &mut states,
            &mut super::Output::F32(&mut output),
            |event| {
                match event {
                    WorkEvent::Begin(kind) => {
                        assert!(active.replace(kind).is_none());
                        if matches!(kind, Action::DirectFaceAccumulate { .. }) {
                            faces += 1;
                            if reject_begin && faces == 2 {
                                return Err("direct face rejected");
                            }
                        } else {
                            panic!("no later action may run after direct face rejection");
                        }
                    }
                    WorkEvent::Complete => {
                        assert!(active.take().is_some());
                        completions += 1;
                        if !reject_begin {
                            return Err("direct face rejected");
                        }
                    }
                    WorkEvent::Checkpoint => assert!(active.is_none()),
                }
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::Control("direct face rejected")));
        assert_eq!(reads.get(), 27);
        assert_eq!((faces, completions), (if reject_begin { 2 } else { 1 }, 1));
        assert_eq!(output, [[73.0; 3]; 3]);
    }
}

#[test]
fn direct_first_face_denial_and_unwind_have_no_completion() {
    let ids = [0, 1, 2, 0, 1, 2];
    for panic_at in [None, Some(2)] {
        let reads = std::cell::Cell::new(0);
        let mut states = [super::direct::VertexSum::default(); 3];
        let mut output = [[73.0; 3]; 3];
        let mut events = Vec::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            super::direct::generate_into(
                Input {
                    positions: CountedPositions {
                        reads: &reads,
                        panic_at,
                    },
                    vertex_ids: VertexIds::Indexed(&ids),
                    smoothing_groups: None,
                },
                &mut states,
                &mut super::Output::F32(&mut output),
                |event| {
                    record_event(&mut events, event);
                    if matches!(event, WorkEvent::Begin(_)) && panic_at.is_none() {
                        return Err("direct admission rejected");
                    }
                    Ok(())
                },
            )
        }));
        if panic_at.is_some() {
            assert!(result.is_err());
            assert_eq!(reads.get(), 2);
        } else {
            assert_eq!(
                result.unwrap(),
                Err(Error::Control("direct admission rejected"))
            );
            assert_eq!(reads.get(), 0);
        }
        assert_eq!(
            events,
            [
                WorkEvent::Checkpoint,
                WorkEvent::Checkpoint,
                WorkEvent::Begin(Action::DirectFaceAccumulate {
                    sparse: false,
                    wide: false,
                }),
            ]
        );
        assert_eq!(output, [[73.0; 3]; 3]);
    }
}

#[test]
fn direct_face_errors_precede_cancellation_and_complete_control_keeps_priority() {
    let narrow = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let wide = narrow.map(f64::from);
    for data in [
        baozi_core::AttributeData::DenseF32 {
            lanes: 3,
            values: &narrow,
        },
        baozi_core::AttributeData::DenseF64 {
            lanes: 3,
            values: &wide,
        },
    ] {
        let positions = super::BoundPositions { count: 3, data };
        for groups in [None, Some([7, 7, 7].as_slice())] {
            for degenerate_last in [false, true] {
                for reject_completion in [false, true] {
                    let ids = if degenerate_last {
                        [1, 2, 0, 0, 2, 1, 0, 0, 1].as_slice()
                    } else {
                        [1, 2, 0, 0, 2, 1].as_slice()
                    };
                    let mut states = [super::direct::VertexSum::default(); 3];
                    let mut output = [[73.0; 3]; 3];
                    let mut events = Vec::new();
                    let mut active = None;
                    let result = super::direct::generate_into(
                        Input {
                            positions,
                            vertex_ids: VertexIds::Indexed(ids),
                            smoothing_groups: groups.map(|groups| &groups[..ids.len() / 3]),
                        },
                        &mut states,
                        &mut super::Output::F64(&mut output),
                        |event| {
                            record_event(&mut events, event);
                            if let WorkEvent::Begin(kind) = event {
                                active = Some(kind);
                            }
                            if event == WorkEvent::Complete
                                && reject_completion
                                && matches!(
                                    active,
                                    Some(Action::DirectVertexFinish)
                                        if !degenerate_last
                                )
                            {
                                return Err("direct semantic completion rejected");
                            }
                            if event == WorkEvent::Complete
                                && reject_completion
                                && degenerate_last
                                && matches!(active, Some(Action::DirectFaceAccumulate { .. }))
                            {
                                return Err("direct semantic completion rejected");
                            }
                            Ok(())
                        },
                    );
                    let group = groups.map(|groups| groups[0]);
                    let expected = if reject_completion {
                        Error::Control("direct semantic completion rejected")
                    } else if degenerate_last {
                        if positions.is_f64() {
                            Error::Numerical {
                                face: 2,
                                issue: crate::GeometryNumericIssue::ExactDegenerateFace,
                            }
                        } else {
                            Error::DegenerateFace { face: 2 }
                        }
                    } else if positions.is_f64() {
                        Error::SmoothNumerical {
                            vertex: 0,
                            group,
                            corner: 2,
                            issue: crate::GeometryNumericIssue::UncertainDirection,
                        }
                    } else {
                        Error::InvalidSmoothSum {
                            vertex: 0,
                            group,
                            corner: 2,
                        }
                    };
                    assert_eq!(result, Err(expected));
                    assert_eq!(events.last(), Some(&WorkEvent::Complete));
                    assert_eq!(output, [[73.0; 3]; 3]);
                    assert_eq!(
                        events
                            .iter()
                            .filter(|event| {
                                matches!(event, WorkEvent::Begin(Action::DirectVertexFinish))
                            })
                            .count(),
                        usize::from(!degenerate_last)
                    );
                }
            }
        }
    }
}

#[test]
fn direct_exact_cancellation_precedes_a_later_zero_sum() {
    let positions = [
        POSITIONS[0],
        POSITIONS[1],
        POSITIONS[2],
        [f32::from_bits(1), 0.0, 0.0],
        POSITIONS[1],
        POSITIONS[2],
        POSITIONS[0],
        POSITIONS[1],
        POSITIONS[2],
    ];
    // Vertices 6–8 have exactly zero estimated sums. The two opposing faces of
    // vertices 3–5 round individually, so their zero sums require exact replay.
    let ids = [6, 7, 8, 6, 8, 7, 0, 1, 2, 4, 5, 3, 3, 5, 4];
    let input = indexed(&positions, &ids, Some(&[7; 5]));
    let replay_events = [
        WorkEvent::Begin(Action::ExactSmoothRead),
        WorkEvent::Complete,
        WorkEvent::Begin(Action::ExactSmoothFace),
        WorkEvent::Complete,
        WorkEvent::Begin(Action::ExactSmoothRead),
        WorkEvent::Complete,
        WorkEvent::Begin(Action::ExactSmoothFace),
        WorkEvent::Complete,
        WorkEvent::Begin(Action::ExactSmoothFinish),
        WorkEvent::Complete,
    ];
    for reject_completion in [false, true] {
        let mut events = Vec::new();
        let mut output = [[73.0; 3]; 9];
        let result = run_direct(input, super::Output::F64(&mut output), |event| {
            record_event(&mut events, event);
            if reject_completion
                && events.ends_with(&[
                    WorkEvent::Begin(Action::ExactSmoothFinish),
                    WorkEvent::Complete,
                ])
            {
                Err("exact finish rejected")
            } else {
                Ok(())
            }
        });
        let expected = if reject_completion {
            Error::Control("exact finish rejected")
        } else {
            Error::InvalidSmoothSum {
                vertex: 3,
                group: Some(7),
                corner: 11,
            }
        };
        assert_eq!(result, Err(expected));
        assert!(events.ends_with(&replay_events));
        assert_eq!(output[..3], [Z.map(f64::from); 3]);
        assert_eq!(output[3..], [[73.0; 3]; 6]);
    }
}

#[test]
fn direct_finish_admission_completion_and_final_control_keep_literal_rows() {
    for (stop, written) in [(6, 0), (7, 3), (8, 3)] {
        let mut states = [super::direct::VertexSum::default(); 3];
        let mut output = [[73.0; 3]; 3];
        let mut events = Vec::new();
        let result = super::direct::generate_into(
            indexed(&POSITIONS[..3], &[2, 0, 1, 1, 2, 0], None),
            &mut states,
            &mut super::Output::F32(&mut output),
            |event| {
                record_event(&mut events, event);
                if events.len() == stop {
                    Err("direct finish control")
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result, Err(Error::Control("direct finish control")));
        assert_eq!(events.len(), stop);
        assert_eq!(output[..written], [Z; 3][..written]);
        assert_eq!(output[written..], [[73.0; 3]; 3][written..]);
    }
}

#[test]
fn direct_actions_have_literal_costs_within_the_control_frontier() {
    for (action, chunk, cost) in [
        (
            Action::DirectFaceAccumulate {
                sparse: false,
                wide: false,
            },
            9,
            243,
        ),
        (
            Action::DirectFaceAccumulate {
                sparse: false,
                wide: true,
            },
            6,
            222,
        ),
        (
            Action::DirectFaceAccumulate {
                sparse: true,
                wide: false,
            },
            2,
            252,
        ),
        (
            Action::DirectFaceAccumulate {
                sparse: true,
                wide: true,
            },
            1,
            136,
        ),
        (Action::DirectVertexFinish, 51, 255),
        (Action::VertexExpand, 64, 192),
    ] {
        assert_eq!(action.chunk_len(), chunk);
        assert_eq!(action.control_cost(), cost);
        assert!(usize::from(cost) <= baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    }
}

#[test]
fn direct_f64_tiny_faces_keep_certification_and_opposing_error_bounds() {
    for magnitude in [f64::from_bits(1), f64::MIN_POSITIVE, f64::MAX] {
        let positions = [[0.0; 3], [magnitude, 0.0, 0.0], [0.0, magnitude, 0.0]];
        let output = run_f64(&positions, &[0, 1, 2, 0, 1, 2], Mode::Smooth).unwrap();
        assert_eq!(
            output
                .iter()
                .map(|row| row.map(f64::to_bits))
                .collect::<Vec<_>>(),
            [[0, 0, 0x3ff0_0000_0000_0000]; 6]
        );
    }
    let large = 1_152_921_504_606_846_976.0_f64;
    let positions = [
        [0.0; 3],
        [large, 0.0, 0.0],
        [0.0, large, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, large, 0.0],
        [large, 0.0, 0.0],
    ];
    let mut ids = [0, 1, 2].repeat(32);
    ids.extend([0, 3, 4]);
    ids.extend([0, 5, 6].repeat(32));
    assert_eq!(
        run_f64(&positions, &ids, Mode::Smooth),
        Err(Error::SmoothNumerical {
            vertex: 0,
            group: None,
            corner: 0,
            issue: crate::GeometryNumericIssue::UncertainDirection,
        })
    );
}
