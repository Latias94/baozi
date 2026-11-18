//! Source qualification for selected geometry replacements.

#[cfg(test)]
mod tests;

use super::*;
use crate::attribute::AttributeSemanticKind as Kind;
use crate::canonical_scene::store::typed_storage::StoredAttributePayload as Payload;
use crate::canonical_scene::store::typed_storage::StoredAttributeSemantic as Semantic;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;

pub use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometryFieldEffects, SceneGeometryPlanScratch, SceneGeometryPlanStorage,
    SceneGeometryReplacement, SceneTriangleOrigins,
};

pub(super) fn plan<'a, 'input: 'a, D, C: TypedStorageBuildControl<Error = StoreRuntimeError<D>>>(
    input: &'a ValidatedScene,
    scratch: SceneGeometryPlanScratch<'a, 'input>,
    control: &mut C,
) -> Result<BoundSelectedGeometryEdit<'a>, SceneEditRejection<D>> {
    if scratch.len() == 0 {
        return Err(SceneEditCompileError::InvalidTarget.into());
    }
    let source = input.as_node_scene();
    for replacement in scratch.replacements() {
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
    let geometry = GeometrySelectionPlan::try_new(source.read_geometry(), scratch, control)
        .map_err(map_build)?;
    BoundSelectedGeometryEdit::try_new(source, geometry, &mut || {
        control
            .run_unit(|| ())
            .map_err(NodeSceneEditPlanError::from)
    })
    .map_err(map_plan)
}
