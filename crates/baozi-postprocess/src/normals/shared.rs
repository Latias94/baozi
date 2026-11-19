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
    required: bool,
}

pub(crate) struct SharedContributions {
    faces: ScratchVec<Face>,
    order: ScratchVec<usize>,
    face_failure: Option<(usize, InputError)>,
    evaluate_until: usize,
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
                            required: false,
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
        Ok(Self {
            evaluate_until: faces.values().len(),
            faces,
            order,
            face_failure: None,
        })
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

    /// Returns whether the member precedes the first failed face and needs normal output.
    pub(crate) fn evaluate_member(
        &mut self,
        faces: Range<usize>,
        source: NormalInput<'_>,
        rows: &[[u32; 3]],
        scale: Option<Pow2Scale>,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<bool, InputError> {
        let input = source.kernel_input();
        let wide = scale.is_some();
        let action = Action::SharedFaceEvaluate {
            sparse: input.positions.is_sparse(),
            wide,
        };
        let mut start = faces.start;
        while start < faces.end.min(self.evaluate_until) {
            let end = start + (faces.end.min(self.evaluate_until) - start).min(action.chunk_len());
            let prefix_only = self.face_failure.is_some();
            let result = kernel::run_action(&mut |event| observe(operation, event), action, || {
                for face in &mut self.faces.values_mut()[start..end] {
                    if prefix_only && !face.required {
                        continue;
                    }
                    let local = face.local_face as usize;
                    let cross = kernel::read_keyed_face_cross(input, local, scale, |vertex| {
                        source_vertex(rows[vertex])
                    })
                    .and_then(|cross| {
                        kernel::finish_face(cross, local, wide, false)?;
                        Ok(cross)
                    });
                    match cross {
                        Ok(cross) => face.cross = cross,
                        // A witnessed zero area contributes exactly zero to earlier buckets.
                        Err(cause) if prefix_only && exact_degenerate_face(&cause).is_some() => {}
                        Err(cause) => return Err(cause),
                    }
                }
                Ok(())
            });
            let Err(cause) = result else {
                start = end;
                continue;
            };
            if matches!(cause, kernel::Error::Control(_)) {
                return Err(InputError::Kernel(cause));
            }
            let Some(face) = exact_degenerate_face(&cause) else {
                return Err(self
                    .face_failure
                    .take()
                    .map_or(InputError::Kernel(cause), |(_, first)| first));
            };
            // Leave the zero cross in place and request only missing contributions to the prefix.
            let member = self.faces.values()[start].member;
            self.face_failure = Some((member, InputError::Kernel(cause)));
            start = faces.start + face + 1;
            self.evaluate_until = if member != 0 && start < self.evaluate_until {
                self.mark_required_faces(member, start, operation)?
            } else {
                start
            };
        }
        Ok(self.face_failure.is_none())
    }

    fn mark_required_faces(
        &mut self,
        before_member: usize,
        from_face: usize,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<usize, InputError> {
        let faces = self.faces.values_mut();
        let order = self.order.values();
        let action = Action::SharedCornerScan;
        let mut previous = None;
        let mut required = false;
        let mut end = from_face;
        for chunk in order.chunks(action.chunk_len()) {
            run_copy_action(operation, action, || {
                for &corner in chunk {
                    let face = corner / 3;
                    let bucket = key(faces, corner);
                    if previous != Some(bucket) {
                        previous = Some(bucket);
                        required = faces[face].member < before_member;
                    }
                    if required && face >= from_face {
                        faces[face].required = true;
                        end = end.max(face + 1);
                    }
                }
            })?;
        }
        Ok(end)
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
    ) -> Result<Option<(usize, InputError)>, InputError> {
        let faces = self.faces.values();
        let mut control = |event| observe(operation, event);
        control(WorkEvent::Checkpoint)?;
        let mut failure = self.face_failure;
        let first_failed = Cell::new(failure.as_ref().map_or(usize::MAX, |(member, _)| *member));
        if first_failed.get() == 0 {
            return Ok(failure);
        }
        kernel::finish_smooth_buckets(
            self.order.values(),
            wide,
            true,
            |corner| key(faces, corner),
            |corner| {
                let face = &faces[corner / 3];
                (face.member < first_failed.get()).then_some((
                    face.vertices[corner % 3] as usize,
                    Some(face.group),
                    3 * face.local_face as usize + corner % 3,
                ))
            },
            |corner| faces[corner / 3].cross,
            |rows, normal| {
                let before = first_failed.get();
                for &corner in rows {
                    let face = &faces[corner / 3];
                    if face.member >= before {
                        break;
                    }
                    publish(
                        face.member,
                        3 * face.local_face as usize + corner % 3,
                        normal,
                    )?;
                }
                Ok(())
            },
            |corner, cause| {
                // The first corner of the bucket belongs to its earliest selected member.
                // Later buckets can belong to an earlier member than the bucket that failed.
                let member = faces[corner / 3].member;
                first_failed.set(member);
                failure = Some((member, InputError::Kernel(cause)));
                Ok(member != 0)
            },
            &mut control,
        )
        .map_err(InputError::Kernel)?;
        control(WorkEvent::Checkpoint)?;
        Ok(failure)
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

fn exact_degenerate_face<E>(cause: &kernel::Error<E>) -> Option<usize> {
    match cause {
        kernel::Error::DegenerateFace { face }
        | kernel::Error::Numerical {
            face,
            issue: GeometryNumericIssue::ExactDegenerateFace,
        } => Some(*face),
        _ => None,
    }
}

fn key(faces: &[Face], corner: usize) -> (u64, u32, usize) {
    let face = &faces[corner / 3];
    let hard_face = if face.group == 0 { corner / 3 } else { 0 };
    (face.source_vertices[corner % 3], face.group, hard_face)
}
