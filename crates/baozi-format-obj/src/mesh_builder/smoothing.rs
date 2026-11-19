use baozi_import::{ImportWorkClass, MeteredVec, ParseContext, ParseResult};

use crate::obj::{ObjSmoothing, PrimitiveRecord};
use crate::parser::usize_amount;

use super::{SegmentBuilder, SegmentKey, canonical_u32, for_rows};

pub(super) const SEMANTIC: &str = "obj:smoothing_vertex";
pub(super) type VertexRows<'session> = MeteredVec<'session, [u32; 3]>;

pub(super) struct Mapping<'session> {
    pub(super) primitive: usize,
    pub(super) rows: VertexRows<'session>,
}

/// Called at the first width split. Returns the exclusive record and mesh-local primitive ends.
pub(super) fn inspect_run(
    context: &mut ParseContext<'_, '_>,
    records: &[PrimitiveRecord],
    start: usize,
    preceding: &SegmentBuilder<'_>,
    preceding_in_mesh: usize,
) -> ParseResult<(usize, Option<u32>)> {
    let mut key = preceding.key;
    let mut positive = preceding.has_positive_smoothing;
    let mut positive_partitions = usize::from(positive);
    let mut record_end = start;
    // Every partition owns at least one record, so this cannot exceed records.len().
    let mut primitive_end = preceding_in_mesh + 1;
    for record in &records[start..] {
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let next = SegmentKey::from_record(record);
        if !key.shares_smoothing_run(next) {
            break;
        }
        if key != next {
            primitive_end += 1;
            key = next;
            positive = false;
        }
        if !positive && matches!(record.smoothing, ObjSmoothing::Group(_)) {
            positive_partitions += 1;
            positive = true;
        }
        record_end += 1;
    }
    let primitive_end = (positive_partitions >= 2)
        .then(|| canonical_u32(context, primitive_end, "obj-smoothing-primitive-end"))
        .transpose()?;
    Ok((record_end, primitive_end))
}

pub(super) fn collect_vertices<'session>(
    context: &mut ParseContext<'session, '_>,
    vertex_count: usize,
    scan_count: usize,
    primitive_end: u32,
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
                rows.try_push_reserved([source as u32, (source >> 32) as u32, primitive_end])?;
            }
            Ok(())
        },
    )?;
    debug_assert_eq!(rows.len(), vertex_count);
    Ok(rows)
}
