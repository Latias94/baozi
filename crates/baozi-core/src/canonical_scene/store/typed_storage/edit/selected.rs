//! A source-bound selection, qualified and mapped once before privately owned geometry writes.

#[cfg(test)]
pub(super) mod tests;

mod storage;
pub(in crate::canonical_scene::store) use storage::SceneGeometryPlanScratch;
pub use storage::SceneGeometryPlanStorage;

mod writer;
use writer::retain_fields;

const GENERATED_VECTORS_PER_ACTION: usize = 8;

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStorage, StoreOutputExecution, StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

use crate::attribute::{AttributeDomain, AttributeSemanticKind};
use crate::deform::MorphDeltaSemantic;
use crate::geometry::TopologyKind;
use crate::identity::{PrimitiveId, SceneGenerationId};

use super::super::build::{allocate, finish, push};
use super::super::deformation::DeformationStorage;
use super::super::geometry::PrimitiveTableStats;
use super::super::indices::{
    AttributeBlockChanges, GeometryIndexOutOfRange, PrimitiveFieldChanges, StoredAttributeBlock,
};
use super::super::{
    GeometryChanges, PrimitiveRowChange, StoredAttributeSemantic as Semantic, StoredTangentBasis,
    StoredTangentConventions, StoredTangentEncoding,
};
use super::{
    EditResult, GeometryEditBuildError, GeometryStorage, SceneGeneratedVectorBuffer,
    StoredAttribute, StoredAttributePayload as Payload, StoredPrimitive, TypedStorageBuildControl,
    TypedStorageBuildError, capacity, overflow,
};

/// Exact source-corner triples and source-face prefix offsets. Strip/fan assembly is not rotated.
#[derive(Debug, Clone, Copy)]
pub struct SceneTriangleOrigins<'a> {
    pub triangles: &'a [[u32; 3]],
    pub face_offsets: &'a [u32],
}

/// Primitive-local provisional output. Only the common transaction can resolve its source rows.
pub struct SceneGeometryReplacement {
    pub target: PrimitiveId,
    pub origins: Option<SceneTriangleOriginBuffers>,
    pub normals: Option<SceneGeneratedVectorBuffer<3>>,
    pub tangents: Option<SceneGeneratedVectorBuffer<4>>,
    pub remove_tangents: bool,
    /// Generated Normal domain (Vertex, Corner or output Face) when `normals` is present.
    /// Otherwise selects the authored Normal dependency for tangent generation.
    pub normal_domain: AttributeDomain,
    pub uv_set: u32,
    pub uv_domain: AttributeDomain,
}

pub struct SceneTriangleOriginBuffers {
    pub triangles: RetainedStorage<Vec<[u32; 3]>>,
    pub face_offsets: RetainedStorage<Vec<u32>>,
}

impl SceneTriangleOriginBuffers {
    pub fn view(&self) -> SceneTriangleOrigins<'_> {
        SceneTriangleOrigins {
            triangles: self.triangles.as_ref(),
            face_offsets: self.face_offsets.as_ref(),
        }
    }
}

impl SceneGeometryReplacement {
    pub const fn new(target: PrimitiveId) -> Self {
        Self {
            target,
            origins: None,
            normals: None,
            tangents: None,
            remove_tangents: false,
            normal_domain: AttributeDomain::Corner,
            uv_set: 0,
            uv_domain: AttributeDomain::Vertex,
        }
    }

    pub fn origins(&self) -> Option<SceneTriangleOrigins<'_>> {
        self.origins.as_ref().map(SceneTriangleOriginBuffers::view)
    }
}

/// Counts actual field writes and removals in one geometry edit.
/// Each replacement also counts as a write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GeometryFieldEffects {
    pub normal_writes: usize,
    pub normal_replacements: usize,
    pub tangent_writes: usize,
    pub tangent_replacements: usize,
    pub tangent_removals: usize,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct LocalMapping {
    pub row: usize,
    pub output_count: usize,
    pub primary_output_count: usize,
    pub primary_changed: bool,
    pub generated_normal: bool,
    pub generated_tangent: bool,
    pub project_secondary: bool,
    pub normal: Option<u32>,
    pub tangent: Option<u32>,
    pub output_normal: Option<u32>,
    pub output_tangent: Option<u32>,
}

impl LocalMapping {
    pub(super) const EMPTY: Self = Self {
        row: 0,
        output_count: 0,
        primary_output_count: 0,
        primary_changed: false,
        generated_normal: false,
        generated_tangent: false,
        project_secondary: false,
        normal: None,
        tangent: None,
        output_normal: None,
        output_tangent: None,
    };
}

pub(in crate::canonical_scene::store) struct SelectionRow {
    replacement: SceneGeometryReplacement,
    mapping: LocalMapping,
}

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum GeometrySelectionPlanError<E> {
    Build(TypedStorageBuildError<E>),
    InvalidTarget,
    InvalidSource,
    TangentDependency,
    PrecisionLoss { semantic: AttributeSemanticKind },
    MorphDependency { semantic: MorphDeltaSemantic },
}

impl<E> From<TypedStorageBuildError<E>> for GeometrySelectionPlanError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Build(error)
    }
}

#[cfg(test)]
impl SelectionRow {
    pub(in crate::canonical_scene::store) fn for_test(
        replacement: SceneGeometryReplacement,
    ) -> Self {
        Self {
            replacement,
            mapping: LocalMapping::EMPTY,
        }
    }
}

/// No per-target GeometryStorage, whole-Scene intermediate, or per-target full-source plan exists.
pub(in crate::canonical_scene::store) struct GeometrySelectionPlan<'a> {
    source: &'a GeometryStorage,
    rows: &'a mut [SelectionRow],
    stats: PrimitiveTableStats,
    row_capacity: Option<CapacityPlan>,
    reconstructed_primitive_count: usize,
    first_reconstructed: usize,
    field_effects: GeometryFieldEffects,
    remap_count: usize,
}

impl<'a> GeometrySelectionPlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new_for_output<O, PP, U, D>(
        source: &'a GeometryStorage,
        deformation: &DeformationStorage,
        generation: SceneGenerationId,
        scratch: SceneGeometryPlanScratch<'a>,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    ) -> Result<Self, GeometrySelectionPlanError<StoreRuntimeError<D>>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        Self::try_new_with_remap_check(
            source,
            deformation,
            generation,
            scratch,
            execution,
            |execution, origins| {
                execution.validate_scratch_vec(&origins.triangles)?;
                execution.validate_scratch_vec(&origins.face_offsets)
            },
        )
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a GeometryStorage,
        deformation: &DeformationStorage,
        generation: SceneGenerationId,
        scratch: SceneGeometryPlanScratch<'a>,
        control: &mut C,
    ) -> Result<Self, GeometrySelectionPlanError<C::Error>> {
        Self::try_new_with_remap_check(source, deformation, generation, scratch, control, |_, _| {
            Ok(())
        })
    }

    fn try_new_with_remap_check<C: TypedStorageBuildControl>(
        source: &'a GeometryStorage,
        deformation: &DeformationStorage,
        generation: SceneGenerationId,
        scratch: SceneGeometryPlanScratch<'a>,
        control: &mut C,
        check_remap: impl Fn(&mut C, &SceneTriangleOriginBuffers) -> Result<(), C::Error>,
    ) -> Result<Self, GeometrySelectionPlanError<C::Error>> {
        let rows = scratch.into_rows();
        let has_morph_targets = !deformation.morph_targets.is_empty();
        let mut previous = None;
        let mut remap_count = 0_usize;
        let mut field_effects = GeometryFieldEffects::default();
        let mut stats = source.primitives().stats();
        let mut reconstructed_primitive_count = 0_usize;
        let mut first_reconstructed = 0;
        for (index, selection) in rows.iter_mut().enumerate() {
            let edit = &selection.replacement;
            let mapping = &mut selection.mapping;
            let (row, primitive) = control
                .run_unit(|| {
                    if edit.target.generation() != generation {
                        return Err(GeometrySelectionPlanError::InvalidTarget);
                    }
                    let mesh = source
                        .logical_meshes()
                        .get(edit.target.logical_mesh().index() as usize)
                        .ok_or(GeometrySelectionPlanError::InvalidTarget)?;
                    let local = edit.target.local() as usize;
                    if local >= mesh.primitives.len() {
                        return Err(GeometrySelectionPlanError::InvalidTarget);
                    }
                    let row = mesh
                        .primitives
                        .start()
                        .checked_add(local)
                        .ok_or(GeometrySelectionPlanError::InvalidTarget)?;
                    let primitive = source
                        .primitives()
                        .get(row)
                        .ok_or(GeometrySelectionPlanError::InvalidTarget)?;
                    *mapping = LocalMapping {
                        row,
                        generated_normal: edit.normals.is_some(),
                        generated_tangent: edit.tangents.is_some(),
                        ..LocalMapping::EMPTY
                    };
                    Ok((row, primitive))
                })
                .map_err(TypedStorageBuildError::Control)??;
            let changes_directions =
                edit.normals.is_some() || edit.tangents.is_some() || edit.remove_tangents;
            if changes_directions && has_morph_targets {
                check_morph_dependencies(
                    deformation,
                    source,
                    row,
                    |semantic| match semantic {
                        MorphDeltaSemantic::Position => false,
                        MorphDeltaSemantic::Normal => {
                            edit.normals.is_some() || edit.tangents.is_some()
                        }
                        MorphDeltaSemantic::Tangent => changes_directions,
                    },
                    control,
                )?;
            }
            let remap_fields = edit.origins.is_some();
            let mut duplicate_dependencies = false;
            for (local, attribute) in primitive.spatial_attributes().enumerate() {
                duplicate_dependencies |= control
                    .run_unit(|| {
                        mapping.primary_changed |= remap_fields
                            && matches!(
                                attribute.domain,
                                AttributeDomain::Corner | AttributeDomain::Face
                            );
                        if changes_directions {
                            if edit.normals.is_some()
                                && edit.tangents.is_none()
                                && !edit.remove_tangents
                                && attribute.semantic == Semantic::Tangent
                            {
                                return Err(GeometrySelectionPlanError::TangentDependency);
                            }
                            let wide = matches!(
                                attribute.payload.as_ref(),
                                Payload::DenseF64(_) | Payload::SparseF64 { .. }
                            );
                            let normal_dependency =
                                matches!(attribute.semantic, Semantic::Position | Semantic::Normal);
                            let tangent_dependency = matches!(
                                attribute.semantic,
                                Semantic::Position | Semantic::Tangent
                            ) || attribute.semantic == Semantic::Normal
                                && edit.normals.is_none()
                                && attribute.domain == edit.normal_domain;
                            if wide
                                && (normal_dependency
                                    && edit.normals.as_ref().is_some_and(|v| !v.is_f64())
                                    || tangent_dependency
                                        && edit.tangents.as_ref().is_some_and(|v| !v.is_f64()))
                            {
                                return Err(GeometrySelectionPlanError::PrecisionLoss {
                                    semantic: match attribute.semantic {
                                        Semantic::Position => AttributeSemanticKind::Position,
                                        Semantic::Normal => AttributeSemanticKind::Normal,
                                        Semantic::Tangent => AttributeSemanticKind::Tangent,
                                        _ => AttributeSemanticKind::Texcoord,
                                    },
                                });
                            }
                        }
                        record_dependency::<C::Error>(attribute, local, edit, mapping)
                            .map_err(GeometrySelectionPlanError::Build)
                    })
                    .map_err(TypedStorageBuildError::Control)??;
            }
            if edit.tangents.is_some() {
                let uv = control
                    .run_unit(|| {
                        let secondary = primitive.secondary()?.as_ref();
                        let attributes = secondary.attributes();
                        let index = attributes
                            .binary_search_by(|attribute| match attribute.semantic {
                                Semantic::Texcoord(set) => {
                                    (set, attribute.domain).cmp(&(edit.uv_set, edit.uv_domain))
                                }
                                _ => std::cmp::Ordering::Greater,
                            })
                            .ok()?;
                        attributes.get(index)
                    })
                    .map_err(TypedStorageBuildError::Control)?;
                if edit
                    .tangents
                    .as_ref()
                    .is_some_and(|values| !values.is_f64())
                {
                    if uv.is_some_and(|attribute| {
                        matches!(
                            attribute.payload.as_ref(),
                            Payload::DenseF64(_) | Payload::SparseF64 { .. }
                        )
                    }) {
                        return Err(GeometrySelectionPlanError::PrecisionLoss {
                            semantic: AttributeSemanticKind::Texcoord,
                        });
                    }
                    if edit
                        .normals
                        .as_ref()
                        .is_some_and(SceneGeneratedVectorBuffer::is_f64)
                    {
                        return Err(GeometrySelectionPlanError::PrecisionLoss {
                            semantic: AttributeSemanticKind::Normal,
                        });
                    }
                }
                let has_normal = edit.normals.is_some() || mapping.normal.is_some();
                let has_uv = uv.is_some_and(|attribute| attribute.lanes == 2);
                if !has_normal || !has_uv {
                    return Err(GeometrySelectionPlanError::InvalidSource);
                }
            }
            if previous.is_some_and(|old| old >= row) {
                return Err(TypedStorageBuildError::Invariant.into());
            }
            previous = Some(row);
            if let Some(origins) = &edit.origins {
                check_remap(control, origins).map_err(TypedStorageBuildError::Control)?;
            }
            validate_local(primitive, edit, control)?;
            if duplicate_dependencies {
                return Err(TypedStorageBuildError::Invariant.into());
            }
            plan_local(primitive, edit, mapping, control)?;
            let writes_normal = edit.normals.is_some();
            let writes_tangent = edit.tangents.is_some();
            field_effects.normal_writes += usize::from(writes_normal);
            field_effects.normal_replacements +=
                usize::from(writes_normal && mapping.normal.is_some());
            field_effects.tangent_writes += usize::from(writes_tangent);
            field_effects.tangent_replacements +=
                usize::from(writes_tangent && mapping.tangent.is_some());
            field_effects.tangent_removals +=
                usize::from(!writes_tangent && edit.remove_tangents && mapping.tangent.is_some());
            stats.attribute_count = stats
                .attribute_count
                .checked_sub(primitive.attributes().len())
                .and_then(|count| count.checked_add(mapping.output_count))
                .ok_or_else(overflow)?;
            if remap_fields {
                stats
                    .replace_topology(primitive.topology, TopologyKind::TriangleList)
                    .ok_or_else(overflow)?;
                remap_count += 1;
            }
            if remap_fields || mapping.primary_changed {
                if reconstructed_primitive_count == 0 {
                    first_reconstructed = index;
                }
                reconstructed_primitive_count = reconstructed_primitive_count
                    .checked_add(1)
                    .ok_or_else(overflow)?;
                if mapping.primary_changed {
                    capacity::<StoredAttribute, C::Error>(mapping.primary_output_count)?;
                }
                if mapping.project_secondary
                    && let Some(secondary) = primitive.secondary()
                {
                    capacity::<StoredAttribute, C::Error>(secondary.as_ref().attributes().len())?;
                }
            }
        }
        u32::try_from(stats.attribute_count).map_err(|_| overflow())?;
        let full_replacement = reconstructed_primitive_count == source.primitives().len();
        let row_capacity = if reconstructed_primitive_count <= 1 {
            None
        } else if full_replacement {
            Some(capacity::<PrimitiveFieldChanges, C::Error>(
                reconstructed_primitive_count,
            )?)
        } else {
            Some(capacity::<PrimitiveRowChange, C::Error>(
                reconstructed_primitive_count,
            )?)
        };
        Ok(Self {
            source,
            rows,
            stats,
            row_capacity,
            reconstructed_primitive_count,
            first_reconstructed,
            field_effects,
            remap_count,
        })
    }

    pub(in crate::canonical_scene::store) const fn reconstructed_primitive_count(&self) -> usize {
        self.reconstructed_primitive_count
    }
    pub(in crate::canonical_scene::store) const fn source_geometry(&self) -> &'a GeometryStorage {
        self.source
    }
    pub(in crate::canonical_scene::store) const fn len(&self) -> usize {
        self.rows.len()
    }
    pub(in crate::canonical_scene::store) const fn field_effects(&self) -> GeometryFieldEffects {
        self.field_effects
    }
    pub(in crate::canonical_scene::store) const fn remap_count(&self) -> usize {
        self.remap_count
    }
    pub(in crate::canonical_scene::store) fn replacement_mut(
        &mut self,
        index: usize,
    ) -> &mut SceneGeometryReplacement {
        &mut self.rows[index].replacement
    }
    pub(in crate::canonical_scene::store) fn mapping(&self, index: usize) -> LocalMapping {
        self.rows[index].mapping
    }
    pub(in crate::canonical_scene::store) fn retain<O, PP, U, D>(
        &mut self,
        storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    ) -> Result<GeometryChanges, GeometryEditBuildError<D>>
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
            let fields = retain_fields(self, index, storage)?;
            return Ok(GeometryChanges::Single {
                row,
                fields,
                stats: self.stats,
            });
        }
        let capacity = self
            .row_capacity
            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        if self.reconstructed_primitive_count == self.source.primitives().len() {
            let fields = storage.build_inline::<_, GeometryIndexOutOfRange, 1>(
                [capacity],
                0,
                |storage| {
                    let mut fields = allocate(capacity).map_err(map_build)?;
                    for index in 0..self.len() {
                        let changed = retain_fields(self, index, storage)?;
                        push(&mut fields, capacity, changed, storage.execution())
                            .map_err(map_build)?;
                    }
                    let bytes = finish(&fields, capacity).map_err(map_build)?;
                    Ok((fields, bytes))
                },
            )?;
            return Ok(GeometryChanges::Bulk {
                fields,
                stats: self.stats,
            });
        }
        let rows =
            storage.build_inline::<_, GeometryIndexOutOfRange, 1>([capacity], 0, |storage| {
                let mut rows = allocate(capacity).map_err(map_build)?;
                for index in 0..self.rows.len() {
                    let selection = &self.rows[index];
                    let changed = storage.execution().run_unit(|| {
                        selection.replacement.origins.is_some() || selection.mapping.primary_changed
                    })?;
                    if !changed {
                        continue;
                    }
                    let row = selection.mapping.row;
                    let fields = retain_fields(self, index, storage)?;
                    push(
                        &mut rows,
                        capacity,
                        PrimitiveRowChange { row, fields },
                        storage.execution(),
                    )
                    .map_err(map_build)?;
                }
                let bytes = finish(&rows, capacity).map_err(map_build)?;
                Ok((rows, bytes))
            })?;
        Ok(GeometryChanges::Batch {
            rows,
            stats: self.stats,
        })
    }

    pub(in crate::canonical_scene::store) fn contains_output_attribute(
        &self,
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

    /// Existing slots before this bound keep their metadata owner.
    pub(in crate::canonical_scene::store) fn first_affected_attribute_slot(
        &self,
        index: usize,
    ) -> Option<u32> {
        let row = &self.rows[index];
        let mapping = row.mapping;
        let mut first = None;
        for (changed, old, new) in [
            (
                mapping.generated_normal,
                mapping.normal,
                mapping.output_normal,
            ),
            (
                mapping.generated_tangent || row.replacement.remove_tangents,
                mapping.tangent,
                mapping.output_tangent,
            ),
        ] {
            if changed && old != new {
                first = first.into_iter().chain(old).chain(new).min();
            }
        }
        first.filter(|&local| {
            (local as usize) < self.source.primitives()[mapping.row].attributes().len()
        })
    }

    pub(in crate::canonical_scene::store) fn output_attribute(
        &self,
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
        if m.normal == Some(local) && m.generated_normal {
            return m.output_normal;
        }
        if m.tangent == Some(local) && (m.generated_tangent || edit.remove_tangents) {
            return if m.generated_tangent {
                m.output_tangent
            } else {
                None
            };
        }
        let removed_before =
            usize::from(m.generated_normal && m.normal.is_some_and(|index| index < local))
                + usize::from(
                    (m.generated_tangent || edit.remove_tangents)
                        && m.tangent.is_some_and(|index| index < local),
                );
        let mut output = (local as usize).checked_sub(removed_before)?;
        for added in [
            m.output_normal.filter(|_| m.generated_normal),
            m.output_tangent.filter(|_| m.generated_tangent),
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
    p: &StoredPrimitive,
    edit: &SceneGeometryReplacement,
    control: &mut C,
) -> EditResult<(), C::Error> {
    if let Some(origins) = edit.origins() {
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
    let corners = match edit.origins() {
        Some(o) => o.triangles.len().checked_mul(3).ok_or_else(overflow)?,
        None => p.corner_count as usize,
    };
    u32::try_from(corners).map_err(|_| overflow())?;
    if let Some(values) = &edit.normals {
        let expected = match edit.normal_domain {
            AttributeDomain::Vertex => p.vertex_count as usize,
            AttributeDomain::Corner => corners,
            AttributeDomain::Face => edit
                .origins()
                .map_or(p.face_count as usize, |origins| origins.triangles.len()),
        };
        if values.len() != expected {
            return Err(TypedStorageBuildError::Invariant);
        }
    }
    if edit.tangents.as_ref().is_some_and(|v| v.len() != corners) {
        return Err(TypedStorageBuildError::Invariant);
    }
    Ok(())
}

/// The concrete replacement decision is independent of metadata and origin remapping.
#[derive(Clone, Copy)]
enum AttributeOutput<'a> {
    Source(&'a StoredAttribute),
    Normal(AttributeDomain),
    Tangent,
}

struct AttributeOutputs<'a> {
    source: std::slice::Iter<'a, StoredAttribute>,
    normal: Option<AttributeDomain>,
    tangent: bool,
    remove_normals: bool,
    remove_tangents: bool,
}

impl<'a> AttributeOutputs<'a> {
    fn new(source: &'a [StoredAttribute], edit: &SceneGeometryReplacement) -> Self {
        Self {
            source: source.iter(),
            normal: edit.normals.as_ref().map(|_| edit.normal_domain),
            tangent: edit.tangents.is_some(),
            remove_normals: edit.normals.is_some(),
            remove_tangents: edit.remove_tangents || edit.tangents.is_some(),
        }
    }
}

impl<'a> Iterator for AttributeOutputs<'a> {
    type Item = AttributeOutput<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(domain) = self.normal.take() {
            return Some(AttributeOutput::Normal(domain));
        }
        for attribute in self.source.by_ref() {
            if self.remove_normals && attribute.semantic == Semantic::Normal
                || self.remove_tangents && attribute.semantic == Semantic::Tangent
            {
                continue;
            }
            return Some(AttributeOutput::Source(attribute));
        }
        std::mem::take(&mut self.tangent).then_some(AttributeOutput::Tangent)
    }
}

fn plan_local<C: TypedStorageBuildControl>(
    source: &StoredPrimitive,
    edit: &SceneGeometryReplacement,
    mapping: &mut LocalMapping,
    control: &mut C,
) -> EditResult<(), C::Error> {
    let primary = source.primary();
    let attributes = primary.attributes();
    let removes_tangent =
        (edit.remove_tangents || mapping.generated_tangent) && mapping.tangent.is_some();
    let removed = usize::from(mapping.generated_normal && mapping.normal.is_some())
        + usize::from(removes_tangent);
    let added = usize::from(mapping.generated_normal) + usize::from(mapping.generated_tangent);
    mapping.primary_changed |= added != 0 || removed != 0;
    // Position precedes the primary block in logical order, with generated Normal first
    // in that block and generated Tangent last. Each replaces at most one authored field.
    let has_position = source.position().is_some();
    mapping.primary_output_count = attributes.len() - removed + added;
    mapping.output_count = usize::from(has_position) + mapping.primary_output_count;
    if mapping.generated_normal {
        mapping.output_normal = Some(u32::from(has_position));
    }
    if mapping.generated_tangent {
        mapping.output_tangent =
            Some(u32::try_from(mapping.output_count - 1).map_err(|_| overflow())?);
    }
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
                if origins.is_some() {
                    mapping.project_secondary = true;
                    break;
                }
            }
        }
    }
    u32::try_from(mapping.output_count).map_err(|_| overflow())?;
    Ok(())
}

fn record_dependency<E>(
    attribute: &StoredAttribute,
    index: usize,
    edit: &SceneGeometryReplacement,
    mapping: &mut LocalMapping,
) -> EditResult<bool, E> {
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
    Ok(duplicate)
}

fn check_morph_dependencies<C: TypedStorageBuildControl>(
    deformation: &DeformationStorage,
    geometry: &GeometryStorage,
    target: usize,
    invalidates: impl Fn(MorphDeltaSemantic) -> bool,
    control: &mut C,
) -> Result<(), GeometrySelectionPlanError<C::Error>> {
    let targets = control
        .run_unit(|| {
            deformation
                .primitive(geometry, target)
                .and_then(|primitive| primitive.morph_targets.get(&deformation.morph_targets))
                .ok_or(GeometrySelectionPlanError::InvalidSource)
        })
        .map_err(TypedStorageBuildError::Control)??;
    for target in targets {
        let deltas = control
            .run_unit(|| {
                target
                    .deltas
                    .get(&deformation.morph_deltas)
                    .ok_or(GeometrySelectionPlanError::InvalidSource)
            })
            .map_err(TypedStorageBuildError::Control)??;
        for delta in deltas {
            if control
                .run_unit(|| invalidates(delta.semantic))
                .map_err(TypedStorageBuildError::Control)?
            {
                return Err(GeometrySelectionPlanError::MorphDependency {
                    semantic: delta.semantic,
                });
            }
        }
    }
    Ok(())
}

fn projection_origins<'a>(
    attribute: &StoredAttribute,
    edit: &'a SceneGeometryReplacement,
) -> Option<SceneTriangleOrigins<'a>> {
    edit.origins().filter(|_| {
        matches!(
            attribute.domain,
            AttributeDomain::Corner | AttributeDomain::Face
        )
    })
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
            .finish_non_exhaustive()
    }
}
