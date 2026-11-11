mod execution;
mod root_execution;
pub(crate) use root_execution::{ImportRootExecution, ImportRootWorkLayout};
mod scene_activation;

pub(crate) use execution::{ImportExecutionFailure, ImportOrdinaryStorage, ImportStoreServices};

use std::fmt;

use baozi_core::{SceneValidationLimits, ValidatedScene as CanonicalValidatedScene};
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreDimensionState, RetainedStoreReservation,
    RetainedStoreSharePlan, StoreExecutionPolicy, StoreImporterBoundary,
};
use baozi_operation::{
    ControlCause, DimensionPolicy, LedgerCause, LedgerLimits, LedgerLimitsError,
    PhysicalStorageAccount, StorePrepareError, StoreRuntimeError,
};

use crate::error::ScopeAbortCause;
use crate::ledger::ImportOperationControl;
use crate::ledger::{
    ImportDimension, ImportLedgerPhase, ImportLedgerSnapshot, ImportOperationOwner,
    ImportProgressPhase, ImportProgressUnit,
};
use crate::limits::ResourceLimits;
use crate::metered_storage::AccountedVec;

pub(crate) use scene_activation::{
    ImportParserOutcome, ImportStoreFinish, ImportStoreSceneBoundary, finish_scene,
};

type ImportStoreOperation = DirectStoreOperation<
    ImportOperationOwner,
    ImportProgressPhase,
    ImportProgressUnit,
    ImportLedgerPhase,
    ImportDimension,
>;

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
        evidence: ImportLedgerSnapshot,
    },
    Failure {
        evidence: ImportLedgerSnapshot,
        control_cause: Option<ControlCause>,
        cause_authority: ImportStoreFailureCauseAuthority,
    },
}

#[cfg(test)]
impl ImportStoreTerminalOutcome {
    fn evidence(&self) -> &ImportLedgerSnapshot {
        match self {
            Self::Success { evidence, .. } | Self::Failure { evidence, .. } => evidence,
        }
    }

    fn is_success(&self) -> bool {
        matches!(self, Self::Success { .. })
    }

    fn control_cause(&self) -> Option<&ControlCause> {
        match self {
            Self::Success { .. } => None,
            Self::Failure { control_cause, .. } => control_cause.as_ref(),
        }
    }
}

pub(crate) struct ImportStoreReservation {
    raw: Option<RetainedStoreReservation<ImportOperationOwner, ImportLedgerPhase, ImportDimension>>,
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

pub(crate) struct ImportStorePlan {
    limits: LedgerLimits<ImportDimension>,
    share_plan: RetainedStoreSharePlan<ImportDimension>,
}

/// The original operation and core-owned Scene candidate for one import session.
///
/// Producer code borrows [`ImportRootExecution`] for parser work. The admitted state cell keeps
/// the numerical operation and actual candidate alive until parser acceptance and cleanup finish.
pub(crate) struct ImportStoreSessionOwner {
    // One startup-admitted cell keeps the large linear state out of every import stack frame.
    // AccountedVec destroys the actual cell before releasing its physical and ledger charge.
    storage: AccountedVec<ImportStoreSessionData>,
}

pub(crate) struct ImportStoreSessionData {
    operation: ImportStoreOperation,
    pending: scene_activation::ImportPendingScene,
    submission_rejected: std::cell::Cell<bool>,
    importer_boundary: StoreImporterBoundary,
}

impl std::ops::Deref for ImportStoreSessionOwner {
    type Target = ImportStoreSessionData;

    fn deref(&self) -> &Self::Target {
        &self.storage[0]
    }
}

#[derive(Debug)]
pub(crate) enum ImportStoreSessionStartError {
    Start(StoreRuntimeError<ImportLedgerPhase, ImportDimension>),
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
impl ImportStoreSessionOwner {
    pub(crate) fn try_new(
        control: ImportOperationControl,
        account: PhysicalStorageAccount,
        plan: ImportStorePlan,
    ) -> Result<Self, ImportStoreSessionStartError> {
        let ImportStorePlan { limits, share_plan } = plan;
        let policy = StoreExecutionPolicy {
            phase: ImportLedgerPhase::SceneConstruction,
            work_dimension: ImportDimension::WorkUnits,
            scratch_dimension: ImportDimension::ScratchBytes,
            retained_dimension: ImportDimension::CanonicalOutputBytes,
            semantic_bytes_dimension: Some(ImportDimension::CanonicalStringBytes),
        };
        let mut operation = ImportStoreOperation::try_new(
            control,
            limits,
            &ImportLedgerPhase::ALL,
            account,
            share_plan,
            policy,
            ImportLedgerPhase::OutcomeFinalization,
        )
        .map_err(ImportStoreSessionStartError::Start)?;
        let mut storage = AccountedVec::new();
        storage
            .try_reserve_capacity(1, "import-session-state", |bytes| {
                operation
                    .reserve_initial_storage(
                        ImportLedgerPhase::PrimarySnapshot,
                        ImportDimension::ScratchBytes,
                        bytes,
                        1,
                    )
                    .map(|raw| ImportStoreReservation {
                        raw: Some(raw),
                        bytes,
                    })
                    .map_err(|cause| ImportStoreHostError::from(cause).into_scope_abort_cause())
            })
            .map_err(ImportStoreSessionStartError::Storage)?;
        storage.push_reserved_infallible(ImportStoreSessionData {
            operation,
            pending: scene_activation::ImportPendingScene::Unsubmitted,
            submission_rejected: std::cell::Cell::new(false),
            importer_boundary: StoreImporterBoundary::default(),
        });
        Ok(Self { storage })
    }

    fn into_body_state(mut self) -> ImportStoreSessionData {
        let data = self
            .storage
            .pop()
            .expect("the admitted session owns exactly one state cell");
        // Destroy the actual cell backing before final control and publication.
        drop(self);
        data
    }

    #[cfg(test)]
    pub(crate) fn account(&self) -> &PhysicalStorageAccount {
        self.storage[0].operation.account()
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
            .map_err(ImportStoreHostError::from)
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
        data.operation.poll().map_err(ImportStoreHostError::from)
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
    Ledger(LedgerCause<ImportDimension>),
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
            Self::Ledger(cause) => cause.fmt(formatter),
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
            Self::Ledger(cause) => Some(cause),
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
                formatter.write_str("the import operation was already consumed")
            }
            Self::Control(cause) => cause.fmt(formatter),
            Self::Ledger(cause) => cause.fmt(formatter),
            Self::Contract { code } => {
                write!(formatter, "the import operation contract failed: {code}")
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

impl From<StoreRuntimeError<ImportLedgerPhase, ImportDimension>> for ImportStoreHostError {
    fn from(cause: StoreRuntimeError<ImportLedgerPhase, ImportDimension>) -> Self {
        match cause {
            StoreRuntimeError::Control(cause) => Self::Control(cause),
            StoreRuntimeError::Ledger(cause) => Self::Ledger(cause),
            StoreRuntimeError::ObservedWorkOutstanding => Self::Contract {
                code: "import-store-observed-work-outstanding",
            },
            StoreRuntimeError::ObservedWorkExceedsAdmitted => Self::Contract {
                code: "import-store-observed-work-overrun",
            },
            StoreRuntimeError::ObservedWorkIncomplete => Self::Contract {
                code: "import-store-observed-work-incomplete",
            },
            _ => Self::Contract {
                code: "import-store-runtime-contract",
            },
        }
    }
}

pub(crate) fn try_import_store_plan(
    limits: &ResourceLimits,
) -> Result<ImportStorePlan, ImportStorePlanError> {
    let ledger_limits = LedgerLimits::new(
        limits.max_live_bytes,
        ImportDimension::ALL.map(|dimension| (dimension, dimension.policy(limits))),
    )
    .map_err(ImportStorePlanError::LedgerLimits)?;
    let share_plan =
        RetainedStoreSharePlan::new(ImportDimension::WorkUnits, ImportDimension::WorkUnits);
    Ok(ImportStorePlan {
        limits: ledger_limits,
        share_plan,
    })
}

#[derive(Debug)]
pub(crate) enum ImportStorePlanError {
    LedgerLimits(LedgerLimitsError<ImportDimension>),
}

impl fmt::Display for ImportStorePlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LedgerLimits(cause) => {
                write!(formatter, "cannot build import ledger limits: {cause}")
            }
        }
    }
}

impl std::error::Error for ImportStorePlanError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LedgerLimits(cause) => Some(cause),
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
        PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits,
    };

    use crate::ledger::{
        ImportOperationControl, ImportTerminalCause, ImportTerminalFailure,
        ImportTerminalFailureClass,
    };

    pub(super) fn terminal_failure(evidence: &ImportLedgerSnapshot) -> ImportTerminalFailure {
        match evidence.terminal_cause() {
            ImportTerminalCause::Failure(failure) => failure,
            ImportTerminalCause::Success => {
                panic!("the operation must retain its original failure")
            }
        }
    }

    #[test]
    fn retained_session_owner_has_a_bounded_inline_stack_footprint() {
        const MAX_INLINE_SESSION_OWNER_BYTES: usize = 64 * 1024;
        const MAX_INLINE_SESSION_HANDLE_BYTES: usize = 512;

        assert!(size_of::<ImportStoreOperation>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportPendingScene>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportStoreTerminalOutcome>() <= MAX_INLINE_SESSION_OWNER_BYTES);
        assert!(size_of::<ImportStoreSessionOwner>() <= MAX_INLINE_SESSION_HANDLE_BYTES);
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

    fn start_store_owner(
        limits: ResourceLimits,
        control: ImportOperationControl,
    ) -> (ImportStoreSessionOwner, PhysicalStorageAccountFactory) {
        let plan = try_import_store_plan(&limits).expect("test import store plan must be valid");
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let physical_account = factory
            .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
            .unwrap();

        let owner = ImportStoreSessionOwner::try_new(control, physical_account, plan)
            .expect("the import store owner must start");
        (owner, factory)
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn run_scene_body(
        limits: ResourceLimits,
        control: ImportOperationControl,
        outcome: ImportParserOutcome,
        body: impl FnOnce(&mut ImportStoreSessionOwner, &PhysicalStorageAccountFactory),
    ) -> (
        Result<ImportStoreTerminalOutcome, ImportStoreActivationError>,
        PhysicalStorageAccountFactory,
    ) {
        let (finish, factory) = request_scene_body(limits, control, outcome, body);
        (scene_activation::finish_scene(finish), factory)
    }

    pub(super) fn request_scene_body(
        limits: ResourceLimits,
        control: ImportOperationControl,
        outcome: ImportParserOutcome,
        body: impl FnOnce(&mut ImportStoreSessionOwner, &PhysicalStorageAccountFactory),
    ) -> (ImportStoreFinish, PhysicalStorageAccountFactory) {
        let (mut owner, factory) = start_store_owner(limits, control);
        body(&mut owner, &factory);
        // The callback's captured parser scratch is destroyed before entering final control.
        (owner.into_finish(outcome), factory)
    }

    fn inspect_store_body(
        body: impl FnOnce(&mut ImportStoreSessionOwner, &PhysicalStorageAccountFactory),
    ) {
        let (finish, factory) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            body,
        );
        drop(finish);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    fn with_root<R>(
        owner: &mut ImportStoreSessionOwner,
        action: impl for<'loan, 'op> FnOnce(
            &mut ImportRootExecution<'loan, 'op>,
        ) -> Result<R, ImportStoreHostError>,
    ) -> Result<R, ImportStoreHostError> {
        owner.with_root_execution(action)
    }

    fn charge_observed_prefix(
        owner: &mut ImportStoreSessionOwner,
        dimension: ImportDimension,
        amount: u64,
    ) {
        with_root(owner, |exec| {
            let layout = exec
                .raw
                .bind_group([dimension])
                .expect("the observed prefix must bind the original import row");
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
        owner: &mut ImportStoreSessionOwner,
    ) -> Result<(), ImportStoreActivationError> {
        with_two_node_construction(|construction| owner.submit_scene(construction))
    }

    #[allow(
        clippy::result_large_err,
        reason = "the integration helper preserves the exact allocation-free authoring rejection chain"
    )]
    pub(super) fn submit_invalid_parent(
        owner: &mut ImportStoreSessionOwner,
    ) -> Result<(), ImportStoreActivationError> {
        with_two_node_construction_parent(NodeLocalId::new(2), |construction| {
            owner.submit_scene(construction)
        })
    }

    #[test]
    fn snapshot_backing_is_admitted_against_the_real_scratch_budget_before_callbacks() {
        let limits = ResourceLimits {
            max_live_bytes: 0,
            ..ResourceLimits::default()
        };
        let callbacks = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&callbacks);
        let control = ImportOperationControl::default().with_progress_observer(
            move |_: baozi_operation::ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                observed.fetch_add(1, Ordering::AcqRel);
                baozi_operation::ProgressDecision::Continue
            },
        );
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let account = factory
            .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
            .unwrap();
        let result = ImportStoreSessionOwner::try_new(
            control,
            account,
            try_import_store_plan(&limits).unwrap(),
        );
        assert!(matches!(
            result,
            Err(ImportStoreSessionStartError::Start(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Live,
                    dimension: ImportDimension::ScratchBytes,
                    value,
                    limit: 0,
                }
            ))) if value > 0
        ));
        assert_eq!(callbacks.load(Ordering::Acquire), 0);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn session_owner_drives_node_scene_success_on_the_same_import_ledger() {
        let (prepared, factory) = run_scene_body(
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
        let evidence = terminal.evidence();
        assert!(terminal.is_success(), "NodeScene terminal: {evidence:?}");
        assert_eq!(evidence.terminal_cause(), ImportTerminalCause::Success);
        let detection = evidence
            .dimension(ImportDimension::DetectionWork)
            .expect("the terminal ledger retains producer work before Scene submission");
        assert_eq!(detection.attempted(), 1);
        assert_eq!(detection.consumed(), 1);
        let work = evidence
            .dimension(ImportDimension::WorkUnits)
            .expect("the terminal ledger retains canonical work");
        assert!(work.attempted() > 0);
        assert_eq!(work.attempted(), work.consumed());
        assert_eq!(evidence.committed_scene_publications(), 1);
        let canonical = evidence
            .dimension(ImportDimension::CanonicalOutputBytes)
            .expect("the terminal ledger retains the actual output byte attribution");
        assert!(canonical.peak_live_bytes() > 0);
        assert_eq!(canonical.current_live_bytes(), 0);
        assert_eq!(canonical.committed(), 0);
        assert_eq!(canonical.published_outcome_evidence(), 0);
        let scratch = evidence
            .dimension(ImportDimension::ScratchBytes)
            .expect("snapshot backing is admitted through the real scratch byte row");
        assert!(scratch.peak_live_bytes() > 0);
        assert_eq!(scratch.published_outcome_evidence(), 0);

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn scene_submission_keeps_parser_scratch_until_parser_cleanup() {
        let (prepared, factory) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _factory| {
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
                assert!(owner.account().snapshot().live_retained_bytes() >= 8);
                drop(parser_scratch);
            },
        );
        let terminal = prepared.expect("the quiescent validated Scene must prepare");
        assert!(terminal.is_success());

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn consuming_finalization_preserves_scene_and_unique_terminal_evidence() {
        let (finish, factory) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _| submit_two_node(owner).unwrap(),
        );
        let outcome = finish_scene(finish)
            .expect("the accepted candidate must finish through one consuming terminal seam");

        let ImportStoreTerminalOutcome::Success { scene, evidence } = outcome else {
            panic!("the accepted candidate must preserve the successful Scene owners")
        };
        assert_eq!(evidence.terminal_cause(), ImportTerminalCause::Success);
        assert_eq!(scene.node_count(), 2);
        assert_eq!(evidence.committed_scene_publications(), 1);
        assert!(
            evidence
                .snapshot()
                .phase(ImportLedgerPhase::OutcomeFinalization)
                .unwrap()
                .peak_live_bytes()
                > 0
        );
        assert_eq!(
            evidence
                .dimension(ImportDimension::ScratchBytes)
                .unwrap()
                .published_outcome_evidence(),
            0,
        );

        assert_eq!(factory.snapshot().live_accounts(), 1);
        drop(scene);
        assert_eq!(factory.snapshot().live_accounts(), 1);
        assert_eq!(evidence.committed_scene_publications(), 1);
        drop(evidence);
        assert_eq!(factory.snapshot().live_accounts(), 0);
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

        let (prepared, factory) = run_scene_body(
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
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn session_owner_without_scene_submission_prepares_requested_terminal_on_the_same_ledger() {
        let (prepared, factory) = run_scene_body(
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
            prepared.expect("an import without a Scene must prepare the failed direct operation");
        assert!(!terminal.is_success());
        assert!(matches!(
            terminal.evidence().terminal_cause(),
            ImportTerminalCause::Failure(cause)
                if cause.code() == IMPORT_SCENE_NOT_SUBMITTED_CODE
        ));

        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Requested
        );
        assert_eq!(
            terminal_failure(evidence).code(),
            IMPORT_SCENE_NOT_SUBMITTED_CODE
        );
        let detection = evidence
            .dimension(ImportDimension::DetectionWork)
            .expect("the terminal must retain pre-activation producer work");
        assert_eq!(detection.attempted(), 1);
        assert_eq!(detection.consumed(), 1);
        assert_eq!(evidence.committed_scene_publications(), 0);

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn failure_preserves_error_storage_until_its_actual_owner_drops() {
        let mut retained_context = None;
        let mut context_bytes = 0;
        let (terminal, factory) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _| {
                let source = baozi_io::AssetPath::new("models/error.asset").unwrap();
                let (context, storage) = owner
                    .with_root_execution(|execution| {
                        crate::DependencyFailureContext::try_capture(
                            execution,
                            &baozi_io::AuthorityDomain::new(),
                            &source,
                            &crate::DependencyRoleId::new("test.error").unwrap(),
                            "missing.bin",
                            None,
                            None,
                        )
                    })
                    .unwrap();
                context_bytes = storage.bytes();
                retained_context = Some(crate::outcome::AccountedErrorContext::new(
                    crate::ImportCause::Scope(crate::ScopeAbort::with_dependency_context(
                        ScopeAbortCause::DescriptorContract { code: "test-error" },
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
        assert!(context_bytes > 0);
        assert_eq!(factory.snapshot().live_accounts(), 1);
        assert!(context.cause().dependency_context().is_some());
        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 1);
        drop(context);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn terminal_snapshot_contains_the_complete_fixed_rows_without_a_second_directory() {
        let (prepared, factory) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _| submit_two_node(owner).unwrap(),
        );
        let terminal = prepared.unwrap();
        let evidence = terminal.evidence();
        let snapshot = evidence.snapshot();
        assert_eq!(evidence.terminal_cause(), ImportTerminalCause::Success);
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
        assert_eq!(snapshot.phases().len(), ImportLedgerPhase::ALL.len());
        assert_eq!(snapshot.dimensions().len(), ImportDimension::ALL.len());
        assert!(
            snapshot
                .phases()
                .map(|(phase, _)| phase)
                .eq(ImportLedgerPhase::ALL)
        );
        assert!(
            snapshot
                .dimensions()
                .map(|(dimension, _)| dimension)
                .eq(ImportDimension::ALL)
        );
        for (_, row) in snapshot.phases() {
            assert_eq!(row.current_live_bytes(), 0);
        }
        for (_, row) in snapshot.dimensions() {
            assert_eq!(row.current_live_bytes(), 0);
            assert_eq!(row.pending_publication(), 0);
        }
        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn terminal_snapshot_preserves_original_cause_authority_for_a_rejected_parser() {
        let (prepared, _account) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                submit_two_node(owner)
                    .expect("the import owner must activate the exact NodeScene request");
            },
        );
        let terminal = prepared.expect("a rejected parser must prepare its candidate as a failure");
        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Requested
        );
        assert_eq!(terminal_failure(evidence).code(), 0x494d_0004);
        assert!(matches!(
            &terminal,
            ImportStoreTerminalOutcome::Failure {
                cause_authority: ImportStoreFailureCauseAuthority::OriginalImport,
                ..
            }
        ));
    }

    #[test]
    fn terminal_snapshot_reads_requested_cause_from_authoring_rejection() {
        let (prepared, _account) = run_scene_body(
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
        assert_eq!(terminal_failure(terminal.evidence()).code(), 0x5343_1101);

        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Requested
        );
        assert!(matches!(
            &terminal,
            ImportStoreTerminalOutcome::Failure {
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
    fn terminal_snapshot_reads_control_cause_from_cancelled_scene_terminal() {
        let cancellation = CancelOnSignalPoll::new();
        let control = ImportOperationControl::default().with_cancellation(cancellation.clone());

        let (prepared, _account) = run_scene_body(
            ResourceLimits::default(),
            control,
            ImportParserOutcome::Rejected,
            |owner, _account| {
                cancellation.cancel_after_additional_polls(1);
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
        assert_eq!(terminal_failure(terminal.evidence()).code(), 1);
        assert!(matches!(
            terminal.control_cause(),
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        ));

        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Control
        );
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
    }

    #[test]
    fn terminal_snapshot_reads_ledger_cause_from_exhausted_scene_work() {
        let limits = ResourceLimits {
            max_work_units: 10,
            ..ResourceLimits::default()
        };

        let (prepared, _account) = run_scene_body(
            limits,
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| {
                let cause =
                    submit_two_node(owner).expect_err("work exhaustion must reject construction");
                assert!(matches!(
                    cause,
                    ImportStoreActivationError::Ledger(LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Attempted,
                        dimension: ImportDimension::WorkUnits,
                        value,
                        limit: 10,
                    }) if value > 10
                ));
            },
        );
        let terminal = prepared.expect("work exhaustion must retain its exact terminal");
        assert_eq!(terminal_failure(terminal.evidence()).code(), 1);

        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Ledger
        );
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
    }

    #[test]
    fn scene_output_bytes_are_denied_on_the_original_import_row_without_publication() {
        let limits = ResourceLimits {
            max_canonical_payload_bytes: 0,
            ..ResourceLimits::default()
        };
        let (prepared, factory) = run_scene_body(
            limits,
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _| {
                let cause = submit_two_node(owner)
                    .expect_err("real table storage must obey the canonical byte budget");
                assert!(matches!(
                    cause,
                    ImportStoreActivationError::Ledger(LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Live,
                        dimension: ImportDimension::CanonicalOutputBytes,
                        value,
                        limit: 0,
                    }) if value > 0
                ));
                assert_eq!(owner.completed_scene_boundary().unwrap(), None);
            },
        );
        let terminal = prepared.unwrap();
        let evidence = terminal.evidence();
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Ledger
        );
        assert_eq!(evidence.committed_scene_publications(), 0);
        let output = evidence
            .dimension(ImportDimension::CanonicalOutputBytes)
            .unwrap();
        assert_eq!(output.current_live_bytes(), 0);
        assert_eq!(output.committed(), 0);
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);
        assert!(matches!(
            &terminal,
            ImportStoreTerminalOutcome::Failure {
                cause_authority: ImportStoreFailureCauseAuthority::OriginalImport,
                ..
            }
        ));
        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn rejected_parser_cannot_commit_or_publish_its_validated_candidate() {
        let (prepared, factory) = run_scene_body(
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
            terminal.evidence().terminal_cause(),
            ImportTerminalCause::Failure(_)
        ));
        let evidence = terminal.evidence();
        let canonical = evidence
            .snapshot()
            .dimension(ImportDimension::CanonicalOutputBytes)
            .expect("the rejected candidate retains its actual byte row");
        assert_eq!(canonical.pending_publication(), 0);
        assert_eq!(canonical.committed_canonical_output(), 0);
        assert_eq!(evidence.committed_scene_publications(), 0);
        assert_eq!(evidence.current_live_bytes(), 0);
        assert_eq!(evidence.active_reservations(), 0);

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn independent_parser_outcomes_do_not_cross_pending_candidates() {
        let prepare = |owner: &mut ImportStoreSessionOwner, amount| {
            charge_observed_prefix(owner, ImportDimension::DetectionWork, amount);
            submit_two_node(owner).expect("each owner must retain its own validated candidate");
        };
        let (left, left_account) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| prepare(owner, 1),
        );
        let (right, right_account) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _account| prepare(owner, 2),
        );

        let left_terminal = scene_activation::finish_scene(left)
            .expect("the left parser must accept only its own candidate");
        let right_terminal = scene_activation::finish_scene(right)
            .expect("the right parser must reject only its own candidate");
        assert!(left_terminal.is_success());
        assert!(!right_terminal.is_success());
        assert!(matches!(
            &right_terminal,
            ImportStoreTerminalOutcome::Failure {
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
        for factory in [left_account, right_account] {
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }

    #[test]
    fn sibling_scenes_keep_their_publication_and_ledger_inseparable() {
        let prepare = |owner: &mut ImportStoreSessionOwner, amount| {
            charge_observed_prefix(owner, ImportDimension::DetectionWork, amount);
        };
        let (left, left_account) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                prepare(owner, 3);
                submit_two_node(owner).expect("the left owner must activate its candidate");
            },
        );
        let (right, right_account) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _account| {
                prepare(owner, 7);
                submit_two_node(owner).expect("the right owner must activate its candidate");
            },
        );

        let left = scene_activation::finish_scene(left)
            .expect("the left Scene must prepare its exact success owners");
        let right = scene_activation::finish_scene(right)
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
                terminal.evidence().terminal_cause(),
                ImportTerminalCause::Success
            );
        }
        drop((left, right));

        for factory in [left_account, right_account] {
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }

    #[test]
    fn raw_second_scene_submission_rejects_even_when_the_parser_accepts() {
        let (prepared, factory) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _factory| {
                submit_two_node(owner)
                    .expect("the first Scene request must install its pending owner");
                let first_pending = owner.account().snapshot();
                let second = submit_invalid_parent(owner);
                assert!(matches!(
                    second,
                    Err(ImportStoreActivationError::StoreUnavailable(
                        ImportStoreHostError::OperationConsumed
                    ))
                ));
                assert_eq!(owner.account().snapshot(), first_pending);
                assert_eq!(
                    owner
                        .completed_scene_boundary()
                        .expect("the first candidate must retain its validation boundary"),
                    Some(scene_activation::ImportStoreSceneBoundary::Validated)
                );
            },
        );
        let terminal =
            prepared.expect("a swallowed duplicate must retain the original error and ledger");
        assert!(!terminal.is_success());
        assert_eq!(terminal.evidence().committed_scene_publications(), 0);
        assert_eq!(terminal_failure(terminal.evidence()).code(), 0x494d_0003);

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn authoring_rejection_defers_terminal_prepare_until_parser_storage_is_released() {
        let (prepared, factory) = run_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Rejected,
            |owner, _factory| {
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
                let pending = owner.account().snapshot();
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
            terminal.evidence().terminal_cause(),
            ImportTerminalCause::Failure(_)
        ));

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn ledger_rejection_can_prepare_deferred_terminal_after_the_session_is_quiescent() {
        let limits = ResourceLimits {
            max_open_assets: 0,
            ..ResourceLimits::default()
        };

        let (prepared, factory) = run_scene_body(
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
        assert_eq!(
            terminal_failure(evidence).class(),
            ImportTerminalFailureClass::Ledger
        );

        drop(terminal);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn dropping_a_pending_scene_owner_releases_unpublished_storage() {
        let (request, factory) = request_scene_body(
            ResourceLimits::default(),
            ImportOperationControl::default(),
            ImportParserOutcome::Accepted,
            |owner, _| submit_two_node(owner).unwrap(),
        );
        drop(request);

        assert_eq!(factory.snapshot().live_accounts(), 0);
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
                    .expect("execution must reserve import scratch through the direct operation");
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
    fn execution_tightens_the_original_import_row_before_callbacks() {
        inspect_store_body(|owner, _account| {
            with_root(owner, |exec| {
                exec.tighten_dimension_policy(
                    ImportDimension::DetectionWork,
                    DimensionPolicy::counter(3, 2, 0),
                )
                .expect("the import execution must tighten its own qualified dimension");

                let group = exec
                    .raw
                    .bind_group([ImportDimension::DetectionWork])
                    .unwrap();
                let mut completed = false;
                let result = exec.raw.run_observed_action(group, [3], || {
                    completed = true;
                });
                assert!(
                    !completed,
                    "the tightened action budget rejects before execution"
                );
                assert!(matches!(
                    result,
                    Err(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Consumed,
                        dimension: ImportDimension::DetectionWork,
                        value: 3,
                        limit: 2,
                    }))
                ));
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
    fn execution_preserves_the_original_typed_ledger_cause() {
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

                let cause = cause.into_scope_abort_cause();
                assert!(matches!(
                    cause,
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
}
