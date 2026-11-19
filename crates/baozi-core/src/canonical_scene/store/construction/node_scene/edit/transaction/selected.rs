//! Bind the source-qualified geometry selection and map its concrete planning failures.

#[cfg(test)]
mod tests;

use super::*;
use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometrySelectionPlan, GeometrySelectionPlanError,
};

pub use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometryFieldEffects, SceneGeometryPlanStorage, SceneGeometryReplacement, SceneTriangleOrigins,
};
pub(in crate::canonical_scene::store) use crate::canonical_scene::store::typed_storage::edit::selected::SceneGeometryPlanScratch;

pub(super) fn plan<
    'a,
    'input: 'a,
    D: Copy,
    C: TypedStorageBuildControl<Error = StoreRuntimeError<D>>,
>(
    input: &'a ValidatedScene,
    scratch: SceneGeometryPlanScratch<'a, 'input>,
    control: &mut C,
) -> Result<BoundSelectedGeometryEdit<'a, 'input>, SceneEditRejection<D>> {
    let source = input.as_node_scene();
    let geometry = GeometrySelectionPlan::try_new(
        source.read_geometry(),
        source.read_deformation(),
        input.generation(),
        scratch,
        control,
    )
    .map_err(|error| match error {
        GeometrySelectionPlanError::Build(error) => SceneEditRejection::Runtime(map_build(error)),
        GeometrySelectionPlanError::InvalidTarget => SceneEditCompileError::InvalidTarget.into(),
        GeometrySelectionPlanError::InvalidSource => SceneEditCompileError::InvalidSource.into(),
        GeometrySelectionPlanError::TangentDependency => SceneEditRejection::TangentDependency,
        GeometrySelectionPlanError::PrecisionLoss { semantic } => {
            SceneEditRejection::PrecisionLoss { semantic }
        }
        GeometrySelectionPlanError::MorphDependency { semantic } => {
            SceneEditRejection::MorphDependency { semantic }
        }
    })?;
    Ok(BoundSelectedGeometryEdit {
        input: source,
        geometry,
    })
}
