use super::{
    BuiltCornerProjection, BuiltGeometryStreams, CornerChannelSelection, IndexedCornerChannel,
    IndexedPosition, ObjFailure, ParsedObj, VertexReference, mtl, usize_amount,
};
use baozi_import::{CapacityPlan, ImportWorkClass, MeteredVec, ParseContext, ParseResult};

// Each row touches one source/corner and at most one XYZ/UVW value, below eight actions.
const ROWS_PER_POLL: usize = 32;

// Match a fresh MeteredVec reserve, including its minimum and replacement envelope.
fn envelope<T>(len: usize) -> Option<u64> {
    if len == 0 {
        return Some(0);
    }
    CapacityPlan::for_type::<T>(0, 0, len.max(4))
        .ok()?
        .envelope_delta_bytes()
        .ok()
}

pub(super) fn eligible(
    corners: usize,
    source_counts: [usize; 3],
    channels: CornerChannelSelection,
) -> bool {
    let required = [
        source_counts[0],
        if channels.texcoords {
            source_counts[1]
        } else {
            0
        },
        if channels.normals {
            source_counts[2]
        } else {
            0
        },
    ];
    if required.into_iter().any(|count| count > corners) {
        return false;
    }
    let fits = || {
        let references = corners.checked_mul(channels.retained_count())?;
        let previous = envelope::<IndexedPosition>(corners)?
            .checked_add(envelope::<IndexedCornerChannel>(references)?)?
            .checked_add(envelope::<bool>(corners)?)?;
        let dense = required.into_iter().try_fold(0_u64, |total, count| {
            total
                .checked_add(envelope::<Option<u32>>(count)?)?
                .checked_add(envelope::<usize>(count)?)
        })?;
        Some(dense <= previous)
    };
    fits().unwrap_or(false)
}

fn for_rows<'session, 'inv: 'session>(
    context: &mut ParseContext<'session, 'inv>,
    len: usize,
    resource: &'static str,
    mut visit: impl FnMut(&mut ParseContext<'session, 'inv>, usize) -> ParseResult<()>,
) -> ParseResult<()> {
    #[cfg(test)]
    super::dense_tests::before_rows(context, resource)?;
    for start in (0..len).step_by(ROWS_PER_POLL) {
        let end = start.saturating_add(ROWS_PER_POLL).min(len);
        context.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(context, end - start, resource)?,
        )?;
        for cursor in start..end {
            visit(context, cursor)?;
            #[cfg(test)]
            super::dense_tests::row_completed(resource);
        }
    }
    context.poll()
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

    fn get(&self, context: &mut ParseContext<'_, '_>, source: usize) -> ParseResult<u32> {
        self.indices
            .as_slice()
            .get(source)
            .copied()
            .flatten()
            .ok_or_else(|| {
                context.format_failure(ObjFailure::internal("obj-dense-source-remap-missing"))
            })
    }

    fn sort(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        resource: &'static str,
    ) -> ParseResult<()> {
        if self.sources.len() == self.indices.len() {
            // Observation admits each in-range source once, so full coverage sorts to 0..N.
            return for_rows(context, self.sources.len(), resource, |_, cursor| {
                self.sources.as_mut_slice()[cursor] = cursor;
                Ok(())
            });
        }
        mtl::interruptible_sort_by(context, &mut self.sources, |work, left, right| {
            mtl::compare(work, || left.cmp(right))
        })
    }
}

fn projection<'session, T>(
    context: &mut ParseContext<'session, '_>,
    values: usize,
    corners: usize,
    resources: [&'static str; 2],
) -> ParseResult<BuiltCornerProjection<'session, T>> {
    let mut source_values = context.vec(resources[0]);
    let mut source_indices = context.vec(resources[1]);
    context.reserve(&mut source_values, values)?;
    context.reserve(&mut source_indices, corners)?;
    Ok(BuiltCornerProjection {
        source_values,
        source_indices,
    })
}

pub(super) fn materialize<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: &ParsedObj<'_>,
    corners: &[VertexReference],
    channels: CornerChannelSelection,
    attribute_stream_count: usize,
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

    let mut texcoord_lanes = 2_u8;
    let mut texcoord_remap = if channels.texcoords {
        let mut remap = SourceRemap::new(
            context,
            parsed.texcoords.len(),
            [
                "obj-dense-texcoord-remap",
                "obj-unique-texcoord-sources",
                "obj-dense-texcoord-init-work",
            ],
        )?;
        for_rows(
            context,
            corners.len(),
            "obj-dense-texcoord-discovery-work",
            |context, cursor| {
                let source = corners[cursor].texcoord.ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "complete-texcoord-channel-has-missing-index",
                    ))
                })?;
                let value = parsed.texcoords.as_slice().get(source).ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "obj-texcoord-source-index-out-of-range",
                    ))
                })?;
                remap.observe(
                    context,
                    source,
                    "obj-texcoord-source-index-out-of-range",
                    "obj-texcoord-source-index-space",
                )?;
                texcoord_lanes = texcoord_lanes.max(value.lanes);
                Ok(())
            },
        )?;
        remap.sort(context, "obj-dense-texcoord-order-work")?;
        Some(remap)
    } else {
        None
    };
    let mut normal_remap = if channels.normals {
        let mut remap = SourceRemap::new(
            context,
            parsed.normals.len(),
            [
                "obj-dense-normal-remap",
                "obj-unique-normal-sources",
                "obj-dense-normal-init-work",
            ],
        )?;
        for_rows(
            context,
            corners.len(),
            "obj-dense-normal-discovery-work",
            |context, cursor| {
                let source = corners[cursor].normal.ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "complete-normal-channel-has-missing-index",
                    ))
                })?;
                remap.observe(
                    context,
                    source,
                    "obj-normal-source-index-out-of-range",
                    "obj-normal-source-index-space",
                )?;
                Ok(())
            },
        )?;
        remap.sort(context, "obj-dense-normal-order-work")?;
        Some(remap)
    } else {
        None
    };

    let texcoords = if let Some(remap) = texcoord_remap.as_mut() {
        let scalar_count = remap
            .sources
            .len()
            .checked_mul(usize::from(texcoord_lanes))
            .ok_or_else(|| context.allocation_failure("obj-texcoord-source-scalar-count"))?;
        let mut built = projection(
            context,
            scalar_count,
            corners.len(),
            [
                "obj-segment-texcoord-source-values",
                "obj-segment-texcoord-source-indices",
            ],
        )?;
        for_rows(
            context,
            remap.sources.len(),
            "obj-dense-texcoord-projection-work",
            |context, cursor| {
                let source = remap.sources.as_slice()[cursor];
                let value = parsed.texcoords.as_slice().get(source).ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "obj-texcoord-source-index-out-of-range",
                    ))
                })?;
                let index = u32::try_from(cursor)
                    .map_err(|_| context.allocation_failure("obj-texcoord-source-index-space"))?;
                built
                    .source_values
                    .try_extend_from_slice_reserved(&value.values[..usize::from(texcoord_lanes)])?;
                remap.indices.as_mut_slice()[source] = Some(index);
                Ok(())
            },
        )?;
        for_rows(
            context,
            corners.len(),
            "obj-dense-texcoord-indices-work",
            |context, cursor| {
                let source = corners[cursor].texcoord.ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "complete-texcoord-channel-has-missing-index",
                    ))
                })?;
                built
                    .source_indices
                    .try_push_reserved(remap.get(context, source)?)
            },
        )?;
        Some(built)
    } else {
        None
    };
    let normals = if let Some(remap) = normal_remap.as_mut() {
        let mut built = projection(
            context,
            remap.sources.len(),
            corners.len(),
            [
                "obj-segment-normal-source-values",
                "obj-segment-normal-source-indices",
            ],
        )?;
        for_rows(
            context,
            remap.sources.len(),
            "obj-dense-normal-projection-work",
            |context, cursor| {
                let source = remap.sources.as_slice()[cursor];
                let value = parsed
                    .normals
                    .as_slice()
                    .get(source)
                    .copied()
                    .ok_or_else(|| {
                        context.format_failure(ObjFailure::internal(
                            "obj-normal-source-index-out-of-range",
                        ))
                    })?;
                let index = u32::try_from(cursor)
                    .map_err(|_| context.allocation_failure("obj-normal-source-index-space"))?;
                built.source_values.try_push_reserved(value)?;
                remap.indices.as_mut_slice()[source] = Some(index);
                Ok(())
            },
        )?;
        for_rows(
            context,
            corners.len(),
            "obj-dense-normal-indices-work",
            |context, cursor| {
                let source = corners[cursor].normal.ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "complete-normal-channel-has-missing-index",
                    ))
                })?;
                built
                    .source_indices
                    .try_push_reserved(remap.get(context, source)?)
            },
        )?;
        Some(built)
    } else {
        None
    };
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
    let built = BuiltGeometryStreams {
        positions,
        texcoords,
        texcoord_lanes,
        normals,
        indices,
        attribute_stream_count,
        colors: None,
    };
    #[cfg(test)]
    super::dense_tests::capture(
        position_remap.sources.as_slice(),
        texcoord_remap
            .as_ref()
            .map(|remap| remap.sources.as_slice()),
        normal_remap.as_ref().map(|remap| remap.sources.as_slice()),
        &built,
    );
    // These are per-segment lookup tables, never borrowed by canonical authoring.
    drop((position_remap, texcoord_remap, normal_remap));
    Ok(built)
}
