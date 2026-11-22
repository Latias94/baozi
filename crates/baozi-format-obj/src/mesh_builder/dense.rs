use super::{
    BuiltCornerSources, BuiltGeometryStreams, CornerChannelSelection, IndexedPosition, ObjFailure,
    ParsedObj, ROWS_PER_POLL, VertexReference, for_rows, smoothing, usize_amount,
};
use baozi_import::{CapacityPlan, ImportWorkClass, MeteredVec, ParseContext, ParseResult};

// Match a fresh MeteredVec reserve, including its minimum and replacement envelope.
fn envelope<T>(len: usize) -> Option<u64> {
    if len == 0 {
        return Some(0);
    }
    CapacityPlan::for_type::<T>(0, 0, len.max(4))
        .ok()
        .map(CapacityPlan::envelope_delta_bytes)
}

pub(super) fn eligible(corners: usize, position_sources: usize) -> bool {
    if position_sources > corners {
        return false;
    }
    let fits = || {
        let previous =
            envelope::<IndexedPosition>(corners)?.checked_add(envelope::<bool>(corners)?)?;
        let dense = envelope::<Option<u32>>(position_sources)?
            .checked_add(envelope::<usize>(position_sources)?)?;
        Some(dense <= previous)
    };
    fits().unwrap_or(false)
}

struct SourceRemap<'session> {
    indices: MeteredVec<'session, Option<u32>>,
    sources: MeteredVec<'session, usize>,
}

impl<'session> SourceRemap<'session> {
    fn new(
        context: &mut ParseContext<'session, '_>,
        count: usize,
        resources: [&'static str; 3],
    ) -> ParseResult<Self> {
        let [indices_resource, sources_resource, init_resource] = resources;
        let mut indices = context.vec(indices_resource);
        let mut sources = context.vec(sources_resource);
        context.reserve(&mut indices, count)?;
        context.reserve(&mut sources, count)?;
        for_rows(context, count, init_resource, |_, _| {
            indices.try_push_reserved(None)
        })?;
        Ok(Self { indices, sources })
    }

    fn observe(
        &mut self,
        context: &mut ParseContext<'_, '_>,
        source: usize,
        source_error: &'static str,
        index_resource: &'static str,
    ) -> ParseResult<u32> {
        let slot = self
            .indices
            .as_mut_slice()
            .get_mut(source)
            .ok_or_else(|| context.format_failure(ObjFailure::internal(source_error)))?;
        if let Some(index) = *slot {
            return Ok(index);
        }
        let index = u32::try_from(self.sources.len())
            .map_err(|_| context.allocation_failure(index_resource))?;
        self.sources.try_push_reserved(source)?;
        *slot = Some(index);
        Ok(index)
    }
}

pub(super) fn materialize<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: &ParsedObj<'_>,
    corners: &[VertexReference],
    channels: CornerChannelSelection,
    attribute_stream_count: usize,
    retain_smoothing_vertices: bool,
) -> ParseResult<BuiltGeometryStreams<'session>> {
    let mut position_remap = SourceRemap::new(
        context,
        parsed.positions.len(),
        [
            "obj-dense-position-remap",
            "obj-unique-position-sources",
            "obj-dense-position-init-work",
        ],
    )?;
    let mut indices = context.vec("obj-segment-indices");
    context.reserve(&mut indices, corners.len())?;
    for_rows(
        context,
        corners.len(),
        "obj-dense-position-discovery-work",
        |context, cursor| {
            let index = position_remap.observe(
                context,
                corners[cursor].position,
                "obj-position-source-index-out-of-range",
                "obj-vertex-index-space",
            )?;
            indices.try_push_reserved(index)
        },
    )?;

    let scalar_count = position_remap
        .sources
        .len()
        .checked_mul(3)
        .ok_or_else(|| context.allocation_failure("obj-position-scalar-count"))?;
    let mut positions = context.vec("obj-segment-position-scalars");
    context.reserve(&mut positions, scalar_count)?;
    #[cfg(test)]
    super::dense_tests::before_rows(context, "obj-dense-position-values-work")?;
    for sources in position_remap.sources.as_slice().chunks(ROWS_PER_POLL) {
        let amount = usize_amount(context, sources.len(), "obj-geometry-materialization-work")?;
        context.charge_batch([
            (ImportWorkClass::WorkUnits, amount),
            (ImportWorkClass::Vertices, amount),
        ])?;
        for source in sources {
            let position = parsed.positions.as_slice().get(*source).ok_or_else(|| {
                context.format_failure(ObjFailure::internal(
                    "obj-position-source-index-out-of-range",
                ))
            })?;
            positions.try_extend_from_slice_reserved(&[position.x, position.y, position.z])?;
            #[cfg(test)]
            super::dense_tests::row_completed("obj-dense-position-values-work");
        }
    }
    context.poll()?;
    let sources = position_remap.sources.as_slice();
    let smoothing_vertices = retain_smoothing_vertices
        .then(|| {
            smoothing::collect_vertices(context, sources.len(), sources.len(), |index| {
                Some(sources[index])
            })
        })
        .transpose()?;
    let corner_sources = BuiltCornerSources::new(context, parsed, corners, channels)?;
    let built = BuiltGeometryStreams {
        positions,
        corner_sources,
        indices,
        attribute_stream_count,
        colors: None,
        smoothing_vertices,
    };
    #[cfg(test)]
    super::dense_tests::capture(sources, &built);
    // This per-segment Position lookup is never borrowed by canonical authoring.
    drop(position_remap);
    Ok(built)
}
