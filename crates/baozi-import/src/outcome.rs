use crate::dependency::OptionalDependencyEvidence;
use crate::descriptor::FormatDescriptor;
use crate::diagnostic::RetainedDiagnostics;
use crate::diagnostic::{DiagnosticSummary, ImportDiagnostic};
use crate::error::ImportCause;
use crate::format::DetectionOutcome;
use crate::ledger::{ImportDimension, ImportResourceUsage};
use crate::loss::ImportLossEvidence;
use crate::metered_storage::AccountedVec;
use crate::resource_graph::{ImportResources, PendingImportResources};
use crate::source_scope::{PendingSourceScopeRecord, SourceScopeRecord};
use baozi_core::{FormatId, SceneGenerationId, ValidatedScene};
use baozi_io::AssetPath;
use baozi_operation::{LedgerLimitsError, StoreCompletionError};
use std::fmt;
use std::sync::Arc;

pub type ImportResult<T> = Result<T, ImportRunError>;

/// A typed failure before an import session exists.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportInitializationError {
    /// The owner-defined ledger limits could not be frozen.
    LedgerLimits {
        source: LedgerLimitsError<ImportDimension>,
    },

    /// The retained-store host could not be created before any import IO began.
    RetainedStore { code: &'static str },
}

impl ImportInitializationError {
    pub(crate) const fn ledger_limits(source: LedgerLimitsError<ImportDimension>) -> Self {
        Self::LedgerLimits { source }
    }

    pub(crate) const fn retained_store(code: &'static str) -> Self {
        Self::RetainedStore { code }
    }

    /// Returns the limits error when policy freezing failed.
    pub const fn ledger_limits_error(&self) -> Option<&LedgerLimitsError<ImportDimension>> {
        match self {
            Self::LedgerLimits { source } => Some(source),
            Self::RetainedStore { .. } => None,
        }
    }
}

impl fmt::Display for ImportInitializationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LedgerLimits { source } => source.fmt(formatter),
            Self::RetainedStore { code } => {
                write!(
                    formatter,
                    "retained import store initialization failed: {code}"
                )
            }
        }
    }
}

impl std::error::Error for ImportInitializationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LedgerLimits { source } => Some(source),
            Self::RetainedStore { .. } => None,
        }
    }
}

/// A failure before or during one import invocation.
///
/// Initialization failures occur before an import session or operation ledger
/// exists and therefore cannot carry session evidence. Once initialization
/// succeeds, ordinary failures retain complete [`ImportFailure`] evidence. A completion failure
/// carries its original typed cause when no terminal evidence could be produced.
#[derive(Debug)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "operation failures retain complete bounded evidence without failure-path allocation"
)]
pub enum ImportRunError {
    /// The import operation could not be initialized.
    Initialization { source: ImportInitializationError },

    /// The initialized import operation failed and retained its terminal evidence.
    Operation { failure: ImportFailure },

    /// Terminal completion failed before import evidence could be produced.
    Finalization {
        source: StoreCompletionError<ImportDimension>,
    },
}

impl ImportRunError {
    pub(crate) const fn initialization(source: ImportInitializationError) -> Self {
        Self::Initialization { source }
    }

    pub(crate) const fn retained_store_initialization(code: &'static str) -> Self {
        Self::Initialization {
            source: ImportInitializationError::retained_store(code),
        }
    }

    pub(crate) const fn operation(failure: ImportFailure) -> Self {
        Self::Operation { failure }
    }

    pub(crate) const fn finalization(source: StoreCompletionError<ImportDimension>) -> Self {
        Self::Finalization { source }
    }

    /// Returns the complete operation failure when terminal evidence is available.
    pub const fn operation_failure(&self) -> Option<&ImportFailure> {
        match self {
            Self::Initialization { .. } | Self::Finalization { .. } => None,
            Self::Operation { failure } => Some(failure),
        }
    }

    /// Extracts the complete operation failure without discarding an
    /// initialization or completion error on mismatch.
    #[allow(
        clippy::result_large_err,
        reason = "the error retains its linear terminal owner without post-terminal allocation"
    )]
    pub fn into_operation_failure(self) -> Result<ImportFailure, Self> {
        match self {
            error @ (Self::Initialization { .. } | Self::Finalization { .. }) => Err(error),
            Self::Operation { failure } => Ok(failure),
        }
    }
}

impl fmt::Display for ImportRunError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Initialization { source } => {
                write!(
                    formatter,
                    "import operation initialization failed: {source}"
                )
            }
            Self::Operation { failure } => write!(formatter, "import operation failed: {failure}"),
            Self::Finalization { source } => {
                write!(formatter, "import terminal completion failed: {source}")
            }
        }
    }
}

impl std::error::Error for ImportRunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Initialization { source } => Some(source),
            Self::Operation { failure } => Some(failure),
            Self::Finalization { source } => Some(source),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportPhase {
    SessionCreated,
    PrimaryBound,
    SelectionCompleted,
    DraftBuilt,
    Validated,
}

/// Sealed lifecycle evidence. Callers may inspect but cannot construct it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImportPhaseEvidence {
    phase: ImportPhase,
}

impl ImportPhaseEvidence {
    pub(crate) const fn new(phase: ImportPhase) -> Self {
        Self { phase }
    }

    pub const fn phase(self) -> ImportPhase {
        self.phase
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// The real outcome of one scheduled detector dispatch, including host poison rejection.
pub struct DetectionEvidence {
    format: FormatId,
    outcome: DetectionOutcome,
}

impl DetectionEvidence {
    pub(crate) const fn new(format: FormatId, outcome: DetectionOutcome) -> Self {
        Self { format, outcome }
    }

    pub const fn format(&self) -> &FormatId {
        &self.format
    }

    pub const fn outcome(&self) -> &DetectionOutcome {
        &self.outcome
    }
}

pub struct ImportReport {
    scene: ValidatedScene,
    evidence: ImportEvidence,
}

/// Import evidence retained independently from the published Scene owner.
///
/// The value keeps the success publication, source identity, diagnostics, losses,
/// dependency evidence, and resource observations coupled after a caller moves the Scene
/// into a later owning pipeline.
#[must_use = "import evidence retains the successful publication and resource observations"]
pub struct ImportEvidence {
    scene_generation: SceneGenerationId,
    format: Arc<FormatDescriptor>,
    selected_detection: DetectionEvidence,
    diagnostics: Vec<ImportDiagnostic>,
    diagnostic_summary: DiagnosticSummary,
    optional_dependency_evidence: Vec<OptionalDependencyEvidence>,
    loss_evidence: Vec<ImportLossEvidence>,
    source_scope_record: Option<SourceScopeRecord>,
    resources: ImportResources,
    resource_usage: ImportResourceUsage,
    last_completed: ImportPhaseEvidence,
}

pub(crate) struct ImportReportParts {
    pub scene: ValidatedScene,
    pub format: Arc<FormatDescriptor>,
    pub detection: AccountedVec<DetectionEvidence>,
    pub diagnostics: RetainedDiagnostics,
    pub diagnostic_summary: DiagnosticSummary,
    pub optional_dependency_evidence: AccountedVec<OptionalDependencyEvidence>,
    pub loss_evidence: AccountedVec<ImportLossEvidence>,
    pub source_scope_record: Option<PendingSourceScopeRecord>,
    pub resources: PendingImportResources,
    pub resource_usage: ImportResourceUsage,
    pub last_completed: ImportPhaseEvidence,
}

impl ImportReport {
    pub(crate) fn from_parts(parts: ImportReportParts) -> Self {
        let scene_generation = parts.scene.generation();
        let selected_detection = parts
            .detection
            .into_iter()
            .find(|evidence| evidence.format() == parts.format.id())
            .expect("a successful selected format has a detector outcome");
        Self {
            scene: parts.scene,
            evidence: ImportEvidence {
                scene_generation,
                format: parts.format,
                selected_detection,
                diagnostics: parts.diagnostics.into_diagnostics(),
                diagnostic_summary: parts.diagnostic_summary,
                optional_dependency_evidence: parts.optional_dependency_evidence.into_vec(),
                loss_evidence: parts.loss_evidence.into_vec(),
                source_scope_record: parts
                    .source_scope_record
                    .map(PendingSourceScopeRecord::into_record),
                resources: parts.resources.into_resources(),
                resource_usage: parts.resource_usage,
                last_completed: parts.last_completed,
            },
        }
    }

    pub const fn scene(&self) -> &ValidatedScene {
        &self.scene
    }

    /// Borrows the evidence jointly retained with the successful import.
    pub const fn evidence(&self) -> &ImportEvidence {
        &self.evidence
    }

    /// Consumes the report into the unique Scene owner and its independent evidence.
    pub fn into_parts(self) -> (ValidatedScene, ImportEvidence) {
        (self.scene, self.evidence)
    }

    pub fn source(&self) -> &AssetPath {
        self.evidence.source()
    }

    pub fn format(&self) -> &FormatDescriptor {
        self.evidence.format()
    }

    pub const fn selected_detection(&self) -> &DetectionEvidence {
        self.evidence.selected_detection()
    }

    pub fn diagnostics(&self) -> &[ImportDiagnostic] {
        self.evidence.diagnostics()
    }

    pub const fn diagnostic_summary(&self) -> DiagnosticSummary {
        self.evidence.diagnostic_summary()
    }

    pub fn optional_dependency_evidence(&self) -> &[OptionalDependencyEvidence] {
        self.evidence.optional_dependency_evidence()
    }

    pub fn loss_evidence(&self) -> &[ImportLossEvidence] {
        self.evidence.loss_evidence()
    }

    pub const fn source_scope_record(&self) -> Option<&SourceScopeRecord> {
        self.evidence.source_scope_record()
    }

    /// Returns actual acquired resources and admitted dependency requests.
    pub const fn resources(&self) -> &ImportResources {
        self.evidence.resources()
    }

    pub const fn resource_usage(&self) -> &ImportResourceUsage {
        self.evidence.resource_usage()
    }

    pub const fn last_completed(&self) -> ImportPhaseEvidence {
        self.evidence.last_completed()
    }
}

impl ImportEvidence {
    /// Returns the canonical generation jointly published with this evidence.
    pub const fn scene_generation(&self) -> SceneGenerationId {
        self.scene_generation
    }

    /// Returns whether this evidence belongs to the provided canonical Scene.
    pub fn matches_scene(&self, scene: &ValidatedScene) -> bool {
        self.scene_generation == scene.generation()
    }

    /// Returns the primary source identity retained by this evidence's resource observations.
    pub fn source(&self) -> &AssetPath {
        self.resources
            .resource(self.resources.primary())
            .expect("successful observations retain their primary acquisition")
            .identity()
            .value()
    }

    /// Returns the selected format descriptor.
    pub fn format(&self) -> &FormatDescriptor {
        self.format.as_ref()
    }

    /// Returns the selected detector outcome. Unselected outcomes remain failure diagnostics.
    pub const fn selected_detection(&self) -> &DetectionEvidence {
        &self.selected_detection
    }

    /// Returns retained diagnostics.
    pub fn diagnostics(&self) -> &[ImportDiagnostic] {
        &self.diagnostics
    }

    /// Returns the precomputed diagnostic summary.
    pub const fn diagnostic_summary(&self) -> DiagnosticSummary {
        self.diagnostic_summary
    }

    /// Returns optional dependency evidence.
    pub fn optional_dependency_evidence(&self) -> &[OptionalDependencyEvidence] {
        &self.optional_dependency_evidence
    }

    /// Returns structured loss evidence.
    pub fn loss_evidence(&self) -> &[ImportLossEvidence] {
        &self.loss_evidence
    }

    /// Returns the bounded source-scope record, when one was published.
    pub const fn source_scope_record(&self) -> Option<&SourceScopeRecord> {
        self.source_scope_record.as_ref()
    }

    /// Returns actual acquired resources and admitted dependency requests.
    pub const fn resources(&self) -> &ImportResources {
        &self.resources
    }

    /// Returns resource observations frozen by the original invocation.
    pub const fn resource_usage(&self) -> &ImportResourceUsage {
        &self.resource_usage
    }

    /// Returns the final completed import lifecycle phase.
    pub const fn last_completed(&self) -> ImportPhaseEvidence {
        self.last_completed
    }
}

impl fmt::Debug for ImportReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportReport")
            .field("evidence", &self.evidence)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ImportEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportEvidence")
            .field("scene_generation", &self.scene_generation)
            .field("source", &self.source())
            .field("format", &self.format.id())
            .field("selected_detection", &self.selected_detection)
            .field("diagnostics", &self.diagnostics)
            .field("diagnostic_summary", &self.diagnostic_summary)
            .field(
                "optional_dependency_evidence",
                &self.optional_dependency_evidence,
            )
            .field("loss_evidence", &self.loss_evidence)
            .field("source_scope_record", &self.source_scope_record)
            .field("resources", &self.resources)
            .field("resource_usage", &self.resource_usage)
            .field("last_completed", &self.last_completed)
            .finish_non_exhaustive()
    }
}

/// One failure cause coupled to the reservation for its captured detail storage.
///
/// This same owner moves through finalization into rich or minimal failure. Replacing a cause
/// destroys its old payload before releasing its charge, including during ordinary host unwind.
pub(crate) struct AccountedErrorContext {
    cause: ImportCause,
    storage: Option<crate::store::ImportStoreReservation>,
}

impl AccountedErrorContext {
    pub(crate) const fn new(
        cause: ImportCause,
        storage: Option<crate::store::ImportStoreReservation>,
    ) -> Self {
        Self { cause, storage }
    }

    pub(crate) const fn cause(&self) -> &ImportCause {
        &self.cause
    }

    pub(crate) fn replace_cause(&mut self, replacement: ImportCause) {
        let previous = std::mem::replace(&mut self.cause, replacement);
        if let Some(storage) = self.storage.take() {
            storage.release_storage(previous);
        } else {
            drop(previous);
        }
    }

    fn into_cause(mut self) -> ImportCause {
        let cause = std::mem::replace(&mut self.cause, ImportCause::UnsupportedFormat);
        drop(self.storage.take());
        cause
    }
}

impl Drop for AccountedErrorContext {
    fn drop(&mut self) {
        self.replace_cause(ImportCause::UnsupportedFormat);
    }
}

impl fmt::Debug for AccountedErrorContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(formatter)
    }
}

pub struct ImportFailure {
    cause: ImportCause,
    terminal_control_cause: Option<baozi_operation::ControlCause>,
    source: AssetPath,
    selected_format: Option<FormatId>,
    detection: Vec<DetectionEvidence>,
    diagnostics: Vec<ImportDiagnostic>,
    diagnostic_summary: DiagnosticSummary,
    optional_dependency_evidence: Vec<OptionalDependencyEvidence>,
    loss_evidence: Vec<ImportLossEvidence>,
    source_scope_record: Option<SourceScopeRecord>,
    resource_usage: ImportResourceUsage,
    last_completed: ImportPhaseEvidence,
}

pub(crate) struct ImportFailureParts {
    pub cause: AccountedErrorContext,
    pub terminal_control_cause: Option<baozi_operation::ControlCause>,
    pub source: AssetPath,
    pub selected_format: Option<FormatId>,
    pub detection: AccountedVec<DetectionEvidence>,
    pub diagnostics: RetainedDiagnostics,
    pub diagnostic_summary: DiagnosticSummary,
    pub optional_dependency_evidence: AccountedVec<OptionalDependencyEvidence>,
    pub loss_evidence: AccountedVec<ImportLossEvidence>,
    pub source_scope_record: Option<PendingSourceScopeRecord>,
    pub resource_usage: ImportResourceUsage,
    pub last_completed: ImportPhaseEvidence,
}

impl ImportFailure {
    pub(crate) fn from_parts(parts: ImportFailureParts) -> Self {
        Self {
            cause: parts.cause.into_cause(),
            terminal_control_cause: parts.terminal_control_cause,
            source: parts.source,
            selected_format: parts.selected_format,
            detection: parts.detection.into_vec(),
            diagnostics: parts.diagnostics.into_diagnostics(),
            diagnostic_summary: parts.diagnostic_summary,
            optional_dependency_evidence: parts.optional_dependency_evidence.into_vec(),
            loss_evidence: parts.loss_evidence.into_vec(),
            source_scope_record: parts
                .source_scope_record
                .map(PendingSourceScopeRecord::into_record),
            resource_usage: parts.resource_usage,
            last_completed: parts.last_completed,
        }
    }

    pub const fn cause(&self) -> &ImportCause {
        &self.cause
    }

    /// Returns the original producer-local Scene submission rule.
    pub const fn scene_validation_error(&self) -> Option<&baozi_core::SceneValidationError> {
        self.cause().scene_validation_error()
    }

    /// Returns a later terminal interruption retained alongside the primary failure.
    ///
    /// A later cancellation does not replace an already selected ledger or semantic rejection.
    pub const fn terminal_control_cause(&self) -> Option<&baozi_operation::ControlCause> {
        self.terminal_control_cause.as_ref()
    }

    pub const fn source_identity(&self) -> &AssetPath {
        &self.source
    }

    pub const fn selected_format(&self) -> Option<&FormatId> {
        self.selected_format.as_ref()
    }

    /// Completed detector outcomes in actual invocation order, before this failure.
    ///
    /// Confirmed hints can stop detection early; missing registrations were not consulted.
    pub fn detection_evidence(&self) -> &[DetectionEvidence] {
        &self.detection
    }

    pub fn diagnostics(&self) -> &[ImportDiagnostic] {
        &self.diagnostics
    }

    pub const fn diagnostic_summary(&self) -> DiagnosticSummary {
        self.diagnostic_summary
    }

    pub fn optional_dependency_evidence(&self) -> &[OptionalDependencyEvidence] {
        &self.optional_dependency_evidence
    }

    pub fn loss_evidence(&self) -> &[ImportLossEvidence] {
        &self.loss_evidence
    }

    pub const fn source_scope_record(&self) -> Option<&SourceScopeRecord> {
        self.source_scope_record.as_ref()
    }

    pub const fn resource_usage(&self) -> &ImportResourceUsage {
        &self.resource_usage
    }

    pub const fn last_completed(&self) -> ImportPhaseEvidence {
        self.last_completed
    }
}

impl fmt::Debug for ImportFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImportFailure")
            .field("cause", &self.cause)
            .field("terminal_control_cause", &self.terminal_control_cause)
            .field("source", &self.source)
            .field("selected_format", &self.selected_format)
            .field("detection", &self.detection)
            .field("diagnostics", &self.diagnostics)
            .field("diagnostic_summary", &self.diagnostic_summary)
            .field(
                "optional_dependency_evidence",
                &self.optional_dependency_evidence,
            )
            .field("loss_evidence", &self.loss_evidence)
            .field("source_scope_record", &self.source_scope_record)
            .field("resource_usage", &self.resource_usage)
            .field("last_completed", &self.last_completed)
            .finish()
    }
}

impl fmt::Display for ImportFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause().fmt(formatter)?;
        if let Some(cause) = &self.terminal_control_cause {
            write!(formatter, "; terminal finalization also reported: {cause}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ImportFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.cause())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_failure_preserves_its_typed_ledger_cause_on_mismatch() {
        let cause = baozi_operation::LedgerCause::LimitExceeded {
            dimension: ImportDimension::CanonicalOutputBytes,
            class: baozi_operation::CounterClass::Live,
            value: 17,
            limit: 16,
        };
        let run_error = ImportRunError::finalization(StoreCompletionError::Ledger(cause.clone()));
        assert!(run_error.operation_failure().is_none());
        let run_error = run_error
            .into_operation_failure()
            .expect_err("completion failure has no terminal import evidence");
        let ImportRunError::Finalization { source } = &run_error else {
            panic!("a completion failure must retain its original cause");
        };
        let completion = std::error::Error::source(&run_error)
            .unwrap()
            .downcast_ref::<StoreCompletionError<ImportDimension>>()
            .expect("the run error keeps the product's typed completion cause");
        assert!(std::ptr::eq(source, completion));
        let ledger = std::error::Error::source(completion)
            .unwrap()
            .downcast_ref::<baozi_operation::LedgerCause<ImportDimension>>()
            .expect("completion keeps the original detailed Ledger cause");
        assert_eq!(ledger, &cause);
    }

    #[test]
    fn retained_store_initialization_preserves_its_typed_error_on_mismatch() {
        const CODE: &str = "retained-store-start-rejected";
        let run_error = ImportRunError::retained_store_initialization(CODE);

        let initialization_source = std::error::Error::source(&run_error)
            .and_then(|source| source.downcast_ref::<ImportInitializationError>())
            .expect("run error must retain the typed initialization source");
        assert!(matches!(
            initialization_source,
            ImportInitializationError::RetainedStore { code } if *code == CODE
        ));
        assert!(std::error::Error::source(initialization_source).is_none());

        let mismatched_error = run_error
            .into_operation_failure()
            .expect_err("retained-store initialization cannot be an operation failure");
        assert!(matches!(
            mismatched_error,
            ImportRunError::Initialization {
                source: ImportInitializationError::RetainedStore { code }
            } if code == CODE
        ));
    }
}
