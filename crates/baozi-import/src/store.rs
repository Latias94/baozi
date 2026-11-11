mod execution;
mod root_execution;
pub(crate) use root_execution::{ImportRootExecution, ImportRootWorkLayout};
mod scene_activation;

pub(crate) use execution::{ImportExecutionFailure, ImportOrdinaryStorage, ImportStoreServices};

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use baozi_core::{SceneValidationLimits, ValidatedScene as CanonicalValidatedScene};
use baozi_operation::__retained_store_integration::authority::{
    BoundStoreOperation, RetainedStoreOperation, RetainedStoreReservation, RetainedStoreSharePlan,
    RetainedStoreStartError, RetainedStoreStartPlan, RetainedStoreWriterPlan, StoreInvocationRoot,
    StoreInvocationStart, StoreOutputPolicy,
};
use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreDimensionState, StoreImporterBoundary,
};
#[cfg(test)]
use baozi_operation::PhysicalStorageAccount;
use baozi_operation::{
    ControlCause, DimensionPolicy, LedgerCause, LedgerLimits, LedgerLimitsError,
    PublishedStoreFallbackOutput, RetainedStoreBatchLimits, RetainedStoreFailureTerminalWorkPlan,
    StoreDimensionKey, StoreDimensionSemanticId, StoreDimensionSnapshot, StoreFallbackEnvelope,
    StoreKeyDomain, StoreKeyDomainCreateError, StoreLedgerEvidence, StoreLedgerPlan,
    StoreLedgerPlanError, StorePhaseKey, StorePhaseSemanticId, StorePhaseSnapshot, StorePlanError,
    StorePreparationFailureClass, StorePrepareError, StoreRuntimeError, StoreSemanticCatalogId,
    StoreTerminalCause,
};

use crate::error::ScopeAbortCause;
#[cfg(test)]
use crate::ledger::ImportOperationControl;
use crate::ledger::{
    ImportDimension, ImportLedgerPhase, ImportOperationOwner, ImportProgressPhase,
    ImportProgressUnit,
};
use crate::limits::ResourceLimits;
use crate::metered_storage::AccountedVec;

pub(crate) use scene_activation::{
    ImportParserOutcome, ImportStoreFinishRequest, ImportStoreSceneBoundary, finish_scene,
};

const IMPORT_STORE_CATALOG: StoreSemanticCatalogId = StoreSemanticCatalogId::new(
    *b"baozi-import-led",
    NonZeroU32::new(3).expect("the import semantic catalog revision is nonzero"),
);
const IMPORT_DIMENSION_COUNT: usize = ImportDimension::DependencyAcquisitionWork as usize + 1;
const IMPORT_STORE_FALLBACK_CODE: u32 = 0x494d_0001;
const STARTUP_OUTCOME_EVIDENCE_AMOUNT: u64 = 1;
const STARTUP_OUTCOME_EVIDENCE_TOTAL: u64 = STARTUP_OUTCOME_EVIDENCE_AMOUNT * 2;
const IMPORT_STORE_TERMINAL_DIMENSION_COUNT: usize = 3;
#[cfg(test)]
const IMPORT_STORE_EVIDENCE_DIMENSION_COUNT: usize =
    IMPORT_DIMENSION_COUNT + IMPORT_STORE_TERMINAL_DIMENSION_COUNT;

/// The sole numerical invocation root; Scene tables and proofs are owned by core.
pub(crate) struct ImportStoreInvocationRoot {
    numeric: StoreInvocationRoot<ImportOperationOwner, ImportProgressPhase, ImportProgressUnit>,
}

impl ImportStoreInvocationRoot {
    pub(crate) const fn new() -> Self {
        Self {
            numeric: StoreInvocationRoot::new(),
        }
    }

    pub(crate) fn startup(&mut self) -> ImportStoreBodyParts<'_> {
        self.numeric.startup()
    }

    #[cfg(test)]
    pub(crate) fn run_body<'inv>(
        &'inv mut self,
        body: impl FnOnce(ImportStoreBodyParts<'inv>, ImportStoreDisposition<'_, 'inv>),
    ) -> Result<ImportStoreFinish<'inv>, ImportStoreHostError> {
        let mut operation = None;
        body(
            self.startup(),
            ImportStoreDisposition {
                operation: &mut operation,
            },
        );
        operation.ok_or(ImportStoreHostError::OperationConsumed)
    }
}

pub(crate) type ImportStoreBoundBodyParts<'inv, 'account> = BoundStoreOperation<
    'inv,
    'account,
    ImportOperationOwner,
    ImportProgressPhase,
    ImportProgressUnit,
>;
pub(crate) type ImportStoreBodyParts<'inv> =
    StoreInvocationStart<'inv, ImportOperationOwner, ImportProgressPhase, ImportProgressUnit>;
#[cfg(test)]
pub(crate) struct ImportStoreDisposition<'body, 'inv> {
    operation: &'body mut Option<ImportStoreOperation<'inv>>,
}
pub(crate) type ImportStoreFinish<'inv> = ImportStoreOperation<'inv>;
type ImportStoreOperation<'inv> =
    RetainedStoreOperation<'inv, ImportOperationOwner, ImportProgressPhase, ImportProgressUnit>;

/// Import-owned terminal classification copied from the unique ledger header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreTerminalCause {
    Success,
    Failure {
        class: ImportStoreTerminalFailureClass,
        code: u32,
    },
}

impl ImportStoreTerminalCause {
    pub(crate) const fn class(self) -> ImportStoreTerminalClass {
        match self {
            Self::Success => ImportStoreTerminalClass::Success,
            Self::Failure { class, .. } => match class {
                ImportStoreTerminalFailureClass::Requested => ImportStoreTerminalClass::Requested,
                ImportStoreTerminalFailureClass::Control => ImportStoreTerminalClass::Control,
                ImportStoreTerminalFailureClass::ProductGraph => {
                    ImportStoreTerminalClass::ProductGraph
                }
                ImportStoreTerminalFailureClass::Ledger => ImportStoreTerminalClass::Ledger,
            },
        }
    }

    #[cfg(test)]
    pub(crate) const fn code(self) -> Option<u32> {
        match self {
            Self::Success => None,
            Self::Failure { code, .. } => Some(code),
        }
    }
}

/// Import-owned flattened terminal class for reporting and outcome projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreTerminalClass {
    Success,
    Requested,
    Control,
    ProductGraph,
    Ledger,
}

/// Import-owned failure class copied from the ledger's first terminal cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreTerminalFailureClass {
    Requested,
    Control,
    ProductGraph,
    Ledger,
}

/// Import-owned identity for the terminal-only retained-store dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreTerminalDimension {
    StartupOutcomeEvidence,
    FailureTerminalWork,
    ScenePublications,
}

impl ImportStoreTerminalDimension {
    const ALL: [Self; IMPORT_STORE_TERMINAL_DIMENSION_COUNT] = [
        Self::StartupOutcomeEvidence,
        Self::FailureTerminalWork,
        Self::ScenePublications,
    ];

    const fn semantic_id(self) -> StoreDimensionSemanticId {
        match self {
            Self::StartupOutcomeEvidence => STARTUP_OUTCOME_EVIDENCE_SEMANTIC,
            Self::FailureTerminalWork => FAILURE_TERMINAL_WORK_SEMANTIC,
            Self::ScenePublications => SCENE_PUBLICATIONS_SEMANTIC,
        }
    }
}

/// Import-owned copied accounting for one terminal phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportStorePhaseEvidence {
    phase: ImportLedgerPhase,
    current_live_bytes: u64,
    peak_live_bytes: u64,
}

impl ImportStorePhaseEvidence {
    fn from_store(phase: ImportLedgerPhase, snapshot: StorePhaseSnapshot) -> Self {
        Self {
            phase,
            current_live_bytes: snapshot.current_live_bytes(),
            peak_live_bytes: snapshot.peak_live_bytes(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn phase(self) -> ImportLedgerPhase {
        self.phase
    }

    #[cfg(test)]
    pub(crate) const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }
}

/// Import-owned copied accounting for one producer-visible import dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportStoreDimensionEvidence {
    dimension: ImportDimension,
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    pending_publication: u64,
    committed: u64,
    committed_canonical_output: u64,
    published_outcome_evidence: u64,
}

impl ImportStoreDimensionEvidence {
    fn from_store(dimension: ImportDimension, snapshot: StoreDimensionSnapshot) -> Self {
        Self {
            dimension,
            attempted: snapshot.attempted(),
            consumed: snapshot.consumed(),
            current_live_bytes: snapshot.current_live_bytes(),
            peak_live_bytes: snapshot.peak_live_bytes(),
            pending_publication: snapshot.pending_publication(),
            committed: snapshot.committed(),
            committed_canonical_output: snapshot.committed_canonical_output(),
            published_outcome_evidence: snapshot.published_outcome_evidence(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn dimension(self) -> ImportDimension {
        self.dimension
    }

    pub(crate) const fn attempted(self) -> u64 {
        self.attempted
    }

    pub(crate) const fn consumed(self) -> u64 {
        self.consumed
    }

    pub(crate) const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }

    pub(crate) const fn peak_live_bytes(self) -> u64 {
        self.peak_live_bytes
    }

    #[cfg(test)]
    pub(crate) const fn pending_publication(self) -> u64 {
        self.pending_publication
    }

    pub(crate) const fn committed(self) -> u64 {
        self.committed
    }

    pub(crate) const fn published_outcome_evidence(self) -> u64 {
        self.published_outcome_evidence
    }
}

/// Import-owned copied accounting for one terminal-only dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImportStoreTerminalDimensionEvidence {
    dimension: ImportStoreTerminalDimension,
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    pending_publication: u64,
    committed: u64,
    committed_canonical_output: u64,
    published_outcome_evidence: u64,
}

impl ImportStoreTerminalDimensionEvidence {
    fn from_store(
        dimension: ImportStoreTerminalDimension,
        snapshot: StoreDimensionSnapshot,
    ) -> Self {
        Self {
            dimension,
            attempted: snapshot.attempted(),
            consumed: snapshot.consumed(),
            current_live_bytes: snapshot.current_live_bytes(),
            peak_live_bytes: snapshot.peak_live_bytes(),
            pending_publication: snapshot.pending_publication(),
            committed: snapshot.committed(),
            committed_canonical_output: snapshot.committed_canonical_output(),
            published_outcome_evidence: snapshot.published_outcome_evidence(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn dimension(self) -> ImportStoreTerminalDimension {
        self.dimension
    }

    #[cfg(test)]
    pub(crate) const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }

    #[cfg(test)]
    pub(crate) const fn pending_publication(self) -> u64 {
        self.pending_publication
    }

    pub(crate) const fn committed_canonical_output(self) -> u64 {
        self.committed_canonical_output
    }

    #[cfg(test)]
    pub(crate) const fn published_outcome_evidence(self) -> u64 {
        self.published_outcome_evidence
    }
}

/// Import-owned immutable projection of one real canonical Scene terminal.
///
/// Owns the already retained frozen ledger. Accounting access projects one row at a time through
/// the complete import semantic catalog, without a second full copy of every dimension.
/// No raw retained-store key, domain, or ledger authority escapes this value.
pub(crate) struct ImportStoreTerminalEvidence {
    cause: ImportStoreTerminalCause,
    last_completed_phase: Option<ImportLedgerPhase>,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    active_reservations: u64,
    current_administrative_bytes: u64,
    peak_administrative_bytes: u64,
    ledger: StoreLedgerEvidence,
}

impl ImportStoreTerminalEvidence {
    fn from_admitted_ledger(evidence: StoreLedgerEvidence) -> Self {
        let header = evidence.header();
        // Startup freezes the complete import catalog on the sole numerical root.
        // Typed terminal qualification proves every live cover and projects the post-commit
        // zero state; no report validation or alternative result follows committed handoff.
        let cause = import_terminal_cause(header.terminal_cause());
        let last_completed_phase = header.last_completed_phase().map(|semantic| {
            ImportLedgerPhase::ALL
                .into_iter()
                .find(|phase| import_phase_semantic_id(*phase) == semantic)
                .expect("the admitted immutable Import catalog contains every completed phase")
        });

        Self {
            cause,
            last_completed_phase,
            current_live_bytes: header.current_live_bytes(),
            peak_live_bytes: header.peak_live_bytes(),
            active_reservations: header.active_reservations(),
            current_administrative_bytes: header.current_administrative_bytes(),
            peak_administrative_bytes: header.peak_administrative_bytes(),
            ledger: evidence,
        }
    }

    pub(crate) const fn cause(&self) -> ImportStoreTerminalCause {
        self.cause
    }

    pub(crate) const fn last_completed_phase(&self) -> Option<ImportLedgerPhase> {
        self.last_completed_phase
    }

    pub(crate) const fn current_live_bytes(&self) -> u64 {
        self.current_live_bytes
    }

    pub(crate) const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    pub(crate) const fn active_reservations(&self) -> u64 {
        self.active_reservations
    }

    pub(crate) const fn current_administrative_bytes(&self) -> u64 {
        self.current_administrative_bytes
    }

    pub(crate) const fn peak_administrative_bytes(&self) -> u64 {
        self.peak_administrative_bytes
    }

    #[cfg(test)]
    pub(crate) fn phases(&self) -> [ImportStorePhaseEvidence; ImportLedgerPhase::ALL.len()] {
        ImportLedgerPhase::ALL.map(|phase| {
            self.phase(phase)
                .expect("the immutable terminal catalog was validated at handoff")
        })
    }

    #[cfg(test)]
    pub(crate) fn dimensions(&self) -> [ImportStoreDimensionEvidence; IMPORT_DIMENSION_COUNT] {
        ImportDimension::ALL.map(|dimension| {
            self.dimension(dimension)
                .expect("the immutable terminal catalog was validated at handoff")
        })
    }

    #[cfg(test)]
    pub(crate) fn terminal_dimensions(
        &self,
    ) -> [ImportStoreTerminalDimensionEvidence; IMPORT_STORE_TERMINAL_DIMENSION_COUNT] {
        ImportStoreTerminalDimension::ALL.map(|dimension| {
            self.terminal_dimension(dimension)
                .expect("the immutable terminal catalog was validated at handoff")
        })
    }

    fn phase(&self, phase: ImportLedgerPhase) -> Option<ImportStorePhaseEvidence> {
        self.ledger
            .phase_by_semantic(import_phase_semantic_id(phase))
            .map(|row| ImportStorePhaseEvidence::from_store(phase, row))
    }

    pub(crate) fn dimension(
        &self,
        dimension: ImportDimension,
    ) -> Option<ImportStoreDimensionEvidence> {
        self.ledger
            .dimension_by_semantic(import_dimension_semantic_id(dimension))
            .map(|row| ImportStoreDimensionEvidence::from_store(dimension, row))
    }

    fn terminal_dimension(
        &self,
        dimension: ImportStoreTerminalDimension,
    ) -> Option<ImportStoreTerminalDimensionEvidence> {
        self.ledger
            .dimension_by_semantic(dimension.semantic_id())
            .map(|row| ImportStoreTerminalDimensionEvidence::from_store(dimension, row))
    }

    pub(crate) fn committed_scene_publications(&self) -> u64 {
        self.terminal_dimension(ImportStoreTerminalDimension::ScenePublications)
            .expect("the immutable terminal catalog was validated at handoff")
            .committed_canonical_output()
    }
}

impl fmt::Debug for ImportStoreTerminalEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportStoreTerminalEvidence")
            .field("header", &self.ledger.header())
            .finish_non_exhaustive()
    }
}

impl PartialEq for ImportStoreTerminalEvidence {
    fn eq(&self, other: &Self) -> bool {
        self.ledger.header() == other.ledger.header()
            && ImportLedgerPhase::ALL
                .into_iter()
                .all(|phase| self.phase(phase) == other.phase(phase))
            && ImportDimension::ALL
                .into_iter()
                .all(|dimension| self.dimension(dimension) == other.dimension(dimension))
            && ImportStoreTerminalDimension::ALL
                .into_iter()
                .all(|dimension| {
                    self.terminal_dimension(dimension) == other.terminal_dimension(dimension)
                })
    }
}

impl Eq for ImportStoreTerminalEvidence {}

/// Import-owned bounded fallback from the original operation.
#[must_use = "the fallback owns its bounded published failure state"]
pub(crate) struct ImportStoreMinimalFallback {
    _fallback: PublishedStoreFallbackOutput,
}

/// Selects which pre-terminal cause remains authoritative after a failed import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImportStoreFailureCauseAuthority {
    OriginalImport,
    OperationTerminal,
    SceneValidation(baozi_core::SceneValidationError),
}

/// Exact retained owners and import-semantic evidence produced by one terminal handoff.
#[must_use = "the terminal outcome owns the published Scene or failure evidence"]
#[allow(
    clippy::large_enum_variant,
    reason = "published owners remain inline so terminal handoff is a pure ownership move"
)]
pub(crate) enum ImportStoreTerminalOutcome {
    Success {
        scene: CanonicalValidatedScene,
        evidence: ImportStoreTerminalEvidence,
    },
    MinimalFallback {
        fallback: ImportStoreMinimalFallback,
        evidence: ImportStoreTerminalEvidence,
        control_cause: Option<ControlCause>,
        cause_authority: ImportStoreFailureCauseAuthority,
    },
}

#[cfg(test)]
impl ImportStoreTerminalOutcome {
    fn evidence(&self) -> &ImportStoreTerminalEvidence {
        match self {
            Self::Success { evidence, .. } | Self::MinimalFallback { evidence, .. } => evidence,
        }
    }

    fn is_success(&self) -> bool {
        matches!(self, Self::Success { .. })
    }

    fn ledger_evidence(&self) -> &StoreLedgerEvidence {
        match self {
            Self::Success { evidence, .. } | Self::MinimalFallback { evidence, .. } => {
                &evidence.ledger
            }
        }
    }

    fn control_cause(&self) -> Option<&ControlCause> {
        match self {
            Self::Success { .. } => None,
            Self::MinimalFallback { control_cause, .. } => control_cause.as_ref(),
        }
    }
}

fn import_terminal_cause(cause: StoreTerminalCause) -> ImportStoreTerminalCause {
    match cause {
        StoreTerminalCause::Success => ImportStoreTerminalCause::Success,
        StoreTerminalCause::Failure(cause) => {
            let class = import_terminal_failure_class(cause.class());
            ImportStoreTerminalCause::Failure {
                class,
                code: cause.code(),
            }
        }
    }
}

fn import_terminal_failure_class(
    class: StorePreparationFailureClass,
) -> ImportStoreTerminalFailureClass {
    match class {
        StorePreparationFailureClass::Requested => ImportStoreTerminalFailureClass::Requested,
        StorePreparationFailureClass::Control => ImportStoreTerminalFailureClass::Control,
        StorePreparationFailureClass::ProductGraph => ImportStoreTerminalFailureClass::ProductGraph,
        StorePreparationFailureClass::Ledger => ImportStoreTerminalFailureClass::Ledger,
    }
}

pub(crate) struct ImportStoreReservation {
    raw: Option<RetainedStoreReservation<ImportOperationOwner>>,
    bytes: u64,
}

impl fmt::Debug for ImportStoreReservation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportStoreReservation")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl ImportStoreReservation {
    pub(crate) const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) fn release_storage<T>(mut self, value: T) {
        if let Some(raw) = self.raw.take() {
            raw.release_storage(value);
        } else {
            drop(value);
        }
    }
}

impl Drop for ImportStoreReservation {
    fn drop(&mut self) {
        if let Some(raw) = self.raw.take() {
            // The private adapters declare inert payload fields before their reservation. Owners
            // with generic payload destructors call `release_storage` with that actual payload.
            raw.release_storage(());
        }
    }
}

const STARTUP_OUTCOME_EVIDENCE_SEMANTIC: StoreDimensionSemanticId = StoreDimensionSemanticId::new(
    IMPORT_STORE_CATALOG,
    NonZeroU64::new(IMPORT_DIMENSION_COUNT as u64 + 1)
        .expect("the startup outcome-evidence semantic id is nonzero"),
);
const FAILURE_TERMINAL_WORK_SEMANTIC: StoreDimensionSemanticId = StoreDimensionSemanticId::new(
    IMPORT_STORE_CATALOG,
    NonZeroU64::new(IMPORT_DIMENSION_COUNT as u64 + 2)
        .expect("the failure-terminal semantic id is nonzero"),
);
const SCENE_PUBLICATIONS_SEMANTIC: StoreDimensionSemanticId = StoreDimensionSemanticId::new(
    IMPORT_STORE_CATALOG,
    NonZeroU64::new(IMPORT_DIMENSION_COUNT as u64 + 3)
        .expect("the Scene-publications semantic id is nonzero"),
);
/// Complete host-minted mapping from import semantics to one operation retained-store domain.
///
/// The process-local keys are crate-private and never become stable identity. The matching
/// [`StoreKeyDomain`] is consumed into the bootstrap's [`StoreLedgerPlan`], which retains the
/// authority anchor for the operation lifetime.
pub(crate) struct ImportStoreVocabulary {
    phases: [(ImportLedgerPhase, StorePhaseKey); ImportLedgerPhase::ALL.len()],
    dimensions: [(ImportDimension, StoreDimensionKey); IMPORT_DIMENSION_COUNT],
    startup_outcome_evidence: StoreDimensionKey,
    failure_terminal_work: StoreDimensionKey,
    scene_publications: StoreDimensionKey,
}

impl ImportStoreVocabulary {
    fn try_admit(domain: &StoreKeyDomain) -> Result<Self, ImportStoreBootstrapError> {
        let phases = [
            admit_phase(domain, ImportLedgerPhase::PrimarySnapshot)?,
            admit_phase(domain, ImportLedgerPhase::Detection)?,
            admit_phase(domain, ImportLedgerPhase::DependencyAcquisition)?,
            admit_phase(domain, ImportLedgerPhase::BackendDecode)?,
            admit_phase(domain, ImportLedgerPhase::FormatNormalization)?,
            admit_phase(domain, ImportLedgerPhase::SceneConstruction)?,
            admit_phase(domain, ImportLedgerPhase::Validation)?,
            admit_phase(domain, ImportLedgerPhase::OutcomeFinalization)?,
        ];
        let dimensions = [
            admit_dimension(domain, ImportDimension::AssetOpen)?,
            admit_dimension(domain, ImportDimension::DependencyReference)?,
            admit_dimension(domain, ImportDimension::PrimaryBytes)?,
            admit_dimension(domain, ImportDimension::DependencyBytes)?,
            admit_dimension(domain, ImportDimension::TotalAssetBytes)?,
            admit_dimension(domain, ImportDimension::DataUriBytes)?,
            admit_dimension(domain, ImportDimension::DiagnosticCount)?,
            admit_dimension(domain, ImportDimension::DiagnosticBytes)?,
            admit_dimension(domain, ImportDimension::DecodedTextBytes)?,
            admit_dimension(domain, ImportDimension::LineIndexBytes)?,
            admit_dimension(domain, ImportDimension::RecoveryCount)?,
            admit_dimension(domain, ImportDimension::RecoveryRawBytes)?,
            admit_dimension(domain, ImportDimension::LossEvidenceCount)?,
            admit_dimension(domain, ImportDimension::LossEvidenceBytes)?,
            admit_dimension(domain, ImportDimension::SourceScopeRecordCount)?,
            admit_dimension(domain, ImportDimension::SourceScopeItemCount)?,
            admit_dimension(domain, ImportDimension::SourceScopeDetailCount)?,
            admit_dimension(domain, ImportDimension::SourceScopeDetailBytes)?,
            admit_dimension(domain, ImportDimension::SourceScopeDigestBytes)?,
            admit_dimension(domain, ImportDimension::DetectionWork)?,
            admit_dimension(domain, ImportDimension::WorkUnits)?,
            admit_dimension(domain, ImportDimension::Tokens)?,
            admit_dimension(domain, ImportDimension::Records)?,
            admit_dimension(domain, ImportDimension::Meshes)?,
            admit_dimension(domain, ImportDimension::Vertices)?,
            admit_dimension(domain, ImportDimension::Faces)?,
            admit_dimension(domain, ImportDimension::GraphNodes)?,
            admit_dimension(domain, ImportDimension::GraphEdges)?,
            admit_dimension(domain, ImportDimension::GraphDepth)?,
            admit_dimension(domain, ImportDimension::GraphWork)?,
            admit_dimension(domain, ImportDimension::ResourceGraphNodes)?,
            admit_dimension(domain, ImportDimension::ResourceGraphRelations)?,
            admit_dimension(domain, ImportDimension::ResourceGraphWork)?,
            admit_dimension(domain, ImportDimension::InputManifestBytes)?,
            admit_dimension(domain, ImportDimension::InputManifestWork)?,
            admit_dimension(domain, ImportDimension::Primitives)?,
            admit_dimension(domain, ImportDimension::AttributeStreams)?,
            admit_dimension(domain, ImportDimension::Solids)?,
            admit_dimension(domain, ImportDimension::DecodeWork)?,
            admit_dimension(domain, ImportDimension::ScratchBytes)?,
            admit_dimension(domain, ImportDimension::CanonicalNodes)?,
            admit_dimension(domain, ImportDimension::CanonicalPrimitives)?,
            admit_dimension(domain, ImportDimension::AttributeCells)?,
            admit_dimension(domain, ImportDimension::TopologyCells)?,
            admit_dimension(domain, ImportDimension::InfluenceCells)?,
            admit_dimension(domain, ImportDimension::MorphCells)?,
            admit_dimension(domain, ImportDimension::AnimationCells)?,
            admit_dimension(domain, ImportDimension::CanonicalStringBytes)?,
            admit_dimension(domain, ImportDimension::CanonicalPayloadBytes)?,
            admit_dimension(domain, ImportDimension::CanonicalOutputBytes)?,
            admit_dimension(domain, ImportDimension::ArchiveBytes)?,
            admit_dimension(domain, ImportDimension::CompressedBytes)?,
            admit_dimension(domain, ImportDimension::DecompressedBytes)?,
            admit_dimension(domain, ImportDimension::NegativeProofCanonicalBytes)?,
            admit_dimension(domain, ImportDimension::NegativeProofTemporaryBytes)?,
            admit_dimension(domain, ImportDimension::NegativeProofConstructionWork)?,
            admit_dimension(domain, ImportDimension::NegativeProofVerificationWork)?,
            admit_dimension(domain, ImportDimension::DependencyAcquisitionWork)?,
        ];
        let startup_outcome_evidence = domain
            .try_admit_dimension(STARTUP_OUTCOME_EVIDENCE_SEMANTIC)
            .ok_or(ImportStoreBootstrapError::KeyAdmissionInvariant)?;
        let failure_terminal_work = domain
            .try_admit_dimension(FAILURE_TERMINAL_WORK_SEMANTIC)
            .ok_or(ImportStoreBootstrapError::KeyAdmissionInvariant)?;
        let scene_publications = domain
            .try_admit_dimension(SCENE_PUBLICATIONS_SEMANTIC)
            .ok_or(ImportStoreBootstrapError::KeyAdmissionInvariant)?;
        Ok(Self {
            phases,
            dimensions,
            startup_outcome_evidence,
            failure_terminal_work,
            scene_publications,
        })
    }

    pub(crate) fn phase(&self, phase: ImportLedgerPhase) -> StorePhaseKey {
        self.phases[phase_index(phase)].1
    }

    pub(crate) fn dimension(&self, dimension: ImportDimension) -> StoreDimensionKey {
        let index = dimension as usize;
        debug_assert_eq!(self.dimensions[index].0, dimension);
        self.dimensions[index].1
    }

    fn import_dimension(&self, key: StoreDimensionKey) -> Option<ImportDimension> {
        self.dimensions
            .iter()
            .find_map(|(dimension, candidate)| (*candidate == key).then_some(*dimension))
    }

    #[cfg(test)]
    pub(crate) const fn outcome_evidence_dimension(&self) -> StoreDimensionKey {
        self.startup_outcome_evidence
    }

    pub(crate) const fn scene_publication_dimension(&self) -> StoreDimensionKey {
        self.scene_publications
    }

    fn phase_keys(&self) -> [StorePhaseKey; ImportLedgerPhase::ALL.len()] {
        self.phases.map(|(_, key)| key)
    }

    fn output_policy(&self) -> StoreOutputPolicy {
        StoreOutputPolicy {
            phase: self.phase(ImportLedgerPhase::SceneConstruction),
            work_dimension: self.dimension(ImportDimension::WorkUnits),
            scratch_dimension: self.dimension(ImportDimension::ScratchBytes),
            retained_dimension: self.dimension(ImportDimension::CanonicalOutputBytes),
            output_dimension: self.scene_publications,
            evidence_dimension: self.startup_outcome_evidence,
            semantic_bytes_dimension: Some(self.dimension(ImportDimension::CanonicalStringBytes)),
        }
    }
}

/// Plan-only import host bootstrap for one future retained-store operation.
///
/// This value creates neither an [`OperationCoordinator`](baozi_operation::OperationCoordinator)
/// nor a raw retained-store operation. The session cutover
/// consumes these plans exactly once to start the sole operation ledger.
pub(crate) struct ImportStoreBootstrap {
    vocabulary: ImportStoreVocabulary,
    ledger_plan: StoreLedgerPlan,
    start_plan: RetainedStoreStartPlan,
}

pub(crate) struct ImportStoreBodyBootstrap {
    vocabulary: ImportStoreVocabulary,
}

impl ImportStoreBootstrap {
    pub(crate) fn into_bound_parts(
        self,
    ) -> (
        StoreLedgerPlan,
        RetainedStoreStartPlan,
        ImportStoreBodyBootstrap,
    ) {
        (
            self.ledger_plan,
            self.start_plan,
            ImportStoreBodyBootstrap {
                vocabulary: self.vocabulary,
            },
        )
    }
}

/// The original operation and core-owned Scene candidate for one import session.
///
/// Producer code borrows [`ImportRootExecution`] for parser work. The admitted state cell keeps
/// the numerical operation and actual candidate alive until parser acceptance and cleanup finish.
pub(crate) struct ImportStoreSessionOwner<'inv> {
    // One startup-admitted cell keeps the large linear state out of every import stack frame.
    // AccountedVec destroys the actual cell before releasing its physical and ledger charge.
    storage: AccountedVec<ImportStoreSessionData<'inv>>,
}

pub(crate) struct ImportStoreSessionData<'inv> {
    operation: ImportStoreOperation<'inv>,
    pending: scene_activation::ImportPendingScene,
    submission_rejected: std::cell::Cell<bool>,
    vocabulary: ImportStoreVocabulary,
    importer_boundary: StoreImporterBoundary,
}

impl<'inv> std::ops::Deref for ImportStoreSessionOwner<'inv> {
    type Target = ImportStoreSessionData<'inv>;

    fn deref(&self) -> &Self::Target {
        &self.storage[0]
    }
}

#[derive(Debug)]
pub(crate) enum ImportStoreSessionStartError {
    Start(RetainedStoreStartError),
    Storage(ScopeAbortCause),
}

impl fmt::Display for ImportStoreSessionStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Start(cause) => cause.fmt(formatter),
            Self::Storage(cause) => cause.fmt(formatter),
        }
    }
}

impl std::error::Error for ImportStoreSessionStartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Start(cause) => Some(cause),
            Self::Storage(cause) => Some(cause),
        }
    }
}

#[allow(clippy::result_large_err)]
impl<'inv> ImportStoreSessionOwner<'inv> {
    pub(crate) fn try_attach_in_body(
        parts: ImportStoreBoundBodyParts<'inv, '_>,
        bootstrap: ImportStoreBodyBootstrap,
    ) -> Result<Self, ImportStoreSessionStartError> {
        let operation = parts
            .attach()
            .map_err(ImportStoreSessionStartError::Start)?;
        Self::try_from_operation(operation, bootstrap)
    }

    #[cfg(test)]
    pub(crate) fn try_start_in_body(
        parts: ImportStoreBodyParts<'inv>,
        control: ImportOperationControl,
        account: &PhysicalStorageAccount,
        bootstrap: ImportStoreBootstrap,
    ) -> Result<Self, ImportStoreSessionStartError> {
        let (ledger_plan, start_plan, bootstrap) = bootstrap.into_bound_parts();
        let operation =
            ImportStoreOperation::try_start(parts, control, ledger_plan, account, start_plan)
                .map_err(ImportStoreSessionStartError::Start)?;
        Self::try_from_operation(operation, bootstrap)
    }

    fn try_from_operation(
        mut operation: ImportStoreOperation<'inv>,
        bootstrap: ImportStoreBodyBootstrap,
    ) -> Result<Self, ImportStoreSessionStartError> {
        let vocabulary = bootstrap.vocabulary;
        let mut storage = AccountedVec::new();
        storage
            .try_reserve_capacity(1, "import-session-state", |bytes| {
                operation
                    .reserve_retained_storage(
                        vocabulary.phase(ImportLedgerPhase::PrimarySnapshot),
                        vocabulary.dimension(ImportDimension::ScratchBytes),
                        bytes,
                        1,
                    )
                    .map(|raw| ImportStoreReservation {
                        raw: Some(raw),
                        bytes,
                    })
                    .map_err(|cause| {
                        project_store_runtime_error(&vocabulary, cause).into_scope_abort_cause()
                    })
            })
            .map_err(ImportStoreSessionStartError::Storage)?;
        storage.push_reserved_infallible(ImportStoreSessionData {
            operation,
            pending: scene_activation::ImportPendingScene::Unsubmitted,
            submission_rejected: std::cell::Cell::new(false),
            vocabulary,
            importer_boundary: StoreImporterBoundary::default(),
        });
        Ok(Self { storage })
    }

    fn into_body_state(mut self) -> ImportStoreSessionData<'inv> {
        let data = self
            .storage
            .pop()
            .expect("the admitted session owns exactly one state cell");
        // Destroy the actual cell backing before final control and publication.
        drop(self);
        data
    }

    pub(crate) fn check_execution_running(&self) -> Result<(), ImportStoreHostError> {
        let data = &self.storage[0];
        if !matches!(
            data.pending,
            scene_activation::ImportPendingScene::Unsubmitted
        ) {
            data.submission_rejected.set(true);
            return Err(ImportStoreHostError::OperationConsumed);
        }
        data.operation
            .check_execution_running()
            .map_err(|cause| project_store_runtime_error(&data.vocabulary, cause))
    }

    pub(crate) fn begin_importer_boundary(&self) -> bool {
        self.storage[0].importer_boundary.begin()
    }

    pub(crate) fn finish_importer_boundary(
        &self,
        outcome: Option<crate::registry::ParseInvocationError>,
    ) {
        let data = &self.storage[0];
        match outcome {
            Some(crate::registry::ParseInvocationError::ExtensionPanicked) => {
                data.importer_boundary.finish_panicked()
            }
            Some(crate::registry::ParseInvocationError::ExtensionPoisoned) => {
                data.importer_boundary.finish_poisoned()
            }
            None => data.importer_boundary.finish_returned(false),
        }
        if !matches!(
            outcome,
            Some(crate::registry::ParseInvocationError::ExtensionPanicked)
        ) {
            data.operation.settle_importer_return();
        }
    }

    pub(crate) fn poll_parser_boundary(&mut self) -> Result<(), ImportStoreHostError> {
        let data = &mut self.storage[0];
        if !matches!(
            data.pending,
            scene_activation::ImportPendingScene::Unsubmitted
        ) {
            return Ok(());
        }
        data.operation
            .producer_host()
            .poll()
            .map_err(|cause| project_store_runtime_error(&data.vocabulary, cause))
    }
}

pub(crate) fn scene_validation_limits(limits: &ResourceLimits) -> SceneValidationLimits {
    let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
    // Format graph counters cover source topology only. Canonical validation also counts
    // profile, provenance, appearance, and deformation relations, so graph-specific limits
    // cannot be reused as the aggregate Scene edge/reference envelope. Every retained relation
    // consumes canonical payload bytes, making the payload-byte limit a conservative upper bound.
    let canonical_relations = limits.max_canonical_payload_bytes;
    let payload_cells = [
        limits.max_total_vertex_attribute_cells,
        limits.max_total_topology_cells,
        limits.max_influence_cells,
        limits.max_morph_cells,
        limits.max_animation_cells,
    ]
    .into_iter()
    .fold(0_u64, |total, value| total.saturating_add(count(value)));

    SceneValidationLimits::default()
        .with_max_nodes(count(limits.max_graph_nodes))
        .with_max_edges(canonical_relations)
        .with_max_depth(count(limits.max_graph_depth))
        // Provenance has a separate DAG: generated/default nodes do not deepen the hierarchy.
        // Every retained provenance step consumes canonical bytes and entity/work admission.
        .with_max_provenance_depth(limits.max_canonical_payload_bytes)
        .with_max_entities(limits.max_canonical_payload_bytes)
        .with_max_references(canonical_relations)
        .with_max_payload_cells(payload_cells)
        .with_max_work(limits.max_work_units)
        .with_max_metadata_entries(count(limits.max_records))
        .with_max_metadata_bytes(count(limits.max_canonical_string_bytes))
        .with_max_metadata_key_bytes(limits.max_string_bytes)
        .with_max_metadata_string_bytes(limits.max_canonical_string_bytes)
        .with_max_canonical_bytes(limits.max_canonical_payload_bytes)
        .with_max_scratch_bytes(limits.max_live_bytes)
}

#[derive(Debug)]
pub(crate) enum ImportStoreActivationError {
    StoreUnavailable(ImportStoreHostError),
    Control(ControlCause),
    AuthoringRejected,
    SceneValidation(baozi_core::SceneValidationError),
    MaterializationFailed,
    Preparation(StorePrepareError),
}

impl fmt::Display for ImportStoreActivationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoreUnavailable(cause) => cause.fmt(formatter),
            Self::Control(cause) => cause.fmt(formatter),
            Self::AuthoringRejected => {
                formatter.write_str("canonical Scene authoring was rejected")
            }
            Self::SceneValidation(cause) => cause.fmt(formatter),
            Self::MaterializationFailed => {
                formatter.write_str("canonical Scene materialization prepared a terminal failure")
            }
            Self::Preparation(cause) => cause.fmt(formatter),
        }
    }
}

impl std::error::Error for ImportStoreActivationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::StoreUnavailable(cause) => Some(cause),
            Self::Control(cause) => Some(cause),
            Self::SceneValidation(cause) => Some(cause),
            Self::AuthoringRejected | Self::MaterializationFailed => None,
            Self::Preparation(cause) => Some(cause),
        }
    }
}

#[derive(Debug)]
pub(crate) enum ImportStoreHostError {
    OperationConsumed,
    Control(ControlCause),
    Ledger(LedgerCause<ImportDimension>),
    Contract { code: &'static str },
}

impl ImportStoreHostError {
    pub(crate) fn into_scope_abort_cause(self) -> ScopeAbortCause {
        match self {
            Self::Control(cause) => ScopeAbortCause::Control(cause),
            Self::Ledger(cause) => ScopeAbortCause::Ledger(cause),
            Self::OperationConsumed => ScopeAbortCause::DescriptorContract {
                code: "import-store-operation-consumed",
            },
            Self::Contract { code } => ScopeAbortCause::DescriptorContract { code },
        }
    }
}

impl From<ImportStoreHostError> for ScopeAbortCause {
    fn from(cause: ImportStoreHostError) -> Self {
        cause.into_scope_abort_cause()
    }
}

impl From<ImportStoreHostError> for crate::ImportCause {
    fn from(cause: ImportStoreHostError) -> Self {
        Self::Scope(crate::ScopeAbort::new(cause.into_scope_abort_cause()))
    }
}

impl fmt::Display for ImportStoreHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OperationConsumed => {
                formatter.write_str("the import retained-store operation was already consumed")
            }
            Self::Control(cause) => cause.fmt(formatter),
            Self::Ledger(cause) => cause.fmt(formatter),
            Self::Contract { code } => {
                write!(
                    formatter,
                    "the import retained-store contract failed: {code}"
                )
            }
        }
    }
}

impl std::error::Error for ImportStoreHostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Control(cause) => Some(cause),
            Self::Ledger(cause) => Some(cause),
            Self::OperationConsumed | Self::Contract { .. } => None,
        }
    }
}

pub(crate) fn project_store_runtime_error(
    vocabulary: &ImportStoreVocabulary,
    cause: StoreRuntimeError,
) -> ImportStoreHostError {
    match cause {
        StoreRuntimeError::Control(cause) => ImportStoreHostError::Control(cause),
        StoreRuntimeError::Ledger(cause) => match project_store_ledger_cause(vocabulary, cause) {
            Some(cause) => ImportStoreHostError::Ledger(cause),
            None => ImportStoreHostError::Contract {
                code: "import-store-ledger-dimension-projection",
            },
        },
        StoreRuntimeError::ObservedWorkOutstanding => ImportStoreHostError::Contract {
            code: "import-store-observed-work-outstanding",
        },
        StoreRuntimeError::ObservedWorkExceedsAdmitted => ImportStoreHostError::Contract {
            code: "import-store-observed-work-overrun",
        },
        StoreRuntimeError::ObservedWorkIncomplete => ImportStoreHostError::Contract {
            code: "import-store-observed-work-incomplete",
        },
        _ => ImportStoreHostError::Contract {
            code: "import-store-runtime-contract",
        },
    }
}

fn project_store_ledger_cause(
    vocabulary: &ImportStoreVocabulary,
    cause: LedgerCause<StoreDimensionKey>,
) -> Option<LedgerCause<ImportDimension>> {
    let dimension = |key| vocabulary.import_dimension(key);
    Some(match cause {
        LedgerCause::UnknownDimension { dimension: key } => LedgerCause::UnknownDimension {
            dimension: dimension(key)?,
        },
        LedgerCause::UnknownPhase => LedgerCause::UnknownPhase,
        LedgerCause::DuplicatePhase => LedgerCause::DuplicatePhase,
        LedgerCause::OwnerIdentityExhausted => LedgerCause::OwnerIdentityExhausted,
        LedgerCause::DimensionPolicyShapeMismatch { dimension: key } => {
            LedgerCause::DimensionPolicyShapeMismatch {
                dimension: dimension(key)?,
            }
        }
        LedgerCause::DimensionNotReservable { dimension: key } => {
            LedgerCause::DimensionNotReservable {
                dimension: dimension(key)?,
            }
        }
        LedgerCause::ArithmeticOverflow {
            class,
            dimension: key,
        } => LedgerCause::ArithmeticOverflow {
            class,
            dimension: dimension(key)?,
        },
        LedgerCause::LimitExceeded {
            class,
            dimension: key,
            value,
            limit,
        } => LedgerCause::LimitExceeded {
            class,
            dimension: dimension(key)?,
            value,
            limit,
        },
        LedgerCause::ConsumedExceedsAttempted {
            dimension: key,
            consumed,
            attempted,
        } => LedgerCause::ConsumedExceedsAttempted {
            dimension: dimension(key)?,
            consumed,
            attempted,
        },
        LedgerCause::ConsumedBatchOutOfOrder {
            previous,
            dimension: key,
        } => LedgerCause::ConsumedBatchOutOfOrder {
            previous: dimension(previous)?,
            dimension: dimension(key)?,
        },
        LedgerCause::OwnerMismatch => LedgerCause::OwnerMismatch,
        LedgerCause::InactiveReservation => LedgerCause::InactiveReservation,
        LedgerCause::InactiveLinearWorkPermit => LedgerCause::InactiveLinearWorkPermit,
        LedgerCause::SplitExceedsReservation {
            requested,
            available,
        } => LedgerCause::SplitExceedsReservation {
            requested,
            available,
        },
        LedgerCause::PublicationAlreadyPending => LedgerCause::PublicationAlreadyPending,
        LedgerCause::PublicationAlreadyCompleted => LedgerCause::PublicationAlreadyCompleted,
        LedgerCause::InactivePublication => LedgerCause::InactivePublication,
        LedgerCause::PublicationLiveMismatch {
            transaction_bytes,
            ledger_bytes,
        } => LedgerCause::PublicationLiveMismatch {
            transaction_bytes,
            ledger_bytes,
        },
        LedgerCause::LiveReservationsRemain { bytes } => {
            LedgerCause::LiveReservationsRemain { bytes }
        }
        LedgerCause::ActiveReservationsRemain { count } => {
            LedgerCause::ActiveReservationsRemain { count }
        }
        LedgerCause::OutstandingLinearWorkPermits { count } => {
            LedgerCause::OutstandingLinearWorkPermits { count }
        }
        LedgerCause::PendingPublicationsRemain => LedgerCause::PendingPublicationsRemain,
        LedgerCause::Evidence { cause } => LedgerCause::Evidence { cause },
        LedgerCause::FinalSnapshotShapeMismatch => LedgerCause::FinalSnapshotShapeMismatch,
        _ => return None,
    })
}

pub(crate) fn try_import_store_bootstrap(
    limits: &ResourceLimits,
) -> Result<ImportStoreBootstrap, ImportStoreBootstrapError> {
    let policies = ImportDimension::ALL.map(|dimension| dimension.policy(limits));
    let ordinary_work_limits =
        policies
            .iter()
            .try_fold((0_u64, 0_u64), |(attempted, consumed), policy| {
                Ok::<_, StorePlanError>((
                    attempted
                        .checked_add(policy.attempted_limit())
                        .ok_or(StorePlanError::SizeOverflow)?,
                    consumed
                        .checked_add(policy.consumed_limit())
                        .ok_or(StorePlanError::SizeOverflow)?,
                ))
            })?;
    let domain = StoreKeyDomain::try_new(IMPORT_STORE_CATALOG)
        .map_err(ImportStoreBootstrapError::KeyDomain)?;
    let vocabulary = ImportStoreVocabulary::try_admit(&domain)?;
    let scene_publication_policy = DimensionPolicy::counter(0, 0, 1);
    let startup_outcome_evidence_policy =
        DimensionPolicy::reservable_bytes(0, 0, 0, limits.max_live_bytes)
            .with_published_outcome_evidence_limit(STARTUP_OUTCOME_EVIDENCE_TOTAL);
    // The operation rail protects its minimum bounded fallback slot; no Scene evidence is built.
    let protected = RetainedStoreFailureTerminalWorkPlan::requirement_for_evidence_members(1)?;
    let failure_terminal_work = RetainedStoreFailureTerminalWorkPlan::new(
        vocabulary.failure_terminal_work,
        1,
        ordinary_work_limits
            .0
            .checked_add(protected.attempted_work_limit())
            .ok_or(StorePlanError::SizeOverflow)?,
        ordinary_work_limits
            .1
            .checked_add(protected.consumed_work_limit())
            .ok_or(StorePlanError::SizeOverflow)?,
    )?;
    let failure_terminal_policy = failure_terminal_work.requirement().dimension_policy();
    let store_limits = LedgerLimits::new(
        limits.max_live_bytes,
        vocabulary
            .dimensions
            .iter()
            .zip(policies)
            .map(|((_, key), policy)| (*key, policy))
            .chain([
                (
                    vocabulary.startup_outcome_evidence,
                    startup_outcome_evidence_policy,
                ),
                (vocabulary.failure_terminal_work, failure_terminal_policy),
                (
                    vocabulary.scene_publication_dimension(),
                    scene_publication_policy,
                ),
            ]),
    )
    .map_err(ImportStoreBootstrapError::StoreLedgerLimits)?;
    let phase_keys = vocabulary.phase_keys();
    let ledger_plan = StoreLedgerPlan::try_new(domain, store_limits, &phase_keys)
        .map_err(ImportStoreBootstrapError::LedgerPlan)?;
    let start_plan = RetainedStoreStartPlan::new(
        RetainedStoreWriterPlan::new(
            vocabulary.phase(ImportLedgerPhase::OutcomeFinalization),
            vocabulary.startup_outcome_evidence,
            vocabulary.startup_outcome_evidence,
            RetainedStoreBatchLimits::new(2, 4)?,
        ),
        // Resource acquisition and report sharing use the ordinary operation work envelope.
        RetainedStoreSharePlan::new(
            vocabulary.dimension(ImportDimension::WorkUnits),
            vocabulary.dimension(ImportDimension::WorkUnits),
        ),
        StoreFallbackEnvelope::new(IMPORT_STORE_FALLBACK_CODE),
        vocabulary.startup_outcome_evidence,
        STARTUP_OUTCOME_EVIDENCE_AMOUNT,
        vocabulary.startup_outcome_evidence,
        STARTUP_OUTCOME_EVIDENCE_AMOUNT,
        failure_terminal_work,
    );
    Ok(ImportStoreBootstrap {
        vocabulary,
        ledger_plan,
        start_plan,
    })
}

fn admit_phase(
    domain: &StoreKeyDomain,
    phase: ImportLedgerPhase,
) -> Result<(ImportLedgerPhase, StorePhaseKey), ImportStoreBootstrapError> {
    let key = domain
        .try_admit_phase(import_phase_semantic_id(phase))
        .ok_or(ImportStoreBootstrapError::KeyAdmissionInvariant)?;
    Ok((phase, key))
}

fn admit_dimension(
    domain: &StoreKeyDomain,
    dimension: ImportDimension,
) -> Result<(ImportDimension, StoreDimensionKey), ImportStoreBootstrapError> {
    let key = domain
        .try_admit_dimension(import_dimension_semantic_id(dimension))
        .ok_or(ImportStoreBootstrapError::KeyAdmissionInvariant)?;
    Ok((dimension, key))
}

const fn import_phase_semantic_id(phase: ImportLedgerPhase) -> StorePhaseSemanticId {
    let local = match phase {
        ImportLedgerPhase::PrimarySnapshot => 1,
        ImportLedgerPhase::Detection => 2,
        ImportLedgerPhase::DependencyAcquisition => 3,
        ImportLedgerPhase::BackendDecode => 4,
        ImportLedgerPhase::FormatNormalization => 5,
        ImportLedgerPhase::SceneConstruction => 6,
        ImportLedgerPhase::Validation => 7,
        ImportLedgerPhase::OutcomeFinalization => 8,
    };
    StorePhaseSemanticId::new(
        IMPORT_STORE_CATALOG,
        NonZeroU64::new(local).expect("import phase semantic ids are nonzero"),
    )
}

const fn import_dimension_semantic_id(dimension: ImportDimension) -> StoreDimensionSemanticId {
    StoreDimensionSemanticId::new(
        IMPORT_STORE_CATALOG,
        NonZeroU64::new(dimension as u64 + 1).expect("import dimension semantic ids are nonzero"),
    )
}

const fn phase_index(phase: ImportLedgerPhase) -> usize {
    match phase {
        ImportLedgerPhase::PrimarySnapshot => 0,
        ImportLedgerPhase::Detection => 1,
        ImportLedgerPhase::DependencyAcquisition => 2,
        ImportLedgerPhase::BackendDecode => 3,
        ImportLedgerPhase::FormatNormalization => 4,
        ImportLedgerPhase::SceneConstruction => 5,
        ImportLedgerPhase::Validation => 6,
        ImportLedgerPhase::OutcomeFinalization => 7,
    }
}

#[derive(Debug)]
pub(crate) enum ImportStoreBootstrapError {
    KeyDomain(StoreKeyDomainCreateError),
    KeyAdmissionInvariant,
    StoreLedgerLimits(LedgerLimitsError<StoreDimensionKey>),
    LedgerPlan(StoreLedgerPlanError),
    StorePlan(StorePlanError),
}

impl From<StorePlanError> for ImportStoreBootstrapError {
    fn from(cause: StorePlanError) -> Self {
        Self::StorePlan(cause)
    }
}

impl fmt::Display for ImportStoreBootstrapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyDomain(cause) => {
                write!(formatter, "cannot create import store domain: {cause}")
            }
            Self::KeyAdmissionInvariant => {
                formatter.write_str("cannot admit the normalized import store vocabulary")
            }
            Self::StoreLedgerLimits(cause) => {
                write!(
                    formatter,
                    "cannot map import policy into store limits: {cause}"
                )
            }
            Self::LedgerPlan(cause) => {
                write!(
                    formatter,
                    "cannot freeze the import store ledger plan: {cause}"
                )
            }
            Self::StorePlan(cause) => {
                write!(
                    formatter,
                    "cannot build the import retained-store plan: {cause}"
                )
            }
        }
    }
}

impl std::error::Error for ImportStoreBootstrapError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::KeyDomain(cause) => Some(cause),
            Self::StoreLedgerLimits(cause) => Some(cause),
            Self::LedgerPlan(cause) => Some(cause),
            Self::StorePlan(cause) => Some(cause),
            Self::KeyAdmissionInvariant => None,
        }
    }
}

#[cfg(test)]
mod tests {
    mod execution_gate;

    use super::scene_activation::{IMPORT_SCENE_NOT_SUBMITTED_CODE, ImportPendingScene};
    use super::*;
    use std::mem::size_of;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use crate::authoring::{
        AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoredTransform,
        DeformationAuthoringBatch, GeometryAuthoringBatch, LineageAuthoringBatch,
        MetadataAuthoringBatch, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent,
        OperationKind, OptionsDigest, OwnerProvenanceAuthoring, Presence, ProfileAuthoringBatch,
        ProfileOwner, ProvenanceLocalId, ProvenanceNodeAuthoring, ProvenanceOperationAuthoring,
        SceneAuthoringBatch, SceneSpace, SpatialAuthoringBatch,
    };
    use crate::store::ImportParserOutcome;
    use baozi_core::__scene_integration::integration::SceneConstruction;
    use baozi_core::SceneValidationLimits;
    use baozi_operation::{
        CancellationOrigin, CancellationSignal, PhysicalStorageAccountFactory,
        PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits, StoreTerminalCause,
    };

    use crate::ledger::ImportOperationControl;

    #[test]
    fn retained_session_owner_has_a_bounded_inline_stack_footprint() {
        const MAX_INLINE_SESSION_OWNER_BYTES: usize = 64 * 1024;
        const MAX_INLINE_SESSION_HANDLE_BYTES: usize = 512;

        assert!(size_of::<ImportStoreOperation<'_>>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportPendingScene>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportStoreTerminalOutcome>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportStoreSessionOwner<'_>>() <= MAX_INLINE_SESSION_HANDLE_BYTES);
    }

    #[test]
    fn source_graph_limits_do_not_shrink_canonical_relation_envelopes() {
        let limits = ResourceLimits {
            max_graph_edges: 3,
            max_graph_work: 7,
            max_graph_depth: 1,
            max_canonical_payload_bytes: 1_024,
            ..ResourceLimits::default()
        };

        let scene = scene_validation_limits(&limits);

        assert_eq!(scene.max_edges(), 1_024);
        assert_eq!(scene.max_references(), 1_024);
        assert_eq!(scene.max_depth(), 1);
        assert_eq!(scene.max_provenance_depth(), 1_024);
    }

    fn start_store_owner_in_body<'inv>(
        parts: ImportStoreBodyParts<'inv>,
        limits: ResourceLimits,
        control: ImportOperationControl,
    ) -> (ImportStoreSessionOwner<'inv>, PhysicalStorageAccount) {
        let bootstrap =
            try_import_store_bootstrap(&limits).expect("test import store bootstrap must be valid");
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1)
                .expect("test factory limits are valid"),
        )
        .expect("test account factory must allocate");
        let account = factory
            .try_create_account(
                PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX)
                    .expect("test account limits are valid"),
            )
            .expect("test physical account must allocate");
        let owner = ImportStoreSessionOwner::try_start_in_body(parts, control, &account, bootstrap)
            .expect("the import store owner must start");
        drop(factory);
        (owner, account)
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn run_scene_body(
        root: &mut ImportStoreInvocationRoot,
        limits: ResourceLimits,
        control: ImportOperationControl,
        outcome: ImportParserOutcome,
        body: impl for<'call> FnMut(&mut ImportStoreSessionOwner<'call>, &PhysicalStorageAccount),
    ) -> (
        Result<ImportStoreTerminalOutcome, ImportStoreActivationError>,
        PhysicalStorageAccount,
    ) {
        let (request, account) = request_scene_body(root, limits, control, outcome, body);
        let prepared =
            request.and_then(|(finish, request)| scene_activation::finish_scene(finish, request));
        (prepared, account)
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn request_scene_body<'inv>(
        root: &'inv mut ImportStoreInvocationRoot,
        limits: ResourceLimits,
        control: ImportOperationControl,
        outcome: ImportParserOutcome,
        mut body: impl for<'call> FnMut(&mut ImportStoreSessionOwner<'call>, &PhysicalStorageAccount),
    ) -> (
        Result<(ImportStoreFinish<'inv>, ImportStoreFinishRequest), ImportStoreActivationError>,
        PhysicalStorageAccount,
    ) {
        let mut startup = Some((limits, control, outcome));
        let mut account = None;
        let mut request = None;
        let finish = {
            let account = &mut account;
            let request = &mut request;
            root.run_body(move |parts, disposition| {
                let (limits, control, outcome) = startup.take().unwrap();
                let (mut owner, started_account) =
                    start_store_owner_in_body(parts, limits, control);
                body(&mut owner, &started_account);
                *request = Some(owner.request_finish(disposition, outcome));
                *account = Some(started_account);
            })
        };
        let requested = match request.expect("the body must record its exact request result") {
            Ok(request) => Ok((
                finish.expect("the requested stage must survive retained body cleanup"),
                request,
            )),
            Err(cause) => Err(cause),
        };
        (
            requested,
            account.expect("the body must retain its physical account"),
        )
    }

    fn inspect_store_body(
        body: impl for<'call> FnOnce(&mut ImportStoreSessionOwner<'call>, &PhysicalStorageAccount),
    ) {
        let mut root = ImportStoreInvocationRoot::new();
        let mut body = Some(body);
        let (requested, account) = request_scene_body(
            &mut root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            move |owner, account| body.take().unwrap()(owner, account),
        );
        let (operation, request) =
            requested.expect("the inspected body must record its actual disposition");
        drop(request);
        drop(operation);
        drop(root);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    fn with_root<R>(
        owner: &mut ImportStoreSessionOwner<'_>,
        action: impl for<'loan, 'op> FnOnce(
            &mut ImportRootExecution<'loan, 'op>,
        ) -> Result<R, ImportStoreHostError>,
    ) -> Result<R, ImportStoreHostError> {
        owner.with_root_execution(action)
    }

    fn charge_observed_prefix(
        owner: &mut ImportStoreSessionOwner<'_>,
        dimension: ImportDimension,
        amount: u64,
    ) {
        let key = owner.storage[0].vocabulary.dimension(dimension);
        with_root(owner, |exec| {
            let layout = exec
                .raw
                .bind_group([key])
                .expect("the observed prefix must bind the real store key");
            exec.raw
                .charge_observed_bound(layout, [amount])
                .expect("the observed prefix must complete on the real operation");
            Ok(())
        })
        .expect("the observed prefix must finish its root loan");
    }

    #[derive(Clone)]
    struct CancelOnSignalPoll {
        polls: Arc<AtomicUsize>,
        cancel_on: Arc<AtomicUsize>,
    }

    impl CancelOnSignalPoll {
        fn new() -> Self {
            Self {
                polls: Arc::new(AtomicUsize::new(0)),
                cancel_on: Arc::new(AtomicUsize::new(usize::MAX)),
            }
        }

        fn cancel_after_additional_polls(&self, additional: usize) {
            let current = self.polls.load(Ordering::Acquire);
            self.cancel_on.store(
                current
                    .checked_add(additional)
                    .expect("test cancellation poll threshold must fit usize"),
                Ordering::Release,
            );
        }
    }

    impl CancellationSignal for CancelOnSignalPoll {
        fn is_cancelled(&self) -> bool {
            let poll = self.polls.fetch_add(1, Ordering::AcqRel) + 1;
            poll >= self.cancel_on.load(Ordering::Acquire)
        }
    }

    fn with_two_node_construction_parent<R>(
        child_parent: NodeLocalId,
        action: impl for<'input> FnOnce(SceneConstruction<'input>) -> R,
    ) -> R {
        let provenance = [ProvenanceLocalId::new(0)];
        let operation_kind = OperationKind::Generated;
        let provenance_nodes = [ProvenanceNodeAuthoring::operation(
            ProvenanceOperationAuthoring::new(
                &operation_kind,
                OptionsDigest::sha256([0; 32]),
                &[],
                &[],
            ),
        )];
        let owner_provenance = [
            OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &provenance),
            OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &provenance),
            OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), &provenance),
            OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(1)), &provenance),
        ];
        let roots = [NodeLocalId::new(0)];
        let nodes = [
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            ),
            NodeAuthoringNode::new(
                Presence::Present(NodeParent::new(child_parent, 0)),
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            ),
        ];
        let input = SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::empty(),
            DeformationAuthoringBatch::empty(),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::new(
                LineageAuthoringBatch::new(&[], &[], &provenance_nodes, &owner_provenance),
                MetadataAuthoringBatch::empty(),
            ),
        );
        let construction = SceneConstruction::try_new(input, SceneValidationLimits::default())
            .expect("the complete node-only batch must form one authority-free Scene construction");
        action(construction)
    }

    fn with_two_node_construction<R>(
        action: impl for<'input> FnOnce(SceneConstruction<'input>) -> R,
    ) -> R {
        with_two_node_construction_parent(NodeLocalId::new(0), action)
    }

    #[allow(
        clippy::result_large_err,
        reason = "the integration helper preserves the exact allocation-free activation error chain"
    )]
    pub(super) fn submit_two_node(
        owner: &mut ImportStoreSessionOwner<'_>,
    ) -> Result<(), ImportStoreActivationError> {
        with_two_node_construction(|construction| owner.submit_scene(construction))
    }

    #[allow(
        clippy::result_large_err,
        reason = "the integration helper preserves the exact allocation-free authoring rejection chain"
    )]
    pub(super) fn submit_invalid_parent(
        owner: &mut ImportStoreSessionOwner<'_>,
    ) -> Result<(), ImportStoreActivationError> {
        with_two_node_construction_parent(NodeLocalId::new(2), |construction| {
            owner.submit_scene(construction)
        })
    }

    #[test]
    fn bootstrap_maps_the_complete_import_vocabulary_into_one_store_domain() {
        assert_eq!(IMPORT_STORE_CATALOG.namespace(), *b"baozi-import-led");
        assert_eq!(IMPORT_STORE_CATALOG.revision().get(), 3);
        let bootstrap = try_import_store_bootstrap(&ResourceLimits::default())
            .expect("default import store bootstrap must be valid");
        let ImportStoreBootstrap {
            vocabulary,
            ledger_plan,
            start_plan: _,
        } = bootstrap;

        assert_eq!(ledger_plan.phase_count(), ImportLedgerPhase::ALL.len());
        assert_eq!(
            ledger_plan.dimension_count(),
            IMPORT_STORE_EVIDENCE_DIMENSION_COUNT
        );
        for (phase, key) in vocabulary.phases {
            assert_eq!(
                ledger_plan.domain().resolve_phase(key),
                Some(import_phase_semantic_id(phase))
            );
        }
        for ((dimension, key), expected) in
            vocabulary.dimensions.into_iter().zip(ImportDimension::ALL)
        {
            assert_eq!(dimension, expected);
            assert_eq!(
                ledger_plan.domain().resolve_dimension(key),
                Some(import_dimension_semantic_id(dimension))
            );
        }
        assert_eq!(
            ledger_plan
                .domain()
                .resolve_dimension(vocabulary.outcome_evidence_dimension()),
            Some(STARTUP_OUTCOME_EVIDENCE_SEMANTIC)
        );
        assert_eq!(
            ledger_plan
                .domain()
                .resolve_dimension(vocabulary.scene_publication_dimension()),
            Some(SCENE_PUBLICATIONS_SEMANTIC)
        );
    }

    #[test]
    fn bootstrap_starts_and_resolves_one_session_outcome_owner() {
        let bootstrap = try_import_store_bootstrap(&ResourceLimits::default())
            .expect("default import store bootstrap must be valid");
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1)
                .expect("test factory limits are valid"),
        )
        .expect("test account factory must allocate");
        let account = factory
            .try_create_account(
                PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX)
                    .expect("test account limits are valid"),
            )
            .expect("test physical account must allocate");
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let mut bootstrap = Some(bootstrap);
        let mut request = None;
        let finish = invocation_root
            .run_body(|parts, disposition| {
                let owner = ImportStoreSessionOwner::try_start_in_body(
                    parts,
                    ImportOperationControl::default(),
                    &account,
                    bootstrap.take().unwrap(),
                )
                .expect("the bootstrap must start one dormant session outcome owner");
                request = Some(
                    owner
                        .request_finish(disposition, ImportParserOutcome::Rejected)
                        .unwrap(),
                );
            })
            .unwrap();
        let published = scene_activation::finish_scene(finish, request.unwrap())
            .expect("the session failure baseline must prepare");
        assert!(!published.is_success());
        assert!(matches!(
            published.ledger_evidence().header().terminal_cause(),
            baozi_operation::StoreTerminalCause::Failure(cause)
                if cause.code() == IMPORT_SCENE_NOT_SUBMITTED_CODE
        ));
        drop(published);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn session_owner_drives_node_scene_success_on_the_same_import_ledger() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                with_root(owner, |exec| {
                    let group = exec.bind_group([ImportDimension::DetectionWork])?;
                    exec.run_fallible_action(&group, [1], || Ok::<_, ()>(()))?
                        .expect("the producer detection unit must complete");
                    Ok(())
                })
                .expect("producer work must remain on the sole import ledger");
                submit_two_node(owner)
                    .expect("the import owner must activate the exact NodeScene request");
                owner
                    .poll_parser_boundary()
                    .expect("parser polling cannot resume after Scene submission");
            },
        );
        let terminal = prepared.expect("the accepted centrally validated candidate must prepare");
        let terminal_evidence = terminal.ledger_evidence();
        assert!(
            terminal.is_success(),
            "NodeScene terminal cause: {:?}; work: {:?}; canonical: {:?}; evidence: {:?}",
            terminal_evidence.header().terminal_cause(),
            terminal_evidence
                .dimension_by_semantic(import_dimension_semantic_id(ImportDimension::WorkUnits)),
            terminal_evidence.dimension_by_semantic(SCENE_PUBLICATIONS_SEMANTIC),
            terminal_evidence.dimension_by_semantic(STARTUP_OUTCOME_EVIDENCE_SEMANTIC),
        );
        let evidence = terminal_evidence;
        assert!(matches!(
            evidence.header().terminal_cause(),
            StoreTerminalCause::Success
        ));
        let detection = evidence
            .dimension_by_semantic(import_dimension_semantic_id(ImportDimension::DetectionWork))
            .expect("the terminal ledger retains producer work before Scene submission");
        assert_eq!(detection.attempted(), 1);
        assert_eq!(detection.consumed(), 1);
        let work = evidence
            .dimension_by_semantic(import_dimension_semantic_id(ImportDimension::WorkUnits))
            .expect("the terminal ledger retains canonical work");
        assert!(work.attempted() > 0);
        assert_eq!(work.attempted(), work.consumed());
        let canonical = evidence
            .dimension_by_semantic(SCENE_PUBLICATIONS_SEMANTIC)
            .expect("the terminal ledger retains the private canonical destination");
        assert_eq!(canonical.committed_canonical_output(), 1);
        let outcome_evidence = evidence
            .dimension_by_semantic(STARTUP_OUTCOME_EVIDENCE_SEMANTIC)
            .expect("the terminal ledger retains the private evidence destination");
        assert_eq!(
            outcome_evidence.published_outcome_evidence(),
            STARTUP_OUTCOME_EVIDENCE_AMOUNT
        );

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn scene_submission_keeps_parser_scratch_until_parser_cleanup() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, account| {
                let parser_scratch = with_root(owner, |exec| {
                    exec.reserve(
                        ImportLedgerPhase::FormatNormalization,
                        ImportDimension::ScratchBytes,
                        8,
                    )
                })
                .expect("parser scratch must remain live until Scene submission returns");

                submit_two_node(owner)
                    .expect("Scene submission must allow parser scratch until parser cleanup");
                assert!(account.snapshot().live_retained_bytes() >= 8);
                drop(parser_scratch);
            },
        );
        let terminal = prepared.expect("the quiescent validated Scene must prepare");
        assert!(terminal.is_success());

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn consuming_finalization_preserves_scene_and_unique_terminal_evidence() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let mut request = None;
        let mut account = None;
        let finish = invocation_root
            .run_body(|parts, disposition| {
                let (mut owner, started_account) = start_store_owner_in_body(
                    parts,
                    ResourceLimits::default(),
                    ImportOperationControl::default(),
                );
                submit_two_node(&mut owner)
                    .expect("the import owner must activate the exact NodeScene request");
                request = Some(
                    owner
                        .request_finish(disposition, ImportParserOutcome::Accepted)
                        .unwrap(),
                );
                account = Some(started_account);
            })
            .unwrap();
        let account = account.unwrap();
        let outcome = finish_scene(finish, request.unwrap())
            .expect("the accepted candidate must finish through one consuming terminal seam");

        let ImportStoreTerminalOutcome::Success { scene, evidence } = &outcome else {
            panic!("the accepted candidate must preserve the successful Scene owners")
        };
        assert_eq!(evidence.cause(), ImportStoreTerminalCause::Success);
        assert_eq!(scene.node_count(), 2);
        assert_eq!(evidence.committed_scene_publications(), 1);
        assert_eq!(
            evidence
                .terminal_dimension(ImportStoreTerminalDimension::StartupOutcomeEvidence)
                .unwrap()
                .published_outcome_evidence(),
            STARTUP_OUTCOME_EVIDENCE_AMOUNT,
        );
        assert!(matches!(
            evidence.ledger.header().terminal_cause(),
            StoreTerminalCause::Success
        ));

        drop(outcome);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn retained_body_capture_releases_scratch_before_final_progress() {
        struct Capture {
            scratch: Option<ImportStoreReservation>,
            dropped: Arc<AtomicBool>,
        }

        impl Capture {
            fn retain(&mut self, scratch: ImportStoreReservation) {
                self.scratch = Some(scratch);
            }
        }

        impl Drop for Capture {
            fn drop(&mut self) {
                drop(self.scratch.take());
                self.dropped.store(true, Ordering::Release);
            }
        }

        let capture_dropped = Arc::new(AtomicBool::new(false));
        let final_observed = Arc::new(AtomicBool::new(false));
        let observed_capture = Arc::clone(&capture_dropped);
        let observed_final = Arc::clone(&final_observed);
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: baozi_operation::ProgressEvent<
                ImportProgressPhase,
                ImportProgressUnit,
            >| {
                if event.phase() == ImportProgressPhase::Finalize {
                    assert!(observed_capture.load(Ordering::Acquire));
                    observed_final.store(true, Ordering::Release);
                }
                baozi_operation::ProgressDecision::Continue
            },
        );
        let mut capture = Capture {
            scratch: None,
            dropped: Arc::clone(&capture_dropped),
        };
        let mut root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut root,
            ResourceLimits::default(),
            control,
            ImportParserOutcome::Accepted,
            move |owner, _account| {
                let scratch = with_root(owner, |exec| {
                    exec.reserve(
                        ImportLedgerPhase::FormatNormalization,
                        ImportDimension::ScratchBytes,
                        8,
                    )
                })
                .unwrap();
                capture.retain(scratch);
                submit_two_node(owner).unwrap();
            },
        );
        let terminal = prepared.unwrap();
        assert!(terminal.is_success());
        assert!(capture_dropped.load(Ordering::Acquire));
        assert!(final_observed.load(Ordering::Acquire));
        assert_eq!(terminal.evidence().current_live_bytes(), 0);
        assert_eq!(terminal.evidence().active_reservations(), 0);
        drop(terminal);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn session_owner_without_scene_submission_prepares_requested_terminal_on_the_same_ledger() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                with_root(owner, |exec| {
                    let group = exec.bind_group([ImportDimension::DetectionWork])?;
                    exec.run_fallible_action(&group, [1], || Ok::<_, ()>(()))?
                        .expect("the producer detection unit must complete");
                    Ok(())
                })
                .expect("producer work must remain on the sole import ledger");
            },
        );
        let terminal =
            prepared.expect("an import without a Scene must prepare the pre-admitted fallback");
        assert!(!terminal.is_success());
        assert!(matches!(
            terminal.ledger_evidence().header().terminal_cause(),
            StoreTerminalCause::Failure(cause)
                if cause.code() == IMPORT_SCENE_NOT_SUBMITTED_CODE
        ));

        let evidence = terminal.evidence();
        assert_eq!(
            evidence.cause().class(),
            ImportStoreTerminalClass::Requested
        );
        assert_eq!(
            evidence.cause().code(),
            Some(IMPORT_SCENE_NOT_SUBMITTED_CODE)
        );
        let detection = evidence
            .dimension(ImportDimension::DetectionWork)
            .expect("the terminal must retain pre-activation producer work");
        assert_eq!(detection.attempted(), 1);
        assert_eq!(detection.consumed(), 1);
        let canonical = evidence
            .terminal_dimension(ImportStoreTerminalDimension::ScenePublications)
            .expect("the terminal must project the private canonical destination");
        assert_eq!(canonical.committed_canonical_output(), 0);

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn fallback_preserves_error_storage_until_its_actual_owner_drops() {
        let mut root = ImportStoreInvocationRoot::new();
        let mut retained_context = None;
        let mut context_bytes = 0;
        let (terminal, account) = run_scene_body(
            &mut root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _| {
                let source = baozi_io::AssetPath::new("models/fallback.asset").unwrap();
                let (context, storage) = owner
                    .with_root_execution(|execution| {
                        crate::DependencyFailureContext::try_capture(
                            execution,
                            &baozi_io::AuthorityDomain::new(),
                            &source,
                            &crate::DependencyRoleId::new("test.fallback").unwrap(),
                            "missing.bin",
                            None,
                            None,
                        )
                    })
                    .unwrap();
                context_bytes = storage.bytes();
                retained_context = Some(crate::outcome::AccountedErrorContext::new(
                    crate::ImportCause::Scope(crate::ScopeAbort::with_dependency_context(
                        ScopeAbortCause::DescriptorContract {
                            code: "test-fallback",
                        },
                        context,
                    )),
                    Some(storage),
                ));
            },
        );
        let terminal = terminal.unwrap();
        let context = retained_context.unwrap();
        assert!(!terminal.is_success());
        assert_eq!(terminal.evidence().current_live_bytes(), 0);
        assert_eq!(terminal.evidence().active_reservations(), 0);
        assert!(account.snapshot().live_retained_bytes() >= context_bytes);
        assert!(context.cause().dependency_context().is_some());
        drop(terminal);
        assert_eq!(account.snapshot().live_retained_bytes(), context_bytes);
        drop(context);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn terminal_projection_maps_the_complete_import_vocabulary() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, _account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                submit_two_node(owner)
                    .expect("the import owner must activate the exact NodeScene request");
            },
        );
        let terminal = prepared.expect("the accepted centrally validated candidate must prepare");

        let evidence = terminal.evidence();
        assert_eq!(evidence.cause(), ImportStoreTerminalCause::Success);
        assert_eq!(evidence.cause().class(), ImportStoreTerminalClass::Success);
        assert_eq!(evidence.cause().code(), None);
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
        assert_eq!(evidence.phases().len(), ImportLedgerPhase::ALL.len());
        assert_eq!(evidence.dimensions().len(), ImportDimension::ALL.len());
        assert_eq!(
            evidence.terminal_dimensions().len(),
            ImportStoreTerminalDimension::ALL.len()
        );
        for expected_phase in ImportLedgerPhase::ALL {
            let phase = evidence
                .phase(expected_phase)
                .expect("every import phase must be projected");
            assert_eq!(phase.phase(), expected_phase);
            assert_eq!(phase.current_live_bytes(), 0);
        }
        for dimension in ImportDimension::ALL {
            let projected = evidence
                .dimension(dimension)
                .expect("every import dimension must be projected");
            assert_eq!(projected.dimension(), dimension);
            assert_eq!(projected.current_live_bytes(), 0);
            assert_eq!(projected.pending_publication(), 0);
        }
        for dimension in ImportStoreTerminalDimension::ALL {
            let projected = evidence
                .terminal_dimension(dimension)
                .expect("every terminal-only dimension must be projected");
            assert_eq!(projected.dimension(), dimension);
            assert_eq!(projected.current_live_bytes(), 0);
            assert_eq!(projected.pending_publication(), 0);
        }
    }

    #[test]
    fn terminal_projection_preserves_original_cause_authority_for_a_rejected_parser() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, _account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                submit_two_node(owner)
                    .expect("the import owner must activate the exact NodeScene request");
            },
        );
        let terminal = prepared.expect("a rejected parser must prepare its candidate as a failure");
        let StoreTerminalCause::Failure(header_cause) =
            terminal.ledger_evidence().header().terminal_cause()
        else {
            panic!("a rejected parser must publish a failure cause")
        };

        let evidence = terminal.evidence();
        assert_eq!(
            evidence.cause().class(),
            ImportStoreTerminalClass::Requested
        );
        assert_eq!(evidence.cause().code(), Some(header_cause.code()));
        assert_eq!(header_cause.code(), 0x494d_0004);
        assert!(matches!(
            &terminal,
            ImportStoreTerminalOutcome::MinimalFallback {
                cause_authority: ImportStoreFailureCauseAuthority::OriginalImport,
                ..
            }
        ));
    }

    #[test]
    fn terminal_projection_reads_requested_cause_from_authoring_rejection() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, _account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                let result = submit_invalid_parent(owner);
                assert!(matches!(
                    result,
                    Err(ImportStoreActivationError::SceneValidation(
                        baozi_core::SceneValidationError::ParentOutOfRange {
                            node: 1,
                            parent: 2,
                            node_count: 2,
                        }
                    ))
                ));
            },
        );
        let terminal = prepared.expect("the authoring rejection must retain its exact terminal");
        let StoreTerminalCause::Failure(header_cause) =
            terminal.ledger_evidence().header().terminal_cause()
        else {
            panic!("an authoring rejection must publish a failure cause")
        };

        let evidence = terminal.evidence();
        assert_eq!(
            evidence.cause().class(),
            ImportStoreTerminalClass::Requested
        );
        assert_eq!(evidence.cause().code(), Some(header_cause.code()));
        assert!(matches!(
            &terminal,
            ImportStoreTerminalOutcome::MinimalFallback {
                cause_authority: ImportStoreFailureCauseAuthority::SceneValidation(
                    baozi_core::SceneValidationError::ParentOutOfRange {
                        node: 1,
                        parent: 2,
                        node_count: 2,
                    }
                ),
                ..
            }
        ));
    }

    #[test]
    fn terminal_projection_maps_product_graph_header_class() {
        assert_eq!(
            import_terminal_failure_class(StorePreparationFailureClass::ProductGraph),
            ImportStoreTerminalFailureClass::ProductGraph
        );
    }

    #[test]
    fn terminal_projection_reads_control_cause_from_cancelled_scene_terminal() {
        let cancellation = CancelOnSignalPoll::new();
        cancellation.cancel_after_additional_polls(1);
        let control = ImportOperationControl::default().with_cancellation(cancellation);
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, _account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            control,
            ImportParserOutcome::Rejected,
            |owner, _account| {
                assert!(matches!(
                    submit_two_node(owner),
                    Err(ImportStoreActivationError::Control(
                        ControlCause::Cancelled {
                            origin: CancellationOrigin::Signal
                        }
                    ))
                ));
            },
        );
        let terminal = prepared.expect("cancelled authoring must retain its exact terminal");
        assert!(matches!(
            terminal.control_cause(),
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        ));
        let StoreTerminalCause::Failure(header_cause) =
            terminal.ledger_evidence().header().terminal_cause()
        else {
            panic!("cancelled authoring must publish a failure cause")
        };

        let evidence = terminal.evidence();
        assert_eq!(evidence.cause().class(), ImportStoreTerminalClass::Control);
        assert_eq!(evidence.cause().code(), Some(header_cause.code()));
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
    }

    #[test]
    fn terminal_projection_reads_ledger_cause_from_exhausted_scene_work() {
        let limits = ResourceLimits {
            max_work_units: 10,
            ..ResourceLimits::default()
        };
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, _account) = run_scene_body(
            &mut invocation_root,
            limits,
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                submit_two_node(owner).expect_err("work exhaustion must reject construction");
            },
        );
        let terminal = prepared.expect("work exhaustion must retain its exact terminal");
        let StoreTerminalCause::Failure(header_cause) =
            terminal.ledger_evidence().header().terminal_cause()
        else {
            panic!("work exhaustion must publish a failure cause")
        };

        let evidence = terminal.evidence();
        assert_eq!(evidence.cause().class(), ImportStoreTerminalClass::Ledger);
        assert_eq!(evidence.cause().code(), Some(header_cause.code()));
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
    }

    #[test]
    fn rejected_parser_cannot_commit_or_publish_its_validated_candidate() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                submit_two_node(owner)
                    .expect("the import owner must activate the exact NodeScene request");
                assert_eq!(
                    owner
                        .completed_scene_boundary()
                        .expect("the private candidate boundary must remain observable"),
                    Some(scene_activation::ImportStoreSceneBoundary::Validated)
                );
            },
        );
        let terminal = prepared.expect("a rejected parser must prepare its candidate as a failure");
        assert!(!terminal.is_success());
        assert!(matches!(
            terminal.ledger_evidence().header().terminal_cause(),
            StoreTerminalCause::Failure(_)
        ));
        let evidence = terminal.evidence();
        let canonical = evidence
            .terminal_dimension(ImportStoreTerminalDimension::ScenePublications)
            .expect("the rejected candidate must retain its canonical destination evidence");
        assert_eq!(canonical.pending_publication(), 0);
        assert_eq!(canonical.committed_canonical_output(), 0);
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn independent_parser_outcomes_do_not_cross_pending_candidates() {
        let mut left_root = ImportStoreInvocationRoot::new();
        let mut right_root = ImportStoreInvocationRoot::new();
        let prepare = |owner: &mut ImportStoreSessionOwner<'_>, amount| {
            charge_observed_prefix(owner, ImportDimension::DetectionWork, amount);
            submit_two_node(owner).expect("each owner must retain its own validated candidate");
        };
        let (left, left_account) = request_scene_body(
            &mut left_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| prepare(owner, 1),
        );
        let (right, right_account) = request_scene_body(
            &mut right_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| prepare(owner, 2),
        );
        let (left_finish, left_request) = left.unwrap();
        let (right_finish, right_request) = right.unwrap();
        let left_terminal = scene_activation::finish_scene(left_finish, left_request)
            .expect("the left parser must accept only its own candidate");
        let right_terminal = scene_activation::finish_scene(right_finish, right_request)
            .expect("the right parser must reject only its own candidate");
        assert!(left_terminal.is_success());
        assert!(!right_terminal.is_success());
        assert!(matches!(
            &right_terminal,
            ImportStoreTerminalOutcome::MinimalFallback {
                cause_authority: ImportStoreFailureCauseAuthority::OriginalImport,
                ..
            }
        ));
        for (terminal, amount) in [(&left_terminal, 1), (&right_terminal, 2)] {
            let detection = terminal
                .evidence()
                .dimension(ImportDimension::DetectionWork)
                .expect("each terminal must retain its own producer prefix");
            assert_eq!(detection.attempted(), amount);
            assert_eq!(detection.consumed(), amount);
        }

        drop(left_terminal);
        drop(right_terminal);
        for account in [left_account, right_account] {
            let released = account.snapshot();
            assert_eq!(released.live_retained_bytes(), 0);
            assert_eq!(released.live_retained_allocations(), 0);
            assert!(!released.poisoned());
        }
    }

    #[test]
    fn sibling_scenes_keep_their_publication_and_ledger_inseparable() {
        let mut left_root = ImportStoreInvocationRoot::new();
        let mut right_root = ImportStoreInvocationRoot::new();
        let prepare = |owner: &mut ImportStoreSessionOwner<'_>, amount| {
            charge_observed_prefix(owner, ImportDimension::DetectionWork, amount);
        };
        let (left, left_account) = request_scene_body(
            &mut left_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                prepare(owner, 3);
                submit_two_node(owner).expect("the left owner must activate its candidate");
            },
        );
        let (right, right_account) = request_scene_body(
            &mut right_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                prepare(owner, 7);
                submit_two_node(owner).expect("the right owner must activate its candidate");
            },
        );
        let (left_finish, left_request) = left.unwrap();
        let (right_finish, right_request) = right.unwrap();
        let left = scene_activation::finish_scene(left_finish, left_request)
            .expect("the left Scene must prepare its exact success owners");
        let right = scene_activation::finish_scene(right_finish, right_request)
            .expect("the right Scene must prepare its exact success owners");

        let ImportStoreTerminalOutcome::Success {
            scene: left_scene, ..
        } = &left
        else {
            panic!("the left publication must retain its successful Scene")
        };
        let ImportStoreTerminalOutcome::Success {
            scene: right_scene, ..
        } = &right
        else {
            panic!("the right publication must retain its successful Scene")
        };
        assert_ne!(left_scene.generation(), right_scene.generation());
        for (terminal, amount) in [(&left, 3), (&right, 7)] {
            let detection = terminal
                .evidence()
                .dimension(ImportDimension::DetectionWork)
                .unwrap();
            assert_eq!(detection.attempted(), amount);
            assert_eq!(detection.consumed(), amount);
            assert_eq!(
                terminal.evidence().cause(),
                ImportStoreTerminalCause::Success
            );
        }
        drop((left, right));
        drop((left_root, right_root));

        for account in [left_account, right_account] {
            let released = account.snapshot();
            assert_eq!(released.live_retained_bytes(), 0);
            assert_eq!(released.live_retained_allocations(), 0);
            assert!(!released.poisoned());
        }
    }

    #[test]
    fn raw_second_scene_submission_rejects_even_when_the_parser_accepts() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, account| {
                submit_two_node(owner)
                    .expect("the first Scene request must install its pending owner");
                let first_pending = account.snapshot();
                let second = submit_invalid_parent(owner);
                assert!(matches!(
                    second,
                    Err(ImportStoreActivationError::StoreUnavailable(
                        ImportStoreHostError::OperationConsumed
                    ))
                ));
                assert_eq!(account.snapshot(), first_pending);
                assert_eq!(
                    owner
                        .completed_scene_boundary()
                        .expect("the first candidate must retain its validation boundary"),
                    Some(scene_activation::ImportStoreSceneBoundary::Validated)
                );
            },
        );
        let terminal =
            prepared.expect("a swallowed duplicate must retain the original fallback owner");
        assert!(!terminal.is_success());
        assert_eq!(terminal.evidence().committed_scene_publications(), 0);
        assert_eq!(terminal.evidence().cause().code(), Some(0x494d_0003));

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn authoring_rejection_defers_terminal_prepare_until_parser_storage_is_released() {
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, account| {
                let parser_scratch = with_root(owner, |exec| {
                    exec.reserve(
                        ImportLedgerPhase::FormatNormalization,
                        ImportDimension::ScratchBytes,
                        8,
                    )
                })
                .expect("parser scratch must remain live across the synchronous Scene submission");
                let result = submit_invalid_parent(owner);
                assert!(matches!(
                    result,
                    Err(ImportStoreActivationError::SceneValidation(
                        baozi_core::SceneValidationError::ParentOutOfRange {
                            node: 1,
                            parent: 2,
                            node_count: 2,
                        }
                    ))
                ));
                let pending = account.snapshot();
                assert!(pending.live_retained_bytes() >= 8);
                assert!(pending.live_retained_allocations() > 0);
                assert!(!pending.poisoned());

                drop(parser_scratch);
            },
        );
        let terminal =
            prepared.expect("the quiescent session must prepare its deferred authoring failure");
        assert!(!terminal.is_success());
        assert!(matches!(
            terminal.ledger_evidence().header().terminal_cause(),
            StoreTerminalCause::Failure(_)
        ));

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn ledger_rejection_can_prepare_deferred_terminal_after_the_session_is_quiescent() {
        let limits = ResourceLimits {
            max_open_assets: 0,
            ..ResourceLimits::default()
        };
        let mut invocation_root = ImportStoreInvocationRoot::new();
        let (prepared, account) = run_scene_body(
            &mut invocation_root,
            limits,
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                let failure = with_root(owner, |exec| {
                    exec.charge_attempted(ImportDimension::AssetOpen, 1)
                })
                .expect_err("the zero asset-open budget must latch one ledger failure");
                assert!(matches!(failure, ImportStoreHostError::Ledger(_)));

                assert!(submit_invalid_parent(owner).is_err());
            },
        );
        let terminal = prepared
            .expect("a quiescent ledger rejection must still prepare its terminal evidence");
        assert!(!terminal.is_success());
        let evidence = terminal.evidence();
        assert_eq!(evidence.cause().class(), ImportStoreTerminalClass::Ledger);

        drop(terminal);
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
    }

    #[test]
    fn dropping_a_pending_scene_owner_releases_unpublished_storage() {
        let mut root = ImportStoreInvocationRoot::new();
        let (request, account) = request_scene_body(
            &mut root,
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _| submit_two_node(owner).unwrap(),
        );
        let (operation, request) = request.unwrap();
        drop(request);
        drop(operation);
        drop(root);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn split_parser_accounting_and_storage_share_disjoint_execution_capabilities() {
        inspect_store_body(|owner, _account| {
            with_root(owner, |exec| {
                let baseline = exec
                    .dimension_state(ImportDimension::ScratchBytes)
                    .expect("startup scratch storage remains observable")
                    .live_bytes();

                exec.charge_attempted(ImportDimension::DecodeWork, 2)
                    .expect("the parser admits its exact decode envelope");
                let reservation = exec
                    .reserve(
                        ImportLedgerPhase::BackendDecode,
                        ImportDimension::ScratchBytes,
                        8,
                    )
                    .expect("metered storage uses the same operation between work charges");
                exec.charge_consumed(ImportDimension::DecodeWork, 1)
                    .expect("the first completed decode prefix is retained");
                exec.charge_consumed_batch(&[(ImportDimension::DecodeWork, 1)])
                    .expect("the final completed prefix is retained");

                let decode = exec
                    .dimension_state(ImportDimension::DecodeWork)
                    .expect("decode work remains observable");
                assert_eq!(decode.attempted(), 2);
                assert_eq!(decode.consumed(), 2);
                assert_eq!(
                    exec.dimension_state(ImportDimension::ScratchBytes)
                        .expect("scratch storage remains on the same operation")
                        .live_bytes(),
                    baseline + reservation.bytes()
                );

                drop(reservation);
                assert_eq!(
                    exec.dimension_state(ImportDimension::ScratchBytes)
                        .expect("dropping the reservation updates the same operation")
                        .live_bytes(),
                    baseline
                );
                Ok(())
            })
            .expect("the dormant owner must lend execution");
        });
    }

    #[test]
    fn execution_reservations_remain_bound_to_the_import_operation() {
        inspect_store_body(|owner, _account| {
            with_root(owner, |exec| {
                let mut reservation = exec
                    .reserve(
                        ImportLedgerPhase::Detection,
                        ImportDimension::ScratchBytes,
                        8,
                    )
                    .expect("execution must reserve import scratch through the retained operation");
                assert_eq!(reservation.bytes(), 8);
                exec.validate_live_owner(&reservation)
                    .expect("the import wrapper must preserve the sole operation owner");

                exec.resize(&mut reservation, 16)
                    .expect("the same execution must resize its reservation");
                assert_eq!(reservation.bytes(), 16);
                exec.transition(
                    &mut reservation,
                    ImportLedgerPhase::DependencyAcquisition,
                    ImportDimension::DependencyBytes,
                    12,
                )
                .expect("the same execution must transition its reservation");
                assert_eq!(reservation.bytes(), 12);
                exec.validate_live_owner(&reservation)
                    .expect("transition must preserve the sole operation owner");
                assert_eq!(
                    exec.dimension_state(ImportDimension::DependencyBytes)
                        .expect("the transitioned dimension must be observable")
                        .live_bytes(),
                    12
                );

                drop(reservation);
                assert_eq!(
                    exec.dimension_state(ImportDimension::DependencyBytes)
                        .expect("dropping the reservation must update the same operation")
                        .live_bytes(),
                    0
                );
                Ok(())
            })
            .expect("the dormant owner must lend execution");
        });
    }

    #[test]
    #[allow(
        clippy::result_large_err,
        reason = "the completion-denial test retains the real inline ledger cause without failure-path allocation"
    )]
    fn execution_tightens_import_policy_without_exposing_store_keys() {
        inspect_store_body(|owner, _account| {
            let key = owner.storage[0]
                .vocabulary
                .dimension(ImportDimension::DetectionWork);
            with_root(owner, |exec| {
                exec.tighten_dimension_policy(
                    ImportDimension::DetectionWork,
                    DimensionPolicy::counter(3, 2, 0),
                )
                .expect("the import execution must tighten its own qualified dimension");

                let group = exec.raw.bind_group([key]).unwrap();
                let mut completed = false;
                let result = exec.raw.run_observed_action(group, [3], || {
                    completed = true;
                });
                assert!(
                    !completed,
                    "the tightened action budget rejects before execution"
                );
                assert!(matches!(result, Err(StoreRuntimeError::Ledger(_))));
                let state = exec
                    .dimension_state(ImportDimension::DetectionWork)
                    .expect("the tightened dimension must remain observable");
                assert_eq!(state.attempted(), 3);
                assert_eq!(state.consumed(), 0);
                Ok(())
            })
            .expect("the dormant owner must lend execution");
        });
    }

    #[test]
    fn execution_projects_runtime_ledger_keys_back_to_import_semantics() {
        inspect_store_body(|owner, _account| {
            with_root(owner, |exec| {
                exec.tighten_dimension_policy(
                    ImportDimension::DetectionWork,
                    DimensionPolicy::counter(1, 1, 0),
                )
                .expect("the detection policy must tighten before work");

                let cause = exec
                    .charge_attempted(ImportDimension::DetectionWork, 2)
                    .expect_err("the attempted prefix crosses the tightened limit");
                assert!(matches!(
                    &cause,
                    ImportStoreHostError::Ledger(LedgerCause::LimitExceeded {
                        dimension,
                        value,
                        limit,
                        ..
                    }) if *dimension == ImportDimension::DetectionWork && *value == 2 && *limit == 1
                ));

                let projected = cause.into_scope_abort_cause();
                assert!(matches!(
                    projected,
                    ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                        dimension: ImportDimension::DetectionWork,
                        value: 2,
                        limit: 1,
                        ..
                    })
                ));
                Ok(())
            })
            .expect("the dormant owner must lend execution");
        });
    }

    #[test]
    fn bootstrap_rejects_aggregate_policy_overflow_before_building_store_plans() {
        let limits = ResourceLimits {
            max_detection_work: u64::MAX,
            max_work_units: u64::MAX,
            ..ResourceLimits::default()
        };
        assert!(matches!(
            try_import_store_bootstrap(&limits),
            Err(ImportStoreBootstrapError::StorePlan(
                StorePlanError::SizeOverflow
            ))
        ));
    }

    #[test]
    fn private_store_roles_are_reserved_outside_public_import_dimensions() {
        assert_eq!(STARTUP_OUTCOME_EVIDENCE_TOTAL, 2);
        let private_roles = [
            STARTUP_OUTCOME_EVIDENCE_SEMANTIC,
            FAILURE_TERMINAL_WORK_SEMANTIC,
            SCENE_PUBLICATIONS_SEMANTIC,
        ];
        for dimension in
            ImportDimension::AssetOpen as u8..=ImportDimension::DependencyAcquisitionWork as u8
        {
            for role in private_roles {
                assert_ne!(u64::from(dimension) + 1, role.local().get());
            }
        }
        for (index, role) in private_roles.iter().enumerate() {
            for other in &private_roles[index + 1..] {
                assert_ne!(role, other);
            }
        }
    }
}
