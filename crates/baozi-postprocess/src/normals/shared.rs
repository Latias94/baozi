//! Budgeted normal contributions across selected primitives in a logical mesh.

use std::cell::Cell;
use std::ops::{Range, RangeInclusive};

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
    shared_corners: u8,
    required: bool,
    wide: bool,
}

impl Face {
    fn share(&mut self, corner: usize) {
        self.shared_corners |= 1 << (corner % 3);
    }

    fn shares(&self, corner: usize) -> bool {
        self.shared_corners & (1 << (corner % 3)) != 0
    }
}

pub(crate) struct SharedContributions {
    faces: ScratchVec<Face>,
    order: ScratchVec<usize>,
    face_failure: Option<(usize, InputError)>,
    evaluate_until: usize,
}

impl SharedContributions {
    pub(crate) fn group<'a>(
        members: impl ExactSizeIterator<Item = (NormalInput<'a>, &'a [[u32; 2]])> + Clone,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<Self>, InputError> {
        observe(operation, WorkEvent::Checkpoint)?;
        if !may_share_source_vertices(members.clone(), operation)? {
            return Ok(None);
        }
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
                            shared_corners: 0,
                            required: false,
                            wide: false,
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
            |left, right| {
                (source_key(faces.values(), left), left)
                    < (source_key(faces.values(), right), right)
            },
            &mut |event| observe(operation, event),
        )
        .map_err(InputError::Kernel)?;
        observe(operation, WorkEvent::Checkpoint)?;
        Ok(Some(Self {
            evaluate_until: faces.values().len(),
            faces,
            order,
            face_failure: None,
        }))
    }

    pub(crate) fn mark_shared(
        &mut self,
        operation: &mut ActiveRuntime<'_>,
        root_steps: Option<u8>,
        mut mark: impl FnMut(usize, usize),
    ) -> Result<(), InputError> {
        let faces = self.faces.values_mut();
        let order = self.order.values_mut();
        let action = root_steps.map_or(Action::SharedCornerScan, |root_steps| {
            Action::SharedComponentScan { root_steps }
        });
        let mut previous = None;
        let mut shares = false;
        let mut any_shared = false;
        // Original corner order puts each participating member in one consecutive range.
        for chunk in order.chunks(action.chunk_len()) {
            run_copy_action(operation, action, || {
                for &corner in chunk {
                    let key = source_key(faces, corner);
                    let face = &mut faces[corner / 3];
                    match previous {
                        Some((prior_key, member)) if prior_key == key => {
                            if member != face.member {
                                mark(member, face.member);
                                shares = true;
                                any_shared = true;
                            }
                        }
                        _ => shares = false,
                    }
                    if shares {
                        face.share(corner);
                    }
                    previous = Some((key, face.member));
                }
            })?;
        }
        if !any_shared {
            return Ok(());
        }

        let mut following = None;
        let mut refine_local_order = false;
        let action = Action::SharedCornerScan;
        // Extend a shared key back to its first member. Other keys keep local Vertex identity.
        for chunk in order.rchunks(action.chunk_len()) {
            run_copy_action(operation, action, || {
                for &corner in chunk.iter().rev() {
                    let key = source_key(faces, corner);
                    let face = &mut faces[corner / 3];
                    let vertex = face.vertices[corner % 3];
                    match following {
                        Some((next_key, next_vertex)) if next_key == key => {
                            refine_local_order |=
                                !shares && face.group != 0 && vertex > next_vertex;
                        }
                        _ => shares = face.shares(corner),
                    }
                    if shares {
                        face.share(corner);
                    }
                    following = Some((key, vertex));
                }
            })?;
        }
        if refine_local_order {
            kernel::heapsort(
                order,
                Action::SharedHeapStep,
                |left, right| (key(faces, left), left) < (key(faces, right), right),
                &mut |event| observe(operation, event),
            )
            .map_err(InputError::Kernel)?;
        }
        Ok(())
    }

    /// Returns whether the member precedes the first failed face and needs normal output.
    pub(crate) fn evaluate_member(
        &mut self,
        faces: Range<usize>,
        source: NormalInput<'_>,
        rows: &[[u32; 2]],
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
                    let cross = kernel::read_face_cross(input, local, scale, true, |vertex| {
                        source_vertex(rows[vertex])
                    })
                    .and_then(|cross| {
                        kernel::finish_face(cross, local, wide, false)?;
                        Ok(cross)
                    });
                    match cross {
                        Ok(cross) => {
                            face.cross = cross;
                            face.wide = wide;
                        }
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

    pub(crate) fn finish<'scene, M>(
        self,
        operation: &mut ActiveRuntime<'_>,
        members: &mut [M],
        positions: impl Fn(&M) -> kernel::BoundPositions<'scene>,
        mut write: impl FnMut(&mut M, usize, [f64; 3]),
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
            std::convert::identity,
            members,
            |corner| faces[corner / 3].wide,
            kernel::BucketOutput::Shared,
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
            |members, corner| {
                let face = &faces[corner / 3];
                // A deferred degenerate face leaves a zero cross in the earlier bucket.
                if face.cross.value == [0.0; 3] {
                    return Ok(None);
                }
                debug_assert!(!face.wide, "exact replay uses narrow shared components");
                kernel::read_unscaled_face(
                    positions(&members[face.member]),
                    face.vertices.map(|vertex| vertex as usize),
                )
                .map(Some)
            },
            |members, rows, normal| {
                let before = first_failed.get();
                for &corner in rows {
                    let face = &faces[corner / 3];
                    if face.member >= before {
                        break;
                    }
                    write(
                        &mut members[face.member],
                        3 * face.local_face as usize + corner % 3,
                        normal,
                    );
                }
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

fn may_share_source_vertices<'a>(
    members: impl ExactSizeIterator<Item = (NormalInput<'a>, &'a [[u32; 2]])>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<bool, InputError> {
    let mut earlier = None;
    let mut ranges = (members.len() > 2)
        .then(|| ScratchVec::new(operation, members.len()))
        .transpose()?;
    let action = Action::SharedVertexBounds;
    for (source, rows) in members {
        // Keep the range scan bounded by the corners the grouping pass would visit.
        if rows.len() > source.corner_count as usize {
            return Ok(true);
        }
        if rows.is_empty() {
            continue;
        }
        let mut minimum = u64::MAX;
        let mut maximum = 0;
        for chunk in rows.chunks(action.chunk_len()) {
            run_copy_action(operation, action, || {
                for &row in chunk {
                    let vertex = source_vertex(row);
                    minimum = minimum.min(vertex);
                    maximum = maximum.max(vertex);
                }
            })?;
        }
        if let Some((low, high, first)) = earlier
            && minimum <= high
            && low <= maximum
        {
            let overlap = minimum.max(low)..=maximum.min(high);
            return may_share_compact_source_vertices(first, rows, overlap, operation);
        }
        if let Some(ranges) = &mut ranges {
            run_unit(operation, || ranges.values_mut().push((minimum, maximum)))?;
        } else {
            earlier = Some((minimum, maximum, rows));
        }
    }
    if let Some(mut ranges) = ranges {
        // Sort just the interval summaries. Member and corner order stay unchanged.
        kernel::heapsort(
            ranges.values_mut(),
            Action::HeapStep,
            |left, right| left < right,
            &mut |event| observe(operation, event),
        )
        .map_err(InputError::Kernel)?;
        for pair in ranges.values().windows(2) {
            if run_unit(operation, || pair[1].0 <= pair[0].1)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn may_share_compact_source_vertices(
    first: &[[u32; 2]],
    second: &[[u32; 2]],
    bounds: RangeInclusive<u64>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<bool, InputError> {
    let minimum = *bounds.start();
    let byte_count = (*bounds.end() - minimum) / 8 + 1;
    if byte_count > first.len().max(second.len()) as u64 {
        return Ok(true);
    }
    let (record, probe) = if first.len() <= second.len() {
        (first, second)
    } else {
        (second, first)
    };
    let byte_count = byte_count as usize;
    let mut membership = ScratchVec::new(operation, byte_count)?;
    let bits = membership.values_mut();
    for start in (0..byte_count).step_by(32) {
        let end = start + (byte_count - start).min(32);
        run_copy_action(operation, Action::ScratchChunk, || bits.resize(end, 0_u8))?;
    }
    let bit_address = |vertex: u64| {
        let offset = vertex - minimum;
        ((offset / 8) as usize, 1_u8 << (offset % 8))
    };
    let action = Action::SharedVertexMembership;
    for chunk in record.chunks(action.chunk_len()) {
        run_copy_action(operation, action, || {
            for &row in chunk {
                let vertex = source_vertex(row);
                if bounds.contains(&vertex) {
                    let (byte, mask) = bit_address(vertex);
                    bits[byte] |= mask;
                }
            }
        })?;
    }
    for chunk in probe.chunks(action.chunk_len()) {
        if run_copy_action(operation, action, || {
            chunk.iter().copied().any(|row| {
                let vertex = source_vertex(row);
                if !bounds.contains(&vertex) {
                    return false;
                }
                let (byte, mask) = bit_address(vertex);
                bits[byte] & mask != 0
            })
        })? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl NormalInput<'_> {
    pub(crate) fn shared_position_maximum(
        &self,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<f64, InputError> {
        self.positions
            .maximum_magnitude(&mut |event| observe(operation, event))
            .map_err(InputError::Kernel)
    }
}

pub(crate) fn shared_scale(
    maximum: Option<f64>,
    operation: &mut ActiveRuntime<'_>,
) -> Result<Option<Pow2Scale>, InputError> {
    maximum
        .map(|maximum| run_copy_action(operation, Action::PrimitiveScale, || common_scale(maximum)))
        .transpose()
}

fn source_vertex([low, high]: [u32; 2]) -> u64 {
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

fn source_key(faces: &[Face], corner: usize) -> (u64, u32, usize) {
    let face = &faces[corner / 3];
    let hard_face = if face.group == 0 { corner / 3 } else { 0 };
    (face.source_vertices[corner % 3], face.group, hard_face)
}

fn key(faces: &[Face], corner: usize) -> ((u64, u32, usize), u32) {
    let face = &faces[corner / 3];
    let local_vertex = if face.group == 0 || face.shares(corner) {
        0
    } else {
        face.vertices[corner % 3]
    };
    (source_key(faces, corner), local_vertex)
}
