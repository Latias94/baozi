use std::ops::Range;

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
type SourceUse = (SourceKey, usize);

// Only positive groups enter the intersection, so group zero denotes an empty slot.
const EMPTY_SOURCE_USE: SourceUse = ((0, 0), 0);

struct Bounds {
    primitive: usize,
    records: Range<usize>,
    corner_count: usize,
    minimum: SourceKey,
    maximum: SourceKey,
    // The position range spans all positive groups in this partition.
    positions: Range<usize>,
    overlaps: bool,
    shares: bool,
}

pub(super) struct Partitions<'session> {
    pub(super) record_end: usize,
    sharing: MeteredVec<'session, usize>,
}

impl Partitions<'_> {
    pub(super) fn take_sharing(&mut self, primitive: usize) -> bool {
        self.sharing.as_slice().last() == Some(&primitive) && self.sharing.pop().is_some()
    }
}

/// Inspect the rest of an object starting at its first split positive partition.
/// Only overlapping intervals need an exact comparison of positive group and source vertex.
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
            let row = partition.get_or_insert_with(|| {
                let position = vertices[0].position;
                let first = (group.get(), position);
                Bounds {
                    primitive,
                    records: record_end..record_end,
                    corner_count: 0,
                    minimum: first,
                    maximum: first,
                    positions: position..position + 1,
                    overlaps: false,
                    shares: false,
                }
            });
            row.records.end = record_end + 1;
            row.corner_count += vertices.len();
            for_rows(
                context,
                vertices.len(),
                "obj-smoothing-source-bounds",
                |_, index| {
                    let position = vertices[index].position;
                    let key = (group.get(), position);
                    row.minimum = row.minimum.min(key);
                    row.maximum = row.maximum.max(key);
                    row.positions.start = row.positions.start.min(position);
                    row.positions.end = row.positions.end.max(position + 1);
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
    let mut candidate_corners = 0;
    let mut candidate_position_start = usize::MAX;
    let mut candidate_position_end = 0;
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
            if row.overlaps {
                // Parsed records own disjoint ranges of vertex references.
                candidate_corners += row.corner_count;
                candidate_position_start = candidate_position_start.min(row.positions.start);
                candidate_position_end = candidate_position_end.max(row.positions.end);
            }
            Ok(())
        },
    )?;
    let sharing = inspect_candidates(
        context,
        parsed,
        bounds.as_mut_slice(),
        candidate_corners,
        candidate_position_start..candidate_position_end,
    )?;
    Ok(Partitions {
        record_end,
        sharing,
    })
}

fn inspect_candidates<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: &ParsedObj<'_>,
    bounds: &mut [Bounds],
    candidate_corners: usize,
    candidate_positions: Range<usize>,
) -> ParseResult<MeteredVec<'session, usize>> {
    let mut sharing = context.vec("obj-smoothing-shared-partitions");
    if candidate_corners == 0 {
        return Ok(sharing);
    }

    mark_sharing(
        context,
        parsed,
        bounds,
        candidate_corners,
        candidate_positions,
    )?;
    for_rows(
        context,
        bounds.len(),
        "obj-smoothing-shared-partition-work",
        |context, index| {
            let row = &bounds[index];
            if row.shares {
                context.push(&mut sharing, row.primitive)?;
            }
            Ok(())
        },
    )?;
    interruptible_sort_by(context, &mut sharing, |work, left, right| {
        compare(work, || right.cmp(left))
    })?;
    Ok(sharing)
}

fn for_candidate_uses(
    context: &mut ParseContext<'_, '_>,
    parsed: &ParsedObj<'_>,
    bounds: &mut [Bounds],
    mut visit: impl FnMut(&mut [Bounds], SourceUse) -> ParseResult<()>,
) -> ParseResult<()> {
    for_rows(
        context,
        bounds.len(),
        "obj-smoothing-partition-candidates",
        |context, partition| {
            let row = &bounds[partition];
            if !row.overlaps {
                return Ok(());
            }
            for record in &parsed.primitives.as_slice()[row.records.clone()] {
                context.charge(ImportWorkClass::WorkUnits, 1)?;
                let ObjSmoothing::Group(group) = record.smoothing else {
                    continue;
                };
                let vertices = &parsed.vertex_references.as_slice()[record.vertices.clone()];
                for_rows(
                    context,
                    vertices.len(),
                    "obj-smoothing-source-occurrence-work",
                    |_, index| {
                        let key = (group.get(), vertices[index].position);
                        visit(bounds, (key, partition))
                    },
                )?;
            }
            Ok(())
        },
    )
}

fn mark_sharing(
    context: &mut ParseContext<'_, '_>,
    parsed: &ParsedObj<'_>,
    bounds: &mut [Bounds],
    candidate_corners: usize,
    candidate_positions: Range<usize>,
) -> ParseResult<()> {
    let slot_count = candidate_positions.len().min(candidate_corners);
    let slot_index = |position: usize| (position - candidate_positions.start) % slot_count;
    let mut first_uses =
        context.vec_with_capacity("obj-smoothing-first-source-uses", slot_count)?;
    for_rows(
        context,
        slot_count,
        "obj-smoothing-first-source-use-init",
        |_, _| first_uses.try_push_reserved(EMPTY_SOURCE_USE),
    )?;
    let mut deferred = 0;
    for_candidate_uses(context, parsed, bounds, |bounds, (key, partition)| {
        let slot = &mut first_uses.as_mut_slice()[slot_index(key.1)];
        let (first_key, first_partition) = *slot;
        if first_key.0 == 0 {
            *slot = (key, partition);
        } else if first_key != key {
            deferred += 1;
        } else if first_partition != partition {
            bounds[first_partition].shares = true;
            bounds[partition].shares = true;
        }
        Ok(())
    })?;
    if deferred == 0 {
        return Ok(());
    }

    // The first key owns its slot throughout the scan. Replay other keys for exact matching.
    // Keep at most one row per candidate corner across the slots and the replay buffer.
    let first_uses = if deferred <= candidate_corners - slot_count {
        Some(first_uses)
    } else {
        drop(first_uses);
        deferred = candidate_corners;
        None
    };
    let mut occurrences =
        context.vec_with_capacity("obj-smoothing-source-occurrences", deferred)?;
    for_candidate_uses(context, parsed, bounds, |_, (key, partition)| {
        if first_uses
            .as_ref()
            .is_none_or(|slots| slots.as_slice()[slot_index(key.1)].0 != key)
        {
            occurrences.try_push_reserved((key, partition))?;
        }
        Ok(())
    })?;
    drop(first_uses);
    interruptible_sort_by(context, &mut occurrences, |work, left, right| {
        compare(work, || left.cmp(right))
    })?;
    let rows = occurrences.as_slice();
    for_rows(
        context,
        rows.len().saturating_sub(1),
        "obj-smoothing-source-intersection",
        |_, index| {
            let (key, left) = rows[index];
            let (next_key, right) = rows[index + 1];
            // An equal-key run has a boundary for every partition participating in sharing.
            if key == next_key && left != right {
                bounds[left].shares = true;
                bounds[right].shares = true;
            }
            Ok(())
        },
    )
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
