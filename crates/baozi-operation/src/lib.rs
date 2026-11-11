#![forbid(unsafe_code)]

//! Runtime-neutral operation control and accounting mechanisms.

mod capacity;
mod concrete_store;
mod control;
mod coordinator;
mod ledger;
mod owner;
#[allow(
    dead_code,
    reason = "the private retained-publication foundation precedes the atomic U4 consumer switch"
)]
mod retained;

pub use capacity::{
    CAPACITY_POLICY_REVISION, CapacityPlan, CapacityPlanError, GrowableCapacityPlan,
    ReplacementCapacityPlan,
};
pub use concrete_store::{
    ByteBlock, BytesBatchItem, BytesBatchPlan, BytesPlan, BytesWriter, CanonicalBytesRange,
    CanonicalBytesRef, CanonicalRecordRef, CanonicalRecordRowWriter, CanonicalRecordView,
    CanonicalRecordWriter, CanonicalSequenceRange, CanonicalSequenceRef, CanonicalStoreRange,
    CanonicalStoreRef, CanonicalUtf8Range, CanonicalUtf8Ref, FiniteStoreFacts,
    OutcomeEvidenceBytesRef, OutcomeEvidenceRecordRef, OutcomeEvidenceRecordRowWriter,
    OutcomeEvidenceRecordView, OutcomeEvidenceRecordWriter, OutcomeEvidenceSequenceRef,
    OutcomeEvidenceStoreRef, OutcomeEvidenceUtf8Ref, PublishedCanonicalStore,
    PublishedFiniteStoreEvidenceOnlySuccessParts, PublishedFiniteStoreFailureParts,
    PublishedFiniteStoreFallbackParts, PublishedFiniteStoreSuccessParts,
    PublishedOutcomeEvidenceStore, PublishedOutcomeEvidenceStoreRef, PublishedRichFailureStore,
    PublishedStoreFailureParts, PublishedStoreFallbackOutput, PublishedStoreFallbackParts,
    PublishedStoreSuccessParts, RecordBlock, RecordPlan, RetainedStoreBatchLimits,
    RetainedStoreBlockTablePlan, RetainedStoreFailureTerminalWorkPlan,
    RetainedStoreFailureTerminalWorkRequirement, ScalarSequence, SequenceBatchItem,
    SequenceBatchPlan, SequencePlan, SequenceView, SequenceWriter, ShareableStoreKind,
    StoreBatchRuntimeError, StoreBuildError, StoreBuildFailureClass, StoreControlledError,
    StoreControlledSuccessValidation, StoreDestination, StoreDimensionKey,
    StoreDimensionSemanticId, StoreDimensionSnapshot, StoreEvidenceValidationSession,
    StoreExecutionError, StoreFailureAssembly, StoreFailureContinuationExecution,
    StoreFailureValidation, StoreFallbackEnvelope, StoreFallbackOnly, StoreKeyDomain,
    StoreKeyDomainCreateError, StoreLedgerEvidence, StoreLedgerEvidenceHeader, StoreLedgerPlan,
    StoreLedgerPlanError, StorePhaseKey, StorePhaseSemanticId, StorePhaseSnapshot, StorePlanError,
    StorePreparationFailure, StorePreparationFailureClass, StorePrepareError, StoreRuntimeError,
    StoreSemanticCatalogId, StoreSuccessValidation, StoreTerminalCause,
    StoreTranscriptFailureValidation, StoreTranscriptIdentityExhausted, StoreTranscriptPlanError,
    StoreTranscriptStartCause, StoreTranscriptSuccessValidation, StoreValidationSession,
    StoreWorkError, StoredScalar, Utf8BatchItem, Utf8BatchPlan, Utf8Block, Utf8Plan, Utf8Writer,
    ValidatedStoreFailure, ValidatedStoreSuccess, ValidatedTranscriptStoreSuccess,
};

/// Internal authority over the original numeric invocation and typed output owners.
#[doc(hidden)]
pub mod __retained_store_integration {
    pub mod authority {
        pub use crate::concrete_store::{
            BoundStoreOperation, CanonicalInheritanceSource, DeferredUnattachedStore,
            DerivedRetainedStoreOperation, DirectStoreFinished, DirectStoreOperation,
            FiniteRetainedStoreOperation, FiniteRetainedStorePublicationAssembly,
            FiniteRetainedStoreStartPlan, FiniteStoreControlledSuccessValidation,
            FiniteStoreExitCause, FiniteStoreExitError, FiniteStoreFailureAssembly,
            FiniteStoreFailureValidation, FiniteStoreFallbackOnly, FiniteStoreFinalizeCause,
            FiniteStoreInvocationRoot, FiniteStoreLedgerPlan, FiniteStoreLedgerPlanError,
            FiniteStoreSuccessValidation, FreshStoreLineage,
            PreparedFiniteStoreEvidenceOnlyOutcome, PreparedFiniteStoreEvidenceOnlySuccess,
            PreparedFiniteStoreFailure, PreparedFiniteStoreFailureOutcome,
            PreparedFiniteStoreFallback, PreparedFiniteStoreSuccess,
            PreparedFiniteStoreSuccessOutcome, PreparedStoreEvidenceOnlyOutcome,
            PreparedStoreEvidenceOnlySuccess, PreparedStoreFailure, PreparedStoreFailureOutcome,
            PreparedStoreFallback, PreparedStoreSuccess, PreparedStoreSuccessOutcome,
            PublishedStoreEvidenceOnlySuccessParts, RetainedStoreDimensionState,
            RetainedStoreOperation, RetainedStorePublicationPlan, RetainedStoreReservation,
            RetainedStoreSharePlan, RetainedStoreStartError, RetainedStoreStartPlan,
            RetainedStoreWorkControl, RetainedStoreWriterPlan, StoreActionExecution,
            StoreExtensionResult, StoreFailureStorage, StoreImporterBoundary, StoreInvocation,
            StoreInvocationError, StoreInvocationLayout, StoreInvocationRoot,
            StoreInvocationServices, StoreInvocationStart, StoreOrdinaryStorage,
            StorePublicationLoan, StoreStorageObservation, TerminalStoreLineage,
            ValidatedFiniteStoreFailure, ValidatedFiniteStoreSuccess,
        };
        pub use crate::concrete_store::{
            FiniteBoundStoreOperation, FiniteStoreEntry, FiniteStoreEvidenceOutputPermit,
            FiniteStoreOutputAssembly, FiniteStoreOutputFinalizationPermit,
            FiniteStoreOutputPublication, PendingFiniteStoreOperation, PendingStoreOutput,
            StoreExecutionPolicy, StoreOutputAssembly, StoreOutputEvidence,
            StoreOutputEvidenceSeal, StoreOutputExecution, StoreOutputFinalizationPermit,
            StoreOutputOpenError, StoreOutputOpenFailure, StoreOutputOrigin, StoreOutputPolicy,
            StoreOutputPublication, StoreOutputRejection, StoreOutputStorageBuildControl,
            StoreOutputStorageBuildError, TypedStoreOutputEvidenceSeal,
        };
        pub use crate::ledger::RetainedStorageAttributionError;
        pub use crate::retained::StoreOutputLineage;
        pub use crate::retained::{RetainedStorage, SharedRetainedStorage};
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
    Commitment, CounterClass, DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT, DimensionPolicy,
    DimensionSnapshot, LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerFinishError,
    LedgerLimits, LedgerLimitsError, LedgerSnapshot, LiveReservation, PendingPublication,
    PhaseSnapshot, PublicationReservationBatch, PublicationReservationBatchError,
    PublicationReservationBatchErrorKind,
};
pub use owner::OperationOwner;
pub use retained::{
    AccountPoisonEvidence, AccountPoisonReason, AccountPoisoned, FinalizationContainmentError,
    PhysicalStorageAccount, PhysicalStorageAccountCreateError, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryCreateError, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountFactorySnapshot, PhysicalStorageAccountLimits,
    PhysicalStorageAccountSnapshot, PhysicalStorageLimitError,
};
