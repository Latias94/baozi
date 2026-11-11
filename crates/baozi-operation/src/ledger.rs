use crate::{CapacityPlan, CapacityPlanError, OperationOwner, ReplacementCapacityPlan};
use std::fmt;
use std::marker::PhantomData;
use std::mem::size_of;
use std::num::NonZeroU64;
#[cfg(test)]
use std::sync::Weak;
use std::sync::{Arc, Mutex, MutexGuard};

mod borrowed;
mod direct;
mod evidence;
mod exclusive;
pub(crate) use borrowed::{LedgerReadView, LedgerView};
pub(crate) use exclusive::{ExclusiveStorage, ExclusiveWork};
mod reservation;
mod snapshot;
mod storage;
mod work;
pub(crate) use storage::LedgerIdentity;
use storage::{DynamicStorage, StorageGuard, StorageOwner, StorageView, StorageViewMut};

pub(crate) use work::{
    InternalWork, ReservedProducerRow, WorkFrame, WorkLane, WorkLayout, WorkView,
};
use work::{WorkDimensionState, WorkEntry, WorkGrant, WorkMode, WorkPolicy, WorkState};

use reservation::ReservationCore;
pub(crate) use reservation::RetainedStorageAttribution;
pub use reservation::{LiveReservation, RetainedStorageAttributionError};

pub use snapshot::{DimensionSnapshot, LedgerSnapshot, PhaseSnapshot};
use snapshot::{
    dimension_snapshot, phase_catalog_shape_is_valid, phase_snapshot, take_final_snapshot,
    try_snapshot, validate_final_snapshot_shape,
};

#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
static EVIDENCE_ALLOCATION_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(crate) fn test_evidence_allocation_guard() -> MutexGuard<'static, ()> {
    EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("ledger evidence allocation test lock")
}

#[cfg(test)]
pub(crate) fn test_fail_next_evidence_allocation() {
    test_set_evidence_allocation_failure(true);
}

#[cfg(test)]
std::thread_local! {
    static FAIL_NEXT_EVIDENCE_ALLOCATION: std::cell::Cell<bool> = const {
        std::cell::Cell::new(false)
    };
    static FAIL_NEXT_EVIDENCE_OVER_ENVELOPE: std::cell::Cell<bool> = const {
        std::cell::Cell::new(false)
    };
    static PHASE_CATALOG_CONSTRUCTION_ENTRIES: std::cell::Cell<usize> = const {
        std::cell::Cell::new(0)
    };
}

#[cfg(test)]
fn test_set_evidence_allocation_failure(armed: bool) {
    FAIL_NEXT_EVIDENCE_ALLOCATION.with(|failpoint| failpoint.set(armed));
}

#[cfg(test)]
fn test_evidence_allocation_failure_is_armed() -> bool {
    FAIL_NEXT_EVIDENCE_ALLOCATION.with(std::cell::Cell::get)
}

#[cfg(test)]
fn test_take_evidence_allocation_failure() -> bool {
    FAIL_NEXT_EVIDENCE_ALLOCATION.with(|failpoint| failpoint.replace(false))
}

#[cfg(test)]
fn test_fail_next_evidence_over_envelope() {
    FAIL_NEXT_EVIDENCE_OVER_ENVELOPE.with(|failpoint| failpoint.set(true));
}

#[cfg(test)]
fn test_take_evidence_over_envelope_failure() -> bool {
    FAIL_NEXT_EVIDENCE_OVER_ENVELOPE.with(|failpoint| failpoint.replace(false))
}

#[cfg(test)]
pub(crate) fn test_phase_catalog_construction_entries() -> usize {
    PHASE_CATALOG_CONSTRUCTION_ENTRIES.with(std::cell::Cell::get)
}

/// Default hard limit for ledger-owned evidence indexes and staging storage.
pub const DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT: u64 = 1024 * 1024;

/// Identifies the internal evidence storage that could not be admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerEvidencePurpose {
    /// Frozen dimension policy and final dimension evidence.
    Dimensions,
    /// Phase accounting and final phase evidence.
    Phases,
    /// An immutable non-final evidence capture.
    Snapshot,
    /// Retained semantic progress state.
    Progress,
    /// The known payload of the shared storage owner.
    SharedStorage,
}

/// A bounded ledger evidence allocation could not be completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerEvidenceError {
    /// Frozen work and storage rows no longer match their preadmitted snapshot buffers.
    SnapshotShapeMismatch,
    /// The phase catalog no longer maps its append-only state positions exactly once.
    PhaseCatalogShapeMismatch,
    /// A tracked storage owner no longer matches the exact capacity bytes it must release.
    TrackedStorageCoverageMismatch {
        purpose: LedgerEvidencePurpose,
        retained_bytes: u64,
        capacity_bytes: u64,
    },
    /// Checked capacity planning rejected the requested storage.
    Capacity {
        purpose: LedgerEvidencePurpose,
        cause: CapacityPlanError,
    },
    /// The deterministic evidence envelope exceeded its independent hard limit.
    LimitExceeded {
        purpose: LedgerEvidencePurpose,
        value: u64,
        limit: u64,
    },
    /// The allocator rejected an already-admitted deterministic envelope.
    AllocationFailed {
        purpose: LedgerEvidencePurpose,
        requested_bytes: u64,
    },
}

impl fmt::Display for LedgerEvidenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SnapshotShapeMismatch => {
                formatter.write_str("ledger snapshot shape is inconsistent")
            }
            Self::PhaseCatalogShapeMismatch => {
                formatter.write_str("ledger phase catalog shape is inconsistent")
            }
            Self::TrackedStorageCoverageMismatch {
                purpose,
                retained_bytes,
                capacity_bytes,
            } => write!(
                formatter,
                "{purpose:?} ledger evidence owns {capacity_bytes} capacity bytes but its retained owner records {retained_bytes} bytes"
            ),
            Self::Capacity { purpose, cause } => {
                write!(
                    formatter,
                    "{purpose:?} ledger evidence capacity failed: {cause}"
                )
            }
            Self::LimitExceeded {
                purpose,
                value,
                limit,
            } => write!(
                formatter,
                "{purpose:?} ledger evidence reached {value} bytes, above limit {limit}"
            ),
            Self::AllocationFailed {
                purpose,
                requested_bytes,
            } => write!(
                formatter,
                "allocator rejected {requested_bytes} admitted bytes for {purpose:?} ledger evidence"
            ),
        }
    }
}

impl std::error::Error for LedgerEvidenceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Capacity { cause, .. } => Some(cause),
            Self::SnapshotShapeMismatch
            | Self::PhaseCatalogShapeMismatch
            | Self::TrackedStorageCoverageMismatch { .. }
            | Self::LimitExceeded { .. }
            | Self::AllocationFailed { .. } => None,
        }
    }
}

/// Identifies one accounting evidence class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CounterClass {
    /// Work requested before an action begins.
    Attempted,
    /// Work actually completed or observed.
    Consumed,
    /// Byte capacity retained by an active reservation.
    Live,
    /// Output waiting for atomic publication.
    PendingPublication,
    /// Canonical output published durably from the operation.
    Committed,
    /// Non-canonical outcome evidence published durably from the operation.
    PublishedOutcomeEvidence,
}

/// Value policy for one owner-defined accounting dimension.
///
/// A ledger freezes this value at creation and may only replace it with a monotonically tighter
/// policy through its existing state owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionPolicy {
    attempted_limit: u64,
    consumed_limit: u64,
    committed_limit: u64,
    published_outcome_evidence_limit: u64,
    live_byte_limit: Option<u64>,
}

impl DimensionPolicy {
    /// Defines a counter-only dimension that cannot reserve byte capacity.
    pub const fn counter(attempted_limit: u64, consumed_limit: u64, committed_limit: u64) -> Self {
        Self {
            attempted_limit,
            consumed_limit,
            committed_limit,
            published_outcome_evidence_limit: 0,
            live_byte_limit: None,
        }
    }

    /// Defines a byte-capacity dimension that may also carry counters and commitments.
    pub const fn reservable_bytes(
        attempted_limit: u64,
        consumed_limit: u64,
        committed_limit: u64,
        live_byte_limit: u64,
    ) -> Self {
        Self {
            attempted_limit,
            consumed_limit,
            committed_limit,
            published_outcome_evidence_limit: 0,
            live_byte_limit: Some(live_byte_limit),
        }
    }

    /// Adds an independent limit for retained published outcome evidence.
    pub const fn with_published_outcome_evidence_limit(mut self, limit: u64) -> Self {
        self.published_outcome_evidence_limit = limit;
        self
    }

    /// Returns the immutable attempted-work limit.
    pub const fn attempted_limit(self) -> u64 {
        self.attempted_limit
    }

    /// Returns the immutable consumed-work limit.
    pub const fn consumed_limit(self) -> u64 {
        self.consumed_limit
    }

    /// Returns the immutable committed-output limit.
    pub const fn committed_limit(self) -> u64 {
        self.committed_limit
    }

    /// Returns the immutable published-outcome-evidence limit.
    pub const fn published_outcome_evidence_limit(self) -> u64 {
        self.published_outcome_evidence_limit
    }

    /// Returns the live-byte limit, or `None` when the dimension is not reservable.
    pub const fn live_byte_limit(self) -> Option<u64> {
        self.live_byte_limit
    }

    fn tighten_with(self, upper_bound: Self) -> Option<Self> {
        let live_byte_limit = match (self.live_byte_limit, upper_bound.live_byte_limit) {
            (None, None) => None,
            (Some(current), Some(upper_bound)) => Some(current.min(upper_bound)),
            (None, Some(_)) | (Some(_), None) => return None,
        };
        let attempted_limit = self.attempted_limit.min(upper_bound.attempted_limit);
        Some(Self {
            attempted_limit,
            consumed_limit: self
                .consumed_limit
                .min(upper_bound.consumed_limit)
                .min(attempted_limit),
            committed_limit: self.committed_limit.min(upper_bound.committed_limit),
            published_outcome_evidence_limit: self
                .published_outcome_evidence_limit
                .min(upper_bound.published_outcome_evidence_limit),
            live_byte_limit,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StoragePolicy {
    committed_limit: u64,
    published_outcome_evidence_limit: u64,
    live_byte_limit: Option<u64>,
}

impl StoragePolicy {
    const fn from_policy(policy: DimensionPolicy) -> Self {
        Self {
            committed_limit: policy.committed_limit,
            published_outcome_evidence_limit: policy.published_outcome_evidence_limit,
            live_byte_limit: policy.live_byte_limit,
        }
    }

    const fn with_work(self, work: WorkPolicy) -> DimensionPolicy {
        DimensionPolicy {
            attempted_limit: work.attempted_limit,
            consumed_limit: work.consumed_limit,
            committed_limit: self.committed_limit,
            published_outcome_evidence_limit: self.published_outcome_evidence_limit,
            live_byte_limit: self.live_byte_limit,
        }
    }
}

/// A failure while freezing central ledger policy.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerLimitsError<D> {
    /// The same owner-defined dimension appeared more than once.
    DuplicateDimension { dimension: D },
    /// The consumed limit cannot exceed the corresponding attempted limit.
    ConsumedLimitExceedsAttempted {
        dimension: D,
        consumed_limit: u64,
        attempted_limit: u64,
    },
    /// Frozen policy evidence could not be stored within its independent bound.
    Evidence { cause: LedgerEvidenceError },
}

impl<D: fmt::Debug> fmt::Display for LedgerLimitsError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateDimension { dimension } => {
                write!(formatter, "duplicate ledger dimension {dimension:?}")
            }
            Self::ConsumedLimitExceedsAttempted {
                dimension,
                consumed_limit,
                attempted_limit,
            } => write!(
                formatter,
                "consumed limit {consumed_limit} exceeds attempted limit {attempted_limit} for {dimension:?}"
            ),
            Self::Evidence { cause } => write!(formatter, "cannot freeze ledger limits: {cause}"),
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for LedgerLimitsError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Evidence { cause } => Some(cause),
            Self::DuplicateDimension { .. } | Self::ConsumedLimitExceedsAttempted { .. } => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DimensionEntry<D> {
    dimension: D,
    policy: StoragePolicy,
    state: StorageDimensionState,
}

/// Frozen aggregate limits for one ledger instance.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerLimits<D> {
    dimensions: Vec<DimensionEntry<D>>,
    work_catalog: Vec<D>,
    work_dimensions: Vec<WorkEntry<D>>,
    dimension_snapshot_staging: Vec<(D, DimensionSnapshot)>,
    operation_live_byte_limit: u64,
    evidence_byte_limit: u64,
    current_administrative_bytes: u64,
    peak_administrative_bytes: u64,
}

fn validate_dimension_policy<D: Copy>(
    dimension: D,
    policy: DimensionPolicy,
) -> Result<(), LedgerLimitsError<D>> {
    if policy.consumed_limit > policy.attempted_limit {
        return Err(LedgerLimitsError::ConsumedLimitExceedsAttempted {
            dimension,
            consumed_limit: policy.consumed_limit,
            attempted_limit: policy.attempted_limit,
        });
    }
    Ok(())
}

impl<D> LedgerLimits<D>
where
    D: Copy + Ord + fmt::Debug,
{
    /// Validates and freezes central dimension policy and the operation-wide live-byte limit.
    pub fn new(
        operation_live_byte_limit: u64,
        dimensions: impl IntoIterator<Item = (D, DimensionPolicy)>,
    ) -> Result<Self, LedgerLimitsError<D>> {
        Self::with_evidence_byte_limit(
            operation_live_byte_limit,
            DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT,
            dimensions,
        )
    }

    /// Validates policy with an explicit independent bound for ledger evidence storage.
    pub fn with_evidence_byte_limit(
        operation_live_byte_limit: u64,
        evidence_byte_limit: u64,
        dimensions: impl IntoIterator<Item = (D, DimensionPolicy)>,
    ) -> Result<Self, LedgerLimitsError<D>> {
        let mut frozen: Vec<DimensionEntry<D>> = Vec::new();
        let mut work_catalog = Vec::new();
        let mut work_dimensions = Vec::new();
        let mut staging: Vec<(D, DimensionSnapshot)> = Vec::new();
        let mut current_administrative_bytes = 0;
        let mut peak_administrative_bytes = 0;
        for (dimension, policy) in dimensions {
            validate_dimension_policy(dimension, policy)?;
            let position = match frozen.binary_search_by_key(&dimension, |entry| entry.dimension) {
                Ok(_) => {
                    return Err(LedgerLimitsError::DuplicateDimension { dimension });
                }
                Err(position) => position,
            };
            let desired_dimension_capacity = frozen.len().saturating_add(1);
            try_grow_evidence_vec(
                &mut frozen,
                desired_dimension_capacity,
                &mut current_administrative_bytes,
                &mut peak_administrative_bytes,
                evidence_byte_limit,
                LedgerEvidencePurpose::Dimensions,
            )
            .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
            try_grow_evidence_vec(
                &mut work_catalog,
                desired_dimension_capacity,
                &mut current_administrative_bytes,
                &mut peak_administrative_bytes,
                evidence_byte_limit,
                LedgerEvidencePurpose::Dimensions,
            )
            .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
            try_grow_evidence_vec(
                &mut work_dimensions,
                desired_dimension_capacity,
                &mut current_administrative_bytes,
                &mut peak_administrative_bytes,
                evidence_byte_limit,
                LedgerEvidencePurpose::Dimensions,
            )
            .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
            let desired_staging_capacity = staging.len().saturating_add(1);
            try_grow_evidence_vec(
                &mut staging,
                desired_staging_capacity,
                &mut current_administrative_bytes,
                &mut peak_administrative_bytes,
                evidence_byte_limit,
                LedgerEvidencePurpose::Dimensions,
            )
            .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
            frozen.insert(
                position,
                DimensionEntry {
                    dimension,
                    policy: StoragePolicy::from_policy(policy),
                    state: StorageDimensionState::default(),
                },
            );
            work_catalog.insert(position, dimension);
            work_dimensions.insert(
                position,
                WorkEntry {
                    dimension,
                    policy: WorkPolicy {
                        attempted_limit: policy.attempted_limit,
                        consumed_limit: policy.consumed_limit,
                    },
                    state: WorkDimensionState::default(),
                },
            );
            staging.insert(position, (dimension, DimensionSnapshot::default()));
        }
        Ok(Self {
            dimensions: frozen,
            work_catalog,
            work_dimensions,
            dimension_snapshot_staging: staging,
            operation_live_byte_limit,
            evidence_byte_limit,
            current_administrative_bytes,
            peak_administrative_bytes,
        })
    }

    /// Returns one frozen dimension policy.
    pub fn dimension(&self, dimension: D) -> Option<DimensionPolicy> {
        let position = self.work_catalog.binary_search(&dimension).ok()?;
        Some(
            self.dimensions[position]
                .policy
                .with_work(self.work_dimensions[position].policy),
        )
    }

    #[cfg(test)]
    pub(crate) fn dimension_count(&self) -> usize {
        self.dimensions.len()
    }

    /// Returns the frozen operation-wide live-byte limit.
    pub const fn operation_live_byte_limit(&self) -> u64 {
        self.operation_live_byte_limit
    }

    /// Returns the independent hard limit for ledger evidence storage.
    pub const fn evidence_byte_limit(&self) -> u64 {
        self.evidence_byte_limit
    }

    /// Returns evidence bytes retained by the frozen policy and final staging buffers.
    pub const fn frozen_administrative_bytes(&self) -> u64 {
        self.current_administrative_bytes
    }

    /// Tightens the independent evidence bound without reallocating frozen policy.
    pub fn try_with_evidence_byte_limit(
        mut self,
        evidence_byte_limit: u64,
    ) -> Result<Self, LedgerLimitsError<D>> {
        if self.current_administrative_bytes > evidence_byte_limit {
            return Err(LedgerLimitsError::Evidence {
                cause: LedgerEvidenceError::LimitExceeded {
                    purpose: LedgerEvidencePurpose::Dimensions,
                    value: self.current_administrative_bytes,
                    limit: evidence_byte_limit,
                },
            });
        }
        self.evidence_byte_limit = evidence_byte_limit;
        Ok(self)
    }
}

/// An owner-neutral checked-ledger cause.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerCause<D> {
    /// The requested dimension is absent from the frozen policy.
    UnknownDimension { dimension: D },
    /// The requested phase is absent from a frozen phase catalog.
    UnknownPhase,
    /// The complete phase catalog declared the same phase more than once.
    DuplicatePhase,
    /// A policy update attempted to change a dimension between counter and reservable shapes.
    DimensionPolicyShapeMismatch { dimension: D },
    /// The dimension is a counter and cannot reserve byte capacity.
    DimensionNotReservable { dimension: D },
    /// Checked arithmetic overflowed without mutating the prior snapshot.
    ArithmeticOverflow { class: CounterClass, dimension: D },
    /// A checked counter crossed its frozen effective bound.
    LimitExceeded {
        class: CounterClass,
        dimension: D,
        value: u64,
        limit: u64,
    },
    /// Consumed work exceeded previously attempted work.
    ConsumedExceedsAttempted {
        dimension: D,
        consumed: u64,
        attempted: u64,
    },
    /// An atomic consumed batch was not sorted by dimension.
    ConsumedBatchOutOfOrder { previous: D, dimension: D },
    /// A reservation was presented to a different ledger instance.
    OwnerMismatch,
    /// The process exhausted fresh ledger owner identities without reusing one.
    OwnerIdentityExhausted,
    /// A consumed or otherwise inactive reservation was reused.
    InactiveReservation,
    /// A linear work permit was completed, released, or otherwise resolved more than once.
    InactiveLinearWorkPermit,
    /// A split requested more bytes than the reservation owns.
    SplitExceedsReservation { requested: u64, available: u64 },
    /// Another atomic publication transaction is already pending.
    PublicationAlreadyPending,
    /// This ledger already published its one durable output batch.
    PublicationAlreadyCompleted,
    /// Final evidence was requested while byte capacity remained operation-owned.
    LiveReservationsRemain { bytes: u64 },
    /// Final evidence was requested while zero-byte reservation capabilities remained active.
    ActiveReservationsRemain { count: u64 },
    /// Final evidence was requested while linear work still reserved consumed capacity.
    OutstandingLinearWorkPermits { count: u64 },
    /// Final evidence was requested while a publication transaction remained pending.
    PendingPublicationsRemain,
    /// Internal evidence storage could not be admitted or allocated safely.
    Evidence { cause: LedgerEvidenceError },
    /// Final snapshot staging no longer matches the frozen dimension and phase indexes.
    FinalSnapshotShapeMismatch,
}

impl<D: fmt::Debug> fmt::Display for LedgerCause<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownDimension { dimension } => {
                write!(formatter, "unknown ledger dimension {dimension:?}")
            }
            Self::UnknownPhase => formatter.write_str("unknown ledger phase"),
            Self::DuplicatePhase => formatter.write_str("duplicate ledger phase"),
            Self::DimensionPolicyShapeMismatch { dimension } => write!(
                formatter,
                "ledger dimension {dimension:?} cannot change between counter and reservable policy shapes"
            ),
            Self::DimensionNotReservable { dimension } => {
                write!(
                    formatter,
                    "ledger dimension {dimension:?} cannot reserve bytes"
                )
            }
            Self::ArithmeticOverflow { class, dimension } => {
                write!(formatter, "{class:?} counter overflowed for {dimension:?}")
            }
            Self::LimitExceeded {
                class,
                dimension,
                value,
                limit,
            } => write!(
                formatter,
                "{class:?} counter for {dimension:?} reached {value}, above limit {limit}"
            ),
            Self::ConsumedExceedsAttempted {
                dimension,
                consumed,
                attempted,
            } => write!(
                formatter,
                "consumed {consumed} exceeds attempted {attempted} for {dimension:?}"
            ),
            Self::ConsumedBatchOutOfOrder {
                previous,
                dimension,
            } => write!(
                formatter,
                "consumed batch dimension {dimension:?} follows later dimension {previous:?}"
            ),
            Self::OwnerMismatch => formatter.write_str("reservation belongs to another ledger"),
            Self::OwnerIdentityExhausted => {
                formatter.write_str("ledger owner identities exhausted")
            }
            Self::InactiveReservation => formatter.write_str("reservation is no longer active"),
            Self::InactiveLinearWorkPermit => {
                formatter.write_str("linear work permit is no longer active")
            }
            Self::SplitExceedsReservation {
                requested,
                available,
            } => write!(
                formatter,
                "cannot split {requested} bytes from a {available}-byte reservation"
            ),
            Self::PublicationAlreadyPending => {
                formatter.write_str("a publication transaction is already pending")
            }
            Self::PublicationAlreadyCompleted => {
                formatter.write_str("the ledger already published its durable output")
            }
            Self::LiveReservationsRemain { bytes } => {
                write!(formatter, "{bytes} live bytes remain reserved")
            }
            Self::ActiveReservationsRemain { count } => {
                write!(
                    formatter,
                    "{count} live reservation capabilities remain active"
                )
            }
            Self::OutstandingLinearWorkPermits { count } => {
                write!(formatter, "{count} linear work permits remain active")
            }
            Self::PendingPublicationsRemain => {
                formatter.write_str("publication transactions remain pending")
            }
            Self::Evidence { cause } => write!(formatter, "ledger evidence failed: {cause}"),
            Self::FinalSnapshotShapeMismatch => {
                formatter.write_str("final snapshot staging does not match ledger indexes")
            }
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for LedgerCause<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Evidence { cause } => Some(cause),
            _ => None,
        }
    }
}

/// A finalization invariant failure that preserves the ledger's exact last snapshot.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerFinishError<P, D> {
    cause: LedgerCause<D>,
    snapshot: LedgerSnapshot<P, D>,
}

impl<P, D> LedgerFinishError<P, D> {
    /// Returns the invariant that prevented clean finalization.
    pub const fn cause(&self) -> &LedgerCause<D> {
        &self.cause
    }

    /// Returns the exact non-normalized evidence observed at finalization.
    pub const fn snapshot(&self) -> &LedgerSnapshot<P, D> {
        &self.snapshot
    }

    /// Separates the invariant cause from its exact evidence for outcome composition.
    pub fn into_parts(self) -> (LedgerCause<D>, LedgerSnapshot<P, D>) {
        (self.cause, self.snapshot)
    }
}

impl<P, D: fmt::Debug> fmt::Display for LedgerFinishError<P, D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "ledger finalization invariant failed: {}",
            self.cause
        )
    }
}

impl<P, D> std::error::Error for LedgerFinishError<P, D>
where
    P: fmt::Debug + 'static,
    D: fmt::Debug + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DimensionState {
    attempted: u64,
    consumed: u64,
    pending_consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    pending_publication: u64,
    committed: u64,
    committed_canonical_output: u64,
    published_outcome_evidence: u64,
    retained_output_bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct StorageDimensionState {
    current_live_bytes: u64,
    peak_live_bytes: u64,
    pending_publication: u64,
    committed: u64,
    committed_canonical_output: u64,
    published_outcome_evidence: u64,
    retained_output_bytes: u64,
}

impl DimensionState {
    const fn join(work: WorkDimensionState, storage: StorageDimensionState) -> Self {
        Self {
            attempted: work.attempted,
            consumed: work.consumed,
            pending_consumed: work.pending_consumed,
            current_live_bytes: storage.current_live_bytes,
            peak_live_bytes: storage.peak_live_bytes,
            pending_publication: storage.pending_publication,
            committed: storage.committed,
            committed_canonical_output: storage.committed_canonical_output,
            published_outcome_evidence: storage.published_outcome_evidence,
            retained_output_bytes: storage.retained_output_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PhaseState {
    current_live_bytes: u64,
    peak_live_bytes: u64,
    retained_output_bytes: u64,
}

#[derive(Debug, Clone, Copy)]
struct PhaseEntry<P> {
    phase: P,
    // The caller-declared lifecycle position is also the immutable accounting slot.
    state_position: usize,
}

#[derive(Debug)]
pub(crate) struct LedgerState<P, D> {
    dimensions: Vec<DimensionEntry<D>>,
    phases: Vec<PhaseEntry<P>>,
    phase_states: Vec<PhaseState>,
    dimension_snapshot_staging: Vec<(D, DimensionSnapshot)>,
    phase_snapshot_staging: Vec<(P, PhaseSnapshot)>,
    header: LedgerHeader<P>,
}

#[derive(Debug)]
pub(crate) struct LedgerHeader<P> {
    current_live_bytes: u64,
    peak_live_bytes: u64,
    active_reservations: u64,
    retained_output_bytes: u64,
    retained_output_reservations: u64,
    evidence_byte_limit: u64,
    current_administrative_bytes: u64,
    peak_administrative_bytes: u64,
    publication: PublicationState,
    last_completed_phase: Option<P>,
}

struct ReservationPositions<D> {
    dimension: Result<usize, LedgerCause<D>>,
    phase: Result<usize, LedgerCause<D>>,
}

#[derive(Clone, Copy)]
struct ReservationProjection {
    dimension_position: usize,
    dimension_live: u64,
    operation_live: u64,
    phase_position: usize,
    phase_live: u64,
    active_reservations: u64,
}

#[derive(Clone, Copy)]
enum StorageAdmission {
    Ordinary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicationState {
    Open,
    Closing,
    Published,
}

/// Shared accounting state branded by one operation domain.
pub(crate) struct Ledger<O, P, D> {
    identity: LedgerIdentity,
    work_catalog: Vec<D>,
    work: WorkState<D>,
    phase_catalogue: Vec<PhaseEntry<P>>,
    state: DynamicStorage<P, D>,
    operation_live_byte_limit: u64,
    operation_owner: PhantomData<fn() -> O>,
}

/// Allocation-free scalar observation used only to prove scoped planning cleanup.
/// Read-only storage evidence borrowed from one local invocation, with no shared ownership.
#[derive(Clone, Copy)]
pub(crate) struct LedgerStorageObservation<'op, P, D> {
    position: usize,
    #[expect(
        clippy::type_complexity,
        reason = "the zero-size marker combines an invariant invocation brand with local-only and key variance constraints"
    )]
    local: PhantomData<(
        &'op std::cell::Cell<()>,
        fn(&'op mut ()) -> &'op mut (),
        fn(P, D) -> (P, D),
    )>,
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct LedgerPlanningState {
    current_live_bytes: u64,
    active_reservations: u64,
}

#[cfg(test)]
impl LedgerPlanningState {
    pub(crate) const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }

    pub(crate) const fn active_reservations(self) -> u64 {
        self.active_reservations
    }
}

/// Result of transferring one completed work prefix out of a linear permit.
///
/// A ledger limit is checked against both public consumed evidence and the still-pending suffix.
/// The check can therefore fail after the requested prefix has already completed in the caller.
/// That prefix remains non-refundable and this result tells wrapper permits whether their mirrored
/// remaining count must advance even though the ledger cause remains terminal.
#[must_use = "linear work completion must preserve both progress and its ledger outcome"]
pub(crate) enum LinearWorkCompletion<D> {
    Completed,
    CompletedWithLedgerFailure(LedgerCause<D>),
    NotCompleted(LedgerCause<D>),
}

impl<D> LinearWorkCompletion<D> {
    pub(crate) fn into_result(self) -> Result<(), LedgerCause<D>> {
        match self {
            Self::Completed => Ok(()),
            Self::CompletedWithLedgerFailure(cause) | Self::NotCompleted(cause) => Err(cause),
        }
    }
}

/// Test-only scalar observation of one ledger's live reservation state.
#[cfg(test)]
pub(crate) struct LedgerTestProbe<P, D> {
    state: Weak<Mutex<Option<LedgerState<P, D>>>>,
}

#[cfg(test)]
impl<P, D> LedgerTestProbe<P, D> {
    pub(crate) fn is_available(&self) -> bool {
        self.state.strong_count() != 0
    }

    pub(crate) fn active_reservations(&self) -> u64 {
        self.state
            .upgrade()
            .map_or(0, |state| lock(&state).active_reservations)
    }

    pub(crate) fn current_live_bytes(&self) -> u64 {
        self.state
            .upgrade()
            .map_or(0, |state| lock(&state).current_live_bytes)
    }

    pub(crate) fn terminal_backing_capacity(&self) -> usize {
        self.state.upgrade().map_or(0, |state| {
            let state = lock(&state);
            state.dimension_snapshot_staging.capacity() + state.phase_snapshot_staging.capacity()
        })
    }
}

impl<O, P, D> fmt::Debug for Ledger<O, P, D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Ledger").finish_non_exhaustive()
    }
}

impl<O, P, D> Ledger<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord + fmt::Debug,
{
    /// Creates a ledger with one complete, immutable phase vocabulary.
    pub(crate) fn try_new(limits: LedgerLimits<D>, phases: &[P]) -> Result<Self, LedgerCause<D>> {
        #[cfg(test)]
        PHASE_CATALOG_CONSTRUCTION_ENTRIES.with(|entries| {
            entries.set(entries.get().saturating_add(1));
        });
        let LedgerLimits {
            dimensions,
            work_catalog,
            work_dimensions,
            dimension_snapshot_staging,
            operation_live_byte_limit,
            evidence_byte_limit,
            current_administrative_bytes,
            peak_administrative_bytes,
        } = limits;
        let mut state = LedgerState {
            dimensions,
            phases: Vec::new(),
            phase_states: Vec::new(),
            dimension_snapshot_staging,
            phase_snapshot_staging: Vec::new(),
            header: LedgerHeader {
                current_live_bytes: 0,
                peak_live_bytes: 0,
                active_reservations: 0,
                retained_output_bytes: 0,
                retained_output_reservations: 0,
                evidence_byte_limit,
                current_administrative_bytes,
                peak_administrative_bytes,
                publication: PublicationState::Open,
                last_completed_phase: None,
            },
        };
        for phase in phases {
            try_insert_phase_catalog_entry(&mut state, *phase)?;
        }
        let mut phase_catalogue = Vec::new();
        let evidence_byte_limit = state.evidence_byte_limit;
        try_grow_evidence_vec(
            &mut phase_catalogue,
            state.phases.len(),
            &mut state.header.current_administrative_bytes,
            &mut state.header.peak_administrative_bytes,
            evidence_byte_limit,
            LedgerEvidencePurpose::Phases,
        )
        .map_err(|cause| LedgerCause::Evidence { cause })?;
        phase_catalogue.extend_from_slice(&state.phases);
        let identity = LedgerIdentity::try_new().ok_or(LedgerCause::OwnerIdentityExhausted)?;
        Ok(Self {
            identity,
            work: WorkState::new(work_catalog.len(), work_dimensions),
            work_catalog,
            phase_catalogue,
            state: DynamicStorage::Inline(Some(state)),
            operation_live_byte_limit,
            operation_owner: PhantomData,
        })
    }

    #[cfg(test)]
    pub(crate) fn test_probe(&mut self) -> LedgerTestProbe<P, D> {
        LedgerTestProbe {
            state: Arc::downgrade(self.state.ensure_shared().expect("test storage promotion")),
        }
    }

    #[cfg(test)]
    pub(crate) fn test_shared_probe(&self) -> LedgerTestProbe<P, D> {
        LedgerTestProbe {
            state: Arc::downgrade(
                self.state
                    .shared()
                    .expect("retained startup has issued storage"),
            ),
        }
    }

    pub(crate) fn ensure_work_open(&self) -> Result<(), LedgerCause<D>> {
        self.work.as_read(&self.work_catalog).ensure_ordinary_open()
    }

    fn bound_dimension_position(&self, dimension: D) -> Result<usize, LedgerCause<D>> {
        self.work_catalog
            .binary_search(&dimension)
            .map_err(|_| LedgerCause::UnknownDimension { dimension })
    }

    fn bound_phase_position(&self, phase: P) -> Result<usize, LedgerCause<D>> {
        self.phase_catalogue
            .iter()
            .find(|entry| entry.phase == phase)
            .map(|entry| entry.state_position)
            .ok_or(LedgerCause::UnknownPhase)
    }

    /// Irreversibly revokes ordinary work before any terminal callback is delivered.
    pub(crate) fn seal_ordinary_work(&mut self) -> Result<(), LedgerCause<D>> {
        self.view().seal_ordinary_work()
    }

    /// Closes the invocation only after all work owners explicitly resolve.
    #[cfg(test)]
    pub(crate) fn close_work(&mut self) -> Result<(), LedgerCause<D>> {
        self.view().close_work()
    }

    /// Charges non-refundable attempted work before an action.
    pub fn charge_attempted(&mut self, dimension: D, amount: u64) -> Result<(), LedgerCause<D>> {
        self.view().charge_attempted(dimension, amount)
    }

    /// Installs both halves of a tighter mixed policy at one coherent observation point.
    pub fn tighten_dimension_policy(
        &mut self,
        dimension: D,
        upper_bound: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        self.view().tighten_dimension_policy(dimension, upper_bound)
    }

    fn tighten_policy_in(
        work: &mut work::WorkView<'_, D>,
        storage: &mut StorageViewMut<'_, P, D>,
        position: usize,
        dimension: D,
        upper_bound: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        Self::ensure_open_header(storage.header)?;
        if work.header.mode != WorkMode::Ordinary {
            return Err(LedgerCause::PublicationAlreadyCompleted);
        }
        let work_row = &mut work.rows[position];
        let storage_row = &mut storage.dimensions[position];
        let policy = storage_row
            .policy
            .with_work(work_row.policy)
            .tighten_with(upper_bound)
            .ok_or(LedgerCause::DimensionPolicyShapeMismatch { dimension })?;
        work_row.policy = WorkPolicy {
            attempted_limit: policy.attempted_limit,
            consumed_limit: policy.consumed_limit,
        };
        storage_row.policy = StoragePolicy::from_policy(policy);
        validate_dimension_state(
            dimension,
            policy,
            DimensionState::join(work_row.state, storage_row.state),
        )
    }

    /// Records a non-refundable physically completed scalar prefix.
    pub fn charge_consumed(&mut self, dimension: D, amount: u64) -> Result<(), LedgerCause<D>> {
        self.view().charge_consumed(dimension, amount)
    }

    pub fn charge_observed_batch(&mut self, charges: &[(D, u64)]) -> Result<(), LedgerCause<D>> {
        self.view().charge_observed_batch(charges)
    }

    pub fn charge_consumed_batch<const N: usize>(
        &mut self,
        charges: &[(D, u64); N],
    ) -> Result<(), LedgerCause<D>> {
        self.view().charge_consumed_batch(charges)
    }

    fn ensure_storage_admission_header(
        state: &LedgerHeader<P>,
        admission: StorageAdmission,
    ) -> Result<(), LedgerCause<D>> {
        match (state.publication, admission) {
            (PublicationState::Open, StorageAdmission::Ordinary) => Ok(()),
            (PublicationState::Closing, _) => Err(LedgerCause::PublicationAlreadyPending),
            _ => Err(LedgerCause::PublicationAlreadyCompleted),
        }
    }

    /// Reserves byte capacity before allocation or backend entry.
    pub fn reserve(
        &mut self,
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<LiveReservation<O, P, D>, LedgerCause<D>> {
        self.view().reserve(phase, dimension, bytes)
    }

    fn reserve_selected_core(
        mut storage: StorageOwner<'_, P, D>,
        operation_live_byte_limit: u64,
        phase: P,
        dimension: D,
        bytes: u64,
        admission: StorageAdmission,
        positions: ReservationPositions<D>,
    ) -> Result<ReservationCore<O, P, D>, LedgerCause<D>> {
        if storage.shared().is_none() {
            let projection = Self::project_reservation_in(
                operation_live_byte_limit,
                &storage.read().view(),
                dimension,
                bytes,
                NonZeroU64::MIN,
                admission,
                positions,
            )?;
            let shared = storage
                .ensure_shared()
                .map_err(|cause| LedgerCause::Evidence { cause })?;
            Self::install_reservation(shared, phase, dimension, bytes, projection)
        } else {
            Self::reserve_core_in(
                storage
                    .shared()
                    .expect("shared selection remains installed"),
                operation_live_byte_limit,
                phase,
                dimension,
                bytes,
                admission,
                positions,
            )
        }
    }

    fn reserve_core_in(
        storage: &Arc<Mutex<Option<LedgerState<P, D>>>>,
        operation_live_byte_limit: u64,
        phase: P,
        dimension: D,
        bytes: u64,
        admission: StorageAdmission,
        positions: ReservationPositions<D>,
    ) -> Result<ReservationCore<O, P, D>, LedgerCause<D>> {
        let mut state = lock(storage);
        let projection = Self::project_reservation_in(
            operation_live_byte_limit,
            &state.view(),
            dimension,
            bytes,
            NonZeroU64::MIN,
            admission,
            positions,
        )?;
        Self::apply_reservation(&mut state.view_mut(), &projection);
        drop(state);
        Ok(ReservationCore::new(
            Arc::clone(storage),
            phase,
            projection.phase_position,
            dimension,
            projection.dimension_position,
            bytes,
        ))
    }

    fn install_reservation(
        storage: &Arc<Mutex<Option<LedgerState<P, D>>>>,
        phase: P,
        dimension: D,
        bytes: u64,
        projection: ReservationProjection,
    ) -> Result<ReservationCore<O, P, D>, LedgerCause<D>> {
        Self::apply_reservation(&mut lock(storage).view_mut(), &projection);
        Ok(ReservationCore::new(
            Arc::clone(storage),
            phase,
            projection.phase_position,
            dimension,
            projection.dimension_position,
            bytes,
        ))
    }

    fn apply_reservation(state: &mut StorageViewMut<'_, P, D>, projection: &ReservationProjection) {
        let ReservationProjection {
            dimension_position,
            dimension_live,
            operation_live,
            phase_position,
            phase_live,
            active_reservations,
        } = *projection;

        let dimension_state = &mut state.dimensions[dimension_position].state;
        dimension_state.current_live_bytes = dimension_live;
        dimension_state.peak_live_bytes = dimension_state.peak_live_bytes.max(dimension_live);
        let phase_state = &mut state.phase_states[phase_position];
        phase_state.current_live_bytes = phase_live;
        phase_state.peak_live_bytes = phase_state.peak_live_bytes.max(phase_live);
        state.current_live_bytes = operation_live;
        state.peak_live_bytes = state.peak_live_bytes.max(operation_live);
        state.active_reservations = active_reservations;
    }

    fn project_reservation_in(
        operation_live_byte_limit: u64,
        state: &StorageView<'_, P, D>,
        dimension: D,
        bytes: u64,
        reservation_count: NonZeroU64,
        admission: StorageAdmission,
        positions: ReservationPositions<D>,
    ) -> Result<ReservationProjection, LedgerCause<D>> {
        Self::ensure_storage_admission_header(state.header, admission)?;
        let dimension_position = positions.dimension?;
        let dimension_entry = &state.dimensions[dimension_position];
        let dimension_limit = dimension_entry
            .policy
            .live_byte_limit
            .ok_or(LedgerCause::DimensionNotReservable { dimension })?;
        let current_dimension = dimension_entry.state.current_live_bytes;
        let dimension_live =
            current_dimension
                .checked_add(bytes)
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })?;
        if dimension_live > dimension_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: dimension_live,
                limit: dimension_limit,
            });
        }
        let operation_live =
            state
                .current_live_bytes
                .checked_add(bytes)
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })?;
        if operation_live > operation_live_byte_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: operation_live,
                limit: operation_live_byte_limit,
            });
        }
        let phase_position = positions.phase?;
        let current_phase = state.phase_states[phase_position].current_live_bytes;
        let phase_live =
            current_phase
                .checked_add(bytes)
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })?;
        let active_reservations = state
            .active_reservations
            .checked_add(reservation_count.get())
            .ok_or(LedgerCause::ArithmeticOverflow {
                class: CounterClass::Live,
                dimension,
            })?;

        Ok(ReservationProjection {
            dimension_position,
            dimension_live,
            operation_live,
            phase_position,
            phase_live,
            active_reservations,
        })
    }

    /// Resizes one live reservation without changing its phase or dimension.
    ///
    /// Admission is atomic: a failed increase leaves both the token and every
    /// ledger counter unchanged, so callers may retain an already-live buffer.
    pub fn resize_reservation(
        &self,
        reservation: &mut LiveReservation<O, P, D>,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.check_reservation(reservation)?;
        self.resize_core(&mut reservation.core, bytes, StorageAdmission::Ordinary)
    }

    fn resize_core(
        &self,
        reservation: &mut ReservationCore<O, P, D>,
        bytes: u64,
        admission: StorageAdmission,
    ) -> Result<(), LedgerCause<D>> {
        Self::resize_core_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            self.operation_live_byte_limit,
            reservation,
            bytes,
            admission,
        )
    }

    fn resize_core_in(
        storage: &Arc<Mutex<Option<LedgerState<P, D>>>>,
        operation_live_byte_limit: u64,
        reservation: &mut ReservationCore<O, P, D>,
        bytes: u64,
        admission: StorageAdmission,
    ) -> Result<(), LedgerCause<D>> {
        let mut state = lock(storage);
        Self::resize_storage_in(
            &mut state.view_mut(),
            operation_live_byte_limit,
            reservation,
            bytes,
            admission,
        )
    }

    fn resize_storage_in(
        state: &mut StorageViewMut<'_, P, D>,
        operation_live_byte_limit: u64,
        reservation: &mut ReservationCore<O, P, D>,
        bytes: u64,
        admission: StorageAdmission,
    ) -> Result<(), LedgerCause<D>> {
        Self::ensure_storage_admission_header(state.header, admission)?;
        if bytes == reservation.bytes {
            return Ok(());
        }

        let dimension = reservation.dimension;
        let dimension_position = reservation.dimension_position;
        let phase_position = reservation.phase_position;
        if dimension_position >= state.dimensions.len()
            || phase_position >= state.phase_states.len()
        {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        let dimension_limit = state.dimensions[dimension_position]
            .policy
            .live_byte_limit
            .ok_or(LedgerCause::DimensionNotReservable { dimension })?;
        let project = |current: u64| {
            current
                .checked_sub(reservation.bytes)
                .and_then(|without_source| without_source.checked_add(bytes))
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })
        };

        let dimension_live = project(
            state.dimensions[dimension_position]
                .state
                .current_live_bytes,
        )?;
        if dimension_live > dimension_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: dimension_live,
                limit: dimension_limit,
            });
        }

        let operation_live = project(state.current_live_bytes)?;
        if operation_live > operation_live_byte_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: operation_live,
                limit: operation_live_byte_limit,
            });
        }

        let phase_live = project(state.phase_states[phase_position].current_live_bytes)?;
        let retained = if reservation.retained_output {
            Some((
                project(state.retained_output_bytes)?,
                project(
                    state.dimensions[dimension_position]
                        .state
                        .retained_output_bytes,
                )?,
                project(state.phase_states[phase_position].retained_output_bytes)?,
            ))
        } else {
            None
        };

        if let Some((operation, dimension, phase)) = retained {
            state.retained_output_bytes = operation;
            state.dimensions[dimension_position]
                .state
                .retained_output_bytes = dimension;
            state.phase_states[phase_position].retained_output_bytes = phase;
        }

        let dimension_state = &mut state.dimensions[dimension_position].state;
        dimension_state.current_live_bytes = dimension_live;
        dimension_state.peak_live_bytes = dimension_state.peak_live_bytes.max(dimension_live);
        let phase_state = &mut state.phase_states[phase_position];
        phase_state.current_live_bytes = phase_live;
        phase_state.peak_live_bytes = phase_state.peak_live_bytes.max(phase_live);
        state.current_live_bytes = operation_live;
        state.peak_live_bytes = state.peak_live_bytes.max(operation_live);
        reservation.bytes = bytes;
        Ok(())
    }

    /// Atomically replaces one reservation's phase, dimension, and byte capacity.
    ///
    /// Admission failure leaves the source token and every live/peak counter unchanged, so the
    /// caller may keep storage covered by the original reservation while unwinding or retrying.
    pub fn transition_reservation(
        &self,
        reservation: &mut LiveReservation<O, P, D>,
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        let positions = ReservationPositions {
            dimension: self.bound_dimension_position(dimension),
            phase: self.bound_phase_position(phase),
        };
        Self::transition_reservations_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            self.operation_live_byte_limit,
            std::slice::from_mut(reservation),
            phase,
            dimension,
            bytes,
            positions,
        )
    }

    /// Atomically reclassifies a reservation batch into one phase and dimension.
    ///
    /// `bytes` is distributed in source order, preserving each token's current size until the
    /// requested total is exhausted. The last token absorbs any requested growth. Admission or
    /// evidence failure leaves every token and every live current/peak counter unchanged. A
    /// projection that preserves the dimension or operation live total does not re-admit that
    /// unchanged total against a policy tightened below already-live evidence.
    pub fn transition_reservations(
        &mut self,
        reservations: &mut [LiveReservation<O, P, D>],
        phase: P,
        dimension: D,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        let positions = ReservationPositions {
            dimension: self.bound_dimension_position(dimension),
            phase: self.bound_phase_position(phase),
        };
        if reservations.is_empty() {
            if bytes != 0 {
                return Err(LedgerCause::SplitExceedsReservation {
                    requested: bytes,
                    available: 0,
                });
            }
            return Self::transition_storage_in(
                &mut self.state.write().view_mut(),
                self.operation_live_byte_limit,
                reservations,
                phase,
                dimension,
                bytes,
                0,
                positions,
            );
        }
        Self::transition_reservations_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            self.operation_live_byte_limit,
            reservations,
            phase,
            dimension,
            bytes,
            positions,
        )
    }

    fn transition_reservations_in(
        storage: &Arc<Mutex<Option<LedgerState<P, D>>>>,
        operation_live_byte_limit: u64,
        reservations: &mut [LiveReservation<O, P, D>],
        phase: P,
        dimension: D,
        bytes: u64,
        positions: ReservationPositions<D>,
    ) -> Result<(), LedgerCause<D>> {
        if reservations.is_empty() && bytes != 0 {
            return Err(LedgerCause::SplitExceedsReservation {
                requested: bytes,
                available: 0,
            });
        }
        for reservation in reservations.iter() {
            Self::check_reservation_in(storage, reservation)?;
            if reservation.core.retained_output {
                return Err(LedgerCause::OwnerMismatch);
            }
        }

        let source_bytes = reservations.iter().try_fold(0_u64, |total, reservation| {
            total
                .checked_add(reservation.core.bytes)
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })
        })?;
        let mut state = lock(storage);
        Self::transition_storage_in(
            &mut state.view_mut(),
            operation_live_byte_limit,
            reservations,
            phase,
            dimension,
            bytes,
            source_bytes,
            positions,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one atomic storage transition receives its current limit and already-bound source and target positions"
    )]
    fn transition_storage_in(
        state: &mut StorageViewMut<'_, P, D>,
        operation_live_byte_limit: u64,
        reservations: &mut [LiveReservation<O, P, D>],
        phase: P,
        dimension: D,
        bytes: u64,
        source_bytes: u64,
        positions: ReservationPositions<D>,
    ) -> Result<(), LedgerCause<D>> {
        Self::ensure_open_header(state.header)?;
        let dimension_position = positions.dimension?;
        let dimension_limit = state.dimensions[dimension_position]
            .policy
            .live_byte_limit
            .ok_or(LedgerCause::DimensionNotReservable { dimension })?;
        let phase_position = positions.phase?;
        if reservations.iter().any(|reservation| {
            reservation.core.dimension_position >= state.dimensions.len()
                || reservation.core.phase_position >= state.phase_states.len()
        }) {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        let target_dimension_source = reservations
            .iter()
            .filter(|reservation| reservation.core.dimension_position == dimension_position)
            .try_fold(0_u64, |total, reservation| {
                total
                    .checked_add(reservation.core.bytes)
                    .ok_or(LedgerCause::ArithmeticOverflow {
                        class: CounterClass::Live,
                        dimension,
                    })
            })?;
        let target_phase_source = reservations
            .iter()
            .filter(|reservation| reservation.core.phase_position == phase_position)
            .try_fold(0_u64, |total, reservation| {
                total
                    .checked_add(reservation.core.bytes)
                    .ok_or(LedgerCause::ArithmeticOverflow {
                        class: CounterClass::Live,
                        dimension,
                    })
            })?;
        let dimension_live_is_unchanged = target_dimension_source == bytes;
        let operation_live_is_unchanged = source_bytes == bytes;
        let project = |current: u64, source: u64| {
            current
                .checked_sub(source)
                .and_then(|without_source| without_source.checked_add(bytes))
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })
        };

        let dimension_live = project(
            state.dimensions[dimension_position]
                .state
                .current_live_bytes,
            target_dimension_source,
        )?;
        if !dimension_live_is_unchanged && dimension_live > dimension_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: dimension_live,
                limit: dimension_limit,
            });
        }
        let operation_live = project(state.current_live_bytes, source_bytes)?;
        if !operation_live_is_unchanged && operation_live > operation_live_byte_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: operation_live,
                limit: operation_live_byte_limit,
            });
        }
        let phase_live = project(
            state.phase_states[phase_position].current_live_bytes,
            target_phase_source,
        )?;

        for reservation in reservations.iter() {
            release_positioned_bytes_in(
                state,
                reservation.core.phase_position,
                reservation.core.dimension_position,
                reservation.core.bytes,
            );
        }
        let dimension_state = &mut state.dimensions[dimension_position].state;
        dimension_state.current_live_bytes = dimension_live;
        dimension_state.peak_live_bytes = dimension_state.peak_live_bytes.max(dimension_live);
        let phase_state = &mut state.phase_states[phase_position];
        phase_state.current_live_bytes = phase_live;
        phase_state.peak_live_bytes = phase_state.peak_live_bytes.max(phase_live);
        state.current_live_bytes = operation_live;
        state.peak_live_bytes = state.peak_live_bytes.max(operation_live);
        let last = reservations.len().saturating_sub(1);
        let mut remaining = bytes;
        for (index, reservation) in reservations.iter_mut().enumerate() {
            let target_bytes = if index == last {
                remaining
            } else {
                reservation.core.bytes.min(remaining)
            };
            remaining -= target_bytes;
            reservation.core.phase = phase;
            reservation.core.phase_position = phase_position;
            reservation.core.dimension = dimension;
            reservation.core.dimension_position = dimension_position;
            reservation.core.bytes = target_bytes;
        }
        debug_assert_eq!(remaining, 0);
        Ok(())
    }

    /// Splits bytes into a second reservation without changing live or peak accounting.
    pub fn split(
        &self,
        reservation: &mut LiveReservation<O, P, D>,
        bytes: u64,
    ) -> Result<LiveReservation<O, P, D>, LedgerCause<D>> {
        self.check_reservation(reservation)?;
        if reservation.core.retained_output {
            return Err(LedgerCause::OwnerMismatch);
        }
        let mut state = lock(self.state.shared().ok_or(LedgerCause::OwnerMismatch)?);
        Self::ensure_open(&state)?;
        if bytes > reservation.core.bytes {
            return Err(LedgerCause::SplitExceedsReservation {
                requested: bytes,
                available: reservation.core.bytes,
            });
        }
        state.active_reservations =
            state
                .active_reservations
                .checked_add(1)
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension: reservation.core.dimension,
                })?;
        drop(state);

        reservation.core.bytes -= bytes;
        let owner = reservation
            .core
            .owner
            .as_ref()
            .cloned()
            .ok_or(LedgerCause::OwnerMismatch)?;
        Ok(LiveReservation {
            core: ReservationCore::new(
                owner,
                reservation.core.phase,
                reservation.core.phase_position,
                reservation.core.dimension,
                reservation.core.dimension_position,
                bytes,
            ),
        })
    }

    /// Verifies that a live reservation belongs to this operation without mutating accounting.
    pub fn validate_live_reservation(
        &self,
        reservation: &LiveReservation<O, P, D>,
    ) -> Result<(), LedgerCause<D>> {
        self.check_reservation(reservation)
    }

    /// Captures immutable owner-neutral evidence without finalizing the ledger.
    pub fn try_snapshot(&mut self) -> Result<LedgerSnapshot<P, D>, LedgerEvidenceError> {
        try_snapshot(&mut self.state, &self.work_catalog, &self.work)
    }

    pub(crate) fn known_administrative_bytes(&self, progress_bytes: u64) -> Option<u64> {
        let storage = self.state.read();
        let buffers = [
            capacity_bytes(&self.work_catalog).ok()?,
            capacity_bytes(&self.work.rows).ok()?,
            capacity_bytes(&self.phase_catalogue).ok()?,
            capacity_bytes(&storage.dimensions).ok()?,
            capacity_bytes(&storage.phases).ok()?,
            capacity_bytes(&storage.phase_states).ok()?,
            capacity_bytes(&storage.dimension_snapshot_staging).ok()?,
            capacity_bytes(&storage.phase_snapshot_staging).ok()?,
            progress_bytes,
            if self.state.shared().is_some() {
                u64::try_from(size_of::<Mutex<Option<LedgerState<P, D>>>>()).ok()?
            } else {
                0
            },
        ];
        buffers.into_iter().try_fold(0_u64, u64::checked_add)
    }

    /// Copies one dimension's scalar evidence without allocating a full snapshot.
    pub fn dimension_evidence(&self, dimension: D) -> Result<DimensionSnapshot, LedgerCause<D>> {
        self.as_read().dimension_evidence(dimension)
    }

    /// Copies one phase's scalar evidence without allocating a full snapshot.
    pub fn phase_evidence(&self, phase: P) -> Option<PhaseSnapshot> {
        self.as_read().phase_evidence(phase)
    }

    /// Finalizes evidence only after every live reservation and pending transaction is gone.
    #[allow(
        clippy::result_large_err,
        reason = "boxing final evidence would allocate on the invariant-failure path"
    )]
    pub(crate) fn terminal_residue_cause(&self) -> Option<LedgerCause<D>> {
        self.as_read().terminal_residue_cause()
    }

    pub(crate) fn take_terminal_snapshot(
        &mut self,
        progress_bytes: u64,
    ) -> (LedgerSnapshot<P, D>, Option<LedgerCause<D>>) {
        let known = self.known_administrative_bytes(progress_bytes);
        let cause = self.terminal_residue_cause();
        let mut storage = self.state.write();
        let cause = cause.or_else(|| {
            (known != Some(storage.current_administrative_bytes))
                .then_some(LedgerCause::FinalSnapshotShapeMismatch)
        });
        let mut snapshot = take_final_snapshot(&mut storage, &self.work);
        snapshot.qualify_administrative_coverage(known);
        (snapshot, cause)
    }

    #[cfg(test)]
    #[expect(
        clippy::result_large_err,
        reason = "the test-only consuming path preserves the exact non-normalized snapshot without allocating"
    )]
    pub fn finish(mut self) -> Result<LedgerSnapshot<P, D>, LedgerFinishError<P, D>> {
        let (snapshot, cause) = self.take_terminal_snapshot(0);
        if let Some(cause) = cause {
            std::mem::forget(self);
            Err(LedgerFinishError { cause, snapshot })
        } else {
            Ok(snapshot)
        }
    }

    fn check_reservation(
        &self,
        reservation: &LiveReservation<O, P, D>,
    ) -> Result<(), LedgerCause<D>> {
        Self::check_reservation_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            reservation,
        )
    }

    fn check_reservation_in(
        storage: &Arc<Mutex<Option<LedgerState<P, D>>>>,
        reservation: &LiveReservation<O, P, D>,
    ) -> Result<(), LedgerCause<D>> {
        if !reservation.core.is_owned_by(storage) {
            return Err(LedgerCause::OwnerMismatch);
        }
        if !reservation.core.active {
            return Err(LedgerCause::InactiveReservation);
        }
        Ok(())
    }

    fn ensure_open(state: &LedgerState<P, D>) -> Result<(), LedgerCause<D>> {
        Self::ensure_open_header(&state.header)
    }

    fn ensure_open_header(state: &LedgerHeader<P>) -> Result<(), LedgerCause<D>> {
        match state.publication {
            PublicationState::Open => Ok(()),
            PublicationState::Closing => Err(LedgerCause::PublicationAlreadyPending),
            PublicationState::Published => Err(LedgerCause::PublicationAlreadyCompleted),
        }
    }
}

fn lock<P, D>(state: &Arc<Mutex<Option<LedgerState<P, D>>>>) -> StorageGuard<'_, P, D> {
    storage::lock_storage(state)
}

fn release_positioned_locked<P, D>(
    state: &mut LedgerState<P, D>,
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
) {
    release_positioned_in(
        &mut state.view_mut(),
        phase_position,
        dimension_position,
        bytes,
    );
}

fn release_positioned_in<P, D>(
    state: &mut StorageViewMut<'_, P, D>,
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
) {
    state.active_reservations = state.active_reservations.saturating_sub(1);
    state.current_live_bytes = state.current_live_bytes.saturating_sub(bytes);
    if let Some(entry) = state.dimensions.get_mut(dimension_position) {
        entry.state.current_live_bytes = entry.state.current_live_bytes.saturating_sub(bytes);
    }
    if let Some(phase_state) = state.phase_states.get_mut(phase_position) {
        phase_state.current_live_bytes = phase_state.current_live_bytes.saturating_sub(bytes);
    }
}

fn release_positioned_bytes_in<P, D>(
    state: &mut StorageViewMut<'_, P, D>,
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
) {
    state.current_live_bytes = state.current_live_bytes.saturating_sub(bytes);
    state.dimensions[dimension_position]
        .state
        .current_live_bytes = state.dimensions[dimension_position]
        .state
        .current_live_bytes
        .saturating_sub(bytes);
    state.phase_states[phase_position].current_live_bytes = state.phase_states[phase_position]
        .current_live_bytes
        .saturating_sub(bytes);
}

fn validate_dimension_state<D: Copy>(
    dimension: D,
    policy: DimensionPolicy,
    state: DimensionState,
) -> Result<(), LedgerCause<D>> {
    work::validate_work_state(
        dimension,
        WorkPolicy::from(policy),
        WorkDimensionState {
            attempted: state.attempted,
            consumed: state.consumed,
            pending_consumed: state.pending_consumed,
        },
    )?;
    if let Some(limit) = policy.live_byte_limit
        && state.current_live_bytes > limit
    {
        return Err(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension,
            value: state.current_live_bytes,
            limit,
        });
    }
    let committed = state
        .committed
        .checked_add(state.pending_publication)
        .ok_or(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Committed,
            dimension,
        })?;
    if committed > policy.committed_limit {
        return Err(LedgerCause::LimitExceeded {
            class: CounterClass::Committed,
            dimension,
            value: committed,
            limit: policy.committed_limit,
        });
    }
    if state.published_outcome_evidence > policy.published_outcome_evidence_limit {
        return Err(LedgerCause::LimitExceeded {
            class: CounterClass::PublishedOutcomeEvidence,
            dimension,
            value: state.published_outcome_evidence,
            limit: policy.published_outcome_evidence_limit,
        });
    }
    Ok(())
}

fn try_insert_phase_catalog_entry<P: Copy + Ord, D>(
    state: &mut LedgerState<P, D>,
    phase: P,
) -> Result<(), LedgerCause<D>> {
    if state.phases.iter().any(|entry| entry.phase == phase) {
        return Err(LedgerCause::DuplicatePhase);
    }
    let desired_phase_capacity = state.phases.len().saturating_add(1);
    try_grow_evidence_vec(
        &mut state.phases,
        desired_phase_capacity,
        &mut state.header.current_administrative_bytes,
        &mut state.header.peak_administrative_bytes,
        state.header.evidence_byte_limit,
        LedgerEvidencePurpose::Phases,
    )
    .map_err(|cause| LedgerCause::Evidence { cause })?;
    let desired_state_capacity = state.phase_states.len().saturating_add(1);
    try_grow_evidence_vec(
        &mut state.phase_states,
        desired_state_capacity,
        &mut state.header.current_administrative_bytes,
        &mut state.header.peak_administrative_bytes,
        state.header.evidence_byte_limit,
        LedgerEvidencePurpose::Phases,
    )
    .map_err(|cause| LedgerCause::Evidence { cause })?;
    let desired_staging_capacity = state.phase_snapshot_staging.len().saturating_add(1);
    try_grow_evidence_vec(
        &mut state.phase_snapshot_staging,
        desired_staging_capacity,
        &mut state.header.current_administrative_bytes,
        &mut state.header.peak_administrative_bytes,
        state.header.evidence_byte_limit,
        LedgerEvidencePurpose::Phases,
    )
    .map_err(|cause| LedgerCause::Evidence { cause })?;
    let state_position = state.phase_states.len();
    state.phase_states.push(PhaseState::default());
    state.phases.push(PhaseEntry {
        phase,
        state_position,
    });
    state
        .phase_snapshot_staging
        .push((phase, PhaseSnapshot::default()));
    Ok(())
}

fn try_grow_evidence_vec<T>(
    values: &mut Vec<T>,
    desired_capacity: usize,
    current_administrative_bytes: &mut u64,
    peak_administrative_bytes: &mut u64,
    evidence_byte_limit: u64,
    purpose: LedgerEvidencePurpose,
) -> Result<(), LedgerEvidenceError> {
    try_grow_evidence_vec_impl(
        values,
        desired_capacity,
        current_administrative_bytes,
        peak_administrative_bytes,
        evidence_byte_limit,
        purpose,
    )
}

#[allow(clippy::too_many_arguments)]
fn try_grow_evidence_vec_impl<T>(
    values: &mut Vec<T>,
    desired_capacity: usize,
    current_administrative_bytes: &mut u64,
    peak_administrative_bytes: &mut u64,
    evidence_byte_limit: u64,
    purpose: LedgerEvidencePurpose,
) -> Result<(), LedgerEvidenceError> {
    let original_len = values.len();
    let original_capacity = values.capacity();
    let original_current = *current_administrative_bytes;
    let source_plan =
        CapacityPlan::for_type::<T>(original_len, original_capacity, desired_capacity)
            .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    source_plan
        .verify_preflight(original_len, original_capacity)
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;

    // Existing spare capacity already satisfies the request. Keep the original owner untouched;
    // in particular, do not enter the allocator or change any accounting state.
    if source_plan.desired_capacity() <= original_capacity {
        source_plan
            .finish(original_len, original_capacity)
            .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
        return Ok(());
    }

    // A replacement backing is live alongside the old backing until the owner swap completes.
    // Admit the complete candidate envelope, not merely the eventual capacity delta, so a failed
    // allocation cannot create an uncharged transient peak.
    let original_bytes =
        capacity_bytes(values).map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let current_without_original =
        original_current
            .checked_sub(original_bytes)
            .ok_or(LedgerEvidenceError::Capacity {
                purpose,
                cause: CapacityPlanError::CapacityOverflow,
            })?;
    let replacement_plan = ReplacementCapacityPlan::for_type::<T>(
        original_len,
        original_capacity,
        source_plan.desired_capacity(),
    )
    .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    replacement_plan
        .verify_source(original_len, original_capacity)
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let candidate_plan = replacement_plan.candidate();
    candidate_plan
        .verify_preflight(0, 0)
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let replacement_envelope_bytes = replacement_plan
        .candidate_envelope_bytes()
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let admitted = original_current
        .checked_add(replacement_envelope_bytes)
        .ok_or(LedgerEvidenceError::Capacity {
            purpose,
            cause: CapacityPlanError::CapacityOverflow,
        })?;
    if admitted > evidence_byte_limit {
        return Err(LedgerEvidenceError::LimitExceeded {
            purpose,
            value: admitted,
            limit: evidence_byte_limit,
        });
    }
    let final_current_upper_bound = current_without_original
        .checked_add(replacement_envelope_bytes)
        .ok_or(LedgerEvidenceError::Capacity {
            purpose,
            cause: CapacityPlanError::CapacityOverflow,
        })?;

    *current_administrative_bytes = admitted;
    *peak_administrative_bytes = (*peak_administrative_bytes).max(admitted);

    let mut replacement = Vec::new();
    #[cfg(test)]
    if test_take_evidence_allocation_failure() {
        drop(replacement);
        *current_administrative_bytes = original_current;
        return Err(LedgerEvidenceError::AllocationFailed {
            purpose,
            requested_bytes: replacement_envelope_bytes,
        });
    }
    if replacement
        .try_reserve_exact(candidate_plan.allocator_additional())
        .is_err()
    {
        drop(replacement);
        *current_administrative_bytes = original_current;
        return Err(LedgerEvidenceError::AllocationFailed {
            purpose,
            requested_bytes: replacement_envelope_bytes,
        });
    }

    #[cfg(test)]
    let observed_capacity = if test_take_evidence_over_envelope_failure() {
        candidate_plan.envelope_capacity().saturating_add(1)
    } else {
        replacement.capacity()
    };
    #[cfg(not(test))]
    let observed_capacity = replacement.capacity();
    let actual_bytes = match candidate_plan.finish(0, observed_capacity) {
        Ok(bytes) => bytes,
        Err(cause) => {
            drop(replacement);
            *current_administrative_bytes = original_current;
            return Err(LedgerEvidenceError::Capacity { purpose, cause });
        }
    };
    debug_assert!(actual_bytes <= replacement_envelope_bytes);
    let unused_envelope_bytes = replacement_envelope_bytes - actual_bytes;
    let final_current = final_current_upper_bound - unused_envelope_bytes;

    // `replacement` has been fully admitted and qualified. Moving elements and swapping owners
    // are allocation-free; dropping the old backing happens before any accounting is reduced.
    replacement.append(values);
    std::mem::swap(values, &mut replacement);
    drop(replacement);
    *current_administrative_bytes = final_current;
    Ok(())
}

pub(crate) fn capacity_bytes<T>(values: &Vec<T>) -> Result<u64, CapacityPlanError> {
    let bytes = values
        .capacity()
        .checked_mul(size_of::<T>())
        .ok_or(CapacityPlanError::CapacityOverflow)?;
    u64::try_from(bytes).map_err(|_| CapacityPlanError::CapacityOverflow)
}

fn release_evidence<P>(state: &mut LedgerHeader<P>, bytes: u64) {
    state.current_administrative_bytes = state.current_administrative_bytes.saturating_sub(bytes);
}

/// Retires operation attribution at joint publication; allocation-bound physical leases remain
/// inside the actual output owners. Classification is accumulated in the existing catalog rows,
/// so terminal storage grows with neither dependency count nor path count.
fn release_retained_output_attributions<P, D>(state: &mut StorageViewMut<'_, P, D>) {
    state.current_live_bytes -= state.retained_output_bytes;
    state.active_reservations -= state.retained_output_reservations;
    for entry in state.dimensions.iter_mut() {
        entry.state.current_live_bytes -= entry.state.retained_output_bytes;
        entry.state.retained_output_bytes = 0;
    }
    for phase in state.phase_states.iter_mut() {
        phase.current_live_bytes -= phase.retained_output_bytes;
        phase.retained_output_bytes = 0;
    }
    state.retained_output_bytes = 0;
    state.retained_output_reservations = 0;
}

#[cfg(test)]
mod tests;
