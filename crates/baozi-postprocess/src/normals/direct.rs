use baozi_core::AttributeDomain;

use super::{
    Action, Buffer, Error, Input, Mode, Output, PositionSource, WorkEvent, check_input,
    check_length, finish_area, finish_face, primitive_scale, read_face_cross, run_action,
    uniform_smoothing_groups,
};
use crate::precision::{self, AreaAccumulator3};

#[derive(Clone, Copy)]
pub(crate) struct VertexSum {
    area: AreaAccumulator3,
    first_corner: u32,
}

impl Default for VertexSum {
    fn default() -> Self {
        Self {
            area: AreaAccumulator3::default(),
            first_corner: u32::MAX,
        }
    }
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
    mut output: Output<'_>,
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<Option<AttributeDomain>, Error<E>> {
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
    let mut all_referenced = true;
    let finish_action = Action::DirectVertexFinish;
    for start in (0..vertices).step_by(finish_action.chunk_len()) {
        let end = start + (vertices - start).min(finish_action.chunk_len());
        let finished = run_action(&mut control, finish_action, || {
            for (vertex, state) in (start..end).zip(&states[start..end]) {
                let first = state.first_corner;
                if first == u32::MAX {
                    all_referenced = false;
                    continue;
                }
                let corner = first as usize;
                let group = input.smoothing_groups.map(|groups| groups[corner / 3]);
                let Some(normal) = finish_area(&state.area, wide, vertex, group, corner)? else {
                    return Ok(false);
                };
                output.write_rows(&[vertex], normal);
            }
            Ok(true)
        })?;
        if !finished {
            // The caller reuses the output in the ordered bucket pass.
            return Ok(None);
        }
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    Ok(Some(if all_referenced {
        AttributeDomain::Vertex
    } else {
        AttributeDomain::Corner
    }))
}
