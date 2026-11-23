use baozi_core::AttributeDomain;

use super::{
    Action, Buffer, Error, Input, Mode, Output, PositionSource, WorkEvent, check_input,
    check_length, finish_area, finish_face, primitive_scale, read_face_cross, read_unscaled_face,
    replay_smooth_normal, run_action, stable_vertex_order, uniform_smoothing_groups,
};
use crate::precision::{self, AreaAccumulator3};

const LOCAL_REPLAY_CAPACITY: usize = 32;

#[derive(Clone, Copy)]
pub(crate) struct VertexSum {
    area: AreaAccumulator3,
    first_corner: u32,
    needs_replay: bool,
}

impl Default for VertexSum {
    fn default() -> Self {
        Self {
            area: AreaAccumulator3::default(),
            first_corner: u32::MAX,
            needs_replay: false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Finish {
    Complete(AttributeDomain),
    Replay(VertexFinish),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct VertexFinish {
    next_vertex: usize,
    domain: AttributeDomain,
}

pub(crate) fn candidate(input: Input<'_, impl PositionSource>, mode: Mode) -> bool {
    input.needs_grouping(mode)
        && input.positions.len() != 0
        && input.positions.len() < input.corner_count()
}

pub(crate) fn eligible<E>(
    input: Input<'_, impl PositionSource>,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<bool, Error<E>> {
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    check_input(input)?;
    uniform_smoothing_groups(input.smoothing_groups, control)
}

pub(crate) fn generate_into<E>(
    input: Input<'_, impl PositionSource>,
    states: &mut [VertexSum],
    output: &mut Output<'_>,
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<Finish, Error<E>> {
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let faces = check_input(input)?;
    let vertices = input.positions.len();
    check_length(Buffer::VertexAccumulators, vertices, states.len())?;
    check_length(Buffer::Output, vertices, output.len())?;
    let wide = input.positions.is_f64();
    let scale = primitive_scale(input.positions, &mut control)?;
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let face_action = Action::DirectFaceAccumulate {
        sparse: input.positions.is_sparse(),
        wide,
    };
    for start in (0..faces).step_by(face_action.chunk_len()) {
        run_action(&mut control, face_action, || {
            let end = start + (faces - start).min(face_action.chunk_len());
            for face in start..end {
                let cross = read_face_cross(input, face, scale, true, std::convert::identity)?;
                finish_face(cross, face, wide, false)?;
                let group = input.smoothing_groups.map(|groups| groups[face]);
                for corner in 3 * face..3 * face + 3 {
                    let vertex = input.vertex(corner);
                    let state = &mut states[vertex];
                    if state.first_corner == u32::MAX {
                        state.first_corner = corner as u32;
                    }
                    if wide {
                        precision::area_add(&mut state.area, cross).map_err(|issue| {
                            Error::SmoothNumerical {
                                vertex,
                                group,
                                corner: state.first_corner as usize,
                                issue,
                            }
                        })?;
                    } else {
                        precision::area_add_f32(&mut state.area, cross);
                    }
                }
            }
            Ok(())
        })?;
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    finish_vertices(
        input,
        states,
        output,
        VertexFinish {
            next_vertex: 0,
            domain: AttributeDomain::Vertex,
        },
        None,
        &mut control,
    )
}

/// Resumes the same validated input, accumulators and output with caller-owned corner scratch.
pub(crate) fn replay_into<E>(
    input: Input<'_, impl PositionSource>,
    states: &mut [VertexSum],
    output: &mut Output<'_>,
    pending: VertexFinish,
    corner_order: &mut [u32],
    vertex_ends: &mut [u32],
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<AttributeDomain, Error<E>> {
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    check_length(
        Buffer::CornerOrder,
        input.corner_count(),
        corner_order.len(),
    )?;
    check_length(Buffer::VertexCursors, states.len(), vertex_ends.len())?;
    stable_vertex_order(input, corner_order, vertex_ends, &mut control)?;
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let Finish::Complete(domain) = finish_vertices(
        input,
        states,
        output,
        pending,
        Some((corner_order, vertex_ends)),
        &mut control,
    )?
    else {
        unreachable!("the corner order is available for every pending vertex");
    };
    Ok(domain)
}

fn collect_incident_corners<E>(
    input: Input<'_, impl PositionSource>,
    vertex: usize,
    incident: &mut [u32; LOCAL_REPLAY_CAPACITY],
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<Option<usize>, Error<E>> {
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let corners = input.corner_count();
    let mut count = 0;
    for start in (0..corners).step_by(32) {
        let end = start + (corners - start).min(32);
        let overflowed = run_action(control, Action::HistogramChunk, || {
            for corner in start..end {
                if input.vertex(corner) != vertex {
                    continue;
                }
                if count == incident.len() {
                    return Ok(true);
                }
                incident[count] = corner as u32;
                count += 1;
            }
            Ok(false)
        })?;
        if overflowed {
            return Ok(None);
        }
    }
    Ok(Some(count))
}

fn finish_vertices<E>(
    input: Input<'_, impl PositionSource>,
    states: &mut [VertexSum],
    output: &mut Output<'_>,
    mut finish: VertexFinish,
    ordered: Option<(&[u32], &[u32])>,
    control: &mut impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<Finish, Error<E>> {
    let wide = input.positions.is_f64();
    let action = Action::DirectVertexFinish;
    // Allow one source scan before requesting the stable corner order.
    let mut scanned = false;
    while finish.next_vertex < states.len() {
        let start = finish.next_vertex;
        if states[start].needs_replay {
            debug_assert!(!wide, "exact replay requires narrow source positions");
            let mut incident;
            let corners = match ordered {
                Some((order, ends)) => {
                    let first = if start == 0 {
                        0
                    } else {
                        ends[start - 1] as usize
                    };
                    &order[first..ends[start] as usize]
                }
                None if !scanned => {
                    scanned = true;
                    incident = [0; LOCAL_REPLAY_CAPACITY];
                    let Some(count) =
                        collect_incident_corners(input, start, &mut incident, control)?
                    else {
                        return Ok(Finish::Replay(finish));
                    };
                    &incident[..count]
                }
                None => return Ok(Finish::Replay(finish)),
            };
            let corner = states[start].first_corner as usize;
            let group = input.smoothing_groups.map(|groups| groups[corner / 3]);
            let normal = replay_smooth_normal(
                corners.iter().map(|&corner| corner as usize),
                start,
                group,
                corner,
                |corner| {
                    read_unscaled_face(input.positions, input.face_vertices(corner / 3)).map(Some)
                },
                control,
            )?;
            run_action(control, Action::OutputElement, || {
                output.write_rows([start], normal);
                states[start].needs_replay = false;
                Ok(())
            })?;
            finish.next_vertex += 1;
            continue;
        }

        let end = start + (states.len() - start).min(action.chunk_len());
        run_action(control, action, || {
            for state in &mut states[start..end] {
                let vertex = finish.next_vertex;
                let first = state.first_corner;
                if first == u32::MAX {
                    finish.domain = AttributeDomain::Corner;
                } else {
                    let corner = first as usize;
                    let group = input.smoothing_groups.map(|groups| groups[corner / 3]);
                    let Some(normal) = finish_area(&state.area, wide, vertex, group, corner)?
                    else {
                        // Resolve this vertex before a later finish can report an error.
                        state.needs_replay = true;
                        break;
                    };
                    output.write_rows([vertex], normal);
                }
                finish.next_vertex += 1;
            }
            Ok(())
        })?;
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    Ok(Finish::Complete(finish.domain))
}
