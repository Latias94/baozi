use std::convert::Infallible;

use baozi_core::AttributeDomain;

use super::{
    Action, Buffer, Error, Input, Mode, Output, PositionSource, VertexIds, WorkEvent, Workspace,
    generate_into, stable_vertex_order, uniform_smoothing_groups,
};
use crate::GeometryNumericIssue;
use crate::precision::Estimate3;

const POSITIONS: [[f32; 3]; 3] = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const IDS: [u32; 6] = [2, 0, 1, 1, 2, 0];

fn input<'a>(positions: &'a [[f32; 3]], groups: Option<&'a [u32]>) -> Input<'a> {
    Input {
        positions,
        vertex_ids: VertexIds::Indexed(&IDS),
        smoothing_groups: groups,
    }
}

fn oracle(input: Input<'_, impl PositionSource>) -> Vec<u32> {
    let mut order: Vec<_> = (0..input.corner_count() as u32).collect();
    order.sort_unstable_by_key(|&corner| {
        let corner = corner as usize;
        let vertex = match input.vertex_ids {
            VertexIds::Indexed(ids) => ids[corner] as usize,
            VertexIds::NonIndexed => corner,
        };
        let group = input
            .smoothing_groups
            .map_or(1, |groups| groups[corner / 3]);
        (
            vertex,
            group,
            if group == 0 { corner / 3 } else { 0 },
            corner,
        )
    });
    order
}

#[test]
fn stable_buckets_and_general_groups_match_an_independent_total_order() {
    for (groups, disordered) in [
        (None, false),
        (Some([1, 1].as_slice()), false),
        (Some([7, 7].as_slice()), false),
        (Some([u32::MAX, u32::MAX].as_slice()), false),
        (Some([0, 0].as_slice()), false),
        (Some([7, 0].as_slice()), true),
        (Some([0, 7].as_slice()), false),
        (Some([9, 7].as_slice()), true),
        (Some([7, 9].as_slice()), false),
    ] {
        for supplied in [false, true] {
            let input = input(&POSITIONS, groups);
            let mut output = [[73.0; 3]; 6];
            let mut order = [u32::MAX; 6];
            let mut cursors = [u32::MAX; 3];
            let mut crosses = [Estimate3::default(); 2];
            let mut extracts = 0;
            generate_into(
                input,
                Mode::Smooth,
                Output::F64(&mut output),
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: supplied.then_some(&mut cursors),
                    face_crosses: &mut crosses,
                },
                |event| {
                    extracts += usize::from(event == WorkEvent::Begin(Action::HeapExtract));
                    Ok::<_, Infallible>(())
                },
            )
            .unwrap();
            assert_eq!(order.as_slice(), oracle(input));
            assert_eq!(output, [[0.0, 0.0, 1.0]; 6]);
            if groups.is_none() {
                assert_eq!(order, [1, 5, 2, 3, 0, 4]);
            }
            assert_eq!(cursors, if supplied { [2, 4, 6] } else { [u32::MAX; 3] });
            assert_eq!(
                extracts,
                if supplied {
                    3 * usize::from(disordered)
                } else {
                    5
                }
            );
        }
    }
}

#[test]
fn cursor_domain_bound_includes_unused_rows_without_allocating_for_larger_domains() {
    for vertices in [3, 4, 6, 7] {
        let mut positions = vec![[0.0; 3]; vertices];
        positions[..3].copy_from_slice(&POSITIONS);
        let input = input(&positions, None);
        let expected = if vertices <= IDS.len() { vertices } else { 0 };
        assert_eq!(input.vertex_cursor_count(Mode::Smooth), expected);
        assert_eq!(input.vertex_cursor_count(Mode::Flat), 0);
        let mut order = [u32::MAX; 6];
        let mut cursors = vec![u32::MAX; expected];
        let mut output = [[73.0; 3]; 6];
        let mut crosses = [Estimate3::default(); 2];
        generate_into(
            input,
            Mode::Smooth,
            Output::F32(&mut output),
            Workspace {
                corner_order: &mut order,
                vertex_cursors: (!cursors.is_empty()).then_some(cursors.as_mut_slice()),
                face_crosses: &mut crosses,
            },
            |_| Ok::<_, Infallible>(()),
        )
        .unwrap();
        assert_eq!(order.as_slice(), oracle(input));
        assert_eq!(output, [[0.0, 0.0, 1.0]; 6]);
    }
    let nonindexed = Input {
        positions: POSITIONS.as_slice(),
        vertex_ids: VertexIds::NonIndexed,
        smoothing_groups: None,
    };
    assert_eq!(nonindexed.vertex_cursor_count(Mode::Smooth), 0);
    let single = Input {
        vertex_ids: VertexIds::Indexed(&[2, 0, 1]),
        ..nonindexed
    };
    assert_eq!(single.vertex_cursor_count(Mode::Smooth), 0);
    assert_eq!(single.vertex_cursor_count(Mode::Flat), 0);
    let empty = Input {
        vertex_ids: VertexIds::Indexed(&[]),
        ..nonindexed
    };
    assert_eq!(empty.vertex_cursor_count(Mode::Smooth), 0);
}

#[test]
fn supplied_cursor_shapes_are_checked_before_any_workspace_mutation() {
    let mut larger_positions = POSITIONS.to_vec();
    larger_positions.extend([[0.0; 3]; 4]);
    for (input, mode, actual, expected) in [
        (input(&POSITIONS, None), Mode::Smooth, 0, 3),
        (input(&POSITIONS, None), Mode::Smooth, 2, 3),
        (input(&POSITIONS, None), Mode::Smooth, 4, 3),
        (input(&POSITIONS, None), Mode::Flat, 3, 0),
        (input(&larger_positions, None), Mode::Smooth, 1, 0),
        (
            Input {
                positions: POSITIONS.as_slice(),
                vertex_ids: VertexIds::Indexed(&[2, 0, 1]),
                smoothing_groups: None,
            },
            Mode::Smooth,
            3,
            0,
        ),
        (
            Input {
                positions: POSITIONS.as_slice(),
                vertex_ids: VertexIds::NonIndexed,
                smoothing_groups: None,
            },
            Mode::Smooth,
            1,
            0,
        ),
    ] {
        let corners = input.corner_count();
        let grouping = input.needs_grouping(mode);
        let mut output = vec![[73.0; 3]; if grouping { corners } else { corners / 3 }];
        let mut order = vec![u32::MAX; if grouping { corners } else { 0 }];
        let mut cursors = vec![u32::MAX; actual];
        let mut crosses = vec![Estimate3::default(); if grouping { corners / 3 } else { 0 }];
        let mut events = Vec::new();
        assert_eq!(
            generate_into(
                input,
                mode,
                Output::F32(&mut output),
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: Some(&mut cursors),
                    face_crosses: &mut crosses,
                },
                |event| {
                    events.push(event);
                    Ok::<_, Infallible>(())
                },
            ),
            Err(Error::BufferLength {
                buffer: Buffer::VertexCursors,
                expected,
                actual,
            })
        );
        assert_eq!(events, [WorkEvent::Checkpoint]);
        assert!(output.iter().all(|row| *row == [73.0; 3]));
        assert!(order.iter().all(|slot| *slot == u32::MAX));
        assert!(cursors.iter().all(|slot| *slot == u32::MAX));
        assert!(
            crosses
                .iter()
                .all(|cross| { cross.value == [0.0; 3] && cross.abs_error == [0.0; 3] })
        );
    }
}

#[test]
fn ungrouped_inputs_require_face_rows_and_reject_retired_scratch_before_any_mutation() {
    let nonindexed = POSITIONS.repeat(2);
    for input in [
        Input {
            positions: nonindexed.as_slice(),
            vertex_ids: VertexIds::NonIndexed,
            smoothing_groups: Some(&[0, 7]),
        },
        Input {
            positions: POSITIONS.as_slice(),
            vertex_ids: VertexIds::Indexed(&[2, 0, 1]),
            smoothing_groups: Some(&[0]),
        },
    ] {
        for mode in [Mode::Flat, Mode::Smooth] {
            let corners = input.corner_count();
            let faces = corners / 3;
            for (buffer, actual) in [
                (Buffer::Output, faces - 1),
                (Buffer::Output, faces + 1),
                (Buffer::Output, corners),
                (Buffer::CornerOrder, corners),
                (Buffer::FaceCrosses, corners / 3),
            ] {
                let mut output = vec![
                    [73.0; 3];
                    if buffer == Buffer::Output {
                        actual
                    } else {
                        faces
                    }
                ];
                let mut order = vec![
                    u32::MAX;
                    if buffer == Buffer::CornerOrder {
                        actual
                    } else {
                        0
                    }
                ];
                let mut crosses = vec![
                    Estimate3 {
                        value: [73.0; 3],
                        abs_error: [0.0; 3],
                    };
                    if buffer == Buffer::FaceCrosses {
                        actual
                    } else {
                        0
                    }
                ];
                let mut events = Vec::new();
                assert_eq!(
                    generate_into(
                        input,
                        mode,
                        Output::F32(&mut output),
                        Workspace {
                            corner_order: &mut order,
                            vertex_cursors: None,
                            face_crosses: &mut crosses,
                        },
                        |event| {
                            events.push(event);
                            Ok::<_, Infallible>(())
                        },
                    ),
                    Err(Error::BufferLength {
                        buffer,
                        expected: if buffer == Buffer::Output { faces } else { 0 },
                        actual,
                    })
                );
                assert_eq!(events, [WorkEvent::Checkpoint]);
                assert!(output.iter().all(|row| *row == [73.0; 3]));
                assert!(order.iter().all(|slot| *slot == u32::MAX));
                assert!(
                    crosses
                        .iter()
                        .all(|cross| cross.value == [73.0; 3] && cross.abs_error == [0.0; 3])
                );
            }
        }
    }
}

#[test]
fn equal_vertex_and_corner_counts_still_group_shared_indexed_faces() {
    let positions = [
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [2.0; 3],
        [3.0; 3],
    ];
    let ids = [0, 1, 2, 0, 3, 1];
    let input = Input {
        positions: positions.as_slice(),
        vertex_ids: VertexIds::Indexed(&ids),
        smoothing_groups: None,
    };
    assert!(input.needs_grouping(Mode::Smooth));
    assert!(!super::direct::candidate(input, Mode::Smooth));
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    let shared = [0.0, diagonal, diagonal];
    let expected = [
        shared,
        shared,
        [0.0, 0.0, 1.0],
        shared,
        [0.0, 1.0, 0.0],
        shared,
    ];
    for supplied in [false, true] {
        let mut output = [[73.0; 3]; 6];
        let mut order = [u32::MAX; 6];
        let mut cursors = [u32::MAX; 6];
        let mut crosses = [Estimate3::default(); 2];
        let mut actions = Vec::new();
        generate_into(
            input,
            Mode::Smooth,
            Output::F64(&mut output),
            Workspace {
                corner_order: &mut order,
                vertex_cursors: supplied.then_some(&mut cursors),
                face_crosses: &mut crosses,
            },
            |event| {
                if let WorkEvent::Begin(action) = event {
                    actions.push(action);
                }
                Ok::<_, Infallible>(())
            },
        )
        .unwrap();
        assert_eq!(order.as_slice(), oracle(input));
        assert!(actions.contains(&Action::SmoothCandidate));
        assert_eq!(actions.contains(&Action::OrderInitChunk), !supplied);
        assert_eq!(actions.contains(&Action::ScatterChunk), supplied);
        for (actual, expected) in output.iter().zip(expected) {
            for axis in 0..3 {
                assert!((actual[axis] - expected[axis]).abs() <= 8.0 * f64::EPSILON);
            }
        }
    }
}

#[test]
fn uniform_group_chunks_never_convert_rejection_into_general_sort() {
    for (groups, uniform, chunks) in [
        (None, true, 0),
        (Some([7, 7, 7].as_slice()), true, 1),
        (Some([7, 7, 9].as_slice()), false, 1),
        (Some([7, 0, 7].as_slice()), false, 1),
        (Some([0, 7, 7].as_slice()), false, 1),
    ] {
        let mut events = Vec::new();
        assert_eq!(
            uniform_smoothing_groups(groups, &mut |event| {
                events.push(event);
                Ok::<_, usize>(())
            }),
            Ok(uniform)
        );
        assert_eq!(
            events,
            [
                WorkEvent::Begin(Action::UniformGroupChunk),
                WorkEvent::Complete
            ]
            .repeat(chunks)
        );
        if chunks != 0 {
            for reject_begin in [true, false] {
                assert_eq!(
                    uniform_smoothing_groups(groups, &mut |event| {
                        if matches!(event, WorkEvent::Begin(_)) == reject_begin {
                            Err(1)
                        } else {
                            Ok(())
                        }
                    }),
                    Err(Error::Control(1))
                );
            }
        }
    }
    let mut groups = [7; 33];
    groups[32] = 0;
    for reject_begin in [false, true] {
        let mut begins = 0;
        let result = uniform_smoothing_groups(Some(&groups), &mut |event| {
            begins += usize::from(matches!(event, WorkEvent::Begin(_)));
            if reject_begin && begins == 2 && matches!(event, WorkEvent::Begin(_)) {
                Err(2)
            } else {
                Ok(())
            }
        });
        assert_eq!(begins, 2);
        assert_eq!(
            result,
            if reject_begin {
                Err(Error::Control(2))
            } else {
                Ok(false)
            }
        );
    }
}

#[test]
fn ordering_chunk_denial_and_completion_keep_literal_physical_prefixes() {
    use Action::{
        BucketOrderScan, CursorResetChunk, HeapExtract, HeapStep, HistogramChunk, PrefixChunk,
        ScatterChunk,
    };

    const U: u32 = u32::MAX;
    const ENDS: [u32; 3] = [2, 4, 6];
    const SCATTERED: [u32; 6] = [1, 5, 2, 3, 0, 4];
    const FIRST_SORTED: [u32; 6] = [5, 1, 2, 3, 0, 4];
    assert_eq!(BucketOrderScan.chunk_len(), 16);
    assert_eq!(BucketOrderScan.control_cost(), 256);
    for (denied, reject_begin, expected_cursors, expected_order) in [
        (CursorResetChunk, true, [U; 3], [U; 6]),
        (CursorResetChunk, false, [0; 3], [U; 6]),
        (HistogramChunk, true, [0; 3], [U; 6]),
        (HistogramChunk, false, [2; 3], [U; 6]),
        (PrefixChunk, true, [2; 3], [U; 6]),
        (PrefixChunk, false, [0, 2, 4], [U; 6]),
        (ScatterChunk, true, [0, 2, 4], [U; 6]),
        (ScatterChunk, false, ENDS, SCATTERED),
        (BucketOrderScan, true, ENDS, SCATTERED),
        (BucketOrderScan, false, ENDS, SCATTERED),
        (HeapStep, true, ENDS, SCATTERED),
        (HeapStep, false, ENDS, SCATTERED),
        (HeapExtract, true, ENDS, SCATTERED),
        (HeapExtract, false, ENDS, FIRST_SORTED),
    ] {
        let mut order = [U; 6];
        let mut cursors = [U; 3];
        let mut crosses = [Estimate3::default(); 2];
        let mut output = [[73.0; 3]; 6];
        let mut active = None;
        let result = generate_into(
            input(&POSITIONS, Some(&[7, 0])),
            Mode::Smooth,
            Output::F32(&mut output),
            Workspace {
                corner_order: &mut order,
                vertex_cursors: Some(&mut cursors),
                face_crosses: &mut crosses,
            },
            |event| {
                let reject = match event {
                    WorkEvent::Begin(action) => {
                        active = Some(action);
                        reject_begin && action == denied
                    }
                    WorkEvent::Complete => active.take() == Some(denied) && !reject_begin,
                    WorkEvent::Checkpoint => false,
                };
                if reject { Err(denied) } else { Ok(()) }
            },
        );
        assert_eq!(result, Err(Error::Control(denied)));
        assert_eq!(output, [[73.0; 3]; 6]);
        assert_eq!(cursors, expected_cursors);
        assert_eq!(order, expected_order);
    }
}

#[test]
fn copy_scan_boundaries_admit_no_part_of_the_denied_chunk() {
    for corners in [0, 1, 31, 32, 33] {
        let ids = vec![0_u32; corners];
        let mut order = vec![u32::MAX; corners];
        let mut cursors = [u32::MAX];
        let mut scatters = 0;
        let result = stable_vertex_order(
            Input {
                positions: &POSITIONS[..1],
                vertex_ids: VertexIds::Indexed(&ids),
                smoothing_groups: None,
            },
            &mut order,
            &mut cursors,
            &mut |event| {
                if matches!(event, WorkEvent::Begin(Action::ScatterChunk)) {
                    scatters += 1;
                    if scatters == 2 {
                        return Err("second scatter denied");
                    }
                }
                Ok(())
            },
        );
        if corners == 33 {
            assert_eq!(result, Err(Error::Control("second scatter denied")));
            assert_eq!(cursors, [32]);
            assert_eq!(order[32], u32::MAX);
        } else {
            result.unwrap();
            assert_eq!(cursors, [corners as u32]);
        }
        for (index, value) in order.iter().take(corners.min(32)).enumerate() {
            assert_eq!(*value, index as u32);
        }
    }
}

fn check_cancelling_bucket<P: PositionSource>(positions: P) {
    let opposing = [1, 2, 0, 0, 2, 1];
    let mixed = [1, 2, 0, 1, 2, 0, 0, 2, 1];
    for (ids, groups, corner) in [
        (opposing.as_slice(), None, 2),
        (opposing.as_slice(), Some([7, 7].as_slice()), 2),
        (mixed.as_slice(), Some([9, 7, 7].as_slice()), 5),
    ] {
        for supplied in [false, true] {
            let mut output = vec![[73.0; 3]; ids.len()];
            let mut order = vec![u32::MAX; ids.len()];
            let mut cursors = [u32::MAX; 3];
            let mut crosses = vec![Estimate3::default(); ids.len() / 3];
            let result = generate_into(
                Input {
                    positions,
                    vertex_ids: VertexIds::Indexed(ids),
                    smoothing_groups: groups,
                },
                Mode::Smooth,
                Output::F64(&mut output),
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: supplied.then_some(&mut cursors),
                    face_crosses: &mut crosses,
                },
                |_| Ok::<_, Infallible>(()),
            );
            let group = groups.map(|groups| groups[corner / 3]);
            let expected = if positions.is_f64() {
                Error::SmoothNumerical {
                    vertex: 0,
                    group,
                    corner,
                    issue: GeometryNumericIssue::UncertainDirection,
                }
            } else {
                Error::InvalidSmoothSum {
                    vertex: 0,
                    group,
                    corner,
                }
            };
            assert_eq!(result, Err(expected));
            assert_eq!(output, vec![[73.0; 3]; ids.len()]);
        }
    }
}

fn check_weighted_bits<P: PositionSource>(positions: P) {
    // Each shared bucket spans multiple candidate and output chunks in both source widths.
    let ids = [0, 1, 2, 0, 3, 4].repeat(33);
    let groups = vec![7; ids.len() / 3];
    let mut mixed = groups.clone();
    // For vertex zero the inversion crosses the first scan boundary.
    mixed[16] = 0;
    for groups in [None, Some(groups.as_slice()), Some(mixed.as_slice())] {
        let mut expected = None;
        for supplied in [false, true] {
            let mut output = vec![[73.0; 3]; ids.len()];
            let mut order = vec![u32::MAX; ids.len()];
            let mut cursors = [u32::MAX; 5];
            let mut crosses = vec![Estimate3::default(); ids.len() / 3];
            generate_into(
                Input {
                    positions,
                    vertex_ids: VertexIds::Indexed(&ids),
                    smoothing_groups: groups,
                },
                Mode::Smooth,
                Output::F64(&mut output),
                Workspace {
                    corner_order: &mut order,
                    vertex_cursors: supplied.then_some(&mut cursors),
                    face_crosses: &mut crosses,
                },
                |_| Ok::<_, Infallible>(()),
            )
            .unwrap();
            let bits: Vec<_> = output.iter().map(|row| row.map(f64::to_bits)).collect();
            if let Some(expected) = &expected {
                assert_eq!(&bits, expected);
            } else {
                expected = Some(bits);
            }
        }
    }
}

#[test]
fn weighted_f32_and_f64_output_bits_match_general_order() {
    let positions = [
        [0.0_f32; 3],
        [0.5, 0.0, 0.0],
        [0.0, 0.5, 0.0],
        [0.0, 0.0, 0.25],
        [0.25, 0.0, 0.0],
    ];
    check_weighted_bits(positions.as_slice());
    let wide = positions.map(|row| row.map(f64::from));
    check_weighted_bits(wide.as_slice());
}

#[test]
fn f32_and_f64_cancellation_keep_the_original_bucket_error() {
    check_cancelling_bucket(POSITIONS.as_slice());
    let wide = POSITIONS.map(|row| row.map(f64::from));
    check_cancelling_bucket(wide.as_slice());
}

#[test]
fn face_validation_precedes_cursor_access() {
    let ids = [0, 1, 99, 0, 1, 2];
    let mut output = [[73.0; 3]; 6];
    let mut order = [u32::MAX; 6];
    let mut cursors = [u32::MAX; 3];
    let mut crosses = [Estimate3::default(); 2];
    assert_eq!(
        generate_into(
            Input {
                positions: POSITIONS.as_slice(),
                vertex_ids: VertexIds::Indexed(&ids),
                smoothing_groups: Some(&[7, 0]),
            },
            Mode::Smooth,
            Output::F32(&mut output),
            Workspace {
                corner_order: &mut order,
                vertex_cursors: Some(&mut cursors),
                face_crosses: &mut crosses,
            },
            |_| Ok::<_, Infallible>(()),
        ),
        Err(Error::VertexOutOfBounds {
            corner: 2,
            vertex: 99,
            vertex_count: 3,
        })
    );
    assert_eq!(output, [[73.0; 3]; 6]);
    assert_eq!(order, [u32::MAX; 6]);
    assert_eq!(cursors, [u32::MAX; 3]);
}

#[test]
fn general_bucket_output_denial_keeps_only_completed_rows() {
    for (reject_begin, stop, written) in [
        (true, 1, 0),
        (false, 1, 2),
        (true, 2, 2),
        (false, 2, 4),
        (true, 3, 4),
        (false, 3, 6),
    ] {
        let mut output = [[73.0; 3]; 6];
        let mut order = [u32::MAX; 6];
        let mut cursors = [u32::MAX; 3];
        let mut crosses = [Estimate3::default(); 2];
        let mut output_active = false;
        let mut begins = 0;
        let mut completes = 0;
        let result = generate_into(
            input(&POSITIONS, None),
            Mode::Smooth,
            Output::F32(&mut output),
            Workspace {
                corner_order: &mut order,
                vertex_cursors: Some(&mut cursors),
                face_crosses: &mut crosses,
            },
            |event| {
                if matches!(event, WorkEvent::Begin(Action::OutputElement)) {
                    output_active = true;
                    begins += 1;
                    if reject_begin && begins == stop {
                        return Err((reject_begin, stop));
                    }
                } else if event == WorkEvent::Complete && output_active {
                    output_active = false;
                    completes += 1;
                    if !reject_begin && completes == stop {
                        return Err((reject_begin, stop));
                    }
                }
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::Control((reject_begin, stop))));
        assert_eq!(
            (begins, completes),
            (stop, stop - usize::from(reject_begin))
        );
        let mut expected = [[73.0; 3]; 6];
        for &corner in &[1, 5, 2, 3, 0, 4][..written] {
            expected[corner] = [0.0, 0.0, 1.0];
        }
        assert_eq!(output, expected);
        assert_eq!(order, [1, 5, 2, 3, 0, 4]);
    }
}

#[test]
fn final_checkpoint_rejects_completed_bucket_output() {
    let mut output = [[73.0; 3]; 6];
    let mut order = [u32::MAX; 6];
    let mut cursors = [u32::MAX; 3];
    let mut crosses = [Estimate3::default(); 2];
    let mut checkpoints = 0;
    let result = generate_into(
        input(&POSITIONS, None),
        Mode::Smooth,
        Output::F32(&mut output),
        Workspace {
            corner_order: &mut order,
            vertex_cursors: Some(&mut cursors),
            face_crosses: &mut crosses,
        },
        |event| {
            if event == WorkEvent::Checkpoint {
                checkpoints += 1;
                if checkpoints == 5 {
                    return Err("final control");
                }
            }
            Ok(())
        },
    );
    assert_eq!(result, Err(Error::Control("final control")));
    assert_eq!(order, [1, 5, 2, 3, 0, 4]);
    assert_eq!(output, [[0.0, 0.0, 1.0]; 6]);
}

struct DirectGeometry {
    positions: baozi_core::AttributeData<'static>,
    indices: Vec<u32>,
}

impl baozi_import::Format for DirectGeometry {
    type Options = baozi_import::NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut baozi_import::RegistryBuildScope<'_>,
    ) -> Result<baozi_import::CompiledOptions<Self::Options>, baozi_import::OptionCompileError>
    {
        baozi_import::NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> baozi_import::FormatDescriptor {
        baozi_import::FormatDescriptor::builder(
            baozi_core::FormatId::new("dev.baozi.test.direct-normal").unwrap(),
            "Direct normal geometry",
        )
        .encoding(baozi_import::FormatEncoding::Binary)
        .capabilities([(
            baozi_import::FormatCapability::Geometry,
            baozi_import::CapabilityStatus::Supported,
        )])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _: &baozi_import::Probe<'_>,
        _: &baozi_import::ReadHint,
        _: &mut baozi_import::DetectionScope<'_, '_>,
    ) -> baozi_import::DetectionResult<baozi_import::DetectionOutcome> {
        Ok(baozi_import::DetectionOutcome::Match(
            baozi_import::ReadConfidence::Certain,
        ))
    }

    fn parse(
        &self,
        _: &Self::Options,
        context: &mut baozi_import::ParseContext<'_, '_>,
    ) -> baozi_import::ParseResult<()> {
        use baozi_core::AttributeData;
        use baozi_import::authoring::{
            AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring,
            GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
            Presence, SceneAuthoringBatch,
        };
        let semantic = AttributeSemantic::Position;
        let domain = AttributeDomain::Vertex;
        let mut positions = [match self.positions {
            AttributeData::DenseF32 { lanes, values } => {
                GeometryAttributeAuthoring::f32(semantic, domain, lanes, values, Presence::Absent)
            }
            AttributeData::DenseF64 { lanes, values } => {
                GeometryAttributeAuthoring::f64(semantic, domain, lanes, values)
            }
            AttributeData::SparseF32 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => GeometryAttributeAuthoring::sparse_f32(
                semantic,
                domain,
                lanes,
                logical_count,
                indices,
                values,
                default,
            ),
            AttributeData::SparseF64 {
                lanes,
                logical_count,
                indices,
                values,
                default,
            } => GeometryAttributeAuthoring::sparse_f64(
                semantic,
                domain,
                lanes,
                logical_count,
                indices,
                values,
                default,
            ),
            _ => panic!("the direct normal fixture needs floating positions"),
        }];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&self.indices),
            baozi_core::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        context.submit(
            SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                .with_scene_space(&baozi_core::SceneSpace::STANDARD_TARGET)
                .with_geometry(&meshes, &primitives, &mut positions, &[]),
        )
    }
}

fn direct_scene(
    positions: baozi_core::AttributeData<'static>,
    indices: &[u32],
) -> baozi_import::ImportReport {
    use baozi_import::{
        FormatSelection, ImportConfigOverlay, ImportOperationControl, ImportRequest,
        ImportRequestLayer, OptionCompileLimits, RegistryBuildLimits, RegistryBuilder,
    };
    let mut registry = RegistryBuilder::new();
    registry
        .register(DirectGeometry {
            positions,
            indices: indices.to_vec(),
        })
        .unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let request = registry
        .plan(
            &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
                ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
                    baozi_core::FormatId::new("dev.baozi.test.direct-normal").unwrap(),
                )),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap();
    request
        .read_bytes(
            baozi_io::AssetPath::new("direct-normal.fixture").unwrap(),
            b"direct",
            ImportOperationControl::default(),
        )
        .unwrap()
}

fn projected_bits(
    scene: &mut baozi_core::ValidatedScene,
    groups: Option<&[u32]>,
    wide_output: bool,
    reverse: bool,
) -> (AttributeDomain, Vec<[u64; 3]>, u64) {
    use crate::normals::input::{NormalInput, generate};
    use crate::operation::runtime;
    use baozi_core::__scene_integration::integration::SceneVectorValues;

    let (finished, result) =
        runtime::with_test_operation(scene, crate::PostProcessControl::default(), |operation| {
            operation
                .with_action_execution(|source, active| {
                    let primitive = source.meshes().next().unwrap().primitives().next().unwrap();
                    let mut generated = generate(
                        NormalInput::projected(
                            primitive.positions().unwrap(),
                            primitive.indices(),
                            groups,
                            primitive.indices().unwrap().len() as u32,
                            crate::NormalMode::Smooth,
                            wide_output,
                        ),
                        active,
                    )?;
                    generated.orient(reverse, active)?;
                    let bits = match generated.values() {
                        SceneVectorValues::F32(values) => {
                            assert!(!wide_output);
                            values
                                .iter()
                                .map(|row| row.map(|value| u64::from(value.to_bits())))
                                .collect()
                        }
                        SceneVectorValues::F64(values) => {
                            assert!(wide_output);
                            values.iter().map(|row| row.map(f64::to_bits)).collect()
                        }
                    };
                    let (attempted, consumed) = active
                        .work_counters(crate::PostProcessDimension::Work as usize)
                        .unwrap();
                    assert_eq!(attempted, consumed);
                    Ok::<_, crate::normals::input::InputError>((generated.domain(), bits, consumed))
                })
                .unwrap()
        });
    assert_eq!(
        finished.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    result
}

const WEIGHTED_F32: &[f32] = &[
    -0.0, 0.0, -0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.5, 2.0, 0.0, 0.0,
];
const WEIGHTED_F64: &[f64] = &[
    -0.0, 0.0, -0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.5, 2.0, 0.0, 0.0,
];

#[test]
fn production_direct_weighted_bits_cover_source_and_output_widths_independently() {
    use baozi_core::AttributeData;
    let ids = [1, 2, 0, 3, 4, 0].repeat(33);
    for data in [
        AttributeData::DenseF32 {
            lanes: 3,
            values: WEIGHTED_F32,
        },
        AttributeData::DenseF64 {
            lanes: 3,
            values: WEIGHTED_F64,
        },
    ] {
        let (mut scene, evidence) = direct_scene(data, &ids).into_parts();
        let generation = scene.generation();
        let groups = [7; 66];
        for (groups, group_actions) in [(None, 0), (Some(groups.as_slice()), 3)] {
            for wide_output in [false, true] {
                for reverse in [false, true] {
                    let (domain, bits, actions) =
                        projected_bits(&mut scene, groups, wide_output, reverse);
                    let mut expected = if wide_output {
                        [
                            [0, 0x3fe3_3333_3333_3333, 0x3fe9_9999_9999_999a],
                            [0, 0, 0x3ff0_0000_0000_0000],
                            [0, 0, 0x3ff0_0000_0000_0000],
                            [0, 0x3ff0_0000_0000_0000, 0],
                            [0, 0x3ff0_0000_0000_0000, 0],
                        ]
                    } else {
                        [
                            [0, 0x3f19_999a, 0x3f4c_cccd],
                            [0, 0, 0x3f80_0000],
                            [0, 0, 0x3f80_0000],
                            [0, 0x3f80_0000, 0],
                            [0, 0x3f80_0000, 0],
                        ]
                    };
                    if reverse {
                        let sign = if wide_output {
                            1_u64 << 63
                        } else {
                            1_u64 << 31
                        };
                        for row in &mut expected {
                            for value in row {
                                if *value != 0 {
                                    *value |= sign;
                                }
                            }
                        }
                    }
                    assert_eq!(domain, AttributeDomain::Vertex);
                    assert_eq!(bits, expected);
                    assert_eq!(
                        actions,
                        if matches!(data, AttributeData::DenseF64 { .. }) {
                            16
                        } else {
                            11
                        } + group_actions
                            + u64::from(reverse)
                    );
                }
            }
        }
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
    }
}

#[test]
fn production_sparse_unused_vertices_expand_the_same_completed_state() {
    use baozi_core::AttributeData;
    let ids = [1, 2, 0, 3, 4, 0].repeat(33);
    for data in [
        AttributeData::SparseF32 {
            lanes: 3,
            logical_count: 6,
            indices: &[1, 2, 3, 4],
            values: &WEIGHTED_F32[3..],
            default: &[0.0; 3],
        },
        AttributeData::SparseF64 {
            lanes: 3,
            logical_count: 6,
            indices: &[1, 2, 3, 4],
            values: &WEIGHTED_F64[3..],
            default: &[0.0; 3],
        },
    ] {
        let (mut scene, evidence) = direct_scene(data, &ids).into_parts();
        for wide_output in [false, true] {
            let (domain, bits, actions) = projected_bits(&mut scene, None, wide_output, false);
            let expected = if wide_output {
                [
                    [0, 0, 0x3ff0_0000_0000_0000],
                    [0, 0, 0x3ff0_0000_0000_0000],
                    [0, 0x3fe3_3333_3333_3333, 0x3fe9_9999_9999_999a],
                    [0, 0x3ff0_0000_0000_0000, 0],
                    [0, 0x3ff0_0000_0000_0000, 0],
                    [0, 0x3fe3_3333_3333_3333, 0x3fe9_9999_9999_999a],
                ]
            } else {
                [
                    [0, 0, 0x3f80_0000],
                    [0, 0, 0x3f80_0000],
                    [0, 0x3f19_999a, 0x3f4c_cccd],
                    [0, 0x3f80_0000, 0],
                    [0, 0x3f80_0000, 0],
                    [0, 0x3f19_999a, 0x3f4c_cccd],
                ]
            };
            assert_eq!(domain, AttributeDomain::Corner);
            assert_eq!(bits, expected.repeat(33));
            assert_eq!(
                actions,
                if matches!(data, AttributeData::SparseF64 { .. }) {
                    75
                } else {
                    40
                }
            );
        }
        assert!(evidence.matches_scene(&scene));
    }
}

#[test]
fn production_zero_and_mixed_groups_keep_corner_face_directions() {
    use baozi_core::AttributeData;
    let ids = [1, 2, 0, 3, 4, 0].repeat(33);
    for data in [
        AttributeData::DenseF32 {
            lanes: 3,
            values: WEIGHTED_F32,
        },
        AttributeData::DenseF64 {
            lanes: 3,
            values: WEIGHTED_F64,
        },
    ] {
        let (mut scene, evidence) = direct_scene(data, &ids).into_parts();
        for groups in [[0, 0], [0, 7], [7, 0], [7, 9], [9, 7]] {
            let source_groups = groups.repeat(33);
            let (domain, bits, actions) =
                projected_bits(&mut scene, Some(&source_groups), false, false);
            assert_eq!(domain, AttributeDomain::Corner);
            if groups == [0, 0] {
                assert_eq!(actions <= 1_024, usize::BITS == 64);
            }
            assert_eq!(
                bits,
                [
                    [0, 0, 0x3f80_0000],
                    [0, 0, 0x3f80_0000],
                    [0, 0, 0x3f80_0000],
                    [0, 0x3f80_0000, 0],
                    [0, 0x3f80_0000, 0],
                    [0, 0x3f80_0000, 0],
                ]
                .repeat(33)
            );
        }
        assert!(evidence.matches_scene(&scene));
    }
}

#[test]
fn production_sparse_scale_includes_unused_defaults_before_any_face_error() {
    use crate::normals::input::{InputError, NormalInput, generate};
    use crate::operation::runtime;
    use baozi_core::AttributeData;
    let (mut scene, evidence) = direct_scene(
        AttributeData::SparseF64 {
            lanes: 3,
            logical_count: 4,
            indices: &[0, 1, 2],
            values: &[0.0, 0.0, 0.0, f64::MIN_POSITIVE, 0.0, 0.0, 0.0, 1.0, 0.0],
            default: &[f64::MAX, 0.0, 0.0],
        },
        &[0, 1, 2, 0, 1, 2],
    )
    .into_parts();
    for wide_output in [false, true] {
        let (finished, ()) = runtime::with_test_operation(
            &mut scene,
            crate::PostProcessControl::default(),
            |operation| {
                operation
                    .with_action_execution(|source, active| {
                        let primitive =
                            source.meshes().next().unwrap().primitives().next().unwrap();
                        let result = generate(
                            NormalInput::projected(
                                primitive.positions().unwrap(),
                                primitive.indices(),
                                None,
                                6,
                                crate::NormalMode::Smooth,
                                wide_output,
                            ),
                            active,
                        );
                        assert!(matches!(
                            result,
                            Err(InputError::Kernel(Error::PositionNumerical {
                                vertex: 1,
                                component: 0,
                                issue: GeometryNumericIssue::ScalingUnderflow,
                            }))
                        ));
                        Ok::<_, InputError>(())
                    })
                    .unwrap()
            },
        );
        assert!(finished.evidence.is_none());
        assert_eq!(
            finished.terminal_cause,
            baozi_operation::StoreTerminalCause::Success
        );
    }
    assert!(evidence.matches_scene(&scene));
}

#[test]
fn production_narrow_compensation_survives_tiny_opposing_areas_with_wide_output() {
    const POSITIONS: &[f32] = &[
        0.0,
        0.0,
        0.0,
        f32::MAX,
        0.0,
        0.0,
        0.0,
        f32::MAX,
        0.0,
        f32::from_bits(1),
        0.0,
        0.0,
        0.0,
        f32::from_bits(1),
        0.0,
        0.0,
        f32::MAX,
        0.0,
        f32::MAX,
        0.0,
        0.0,
    ];
    let mut ids = [0, 1, 2].repeat(32);
    ids.extend([0, 3, 4]);
    ids.extend([0, 5, 6].repeat(32));
    let (mut scene, evidence) = direct_scene(
        baozi_core::AttributeData::DenseF32 {
            lanes: 3,
            values: POSITIONS,
        },
        &ids,
    )
    .into_parts();
    for wide_output in [false, true] {
        let (domain, bits, actions) = projected_bits(&mut scene, None, wide_output, false);
        let (positive, negative) = if wide_output {
            (0x3ff0_0000_0000_0000, 0xbff0_0000_0000_0000)
        } else {
            (0x3f80_0000, 0xbf80_0000)
        };
        assert_eq!(domain, AttributeDomain::Vertex);
        assert_eq!(
            bits,
            [
                [0, 0, positive],
                [0, 0, positive],
                [0, 0, positive],
                [0, 0, positive],
                [0, 0, positive],
                [0, 0, negative],
                [0, 0, negative],
            ]
        );
        assert_eq!(actions, 11);
    }
    assert!(evidence.matches_scene(&scene));
}

#[test]
fn production_direct_normals_feed_generated_and_subsequent_tangents() {
    for simultaneous in [false, true] {
        let mut obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\ns 1\n".to_vec();
        for _ in 0..65 {
            obj.extend_from_slice(b"f 1/1 2/2 3/3\n");
        }
        let (mut scene, _) = crate::test_fixtures::import_obj(&obj).into_parts();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let options =
            crate::TangentOptions::new(AttributeDomain::Vertex, 0, AttributeDomain::Corner);
        let report = crate::generate_normals(
            &mut scene,
            target,
            crate::NormalOptions::default(),
            if simultaneous {
                crate::TangentPolicy::Generate(options)
            } else {
                crate::TangentPolicy::Preserve
            },
            crate::PostProcessControl::default(),
        )
        .unwrap();
        assert!(report.matches_scene(&scene));
        if !simultaneous {
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let report = crate::generate_tangents(
                &mut scene,
                target,
                options,
                crate::PostProcessControl::default(),
            )
            .unwrap();
            assert!(report.matches_scene(&scene));
        }
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        assert_eq!(primitive.normals(AttributeDomain::Vertex).unwrap().len(), 3);
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        let tangent = primitive
            .attribute(
                baozi_core::AttributeSemanticRef::Tangent,
                AttributeDomain::Corner,
            )
            .unwrap();
        assert_eq!(tangent.len(), 195);
        let baozi_core::AttributeData::DenseF32 { lanes: 4, values } = tangent.data() else {
            panic!("direct F32 normals must retain F32 tangent output");
        };
        for row in values.chunks_exact(4) {
            assert_eq!(
                row.iter().copied().map(f32::to_bits).collect::<Vec<_>>(),
                [0x3f80_0000, 0, 0, 0x3f80_0000]
            );
        }
    }
}
