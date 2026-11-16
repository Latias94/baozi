//! Builds both appearance fields inside one source-bound pending output.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::canonical_scene::store::typed_storage::appearance::build::AppearanceStorageBuildError;
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::appearance::{
    AppearanceAuthoringFailure, AppearanceAuthoringSemanticError, AppearanceStorage,
};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_appearance<O, PP, U, D>(
    storage: &mut StoreOutputStorage<'_, '_, O, PP, U, D>,
    construction: AppearanceConstruction<'_>,
) -> Result<AppearanceStorage, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let shape = construction.storage_plan();
    let plan_error = StoreRuntimeError::<D>::Plan;
    let [images, samplers, textures, bindings, materials] =
        shape.rows_capacities().map_err(plan_error)?;
    let [image_bytes, text] = shape.payload_capacities().map_err(plan_error)?;
    let work = shape
        .rows_work()
        .map_err(plan_error)?
        .checked_add(shape.payload_work().map_err(plan_error)?)
        .ok_or_else(|| plan_error(StorePlanError::SizeOverflow))?;
    let name_bytes = u64::try_from(shape.name_bytes())
        .map_err(|_| StoreRuntimeError::<D>::AccountingOverflow)?;
    let appearance = storage
        .build_inline(
            [
                images,
                samplers,
                textures,
                bindings,
                materials,
                image_bytes,
                text,
            ],
            work,
            name_bytes,
            |control| {
                let (rows, row_bytes) = construction
                    .build_rows(&mut *control)
                    .map_err(map_appearance_build)?;
                let (payloads, payload_bytes) = construction
                    .build_payloads(control)
                    .map_err(map_appearance_build)?;
                let bytes = row_bytes
                    .checked_add(payload_bytes)
                    .ok_or(StoreRuntimeError::AccountingOverflow)?;
                Ok((AppearanceStorage { rows, payloads }, bytes))
            },
        )
        .map_err(map_rejection)?;
    Ok(appearance)
}

fn map_appearance_build<D>(
    error: AppearanceStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<AppearanceAuthoringSemanticError, D> {
    match error {
        AppearanceStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        AppearanceStorageBuildError::Semantic(error) => {
            StoreOutputStorageBuildError::Rejected(error)
        }
    }
}

fn map_rejection<D>(
    error: StoreOutputStorageBuildError<AppearanceAuthoringSemanticError, D>,
) -> NodeSceneConstructionRejection<StoreRuntimeError<D>>
where
    D: Copy + Debug + Send + Sync + 'static,
{
    match error {
        StoreOutputStorageBuildError::Runtime(error) => {
            NodeSceneConstructionRejection::Materialization(error)
        }
        StoreOutputStorageBuildError::Rejected(error) => {
            NodeSceneConstructionRejection::AppearanceAuthoring(
                AppearanceAuthoringFailure::Semantic(error),
            )
        }
    }
}
