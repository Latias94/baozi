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
    StorePlanError, StorePreparationFailure, StorePreparationFailureClass, StorePrepareError,
    StoreRuntimeError, StoreTerminalCause, StoreWorkError,
};

/// Internal authority over the original numeric invocation and typed output owners.
///
/// These cross-crate adapters retain Baozi's concrete storage fields. They are not an owning
/// plugin API and provide no quarantine contract for arbitrary payload destructors. Real control,
/// IO and evidence-producer extensions are disposed at their own explicit boundaries.
#[doc(hidden)]
pub mod __retained_store_integration {
    pub mod authority {
        pub use crate::concrete_store::{
            DirectStoreFinished, DirectStoreOperation, RetainedStoreDimensionState,
            RetainedStoreReservation, StoreActionExecution, StoreExecutionPolicy,
            StoreExtensionResult, StoreFailureStorage, StoreImporterBoundary, StoreInvocation,
            StoreInvocationError, StoreInvocationServices, StoreOrdinaryStorage,
            StoreOutputExecution, StoreOutputOrigin, StoreOutputStorageBuildControl,
            StoreOutputStorageBuildError, StoreStorageObservation,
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
pub use coordinator::{FinalProgress, PublicationCause};
pub use ledger::{
    CounterClass, DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT, DimensionPolicy, DimensionSnapshot,
    LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerLimits, LedgerLimitsError,
    LedgerSnapshot,
};
pub use owner::OperationOwner;
pub use retained::{
    AccountPoisonEvidence, AccountPoisonReason, AccountPoisoned, FinalizationContainmentError,
    PhysicalStorageAccount, PhysicalStorageAccountCreateError, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryCreateError, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountFactorySnapshot, PhysicalStorageAccountLimits,
    PhysicalStorageAccountSnapshot, PhysicalStorageLimitError,
};
