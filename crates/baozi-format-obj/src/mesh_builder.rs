use crate::mtl::{
    self, MaterialLibrary, ParsedMaterial, ParsedMetadata, ParsedMetadataValue, ParsedTexture,
};
use crate::obj::{ParsedObj, PrimitiveKind, PrimitiveRecord, StateNameId, VertexReference};
use crate::parser::usize_amount;
use crate::{FORMAT_ID, ObjFailure, diffuse_texture_role};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, Color, ColorInterpretation,
    CustomAttributeSemantic, DeformationAuthoringBatch, ExtensionValueRef, FormatId,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    ImageAuthoring, ImageLocalId, LegacyMaterialFactors, LineageAuthoringBatch, LogicalMeshLocalId,
    LogicalMorphAuthoring, MAX_ENTITY_NAME_BYTES, MaterialAuthoring, MaterialBindingAuthoring,
    MaterialFactors, MaterialLocalId, MeshInstanceDeformationAuthoring, MetadataAuthoringBatch,
    MetadataAuthoringEntry, NamespacedName, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    ObservedResourceAuthoring, OwnerProvenanceAuthoring, Presence, PrimitiveDeformationAuthoring,
    ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId, ProvenanceNodeAuthoring,
    ResourceIdentity, ResourceIdentityLocalId, ResourceSnapshotAuthoring, SamplerAuthoring,
    SamplerLocalId, SamplerState, SceneAuthoringBatch, SceneSpace, SessionOpaqueReason,
    ShadingModel as CanonicalShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SpatialAuthoringBatch, TextureAuthoring,
    TextureBlendOperation, TextureChannelSwizzle, TextureLocalId, TextureRole, TextureSourceKey,
    TextureStrength, TextureTransform, Vec3,
};
use baozi_import::{
    DependencySnapshot, DiagnosticCode, ImportWorkClass, MeteredVec, ParseContext, ParseResult,
    SourceScopeEntityKind,
};

mod dense;

#[cfg(test)]
mod dense_tests;

const FALLBACK_RESOURCE_IDENTITY: &str = "session/obj-primary";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SegmentKey {
    object: usize,
    kind: PrimitiveKind,
    material: Option<StateNameId>,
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

    fn retained_amount(self, context: &ParseContext<'_, '_>) -> ParseResult<u64> {
        usize_amount(
            context,
            self.retained_count(),
            "obj-canonical-attribute-stream-count",
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CornerChannel {
    Texcoord,
    Normal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct IndexedCornerChannel {
    channel: CornerChannel,
    source_index: usize,
    occurrence: usize,
}

struct BuiltCornerProjection<'session, T> {
    source_values: MeteredVec<'session, T>,
    source_indices: MeteredVec<'session, u32>,
}

impl<'session, T> BuiltCornerProjection<'session, T> {
    fn new(
        context: &mut ParseContext<'session, '_>,
        corner_count: usize,
        source_value_count: usize,
        values_resource: &'static str,
        indices_resource: &'static str,
        indices_work_resource: &'static str,
    ) -> ParseResult<Self> {
        let mut source_values = context.vec(values_resource);
        let mut source_indices = context.vec(indices_resource);
        context.reserve(&mut source_values, source_value_count)?;
        context.reserve(&mut source_indices, corner_count)?;
        mtl::for_work_chunks(
            context,
            corner_count,
            indices_work_resource,
            |context, range| context.resize(&mut source_indices, range.end, 0),
        )?;
        Ok(Self {
            source_values,
            source_indices,
        })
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
            context.push(groups, smoothing.unwrap_or(0))?;
        } else if let Some(value) = smoothing {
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
        let stream_count = checked_attribute_stream_count(
            context,
            self.attribute_stream_count,
            channels.retained_count(),
        )?;
        let cells = self
            .corner_references
            .len()
            .checked_mul(channels.retained_count())
            .ok_or_else(|| context.allocation_failure("obj-canonical-attribute-cells"))?;
        context.charge_batch([
            (
                ImportWorkClass::AttributeStreams,
                channels.retained_amount(context)?,
            ),
            (
                ImportWorkClass::AttributeCells,
                usize_amount(context, cells, "obj-canonical-attribute-cells")?,
            ),
        ])?;
        let mut streams =
            self.materialize_admitted_geometry(context, parsed, channels, stream_count)?;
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
    ) -> ParseResult<BuiltGeometryStreams<'session>> {
        let corner_count = self.corner_references.len();
        if dense::eligible(
            corner_count,
            [
                parsed.positions.len(),
                parsed.texcoords.len(),
                parsed.normals.len(),
            ],
            channels,
        ) {
            return dense::materialize(
                context,
                parsed,
                self.corner_references.as_slice(),
                channels,
                total_attribute_stream_count,
            );
        }
        // Source-sparse segments retain the occurrence-based general algorithm.
        #[cfg(test)]
        dense_tests::general_segment();
        let mut texcoord_lanes = 2_u8;
        let mut normals = if channels.normals {
            Some(BuiltCornerProjection::new(
                context,
                corner_count,
                corner_count,
                "obj-segment-normal-source-values",
                "obj-segment-normal-source-indices",
                "obj-normal-source-index-init-work",
            )?)
        } else {
            None
        };
        let retained_channel_count = channels.retained_count();
        let mut sorted_positions = context.vec("obj-sorted-position-references");
        context.reserve(&mut sorted_positions, corner_count)?;
        let channel_reference_count = corner_count
            .checked_mul(retained_channel_count)
            .ok_or_else(|| context.allocation_failure("obj-corner-channel-reference-count"))?;
        let mut sorted_channels = context.vec("obj-sorted-corner-channel-references");
        context.reserve(&mut sorted_channels, channel_reference_count)?;
        mtl::for_work_chunks(
            context,
            corner_count,
            "obj-corner-reference-copy-work",
            |work, range| {
                for occurrence in range {
                    let corner = self.corner_references.as_slice()[occurrence];
                    sorted_positions.try_push_reserved(IndexedPosition {
                        source_index: corner.position,
                        occurrence,
                    })?;
                    if channels.texcoords {
                        let source_index = corner.texcoord.ok_or_else(|| {
                            work.format_failure(ObjFailure::internal(
                                "complete-texcoord-channel-has-missing-index",
                            ))
                        })?;
                        let source_value = parsed
                            .texcoords
                            .as_slice()
                            .get(source_index)
                            .ok_or_else(|| {
                                work.format_failure(ObjFailure::internal(
                                    "obj-texcoord-source-index-out-of-range",
                                ))
                            })?;
                        texcoord_lanes = texcoord_lanes.max(source_value.lanes);
                        sorted_channels.try_push_reserved(IndexedCornerChannel {
                            channel: CornerChannel::Texcoord,
                            source_index,
                            occurrence,
                        })?;
                    }
                    if channels.normals {
                        let source_index = corner.normal.ok_or_else(|| {
                            work.format_failure(ObjFailure::internal(
                                "complete-normal-channel-has-missing-index",
                            ))
                        })?;
                        sorted_channels.try_push_reserved(IndexedCornerChannel {
                            channel: CornerChannel::Normal,
                            source_index,
                            occurrence,
                        })?;
                    }
                }
                Ok(())
            },
        )?;
        let mut texcoords = if channels.texcoords {
            let scalar_count = corner_count
                .checked_mul(usize::from(texcoord_lanes))
                .ok_or_else(|| context.allocation_failure("obj-texcoord-source-scalar-count"))?;
            Some(BuiltCornerProjection::new(
                context,
                corner_count,
                scalar_count,
                "obj-segment-texcoord-source-values",
                "obj-segment-texcoord-source-indices",
                "obj-texcoord-source-index-init-work",
            )?)
        } else {
            None
        };
        mtl::interruptible_sort_by(context, &mut sorted_positions, |work, left, right| {
            mtl::compare(work, || {
                (left.source_index, left.occurrence).cmp(&(right.source_index, right.occurrence))
            })
        })?;
        mtl::interruptible_sort_by(context, &mut sorted_channels, |work, left, right| {
            mtl::compare(work, || left.cmp(right))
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

        let mut previous_channel = None;
        let mut previous_source_index = None;
        let mut local_index = 0_u32;
        mtl::for_work_chunks(
            context,
            sorted_channels.len(),
            "obj-corner-source-projection-work",
            |work, range| {
                for cursor in range {
                    let reference = sorted_channels.as_slice()[cursor];
                    let is_new_source = previous_channel != Some(reference.channel)
                        || previous_source_index != Some(reference.source_index);
                    match reference.channel {
                        CornerChannel::Texcoord => {
                            let projection = texcoords.as_mut().ok_or_else(|| {
                                work.format_failure(ObjFailure::internal(
                                    "texcoord-channel-projection-not-retained",
                                ))
                            })?;
                            if is_new_source {
                                let source_value = parsed
                                    .texcoords
                                    .as_slice()
                                    .get(reference.source_index)
                                    .copied()
                                    .ok_or_else(|| {
                                        work.format_failure(ObjFailure::internal(
                                            "obj-texcoord-source-index-out-of-range",
                                        ))
                                    })?;
                                local_index = u32::try_from(
                                    projection.source_values.len() / usize::from(texcoord_lanes),
                                )
                                .map_err(|_| {
                                    work.allocation_failure("obj-texcoord-source-index-space")
                                })?;
                                projection.source_values.try_extend_from_slice_reserved(
                                    &source_value.values[..usize::from(texcoord_lanes)],
                                )?;
                            }
                            let destination = projection
                                .source_indices
                                .as_mut_slice()
                                .get_mut(reference.occurrence)
                                .ok_or_else(|| {
                                    work.format_failure(ObjFailure::internal(
                                        "obj-texcoord-corner-index-out-of-range",
                                    ))
                                })?;
                            *destination = local_index;
                        }
                        CornerChannel::Normal => {
                            let projection = normals.as_mut().ok_or_else(|| {
                                work.format_failure(ObjFailure::internal(
                                    "normal-channel-projection-not-retained",
                                ))
                            })?;
                            if is_new_source {
                                let source_value = parsed
                                    .normals
                                    .as_slice()
                                    .get(reference.source_index)
                                    .copied()
                                    .ok_or_else(|| {
                                        work.format_failure(ObjFailure::internal(
                                            "obj-normal-source-index-out-of-range",
                                        ))
                                    })?;
                                local_index = u32::try_from(projection.source_values.len())
                                    .map_err(|_| {
                                        work.allocation_failure("obj-normal-source-index-space")
                                    })?;
                                projection.source_values.try_push_reserved(source_value)?;
                            }
                            let destination = projection
                                .source_indices
                                .as_mut_slice()
                                .get_mut(reference.occurrence)
                                .ok_or_else(|| {
                                    work.format_failure(ObjFailure::internal(
                                        "obj-normal-corner-index-out-of-range",
                                    ))
                                })?;
                            *destination = local_index;
                        }
                    }
                    previous_channel = Some(reference.channel);
                    previous_source_index = Some(reference.source_index);
                }
                Ok(())
            },
        )?;
        drop(sorted_channels);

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

        drop(first_position_occurrences);
        drop(sorted_positions);
        Ok(BuiltGeometryStreams {
            positions,
            texcoords,
            texcoord_lanes,
            normals,
            indices,
            attribute_stream_count: total_attribute_stream_count,
            colors: None,
        })
    }

    fn finish(
        self,
        context: &mut ParseContext<'session, '_>,
        parsed: &ParsedObj<'_>,
        material: Option<MaterialLocalId>,
    ) -> ParseResult<BuiltSegment<'session>> {
        let streams = self.materialize_geometry(context, parsed)?;
        let SegmentBuilder {
            key,
            corner_references,
            face_vertex_counts,
            smoothing_groups,
            attribute_stream_count: _,
            groups,
            element_count: _,
            has_colors: _,
        } = self;
        drop(corner_references);
        let BuiltGeometryStreams {
            positions,
            texcoords,
            texcoord_lanes,
            normals,
            indices,
            attribute_stream_count,
            colors,
        } = streams;
        Ok(BuiltSegment {
            key,
            positions,
            texcoords,
            texcoord_lanes,
            normals,
            indices,
            face_vertex_counts,
            smoothing_groups,
            attribute_stream_count,
            material,
            groups,
            colors,
        })
    }
}

struct BuiltGeometryStreams<'session> {
    positions: MeteredVec<'session, f32>,
    texcoords: Option<BuiltCornerProjection<'session, f32>>,
    texcoord_lanes: u8,
    normals: Option<BuiltCornerProjection<'session, [f32; 3]>>,
    indices: MeteredVec<'session, u32>,
    attribute_stream_count: usize,
    colors: Option<BuiltColors<'session>>,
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
    texcoords: Option<BuiltCornerProjection<'session, f32>>,
    texcoord_lanes: u8,
    normals: Option<BuiltCornerProjection<'session, [f32; 3]>>,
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
    let mut current: Option<SegmentBuilder<'session>> = None;
    for faces in parsed.primitives.as_slice().chunks(64) {
        context.poll()?;
        for face in faces {
            let key = SegmentKey::from_record(face);
            if current.as_ref().is_some_and(|segment| segment.key != key)
                && let Some(segment) = current.take()
            {
                flush_segment(
                    context,
                    &mut segments,
                    &projection.bindings,
                    &parsed,
                    segment,
                )?;
            }
            if current.is_none() {
                if segments
                    .as_slice()
                    .last()
                    .is_none_or(|segment: &BuiltSegment<'_>| segment.key.object != key.object)
                {
                    context.charge(ImportWorkClass::Meshes, 1)?;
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
        flush_segment(
            context,
            &mut segments,
            &projection.bindings,
            &parsed,
            segment,
        )?;
    }
    submit_complete_batch(context, &parsed, &projection.materials, &segments)
}

fn flush_segment<'session>(
    context: &mut ParseContext<'session, '_>,
    segments: &mut MeteredVec<'session, BuiltSegment<'session>>,
    material_bindings: &MaterialBindings<'session, '_>,
    parsed: &ParsedObj<'_>,
    segment: SegmentBuilder<'session>,
) -> ParseResult<()> {
    record_partial_attribute_losses(
        context,
        segments.len(),
        segment.key.texcoord.is_partial(),
        segment.key.normal.is_partial(),
    )?;
    let material = if let Some(id) = segment.key.material {
        let name = state_name(context, parsed, id)?;
        Some(material_bindings.find(context, name)?.ok_or_else(|| {
            context.format_failure(ObjFailure::internal(
                "segment-material-missing-from-prepared-bindings",
            ))
        })?)
    } else {
        None
    };
    context.charge(ImportWorkClass::Primitives, 1)?;
    let built = segment.finish(context, parsed, material)?;
    context.push(segments, built)
}

#[derive(Clone, Copy)]
struct MaterialBinding<'parsed> {
    name: &'parsed str,
    first_use: usize,
    id: Option<MaterialLocalId>,
}

struct MaterialBindings<'session, 'parsed> {
    values: MeteredVec<'session, MaterialBinding<'parsed>>,
}

impl MaterialBindings<'_, '_> {
    fn find(
        &self,
        context: &mut ParseContext<'_, '_>,
        name: &str,
    ) -> ParseResult<Option<MaterialLocalId>> {
        let index = mtl::interruptible_binary_search_by(
            context,
            self.values.as_slice(),
            |work, binding| mtl::compare_str(work, binding.name, name),
        )?;
        Ok(index.and_then(|index| self.values.as_slice()[index].id))
    }
}

struct BuiltMaterial<'input, 'session> {
    name: &'input str,
    shading_model: CanonicalShadingModel,
    alpha_mode: AlphaMode,
    factors: MaterialFactors,
    metadata: Option<&'input ParsedMetadata<'session>>,
    diffuse_texture: Option<BuiltTexture<'session>>,
}

struct BuiltTexture<'session> {
    identity: ResourceIdentity,
    snapshot: DependencySnapshot<'session>,
    transform: TextureTransform,
    sampler: SamplerState,
}

struct MaterialProjection<'session, 'input> {
    bindings: MaterialBindings<'session, 'input>,
    materials: MeteredVec<'session, BuiltMaterial<'input, 'session>>,
}

fn prepare_material_bindings<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    library: &'input MaterialLibrary<'session>,
    parsed: &'input ParsedObj<'session>,
) -> ParseResult<MaterialProjection<'session, 'input>> {
    let faces = parsed.primitives.as_slice();
    let mut values = context.vec("obj-material-bindings");
    mtl::for_work_chunks(
        context,
        faces.len(),
        "obj-material-binding-scan-work",
        |work, range| {
            for first_use in range {
                if let Some(id) = faces[first_use].material {
                    let name = parsed.state_name(id).ok_or_else(|| {
                        work.format_failure(ObjFailure::internal(
                            "segment-state-name-id-out-of-range",
                        ))
                    })?;
                    work.push(
                        &mut values,
                        MaterialBinding {
                            name,
                            first_use,
                            id: None,
                        },
                    )?;
                }
            }
            Ok(())
        },
    )?;

    mtl::interruptible_sort_by(
        context,
        &mut values,
        |work, left, right| match mtl::compare_str(work, left.name, right.name)? {
            std::cmp::Ordering::Equal => {
                mtl::compare(work, || left.first_use.cmp(&right.first_use))
            }
            ordering => Ok(ordering),
        },
    )?;
    mtl::interruptible_dedup_by(context, &mut values, |work, previous, current| {
        Ok(mtl::compare_str(work, previous.name, current.name)? == std::cmp::Ordering::Equal)
    })?;
    mtl::interruptible_sort_by(context, &mut values, |work, left, right| {
        mtl::compare(work, || left.first_use.cmp(&right.first_use))
    })?;
    let mut materials = context.vec("obj-complete-batch-materials");
    context.reserve(&mut materials, values.len())?;
    mtl::for_work_chunks(
        context,
        values.len(),
        "obj-material-binding-build-work",
        |context, range| {
            for index in range {
                let name = values.as_slice()[index].name;
                let material = build_material(context, library, name)?;
                let id = canonical_u32(context, materials.len(), "obj-material-local-id")?;
                materials.try_push_reserved(material)?;
                values.as_mut_slice()[index].id = Some(MaterialLocalId::new(id));
            }
            Ok(())
        },
    )?;
    mtl::interruptible_sort_by(context, &mut values, |work, left, right| {
        mtl::compare_str(work, left.name, right.name)
    })?;
    Ok(MaterialProjection {
        bindings: MaterialBindings { values },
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
            CanonicalShadingModel::Phong,
            Vec3::ZERO,
            Color::WHITE,
            Vec3::ZERO,
            Color::linear_rgba(0.0, 0.0, 0.0, 1.0),
            0.0,
            None,
            None,
        )
    }
}

fn material_from_parsed<'input, 'session>(
    context: &mut ParseContext<'session, '_>,
    library: &'input MaterialLibrary<'session>,
    parsed: &'input ParsedMaterial<'session>,
) -> ParseResult<BuiltMaterial<'input, 'session>> {
    let diffuse_texture = parsed
        .diffuse_texture
        .as_ref()
        .map(|texture| load_diffuse_texture(context, library, texture))
        .transpose()?
        .flatten();

    material_from_factors(
        context,
        parsed.name.as_str(),
        CanonicalShadingModel::Phong,
        parsed.ambient,
        parsed.base_color,
        parsed.specular,
        parsed.emissive,
        parsed_shininess(&parsed.metadata),
        Some(&parsed.metadata),
        diffuse_texture,
    )
}

fn load_diffuse_texture<'session>(
    context: &mut ParseContext<'session, '_>,
    library: &MaterialLibrary<'session>,
    texture: &ParsedTexture<'_>,
) -> ParseResult<Option<BuiltTexture<'session>>> {
    let origin = library
        .origin(texture.origin)
        .ok_or_else(|| context.format_failure(ObjFailure::internal("texture-origin-missing")))?;
    let outcome =
        context.dependency(origin, &diffuse_texture_role(), texture.reference.as_str())?;
    let snapshot = match outcome.into_result() {
        Ok(snapshot) => snapshot,
        Err(evidence) => {
            mtl::push_warning(
                context,
                None,
                "obj.mtl_texture_unavailable",
                format_args!(
                    "optional diffuse texture '{}' is unavailable; owner={:?}, cache={:?}",
                    evidence.normalized_path(),
                    evidence.owner(),
                    evidence.cache_disposition()
                ),
            )?;
            return Ok(None);
        }
    };
    let identity = ResourceIdentity::new(snapshot.identity().path().as_str())
        .map_err(|_| context.format_failure(ObjFailure::internal("texture-identity-invalid")))?;
    Ok(Some(BuiltTexture {
        identity,
        snapshot,
        transform: texture.transform,
        sampler: texture.sampler,
    }))
}

#[allow(clippy::too_many_arguments)]
fn material_from_factors<'input, 'session>(
    context: &mut ParseContext<'_, '_>,
    name: &'input str,
    shading_model: CanonicalShadingModel,
    ambient: Vec3,
    base_color: Color,
    specular: Vec3,
    emissive: Color,
    shininess: f32,
    metadata: Option<&'input ParsedMetadata<'session>>,
    diffuse_texture: Option<BuiltTexture<'session>>,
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
    let alpha_mode = if legacy.opacity() < 1.0 {
        AlphaMode::Blend
    } else {
        AlphaMode::Opaque
    };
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
        shading_model,
        alpha_mode,
        factors,
        metadata,
        diffuse_texture,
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
    segments: &MeteredVec<'session, BuiltSegment<'session>>,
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
    let (
        roots,
        nodes,
        logical_meshes,
        primitives,
        attributes,
        mesh_instances,
        logical_morphs,
        primitive_deformations,
        mesh_instance_deformations,
    ) = {
        let mut roots = context.vec("obj-complete-batch-roots");
        let mut nodes = context.vec("obj-complete-batch-nodes");
        let mut logical_meshes = context.vec("obj-complete-batch-logical-meshes");
        let mut primitives = context.vec("obj-complete-batch-primitives");
        let mut attributes = context.vec("obj-complete-batch-attributes");
        let mut mesh_instances = context.vec("obj-complete-batch-mesh-instances");
        let mut logical_morphs = context.vec("obj-complete-batch-logical-morphs");
        let mut primitive_deformations = context.vec("obj-complete-batch-primitive-deformations");
        let mut mesh_instance_deformations =
            context.vec("obj-complete-batch-instance-deformations");

        context.reserve(&mut roots, mesh_count)?;
        context.reserve(&mut nodes, mesh_count)?;
        context.reserve(&mut logical_meshes, mesh_count)?;
        context.reserve(&mut primitives, segment_count)?;
        context.reserve(&mut mesh_instances, mesh_count)?;
        context.reserve(&mut logical_morphs, mesh_count)?;
        context.reserve(&mut primitive_deformations, segment_count)?;
        context.reserve(&mut mesh_instance_deformations, mesh_count)?;
        let mut attribute_count = 0usize;
        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-attribute-count-work",
            |context, range| {
                for segment in &segments.as_slice()[range] {
                    attribute_count = attribute_count
                        .checked_add(segment.attribute_stream_count)
                        .ok_or_else(|| context.allocation_failure("obj-attribute-count"))?;
                }
                Ok(())
            },
        )?;
        context.reserve(&mut attributes, attribute_count)?;

        mtl::for_work_chunks(
            context,
            segment_count,
            "obj-authoring-geometry-work",
            |context, range| {
                for index in range {
                    let segment = &segments.as_slice()[index];
                    let attribute_start = attributes.len();
                    let attribute_offset =
                        canonical_u32(context, attribute_start, "obj-attribute-offset")?;
                    attributes.try_push_reserved(GeometryAttributeAuthoring::f32(
                        AttributeSemantic::Position,
                        AttributeDomain::Vertex,
                        3,
                        segment.positions.as_slice(),
                        Presence::Absent,
                    ))?;
                    if let Some(projection) = segment.normals.as_ref() {
                        attributes.try_push_reserved(GeometryAttributeAuthoring::f32(
                            AttributeSemantic::Normal,
                            AttributeDomain::Corner,
                            3,
                            projection.source_values.as_slice().as_flattened(),
                            Presence::Present(projection.source_indices.as_slice()),
                        ))?;
                    }
                    if let Some(projection) = segment.texcoords.as_ref() {
                        attributes.try_push_reserved(GeometryAttributeAuthoring::f32(
                            AttributeSemantic::Texcoord(0),
                            AttributeDomain::Corner,
                            segment.texcoord_lanes,
                            projection.source_values.as_slice(),
                            Presence::Present(projection.source_indices.as_slice()),
                        ))?;
                    }
                    if let Some(colors) = segment.colors.as_ref() {
                        attributes.try_push_reserved(GeometryAttributeAuthoring::f32(
                            AttributeSemantic::Color(0),
                            AttributeDomain::Vertex,
                            4,
                            colors.values.as_slice().as_flattened(),
                            Presence::Absent,
                        ))?;
                        // Zero marks an effective white fallback; 3/4 mark authored RGB/RGBA.
                        let semantic = CustomAttributeSemantic::new("obj:color_components")
                            .map_err(|_| {
                                context.format_failure(ObjFailure::internal(
                                    "invalid-color-presence-semantic",
                                ))
                            })?;
                        attributes.try_push_reserved(GeometryAttributeAuthoring::u32(
                            AttributeSemantic::Custom(semantic),
                            AttributeDomain::Vertex,
                            1,
                            colors.components.as_slice(),
                        ))?;
                    }
                    if let Some(smoothing_groups) = segment.smoothing_groups.as_ref() {
                        attributes.try_push_reserved(GeometryAttributeAuthoring::u32(
                            AttributeSemantic::SmoothingGroup,
                            AttributeDomain::Face,
                            1,
                            smoothing_groups.as_slice(),
                        ))?;
                    }
                    let authored_attribute_count = attributes.len() - attribute_start;
                    if authored_attribute_count != segment.attribute_stream_count {
                        return Err(context.format_failure(ObjFailure::internal(
                            "segment-attribute-stream-count-mismatch",
                        )));
                    }
                    let attribute_range = AuthoringRange::new(
                        attribute_offset,
                        canonical_u32(
                            context,
                            authored_attribute_count,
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
                    primitive_deformations.try_push_reserved(
                        PrimitiveDeformationAuthoring::new(Presence::Absent, &[]),
                    )?;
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
                    logical_morphs.try_push_reserved(LogicalMorphAuthoring::new(
                        AuthoringRange::new(0, 0),
                        &[],
                    ))?;
                    mesh_instance_deformations.try_push_reserved(
                        MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
                    )?;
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
            logical_morphs,
            primitive_deformations,
            mesh_instance_deformations,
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
                .filter(|material| material.diffuse_texture.is_some())
                .count();
            Ok(())
        },
    )?;
    let source_key = TextureSourceKey::try_new("map_Kd")
        .map_err(|_| context.format_failure(ObjFailure::internal("invalid-texture-source-key")))?;
    let (images, samplers, textures, material_bindings, material_authoring) = {
        let mut images = context.vec("obj-complete-batch-images");
        let mut samplers = context.vec("obj-complete-batch-samplers");
        let mut textures = context.vec("obj-complete-batch-textures");
        let mut material_bindings = context.vec("obj-complete-batch-material-bindings");
        let mut material_authoring = context.vec("obj-complete-batch-material-authoring");
        context.reserve(&mut images, texture_count)?;
        context.reserve(&mut samplers, texture_count)?;
        context.reserve(&mut textures, texture_count)?;
        context.reserve(&mut material_bindings, texture_count)?;
        context.reserve(&mut material_authoring, materials.len())?;

        let texture_role = TextureRole::Diffuse;
        let channel_mapping = TextureChannelSwizzle::RGBA;
        let color_interpretation = ColorInterpretation::SrgbColor;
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
                    let binding_count = if let Some(texture) = &material.diffuse_texture {
                        let image_index =
                            canonical_u32(context, images.len(), "obj-image-local-id")?;
                        let sampler_index =
                            canonical_u32(context, samplers.len(), "obj-sampler-local-id")?;
                        let texture_index =
                            canonical_u32(context, textures.len(), "obj-texture-local-id")?;
                        let resource_index = image_index.checked_add(1).ok_or_else(|| {
                            context.allocation_failure("obj-texture-resource-local-id")
                        })?;
                        images.try_push_reserved(ImageAuthoring::session_resource(
                            ResourceIdentityLocalId::new(resource_index),
                            Presence::Absent,
                        ))?;
                        samplers.try_push_reserved(SamplerAuthoring::new(texture.sampler))?;
                        textures.try_push_reserved(TextureAuthoring::new(
                            ImageLocalId::new(image_index),
                            SamplerLocalId::new(sampler_index),
                        ))?;
                        material_bindings.try_push_reserved(
                            MaterialBindingAuthoring::try_from_parts(
                                TextureLocalId::new(texture_index),
                                texture_role,
                                0,
                                channel_mapping,
                                color_interpretation,
                                texture.transform,
                                TextureStrength::ONE,
                                blend,
                                Some(&source_key),
                            )
                            .map_err(|_| {
                                context
                                    .format_failure(ObjFailure::internal("invalid-texture-binding"))
                            })?,
                        )?;
                        1
                    } else {
                        0
                    };
                    let authored = MaterialAuthoring::try_from_parts(
                        AuthoringRange::new(binding_offset, binding_count),
                        material.shading_model,
                        material.alpha_mode,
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
                    if let Some(metadata) = material.metadata {
                        append_material_metadata(context, &mut pending_metadata, index, metadata)?;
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

    let source_provenance = [ProvenanceLocalId::new(0)];
    let (resource_identity, resource_stability, format) = {
        let (identity, stability) = profile_resource_identity(context)?;
        let format = FormatId::new(FORMAT_ID)
            .map_err(|_| context.allocation_failure("obj-profile-format-id"))?;
        (identity, stability, format)
    };
    let (resources, resource_snapshots, source_locators) = {
        let resource_count = texture_count
            .checked_add(1)
            .ok_or_else(|| context.allocation_failure("obj-profile-resource-count"))?;
        let mut resources = context.vec("obj-complete-batch-resources");
        let mut resource_snapshots = context.vec("obj-complete-batch-resource-snapshots");
        let mut source_locators = context.vec("obj-complete-batch-source-locators");
        context.reserve(&mut resources, resource_count)?;
        context.reserve(&mut resource_snapshots, resource_count)?;
        context.reserve(
            &mut source_locators,
            resource_count
                .checked_add(mesh_count)
                .ok_or_else(|| context.allocation_failure("obj-source-identity-count"))?,
        )?;
        resources.try_push_reserved(ObservedResourceAuthoring::session_opaque(
            &resource_identity,
            resource_stability,
        ))?;
        resource_snapshots.try_push_reserved(ResourceSnapshotAuthoring::absent())?;
        source_locators
            .try_push_reserved(SourceObjectLocator::indexed(SourceObjectKind::Document, 0))?;
        mtl::for_work_chunks(
            context,
            materials.len(),
            "obj-authoring-resources-work",
            |context, range| {
                for material in &materials.as_slice()[range] {
                    let Some(texture) = material.diffuse_texture.as_ref() else {
                        continue;
                    };
                    let image_index = resources.len() - 1;
                    resources.try_push_reserved(ObservedResourceAuthoring::session_opaque(
                        &texture.identity,
                        SessionOpaqueReason::UnregisteredResolver,
                    ))?;
                    resource_snapshots.try_push_reserved(
                        ResourceSnapshotAuthoring::snapshotted(texture.snapshot.bytes()),
                    )?;
                    source_locators.try_push_reserved(SourceObjectLocator::indexed(
                        SourceObjectKind::Image,
                        u64::try_from(image_index)
                            .map_err(|_| context.allocation_failure("obj-profile-image-locator"))?,
                    ))?;
                }
                Ok(())
            },
        )?;

        mtl::for_work_chunks(
            context,
            mesh_count,
            "obj-authoring-object-locators-work",
            |_, range| {
                for index in range {
                    source_locators.try_push_reserved(SourceObjectLocator::indexed(
                        SourceObjectKind::Mesh,
                        object_ranges.as_slice()[index].object as u64,
                    ))?;
                }
                Ok(())
            },
        )?;

        (resources, resource_snapshots, source_locators)
    };

    let (source_identities, provenance_nodes) = {
        let resource_count = source_locators.len();
        let mut source_identities = context.vec("obj-complete-batch-source-identities");
        let mut provenance_nodes = context.vec("obj-complete-batch-provenance-nodes");
        context.reserve(&mut source_identities, resource_count)?;
        context.reserve(&mut provenance_nodes, resource_count)?;
        mtl::for_work_chunks(
            context,
            source_locators.len(),
            "obj-authoring-source-identities-work",
            |context, range| {
                for index in range {
                    let locator = &source_locators.as_slice()[index];
                    let local = canonical_u32(context, index, "obj-profile-source-identity")?;
                    source_identities.try_push_reserved(SourceIdentityAuthoring::new(
                        ResourceIdentityLocalId::new(if index < resources.len() {
                            local
                        } else {
                            0
                        }),
                        &format,
                        locator,
                    ))?;
                    provenance_nodes.try_push_reserved(ProvenanceNodeAuthoring::source(
                        SourceIdentityLocalId::new(local),
                    ))?;
                }
                Ok(())
            },
        )?;

        (source_identities, provenance_nodes)
    };

    let object_provenance = {
        let mut values = context.vec("obj-source-object-provenance");
        context.reserve(&mut values, mesh_count)?;
        mtl::for_work_chunks(
            context,
            mesh_count,
            "obj-object-provenance-work",
            |context, range| {
                for index in range {
                    values.try_push_reserved([ProvenanceLocalId::new(canonical_u32(
                        context,
                        resources.len() + index,
                        "obj-object-provenance-id",
                    )?)])?;
                }
                Ok(())
            },
        )?;
        values
    };

    let appearance_provenance = {
        let mut appearance_provenance = context.vec("obj-complete-batch-appearance-provenance");
        context.reserve(&mut appearance_provenance, texture_count)?;
        mtl::for_work_chunks(
            context,
            texture_count,
            "obj-authoring-appearance-provenance-work",
            |context, range| {
                for index in range {
                    let resource = canonical_u32(
                        context,
                        index
                            .checked_add(1)
                            .ok_or_else(|| context.allocation_failure("obj-texture-provenance"))?,
                        "obj-texture-provenance",
                    )?;
                    appearance_provenance.try_push_reserved(ProvenanceLocalId::new(resource))?;
                }
                Ok(())
            },
        )?;
        appearance_provenance
    };

    let owner_provenance = {
        let appearance_owner_count = texture_count
            .checked_mul(4)
            .ok_or_else(|| context.allocation_failure("obj-profile-appearance-owner-count"))?;
        let owner_count = 2usize
            .checked_add(nodes.len())
            .and_then(|count| count.checked_add(appearance_owner_count))
            .and_then(|count| count.checked_add(material_authoring.len()))
            .and_then(|count| count.checked_add(logical_meshes.len()))
            .and_then(|count| count.checked_add(primitives.len()))
            .and_then(|count| count.checked_add(attributes.len()))
            .and_then(|count| count.checked_add(mesh_instances.len()))
            .ok_or_else(|| context.allocation_failure("obj-profile-owner-count"))?;
        let mut owner_provenance = context.vec("obj-complete-batch-owner-provenance");
        context.reserve(&mut owner_provenance, owner_count)?;
        owner_provenance.try_push_reserved(OwnerProvenanceAuthoring::new(
            ProfileOwner::Scene,
            &source_provenance,
        ))?;
        owner_provenance.try_push_reserved(OwnerProvenanceAuthoring::new(
            ProfileOwner::SyntheticRoot,
            &source_provenance,
        ))?;
        let mut attribute_index = 0;
        for (index, source) in object_ranges.as_slice().iter().enumerate() {
            context.poll()?;
            let local = canonical_u32(context, index, "obj-profile-object-owner")?;
            let provenance = &object_provenance.as_slice()[index];
            for owner in [
                ProfileOwner::Node(NodeLocalId::new(local)),
                ProfileOwner::LogicalMesh(local),
                ProfileOwner::MeshInstance(local),
            ] {
                owner_provenance
                    .try_push_reserved(OwnerProvenanceAuthoring::new(owner, provenance))?;
            }
            mtl::for_work_chunks(
                context,
                source.count,
                "obj-primitive-provenance-work",
                |context, range| {
                    for relative in range {
                        let index = source.start + relative;
                        owner_provenance.try_push_reserved(OwnerProvenanceAuthoring::new(
                            ProfileOwner::Primitive(canonical_u32(
                                context,
                                index,
                                "obj-profile-primitive-owner",
                            )?),
                            provenance,
                        ))?;
                        for _ in 0..segments.as_slice()[index].attribute_stream_count {
                            owner_provenance.try_push_reserved(OwnerProvenanceAuthoring::new(
                                ProfileOwner::Attribute(canonical_u32(
                                    context,
                                    attribute_index,
                                    "obj-profile-attribute-owner",
                                )?),
                                provenance,
                            ))?;
                            attribute_index += 1;
                        }
                    }
                    Ok(())
                },
            )?;
        }
        mtl::for_work_chunks(
            context,
            texture_count,
            "obj-authoring-texture-provenance-work",
            |context, range| {
                for index in range {
                    let local = canonical_u32(context, index, "obj-profile-appearance-owner")?;
                    let provenance = &appearance_provenance.as_slice()[index..=index];
                    for owner in [
                        ProfileOwner::Image(local),
                        ProfileOwner::Sampler(local),
                        ProfileOwner::Texture(local),
                        ProfileOwner::TextureBinding(local),
                    ] {
                        owner_provenance
                            .try_push_reserved(OwnerProvenanceAuthoring::new(owner, provenance))?;
                    }
                }
                Ok(())
            },
        )?;
        push_indexed_owners(
            context,
            &mut owner_provenance,
            material_authoring.len(),
            "obj-profile-material-owner",
            ProfileOwner::Material,
            &source_provenance,
        )?;

        owner_provenance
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
        attributes.as_slice(),
        mesh_instances.as_slice(),
    );
    let deformation = DeformationAuthoringBatch::new(
        &[],
        &[],
        logical_morphs.as_slice(),
        primitive_deformations.as_slice(),
        mesh_instance_deformations.as_slice(),
    );
    let animations = AnimationAuthoringBatch::empty();
    let profile = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(
            resources.as_slice(),
            source_identities.as_slice(),
            provenance_nodes.as_slice(),
            owner_provenance.as_slice(),
        ),
        MetadataAuthoringBatch::new(metadata_entries.as_slice()),
    )
    .with_resource_snapshots(resource_snapshots.as_slice());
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
        let name = state_name(context, parsed, material)?;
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

fn push_indexed_owners<'session, 'input>(
    context: &mut ParseContext<'session, '_>,
    output: &mut MeteredVec<'session, OwnerProvenanceAuthoring<'input>>,
    count: usize,
    resource: &'static str,
    owner: impl Fn(u32) -> ProfileOwner,
    provenance: &'input [ProvenanceLocalId],
) -> ParseResult<()> {
    mtl::for_work_chunks(context, count, resource, |context, range| {
        for index in range {
            output.try_push_reserved(OwnerProvenanceAuthoring::new(
                owner(canonical_u32(context, index, resource)?),
                provenance,
            ))?;
        }
        Ok(())
    })?;
    Ok(())
}

fn canonical_u32(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> ParseResult<u32> {
    u32::try_from(value).map_err(|_| context.allocation_failure(resource))
}

fn profile_resource_identity(
    context: &ParseContext<'_, '_>,
) -> ParseResult<(ResourceIdentity, SessionOpaqueReason)> {
    match ResourceIdentity::new(context.source().as_str()) {
        Ok(identity) => Ok((identity, SessionOpaqueReason::CallerLabel)),
        Err(_) => ResourceIdentity::new(FALLBACK_RESOURCE_IDENTITY)
            .map(|identity| (identity, SessionOpaqueReason::SessionFallback))
            .map_err(|_| context.allocation_failure("obj-profile-resource-identity")),
    }
}
