//! Retains both actual appearance owners from one source-bound construction.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::canonical_scene::store::typed_storage::appearance::build::AppearanceStorageBuildError;
use crate::canonical_scene::store::typed_storage::appearance::construction::AppearanceConstruction;
use crate::canonical_scene::store::typed_storage::appearance::{
    AppearanceAuthoringFailure, AppearanceAuthoringSemanticError, AppearanceStorage,
};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_appearance<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: AppearanceConstruction<'_>,
) -> Result<AppearanceStorage, SceneConstructionRejection<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    let shape = construction.storage_plan();
    let plan_error = StoreRuntimeError::<P, D>::Plan;
    let rows = execution
        .try_retain_storage(
            shape.rows_capacities().map_err(plan_error)?,
            shape.rows_work().map_err(plan_error)?,
            0,
            |control| {
                construction
                    .build_rows(control)
                    .map_err(map_appearance_build)
            },
        )
        .map_err(map_rejection)?;
    // Rows remain local until payload retention succeeds. Any payload rejection
    // or unwind drops completed rows as well as the payload factory's local buffers.
    // Neither local writer issues complete-table or DraftBuilt evidence.
    let payloads = execution
        .try_retain_storage(
            shape.payload_capacities().map_err(plan_error)?,
            shape.payload_work().map_err(plan_error)?,
            u64::try_from(shape.name_bytes())
                .map_err(|_| StoreRuntimeError::<P, D>::AccountingOverflow)?,
            |control| {
                construction
                    .build_payloads(control)
                    .map_err(map_appearance_build)
            },
        )
        .map_err(map_rejection)?;
    Ok(AppearanceStorage { rows, payloads })
}

fn map_appearance_build<P, D>(
    error: AppearanceStorageBuildError<StoreRuntimeError<P, D>>,
) -> StoreOutputStorageBuildError<AppearanceAuthoringSemanticError, P, D> {
    match error {
        AppearanceStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        AppearanceStorageBuildError::Semantic(error) => {
            StoreOutputStorageBuildError::Rejected(error)
        }
    }
}

fn map_rejection<P, D>(
    error: StoreOutputStorageBuildError<AppearanceAuthoringSemanticError, P, D>,
) -> NodeSceneConstructionRejection<StoreRuntimeError<P, D>>
where
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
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
