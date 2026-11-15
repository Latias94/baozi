//! A source-bound selection, planned by shape and built into privately owned geometry.

#[cfg(test)]
mod tests;

mod storage;
pub use storage::{SceneGeometryPlanScratch, SceneGeometryPlanStorage};

mod writer;
use writer::{PayloadProjection, Writer};

const GENERATED_VECTORS_PER_ACTION: usize = 8;

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedRetainedStorage, StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use crate::attribute::AttributeDomain;
use crate::geometry::TopologyKind;
use crate::identity::PrimitiveId;

use super::super::{
    GeometryChanges, GeometryDirectory, GeometryFields, StoredAttributeSemantic as Semantic,
    StoredPrimitiveView, StoredTangentBasis, StoredTangentConventions, StoredTangentEncoding,
    TextRange,
};
use super::{
    EditResult, GeometryStorage, StoredAttribute, StoredAttributePayload as Payload,
    StoredLogicalMesh, StoredMeshInstance, StoredPrimitive, TableRange, TypedStorageBuildControl,
    TypedStorageBuildError, VectorValues, capacity, overflow,
};

/// Exact source-corner triples and source-face prefix offsets. Strip/fan assembly is not rotated.
#[derive(Debug, Clone, Copy)]
pub struct SceneTriangleOrigins<'a> {
    pub triangles: &'a [[u32; 3]],
    pub face_offsets: &'a [u32],
}

/// Primitive-local provisional output. Only the common transaction can resolve its source rows.
pub struct SceneGeometryReplacement<'a> {
    pub target: PrimitiveId,
    pub origins: Option<SceneTriangleOrigins<'a>>,
    pub normals: Option<VectorValues<'a, 3>>,
    pub tangents: Option<VectorValues<'a, 4>>,
    pub remove_tangents: bool,
    pub smooth: bool,
    /// Generated Normal domain (Vertex or Corner) when `normals` is present.
    /// Otherwise selects the authored Normal dependency for tangent generation.
    pub normal_domain: AttributeDomain,
    pub uv_set: u32,
    pub uv_domain: AttributeDomain,
}

impl SceneGeometryReplacement<'_> {
    pub const fn new(target: PrimitiveId) -> Self {
        Self {
            target,
            origins: None,
            normals: None,
            tangents: None,
            remove_tangents: false,
            smooth: false,
            normal_domain: AttributeDomain::Corner,
            uv_set: 0,
            uv_domain: AttributeDomain::Vertex,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct LocalMapping {
    pub row: usize,
    pub source_start: usize,
    pub source_count: usize,
    pub output_start: usize,
    pub output_count: usize,
    pub position: Option<u32>,
    pub normal: Option<u32>,
    pub tangent: Option<u32>,
    pub uv: Option<u32>,
    pub smoothing: Option<u32>,
    pub output_normal: Option<u32>,
    pub output_tangent: Option<u32>,
    pub corner_offset: usize,
    pub face_offset: usize,
}

impl LocalMapping {
    pub(super) const EMPTY: Self = Self {
        row: 0,
        source_start: 0,
        source_count: 0,
        output_start: 0,
        output_count: 0,
        position: None,
        normal: None,
        tangent: None,
        uv: None,
        smoothing: None,
        output_normal: None,
        output_tangent: None,
        corner_offset: 0,
        face_offset: 0,
    };
}

/// No per-target GeometryStorage, whole-Scene intermediate, or per-target full-source plan exists.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct GeometrySelectionPlan<'a> {
    source: &'a GeometryStorage,
    edits: &'a [SceneGeometryReplacement<'a>],
    mappings: &'a [LocalMapping],
    capacities: [CapacityPlan; 2],
    directory_capacities: Option<[CapacityPlan; 3]>,
    work: u64,
}

impl<'a> GeometrySelectionPlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a GeometryStorage,
        edits: &'a [SceneGeometryReplacement<'a>],
        scratch: SceneGeometryPlanScratch<'a>,
        control: &mut C,
    ) -> EditResult<Self, C::Error> {
        let mappings = scratch.initialize(edits.len(), control)?;
        let mut previous = None;
        let mut corner_offset = 0_usize;
        let mut face_offset = 0_usize;
        for (index, edit) in edits.iter().enumerate() {
            let row = control
                .run_unit(|| {
                    let mesh = source
                        .logical_meshes()
                        .get(edit.target.logical_mesh().index() as usize)?;
                    ((edit.target.local() as usize) < mesh.primitives.len())
                        .then(|| mesh.primitives.start() + edit.target.local() as usize)
                })
                .map_err(TypedStorageBuildError::Control)?
                .ok_or(TypedStorageBuildError::Invariant)?;
            if previous.is_some_and(|old| old >= row) {
                return Err(TypedStorageBuildError::Invariant);
            }
            previous = Some(row);
            let mapping = LocalMapping {
                row,
                source_start: 0,
                source_count: 0,
                output_start: 0,
                output_count: 0,
                position: None,
                normal: None,
                tangent: None,
                uv: None,
                smoothing: None,
                output_normal: None,
                output_tangent: None,
                corner_offset,
                face_offset,
            };
            validate_local(source, edit, row, control)?;
            control
                .run_unit(|| mappings[index] = mapping)
                .map_err(TypedStorageBuildError::Control)?;
            if let Some(o) = edit.origins {
                corner_offset = corner_offset
                    .checked_add(o.triangles.len().checked_mul(3).ok_or_else(overflow)?)
                    .ok_or_else(overflow)?;
                face_offset = face_offset
                    .checked_add(o.face_offsets.len())
                    .ok_or_else(overflow)?;
            }
        }
        let (counts, rebuild_directory, work) = plan_output(source, edits, mappings, control)?;
        u32::try_from(counts[2]).map_err(|_| overflow())?;
        let directory_capacities = rebuild_directory
            .then(|| {
                Ok::<_, TypedStorageBuildError<C::Error>>([
                    capacity::<StoredLogicalMesh, C::Error>(counts[0])?,
                    capacity::<StoredMeshInstance, C::Error>(counts[3])?,
                    capacity::<u8, C::Error>(counts[4])?,
                ])
            })
            .transpose()?;
        let capacities = [
            capacity::<StoredPrimitive, C::Error>(counts[1])?,
            capacity::<StoredAttribute, C::Error>(counts[2])?,
        ];
        Ok(Self {
            source,
            edits,
            mappings,
            capacities,
            directory_capacities,
            work,
        })
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 2] {
        self.capacities
    }
    /// Actual new directory, payload-planning and changed-field write actions.
    /// Sharing retained payloads adds no numerical work.
    pub(in crate::canonical_scene::store) const fn work(self) -> u64 {
        self.work
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.directory_capacities
            .map_or(0, |plans| plans[2].desired_capacity())
    }
    pub(in crate::canonical_scene::store) fn output_attribute_count(self) -> u32 {
        self.capacities[1].desired_capacity() as u32
    }
    pub(in crate::canonical_scene::store) const fn source_geometry(self) -> &'a GeometryStorage {
        self.source
    }
    pub(in crate::canonical_scene::store) const fn edits(
        self,
    ) -> &'a [SceneGeometryReplacement<'a>] {
        self.edits
    }
    pub(in crate::canonical_scene::store) fn mapping(self, index: usize) -> LocalMapping {
        self.mappings[index]
    }
    pub(in crate::canonical_scene::store) fn changed(self, index: usize) -> bool {
        let edit = &self.edits[index];
        edit.origins.is_some()
            || edit.normals.is_some()
            || edit.tangents.is_some()
            || edit.remove_tangents && self.mappings[index].tangent.is_some()
    }

    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<GeometryChanges, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let mut directory = None;
        let fields = execution
            .try_retain_inline_storage_prepared::<_, _, std::convert::Infallible, 2>(
                self.capacities,
                0,
                0,
                |execution| {
                    if let Some(capacities) = self.directory_capacities {
                        let mut fields = None;
                        let retained = execution
                            .try_retain_inline_storage_prepared::<_, _, std::convert::Infallible, 3>(
                                capacities,
                                0,
                                0,
                                |execution| {
                                    execution.charge_semantic_bytes(self.name_bytes() as u64)?;
                                    Writer::new(self, execution)
                                        .and_then(|writer| writer.build(self))
                                        .map_err(map_build)
                                },
                                |built, _| {
                                    fields = Some(built.fields);
                                    built.directory.ok_or(
                                        StoreRuntimeError::ConstructionInvariantUnverified.into(),
                                    )
                                },
                            )
                            .map_err(StoreOutputStorageBuildError::into_runtime)?;
                        directory = Some(retained);
                        fields.ok_or(StoreRuntimeError::ConstructionInvariantUnverified)
                    } else {
                        Writer::new(self, execution)
                            .and_then(|writer| writer.build(self))
                            .map(|built| built.fields)
                            .map_err(map_build)
                    }
                },
                |prepared, _| Ok(prepared),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        Ok(GeometryChanges {
            directory,
            fields: Some(fields),
        })
    }

    pub(in crate::canonical_scene::store) fn contains_output_attribute(
        self,
        primitive: u32,
        local: u32,
    ) -> bool {
        let index = self
            .mappings
            .partition_point(|mapping| mapping.row < primitive as usize);
        match self
            .mappings
            .get(index)
            .filter(|mapping| mapping.row == primitive as usize)
        {
            Some(mapping) => (local as usize) < mapping.output_count,
            None => self
                .source
                .primitive_attributes(primitive as usize)
                .is_some_and(|attributes| attributes.get(local as usize).is_some()),
        }
    }

    pub(in crate::canonical_scene::store) fn output_attribute(
        self,
        primitive: u32,
        local: u32,
    ) -> Option<u32> {
        self.source
            .primitive_attributes(primitive as usize)?
            .get(local as usize)?;
        let index = self
            .mappings
            .partition_point(|m| m.row < primitive as usize);
        let Some(m) = self
            .mappings
            .get(index)
            .filter(|m| m.row == primitive as usize)
        else {
            return Some(local);
        };
        let edit = &self.edits[index];
        let source = u32::try_from(m.source_start.checked_add(local as usize)?).ok()?;
        if m.normal == Some(source) && edit.normals.is_some() {
            return m.output_normal?.checked_sub(m.output_start as u32);
        }
        if m.tangent == Some(source) && (edit.tangents.is_some() || edit.remove_tangents) {
            return if edit.tangents.is_some() {
                m.output_tangent?.checked_sub(m.output_start as u32)
            } else {
                None
            };
        }
        let removed_before =
            usize::from(edit.normals.is_some() && m.normal.is_some_and(|i| i < source))
                + usize::from(
                    (edit.tangents.is_some() || edit.remove_tangents)
                        && m.tangent.is_some_and(|i| i < source),
                );
        let mut output = m.output_start + (local as usize).checked_sub(removed_before)?;
        for added in [
            m.output_normal.filter(|_| edit.normals.is_some()),
            m.output_tangent.filter(|_| edit.tangents.is_some()),
        ]
        .into_iter()
        .flatten()
        {
            if added as usize <= output {
                output += 1;
            }
        }
        (output < m.output_start + m.output_count)
            .then(|| u32::try_from(output - m.output_start).ok())
            .flatten()
    }
}

fn validate_local<C: TypedStorageBuildControl>(
    source: &GeometryStorage,
    edit: &SceneGeometryReplacement<'_>,
    row: usize,
    control: &mut C,
) -> EditResult<(), C::Error> {
    let p = source
        .primitives()
        .get(row)
        .ok_or(TypedStorageBuildError::Invariant)?;
    if let Some(origins) = edit.origins {
        if origins.face_offsets.len() != p.face_count as usize + 1
            || origins.face_offsets.first() != Some(&0)
            || origins.face_offsets.last().copied().map(|n| n as usize)
                != Some(origins.triangles.len())
        {
            return Err(TypedStorageBuildError::Invariant);
        }
        let mut start = 0_u32;
        for face in 0..p.face_count as usize {
            let (first, last) = (
                origins.face_offsets[face] as usize,
                origins.face_offsets[face + 1] as usize,
            );
            let size = if p.topology == TopologyKind::Polygons {
                *p.polygon_face_sizes()
                    .and_then(|s| s.get(face))
                    .ok_or(TypedStorageBuildError::Invariant)?
            } else {
                3
            };
            if size < 3 || last.checked_sub(first) != Some((size - 2) as usize) {
                return Err(TypedStorageBuildError::Invariant);
            }
            for triangle in origins
                .triangles
                .get(first..last)
                .ok_or(TypedStorageBuildError::Invariant)?
            {
                let valid = control
                    .run_unit(|| match p.topology {
                        TopologyKind::Polygons => {
                            triangle.iter().all(|&c| c >= start && c < start + size)
                                && triangle[0] != triangle[1]
                                && triangle[1] != triangle[2]
                                && triangle[2] != triangle[0]
                        }
                        TopologyKind::TriangleList => {
                            *triangle == [face as u32 * 3, face as u32 * 3 + 1, face as u32 * 3 + 2]
                        }
                        TopologyKind::TriangleStrip => {
                            let f = face as u32;
                            *triangle
                                == if face % 2 == 0 {
                                    [f, f + 1, f + 2]
                                } else {
                                    [f, f + 2, f + 1]
                                }
                        }
                        TopologyKind::TriangleFan => {
                            let f = face as u32;
                            *triangle == [f + 1, f + 2, 0]
                        }
                        _ => false,
                    })
                    .map_err(TypedStorageBuildError::Control)?;
                if !valid {
                    return Err(TypedStorageBuildError::Invariant);
                }
            }
            start = start.checked_add(size).ok_or_else(overflow)?;
        }
    } else if (edit.normals.is_some() || edit.tangents.is_some())
        && p.topology != TopologyKind::TriangleList
    {
        return Err(TypedStorageBuildError::Invariant);
    }
    let corners = match edit.origins {
        Some(o) => o.triangles.len().checked_mul(3).ok_or_else(overflow)?,
        None => p.corner_count as usize,
    };
    u32::try_from(corners).map_err(|_| overflow())?;
    if let Some(values) = edit.normals {
        let expected = match edit.normal_domain {
            AttributeDomain::Vertex => p.vertex_count as usize,
            AttributeDomain::Corner => corners,
            _ => return Err(TypedStorageBuildError::Invariant),
        };
        if values.len() != expected {
            return Err(TypedStorageBuildError::Invariant);
        }
    }
    if edit.tangents.is_some_and(|v| v.len() != corners) {
        return Err(TypedStorageBuildError::Invariant);
    }
    Ok(())
}

/// The concrete replacement decision is independent of metadata and origin remapping.
#[derive(Clone, Copy)]
enum AttributeOutput<'a> {
    Source(&'a StoredAttribute),
    Normal(AttributeDomain, VectorValues<'a, 3>),
    Tangent(VectorValues<'a, 4>),
}

struct AttributeOutputs<'a> {
    source: std::slice::Iter<'a, StoredAttribute>,
    current: Option<&'a StoredAttribute>,
    normal: Option<(AttributeDomain, VectorValues<'a, 3>)>,
    tangent: Option<VectorValues<'a, 4>>,
    remove_normals: bool,
    remove_tangents: bool,
}

impl<'a> AttributeOutputs<'a> {
    fn new(source: &'a [StoredAttribute], edit: Option<&SceneGeometryReplacement<'a>>) -> Self {
        let mut source = source.iter();
        let current = source.next();
        Self {
            source,
            current,
            normal: edit.and_then(|edit| edit.normals.map(|values| (edit.normal_domain, values))),
            tangent: edit.and_then(|edit| edit.tangents),
            remove_normals: edit.is_some_and(|edit| edit.normals.is_some()),
            remove_tangents: edit
                .is_some_and(|edit| edit.remove_tangents || edit.tangents.is_some()),
        }
    }
}

impl<'a> Iterator for AttributeOutputs<'a> {
    type Item = AttributeOutput<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let Some(attribute) = self.current else {
                return self
                    .normal
                    .take()
                    .map(|(domain, values)| AttributeOutput::Normal(domain, values))
                    .or_else(|| self.tangent.take().map(AttributeOutput::Tangent));
            };
            if attribute.semantic != Semantic::Position
                && let Some((domain, values)) = self.normal.take()
            {
                return Some(AttributeOutput::Normal(domain, values));
            }
            if !matches!(attribute.semantic, Semantic::Position | Semantic::Normal)
                && let Some(values) = self.tangent.take()
            {
                return Some(AttributeOutput::Tangent(values));
            }
            self.current = self.source.next();
            if self.remove_normals && attribute.semantic == Semantic::Normal
                || self.remove_tangents && attribute.semantic == Semantic::Tangent
            {
                continue;
            }
            return Some(AttributeOutput::Source(attribute));
        }
    }
}

fn plan_output<C: TypedStorageBuildControl>(
    source: &GeometryStorage,
    edits: &[SceneGeometryReplacement<'_>],
    mappings: &mut [LocalMapping],
    control: &mut C,
) -> EditResult<([usize; 5], bool, u64), C::Error> {
    let mut counts = [0, source.primitives().len(), 0, 0, 0];
    let mut rebuild_directory = false;
    let mut payload_work = 0_u64;
    let mut selected = 0;
    for (row, primitive) in source.primitives().iter().enumerate() {
        let edit = edits.get(selected).filter(|_| {
            mappings
                .get(selected)
                .is_some_and(|mapping| mapping.row == row)
        });
        let range = control
            .run_unit(|| primitive.attributes.checked(source.attributes().len()))
            .map_err(TypedStorageBuildError::Control)?
            .ok_or(TypedStorageBuildError::Invariant)?;
        let attributes = &source.attributes()[range.clone()];
        let mut mapping = edit.map(|_| {
            let mut mapping = mappings[selected];
            mapping.source_start = range.start;
            mapping.source_count = range.len();
            mapping.output_start = counts[2];
            mapping
        });
        if let (Some(edit), Some(mapping)) = (edit, &mut mapping) {
            for (local, attribute) in attributes.iter().enumerate() {
                control
                    .run_unit(|| {
                        record_dependency(attribute, range.start + local, edit, mapping)?;
                        let removed = attribute.semantic == Semantic::Normal
                            && edit.normals.is_some()
                            || attribute.semantic == Semantic::Tangent
                                && (edit.tangents.is_some() || edit.remove_tangents);
                        rebuild_directory |= removed
                            && attribute_names(attribute)
                                .into_iter()
                                .any(|name| name.is_some());
                        Ok::<_, TypedStorageBuildError<C::Error>>(())
                    })
                    .map_err(TypedStorageBuildError::Control)??;
            }
        }
        for output in AttributeOutputs::new(attributes, edit) {
            let index = counts[2];
            control
                .run_unit(|| -> EditResult<(), C::Error> {
                    counts[2] = counts[2].checked_add(1).ok_or_else(overflow)?;
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
            let work = match output {
                AttributeOutput::Source(attribute) => {
                    if let Some(origins) = projection_origins(attribute, edit) {
                        PayloadProjection::try_new(attribute, origins, control)?
                            .retention_work::<C::Error>()?
                    } else {
                        0
                    }
                }
                AttributeOutput::Normal(_, values) => generated_work(values.len())?,
                AttributeOutput::Tangent(values) => generated_work(values.len())?,
            };
            payload_work = payload_work.checked_add(work).ok_or_else(overflow)?;
            if let Some(mapping) = &mut mapping {
                match output {
                    AttributeOutput::Normal(_, _) => mapping.output_normal = Some(index as u32),
                    AttributeOutput::Tangent(_) => mapping.output_tangent = Some(index as u32),
                    AttributeOutput::Source(attribute) => match attribute.semantic {
                        Semantic::Normal if mapping.output_normal.is_none() => {
                            mapping.output_normal = Some(index as u32);
                        }
                        Semantic::Tangent if mapping.output_tangent.is_none() => {
                            mapping.output_tangent = Some(index as u32);
                        }
                        _ => {}
                    },
                }
            }
        }
        if let Some(origins) = edit.and_then(|edit| edit.origins) {
            let count = origins
                .triangles
                .len()
                .checked_mul(3)
                .ok_or_else(overflow)?;
            payload_work = payload_work
                .checked_add(u64::try_from(count).map_err(|_| overflow())?)
                .ok_or_else(overflow)?;
        }
        if let Some(mut mapping) = mapping {
            mapping.output_count = counts[2] - mapping.output_start;
            mappings[selected] = mapping;
            selected += 1;
        }
    }
    if selected != edits.len() {
        return Err(TypedStorageBuildError::Invariant);
    }
    if rebuild_directory {
        counts[0] = source.logical_meshes().len();
        counts[3] = source.mesh_instances().len();
        let mut selected = 0;
        for (row, primitive) in source.primitives().iter().enumerate() {
            let edit = edits
                .get(selected)
                .filter(|_| mappings[selected].row == row);
            let attributes = primitive
                .attributes
                .get(source.attributes())
                .ok_or(TypedStorageBuildError::Invariant)?;
            for output in AttributeOutputs::new(attributes, edit) {
                if let AttributeOutput::Source(attribute) = output {
                    control
                        .run_unit(|| {
                            for name in attribute_names(attribute).into_iter().flatten() {
                                plan_name(source, name, &mut counts[4])?;
                            }
                            Ok::<_, TypedStorageBuildError<C::Error>>(())
                        })
                        .map_err(TypedStorageBuildError::Control)??;
                }
            }
            selected += usize::from(edit.is_some());
        }
        for mesh in source.logical_meshes() {
            control
                .run_unit(|| -> EditResult<(), C::Error> {
                    if let Some(name) = mesh.name {
                        plan_name(source, name, &mut counts[4])?;
                    }
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
    }
    let work = counts.into_iter().try_fold(payload_work, |work, count| {
        work.checked_add(u64::try_from(count).map_err(|_| overflow())?)
            .ok_or_else(overflow)
    })?;
    Ok((counts, rebuild_directory, work))
}

fn record_dependency<E>(
    attribute: &StoredAttribute,
    index: usize,
    edit: &SceneGeometryReplacement<'_>,
    mapping: &mut LocalMapping,
) -> EditResult<(), E> {
    let index = u32::try_from(index).map_err(|_| overflow())?;
    let duplicate = match attribute.semantic {
        Semantic::Position => {
            mapping.position = Some(index);
            false
        }
        Semantic::Normal if edit.normals.is_some() || attribute.domain == edit.normal_domain => {
            mapping.normal.replace(index).is_some() && edit.normals.is_some()
        }
        Semantic::Tangent => {
            mapping.tangent.replace(index).is_some()
                && (edit.tangents.is_some() || edit.remove_tangents)
        }
        Semantic::SmoothingGroup => {
            mapping.smoothing = Some(index);
            false
        }
        Semantic::Texcoord(set) if set == edit.uv_set && attribute.domain == edit.uv_domain => {
            mapping.uv = Some(index);
            false
        }
        _ => false,
    };
    if duplicate {
        Err(TypedStorageBuildError::Invariant)
    } else {
        Ok(())
    }
}

fn attribute_names(attribute: &StoredAttribute) -> [Option<TextRange>; 3] {
    [
        match attribute.semantic {
            Semantic::Custom(name) => Some(name),
            _ => None,
        },
        attribute
            .tangent_conventions
            .and_then(|conventions| match conventions.basis {
                StoredTangentBasis::Namespaced { name, .. } => Some(name),
                _ => None,
            }),
        attribute
            .tangent_conventions
            .and_then(|conventions| match conventions.encoding {
                StoredTangentEncoding::Namespaced { name, .. } => Some(name),
                _ => None,
            }),
    ]
}

fn plan_name<E>(source: &GeometryStorage, name: TextRange, bytes: &mut usize) -> EditResult<(), E> {
    let name = name
        .0
        .get(source.names())
        .ok_or(TypedStorageBuildError::Invariant)?;
    *bytes = bytes.checked_add(name.len()).ok_or_else(overflow)?;
    Ok(())
}

fn projection_origins<'a>(
    attribute: &StoredAttribute,
    edit: Option<&SceneGeometryReplacement<'a>>,
) -> Option<SceneTriangleOrigins<'a>> {
    matches!(
        attribute.domain,
        AttributeDomain::Corner | AttributeDomain::Face
    )
    .then(|| edit.and_then(|edit| edit.origins))
    .flatten()
}

fn generated_work<E>(count: usize) -> EditResult<u64, E> {
    u64::try_from(count.div_ceil(GENERATED_VECTORS_PER_ACTION)).map_err(|_| overflow())
}

fn map_build<D>(error: TypedStorageBuildError<StoreRuntimeError<D>>) -> StoreRuntimeError<D> {
    match error {
        TypedStorageBuildError::AllocationFailed => StoreRuntimeError::BatchAllocationFailed,
        TypedStorageBuildError::Capacity(cause) => StoreRuntimeError::Plan(cause.into()),
        TypedStorageBuildError::Invariant => StoreRuntimeError::ConstructionInvariantUnverified,
        TypedStorageBuildError::Control(cause) => cause,
    }
}

impl std::fmt::Debug for GeometrySelectionPlan<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeometrySelectionPlan")
            .field("targets", &self.edits.len())
            .field("work", &self.work)
            .finish_non_exhaustive()
    }
}
