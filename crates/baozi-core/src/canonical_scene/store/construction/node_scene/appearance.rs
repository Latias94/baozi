//! Builds both appearance fields inside one source-bound pending output.

use std::cell::Cell;
use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorage, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::input::{
    appearance::AppearanceAuthoringBatch, source::ObservedResourceAuthoring,
};
use crate::canonical_scene::store::production::{
    AppearanceConstruction, SceneAuthoringAggregateError, SceneAuthoringAggregateLimit,
};
use crate::canonical_scene::store::typed_storage::appearance::build::AppearanceStorageBuildError;
use crate::canonical_scene::store::typed_storage::appearance::construction::UNSEEN_RESOURCE_IMAGE;
use crate::canonical_scene::store::typed_storage::appearance::{
    AppearanceAuthoringFailure, AppearanceAuthoringSemanticError, AppearanceStorage,
};
use crate::canonical_scene::store::typed_storage::build::{allocate, capacity};

use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn measure_appearance<'input, O, PP, U, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
    input: AppearanceAuthoringBatch<'input>,
    resources: &'input [ObservedResourceAuthoring<'input>],
    limits: SceneValidationLimits,
) -> Result<AppearanceConstruction<'input>, SceneConstructionRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    AppearanceConstruction::measure_with_scratch(
        input,
        resources,
        limits,
        execution,
        |execution, count| {
            let plan = capacity::<Cell<u32>>(count as u64).map_err(StoreRuntimeError::Plan)?;
            let actual = plan.envelope_delta_bytes();
            let maximum = limits.max_scratch_bytes();
            if actual > maximum {
                return Err(NodeSceneConstructionRejection::Aggregate(
                    SceneAuthoringAggregateError::LimitExceeded {
                        limit: SceneAuthoringAggregateLimit::ScratchBytes,
                        actual,
                        maximum,
                    },
                )
                .into());
            }
            let reservation = execution.reserve(actual).map_err(StoreRuntimeError::from)?;
            // The exact plan requires the observed capacity to match the reservation.
            let mut rows = allocate(plan)
                .map_err(|cause| StoreRuntimeError::<D>::from(execution.reject(cause.into())))?;
            for _ in 0..count {
                execution
                    .run_unit(|| rows.push(Cell::new(UNSEEN_RESOURCE_IMAGE)))
                    .map_err(StoreRuntimeError::from)?;
            }
            Ok(reservation.bind_storage(rows))
        },
    )
}

impl<D> From<AppearanceAuthoringFailure<StoreRuntimeError<D>>> for SceneConstructionRejection<D>
where
    D: Copy + Debug + Send + Sync + 'static,
{
    fn from(error: AppearanceAuthoringFailure<StoreRuntimeError<D>>) -> Self {
        NodeSceneConstructionRejection::AppearanceAuthoring(error).into()
    }
}

impl<D> From<AppearanceAuthoringSemanticError> for SceneConstructionRejection<D>
where
    D: Copy + Debug + Send + Sync + 'static,
{
    fn from(error: AppearanceAuthoringSemanticError) -> Self {
        AppearanceAuthoringFailure::Semantic(error).into()
    }
}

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
    let capacities = shape.capacities().map_err(StoreRuntimeError::<D>::Plan)?;
    let name_bytes = u64::try_from(shape.name_bytes())
        .map_err(|_| StoreRuntimeError::<D>::AccountingOverflow)?;
    let appearance = storage
        .build_inline(capacities, name_bytes, |storage| {
            construction
                .build(&capacities, storage.execution())
                .map_err(map_appearance_build)
        })
        .map_err(map_rejection)?;
    Ok(appearance)
}

fn map_appearance_build<D>(
    error: AppearanceStorageBuildError<StoreRuntimeError<D>>,
) -> StoreOutputStorageBuildError<AppearanceAuthoringSemanticError, D> {
    match error {
        AppearanceStorageBuildError::Storage(error) => StoreOutputStorageBuildError::from(error),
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
