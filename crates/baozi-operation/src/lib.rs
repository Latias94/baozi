#![forbid(unsafe_code)]

//! Runtime-neutral operation control and accounting mechanisms.

mod capacity;
mod concrete_store;
mod control;
mod coordinator;
mod ledger;
mod owner;
mod retained;

pub use capacity::{
    CAPACITY_POLICY_REVISION, CapacityPlan, CapacityPlanError, GrowableCapacityPlan,
    ReplacementCapacityPlan,
};
pub use concrete_store::{
    StoreDimensionKey, StoreDimensionSemanticId, StoreKeyDomain, StoreKeyDomainCreateError,
    StorePhaseKey, StorePhaseSemanticId, StorePlanError, StorePreparationFailure,
    StorePreparationFailureClass, StorePrepareError, StoreRuntimeError, StoreSemanticCatalogId,
    StoreTerminalCause, StoreWorkError,
};

/// Internal authority over the original numeric invocation and typed output owners.
#[doc(hidden)]
pub mod __retained_store_integration {
    pub mod authority {
        pub use crate::concrete_store::{
            DirectStoreFinished, DirectStoreOperation, RetainedStoreDimensionState,
            RetainedStoreReservation, RetainedStoreSharePlan, StoreActionExecution,
            StoreExecutionPolicy, StoreExtensionResult, StoreFailureStorage, StoreImporterBoundary,
            StoreInvocation, StoreInvocationError, StoreInvocationLayout, StoreInvocationServices,
            StoreOrdinaryStorage, StoreOutputExecution, StoreOutputOrigin,
            StoreOutputStorageBuildControl, StoreOutputStorageBuildError, StoreStorageObservation,
        };
        pub use crate::ledger::RetainedStorageAttributionError;
        pub use crate::retained::{RetainedStorage, SharedRetainedStorage, StoreOutputLineage};
    }
}
pub use control::{
    CancellationOrigin, CancellationSignal, CancellationToken, ControlCause,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OperationControl, OperationPoll, ProgressDecision,
    ProgressDeliveryLimits, ProgressEvent, ProgressObserver, ProgressPhase, ProgressStorageError,
    ProgressUnit, ProgressViolation,
};
pub use coordinator::{
    FinalProgress, OperationCheckpoint, OperationCoordinator, OperationFinishError,
    PublicationCause,
};
pub use ledger::{
    CounterClass, DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT, DimensionPolicy, DimensionSnapshot,
    LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerFinishError, LedgerLimits,
    LedgerLimitsError, LedgerSnapshot, LiveReservation, PhaseSnapshot,
};
pub use owner::OperationOwner;
pub use retained::{
    AccountPoisonEvidence, AccountPoisonReason, AccountPoisoned, FinalizationContainmentError,
    PhysicalStorageAccount, PhysicalStorageAccountCreateError, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryCreateError, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountFactorySnapshot, PhysicalStorageAccountLimits,
    PhysicalStorageAccountSnapshot, PhysicalStorageLimitError,
};
