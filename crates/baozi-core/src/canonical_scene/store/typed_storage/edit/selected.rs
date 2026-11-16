//! A source-bound selection, planned by shape and built into privately owned geometry.

#[cfg(test)]
mod tests;

mod storage;
pub use storage::{SceneGeometryPlanScratch, SceneGeometryPlanStorage};

mod writer;
use writer::{PayloadProjection, retain_primitive};

const GENERATED_VECTORS_PER_ACTION: usize = 8;

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    SharedOutputStorage, StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use crate::attribute::AttributeDomain;
use crate::geometry::TopologyKind;
use crate::identity::PrimitiveId;

use super::super::build::{allocate, finish, push};
use super::super::geometry::{PrimitiveTable, PrimitiveTableBuilder};
use super::super::indices::StoredAttributeBlock;
use super::super::{
    GeometryChanges, PrimitiveRowChange, StoredAttributeSemantic as Semantic, StoredTangentBasis,
    StoredTangentConventions, StoredTangentEncoding, TextRange,
};
use super::{
    EditResult, GeometryStorage, StoredAttribute, StoredAttributePayload as Payload,
    StoredPrimitive, TableRange, TypedStorageBuildControl, TypedStorageBuildError, VectorValues,
    capacity, overflow,
};

/// Exact source-corner triples and source-face prefix offsets. Strip/fan assembly is not rotated.
#[derive(Debug, Clone, Copy)]
pub struct SceneTriangleOrigins<'a> {
    pub triangles: &'a [[u32; 3]],
    pub face_offsets: &'a [u32],
}

/// Primitive-local provisional output. Only the common transaction can resolve its source rows.
#[derive(Clone, Copy)]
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
    pub source_count: usize,
    pub output_count: usize,
    pub primary_output_count: usize,
    pub primary_name_bytes: usize,
    pub project_secondary: bool,
    pub normal: Option<u32>,
    pub tangent: Option<u32>,
    pub output_normal: Option<u32>,
    pub output_tangent: Option<u32>,
    pub corner_offset: usize,
    pub face_offset: usize,
}

impl LocalMapping {
    pub(super) const EMPTY: Self = Self {
        row: 0,
        source_count: 0,
        output_count: 0,
        primary_output_count: 0,
        primary_name_bytes: 0,
        project_secondary: false,
        normal: None,
        tangent: None,
        output_normal: None,
        output_tangent: None,
        corner_offset: 0,
        face_offset: 0,
    };
}

pub(in crate::canonical_scene::store) struct SelectionRow<'input> {
    replacement: SceneGeometryReplacement<'input>,
    mapping: LocalMapping,
}

#[cfg(test)]
impl<'input> SelectionRow<'input> {
    pub(in crate::canonical_scene::store) fn for_test(
        replacement: SceneGeometryReplacement<'input>,
    ) -> Self {
        Self {
            replacement,
            mapping: LocalMapping::EMPTY,
        }
    }
}

/// No per-target GeometryStorage, whole-Scene intermediate, or per-target full-source plan exists.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct GeometrySelectionPlan<'a> {
    source: &'a GeometryStorage,
    rows: &'a [SelectionRow<'a>],
    row_capacity: Option<CapacityPlan>,
    reconstructed_primitive_count: usize,
    first_reconstructed: usize,
    work: u64,
}

impl<'a> GeometrySelectionPlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new<'input: 'a, C: TypedStorageBuildControl>(
        source: &'a GeometryStorage,
        scratch: SceneGeometryPlanScratch<'a, 'input>,
        control: &mut C,
    ) -> EditResult<Self, C::Error> {
        let rows = scratch.into_rows();
        let mut previous = None;
        let mut corner_offset = 0_usize;
        let mut face_offset = 0_usize;
        let mut output_attribute_count = source.attribute_count();
        let mut reconstructed_primitive_count = 0_usize;
        let mut first_reconstructed = 0;
        let mut work = 0_u64;
        for (index, selection) in rows.iter_mut().enumerate() {
            let edit = &selection.replacement;
            let mapping = &mut selection.mapping;
            let row = control
                .run_unit(|| {
                    let mesh = source
                        .logical_meshes()
                        .get(edit.target.logical_mesh().index() as usize)?;
                    let row = ((edit.target.local() as usize) < mesh.primitives.len())
                        .then(|| mesh.primitives.start() + edit.target.local() as usize)?;
                    *mapping = LocalMapping {
                        row,
                        corner_offset,
                        face_offset,
                        ..LocalMapping::EMPTY
                    };
                    Some(row)
                })
                .map_err(TypedStorageBuildError::Control)?
                .ok_or(TypedStorageBuildError::Invariant)?;
            if previous.is_some_and(|old| old >= row) {
                return Err(TypedStorageBuildError::Invariant);
            }
            previous = Some(row);
            validate_local(source, edit, row, control)?;
            let primitive = &source.primitives()[row];
            let local_work = plan_local(primitive, edit, mapping, control)?;
            output_attribute_count = output_attribute_count
                .checked_sub(mapping.source_count)
                .and_then(|count| count.checked_add(mapping.output_count))
                .ok_or_else(overflow)?;
            if mapping_changed(edit, *mapping) {
                if reconstructed_primitive_count == 0 {
                    first_reconstructed = index;
                }
                reconstructed_primitive_count = reconstructed_primitive_count
                    .checked_add(1)
                    .ok_or_else(overflow)?;
                work = work.checked_add(local_work).ok_or_else(overflow)?;
                capacity::<StoredAttribute, C::Error>(mapping.primary_output_count)?;
                capacity::<u8, C::Error>(mapping.primary_name_bytes)?;
                if mapping.project_secondary
                    && let Some(secondary) = primitive.secondary()
                {
                    capacity::<StoredAttribute, C::Error>(secondary.as_ref().attributes().len())?;
                }
            }
            if let Some(o) = edit.origins {
                corner_offset = corner_offset
                    .checked_add(o.triangles.len().checked_mul(3).ok_or_else(overflow)?)
                    .ok_or_else(overflow)?;
                face_offset = face_offset
                    .checked_add(o.face_offsets.len())
                    .ok_or_else(overflow)?;
            }
        }
        u32::try_from(output_attribute_count).map_err(|_| overflow())?;
        let full_replacement = reconstructed_primitive_count == source.primitives().len();
        let row_capacity = if reconstructed_primitive_count <= 1 {
            None
        } else if full_replacement {
            Some(capacity::<SharedOutputStorage<StoredPrimitive>, C::Error>(
                reconstructed_primitive_count,
            )?)
        } else {
            Some(capacity::<PrimitiveRowChange, C::Error>(
                reconstructed_primitive_count,
            )?)
        };
        if row_capacity.is_some() {
            // A complete replacement needs only its final owner table. A strict subset
            // inspects selections, pushes changed records and applies reversible swaps.
            work = work
                .checked_add(u64::try_from(reconstructed_primitive_count).map_err(|_| overflow())?)
                .ok_or_else(overflow)?;
            if !full_replacement {
                for count in [rows.len(), reconstructed_primitive_count] {
                    work = work
                        .checked_add(u64::try_from(count).map_err(|_| overflow())?)
                        .ok_or_else(overflow)?;
                }
            }
        }
        Ok(Self {
            source,
            rows,
            row_capacity,
            reconstructed_primitive_count,
            first_reconstructed,
            work,
        })
    }

    /// Sparse batch work includes retention and one preterminal swap per changed row.
    /// Unchanged, single and complete replacements include retention only.
    pub(in crate::canonical_scene::store) const fn work(self) -> u64 {
        self.work
    }

    pub(in crate::canonical_scene::store) const fn reconstructed_primitive_count(self) -> usize {
        self.reconstructed_primitive_count
    }
    pub(in crate::canonical_scene::store) const fn source_geometry(self) -> &'a GeometryStorage {
        self.source
    }
    pub(in crate::canonical_scene::store) const fn len(self) -> usize {
        self.rows.len()
    }
    pub(in crate::canonical_scene::store) fn replacement(
        self,
        index: usize,
    ) -> Option<&'a SceneGeometryReplacement<'a>> {
        self.rows.get(index).map(|row| &row.replacement)
    }
    pub(in crate::canonical_scene::store) fn mapping(self, index: usize) -> LocalMapping {
        self.rows[index].mapping
    }
    pub(in crate::canonical_scene::store) fn changed(self, index: usize) -> bool {
        let row = &self.rows[index];
        mapping_changed(&row.replacement, row.mapping)
    }

    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<GeometryChanges, StoreRuntimeError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        if self.reconstructed_primitive_count == 0 {
            return Ok(GeometryChanges::Unchanged);
        }
        if self.reconstructed_primitive_count == 1 {
            let index = self.first_reconstructed;
            let row = self.mapping(index).row;
            let primitive = retain_primitive(self, index, storage)?;
            let stats = self
                .source
                .primitives()
                .stats()
                .with_replaced(&self.source.primitives()[row], primitive.as_ref())
                .ok_or_else(|| map_build(overflow()))?;
            return Ok(GeometryChanges::Single {
                row,
                primitive,
                stats,
            });
        }
        let capacity = self
            .row_capacity
            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        if self.reconstructed_primitive_count == self.source.primitives().len() {
            let (rows, stats) = storage
                .build_inline_prepared::<_, _, std::convert::Infallible, 1>(
                    [capacity],
                    0,
                    0,
                    |storage| {
                        let mut builder =
                            PrimitiveTableBuilder::allocate(capacity).map_err(map_build)?;
                        // Strict source ordering and complete coverage place every changed
                        // owner directly at its final ordinal; no row index or sibling copy.
                        for index in 0..self.len() {
                            let primitive = retain_primitive(self, index, storage)?;
                            builder
                                .push(primitive, capacity, storage.execution())
                                .map_err(map_build)?;
                        }
                        builder.finish(capacity).map_err(map_build)
                    },
                    |(rows, stats, bytes), _| Ok(((rows, stats), bytes)),
                )
                .map_err(StoreOutputStorageBuildError::into_runtime)?;
            return Ok(GeometryChanges::Bulk(PrimitiveTable::new(rows, stats)));
        }
        let mut stats = self.source.primitives().stats();
        let rows = storage
            .build_inline_prepared::<_, _, std::convert::Infallible, 1>(
                [capacity],
                0,
                0,
                |storage| {
                    let mut rows = allocate(capacity).map_err(map_build)?;
                    for (index, selection) in self.rows.iter().enumerate() {
                        let changed = storage.execution().run_unit(|| {
                            mapping_changed(&selection.replacement, selection.mapping)
                        })?;
                        if !changed {
                            continue;
                        }
                        let row = selection.mapping.row;
                        let primitive = retain_primitive(self, index, storage)?;
                        stats = stats
                            .with_replaced(&self.source.primitives()[row], primitive.as_ref())
                            .ok_or_else(|| map_build(overflow()))?;
                        push(
                            &mut rows,
                            capacity,
                            PrimitiveRowChange { row, primitive },
                            storage.execution(),
                        )
                        .map_err(map_build)?;
                    }
                    let bytes = finish(&rows, capacity).map_err(map_build)?;
                    Ok((rows, bytes))
                },
                |prepared, _| Ok(prepared),
            )
            .map_err(StoreOutputStorageBuildError::into_runtime)?;
        Ok(GeometryChanges::Batch { rows, stats })
    }

    pub(in crate::canonical_scene::store) fn contains_output_attribute(
        self,
        primitive: u32,
        local: u32,
    ) -> bool {
        let index = self
            .rows
            .partition_point(|row| row.mapping.row < primitive as usize);
        match self
            .rows
            .get(index)
            .filter(|row| row.mapping.row == primitive as usize)
        {
            Some(row) => (local as usize) < row.mapping.output_count,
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
            .rows
            .partition_point(|row| row.mapping.row < primitive as usize);
        let Some(row) = self
            .rows
            .get(index)
            .filter(|row| row.mapping.row == primitive as usize)
        else {
            return Some(local);
        };
        let m = row.mapping;
        let edit = &row.replacement;
        if m.normal == Some(local) && edit.normals.is_some() {
            return m.output_normal;
        }
        if m.tangent == Some(local) && (edit.tangents.is_some() || edit.remove_tangents) {
            return if edit.tangents.is_some() {
                m.output_tangent
            } else {
                None
            };
        }
        let removed_before =
            usize::from(edit.normals.is_some() && m.normal.is_some_and(|index| index < local))
                + usize::from(
                    (edit.tangents.is_some() || edit.remove_tangents)
                        && m.tangent.is_some_and(|index| index < local),
                );
        let mut output = (local as usize).checked_sub(removed_before)?;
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
        (output < m.output_count)
            .then(|| u32::try_from(output).ok())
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
    fn new(source: &'a [StoredAttribute], edit: &SceneGeometryReplacement<'a>) -> Self {
        let mut source = source.iter();
        let current = source.next();
        Self {
            source,
            current,
            normal: edit.normals.map(|values| (edit.normal_domain, values)),
            tangent: edit.tangents,
            remove_normals: edit.normals.is_some(),
            remove_tangents: edit.remove_tangents || edit.tangents.is_some(),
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

fn mapping_changed(edit: &SceneGeometryReplacement<'_>, mapping: LocalMapping) -> bool {
    edit.origins.is_some()
        || edit.normals.is_some()
        || edit.tangents.is_some()
        || edit.remove_tangents && mapping.tangent.is_some()
}

fn plan_local<C: TypedStorageBuildControl>(
    source: &StoredPrimitive,
    edit: &SceneGeometryReplacement<'_>,
    mapping: &mut LocalMapping,
    control: &mut C,
) -> EditResult<u64, C::Error> {
    let primary = source.primary();
    let attributes = primary.attributes();
    mapping.source_count = source.attributes().len();
    for (local, attribute) in attributes.iter().enumerate() {
        control
            .run_unit(|| record_dependency(attribute, local, edit, mapping))
            .map_err(TypedStorageBuildError::Control)??;
    }
    let changed = mapping_changed(edit, *mapping);
    let mut payload_work = 0_u64;
    for output in AttributeOutputs::new(attributes, edit) {
        let index = u32::try_from(mapping.output_count).map_err(|_| overflow())?;
        control
            .run_unit(|| -> EditResult<(), C::Error> {
                mapping.output_count = mapping.output_count.checked_add(1).ok_or_else(overflow)?;
                match output {
                    AttributeOutput::Normal(_, _) => mapping.output_normal = Some(index),
                    AttributeOutput::Tangent(_) => mapping.output_tangent = Some(index),
                    AttributeOutput::Source(attribute) => {
                        if changed {
                            for name in attribute_names(attribute).into_iter().flatten() {
                                plan_name(primary, name, &mut mapping.primary_name_bytes)?;
                            }
                        }
                        match attribute.semantic {
                            Semantic::Normal if mapping.output_normal.is_none() => {
                                mapping.output_normal = Some(index);
                            }
                            Semantic::Tangent if mapping.output_tangent.is_none() => {
                                mapping.output_tangent = Some(index);
                            }
                            _ => {}
                        }
                    }
                }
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
    }
    mapping.primary_output_count = mapping.output_count;
    let mut written_attributes = mapping.primary_output_count;
    if let Some(secondary) = source.secondary() {
        let attributes = secondary.as_ref().attributes();
        mapping.output_count = mapping
            .output_count
            .checked_add(attributes.len())
            .ok_or_else(overflow)?;
        if edit.origins.is_some() {
            for attribute in attributes {
                let origins = control
                    .run_unit(|| projection_origins(attribute, edit))
                    .map_err(TypedStorageBuildError::Control)?;
                if let Some(origins) = origins {
                    mapping.project_secondary = true;
                    payload_work = payload_work
                        .checked_add(
                            PayloadProjection::try_new(attribute, origins, control)?
                                .retention_work::<C::Error>()?,
                        )
                        .ok_or_else(overflow)?;
                }
            }
            if mapping.project_secondary {
                written_attributes = written_attributes
                    .checked_add(attributes.len())
                    .ok_or_else(overflow)?;
            }
        }
    }
    u32::try_from(mapping.output_count).map_err(|_| overflow())?;
    if !changed {
        return Ok(0);
    }
    if let Some(origins) = edit.origins {
        let count = origins
            .triangles
            .len()
            .checked_mul(3)
            .ok_or_else(overflow)?;
        payload_work = payload_work
            .checked_add(u64::try_from(count).map_err(|_| overflow())?)
            .ok_or_else(overflow)?;
    }
    let copied_name_bytes = if mapping.primary_name_bytes == primary.names().len() {
        0
    } else {
        mapping.primary_name_bytes
    };
    [written_attributes, copied_name_bytes, 1]
        .into_iter()
        .try_fold(payload_work, |work, count| {
            work.checked_add(u64::try_from(count).map_err(|_| overflow())?)
                .ok_or_else(overflow)
        })
}

fn record_dependency<E>(
    attribute: &StoredAttribute,
    index: usize,
    edit: &SceneGeometryReplacement<'_>,
    mapping: &mut LocalMapping,
) -> EditResult<(), E> {
    let index = u32::try_from(index).map_err(|_| overflow())?;
    let duplicate = match attribute.semantic {
        Semantic::Normal if edit.normals.is_some() || attribute.domain == edit.normal_domain => {
            mapping.normal.replace(index).is_some() && edit.normals.is_some()
        }
        Semantic::Tangent => {
            mapping.tangent.replace(index).is_some()
                && (edit.tangents.is_some() || edit.remove_tangents)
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

fn plan_name<E>(
    source: &StoredAttributeBlock,
    name: TextRange,
    bytes: &mut usize,
) -> EditResult<(), E> {
    let name = name
        .0
        .get(source.names())
        .ok_or(TypedStorageBuildError::Invariant)?;
    *bytes = bytes.checked_add(name.len()).ok_or_else(overflow)?;
    Ok(())
}

fn projection_origins<'a>(
    attribute: &StoredAttribute,
    edit: &SceneGeometryReplacement<'a>,
) -> Option<SceneTriangleOrigins<'a>> {
    edit.origins.filter(|_| {
        matches!(
            attribute.domain,
            AttributeDomain::Corner | AttributeDomain::Face
        )
    })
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
            .field("targets", &self.len())
            .field("work", &self.work)
            .finish_non_exhaustive()
    }
}
