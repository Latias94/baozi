use crate::mtl::{compare, interruptible_sort_by};
use baozi_import::{ImportWorkClass, MeteredVec, ParseContext, ParseResult};

use crate::obj::{ObjSmoothing, ParsedObj};
use crate::parser::usize_amount;

use super::{SegmentKey, for_rows};

pub(super) type VertexRows<'session> = MeteredVec<'session, [u32; 2]>;

pub(super) struct Mapping<'session> {
    pub(super) primitive: usize,
    pub(super) rows: VertexRows<'session>,
}

type SourceKey = (u32, usize);

struct Bounds {
    primitive: usize,
    minimum: SourceKey,
    maximum: SourceKey,
    overlaps: bool,
}

pub(super) struct Partitions<'session> {
    pub(super) record_end: usize,
    bounds: MeteredVec<'session, Bounds>,
}

impl Partitions<'_> {
    pub(super) fn take_sharing(&mut self, primitive: usize) -> bool {
        match self.bounds.as_slice().last() {
            Some(row) if row.primitive == primitive => {
                self.bounds.pop().is_some_and(|row| row.overlaps)
            }
            _ => false,
        }
    }
}

/// Inspect the rest of an object once, starting at its first split positive partition.
/// Disjoint intervals cannot share a positive group and source vertex. Actual sharing in
/// overlapping intervals is resolved by the normal generator for its requested selection.
pub(super) fn inspect_object<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: &ParsedObj<'_>,
    start: usize,
    mut key: SegmentKey,
    mut primitive: usize,
) -> ParseResult<Partitions<'session>> {
    let mut bounds = context.vec("obj-smoothing-partition-bounds");
    let mut partition: Option<Bounds> = None;
    let mut record_end = start;
    for record in &parsed.primitives.as_slice()[start..] {
        if record.object != key.object {
            break;
        }
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let next = SegmentKey::from_record(record);
        if key != next {
            if let Some(previous) = partition.take() {
                context.push(&mut bounds, previous)?;
            }
            primitive += 1;
            key = next;
        }
        if key.is_surface()
            && let ObjSmoothing::Group(group) = record.smoothing
        {
            let vertices = &parsed.vertex_references.as_slice()[record.vertices.clone()];
            for_rows(
                context,
                vertices.len(),
                "obj-smoothing-source-bounds",
                |_, index| {
                    let key = (group.get(), vertices[index].position);
                    let row = partition.get_or_insert(Bounds {
                        primitive,
                        minimum: key,
                        maximum: key,
                        overlaps: false,
                    });
                    row.minimum = row.minimum.min(key);
                    row.maximum = row.maximum.max(key);
                    Ok(())
                },
            )?;
        }
        record_end += 1;
    }
    if let Some(last) = partition {
        context.push(&mut bounds, last)?;
    }
    interruptible_sort_by(context, &mut bounds, |work, left, right| {
        compare(work, || left.minimum.cmp(&right.minimum))
    })?;
    let mut previous_maximum = None;
    for_rows(
        context,
        bounds.len(),
        "obj-smoothing-partition-overlap",
        |_, index| {
            let rows = bounds.as_mut_slice();
            let next = rows.get(index + 1).map(|next| next.minimum);
            let row = &mut rows[index];
            row.overlaps = previous_maximum.is_some_and(|maximum| row.minimum <= maximum)
                || next.is_some_and(|minimum| minimum <= row.maximum);
            previous_maximum = previous_maximum.max(Some(row.maximum));
            Ok(())
        },
    )?;
    interruptible_sort_by(context, &mut bounds, |work, left, right| {
        compare(work, || right.primitive.cmp(&left.primitive))
    })?;
    Ok(Partitions { record_end, bounds })
}

pub(super) fn collect_vertices<'session>(
    context: &mut ParseContext<'session, '_>,
    vertex_count: usize,
    scan_count: usize,
    source_at: impl Fn(usize) -> Option<usize>,
) -> ParseResult<VertexRows<'session>> {
    context.charge(
        ImportWorkClass::AttributeCells,
        usize_amount(context, vertex_count, "obj-smoothing-vertex-cells")?,
    )?;
    let mut rows = context.vec("obj-smoothing-vertex-rows");
    context.reserve(&mut rows, vertex_count)?;
    for_rows(
        context,
        scan_count,
        "obj-smoothing-vertex-work",
        |_, index| {
            if let Some(source) = source_at(index) {
                // Preserve the full source ordinal in two U32 words, low first.
                let source = source as u64;
                rows.try_push_reserved([source as u32, (source >> 32) as u32])?;
            }
            Ok(())
        },
    )?;
    debug_assert_eq!(rows.len(), vertex_count);
    Ok(rows)
}
