use baozi_core::AttributeDomain;

use super::{
    Action, Buffer, Error, Input, Mode, Output, PositionSource, VertexIds, WorkEvent, accumulate,
    check_input, check_length, finish_face, primitive_scale, read_face_cross, run_action,
    uniform_smoothing_groups, unit_exact_source,
};
use crate::GeometryNumericIssue;
use crate::precision::{self, AreaAccumulator3, Estimate3};

#[derive(Clone, Copy)]
pub(crate) struct Narrow {
    sum: [f64; 3],
    correction: [f64; 3],
    first_corner: u32,
}

impl Default for Narrow {
    fn default() -> Self {
        Self {
            sum: [0.0; 3],
            correction: [0.0; 3],
            first_corner: u32::MAX,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Wide {
    area: AreaAccumulator3,
    first_corner: u32,
}

impl Default for Wide {
    fn default() -> Self {
        Self {
            area: AreaAccumulator3::default(),
            first_corner: u32::MAX,
        }
    }
}

pub(crate) enum States<'a> {
    Narrow(&'a mut [Narrow]),
    Wide(&'a mut [Wide]),
}

impl States<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Narrow(states) => states.len(),
            Self::Wide(states) => states.len(),
        }
    }

    fn first_corner(&self, vertex: usize) -> u32 {
        match self {
            Self::Narrow(states) => states[vertex].first_corner,
            Self::Wide(states) => states[vertex].first_corner,
        }
    }

    fn add<E>(
        &mut self,
        vertex: usize,
        corner: u32,
        cross: Estimate3,
        group: Option<u32>,
    ) -> Result<(), Error<E>> {
        match self {
            Self::Narrow(states) => {
                let state = &mut states[vertex];
                if state.first_corner == u32::MAX {
                    state.first_corner = corner;
                }
                accumulate(&mut state.sum, &mut state.correction, cross.value);
                Ok(())
            }
            Self::Wide(states) => {
                let state = &mut states[vertex];
                let first = state.first_corner;
                let first = if first == u32::MAX {
                    state.first_corner = corner;
                    corner
                } else {
                    first
                };
                precision::area_add(&mut state.area, cross).map_err(|issue| {
                    Error::SmoothNumerical {
                        vertex,
                        group,
                        corner: first as usize,
                        issue,
                    }
                })
            }
        }
    }

    fn finish<E>(
        &self,
        vertex: usize,
        group: Option<u32>,
        corner: usize,
    ) -> Result<[f64; 3], Error<E>> {
        match self {
            Self::Narrow(states) => {
                let state = &states[vertex];
                let sum = [
                    state.sum[0] + state.correction[0],
                    state.sum[1] + state.correction[1],
                    state.sum[2] + state.correction[2],
                ];
                unit_exact_source(sum).ok_or(Error::InvalidSmoothSum {
                    vertex,
                    group,
                    corner,
                })
            }
            Self::Wide(states) => {
                let numeric_error = |issue| Error::SmoothNumerical {
                    vertex,
                    group,
                    corner,
                    issue,
                };
                let estimate =
                    precision::area_finish(&states[vertex].area).map_err(numeric_error)?;
                Ok(precision::unit_estimate(estimate)
                    .map_err(|issue| {
                        numeric_error(match issue {
                            GeometryNumericIssue::ZeroVector => {
                                GeometryNumericIssue::UncertainDirection
                            }
                            issue => issue,
                        })
                    })?
                    .value)
            }
        }
    }
}

pub(crate) fn candidate(input: Input<'_, impl PositionSource>, mode: Mode) -> bool {
    mode == Mode::Smooth
        && matches!(input.vertex_ids, VertexIds::Indexed(_))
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
    mut states: States<'_>,
    mut output: Output<'_>,
    mut control: impl FnMut(WorkEvent) -> Result<(), E>,
) -> Result<AttributeDomain, Error<E>> {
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
                let cross = read_face_cross(input, face, scale)?;
                finish_face(cross, face, wide, Mode::Smooth)?;
                let group = input.smoothing_groups.map(|groups| groups[face]);
                for corner in 3 * face..3 * face + 3 {
                    states.add(input.vertex(corner), corner as u32, cross, group)?;
                }
            }
            Ok(())
        })?;
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    let mut all_referenced = true;
    let finish_action = Action::DirectVertexFinish;
    for start in (0..vertices).step_by(finish_action.chunk_len()) {
        run_action(&mut control, finish_action, || {
            let end = start + (vertices - start).min(finish_action.chunk_len());
            for vertex in start..end {
                let first = states.first_corner(vertex);
                if first == u32::MAX {
                    all_referenced = false;
                    continue;
                }
                let corner = first as usize;
                let group = input.smoothing_groups.map(|groups| groups[corner / 3]);
                let normal = states.finish(vertex, group, corner)?;
                output
                    .publish_rows(&[vertex], normal)
                    .map_err(|issue| Error::SmoothNumerical {
                        vertex,
                        group,
                        corner,
                        issue,
                    })?;
            }
            Ok(())
        })?;
    }
    control(WorkEvent::Checkpoint).map_err(Error::Control)?;
    Ok(if all_referenced {
        AttributeDomain::Vertex
    } else {
        AttributeDomain::Corner
    })
}
