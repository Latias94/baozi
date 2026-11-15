//! Selected request inspection and concrete per-target evidence rows.

#[cfg(test)]
mod tests;

use super::*;
use crate::attribute::AttributeSemanticKind as Kind;
use crate::canonical_scene::store::typed_storage::StoredAttributePayload as Payload;
use crate::canonical_scene::store::typed_storage::StoredAttributeSemantic as Semantic;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

pub use crate::canonical_scene::store::typed_storage::edit::selected::{
    SceneGeometryPlanScratch, SceneGeometryPlanStorage, SceneGeometryReplacement,
    SceneTriangleOrigins,
};

pub(super) fn plan<'a, D, C: TypedStorageBuildControl<Error = StoreRuntimeError<D>>>(
    input: &'a ValidatedScene,
    replacements: &'a [SceneGeometryReplacement<'a>],
    scratch: SceneGeometryPlanScratch<'a>,
    control: &mut C,
) -> Result<(EditStoragePlan<'a>, BoundPendingNodeSceneEdit<'a>), SceneEditRejection<D>> {
    if replacements.is_empty() {
        return Err(SceneEditCompileError::InvalidTarget.into());
    }
    let (corners, faces) = checked_counts(replacements, control)?;
    u32::try_from(corners).map_err(|_| SceneEditCompileError::SizeOverflow)?;
    u32::try_from(faces).map_err(|_| SceneEditCompileError::SizeOverflow)?;
    let source = input.as_node_scene();
    for replacement in replacements {
        control
            .run_unit(|| input.primitive(replacement.target))?
            .map_err(|_| SceneEditCompileError::InvalidTarget)?;
        let target = control
            .run_unit(|| {
                let mesh = source
                    .read_geometry()
                    .logical_meshes()
                    .get(replacement.target.logical_mesh().index() as usize)?;
                mesh.primitives
                    .start()
                    .checked_add(replacement.target.local() as usize)
            })?
            .ok_or(SceneEditCompileError::InvalidTarget)?;
        if replacement.normals.is_none()
            && replacement.tangents.is_none()
            && !replacement.remove_tangents
        {
            continue;
        }
        check_morph_dependencies(
            source.read_deformation(),
            source.read_geometry(),
            target,
            |semantic| match semantic {
                crate::deform::MorphDeltaSemantic::Position => false,
                crate::deform::MorphDeltaSemantic::Normal => {
                    replacement.normals.is_some() || replacement.tangents.is_some()
                }
                crate::deform::MorphDeltaSemantic::Tangent => {
                    replacement.normals.is_some()
                        || replacement.tangents.is_some()
                        || replacement.remove_tangents
                }
            },
            control,
        )?;
        let primitive = source
            .read_geometry()
            .primitives()
            .get(target)
            .ok_or(SceneEditCompileError::InvalidSource)?;
        let attributes = primitive.primary().attributes();
        for attribute in attributes {
            if control.run_unit(|| {
                replacement.normals.is_some()
                    && replacement.tangents.is_none()
                    && !replacement.remove_tangents
                    && attribute.semantic == Semantic::Tangent
            })? {
                return Err(SceneEditRejection::TangentDependency);
            }
            let wide = control.run_unit(|| {
                matches!(
                    attribute.payload.as_ref(),
                    Payload::DenseF64(_) | Payload::SparseF64 { .. }
                )
            })?;
            let normal_dependency =
                matches!(attribute.semantic, Semantic::Position | Semantic::Normal);
            let tangent_dependency =
                matches!(attribute.semantic, Semantic::Position | Semantic::Tangent)
                    || attribute.semantic == Semantic::Normal
                        && replacement.normals.is_none()
                        && attribute.domain == replacement.normal_domain;
            if wide
                && (normal_dependency && replacement.normals.is_some_and(|v| !v.is_f64())
                    || tangent_dependency && replacement.tangents.is_some_and(|v| !v.is_f64()))
            {
                return Err(SceneEditRejection::PrecisionLoss {
                    semantic: match attribute.semantic {
                        Semantic::Position => Kind::Position,
                        Semantic::Normal => Kind::Normal,
                        Semantic::Tangent => Kind::Tangent,
                        _ => Kind::Texcoord,
                    },
                });
            }
        }
        let uv = if replacement.tangents.is_some() {
            control.run_unit(|| {
                let secondary = primitive.secondary()?.as_ref();
                let attributes = secondary.attributes();
                let index = attributes
                    .binary_search_by(|attribute| match attribute.semantic {
                        Semantic::Texcoord(set) => (set, attribute.domain)
                            .cmp(&(replacement.uv_set, replacement.uv_domain)),
                        _ => std::cmp::Ordering::Greater,
                    })
                    .ok()?;
                attributes.get(index)
            })?
        } else {
            None
        };
        if replacement.tangents.is_some_and(|values| !values.is_f64())
            && uv.is_some_and(|attribute| {
                matches!(
                    attribute.payload.as_ref(),
                    Payload::DenseF64(_) | Payload::SparseF64 { .. }
                )
            })
        {
            return Err(SceneEditRejection::PrecisionLoss {
                semantic: Kind::Texcoord,
            });
        }
        if replacement.normals.is_some_and(VectorValues::is_f64)
            && replacement.tangents.is_some_and(|v| !v.is_f64())
        {
            return Err(SceneEditRejection::PrecisionLoss {
                semantic: Kind::Normal,
            });
        }
        if replacement.tangents.is_some() {
            let has_normal = replacement.normals.is_some()
                || attributes.iter().any(|a| {
                    a.semantic == Semantic::Normal && a.domain == replacement.normal_domain
                });
            let has_uv = uv.is_some_and(|attribute| attribute.lanes == 2);
            if !has_normal || !has_uv {
                return Err(SceneEditCompileError::InvalidSource.into());
            }
        }
    }
    let geometry =
        GeometrySelectionPlan::try_new(source.read_geometry(), replacements, scratch, control)
            .map_err(map_build)?;
    let pending = BoundPendingNodeSceneEdit::try_selected_geometry(source, geometry, &mut || {
        control
            .run_unit(|| ())
            .map_err(NodeSceneEditPlanError::from)
    })
    .map_err(map_plan)?;
    Ok((EditStoragePlan::Selection(geometry), pending))
}

fn checked_counts<D, C: TypedStorageBuildControl<Error = StoreRuntimeError<D>>>(
    replacements: &[SceneGeometryReplacement<'_>],
    control: &mut C,
) -> Result<(usize, usize), SceneEditRejection<D>> {
    let mut counts = (0_usize, 0_usize);
    for replacement in replacements {
        counts = control
            .run_unit(|| match replacement.origins {
                Some(origins) => Some((
                    counts
                        .0
                        .checked_add(origins.triangles.len().checked_mul(3)?)?,
                    counts.1.checked_add(origins.face_offsets.len())?,
                )),
                None => Some(counts),
            })?
            .ok_or(SceneEditCompileError::SizeOverflow)?;
    }
    Ok(counts)
}

/// The immutable mapping carries the prefix totals without rescanning the selection.
pub(super) fn evidence_counts(plan: GeometrySelectionPlan<'_>) -> Option<(usize, usize)> {
    let last = plan.edits().len().checked_sub(1)?;
    let mapping = plan.mapping(last);
    let origins = plan.edits()[last].origins;
    let corner_tail = origins.map_or(Some(0), |origins| origins.triangles.len().checked_mul(3))?;
    let face_tail = origins.map_or(0, |origins| origins.face_offsets.len());
    Some((
        mapping.corner_offset.checked_add(corner_tail)?,
        mapping.face_offset.checked_add(face_tail)?,
    ))
}

/// All coordinates and ranges come from the checked source plan, with no packed scalars.
pub(super) struct SceneGeometryTargetRow {
    pub(super) input_target: PrimitiveId,
    pub(super) vertex_count: u32,
    pub(super) source_corner_count: u32,
    pub(super) source_face_count: u32,
    pub(super) output_corner_count: u32,
    pub(super) output_face_count: u32,
    pub(super) normal_attribute_local: Option<u32>,
    pub(super) tangent_attribute_local: Option<u32>,
    pub(super) changed: bool,
    pub(super) removed_tangent: bool,
    pub(super) replaced_normal: bool,
    pub(super) replaced_tangent: bool,
    pub(super) smooth: bool,
    pub(super) corner_range: Option<std::ops::Range<usize>>,
    pub(super) face_range: Option<std::ops::Range<usize>>,
}

pub(super) fn target_row(
    plan: GeometrySelectionPlan<'_>,
    index: usize,
) -> Option<SceneGeometryTargetRow> {
    let edit = plan.edits().get(index)?;
    let mapping = plan.mapping(index);
    let primitive = plan.source_geometry().primitives().get(mapping.row)?;
    let (output_corner_count, output_face_count, corner_range, face_range) =
        if let Some(origins) = edit.origins {
            let corners = origins.triangles.len().checked_mul(3)?;
            (
                u32::try_from(corners).ok()?,
                u32::try_from(origins.triangles.len()).ok()?,
                Some(mapping.corner_offset..mapping.corner_offset.checked_add(corners)?),
                Some(
                    mapping.face_offset
                        ..mapping
                            .face_offset
                            .checked_add(origins.face_offsets.len())?,
                ),
            )
        } else {
            (primitive.corner_count, primitive.face_count, None, None)
        };
    Some(SceneGeometryTargetRow {
        input_target: edit.target,
        vertex_count: primitive.vertex_count,
        source_corner_count: primitive.corner_count,
        source_face_count: primitive.face_count,
        output_corner_count,
        output_face_count,
        normal_attribute_local: if edit.normals.is_some() {
            Some(mapping.output_normal?)
        } else {
            None
        },
        tangent_attribute_local: if edit.tangents.is_some() {
            Some(mapping.output_tangent?)
        } else {
            None
        },
        changed: plan.changed(index),
        removed_tangent: edit.remove_tangents
            && mapping.tangent.is_some()
            && edit.tangents.is_none(),
        replaced_normal: edit.normals.is_some() && mapping.normal.is_some(),
        replaced_tangent: edit.tangents.is_some() && mapping.tangent.is_some(),
        smooth: edit.smooth,
        corner_range,
        face_range,
    })
}
