//! Budgeted contributions from one selected run of surface partitions.

use std::cell::Cell;
use std::ops::Range;

use baozi_operation::{StorePlanError, StoreRuntimeError};

use super::{InputError, NormalInput, observe, run_copy_action};
use crate::GeometryNumericIssue;
use crate::normals::kernel::{self, Action, PositionSource, WorkEvent};
use crate::operation::runtime::{ActiveRuntime, ScratchVec, run_unit};
use crate::precision::{Estimate3, Pow2Scale, common_scale};

struct Face {
    cross: Estimate3,
    source_vertices: [u64; 3],
    vertices: [u32; 3],
    member: usize,
    local_face: u32,
    group: u32,
}

pub(crate) struct SharedContributions {
    faces: ScratchVec<Face>,
    order: ScratchVec<usize>,
}

impl SharedContributions {
    pub(crate) fn group<'a>(
        members: impl Iterator<Item = (NormalInput<'a>, &'a [[u32; 3]])> + Clone,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Self, InputError> {
        observe(operation, WorkEvent::Checkpoint)?;
        let mut corner_count = 0_usize;
        for (source, _) in members.clone() {
            corner_count = run_unit(operation, || {
                corner_count.checked_add(source.corner_count as usize)
            })?
            .ok_or(StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?;
        }
        let mut faces = ScratchVec::new(operation, corner_count / 3)?;
        let action = Action::SharedFaceKey;
        for (member, (source, rows)) in members.enumerate() {
            let input = source.kernel_input();
            let count = kernel::check_input(input).map_err(InputError::Kernel)?;
            let groups = input
                .smoothing_groups
                .expect("shared input has explicit Face groups");
            for start in (0..count).step_by(action.chunk_len()) {
                run_copy_action(operation, action, || {
                    let end = start + (count - start).min(action.chunk_len());
                    for (offset, &group) in groups[start..end].iter().enumerate() {
                        let local_face = start + offset;
                        let vertices = [0, 1, 2].map(|lane| input.vertex(3 * local_face + lane));
                        faces.values_mut().push(Face {
                            cross: Estimate3::default(),
                            source_vertices: vertices.map(|vertex| source_vertex(rows[vertex])),
                            vertices: vertices.map(|vertex| vertex as u32),
                            member,
                            local_face: local_face as u32,
                            group,
                        });
                    }
                })?;
            }
        }
        let mut order = ScratchVec::new(operation, corner_count)?;
        for start in (0..corner_count).step_by(32) {
            let end = start + (corner_count - start).min(32);
            run_copy_action(operation, Action::OrderInitChunk, || {
                order.values_mut().extend(start..end);
            })?;
        }
        kernel::heapsort(
            order.values_mut(),
            Action::SharedHeapStep,
            |left, right| (key(faces.values(), left), left) < (key(faces.values(), right), right),
            &mut |event| observe(operation, event),
        )
        .map_err(InputError::Kernel)?;
        observe(operation, WorkEvent::Checkpoint)?;
        Ok(Self { faces, order })
    }

    pub(crate) fn mark_shared(
        &self,
        operation: &mut ActiveRuntime<'_>,
        mut mark: impl FnMut(usize),
    ) -> Result<(), InputError> {
        let faces = self.faces.values();
        let order = self.order.values();
        let action = Action::SharedCornerScan;
        // Equal keys are ordered by original corner, so each member boundary is adjacent.
        for start in (1..order.len()).step_by(action.chunk_len()) {
            let end = start + (order.len() - start).min(action.chunk_len());
            run_copy_action(operation, action, || {
                for pair in order[start - 1..end].windows(2) {
                    let (left, right) = (pair[0], pair[1]);
                    let (a, b) = (faces[left / 3].member, faces[right / 3].member);
                    if a != b && key(faces, left) == key(faces, right) {
                        mark(a);
                        mark(b);
                    }
                }
            })?;
        }
        Ok(())
    }

    pub(crate) fn evaluate_member(
        &mut self,
        faces: Range<usize>,
        source: NormalInput<'_>,
        rows: &[[u32; 3]],
        scale: Option<Pow2Scale>,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<(), InputError> {
        let input = source.kernel_input();
        let wide = scale.is_some();
        let action = Action::SharedFaceEvaluate {
            sparse: input.positions.is_sparse(),
            wide,
        };
        let mut control = |event| observe(operation, event);
        for chunk in self.faces.values_mut()[faces].chunks_mut(action.chunk_len()) {
            kernel::run_action(&mut control, action, || {
                for face in chunk {
                    let local = face.local_face as usize;
                    face.cross = kernel::read_keyed_face_cross(input, local, scale, |vertex| {
                        source_vertex(rows[vertex])
                    })?;
                    kernel::finish_face(face.cross, local, wide, false)?;
                }
                Ok(())
            })
            .map_err(InputError::Kernel)?;
        }
        Ok(())
    }

    pub(crate) fn retain_shared(
        &mut self,
        operation: &mut ActiveRuntime<'_>,
        includes: impl Fn(usize) -> bool,
    ) -> Result<(), InputError> {
        let faces = self.faces.values();
        let order = self.order.values_mut();
        let action = Action::SharedCornerScan;
        let mut kept = 0;
        for start in (0..order.len()).step_by(action.chunk_len()) {
            let end = start + (order.len() - start).min(action.chunk_len());
            run_copy_action(operation, action, || {
                for row in start..end {
                    let corner = order[row];
                    if includes(faces[corner / 3].member) {
                        order[kept] = corner;
                        kept += 1;
                    }
                }
            })?;
        }
        order.truncate(kept);
        Ok(())
    }

    pub(crate) fn finish(
        self,
        wide: bool,
        operation: &mut ActiveRuntime<'_>,
        mut publish: impl FnMut(usize, usize, [f64; 3]) -> Result<(), GeometryNumericIssue>,
    ) -> Result<(), (usize, InputError)> {
        let faces = self.faces.values();
        let mut control = |event| observe(operation, event);
        control(WorkEvent::Checkpoint).map_err(|cause| (0, InputError::Runtime(cause)))?;
        let first_member = Cell::new(0);
        kernel::finish_smooth_buckets(
            self.order.values(),
            wide,
            true,
            |corner| key(faces, corner),
            |corner| {
                let face = &faces[corner / 3];
                first_member.set(face.member);
                (
                    face.vertices[corner % 3] as usize,
                    Some(face.group),
                    3 * face.local_face as usize + corner % 3,
                )
            },
            |corner| faces[corner / 3].cross,
            |rows, normal| {
                for &corner in rows {
                    let face = &faces[corner / 3];
                    publish(
                        face.member,
                        3 * face.local_face as usize + corner % 3,
                        normal,
                    )?;
                }
                Ok(())
            },
            &mut control,
        )
        .map_err(|cause| (first_member.get(), InputError::Kernel(cause)))?;
        control(WorkEvent::Checkpoint).map_err(|cause| (0, InputError::Runtime(cause)))?;
        Ok(())
    }
}

pub(crate) fn shared_scale<'a>(
    sources: impl Iterator<Item = Option<NormalInput<'a>>> + Clone,
    operation: &mut ActiveRuntime<'_>,
) -> Result<Option<Pow2Scale>, InputError> {
    for source in sources.clone() {
        if run_unit(operation, || source.is_some_and(|s| s.positions.is_f64()))? {
            // All shared contributions use the same area units.
            let mut maximum = 0.0_f64;
            for source in sources {
                let Some(source) = run_unit(operation, || source)? else {
                    continue;
                };
                let magnitude = source
                    .positions
                    .maximum_magnitude(&mut |event| observe(operation, event))
                    .map_err(InputError::Kernel)?;
                maximum = maximum.max(magnitude);
            }
            return Ok(Some(run_copy_action(
                operation,
                Action::PrimitiveScale,
                || common_scale(maximum),
            )?));
        }
    }
    Ok(None)
}

fn source_vertex([low, high, _]: [u32; 3]) -> u64 {
    u64::from(low) | (u64::from(high) << 32)
}

fn key(faces: &[Face], corner: usize) -> (u64, u32, usize) {
    let face = &faces[corner / 3];
    let hard_face = if face.group == 0 { corner / 3 } else { 0 };
    (face.source_vertices[corner % 3], face.group, hard_face)
}
