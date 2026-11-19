use crate::mtl::{
    self, MaterialLibrary, MaterialSource, ParsedMaterial, ParsedMetadata, ParsedMetadataValue,
    ParsedTexture,
};
use crate::obj::{
    MaterialNameId, ParsedObj, ParsedTexcoord, PrimitiveKind, PrimitiveRecord, StateNameId,
    VertexReference,
};
use crate::parser::usize_amount;
use crate::{FORMAT_ID, ObjFailure, material_texture_role};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, Color, CustomAttributeSemantic,
    DeformationAuthoringBatch, ExtensionValueRef, FormatId, GeometryAttributeAuthoring,
    GeometryAuthoringBatch, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, GeometryValueSource, ImageAuthoring,
    ImageLocalId, LegacyMaterialFactors, LogicalMeshLocalId, MAX_ENTITY_NAME_BYTES,
    MaterialAuthoring, MaterialBindingAuthoring, MaterialFactors, MaterialLocalId,
    MetadataAuthoringBatch, MetadataAuthoringEntry, NamespacedName, NodeAuthoringBatch,
    NodeAuthoringNode, NodeLocalId, Presence, ProfileAuthoringBatch, ProfileOwner,
    ResourceIdentityLocalId, SamplerAuthoring, SamplerLocalId, SceneAuthoringBatch, SceneSpace,
    ShadingModel as CanonicalShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring, SpatialAuthoringBatch,
    TextureAuthoring, TextureBlendOperation, TextureLocalId, Vec3,
};
use baozi_import::{
    DiagnosticCode, ImportWorkClass, MeteredVec, ParseContext, ParseResult, SourceScopeEntityKind,
};

mod dense;
mod smoothing;

#[cfg(test)]
mod dense_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SegmentKey {
    object: usize,
    kind: PrimitiveKind,
    material: Option<MaterialNameId>,
    texcoord: CornerChannelState,
    normal: CornerChannelState,
    texcoord_lanes: u8,
}

fn bounded_entity_name(name: &str) -> Option<&str> {
    (name.len() <= MAX_ENTITY_NAME_BYTES).then_some(name)
}

impl SegmentKey {
    fn from_record(record: &PrimitiveRecord) -> Self {
        let channel = |state| CornerChannelState {
            has_source: state & 1 != 0,
            has_missing: state & 2 != 0,
        };
        Self {
            object: record.object,
            kind: record.kind,
            material: record.material,
            texcoord: channel(record.channels.texcoord),
            normal: channel(record.channels.normal),
            texcoord_lanes: record.channels.texcoord_lanes,
        }
    }

    fn shares_smoothing_run(self, other: Self) -> bool {
        matches!(
            self.kind,
            PrimitiveKind::Triangles | PrimitiveKind::Polygons
        ) && self
            == Self {
                texcoord_lanes: self.texcoord_lanes,
                ..other
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IndexedPosition {
    source_index: usize,
    occurrence: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct CornerChannelState {
    has_source: bool,
    has_missing: bool,
}

impl CornerChannelState {
    const fn is_partial(self) -> bool {
        self.has_source && self.has_missing
    }

    const fn is_complete(self) -> bool {
        self.has_source && !self.has_missing
    }
}

#[derive(Debug, Clone, Copy)]
struct CornerChannelSelection {
    texcoords: bool,
    normals: bool,
}

impl CornerChannelSelection {
    fn retained_count(self) -> usize {
        usize::from(self.texcoords) + usize::from(self.normals)
    }
}

// Each row touches one source/corner and at most one XYZ/UVW value, below eight actions.
const ROWS_PER_POLL: usize = 32;

fn for_rows<'session, 'inv: 'session>(
    context: &mut ParseContext<'session, 'inv>,
    len: usize,
    resource: &'static str,
    mut visit: impl FnMut(&mut ParseContext<'session, 'inv>, usize) -> ParseResult<()>,
) -> ParseResult<()> {
    #[cfg(test)]
    dense_tests::before_rows(context, resource)?;
    for start in (0..len).step_by(ROWS_PER_POLL) {
        let end = start.saturating_add(ROWS_PER_POLL).min(len);
        context.charge(
            ImportWorkClass::WorkUnits,
            usize_amount(context, end - start, resource)?,
        )?;
        for cursor in start..end {
            visit(context, cursor)?;
            #[cfg(test)]
            dense_tests::row_completed(resource);
        }
    }
    context.poll()
}

// Native pool ordinals in expanded corner order, independent of compact Position indices.
struct BuiltCornerSources<'session> {
    texcoords: Option<MeteredVec<'session, usize>>,
    normals: Option<MeteredVec<'session, usize>>,
}

impl<'session> BuiltCornerSources<'session> {
    fn new(
        context: &mut ParseContext<'session, '_>,
        parsed: &ParsedObj<'_>,
        corners: &[VertexReference],
        channels: CornerChannelSelection,
    ) -> ParseResult<Self> {
        let texcoords = if channels.texcoords {
            let mut indices = context.vec("obj-segment-texcoord-source-indices");
            context.reserve(&mut indices, corners.len())?;
            for_rows(
                context,
                corners.len(),
                "obj-texcoord-corner-sources-work",
                |context, cursor| {
                    let source = corners[cursor].texcoord.ok_or_else(|| {
                        context.format_failure(ObjFailure::internal(
                            "complete-texcoord-channel-has-missing-index",
                        ))
                    })?;
                    if source >= parsed.texcoords.len() {
                        return Err(context.format_failure(ObjFailure::internal(
                            "obj-texcoord-source-index-out-of-range",
                        )));
                    }
                    indices.try_push_reserved(source)
                },
            )?;
            Some(indices)
        } else {
            None
        };
        let normals = if channels.normals {
            let mut indices = context.vec("obj-segment-normal-source-indices");
            context.reserve(&mut indices, corners.len())?;
            for_rows(
                context,
                corners.len(),
                "obj-normal-corner-sources-work",
                |context, cursor| {
                    let source = corners[cursor].normal.ok_or_else(|| {
                        context.format_failure(ObjFailure::internal(
                            "complete-normal-channel-has-missing-index",
                        ))
                    })?;
                    if source >= parsed.normals.len() {
                        return Err(context.format_failure(ObjFailure::internal(
                            "obj-normal-source-index-out-of-range",
                        )));
                    }
                    indices.try_push_reserved(source)
                },
            )?;
            Some(indices)
        } else {
            None
        };
        Ok(Self { texcoords, normals })
    }
}

fn read_corner_source<'a>(
    indices: &[usize],
    lanes: usize,
    scalar_offset: usize,
    destination: &mut [f32],
    mut source_tuple: impl FnMut(usize) -> Option<&'a [f32]>,
) -> usize {
    if lanes == 0 {
        return 0;
    }
    let Some(indices) = indices.get(scalar_offset / lanes..) else {
        return 0;
    };
    let mut lane = scalar_offset % lanes;
    let mut written = 0;
    for source in indices {
        if written == destination.len() {
            break;
        }
        let count = (lanes - lane).min(destination.len() - written);
        let Some(values) = source_tuple(*source).and_then(|tuple| tuple.get(lane..lane + count))
        else {
            return written;
        };
        destination[written..written + count].copy_from_slice(values);
        written += count;
        lane = 0;
    }
    written
}

struct TexcoordCornerSource<'a> {
    values: &'a [ParsedTexcoord],
    indices: &'a [usize],
    key: &'a SegmentKey,
}

impl GeometryValueSource<f32> for TexcoordCornerSource<'_> {
    fn read(
        &self,
        scalar_offset: usize,
        destination: &mut [f32],
    ) -> Result<usize, std::convert::Infallible> {
        Ok(read_corner_source(
            self.indices,
            usize::from(self.key.texcoord_lanes),
            scalar_offset,
            destination,
            |source| self.values.get(source).map(|value| value.values.as_slice()),
        ))
    }
}

struct NormalCornerSource<'a> {
    values: &'a [[f32; 3]],
    indices: &'a [usize],
}

impl GeometryValueSource<f32> for NormalCornerSource<'_> {
    fn read(
        &self,
        scalar_offset: usize,
        destination: &mut [f32],
    ) -> Result<usize, std::convert::Infallible> {
        Ok(read_corner_source(
            self.indices,
            3,
            scalar_offset,
            destination,
            |source| self.values.get(source).map(<[f32; 3]>::as_slice),
        ))
    }
}

struct SegmentCornerSources<'a> {
    texcoords: Option<TexcoordCornerSource<'a>>,
    normals: Option<NormalCornerSource<'a>>,
}

impl<'a> SegmentCornerSources<'a> {
    fn new(parsed: &'a ParsedObj<'_>, segment: &'a BuiltSegment<'_>) -> Self {
        Self {
            texcoords: segment.corner_sources.texcoords.as_ref().map(|indices| {
                TexcoordCornerSource {
                    values: parsed.texcoords.as_slice(),
                    indices: indices.as_slice(),
                    key: &segment.key,
                }
            }),
            normals: segment
                .corner_sources
                .normals
                .as_ref()
                .map(|indices| NormalCornerSource {
                    values: parsed.normals.as_slice(),
                    indices: indices.as_slice(),
                }),
        }
    }
}

struct SegmentBuilder<'session> {
    key: SegmentKey,
    corner_references: MeteredVec<'session, VertexReference>,
    face_vertex_counts: MeteredVec<'session, u32>,
    smoothing_groups: Option<MeteredVec<'session, u32>>,
    attribute_stream_count: usize,
    groups: MeteredVec<'session, GroupRun>,
    element_count: usize,
    has_colors: bool,
    has_positive_smoothing: bool,
}

#[derive(Clone, Copy)]
struct GroupRun {
    name: Option<StateNameId>,
    first_element: usize,
    element_count: usize,
}

fn state_name<'parsed>(
    context: &mut ParseContext<'_, '_>,
    parsed: &'parsed ParsedObj<'_>,
    id: StateNameId,
) -> ParseResult<&'parsed str> {
    parsed.state_name(id).ok_or_else(|| {
        context.format_failure(ObjFailure::internal("segment-state-name-id-out-of-range"))
    })
}

fn record_partial_attribute_losses(
    context: &mut ParseContext<'_, '_>,
    segment_index: usize,
    partial_texcoords: bool,
    partial_normals: bool,
) -> ParseResult<()> {
    if !partial_texcoords && !partial_normals {
        return Ok(());
    }

    // Sparse canonical attributes supply defaults; they do not encode absent corner values.
    let segment_amount = usize_amount(context, segment_index, "obj-partial-attribute-segment")?;
    let mut object_path = context.string("obj-partial-attribute-object-path");
    for (partial, channel, code) in [
        (
            partial_texcoords,
            "texcoord",
            "obj.partial_texcoord_channel",
        ),
        (partial_normals, "normal", "obj.partial_normal_channel"),
    ] {
        if !partial {
            continue;
        }
        object_path.truncate(0);
        context.write_fmt(
            &mut object_path,
            format_args!("/segments/{segment_index}/attributes/{channel}"),
        )?;
        let code = DiagnosticCode::new(code).expect("static OBJ diagnostic code must be valid");
        context.record_source_semantic_loss(
            code,
            SourceScopeEntityKind::Mesh,
            object_path.as_str(),
            |details| {
                details.unsigned("segment_index", segment_amount);
                details.string("channel", channel);
            },
            format_args!(
                "OBJ segment {segment_index} mixes corners with and without {channel} values; dropping this partial channel requires explicit source semantic loss authorization"
            ),
        )?;
    }
    Ok(())
}

fn checked_attribute_stream_count(
    context: &ParseContext<'_, '_>,
    current: usize,
    additional: usize,
) -> ParseResult<usize> {
    let count = current
        .checked_add(additional)
        .ok_or_else(|| context.allocation_failure("obj-attribute-stream-count"))?;
    context.enforce_resource_limit(
        "max_vertex_attribute_streams_per_mesh",
        usize_amount(context, count, "obj-attribute-stream-count")?,
        usize_amount(
            context,
            context.limits().max_vertex_attribute_streams_per_mesh,
            "obj-attribute-stream-limit",
        )?,
    )?;
    Ok(count)
}

impl<'session> SegmentBuilder<'session> {
    fn new(context: &mut ParseContext<'session, '_>, key: SegmentKey) -> ParseResult<Self> {
        let attribute_stream_count = checked_attribute_stream_count(context, 0, 1)?;
        context.charge(ImportWorkClass::AttributeStreams, 1)?;
        Ok(Self {
            key,
            corner_references: context.vec("obj-segment-corner-references"),
            face_vertex_counts: context.vec("obj-face-vertex-counts"),
            smoothing_groups: None,
            attribute_stream_count,
            groups: context.vec("obj-group-runs"),
            element_count: 0,
            has_colors: false,
            has_positive_smoothing: false,
        })
    }

    fn push_record(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        face: &PrimitiveRecord,
        parsed: &ParsedObj<'_>,
    ) -> ParseResult<()> {
        let count = face.vertices.len();
        let surface = matches!(
            face.kind,
            PrimitiveKind::Triangles | PrimitiveKind::Polygons
        );
        let prior_faces = self.element_count;
        let count_cells = usize::from(face.kind == PrimitiveKind::Polygons);
        let references = if face.kind == PrimitiveKind::Lines {
            (count - 1)
                .checked_mul(2)
                .ok_or_else(|| context.allocation_failure("obj-line-topology-cells"))?
        } else {
            count
        };
        let elements = match face.kind {
            PrimitiveKind::Points => count,
            PrimitiveKind::Lines => count - 1,
            PrimitiveKind::Triangles | PrimitiveKind::Polygons => 1,
        };
        let topology_cells = references
            .checked_add(count_cells)
            .ok_or_else(|| context.allocation_failure("obj-canonical-topology-counter"))?;
        let smoothing = if surface {
            face.smoothing.canonical_value()
        } else {
            None
        };
        let activates_smoothing = self.smoothing_groups.is_none() && smoothing.is_some();
        let additional_streams = usize::from(activates_smoothing);
        let stream_count = checked_attribute_stream_count(
            context,
            self.attribute_stream_count,
            additional_streams,
        )?;
        let smoothing_cells = if self.smoothing_groups.is_some() {
            1
        } else if activates_smoothing {
            prior_faces
                .checked_add(1)
                .ok_or_else(|| context.allocation_failure("obj-smoothing-group-cell-count"))?
        } else {
            0
        };
        context.charge_batch([
            (ImportWorkClass::AttributeStreams, additional_streams as u64),
            (
                ImportWorkClass::AttributeCells,
                usize_amount(
                    context,
                    smoothing_cells,
                    "obj-canonical-smoothing-group-cells",
                )?,
            ),
            (
                ImportWorkClass::TopologyCells,
                usize_amount(context, topology_cells, "obj-canonical-topology-cells")?,
            ),
        ])?;
        let count_u32 = u32::try_from(count)
            .map_err(|_| context.allocation_failure("obj-face-vertex-count"))?;
        if face.kind == PrimitiveKind::Polygons {
            context.push(&mut self.face_vertex_counts, count_u32)?;
        }
        if let Some(groups) = self.smoothing_groups.as_mut() {
            let group = smoothing.unwrap_or(0);
            self.has_positive_smoothing |= group != 0;
            context.push(groups, group)?;
        } else if let Some(value) = smoothing {
            self.has_positive_smoothing = value != 0;
            let mut groups = context.vec("obj-face-smoothing-groups");
            context.reserve(&mut groups, smoothing_cells)?;
            mtl::for_work_chunks(
                context,
                prior_faces,
                "obj-smoothing-group-backfill-work",
                |_, range| {
                    for _ in range {
                        groups.try_push_reserved(0)?;
                    }
                    Ok(())
                },
            )?;
            context.charge(ImportWorkClass::WorkUnits, 1)?;
            groups.try_push_reserved(value)?;
            self.smoothing_groups = Some(groups);
        }
        if let Some(last) = self
            .groups
            .as_mut_slice()
            .last_mut()
            .filter(|run| run.name == face.group)
        {
            last.element_count += elements;
        } else if face.group.is_some() || !self.groups.is_empty() {
            context.push(
                &mut self.groups,
                GroupRun {
                    name: face.group,
                    first_element: self.element_count,
                    element_count: elements,
                },
            )?;
        }
        self.element_count += elements;
        context.reserve(&mut self.corner_references, references)?;
        for start in (0..references).step_by(64) {
            context.poll()?;
            for index in start..(start + 64).min(references) {
                // A line statement owns its edges; adjacent statements never share an endpoint.
                let source = if face.kind == PrimitiveKind::Lines {
                    index / 2 + index % 2
                } else {
                    index
                };
                let vertex = &parsed.vertex_references.as_slice()[face.vertices.start + source];
                self.corner_references.try_push_reserved(*vertex)?;
                if let Some(colors) = parsed.colors.as_ref() {
                    self.has_colors |= colors.as_slice()[vertex.position].components != 0;
                }
            }
        }
        self.attribute_stream_count = stream_count;
        Ok(())
    }

    fn materialize_geometry(
        &self,
        context: &mut ParseContext<'session, '_>,
        parsed: &ParsedObj<'_>,
        smoothing_end: Option<u32>,
    ) -> ParseResult<BuiltGeometryStreams<'session>> {
        if self.corner_references.is_empty() {
            return Err(
                context.format_failure(ObjFailure::internal("segment-has-no-vertex-references"))
            );
        }
        let channels = CornerChannelSelection {
            texcoords: self.key.texcoord.is_complete(),
            normals: self.key.normal.is_complete(),
        };
        let additional_streams = channels.retained_count() + usize::from(smoothing_end.is_some());
        let stream_count = checked_attribute_stream_count(
            context,
            self.attribute_stream_count,
            additional_streams,
        )?;
        let cells = self
            .corner_references
            .len()
            .checked_mul(channels.retained_count())
            .ok_or_else(|| context.allocation_failure("obj-canonical-attribute-cells"))?;
        context.charge_batch([
            (
                ImportWorkClass::AttributeStreams,
                usize_amount(
                    context,
                    additional_streams,
                    "obj-canonical-attribute-stream-count",
                )?,
            ),
            (
                ImportWorkClass::AttributeCells,
                usize_amount(context, cells, "obj-canonical-attribute-cells")?,
            ),
        ])?;
        let mut streams = self.materialize_admitted_geometry(
            context,
            parsed,
            channels,
            stream_count,
            smoothing_end,
        )?;
        if self.has_colors
            && let Some(source_colors) = parsed.colors.as_ref()
        {
            streams.attribute_stream_count =
                checked_attribute_stream_count(context, streams.attribute_stream_count, 2)?;
            let vertices = streams.positions.len() / 3;
            context.charge_batch([
                (ImportWorkClass::AttributeStreams, 2),
                (
                    ImportWorkClass::AttributeCells,
                    usize_amount(context, vertices, "obj-color-cells")?
                        .checked_mul(2)
                        .ok_or_else(|| context.allocation_failure("obj-color-cells"))?,
                ),
            ])?;
            let mut values = context.vec("obj-effective-vertex-colors");
            let mut components = context.vec("obj-vertex-color-components");
            context.resize(&mut values, vertices, [1.0; 4])?;
            context.resize(&mut components, vertices, 0)?;
            for start in (0..self.corner_references.len()).step_by(64) {
                context.charge(
                    ImportWorkClass::WorkUnits,
                    (self.corner_references.len() - start).min(64) as u64,
                )?;
                for corner in start..(start + 64).min(self.corner_references.len()) {
                    let source = source_colors.as_slice()
                        [self.corner_references.as_slice()[corner].position];
                    let vertex = streams.indices.as_slice()[corner] as usize;
                    values.as_mut_slice()[vertex] = source.values;
                    components.as_mut_slice()[vertex] = source.components;
                }
            }
            streams.colors = Some(BuiltColors { values, components });
        }
        Ok(streams)
    }

    fn materialize_admitted_geometry(
        &self,
        context: &mut ParseContext<'session, '_>,
        parsed: &ParsedObj<'_>,
        channels: CornerChannelSelection,
        total_attribute_stream_count: usize,
        smoothing_end: Option<u32>,
    ) -> ParseResult<BuiltGeometryStreams<'session>> {
        let corner_count = self.corner_references.len();
        if dense::eligible(corner_count, parsed.positions.len()) {
            return dense::materialize(
                context,
                parsed,
                self.corner_references.as_slice(),
                channels,
                total_attribute_stream_count,
                smoothing_end,
            );
        }
        // Source-sparse segments retain the occurrence-based general algorithm.
        #[cfg(test)]
        dense_tests::general_segment();
        let mut sorted_positions = context.vec("obj-sorted-position-references");
        context.reserve(&mut sorted_positions, corner_count)?;
        mtl::for_work_chunks(
            context,
            corner_count,
            "obj-corner-reference-copy-work",
            |_, range| {
                for occurrence in range {
                    let corner = self.corner_references.as_slice()[occurrence];
                    sorted_positions.try_push_reserved(IndexedPosition {
                        source_index: corner.position,
                        occurrence,
                    })?;
                }
                Ok(())
            },
        )?;
        mtl::interruptible_sort_by(context, &mut sorted_positions, |work, left, right| {
            mtl::compare(work, || {
                (left.source_index, left.occurrence).cmp(&(right.source_index, right.occurrence))
            })
        })?;
        let mut first_position_occurrences = context.vec("obj-first-position-occurrences");
        context.reserve(&mut first_position_occurrences, corner_count)?;
        mtl::for_work_chunks(
            context,
            corner_count,
            "obj-first-position-occurrence-init-work",
            |context, range| context.resize(&mut first_position_occurrences, range.end, false),
        )?;

        let mut unique_position_count = 0usize;
        let mut previous_position = None;
        mtl::for_work_chunks(
            context,
            sorted_positions.len(),
            "obj-position-grouping-work",
            |work, range| {
                for cursor in range {
                    let indexed = sorted_positions.as_slice()[cursor];
                    if previous_position != Some(indexed.source_index) {
                        let next_count = unique_position_count
                            .checked_add(1)
                            .ok_or_else(|| work.allocation_failure("obj-unique-position-count"))?;
                        previous_position = Some(indexed.source_index);
                        first_position_occurrences.as_mut_slice()[indexed.occurrence] = true;
                        unique_position_count = next_count;
                    }
                }
                Ok(())
            },
        )?;
        let mut positions = context.vec("obj-segment-position-scalars");
        let mut indices = context.vec("obj-segment-indices");
        let position_scalar_count = unique_position_count
            .checked_mul(3)
            .ok_or_else(|| context.allocation_failure("obj-position-scalar-count"))?;
        context.reserve(&mut positions, position_scalar_count)?;
        context.reserve(&mut indices, corner_count)?;
        mtl::for_work_chunks(
            context,
            corner_count,
            "obj-position-index-init-work",
            |context, range| context.resize(&mut indices, range.end, 0),
        )?;

        for (chunk_index, first_flags) in
            first_position_occurrences.as_slice().chunks(64).enumerate()
        {
            let start = chunk_index
                .checked_mul(64)
                .ok_or_else(|| context.allocation_failure("obj-geometry-materialization-offset"))?;
            let end = start
                .checked_add(first_flags.len())
                .ok_or_else(|| context.allocation_failure("obj-geometry-materialization-offset"))?;
            let chunk_positions = first_flags.iter().filter(|is_first| **is_first).count();
            let amounts = [
                usize_amount(
                    context,
                    first_flags.len(),
                    "obj-geometry-materialization-work",
                )?,
                usize_amount(context, chunk_positions, "obj-canonical-vertices")?,
            ];
            context.charge_batch([
                (ImportWorkClass::WorkUnits, amounts[0]),
                (ImportWorkClass::Vertices, amounts[1]),
            ])?;
            for occurrence in start..end {
                let corner = self.corner_references.as_slice()[occurrence];
                if first_position_occurrences.as_slice()[occurrence] {
                    let position = parsed.positions.as_slice()[corner.position];
                    let index =
                        canonical_u32(context, positions.len() / 3, "obj-vertex-index-space")?;
                    indices.as_mut_slice()[occurrence] = index;
                    positions
                        .try_extend_from_slice_reserved(&[position.x, position.y, position.z])?;
                }
            }
        }

        let mut current_position = None;
        let mut canonical_index = 0u32;
        mtl::for_work_chunks(
            context,
            sorted_positions.len(),
            "obj-position-remap-work",
            |_, range| {
                for cursor in range {
                    let indexed = sorted_positions.as_slice()[cursor];
                    if current_position != Some(indexed.source_index) {
                        current_position = Some(indexed.source_index);
                        canonical_index = indices.as_slice()[indexed.occurrence];
                    } else {
                        indices.as_mut_slice()[indexed.occurrence] = canonical_index;
                    }
                }
                Ok(())
            },
        )?;

        drop(sorted_positions);
        let smoothing_vertices = smoothing_end
            .map(|end| {
                smoothing::collect_vertices(
                    context,
                    unique_position_count,
                    corner_count,
                    end,
                    |i| {
                        first_position_occurrences.as_slice()[i]
                            .then(|| self.corner_references.as_slice()[i].position)
                    },
                )
            })
            .transpose()?;
        drop(first_position_occurrences);
        let corner_sources =
            BuiltCornerSources::new(context, parsed, self.corner_references.as_slice(), channels)?;
        Ok(BuiltGeometryStreams {
            positions,
            corner_sources,
            indices,
            attribute_stream_count: total_attribute_stream_count,
            colors: None,
            smoothing_vertices,
        })
    }

    fn finish(
        self,
        context: &mut ParseContext<'session, '_>,
        parsed: &ParsedObj<'_>,
        material: Option<MaterialLocalId>,
        smoothing_end: Option<u32>,
    ) -> ParseResult<(
        BuiltSegment<'session>,
        Option<smoothing::VertexRows<'session>>,
    )> {
        let streams = self.materialize_geometry(context, parsed, smoothing_end)?;
        let SegmentBuilder {
            key,
            corner_references,
            face_vertex_counts,
            smoothing_groups,
            attribute_stream_count: _,
            groups,
            element_count: _,
            has_colors: _,
            has_positive_smoothing: _,
        } = self;
        drop(corner_references);
        let BuiltGeometryStreams {
            positions,
            corner_sources,
            indices,
            attribute_stream_count,
            colors,
            smoothing_vertices,
        } = streams;
        Ok((
            BuiltSegment {
                key,
                positions,
                corner_sources,
                indices,
                face_vertex_counts,
                smoothing_groups,
                attribute_stream_count,
                material,
                groups,
                colors,
            },
            smoothing_vertices,
        ))
    }
}

struct BuiltGeometryStreams<'session> {
    positions: MeteredVec<'session, f32>,
    corner_sources: BuiltCornerSources<'session>,
    indices: MeteredVec<'session, u32>,
    attribute_stream_count: usize,
    colors: Option<BuiltColors<'session>>,
    smoothing_vertices: Option<smoothing::VertexRows<'session>>,
}

#[derive(Clone, Copy)]
struct ObjectRange {
    object: usize,
    start: usize,
    count: usize,
}

struct BuiltColors<'session> {
    values: MeteredVec<'session, [f32; 4]>,
    components: MeteredVec<'session, u32>,
}

struct BuiltSegment<'session> {
    key: SegmentKey,
    positions: MeteredVec<'session, f32>,
    corner_sources: BuiltCornerSources<'session>,
    indices: MeteredVec<'session, u32>,
    face_vertex_counts: MeteredVec<'session, u32>,
    smoothing_groups: Option<MeteredVec<'session, u32>>,
    attribute_stream_count: usize,
    material: Option<MaterialLocalId>,
    groups: MeteredVec<'session, GroupRun>,
    colors: Option<BuiltColors<'session>>,
}

pub(crate) fn scene_from_parsed<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: ParsedObj<'session>,
    library: &MaterialLibrary<'session>,
) -> ParseResult<()> {
    if parsed.primitives.is_empty() {
        return Err(context.format_failure(ObjFailure::empty_geometry()));
    }
    let projection = prepare_material_bindings(context, library, &parsed)?;
    let mut segments = context.vec("obj-complete-batch-segments");
    let mut smoothing_mappings = context.vec("obj-smoothing-vertex-mappings");
    let mut current: Option<SegmentBuilder<'session>> = None;
    let mut object_start = 0;
    let mut inspected_until = 0;
    let mut shared_end = None;
    let records = parsed.primitives.as_slice();
    for (chunk, faces) in records.chunks(64).enumerate() {
        context.poll()?;
        for (offset, face) in faces.iter().enumerate() {
            let key = SegmentKey::from_record(face);
            if current.as_ref().is_some_and(|segment| segment.key != key)
                && let Some(segment) = current.take()
            {
                let record = chunk * 64 + offset;
                // Inspect each width run once, even if it has too few positive partitions.
                if record > inspected_until && segment.key.shares_smoothing_run(key) {
                    (inspected_until, shared_end) = smoothing::inspect_run(
                        context,
                        records,
                        record,
                        &segment,
                        segments.len() - object_start,
                    )?;
                }
                let smoothing_end = shared_end.filter(|_| segment.has_positive_smoothing);
                flush_segment(
                    context,
                    &mut segments,
                    projection.bindings.as_slice(),
                    &parsed,
                    segment,
                    smoothing_end,
                    &mut smoothing_mappings,
                )?;
                // The segment just flushed still belonged to the run at its exclusive end.
                if record == inspected_until {
                    shared_end = None;
                }
            }
            if current.is_none() {
                if segments
                    .as_slice()
                    .last()
                    .is_none_or(|segment: &BuiltSegment<'_>| segment.key.object != key.object)
                {
                    context.charge(ImportWorkClass::Meshes, 1)?;
                    object_start = segments.len();
                }
                current = Some(SegmentBuilder::new(context, key)?);
            }
            let segment = current.as_mut().ok_or_else(|| {
                context.format_failure(ObjFailure::internal(
                    "mesh-segment-missing-after-initialization",
                ))
            })?;
            segment.push_record(context, face, &parsed)?;
        }
    }
    if let Some(segment) = current {
        let smoothing_end = shared_end.filter(|_| segment.has_positive_smoothing);
        flush_segment(
            context,
            &mut segments,
            projection.bindings.as_slice(),
            &parsed,
            segment,
            smoothing_end,
            &mut smoothing_mappings,
        )?;
    }
    submit_complete_batch(
        context,
        &parsed,
        &projection.materials,
        &mut segments,
        smoothing_mappings.as_slice(),
    )
}

fn flush_segment<'session>(
    context: &mut ParseContext<'session, '_>,
    segments: &mut MeteredVec<'session, BuiltSegment<'session>>,
    material_bindings: &[Option<MaterialLocalId>],
    parsed: &ParsedObj<'_>,
    segment: SegmentBuilder<'session>,
    smoothing_end: Option<u32>,
    smoothing_mappings: &mut MeteredVec<'session, smoothing::Mapping<'session>>,
) -> ParseResult<()> {
    record_partial_attribute_losses(
        context,
        segments.len(),
        segment.key.texcoord.is_partial(),
        segment.key.normal.is_partial(),
    )?;
    let material = if let Some(id) = segment.key.material {
        Some(
            material_bindings
                .get(id.index())
                .copied()
                .flatten()
                .ok_or_else(|| {
                    context.format_failure(ObjFailure::internal(
                        "segment-material-missing-from-prepared-bindings",
                    ))
                })?,
        )
    } else {
        None
    };
    context.charge(ImportWorkClass::Primitives, 1)?;
    let (built, smoothing_vertices) = segment.finish(context, parsed, material, smoothing_end)?;
    if let Some(rows) = smoothing_vertices {
        context.push(
            smoothing_mappings,
            smoothing::Mapping {
                primitive: segments.len(),
                rows,
            },
        )?;
    }
    context.push(segments, built)
}

struct BuiltMaterial<'input, 'session> {
    name: &'input str,
    shading_model: CanonicalShadingModel,
    factors: MaterialFactors,
    definition: Option<&'input ParsedMaterial<'session>>,
    textures: MeteredVec<'session, BuiltTexture<'input, 'session>>,
}

struct BuiltTexture<'input, 'session> {
    parsed: &'input ParsedTexture<'session>,
    resource: ResourceIdentityLocalId,
}

struct MaterialProjection<'session, 'input> {
    bindings: MeteredVec<'session, Option<MaterialLocalId>>,
    materials: MeteredVec<'session, BuiltMaterial<'input, 'session>>,
}

fn prepare_material_bindings<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    library: &'input MaterialLibrary<'session>,
    parsed: &'input ParsedObj<'session>,
) -> ParseResult<MaterialProjection<'session, 'input>> {
    let faces = parsed.primitives.as_slice();
    let mut bindings = context.vec("obj-material-bindings");
    context.reserve(&mut bindings, parsed.material_names.len())?;
    mtl::for_work_chunks(
        context,
        parsed.material_names.len(),
        "obj-material-binding-init-work",
        |context, range| context.resize(&mut bindings, range.end, None),
    )?;
    let mut materials = context.vec("obj-complete-batch-materials");
    mtl::for_work_chunks(
        context,
        faces.len(),
        "obj-material-binding-scan-work",
        |work, range| {
            for index in range {
                if let Some(id) = faces[index].material {
                    let binding = bindings.as_mut_slice().get_mut(id.index()).ok_or_else(|| {
                        work.format_failure(ObjFailure::internal("material-name-id-out-of-range"))
                    })?;
                    if binding.is_none() {
                        let name = parsed.material_name(id).ok_or_else(|| {
                            work.format_failure(ObjFailure::internal(
                                "material-name-id-out-of-range",
                            ))
                        })?;
                        let material = build_material(work, library, name)?;
                        let local = canonical_u32(work, materials.len(), "obj-material-local-id")?;
                        work.push(&mut materials, material)?;
                        *binding = Some(MaterialLocalId::new(local));
                    }
                }
            }
            Ok(())
        },
    )?;

    Ok(MaterialProjection {
        bindings,
        materials,
    })
}

fn build_material<'input, 'session>(
    context: &mut ParseContext<'session, '_>,
    library: &'input MaterialLibrary<'session>,
    name: &'input str,
) -> ParseResult<BuiltMaterial<'input, 'session>> {
    if let Some(parsed) = library.find(context, name)? {
        material_from_parsed(context, library, parsed)
    } else {
        mtl::push_warning(
            context,
            None,
            "obj.material_missing",
            format_args!("OBJ material '{name}' was referenced but not defined"),
        )?;
        material_from_factors(
            context,
            name,
            Vec3::ZERO,
            Color::WHITE,
            Vec3::ZERO,
            Color::linear_rgba(0.0, 0.0, 0.0, 1.0),
            0.0,
            None,
        )
    }
}

fn material_from_parsed<'input, 'session>(
    context: &mut ParseContext<'session, '_>,
    library: &'input MaterialLibrary<'session>,
    parsed: &'input ParsedMaterial<'session>,
) -> ParseResult<BuiltMaterial<'input, 'session>> {
    let mut material = material_from_factors(
        context,
        parsed.name.as_str(),
        parsed.ambient,
        parsed.base_color,
        parsed.specular,
        parsed.emissive,
        parsed_shininess(&parsed.metadata),
        Some(parsed),
    )?;
    for texture in parsed.textures.as_slice() {
        if let Some(texture) = load_material_texture(context, library, texture)? {
            context.push(&mut material.textures, texture)?;
        }
    }
    Ok(material)
}

fn load_material_texture<'input, 'session>(
    context: &mut ParseContext<'session, '_>,
    library: &MaterialLibrary<'session>,
    texture: &'input ParsedTexture<'session>,
) -> ParseResult<Option<BuiltTexture<'input, 'session>>> {
    let origin = library
        .origin(texture.origin)
        .ok_or_else(|| context.format_failure(ObjFailure::internal("texture-origin-missing")))?;
    let outcome =
        context.dependency(origin, &material_texture_role(), texture.reference.as_str())?;
    let snapshot = match outcome.into_result() {
        Ok(snapshot) => snapshot,
        Err(evidence) => {
            mtl::push_warning(
                context,
                None,
                "obj.mtl_texture_unavailable",
                format_args!(
                    "optional material texture '{}' is unavailable; owner={:?}, cache={:?}",
                    evidence.normalized_path(),
                    evidence.owner(),
                    evidence.cache_disposition()
                ),
            )?;
            return Ok(None);
        }
    };
    let resource = context.resource(&snapshot)?;
    Ok(Some(BuiltTexture {
        parsed: texture,
        resource,
    }))
}

#[allow(clippy::too_many_arguments)]
fn material_from_factors<'input, 'session>(
    context: &mut ParseContext<'session, '_>,
    name: &'input str,
    ambient: Vec3,
    base_color: Color,
    specular: Vec3,
    emissive: Color,
    shininess: f32,
    definition: Option<&'input ParsedMaterial<'session>>,
) -> ParseResult<BuiltMaterial<'input, 'session>> {
    let legacy = LegacyMaterialFactors::try_new(
        ambient,
        Vec3::new(base_color.r, base_color.g, base_color.b),
        specular,
        Vec3::new(emissive.r, emissive.g, emissive.b),
        shininess,
        base_color.a,
    )
    .map_err(|_| context.format_failure(ObjFailure::internal("invalid-material-factors")))?;
    let emission = baozi_import::authoring::EmissionFactors::try_new(
        Vec3::new(emissive.r, emissive.g, emissive.b),
        None,
    )
    .map_err(|_| context.format_failure(ObjFailure::internal("invalid-material-factors")))?;
    let factors = MaterialFactors::empty()
        .with_emission(emission)
        .with_legacy(Some(legacy));
    Ok(BuiltMaterial {
        name,
        shading_model: CanonicalShadingModel::Phong,
        factors,
        definition,
        textures: context.vec("obj-material-textures"),
    })
}

fn parsed_shininess(metadata: &ParsedMetadata<'_>) -> f32 {
    metadata
        .iter()
        .find_map(|(key, value)| match (key, value) {
            ("obj:ns", ParsedMetadataValue::F64(value)) => Some(*value as f32),
            _ => None,
        })
        .unwrap_or(0.0)
}

#[derive(Clone, Copy)]
enum BorrowedMetadataValue<'input> {
    U64(u64),
    I64(i64),
    F64(f64),
    String(&'input str),
}

impl<'input> BorrowedMetadataValue<'input> {
    const fn as_extension(self) -> ExtensionValueRef<'input> {
        match self {
            Self::U64(value) => ExtensionValueRef::U64(value),
            Self::I64(value) => ExtensionValueRef::I64(value),
            Self::F64(value) => ExtensionValueRef::F64(value),
            Self::String(value) => ExtensionValueRef::String(value),
        }
    }
}

struct PendingMetadata<'input> {
    owner: ProfileOwner,
    key: NamespacedName,
    value: BorrowedMetadataValue<'input>,
}

fn submit_complete_batch<'session>(
    context: &mut ParseContext<'session, '_>,
    parsed: &ParsedObj<'session>,
    materials: &MeteredVec<'session, BuiltMaterial<'_, 'session>>,
    segments: &mut MeteredVec<'session, BuiltSegment<'session>>,
    smoothing_mappings: &[smoothing::Mapping<'_>],
) -> ParseResult<()> {
    let segment_count = segments.len();
    let mut object_ranges = context.vec("obj-source-object-ranges");
    mtl::for_work_chunks(
        context,
        segment_count,
        "obj-object-range-work",
        |context, range| {
            for index in range {
                let object = segments.as_slice()[index].key.object;
                if let Some(last) = object_ranges
                    .as_mut_slice()
                    .last_mut()
                    .filter(|last: &&mut ObjectRange| last.object == object)
                {
                    last.count += 1;
                } else {
                    context.push(
                        &mut object_ranges,
                        ObjectRange {
                            object,
                            start: index,
                            count: 1,
                        },
                    )?;
                }
            }
            Ok(())
        },
    )?;
    let mesh_count = object_ranges.len();
    // Borrowed readers must outlive the attributes through synchronous submission.
    let mut corner_sources = context.vec("obj-complete-batch-corner-sources");
    let (roots, nodes, logical_meshes, primitives, mut attributes, mesh_instances) = {
        let mut roots = context.vec("obj-complete-batch-roots");
        let mut nodes = context.vec("obj-complete-batch-nodes");
        let mut logical_meshes = context.vec("obj-complete-batch-logical-meshes");
        let mut primitives = context.vec("obj-complete-batch-primitives");
        let mut attributes = context.vec("obj-complete-batch-attributes");
        let mut mesh_instances = context.vec("obj-complete-batch-mesh-instances");
        context.reserve(&mut roots, mesh_count)?;
        context.reserve(&mut nodes, mesh_count)?;
        context.reserve(&mut logical_meshes, mesh_count)?;
        context.reserve(&mut primitives, segment_count)?;
        context.reserve(&mut mesh_instances, mesh_count)?;
        let mut attribute_count = 0usize;
        let mut any_corner_sources = false;
        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-attribute-count-work",
            |context, range| {
                for segment in &segments.as_slice()[range] {
                    attribute_count = attribute_count
                        .checked_add(segment.attribute_stream_count)
                        .ok_or_else(|| context.allocation_failure("obj-attribute-count"))?;
                    any_corner_sources |= segment.corner_sources.texcoords.is_some()
                        || segment.corner_sources.normals.is_some();
                }
                Ok(())
            },
        )?;
        context.reserve(&mut attributes, attribute_count)?;
        // Move completed Position owners before Corner readers borrow the segments.
        // The existing final directory reserves each segment's ordered attribute range.
        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-owned-positions-work",
            |context, range| {
                for segment in &mut segments.as_mut_slice()[range] {
                    let positions = std::mem::replace(
                        &mut segment.positions,
                        context.vec("obj-segment-position-scalars"),
                    );
                    #[cfg(test)]
                    dense_tests::owned_positions(positions.as_slice());
                    attributes.try_push_reserved(context.geometry_f32(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        positions,
                    )?)?;
                    // Every provisional row is filled below before the batch is submitted.
                    for _ in 1..segment.attribute_stream_count {
                        attributes.try_push_reserved(GeometryAttributeAuthoring::f32(
                            AttributeSemantic::Position,
                            AttributeDomain::Vertex,
                            3,
                            &[],
                            Presence::Absent,
                        ))?;
                    }
                }
                Ok(())
            },
        )?;
        if any_corner_sources {
            context.reserve(&mut corner_sources, segment_count)?;
            mtl::for_work_chunks(
                context,
                segment_count,
                "obj-authoring-corner-sources-work",
                |_, range| {
                    for segment in &segments.as_slice()[range] {
                        corner_sources
                            .try_push_reserved(SegmentCornerSources::new(parsed, segment))?;
                    }
                    Ok(())
                },
            )?;
        }
        let segment_sources = corner_sources.as_slice();

        let mut attribute_start = 0;
        let mut smoothing_mappings = smoothing_mappings.iter().peekable();
        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-geometry-work",
            |context, range| {
                for index in range {
                    let segment = &segments.as_slice()[index];
                    let sources = segment_sources.get(index);
                    let attribute_offset =
                        canonical_u32(context, attribute_start, "obj-attribute-offset")?;
                    let attribute_end = attribute_start + segment.attribute_stream_count;
                    let mut pending_attributes =
                        attributes.as_mut_slice()[attribute_start + 1..attribute_end].iter_mut();
                    let mut fill_attribute =
                        |context: &mut ParseContext<'_, '_>, attribute| -> ParseResult<()> {
                            let slot = pending_attributes.next().ok_or_else(|| {
                                context.format_failure(ObjFailure::internal(
                                    "segment-attribute-stream-count-mismatch",
                                ))
                            })?;
                            *slot = attribute;
                            Ok(())
                        };
                    if let Some(source) = sources.and_then(|sources| sources.normals.as_ref()) {
                        let count = canonical_u32(
                            context,
                            source.indices.len(),
                            "obj-normal-corner-count",
                        )?;
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::f32_source(
                                AttributeSemantic::Normal,
                                AttributeDomain::Corner,
                                3,
                                count,
                                source,
                            ),
                        )?;
                    }
                    if let Some(source) = sources.and_then(|sources| sources.texcoords.as_ref()) {
                        let count = canonical_u32(
                            context,
                            source.indices.len(),
                            "obj-texcoord-corner-count",
                        )?;
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::f32_source(
                                AttributeSemantic::Texcoord(0),
                                AttributeDomain::Corner,
                                segment.key.texcoord_lanes,
                                count,
                                source,
                            ),
                        )?;
                    }
                    if let Some(colors) = segment.colors.as_ref() {
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::f32(
                                AttributeSemantic::Color(0),
                                AttributeDomain::Vertex,
                                4,
                                colors.values.as_slice().as_flattened(),
                                Presence::Absent,
                            ),
                        )?;
                    }
                    if let Some(smoothing_groups) = segment.smoothing_groups.as_ref() {
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::u32(
                                AttributeSemantic::SmoothingGroup,
                                AttributeDomain::Face,
                                1,
                                smoothing_groups.as_slice(),
                            ),
                        )?;
                    }
                    if let Some(colors) = segment.colors.as_ref() {
                        // Zero marks an effective white fallback; 3/4 mark authored RGB/RGBA.
                        let semantic = CustomAttributeSemantic::new("obj:color_components")
                            .map_err(|_| {
                                context.format_failure(ObjFailure::internal(
                                    "invalid-color-presence-semantic",
                                ))
                            })?;
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::u32(
                                AttributeSemantic::Custom(semantic),
                                AttributeDomain::Vertex,
                                1,
                                colors.components.as_slice(),
                            ),
                        )?;
                    }
                    if let Some(mapping) = smoothing_mappings.next_if(|row| row.primitive == index)
                    {
                        let semantic = CustomAttributeSemantic::new(smoothing::SEMANTIC)
                            .expect("static OBJ smoothing vertex semantic");
                        fill_attribute(
                            context,
                            GeometryAttributeAuthoring::u32(
                                AttributeSemantic::Custom(semantic),
                                AttributeDomain::Vertex,
                                3,
                                mapping.rows.as_slice().as_flattened(),
                            ),
                        )?;
                    }
                    if pending_attributes.next().is_some() {
                        return Err(context.format_failure(ObjFailure::internal(
                            "segment-attribute-stream-count-mismatch",
                        )));
                    }
                    let attribute_range = AuthoringRange::new(
                        attribute_offset,
                        canonical_u32(
                            context,
                            segment.attribute_stream_count,
                            "obj-attribute-range-count",
                        )?,
                    );
                    let topology = match segment.key.kind {
                        PrimitiveKind::Points => GeometryTopologyAuthoring::Points,
                        PrimitiveKind::Lines => GeometryTopologyAuthoring::LineList,
                        PrimitiveKind::Triangles => GeometryTopologyAuthoring::TriangleList,
                        PrimitiveKind::Polygons => GeometryTopologyAuthoring::Polygons(
                            segment.face_vertex_counts.as_slice(),
                        ),
                    };
                    primitives.try_push_reserved(GeometryPrimitiveAuthoring::new(
                        topology,
                        Presence::Present(segment.indices.as_slice()),
                        segment.material.map_or(
                            baozi_import::authoring::MaterialAssignment::Unspecified,
                            baozi_import::authoring::MaterialAssignment::Authored,
                        ),
                        attribute_range,
                    ))?;
                    attribute_start = attribute_end;
                }
                Ok(())
            },
        )?;

        mtl::for_work_chunks(
            context,
            mesh_count,
            "obj-authoring-source-objects-work",
            |context, range| {
                for index in range {
                    let source = &object_ranges.as_slice()[index];
                    let local = canonical_u32(context, index, "obj-node-local-id")?;
                    let node_id = NodeLocalId::new(local);
                    let name = parsed.objects.as_slice()[source.object]
                        .name
                        .map(|id| state_name(context, parsed, id))
                        .transpose()?
                        .and_then(bounded_entity_name);
                    roots.try_push_reserved(node_id)?;
                    let mut node = NodeAuthoringNode::new(
                        Presence::Absent,
                        AuthoredTransform::identity_trs(),
                        Presence::Absent,
                        Presence::Absent,
                    );
                    let mut mesh = GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
                        canonical_u32(context, source.start, "obj-object-primitive-start")?,
                        canonical_u32(context, source.count, "obj-object-primitive-count")?,
                    ));
                    if let Some(name) = name {
                        node = node.with_name(name);
                        mesh = mesh.with_name(name);
                    }
                    nodes.try_push_reserved(node)?;
                    logical_meshes.try_push_reserved(mesh)?;
                    mesh_instances.try_push_reserved(GeometryMeshInstanceAuthoring::new(
                        node_id,
                        LogicalMeshLocalId::new(local),
                    ))?;
                }
                Ok(())
            },
        )?;

        (
            roots,
            nodes,
            logical_meshes,
            primitives,
            attributes,
            mesh_instances,
        )
    };

    let mut texture_count = 0usize;
    mtl::for_work_chunks(
        context,
        materials.len(),
        "obj-authoring-texture-count-work",
        |_, range| {
            texture_count += materials.as_slice()[range]
                .iter()
                .map(|material| material.textures.len())
                .sum::<usize>();
            Ok(())
        },
    )?;
    let (images, samplers, textures, material_bindings, material_authoring) = {
        let mut images = context.vec("obj-complete-batch-images");
        let mut image_ids = context.ordered_map("obj-image-resource-ids");
        let mut samplers = context.vec("obj-complete-batch-samplers");
        let mut textures = context.vec("obj-complete-batch-textures");
        let mut material_bindings = context.vec("obj-complete-batch-material-bindings");
        let mut material_authoring = context.vec("obj-complete-batch-material-authoring");
        context.reserve(&mut images, texture_count)?;
        context.reserve(&mut samplers, texture_count)?;
        context.reserve(&mut textures, texture_count)?;
        context.reserve(&mut material_bindings, texture_count)?;
        context.reserve(&mut material_authoring, materials.len())?;

        let blend = TextureBlendOperation::Replace;

        mtl::for_work_chunks(
            context,
            materials.len(),
            "obj-authoring-materials-work",
            |context, range| {
                for material in &materials.as_slice()[range] {
                    let binding_offset = canonical_u32(
                        context,
                        material_bindings.len(),
                        "obj-material-binding-offset",
                    )?;
                    for texture in material.textures.as_slice() {
                        let image = if let Some(id) = image_ids.get(&texture.resource) {
                            *id
                        } else {
                            let id = ImageLocalId::new(canonical_u32(
                                context,
                                images.len(),
                                "obj-image-local-id",
                            )?);
                            context.insert(&mut image_ids, texture.resource, id)?;
                            images.try_push_reserved(ImageAuthoring::session_resource(
                                texture.resource,
                                Presence::Absent,
                            ))?;
                            id
                        };
                        let parsed = texture.parsed;
                        let sampler_index =
                            canonical_u32(context, samplers.len(), "obj-sampler-local-id")?;
                        let texture_index =
                            canonical_u32(context, textures.len(), "obj-texture-local-id")?;
                        samplers.try_push_reserved(SamplerAuthoring::new(parsed.sampler))?;
                        textures.try_push_reserved(TextureAuthoring::new(
                            image,
                            SamplerLocalId::new(sampler_index),
                        ))?;
                        material_bindings.try_push_reserved(
                            MaterialBindingAuthoring::try_from_parts(
                                TextureLocalId::new(texture_index),
                                parsed.kind.role(),
                                0,
                                parsed.kind.channels(),
                                parsed.kind.interpretation(),
                                parsed.transform,
                                parsed.strength,
                                blend,
                                Some(&parsed.source_key),
                            )
                            .map_err(|_| {
                                context
                                    .format_failure(ObjFailure::internal("invalid-texture-binding"))
                            })?,
                        )?;
                    }
                    let binding_count = canonical_u32(
                        context,
                        material.textures.len(),
                        "obj-material-binding-count",
                    )?;
                    let alpha_mode = if material
                        .factors
                        .legacy()
                        .is_some_and(|legacy| legacy.opacity() < 1.0)
                        || material
                            .textures
                            .as_slice()
                            .iter()
                            .any(|texture| texture.parsed.kind == mtl::MapKind::Opacity)
                    {
                        AlphaMode::Blend
                    } else {
                        AlphaMode::Opaque
                    };
                    let authored = MaterialAuthoring::try_from_parts(
                        AuthoringRange::new(binding_offset, binding_count),
                        material.shading_model,
                        alpha_mode,
                        false,
                        material.factors,
                    )
                    .map_err(|_| {
                        context.format_failure(ObjFailure::internal("invalid-material-authoring"))
                    })?
                    .with_name(material.name);
                    material_authoring.try_push_reserved(authored)?;
                }
                Ok(())
            },
        )?;

        (
            images,
            samplers,
            textures,
            material_bindings,
            material_authoring,
        )
    };

    let pending_metadata = {
        let mut pending_metadata = context.vec("obj-complete-batch-pending-metadata");
        mtl::for_work_chunks(
            context,
            materials.len(),
            "obj-authoring-material-metadata-work",
            |context, range| {
                for index in range {
                    let material = &materials.as_slice()[index];
                    if let Some(definition) = material.definition {
                        append_material_metadata(
                            context,
                            &mut pending_metadata,
                            index,
                            &definition.metadata,
                        )?;
                        let owner = ProfileOwner::Material(canonical_u32(
                            context,
                            index,
                            "obj-map-metadata-owner",
                        )?);
                        for texture in definition.textures.as_slice() {
                            push_metadata(
                                context,
                                &mut pending_metadata,
                                owner,
                                texture.metadata_key(),
                                BorrowedMetadataValue::String(texture.source_text.as_str()),
                            )?;
                        }
                    }
                }
                Ok(())
            },
        )?;
        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-segment-metadata-work",
            |context, range| {
                for index in range {
                    let segment = &segments.as_slice()[index];
                    append_segment_metadata(
                        context,
                        &mut pending_metadata,
                        parsed,
                        index,
                        segment,
                    )?;
                }
                Ok(())
            },
        )?;
        mtl::for_work_chunks(
            context,
            mesh_count,
            "obj-authoring-object-metadata-work",
            |context, range| {
                for index in range {
                    let source = object_ranges.as_slice()[index].object;
                    let owner = ProfileOwner::LogicalMesh(canonical_u32(
                        context,
                        index,
                        "obj-object-metadata-owner",
                    )?);
                    push_metadata(
                        context,
                        &mut pending_metadata,
                        owner,
                        "obj:ordinal",
                        BorrowedMetadataValue::U64(source as u64),
                    )?;
                    if let Some(name) = parsed.objects.as_slice()[source].name {
                        let name = state_name(context, parsed, name)?;
                        push_metadata(
                            context,
                            &mut pending_metadata,
                            owner,
                            "obj:object",
                            BorrowedMetadataValue::String(name),
                        )?;
                    }
                }
                Ok(())
            },
        )?;
        mtl::interruptible_sort_by(context, &mut pending_metadata, |context, left, right| {
            match mtl::compare(context, || left.owner.cmp(&right.owner))? {
                std::cmp::Ordering::Equal => {
                    mtl::compare_str(context, left.key.as_str(), right.key.as_str())
                }
                ordering => Ok(ordering),
            }
        })?;
        pending_metadata
    };
    let metadata_entries = {
        let mut metadata_entries = context.vec("obj-complete-batch-metadata-authoring");
        context.reserve(&mut metadata_entries, pending_metadata.len())?;
        mtl::for_work_chunks(
            context,
            pending_metadata.len(),
            "obj-authoring-metadata-work",
            |_, range| {
                for metadata in &pending_metadata.as_slice()[range] {
                    metadata_entries.try_push_reserved(MetadataAuthoringEntry::new(
                        metadata.owner,
                        &metadata.key,
                        metadata.value.as_extension(),
                    ))?;
                }
                Ok(())
            },
        )?;

        metadata_entries
    };

    let format = FormatId::new(FORMAT_ID)
        .map_err(|_| context.allocation_failure("obj-profile-format-id"))?;
    let (source_locators, source_origins) = {
        let source_count = 1usize
            .checked_add(mesh_count)
            .and_then(|count| count.checked_add(materials.len()))
            .and_then(|count| count.checked_add(texture_count))
            .ok_or_else(|| context.allocation_failure("obj-source-identity-count"))?;
        let mut source_locators = context.vec("obj-complete-batch-source-locators");
        let mut source_origins = context.vec("obj-complete-batch-source-origins");
        context.reserve(&mut source_locators, source_count)?;
        source_locators.try_push_reserved((
            ResourceIdentityLocalId::new(0),
            SourceObjectLocator::indexed(SourceObjectKind::Document, 0),
        ))?;
        mtl::for_work_chunks(
            context,
            mesh_count,
            "obj-authoring-object-locators-work",
            |context, range| {
                for index in range {
                    let object = &object_ranges.as_slice()[index];
                    let source = SourceIdentityLocalId::new(canonical_u32(
                        context,
                        source_locators.len(),
                        "obj-object-source-id",
                    )?);
                    source_locators.try_push_reserved((
                        ResourceIdentityLocalId::new(0),
                        SourceObjectLocator::indexed(SourceObjectKind::Mesh, object.object as u64),
                    ))?;
                    let local = canonical_u32(context, index, "obj-profile-object-owner")?;
                    context.push(
                        &mut source_origins,
                        SourceOriginAuthoring::new(ProfileOwner::LogicalMesh(local), source),
                    )?;
                    mtl::for_work_chunks(
                        context,
                        object.count,
                        "obj-primitive-source-origins-work",
                        |context, range| {
                            for relative in range {
                                let local = canonical_u32(
                                    context,
                                    object.start + relative,
                                    "obj-profile-primitive-owner",
                                )?;
                                context.push(
                                    &mut source_origins,
                                    SourceOriginAuthoring::new(
                                        ProfileOwner::Primitive(local),
                                        source,
                                    ),
                                )?;
                            }
                            Ok(())
                        },
                    )?;
                }
                Ok(())
            },
        )?;

        let mut texture_index = 0;
        mtl::for_work_chunks(
            context,
            materials.len(),
            "obj-material-source-locators-work",
            |context, range| {
                for index in range {
                    let material = &materials.as_slice()[index];
                    if let Some(definition) = material.definition {
                        let source = mtl_source_identity(
                            context,
                            &mut source_locators,
                            definition.source,
                            SourceObjectKind::Material,
                        )?;
                        let local = canonical_u32(context, index, "obj-profile-material-owner")?;
                        context.push(
                            &mut source_origins,
                            SourceOriginAuthoring::new(ProfileOwner::Material(local), source),
                        )?;
                    }
                    for texture in material.textures.as_slice() {
                        let source = mtl_source_identity(
                            context,
                            &mut source_locators,
                            texture.parsed.source,
                            SourceObjectKind::Statement,
                        )?;
                        let local =
                            canonical_u32(context, texture_index, "obj-profile-appearance-owner")?;
                        for owner in [
                            ProfileOwner::Sampler(local),
                            ProfileOwner::Texture(local),
                            ProfileOwner::TextureBinding(local),
                        ] {
                            context.push(
                                &mut source_origins,
                                SourceOriginAuthoring::new(owner, source),
                            )?;
                        }
                        texture_index += 1;
                    }
                }
                Ok(())
            },
        )?;
        (source_locators, source_origins)
    };

    let source_identities = {
        let mut source_identities = context.vec("obj-complete-batch-source-identities");
        context.reserve(&mut source_identities, source_locators.len())?;
        mtl::for_work_chunks(
            context,
            source_locators.len(),
            "obj-authoring-source-identities-work",
            |_, range| {
                for (resource, locator) in &source_locators.as_slice()[range] {
                    source_identities.try_push_reserved(SourceIdentityAuthoring::new(
                        *resource, &format, locator,
                    ))?;
                }
                Ok(())
            },
        )?;

        source_identities
    };

    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(roots.as_slice()), nodes.as_slice());
    let appearance = AppearanceAuthoringBatch::new(
        images.as_slice(),
        samplers.as_slice(),
        textures.as_slice(),
        material_bindings.as_slice(),
        material_authoring.as_slice(),
    );
    let geometry = GeometryAuthoringBatch::new(
        logical_meshes.as_slice(),
        primitives.as_slice(),
        attributes.as_mut_slice(),
        mesh_instances.as_slice(),
    );
    let deformation = DeformationAuthoringBatch::empty();
    let animations = AnimationAuthoringBatch::empty();
    let profile = ProfileAuthoringBatch::new(
        &[],
        source_identities.as_slice(),
        MetadataAuthoringBatch::new(metadata_entries.as_slice()),
    )
    .with_source_origins(source_origins.as_slice());
    let input = SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
        profile,
    );
    context.submit_complete(input)
}

fn append_material_metadata<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, PendingMetadata<'input>>,
    material: usize,
    metadata: &'input ParsedMetadata<'session>,
) -> ParseResult<()> {
    let owner = ProfileOwner::Material(canonical_u32(
        context,
        material,
        "obj-metadata-material-owner",
    )?);
    for (key, value) in metadata.iter() {
        let value = match value {
            ParsedMetadataValue::I64(value) => BorrowedMetadataValue::I64(*value),
            ParsedMetadataValue::F64(value) => BorrowedMetadataValue::F64(*value),
            ParsedMetadataValue::String(value) => BorrowedMetadataValue::String(value.as_str()),
        };
        push_metadata(context, output, owner, key, value)?;
    }
    Ok(())
}

fn append_segment_metadata<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, PendingMetadata<'input>>,
    parsed: &'input ParsedObj<'session>,
    primitive: usize,
    segment: &'input BuiltSegment<'session>,
) -> ParseResult<()> {
    let owner = ProfileOwner::Primitive(canonical_u32(
        context,
        primitive,
        "obj-metadata-primitive-owner",
    )?);
    if let Some(material) = segment.key.material {
        let name = parsed.material_name(material).ok_or_else(|| {
            context.format_failure(ObjFailure::internal("material-name-id-out-of-range"))
        })?;
        push_metadata(
            context,
            output,
            owner,
            "obj:material",
            BorrowedMetadataValue::String(name),
        )?;
    }
    for (index, run) in segment.groups.as_slice().iter().enumerate() {
        context.poll()?;
        let names = run
            .name
            .map(|name| state_name(context, parsed, name))
            .transpose()?
            .unwrap_or("");
        let mut key = context.string("obj-group-metadata-key");
        for (field, value) in [
            ("names", BorrowedMetadataValue::String(names)),
            (
                "start",
                BorrowedMetadataValue::U64(run.first_element as u64),
            ),
            (
                "count",
                BorrowedMetadataValue::U64(run.element_count as u64),
            ),
        ] {
            key.truncate(0);
            context.write_fmt(&mut key, format_args!("obj:group{index}_{field}"))?;
            push_metadata(context, output, owner, key.as_str(), value)?;
        }
    }
    Ok(())
}

fn push_metadata<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, PendingMetadata<'input>>,
    owner: ProfileOwner,
    key: &str,
    value: BorrowedMetadataValue<'input>,
) -> ParseResult<()> {
    let key = NamespacedName::new(key)
        .map_err(|_| context.format_failure(ObjFailure::internal("invalid-metadata-key")))?;
    context.push(output, PendingMetadata { owner, key, value })
}

fn mtl_source_identity<'session>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, (ResourceIdentityLocalId, SourceObjectLocator)>,
    source: MaterialSource,
    kind: SourceObjectKind,
) -> ParseResult<SourceIdentityLocalId> {
    let id = SourceIdentityLocalId::new(canonical_u32(context, output.len(), "obj-mtl-source-id")?);
    output.try_push_reserved((
        source.resource,
        SourceObjectLocator::indexed(kind, u64::from(source.line)),
    ))?;
    Ok(id)
}

fn canonical_u32(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u32> {
    u32::try_from(value).map_err(|_| context.allocation_failure(resource))
}
