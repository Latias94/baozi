use crate::{CapacityPlanError, OperationOwner};
use std::fmt;
use std::marker::PhantomData;
use std::mem::size_of;
use std::num::NonZeroU64;
#[cfg(test)]
use std::sync::MutexGuard;
#[cfg(test)]
use std::sync::Weak;
use std::sync::{Arc, Mutex};

mod borrowed;
mod direct;
mod evidence;
mod exclusive;
pub(crate) use borrowed::LedgerView;
pub(crate) use exclusive::{ExclusiveStorage, ExclusiveWork};
mod reservation;
mod storage;
mod usage;
mod work;
pub(crate) use storage::LedgerIdentity;
use storage::{
    DynamicStorage, SharedStorage, StorageOwner, StorageSlot, StorageView, StorageViewMut,
    lock_storage as lock,
};

pub(crate) use work::{ObservedWork, WorkEntry, WorkView, validate_storage_position};
use work::{WorkDimensionState, WorkMode, WorkPolicy, WorkState};

pub(crate) use reservation::LiveReservation;
use reservation::ReservationCore;
pub(crate) use reservation::RetainedStorageAttribution;

pub use usage::StoreResourceUsage;

#[cfg(test)]
use std::sync::atomic::Ordering;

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

/// Default hard limit for ledger-owned evidence storage.
pub const DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT: u64 = 1024 * 1024;

/// Identifies the internal evidence storage that could not be admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerEvidencePurpose {
    /// Original work and storage rows with their frozen dimension policies.
    Dimensions,
    /// Retained semantic progress state.
    Progress,
    /// The known payload of the shared storage owner.
    SharedStorage,
}

/// A bounded ledger evidence allocation could not be completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerEvidenceError {
    /// The original ledger storage owner is unavailable or inconsistent.
    StateShapeMismatch,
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
            Self::StateShapeMismatch => formatter.write_str("ledger storage state is inconsistent"),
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
            Self::StateShapeMismatch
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
}

/// Value policy for one owner-defined accounting dimension.
///
/// A ledger freezes this value at creation and may only replace it with a monotonically tighter
/// policy through its existing state owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DimensionPolicy {
    attempted_limit: u64,
    consumed_limit: u64,
    live_byte_limit: Option<u64>,
}

impl DimensionPolicy {
    /// Defines a counter-only dimension that cannot reserve byte capacity.
    pub const fn counter(attempted_limit: u64, consumed_limit: u64) -> Self {
        Self {
            attempted_limit,
            consumed_limit,
            live_byte_limit: None,
        }
    }

    /// Defines a byte-capacity dimension that may also carry work counters.
    pub const fn reservable_bytes(
        attempted_limit: u64,
        consumed_limit: u64,
        live_byte_limit: u64,
    ) -> Self {
        Self {
            attempted_limit,
            consumed_limit,
            live_byte_limit: Some(live_byte_limit),
        }
    }

    /// Returns the immutable attempted-work limit.
    pub const fn attempted_limit(self) -> u64 {
        self.attempted_limit
    }

    /// Returns the immutable consumed-work limit.
    pub const fn consumed_limit(self) -> u64 {
        self.consumed_limit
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
            live_byte_limit,
        })
    }
}

/// A failure while freezing central ledger policy.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerLimitsError<D> {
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
            Self::ConsumedLimitExceedsAttempted { .. } => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct StorageEntry {
    live_byte_limit: u64,
    state: StorageDimensionState,
}

/// Frozen aggregate limits for one ledger instance.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerLimits<D> {
    storage_rows: Vec<StorageEntry>,
    work_dimensions: Vec<WorkEntry<D>>,
    operation_live_byte_limit: u64,
    evidence_byte_limit: u64,
    current_administrative_bytes: u64,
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

impl<D: Copy> LedgerLimits<D> {
    /// Builds the closed owner's rows in its ordinal order without a key directory.
    pub fn new(
        operation_live_byte_limit: u64,
        dimensions: &[(D, DimensionPolicy)],
    ) -> Result<Self, LedgerLimitsError<D>> {
        Self::with_evidence_byte_limit(
            operation_live_byte_limit,
            DEFAULT_LEDGER_EVIDENCE_BYTE_LIMIT,
            dimensions,
        )
    }

    /// Admits each actual numeric backing once under the independent evidence ceiling.
    pub fn with_evidence_byte_limit(
        operation_live_byte_limit: u64,
        evidence_byte_limit: u64,
        dimensions: &[(D, DimensionPolicy)],
    ) -> Result<Self, LedgerLimitsError<D>> {
        let storage_count = dimensions
            .iter()
            .filter(|(_, policy)| policy.live_byte_limit.is_some())
            .count();
        let mut current_administrative_bytes = 0;
        let mut storage_rows = evidence::try_allocate_dimension_rows(
            storage_count,
            &mut current_administrative_bytes,
            evidence_byte_limit,
        )
        .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
        let mut work_dimensions = evidence::try_allocate_dimension_rows(
            dimensions.len(),
            &mut current_administrative_bytes,
            evidence_byte_limit,
        )
        .map_err(|cause| LedgerLimitsError::Evidence { cause })?;
        for &(dimension, policy) in dimensions {
            validate_dimension_policy(dimension, policy)?;
            let storage_slot = policy.live_byte_limit.map(|live_byte_limit| {
                let slot = StorageSlot::from_index(storage_rows.len());
                storage_rows.push(StorageEntry {
                    live_byte_limit,
                    state: StorageDimensionState::default(),
                });
                slot
            });
            work_dimensions.push(WorkEntry {
                dimension,
                storage_slot,
                policy: WorkPolicy::from(policy),
                state: WorkDimensionState::default(),
            });
        }
        Ok(Self {
            storage_rows,
            work_dimensions,
            operation_live_byte_limit,
            evidence_byte_limit,
            current_administrative_bytes,
        })
    }

    pub(crate) fn validate_position(&self, position: usize) -> Result<(), LedgerCause<D>> {
        validate_storage_position(&self.work_dimensions, position)
    }
}

/// An owner-neutral checked-ledger cause.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LedgerCause<D> {
    /// A hidden integration position is outside the original owner's rows.
    UnknownPosition { position: usize },
    /// A policy update attempted to change a dimension between counter and reservable shapes.
    DimensionPolicyShapeMismatch { dimension: D },
    /// The dimension is a counter and cannot reserve byte capacity.
    DimensionNotReservable { dimension: D },
    /// Checked arithmetic overflowed without mutating the prior state.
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
    /// A reservation was presented to a different ledger instance.
    OwnerMismatch,
    /// The process exhausted fresh ledger owner identities without reusing one.
    OwnerIdentityExhausted,
    /// A consumed or otherwise inactive reservation was reused.
    InactiveReservation,
    /// Another atomic publication transaction is already pending.
    PublicationAlreadyPending,
    /// This ledger already published its one durable output batch.
    PublicationAlreadyCompleted,
    /// Final evidence was requested while byte capacity remained operation-owned.
    LiveReservationsRemain { bytes: u64 },
    /// Final evidence was requested while zero-byte reservation capabilities remained active.
    ActiveReservationsRemain { count: u64 },
    /// Internal evidence storage could not be admitted or allocated safely.
    Evidence { cause: LedgerEvidenceError },
    /// The original work, storage, or administrative state is inconsistent.
    StateShapeMismatch,
}

impl<D: fmt::Debug> fmt::Display for LedgerCause<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPosition { position } => {
                write!(formatter, "unknown ledger row position {position}")
            }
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
            Self::OwnerMismatch => formatter.write_str("reservation belongs to another ledger"),
            Self::OwnerIdentityExhausted => {
                formatter.write_str("ledger owner identities exhausted")
            }
            Self::InactiveReservation => formatter.write_str("reservation is no longer active"),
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
            Self::Evidence { cause } => write!(formatter, "ledger evidence failed: {cause}"),
            Self::StateShapeMismatch => {
                formatter.write_str("ledger work, storage, or administrative state is inconsistent")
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DimensionState {
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    retained_output_bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct StorageDimensionState {
    current_live_bytes: u64,
    peak_live_bytes: u64,
    retained_output_bytes: u64,
}

impl DimensionState {
    pub(crate) const fn attempted(self) -> u64 {
        self.attempted
    }
    pub(crate) const fn consumed(self) -> u64 {
        self.consumed
    }
    pub(crate) const fn current_live_bytes(self) -> u64 {
        self.current_live_bytes
    }
    #[cfg(test)]
    pub(crate) const fn peak_live_bytes(self) -> u64 {
        self.peak_live_bytes
    }

    fn join(work: WorkDimensionState, storage: Option<StorageDimensionState>) -> Self {
        let storage = storage.unwrap_or_default();
        Self {
            attempted: work.attempted,
            consumed: work.consumed,
            current_live_bytes: storage.current_live_bytes,
            peak_live_bytes: storage.peak_live_bytes,
            retained_output_bytes: storage.retained_output_bytes,
        }
    }
}

#[derive(Debug)]
pub(crate) struct LedgerState {
    rows: Vec<StorageEntry>,
    header: LedgerHeader,
}

#[derive(Debug)]
pub(crate) struct LedgerHeader {
    current_live_bytes: u64,
    peak_live_bytes: u64,
    active_reservations: u64,
    retained_output_bytes: u64,
    retained_output_reservations: u64,
    evidence_byte_limit: u64,
    current_administrative_bytes: u64,
    publication: PublicationState,
}

#[derive(Clone, Copy)]
struct ReservationProjection {
    storage_slot: StorageSlot,
    dimension_live: u64,
    operation_live: u64,
    active_reservations: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicationState {
    Open,
    Closing,
    Published,
}

/// Shared accounting state branded by one operation domain.
pub(crate) struct Ledger<O, D> {
    identity: LedgerIdentity,
    work: WorkState<D>,
    state: DynamicStorage,
    operation_live_byte_limit: u64,
    operation_owner: PhantomData<fn() -> O>,
}

/// Test-only scalar observation of one ledger's live reservation state.
#[cfg(test)]
pub(crate) struct LedgerTestProbe {
    state: Weak<Mutex<Option<LedgerState>>>,
}

#[cfg(test)]
impl LedgerTestProbe {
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
}

impl<O, D> fmt::Debug for Ledger<O, D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Ledger").finish_non_exhaustive()
    }
}

impl<O, D> Ledger<O, D>
where
    O: OperationOwner,
    D: Copy + fmt::Debug,
{
    pub(crate) fn identity(&self) -> LedgerIdentity {
        self.identity
    }

    /// Consumes the closed owner's actual rows, with no registration or phase attribution.
    pub(crate) fn try_new(limits: LedgerLimits<D>) -> Result<Self, LedgerCause<D>> {
        let LedgerLimits {
            storage_rows,
            work_dimensions,
            operation_live_byte_limit,
            evidence_byte_limit,
            current_administrative_bytes,
        } = limits;
        let identity = LedgerIdentity::try_new().ok_or(LedgerCause::OwnerIdentityExhausted)?;
        Ok(Self {
            identity,
            work: WorkState::new(work_dimensions),
            state: DynamicStorage::Inline(Some(LedgerState {
                rows: storage_rows,
                header: LedgerHeader {
                    current_live_bytes: 0,
                    peak_live_bytes: 0,
                    active_reservations: 0,
                    retained_output_bytes: 0,
                    retained_output_reservations: 0,
                    evidence_byte_limit,
                    current_administrative_bytes,
                    publication: PublicationState::Open,
                },
            })),
            operation_live_byte_limit,
            operation_owner: PhantomData,
        })
    }

    #[cfg(test)]
    pub(crate) fn test_shared_probe(&self) -> LedgerTestProbe {
        LedgerTestProbe {
            state: Arc::downgrade(
                self.state
                    .shared()
                    .expect("real storage admission has issued a shared owner"),
            ),
        }
    }

    /// Irreversibly revokes ordinary work before any terminal callback is delivered.
    pub(crate) fn seal_ordinary_work(&mut self) {
        self.view().seal_ordinary_work()
    }

    /// Closes the invocation after its terminal control owners have been retired.
    #[cfg(test)]
    pub(crate) fn close_work(&mut self) {
        self.view().close_work()
    }

    /// Installs both halves of a tighter mixed policy at one coherent observation point.
    #[cfg(test)]
    pub fn tighten_dimension_policy(
        &mut self,
        position: usize,
        upper_bound: DimensionPolicy,
    ) -> Result<(), LedgerCause<D>> {
        self.view().tighten_dimension_policy(position, upper_bound)
    }

    fn tighten_policy_in(
        work: &mut work::WorkView<'_, D>,
        storage: &mut StorageViewMut<'_>,
        position: usize,
        upper_bound: DimensionPolicy,
        outstanding: u64,
    ) -> Result<(), LedgerCause<D>> {
        Self::ensure_open_header(storage.header)?;
        if work.header.mode != WorkMode::Ordinary {
            return Err(LedgerCause::PublicationAlreadyCompleted);
        }
        let work_row = &mut work.rows[position];
        let dimension = work_row.dimension;
        let mut storage_row = work_row
            .storage_slot
            .map(|slot| {
                storage
                    .rows
                    .get_mut(slot.index())
                    .ok_or(LedgerCause::StateShapeMismatch)
            })
            .transpose()?;
        let current = DimensionPolicy {
            attempted_limit: work_row.policy.attempted_limit,
            consumed_limit: work_row.policy.consumed_limit,
            live_byte_limit: storage_row.as_ref().map(|row| row.live_byte_limit),
        };
        let policy = current
            .tighten_with(upper_bound)
            .ok_or(LedgerCause::DimensionPolicyShapeMismatch { dimension })?;
        work_row.policy = WorkPolicy::from(policy);
        if let (Some(row), Some(limit)) = (&mut storage_row, policy.live_byte_limit) {
            row.live_byte_limit = limit;
        }
        work::validate_work_state(dimension, work_row.policy, work_row.state, outstanding)?;
        if let Some(row) = storage_row
            && row.state.current_live_bytes > row.live_byte_limit
        {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: row.state.current_live_bytes,
                limit: row.live_byte_limit,
            });
        }
        Ok(())
    }

    fn ensure_open_header(state: &LedgerHeader) -> Result<(), LedgerCause<D>> {
        match state.publication {
            PublicationState::Open => Ok(()),
            PublicationState::Closing => Err(LedgerCause::PublicationAlreadyPending),
            PublicationState::Published => Err(LedgerCause::PublicationAlreadyCompleted),
        }
    }

    #[cfg(test)]
    pub(crate) fn reserve(
        &mut self,
        position: usize,
        bytes: u64,
    ) -> Result<LiveReservation<O, D>, LedgerCause<D>> {
        self.view().reserve(position, bytes)
    }

    fn reserve_selected_core(
        mut storage: StorageOwner<'_>,
        work_rows: &[WorkEntry<D>],
        operation_live_byte_limit: u64,
        position: usize,
        bytes: u64,
    ) -> Result<ReservationCore<O, D>, LedgerCause<D>> {
        let work_row = work_rows
            .get(position)
            .ok_or(LedgerCause::UnknownPosition { position })?;
        let (shared, projection) = if storage.shared().is_none() {
            let projection = Self::project_reservation_in(
                operation_live_byte_limit,
                &storage.read().view(),
                work_row,
                bytes,
            )?;
            let shared = storage
                .ensure_shared()
                .map_err(|cause| LedgerCause::Evidence { cause })?;
            Self::apply_reservation(&mut lock(shared).view_mut(), &projection);
            (shared, projection)
        } else {
            let shared = storage.shared().expect("selected shared storage");
            let mut state = lock(shared);
            let projection = Self::project_reservation_in(
                operation_live_byte_limit,
                &state.view(),
                work_row,
                bytes,
            )?;
            Self::apply_reservation(&mut state.view_mut(), &projection);
            (shared, projection)
        };
        Ok(ReservationCore::new(
            Arc::clone(shared),
            work_row.dimension,
            position,
            projection.storage_slot,
            bytes,
        ))
    }

    fn project_reservation_in(
        operation_live_byte_limit: u64,
        state: &StorageView<'_>,
        work_row: &WorkEntry<D>,
        bytes: u64,
    ) -> Result<ReservationProjection, LedgerCause<D>> {
        Self::ensure_open_header(state.header)?;
        let dimension = work_row.dimension;
        let storage_slot = work_row
            .storage_slot
            .ok_or(LedgerCause::DimensionNotReservable { dimension })?;
        let entry = state
            .rows
            .get(storage_slot.index())
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let limit = entry.live_byte_limit;
        let overflow = || LedgerCause::ArithmeticOverflow {
            class: CounterClass::Live,
            dimension,
        };
        let dimension_live = entry
            .state
            .current_live_bytes
            .checked_add(bytes)
            .ok_or_else(overflow)?;
        if dimension_live > limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: dimension_live,
                limit,
            });
        }
        let operation_live = state
            .current_live_bytes
            .checked_add(bytes)
            .ok_or_else(overflow)?;
        if operation_live > operation_live_byte_limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: operation_live,
                limit: operation_live_byte_limit,
            });
        }
        let active_reservations = state
            .active_reservations
            .checked_add(1)
            .ok_or_else(overflow)?;
        Ok(ReservationProjection {
            storage_slot,
            dimension_live,
            operation_live,
            active_reservations,
        })
    }

    fn apply_reservation(state: &mut StorageViewMut<'_>, projection: &ReservationProjection) {
        let row = &mut state.rows[projection.storage_slot.index()].state;
        row.current_live_bytes = projection.dimension_live;
        row.peak_live_bytes = row.peak_live_bytes.max(projection.dimension_live);
        state.current_live_bytes = projection.operation_live;
        state.peak_live_bytes = state.peak_live_bytes.max(projection.operation_live);
        state.active_reservations = projection.active_reservations;
    }

    #[cfg(test)]
    pub(crate) fn resize_reservation(
        &self,
        reservation: &mut LiveReservation<O, D>,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        self.check_reservation(reservation)?;
        Self::resize_core_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            self.operation_live_byte_limit,
            &mut reservation.core,
            bytes,
        )
    }

    fn resize_core_in(
        storage: &SharedStorage,
        operation_live_byte_limit: u64,
        reservation: &mut ReservationCore<O, D>,
        bytes: u64,
    ) -> Result<(), LedgerCause<D>> {
        let mut state = lock(storage);
        Self::ensure_open_header(&state.header)?;
        let dimension = reservation.dimension;
        let reservation = &mut reservation.attribution;
        if bytes == reservation.bytes {
            return Ok(());
        }
        let index = reservation.storage_slot.index();
        let row = state
            .rows
            .get(index)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let limit = row.live_byte_limit;
        let project = |current: u64| {
            current
                .checked_sub(reservation.bytes)
                .and_then(|value| value.checked_add(bytes))
                .ok_or(LedgerCause::ArithmeticOverflow {
                    class: CounterClass::Live,
                    dimension,
                })
        };
        let dimension_live = project(row.state.current_live_bytes)?;
        if dimension_live > limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: dimension_live,
                limit,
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
        let retained = if reservation.retained_output {
            Some((
                project(state.retained_output_bytes)?,
                project(row.state.retained_output_bytes)?,
            ))
        } else {
            None
        };
        if let Some((operation, dimension)) = retained {
            state.retained_output_bytes = operation;
            state.rows[index].state.retained_output_bytes = dimension;
        }
        let row = &mut state.rows[index].state;
        row.current_live_bytes = dimension_live;
        row.peak_live_bytes = row.peak_live_bytes.max(dimension_live);
        state.current_live_bytes = operation_live;
        state.peak_live_bytes = state.peak_live_bytes.max(operation_live);
        reservation.bytes = bytes;
        Ok(())
    }

    fn merge_retained_core_in(
        storage: &SharedStorage,
        work_rows: &[WorkEntry<D>],
        source: &mut RetainedStorageAttribution,
        destination: &mut Option<LiveReservation<O, D>>,
        position: usize,
    ) -> Result<(), LedgerCause<D>> {
        let mut state = lock(storage);
        Self::ensure_open_header(&state.header)?;
        let root = destination.as_ref().map(|root| &root.core.attribution);
        if !source.is_owned_by(storage) || root.is_some_and(|root| !root.is_owned_by(storage)) {
            return Err(LedgerCause::OwnerMismatch);
        }
        if !source.active || root.is_some_and(|root| !root.active) {
            return Err(LedgerCause::InactiveReservation);
        }
        let position = root.map_or(position, |root| root.dimension_position);
        if source.is_at(position) {
            return Err(LedgerCause::StateShapeMismatch);
        }
        let source_index = source.storage_slot.index();
        let source_row = state
            .rows
            .get(source_index)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let work_row = work_rows
            .get(position)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let dimension = work_row.dimension;
        let root_slot = work_row
            .storage_slot
            .ok_or(LedgerCause::DimensionNotReservable { dimension })?;
        let root_index = root_slot.index();
        let root_row = state
            .rows
            .get(root_index)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let limit = root_row.live_byte_limit;
        let overflow = || LedgerCause::ArithmeticOverflow {
            class: CounterClass::Live,
            dimension,
        };
        let bytes = source.bytes;
        let root_bytes = root
            .map_or(0, |root| root.bytes)
            .checked_add(bytes)
            .ok_or_else(overflow)?;
        let source_live = source_row
            .state
            .current_live_bytes
            .checked_sub(bytes)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let root_live = root_row
            .state
            .current_live_bytes
            .checked_add(bytes)
            .ok_or_else(overflow)?;
        if root_live > limit {
            return Err(LedgerCause::LimitExceeded {
                class: CounterClass::Live,
                dimension,
                value: root_live,
                limit,
            });
        }
        let source_retained = if source.retained_output { bytes } else { 0 };
        let root_retained = if root.is_some_and(|root| root.retained_output) {
            bytes
        } else {
            0
        };
        let source_retained_bytes = source_row
            .state
            .retained_output_bytes
            .checked_sub(source_retained)
            .ok_or(LedgerCause::StateShapeMismatch)?;
        let root_retained_bytes = root_row
            .state
            .retained_output_bytes
            .checked_add(root_retained)
            .ok_or_else(overflow)?;
        let retained_bytes = state
            .retained_output_bytes
            .checked_sub(source_retained)
            .ok_or(LedgerCause::StateShapeMismatch)?
            .checked_add(root_retained)
            .ok_or_else(overflow)?;
        let active_reservations = state
            .active_reservations
            .checked_sub(1)
            .ok_or(LedgerCause::StateShapeMismatch)?
            + u64::from(root.is_none());
        let retained_reservations = state
            .retained_output_reservations
            .checked_sub(u64::from(source.retained_output))
            .ok_or(LedgerCause::StateShapeMismatch)?;

        // Move attribution only: the backing remains live under the same aggregate charge.
        let source_row = &mut state.rows[source_index].state;
        source_row.current_live_bytes = source_live;
        source_row.retained_output_bytes = source_retained_bytes;
        let root_row = &mut state.rows[root_index].state;
        root_row.current_live_bytes = root_live;
        root_row.peak_live_bytes = root_row.peak_live_bytes.max(root_live);
        root_row.retained_output_bytes = root_retained_bytes;
        state.active_reservations = active_reservations;
        state.retained_output_bytes = retained_bytes;
        state.retained_output_reservations = retained_reservations;
        match destination {
            Some(root) => root.core.attribution.bytes = root_bytes,
            None => {
                *destination = Some(LiveReservation {
                    core: ReservationCore::new(
                        Arc::clone(storage),
                        dimension,
                        position,
                        root_slot,
                        bytes,
                    ),
                });
            }
        }
        source.disarm_after_merge();
        Ok(())
    }

    fn administrative_bytes(&self, storage: &LedgerState, progress_bytes: u64) -> Option<u64> {
        let buffers = [
            capacity_bytes(&self.work.rows).ok()?,
            capacity_bytes(&storage.rows).ok()?,
            progress_bytes,
            if self.state.shared().is_some() {
                u64::try_from(size_of::<Mutex<Option<LedgerState>>>()).ok()?
            } else {
                0
            },
        ];
        buffers.into_iter().try_fold(0_u64, u64::checked_add)
    }

    #[cfg(test)]
    pub(crate) fn known_administrative_bytes(&self, progress_bytes: u64) -> Option<u64> {
        self.administrative_bytes(&self.state.read(), progress_bytes)
    }

    /// Reads one dimension's actual work and storage state.
    #[cfg(test)]
    pub(crate) fn dimension_state(
        &self,
        position: usize,
    ) -> Result<DimensionState, LedgerCause<D>> {
        let work = self
            .work
            .rows
            .get(position)
            .ok_or(LedgerCause::UnknownPosition { position })?;
        let storage = self.state.read();
        let stored = storage.view().dimension_state(work.storage_slot)?;
        Ok(DimensionState::join(work.state, stored))
    }

    pub(crate) fn take_terminal_resource_usage(
        &self,
        progress_bytes: u64,
        work_dimension: usize,
        scratch_dimension: usize,
    ) -> Result<(StoreResourceUsage, Option<LedgerCause<D>>), LedgerCause<D>> {
        let storage = self.state.read();
        let cause = (storage.current_live_bytes != 0)
            .then_some(LedgerCause::LiveReservationsRemain {
                bytes: storage.current_live_bytes,
            })
            .or_else(|| {
                (storage.active_reservations != 0).then_some(
                    LedgerCause::ActiveReservationsRemain {
                        count: storage.active_reservations,
                    },
                )
            })
            .or_else(|| {
                (self.administrative_bytes(&storage, progress_bytes)
                    != Some(storage.current_administrative_bytes))
                .then_some(LedgerCause::StateShapeMismatch)
            });
        let usage = usage::resource_usage(&storage, &self.work, work_dimension, scratch_dimension)
            .map_err(|fallback| cause.clone().unwrap_or(fallback))?;
        Ok((usage, cause))
    }

    #[cfg(test)]
    fn check_reservation(&self, reservation: &LiveReservation<O, D>) -> Result<(), LedgerCause<D>> {
        Self::check_reservation_in(
            self.state.shared().ok_or(LedgerCause::OwnerMismatch)?,
            reservation,
        )
    }

    fn check_reservation_in(
        storage: &SharedStorage,
        reservation: &LiveReservation<O, D>,
    ) -> Result<(), LedgerCause<D>> {
        let attribution = &reservation.core.attribution;
        if !attribution.is_owned_by(storage) {
            return Err(LedgerCause::OwnerMismatch);
        }
        if !attribution.active {
            return Err(LedgerCause::InactiveReservation);
        }
        Ok(())
    }
}

pub(crate) fn capacity_bytes<T>(values: &Vec<T>) -> Result<u64, CapacityPlanError> {
    let bytes = values
        .capacity()
        .checked_mul(size_of::<T>())
        .ok_or(CapacityPlanError::CapacityOverflow)?;
    u64::try_from(bytes).map_err(|_| CapacityPlanError::CapacityOverflow)
}

fn release_evidence(state: &mut LedgerHeader, bytes: u64) {
    state.current_administrative_bytes = state.current_administrative_bytes.saturating_sub(bytes);
}

/// Retires output attribution after admissions have closed; real storage stays in its actual
/// allocation owners. Classification is accumulated in the existing dimension rows,
/// so terminal storage grows with neither dependency count nor path count.
fn release_retained_output_attributions(state: &mut StorageViewMut<'_>) {
    state.current_live_bytes -= state.retained_output_bytes;
    state.active_reservations -= state.retained_output_reservations;
    for entry in state.rows.iter_mut() {
        entry.state.current_live_bytes -= entry.state.retained_output_bytes;
        entry.state.retained_output_bytes = 0;
    }
    state.retained_output_bytes = 0;
    state.retained_output_reservations = 0;
}

#[cfg(test)]
mod tests;
