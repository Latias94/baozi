#![allow(
    clippy::result_large_err,
    reason = "runtime and kernel failures stay inline when allocation or cancellation rejects work"
)]

use baozi_core::__scene_integration::integration::{SceneGeneratedVectorBuffer, SceneVectorValues};
use baozi_core::{AttributeDomain, AttributeRef};
use baozi_operation::{StorePlanError, StoreRuntimeError};

use super::kernel::{self, PositionSource, direct};
use super::options::NormalMode;
use crate::PostProcessDimension;
use crate::operation::runtime::{ActiveRuntime, ScratchVec};

#[path = "shared.rs"]
mod shared;
pub(crate) use shared::{SharedContributions, shared_scale};

#[derive(Debug)]
pub(crate) enum InputError {
    Kernel(kernel::Error<StoreRuntimeError<PostProcessDimension>>),
    Runtime(StoreRuntimeError<PostProcessDimension>),
}

impl From<StoreRuntimeError<PostProcessDimension>> for InputError {
    fn from(cause: StoreRuntimeError<PostProcessDimension>) -> Self {
        Self::Runtime(cause)
    }
}

/// Source payloads remain borrowed until generation finishes; no position projection is retained.
pub(crate) struct NormalInput<'a> {
    corner_count: u32,
    positions: kernel::BoundPositions<'a>,
    indices: Option<&'a [u32]>,
    smoothing_groups: Option<&'a [u32]>,
    mode: NormalMode,
    wide_output: bool,
}

/// Only the generated values and their actual domain survive into the Scene transaction.
pub(crate) struct GeneratedNormals {
    normals: NormalValues,
    domain: AttributeDomain,
}

enum NormalValues {
    F32(ScratchVec<[f32; 3]>),
    F64(ScratchVec<[f64; 3]>),
}

impl NormalValues {
    fn new(
        operation: &mut ActiveRuntime<'_>,
        count: usize,
        wide: bool,
    ) -> Result<Self, InputError> {
        if wide {
            let mut values = ScratchVec::new(operation, count)?;
            for start in (0..count).step_by(32) {
                let length = (count - start).min(32);
                run_copy_action(operation, kernel::Action::ScratchChunk, || {
                    for _ in 0..length {
                        values.values_mut().push([0.0_f64; 3]);
                    }
                })?;
            }
            Ok(Self::F64(values))
        } else {
            let mut values = ScratchVec::new(operation, count)?;
            for start in (0..count).step_by(32) {
                let length = (count - start).min(32);
                run_copy_action(operation, kernel::Action::ScratchChunk, || {
                    for _ in 0..length {
                        values.values_mut().push([0.0_f32; 3]);
                    }
                })?;
            }
            Ok(Self::F32(values))
        }
    }

    fn output(&mut self) -> kernel::Output<'_> {
        match self {
            Self::F32(values) => kernel::Output::F32(values.values_mut()),
            Self::F64(values) => kernel::Output::F64(values.values_mut()),
        }
    }

    fn expand(
        self,
        indices: &[u32],
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Self, InputError> {
        observe(operation, kernel::WorkEvent::Checkpoint)?;
        let action = kernel::Action::VertexExpand;
        let expanded = match self {
            Self::F32(vertices) => {
                let mut corners = ScratchVec::new(operation, indices.len())?;
                for chunk in indices.chunks(action.chunk_len()) {
                    run_copy_action(operation, action, || {
                        for &vertex in chunk {
                            corners
                                .values_mut()
                                .push(vertices.values()[vertex as usize]);
                        }
                    })?;
                }
                Self::F32(corners)
            }
            Self::F64(vertices) => {
                let mut corners = ScratchVec::new(operation, indices.len())?;
                for chunk in indices.chunks(action.chunk_len()) {
                    run_copy_action(operation, action, || {
                        for &vertex in chunk {
                            corners
                                .values_mut()
                                .push(vertices.values()[vertex as usize]);
                        }
                    })?;
                }
                Self::F64(corners)
            }
        };
        observe(operation, kernel::WorkEvent::Checkpoint)?;
        Ok(expanded)
    }
}

enum DirectStates {
    Narrow(ScratchVec<direct::Narrow>),
    Wide(ScratchVec<direct::Wide>),
}

impl DirectStates {
    fn new(
        operation: &mut ActiveRuntime<'_>,
        count: usize,
        wide: bool,
    ) -> Result<Self, InputError> {
        if wide {
            let mut states = ScratchVec::new(operation, count)?;
            for start in (0..count).step_by(32) {
                let length = (count - start).min(32);
                run_copy_action(operation, kernel::Action::ScratchChunk, || {
                    for _ in 0..length {
                        states.values_mut().push(direct::Wide::default());
                    }
                })?;
            }
            Ok(Self::Wide(states))
        } else {
            let mut states = ScratchVec::new(operation, count)?;
            for start in (0..count).step_by(32) {
                let length = (count - start).min(32);
                run_copy_action(operation, kernel::Action::ScratchChunk, || {
                    for _ in 0..length {
                        states.values_mut().push(direct::Narrow::default());
                    }
                })?;
            }
            Ok(Self::Narrow(states))
        }
    }

    fn values(&mut self) -> direct::States<'_> {
        match self {
            Self::Narrow(states) => direct::States::Narrow(states.values_mut()),
            Self::Wide(states) => direct::States::Wide(states.values_mut()),
        }
    }
}

impl GeneratedNormals {
    pub(crate) fn shared(
        corner_count: u32,
        wide_output: bool,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Self, InputError> {
        Ok(Self {
            normals: NormalValues::new(operation, corner_count as usize, wide_output)?,
            domain: AttributeDomain::Corner,
        })
    }

    pub(crate) fn publish_shared_row(
        &mut self,
        corner: usize,
        normal: [f64; 3],
    ) -> Result<(), crate::GeometryNumericIssue> {
        self.normals.output().publish_rows(&[corner], normal)
    }

    pub(crate) const fn domain(&self) -> AttributeDomain {
        self.domain
    }

    pub(crate) fn values(&self) -> SceneVectorValues<'_, 3> {
        match &self.normals {
            NormalValues::F32(values) => SceneVectorValues::F32(values.values()),
            NormalValues::F64(values) => SceneVectorValues::F64(values.values()),
        }
    }

    pub(crate) fn into_buffer(self) -> SceneGeneratedVectorBuffer<3> {
        match self.normals {
            NormalValues::F32(values) => {
                SceneGeneratedVectorBuffer::from_f32(values.into_storage())
            }
            NormalValues::F64(values) => {
                SceneGeneratedVectorBuffer::from_f64(values.into_storage())
            }
        }
    }

    pub(crate) fn orient(
        &mut self,
        reverse: bool,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<(), InputError> {
        if reverse {
            match &mut self.normals {
                NormalValues::F32(values) => {
                    for chunk in values
                        .values_mut()
                        .chunks_mut(kernel::Action::OrientElement.chunk_len())
                    {
                        run_copy_action(operation, kernel::Action::OrientElement, || {
                            for value in chunk {
                                *value = value.map(|v| if v == 0.0 { v } else { -v })
                            }
                        })?;
                    }
                }
                NormalValues::F64(values) => {
                    for chunk in values
                        .values_mut()
                        .chunks_mut(kernel::Action::OrientElement.chunk_len())
                    {
                        run_copy_action(operation, kernel::Action::OrientElement, || {
                            for value in chunk {
                                *value = value.map(|v| if v == 0.0 { v } else { -v })
                            }
                        })?;
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn generate(
    source: NormalInput<'_>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<GeneratedNormals, InputError> {
    let corners = source.corner_count;
    let faces = corners / 3;
    let input = source.kernel_input();
    let mode = match source.mode {
        NormalMode::Flat => kernel::Mode::Flat,
        NormalMode::Smooth => kernel::Mode::Smooth,
    };
    let direct_candidate = direct::candidate(input, mode);
    if direct_candidate
        && direct::eligible(input, &mut |event| observe(operation, event))
            .map_err(InputError::Kernel)?
    {
        let mut states =
            DirectStates::new(operation, input.positions.len(), input.positions.is_f64())?;
        let mut normals = NormalValues::new(operation, input.positions.len(), source.wide_output)?;
        let domain = direct::generate_into(input, states.values(), normals.output(), |event| {
            observe(operation, event)
        })
        .map_err(InputError::Kernel)?;
        drop(states);
        if domain == AttributeDomain::Corner {
            normals = normals.expand(
                source
                    .indices
                    .expect("direct accumulation has indexed corners"),
                operation,
            )?;
        }
        return Ok(GeneratedNormals { normals, domain });
    }
    let grouping = input.needs_grouping(mode);
    let output_rows = if grouping { corners } else { faces };
    let mut normals = NormalValues::new(operation, output_rows as usize, source.wide_output)?;
    let cursor_count = if direct_candidate {
        0
    } else {
        input.vertex_cursor_count(mode)
    };
    let order_count = if grouping {
        (corners as usize)
            .checked_add(cursor_count)
            .ok_or(StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?
    } else {
        0
    };
    let mut order = if grouping {
        Some(ScratchVec::new(operation, order_count)?)
    } else {
        None
    };
    let mut crosses = if grouping {
        Some(ScratchVec::new(operation, faces as usize)?)
    } else {
        None
    };
    if let Some(order) = &mut order {
        for start in (0..order_count).step_by(32) {
            let count = (order_count - start).min(32);
            run_copy_action(operation, kernel::Action::ScratchChunk, || {
                for _ in 0..count {
                    order.values_mut().push(0_usize);
                }
            })?;
        }
    }
    if let Some(crosses) = &mut crosses {
        for start in (0..faces).step_by(32) {
            let count = (faces - start).min(32);
            run_copy_action(operation, kernel::Action::ScratchChunk, || {
                for _ in 0..count {
                    crosses.values_mut().push(crate::precision::Estimate3 {
                        value: [0.0; 3],
                        abs_error: [0.0; 3],
                    });
                }
            })?;
        }
    }

    let (corner_order, vertex_cursors) = match order.as_mut() {
        Some(order) => {
            let (corner_order, cursors) = order.values_mut().split_at_mut(corners as usize);
            (corner_order, (cursor_count != 0).then_some(cursors))
        }
        None => (&mut [][..], None),
    };
    let workspace = kernel::Workspace {
        corner_order,
        vertex_cursors,
        face_crosses: crosses
            .as_mut()
            .map_or(&mut [][..], |crosses| crosses.values_mut().as_mut_slice()),
    };
    let rows = if source.indices.is_none() {
        input.positions.dense_f32_rows()
    } else {
        None
    };
    let output = normals.output();
    let observer = |event| observe(operation, event);
    match rows {
        Some(positions) => kernel::generate_into(
            kernel::Input {
                positions,
                vertex_ids: input.vertex_ids,
                smoothing_groups: input.smoothing_groups,
            },
            mode,
            output,
            workspace,
            observer,
        ),
        None => kernel::generate_into(input, mode, output, workspace, observer),
    }
    .map_err(InputError::Kernel)?;
    drop(crosses);
    drop(order);
    Ok(GeneratedNormals {
        normals,
        domain: if grouping {
            AttributeDomain::Corner
        } else {
            AttributeDomain::Face
        },
    })
}

impl<'a> NormalInput<'a> {
    pub(crate) fn projected(
        positions: AttributeRef<'a>,
        indices: Option<&'a [u32]>,
        smoothing_groups: Option<&'a [u32]>,
        corner_count: u32,
        mode: NormalMode,
        wide_output: bool,
    ) -> Self {
        Self {
            corner_count,
            positions: kernel::BoundPositions::new(positions),
            indices,
            smoothing_groups,
            mode,
            wide_output,
        }
    }

    fn kernel_input(&self) -> kernel::Input<'a, kernel::BoundPositions<'a>> {
        kernel::Input {
            positions: self.positions,
            vertex_ids: self
                .indices
                .map_or(kernel::VertexIds::NonIndexed, kernel::VertexIds::Indexed),
            smoothing_groups: self.smoothing_groups,
        }
    }
}

fn observe(
    operation: &mut ActiveRuntime<'_>,
    event: kernel::WorkEvent,
) -> Result<(), StoreRuntimeError<PostProcessDimension>> {
    match event {
        kernel::WorkEvent::Begin(kind) => operation.begin_action(kind.control_cost()),
        kernel::WorkEvent::Complete => operation.complete_action(),
        kernel::WorkEvent::Checkpoint => operation.checkpoint(),
    }
}

fn run_copy_action<R>(
    operation: &mut ActiveRuntime<'_>,
    kind: kernel::Action,
    action: impl FnOnce() -> R,
) -> Result<R, InputError> {
    kernel::run_action(
        &mut |event| observe(operation, event),
        kind,
        || Ok(action()),
    )
    .map_err(InputError::Kernel)
}
