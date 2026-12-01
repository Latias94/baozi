use std::{borrow::Borrow, collections::HashMap};

use baozi_core::Primitive;

use super::{
    AreaSum, FALLBACK_NORMAL, GroupOwners, NormalOutput, PendingNormals, ScaledArea, dot, to_f32,
    unit,
};
use crate::passes::{
    float_scale::canonical_f64_bits,
    position_ids::{PositionInterner, RowIndex},
    topology::checkpoint,
    vertex_map::{filled, reserved},
};
use crate::{PassContext, PostProcessError};

pub(super) fn local(
    primitive: &Primitive,
    output: &mut NormalOutput,
    groups: Option<&[u32]>,
    include: impl Fn(u32) -> bool,
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if u32::try_from(primitive.corner_count()).is_ok() {
        smooth_local::<u32>(primitive, output, groups, include, min_dot, ctx)
    } else {
        smooth_local::<usize>(primitive, output, groups, include, min_dot, ctx)
    }
}

fn smooth_local<Id: RowIndex>(
    primitive: &Primitive,
    output: &mut NormalOutput,
    groups: Option<&[u32]>,
    include: impl Fn(u32) -> bool,
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let buckets = if let Some(groups) = groups {
        let faces = grouped_faces(
            primitive,
            &output.areas,
            groups,
            &include,
            &mut PositionInterner::new(),
            ctx,
        )?;
        if faces.is_empty() {
            return Ok(());
        }
        CornerBuckets::build(None, ctx, |emit| visit_grouped(groups, &faces, ctx, emit))?
    } else {
        let (vertices, count) = {
            let mut interner = PositionInterner::new();
            let vertices = interner.index(primitive, ctx)?;
            (vertices, interner.len())
        };
        CornerBuckets::build(Some(count), ctx, |emit| {
            for (face, &area) in output.areas.iter().enumerate() {
                checkpoint(Some(ctx), face)?;
                if has_direction(area) {
                    for corner in 3 * face..3 * face + 3 {
                        let position = vertices.at(corner, primitive.vertex_index(corner));
                        emit(1, position, Id::from_row(corner)?)?;
                    }
                }
            }
            Ok(())
        })?
    };
    smooth(
        &buckets,
        output,
        min_dot,
        ctx,
        |output, corner| output.areas[corner.index() / 3],
        |_, _, area| area,
        |output, corner| (output, corner.index()),
    )
}

pub(super) fn shared<P: Borrow<Primitive>>(
    pending: &mut [PendingNormals<P>],
    owners: &GroupOwners,
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let corners = pending.iter().try_fold(0u32, |total, part| {
        let corners = u32::try_from(part.primitive.borrow().corner_count()).ok()?;
        total.checked_add(corners)
    });
    if corners.is_some() && u32::try_from(pending.len()).is_ok() {
        smooth_shared::<u32, P>(pending, owners, min_dot, ctx)
    } else {
        smooth_shared::<usize, P>(pending, owners, min_dot, ctx)
    }
}

fn smooth_shared<Id: RowIndex, P: Borrow<Primitive>>(
    pending: &mut [PendingNormals<P>],
    owners: &GroupOwners,
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let include = |group| owners.get(&group) == Some(&None);
    let shared_faces = {
        let mut interner = PositionInterner::new();
        let mut parts = reserved(pending.len())?;
        for part in &*pending {
            let primitive = part.primitive.borrow();
            let groups = primitive.smoothing_groups.as_deref().unwrap_or_default();
            let faces = grouped_faces(
                primitive,
                &part.output.areas,
                groups,
                &include,
                &mut interner,
                ctx,
            )?;
            parts.push((groups, faces));
        }
        parts
    };
    let buckets = CornerBuckets::build(None, ctx, |emit| {
        for (part, (groups, faces)) in shared_faces.iter().enumerate() {
            let part = Id::from_row(part)?;
            visit_grouped(groups, faces, ctx, |group, position, corner| {
                emit(group, position, [part, corner])
            })?;
        }
        Ok(())
    })?;
    drop(shared_faces);
    smooth(
        &buckets,
        pending,
        min_dot,
        ctx,
        |pending, [part, corner]| pending[part.index()].output.areas[corner.index() / 3],
        |pending, [part, _], area| ScaledArea::new(area, pending[part.index()].area_exponent),
        |pending, [part, corner]| (&mut pending[part.index()].output, corner.index()),
    )
}

pub(super) fn has_direction(area: [f64; 3]) -> bool {
    area != [0.0; 3] && area.into_iter().all(f64::is_finite)
}

fn grouped_faces<Id: RowIndex>(
    primitive: &Primitive,
    areas: &[[f64; 3]],
    groups: &[u32],
    include: &impl Fn(u32) -> bool,
    interner: &mut PositionInterner<Id>,
    ctx: &PassContext<'_>,
) -> Result<Vec<(Id, [Id; 3])>, PostProcessError> {
    let mut faces = Vec::new();
    for (face, (&group, &area)) in groups.iter().zip(areas).enumerate() {
        checkpoint(Some(ctx), face)?;
        if group == 0 || !include(group) || !has_direction(area) {
            continue;
        }
        let start = 3 * face;
        let mut ids = [Id::default(); 3];
        for (local, id) in ids.iter_mut().enumerate() {
            let vertex = primitive.vertex_index(start + local);
            *id = interner.intern(primitive.positions.get_f64(vertex))?;
        }
        faces.try_reserve(1)?;
        faces.push((Id::from_row(start)?, ids));
    }
    Ok(faces)
}

fn visit_grouped<Id: RowIndex>(
    groups: &[u32],
    faces: &[(Id, [Id; 3])],
    ctx: &PassContext<'_>,
    mut emit: impl FnMut(u32, Id, Id) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    for (face, &(start, positions)) in faces.iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let start = start.index();
        let group = groups[start / 3];
        for (local, position) in positions.into_iter().enumerate() {
            emit(group, position, Id::from_row(start + local)?)?;
        }
    }
    Ok(())
}

struct CornerBuckets<Id, Corner> {
    offsets: Vec<Id>,
    corners: Vec<Corner>,
}

type AddCorner<'a, Id, Corner> = dyn FnMut(u32, Id, Corner) -> Result<(), PostProcessError> + 'a;

impl<Id: RowIndex, Corner: Copy + Default> CornerBuckets<Id, Corner> {
    // The source visits faces and their corners in increasing order on both passes.
    fn build(
        position_count: Option<usize>,
        ctx: &PassContext<'_>,
        mut visit: impl FnMut(&mut AddCorner<'_, Id, Corner>) -> Result<(), PostProcessError>,
    ) -> Result<Self, PostProcessError> {
        let offset_count = position_count
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(corner_limit)?;
        let mut offsets = filled(offset_count, Id::default())?;
        let mut groups = HashMap::new();
        visit(&mut |group, position, _| {
            let bucket = if position_count.is_some() {
                position
            } else if let Some(&bucket) = groups.get(&(group, position)) {
                bucket
            } else {
                let bucket = Id::from_row(offsets.len() - 1)?;
                groups.try_reserve(1)?;
                offsets.try_reserve(1)?;
                groups.insert((group, position), bucket);
                offsets.push(Id::default());
                bucket
            };
            let count = &mut offsets[bucket.index() + 1];
            *count = Id::from_row(count.index().checked_add(1).ok_or_else(corner_limit)?)?;
            Ok(())
        })?;

        let mut total = 0usize;
        for (row, count) in offsets[1..].iter_mut().enumerate() {
            checkpoint(Some(ctx), row)?;
            let next = total.checked_add(count.index()).ok_or_else(corner_limit)?;
            *count = Id::from_row(total)?;
            total = next;
        }
        let mut corners = filled(total, Corner::default())?;
        visit(&mut |group, position, corner| {
            let bucket = if position_count.is_some() {
                position
            } else {
                groups[&(group, position)]
            };
            let next = &mut offsets[bucket.index() + 1];
            corners[next.index()] = corner;
            *next = Id::from_row(next.index() + 1)?;
            Ok(())
        })?;
        // After scattering, the cursors contain each bucket's exclusive end.
        Ok(Self { offsets, corners })
    }

    fn iter(&self) -> impl Iterator<Item = &[Corner]> {
        self.offsets
            .windows(2)
            .map(|rows| &self.corners[rows[0].index()..rows[1].index()])
    }
}

fn corner_limit() -> PostProcessError {
    PostProcessError::invalid("smooth normal corner count overflow")
}

struct Direction<Area> {
    key: [u64; 3],
    area: Area,
    normal: Option<[f32; 3]>,
}

fn smooth<Id: RowIndex, Corner: Copy + Default, Area: AreaSum, Output: ?Sized>(
    buckets: &CornerBuckets<Id, Corner>,
    output: &mut Output,
    min_dot: f64,
    ctx: &PassContext<'_>,
    raw_area_at: impl Fn(&Output, Corner) -> [f64; 3],
    weighted_area: impl Fn(&Output, Corner, [f64; 3]) -> Area,
    output_at: impl Fn(&mut Output, Corner) -> (&mut NormalOutput, usize),
) -> Result<(), PostProcessError> {
    let mut by_direction = HashMap::new();
    let mut directions = Vec::<Direction<Area>>::new();
    let mut order = Vec::new();
    let mut corner_directions = Vec::new();
    for (index, bucket) in buckets.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if bucket.len() < 2 {
            continue;
        }
        // Avoid clearing a high-valence bucket's table for every small bucket that follows.
        if by_direction.capacity() > bucket.len().saturating_mul(4).max(32) {
            by_direction = HashMap::new();
        } else {
            by_direction.clear();
        }
        directions.clear();
        corner_directions.clear();
        corner_directions.try_reserve(bucket.len())?;
        // Ascending source order keeps repeated directions' area sums stable.
        for (index, &corner) in bucket.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let area = raw_area_at(output, corner);
            let direction =
                unit(area).ok_or_else(|| PostProcessError::invalid("invalid smooth face area"))?;
            let key = direction.map(canonical_f64_bits);
            let slot = if let Some(&slot) = by_direction.get(&key) {
                slot
            } else {
                let slot = directions.len();
                directions.try_reserve(1)?;
                by_direction.try_reserve(1)?;
                directions.push(Direction {
                    key,
                    area: Area::default(),
                    normal: None,
                });
                by_direction.insert(key, slot);
                slot
            };
            directions[slot]
                .area
                .add(weighted_area(output, corner, area));
            corner_directions.push(slot);
        }
        if directions.len() == 1 {
            continue;
        }
        order.clear();
        order.try_reserve(directions.len())?;
        order.extend(0..directions.len());
        // Match the established addition order between distinct directions.
        order.sort_unstable_by_key(|&slot| directions[slot].key);
        for slot in 0..directions.len() {
            let direction = directions[slot].key.map(f64::from_bits);
            let mut sum = Area::default();
            for (index, &candidate) in order.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                let candidate = &directions[candidate];
                if dot(direction, candidate.key.map(f64::from_bits)) >= min_dot {
                    sum.add(candidate.area);
                }
            }
            directions[slot].normal = unit(sum.vector()).map(to_f32);
        }
        for (index, (&corner, slot)) in bucket.iter().zip(corner_directions.drain(..)).enumerate() {
            checkpoint(Some(ctx), index)?;
            let (output, row) = output_at(output, corner);
            let normal = directions[slot].normal;
            output.cancelled_sums += usize::from(normal.is_none());
            output.normals.values[row] = normal.unwrap_or(FALLBACK_NORMAL);
        }
    }
    Ok(())
}
