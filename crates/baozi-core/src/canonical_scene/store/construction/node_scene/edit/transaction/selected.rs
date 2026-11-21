//! Bind the source-qualified geometry selection and map its concrete planning failures.

#[cfg(test)]
mod tests;

use super::*;
use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometrySelectionPlan, GeometrySelectionPlanError,
};

pub use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometryFieldEffects, SceneGeometryPlanStorage, SceneGeometryReplacement,
    SceneTriangleOriginBuffers, SceneTriangleOrigins,
};
pub(in crate::canonical_scene::store) use crate::canonical_scene::store::typed_storage::edit::selected::SceneGeometryPlanScratch;

pub(super) fn plan<'a, O, PP, U, D>(
    input: &'a ValidatedScene,
    scratch: SceneGeometryPlanScratch<'a>,
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
) -> Result<BoundSelectedGeometryEdit<'a>, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let source = input.as_node_scene();
    let geometry = GeometrySelectionPlan::try_new_for_output(
        source.read_geometry(),
        source.read_deformation(),
        input.generation(),
        scratch,
        execution,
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
