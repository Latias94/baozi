use super::storage::{LedgerIdentity, SharedStorage, StorageViewMut, WeakStorage};
use super::{
    AttributionBatchCreateError, CanonicalOutput, DestinationKind, DestinationState,
    DimensionEntry, LedgerCause, LedgerState, OutcomeEvidenceDestination, OutputCommitment,
    PublicationDestination, lock, release_positioned_locked,
};
use crate::{CapacityPlan, OperationOwner};
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, Weak};

mod borrowed;
pub(crate) use borrowed::{FallbackBatchReadView, FallbackBatchView};
mod storage_owner;
pub(crate) use storage_owner::RetainedStorageAttribution;
pub use storage_owner::RetainedStorageAttributionError;

#[cfg(test)]
mod detach_tests;

/// A linear live-byte reservation issued by one ledger.
///
/// Reservations cannot be cloned or constructed outside this crate.
///
/// ```compile_fail
/// use baozi_operation::{LiveReservation, OperationOwner};
/// struct Owner;
/// impl OperationOwner for Owner {}
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Phase { Build }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Dimension { Bytes }
/// let reservation: LiveReservation<Owner, Phase, Dimension> = LiveReservation {};
/// ```
///
/// ```compile_fail
/// use baozi_operation::{
///     DimensionPolicy, LedgerLimits, OperationControl, OperationCoordinator, OperationOwner,
///     ProgressPhase, ProgressUnit,
/// };
/// struct Owner;
/// impl OperationOwner for Owner {}
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Phase { Build }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Progress { Work }
/// impl ProgressPhase for Progress {
///     fn order(self) -> u32 { 0 }
///     fn stable_id(self) -> &'static str { "work" }
/// }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Unit { Work }
/// impl ProgressUnit for Unit { fn stable_id(self) -> &'static str { "work" } }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Dimension { Bytes }
/// let limits = LedgerLimits::new(
///     8,
///     [(Dimension::Bytes, DimensionPolicy::reservable_bytes(8, 8, 8, 8))],
/// ).unwrap();
/// let mut operation = OperationCoordinator::<Owner, Phase, Progress, Unit, Dimension>::try_new(
///     OperationControl::default(), limits, &[Phase::Build],
/// ).unwrap();
/// let reservation = operation.checkpoint().reserve(Phase::Build, Dimension::Bytes, 1).unwrap();
/// let duplicate = reservation.clone();
/// ```
///
/// ```compile_fail
/// use baozi_operation::{
///     DimensionPolicy, LedgerLimits, OperationControl, OperationCoordinator, OperationOwner,
///     ProgressPhase, ProgressUnit,
/// };
/// struct ImportOwner;
/// impl OperationOwner for ImportOwner {}
/// struct PostProcessOwner;
/// impl OperationOwner for PostProcessOwner {}
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Phase { Build }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Progress { Work }
/// impl ProgressPhase for Progress {
///     fn order(self) -> u32 { 0 }
///     fn stable_id(self) -> &'static str { "work" }
/// }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Unit { Work }
/// impl ProgressUnit for Unit { fn stable_id(self) -> &'static str { "work" } }
/// #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
/// enum Dimension { Bytes }
/// let limits = || LedgerLimits::new(
///     8,
///     [(Dimension::Bytes, DimensionPolicy::reservable_bytes(8, 8, 8, 8))],
/// ).unwrap();
/// let mut import = OperationCoordinator::<ImportOwner, Phase, Progress, Unit, Dimension>::try_new(
///     OperationControl::default(), limits(), &[Phase::Build],
/// ).unwrap();
/// let mut postprocess = OperationCoordinator::<PostProcessOwner, Phase, Progress, Unit, Dimension>::try_new(
///     OperationControl::default(), limits(), &[Phase::Build],
/// ).unwrap();
/// let mut reservation = import.checkpoint().reserve(Phase::Build, Dimension::Bytes, 1).unwrap();
/// postprocess
///     .transition_reservation(&mut reservation, Phase::Build, Dimension::Bytes, 1)
///     .unwrap();
/// ```
#[must_use = "dropping a reservation releases its live byte capacity"]
pub struct LiveReservation<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) core: ReservationCore<O, P, D>,
}

pub(super) struct ReservationCore<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) owner: Option<SharedStorage<P, D>>,
    pub(super) retained_output: bool,
    retained_output_owner: Option<WeakStorage<P, D>>,
    pub(super) phase: P,
    pub(super) phase_position: usize,
    pub(super) dimension: D,
    pub(super) dimension_position: usize,
    pub(super) bytes: u64,
    pub(super) active: bool,
    operation_owner: PhantomData<fn() -> O>,
}

impl<O, P, D> ReservationCore<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) fn new(
        owner: Arc<Mutex<Option<LedgerState<P, D>>>>,
        phase: P,
        phase_position: usize,
        dimension: D,
        dimension_position: usize,
        bytes: u64,
    ) -> Self {
        Self {
            owner: Some(owner),
            retained_output: false,
            retained_output_owner: None,
            phase,
            phase_position,
            dimension,
            dimension_position,
            bytes,
            active: true,
            operation_owner: PhantomData,
        }
    }

    pub(super) fn is_owned_by(&self, owner: &Arc<Mutex<Option<LedgerState<P, D>>>>) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|candidate| Arc::ptr_eq(candidate, owner))
            || self
                .retained_output_owner
                .as_ref()
                .is_some_and(|candidate| candidate.as_ptr() == Arc::as_ptr(owner))
    }

    fn release(&mut self) {
        if !self.active {
            return;
        }
        let retained_owner;
        let owner = match self.owner.as_ref() {
            Some(owner) => owner,
            None => {
                retained_owner = self.retained_output_owner.as_ref().and_then(Weak::upgrade);
                let Some(owner) = retained_owner.as_ref() else {
                    return;
                };
                owner
            }
        };
        let mut state = lock(owner);
        release_storage_positioned_locked(
            &mut state,
            self.phase_position,
            self.dimension_position,
            self.bytes,
            self.retained_output,
        );
        self.active = false;
    }

    pub(super) fn detach_owner(&mut self, expected: &Arc<Mutex<Option<LedgerState<P, D>>>>) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        debug_assert!(Arc::ptr_eq(&owner, expected));
        drop(owner);
    }

    pub(super) fn release_locked(&mut self, state: &mut LedgerState<P, D>) {
        if !self.active {
            return;
        }
        release_positioned_locked(
            state,
            self.phase_position,
            self.dimension_position,
            self.bytes,
        );
        self.active = false;
    }

    fn release_bound_locked(&mut self, state: &mut StorageViewMut<'_, P, D>) {
        state.active_reservations -= 1;
        state.current_live_bytes -= self.bytes;
        state.dimensions[self.dimension_position]
            .state
            .current_live_bytes -= self.bytes;
        state.phase_states[self.phase_position].current_live_bytes -= self.bytes;
        self.active = false;
    }
}

fn release_storage_positioned_locked<P, D>(
    state: &mut LedgerState<P, D>,
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
    retained_output: bool,
) {
    if retained_output {
        state.retained_output_bytes -= bytes;
        state.retained_output_reservations -= 1;
        state.dimensions[dimension_position]
            .state
            .retained_output_bytes -= bytes;
        state.phase_states[phase_position].retained_output_bytes -= bytes;
    }
    release_positioned_locked(state, phase_position, dimension_position, bytes);
}

fn retain_storage_positioned_locked<P, D>(
    state: &mut LedgerState<P, D>,
    phase_position: usize,
    dimension_position: usize,
    bytes: u64,
    active: bool,
) -> Result<(), RetainedStorageAttributionError> {
    if !active
        || !matches!(
            state.publication,
            super::PublicationState::Open | super::PublicationState::Closing
        )
    {
        return Err(RetainedStorageAttributionError::OwnerMismatch);
    }
    let retained_bytes = state
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(RetainedStorageAttributionError::Overflow)?;
    let count = state
        .retained_output_reservations
        .checked_add(1)
        .ok_or(RetainedStorageAttributionError::Overflow)?;
    let dimension_bytes = state.dimensions[dimension_position]
        .state
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(RetainedStorageAttributionError::Overflow)?;
    let phase_bytes = state.phase_states[phase_position]
        .retained_output_bytes
        .checked_add(bytes)
        .ok_or(RetainedStorageAttributionError::Overflow)?;
    state.retained_output_bytes = retained_bytes;
    state.retained_output_reservations = count;
    state.dimensions[dimension_position]
        .state
        .retained_output_bytes = dimension_bytes;
    state.phase_states[phase_position].retained_output_bytes = phase_bytes;
    Ok(())
}

impl<O, P, D> Drop for ReservationCore<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    fn drop(&mut self) {
        self.release();
    }
}

impl<O, P, D> fmt::Debug for LiveReservation<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord + fmt::Debug,
    D: Copy + Ord + fmt::Debug,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveReservation")
            .field("phase", &self.core.phase)
            .field("dimension", &self.core.dimension)
            .field("bytes", &self.core.bytes)
            .field("active", &self.core.active)
            .finish_non_exhaustive()
    }
}

impl<O, P, D> LiveReservation<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    /// Returns the live bytes owned by this token.
    pub const fn bytes(&self) -> u64 {
        self.core.bytes
    }

    pub(crate) fn retain_fail_closed_in_place(&mut self) {
        self.core.active = false;
    }

    /// Transfers positioned attribution onto the original shared ledger without allocating.
    pub(crate) fn take_storage_owner(&mut self) -> RetainedStorageAttribution
    where
        P: Send + Sync + 'static,
        D: Send + Sync + 'static,
    {
        RetainedStorageAttribution::take(&mut self.core)
    }

    /// Classifies an allocation-bound output owner without refunding live bytes.
    ///
    /// The physical subsystem invokes this only while the actual payload and its physical lease
    /// remain coupled and the unique finalizer owns the complete output until terminal freeze.
    /// Ownership of live attribution moves into existing catalog rows. The weak edge to that same
    /// ledger allocation supports exact rollback before publication without another shared header.
    /// Joint publication retires attribution while the physical lease remains allocation-bound.
    pub(crate) fn retain_for_output(&mut self) -> Result<(), LedgerCause<D>> {
        if self.core.retained_output {
            return Ok(());
        }
        let owner = self.core.owner.as_ref().ok_or(LedgerCause::OwnerMismatch)?;
        let mut state = lock(owner);
        retain_storage_positioned_locked(
            &mut state,
            self.core.phase_position,
            self.core.dimension_position,
            self.core.bytes,
            self.core.active,
        )
        .map_err(|cause| match cause {
            RetainedStorageAttributionError::OwnerMismatch => LedgerCause::OwnerMismatch,
            RetainedStorageAttributionError::Overflow => {
                LedgerCause::LiveReservationsRemain { bytes: u64::MAX }
            }
        })?;
        self.core.retained_output = true;
        self.core.retained_output_owner = Some(Arc::downgrade(owner));
        drop(state);
        drop(self.core.owner.take());
        Ok(())
    }
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct StorageCoveringReservation<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) core: ReservationCore<O, P, D>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct OperationAttributionReservation<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(super) core: ReservationCore<O, P, D>,
    pub(super) destination: PhantomData<fn() -> Destination>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
impl<O, P, D, Destination> OperationAttributionReservation<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(crate) const fn bytes(&self) -> u64 {
        self.core.bytes
    }
}

/// Allocation-free qualification for one destination-specific attribution batch.
///
/// Construction performs every capacity and byte calculation. Consuming allocation may still fail
/// because the allocator or live ledger admission rejects the qualified request, but it does not
/// repeat plan arithmetic after the caller crosses its side-effect boundary.
#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct AttributionBatchPlan<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(super) phase: P,
    pub(super) capacity_dimension: D,
    pub(super) attribution_capacity: CapacityPlan,
    pub(super) commitment_capacity: CapacityPlan,
    pub(super) planned_bytes: u64,
    pub(super) attribution_limit: usize,
    pub(super) commitment_limit: usize,
    pub(super) destination: PhantomData<fn() -> (O, Destination)>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
impl<O, P, D, Destination> AttributionBatchPlan<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(crate) fn try_new(
        phase: P,
        capacity_dimension: D,
        attribution_limit: usize,
        commitment_limit: usize,
    ) -> Result<Self, AttributionBatchCreateError<D>> {
        let attribution_capacity = CapacityPlan::for_type::<
            OperationAttributionReservation<O, P, D, Destination>,
        >(0, 0, attribution_limit)
        .map_err(|_| AttributionBatchCreateError::CapacityOverflow)?;
        let commitment_capacity =
            CapacityPlan::for_type::<OutputCommitment<D, Destination>>(0, 0, commitment_limit)
                .map_err(|_| AttributionBatchCreateError::CapacityOverflow)?;
        let planned_bytes = attribution_capacity
            .envelope_delta_bytes()
            .ok()
            .and_then(|bytes| {
                commitment_capacity
                    .envelope_delta_bytes()
                    .ok()
                    .and_then(|commitment_bytes| bytes.checked_add(commitment_bytes))
            })
            .ok_or(AttributionBatchCreateError::CapacityOverflow)?;
        Ok(Self {
            phase,
            capacity_dimension,
            attribution_capacity,
            commitment_capacity,
            planned_bytes,
            attribution_limit,
            commitment_limit,
            destination: PhantomData,
        })
    }
}

pub(super) enum AttributionBatchOwner<P, D> {
    Empty(super::storage::LedgerIdentity),
    Shared(super::storage::SharedStorage<P, D>),
}

impl<P, D> From<super::storage::SharedStorage<P, D>> for AttributionBatchOwner<P, D> {
    fn from(owner: super::storage::SharedStorage<P, D>) -> Self {
        Self::Shared(owner)
    }
}

impl<P, D> AttributionBatchOwner<P, D> {
    fn shared(&self) -> Option<&super::storage::SharedStorage<P, D>> {
        match self {
            Self::Empty(_) => None,
            Self::Shared(owner) => Some(owner),
        }
    }
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct AttributionReservationBatch<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(super) attributions: Vec<OperationAttributionReservation<O, P, D, Destination>>,
    pub(super) commitments: Vec<OutputCommitment<D, Destination>>,
    pub(super) capacity_cover: Option<StorageCoveringReservation<O, P, D>>,
    pub(super) attribution_limit: usize,
    pub(super) commitment_limit: usize,
    pub(super) owner: AttributionBatchOwner<P, D>,
}

/// One destination-qualified attribution batch after its shared ledger handles are consumed.
///
/// Field order is deliberate: both reservation vectors must release their backing storage before
/// the capacity cover that accounts for those allocations is retired from the owned ledger.
pub(super) struct DetachedAttributionBatch<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    attributions: Vec<OperationAttributionReservation<O, P, D, Destination>>,
    commitments: Vec<OutputCommitment<D, Destination>>,
    capacity_cover: Option<StorageCoveringReservation<O, P, D>>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct FallbackBatchBaseline<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) canonical_assembly: AttributionReservationBatch<O, P, D, CanonicalOutput>,
    pub(super) evidence_assembly: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
    pub(super) fallback: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
    pub(super) evidence: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
pub(crate) struct FallbackBaselineRejection<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(super) baseline: FallbackBatchBaseline<O, P, D>,
    pub(super) cause: LedgerCause<D>,
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
impl<O, P, D> FallbackBaselineRejection<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(crate) fn into_parts(self) -> (FallbackBatchBaseline<O, P, D>, LedgerCause<D>) {
        (self.baseline, self.cause)
    }
}

#[allow(
    dead_code,
    clippy::type_complexity,
    reason = "the exact fallback batch product remains statically destination-qualified"
)]
impl<O, P, D> FallbackBatchBaseline<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    pub(crate) fn view(&mut self) -> FallbackBatchView<'_, O, P, D> {
        FallbackBatchView {
            canonical_assembly: &mut self.canonical_assembly,
            evidence_assembly: &mut self.evidence_assembly,
            fallback: &mut self.fallback,
            numerical_evidence: Some(&mut self.evidence),
        }
    }

    pub(crate) fn as_read(&self) -> FallbackBatchReadView<'_, O, P, D> {
        FallbackBatchReadView {
            canonical_assembly: &self.canonical_assembly,
            evidence_assembly: &self.evidence_assembly,
            fallback: &self.fallback,
            numerical_evidence: Some(&self.evidence),
        }
    }

    pub(crate) const fn new_unbound(
        canonical_assembly: AttributionReservationBatch<O, P, D, CanonicalOutput>,
        evidence_assembly: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
        fallback: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
        evidence: AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
    ) -> Self {
        Self {
            canonical_assembly,
            evidence_assembly,
            fallback,
            evidence,
        }
    }

    pub(crate) fn into_parts(
        self,
    ) -> (
        AttributionReservationBatch<O, P, D, CanonicalOutput>,
        AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
        AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
        AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
    ) {
        (
            self.canonical_assembly,
            self.evidence_assembly,
            self.fallback,
            self.evidence,
        )
    }

    pub(crate) fn replace_empty_canonical_assembly(
        &mut self,
        replacement: AttributionReservationBatch<O, P, D, CanonicalOutput>,
    ) -> Result<
        AttributionReservationBatch<O, P, D, CanonicalOutput>,
        AttributionReservationBatch<O, P, D, CanonicalOutput>,
    > {
        self.view().replace_empty_canonical_assembly(replacement)
    }

    pub(super) fn try_prepare_fallback_sources(&mut self) -> Result<(), ()> {
        self.view().try_prepare_fallback_sources()
    }
}

#[allow(
    dead_code,
    reason = "crate-private until the U4 canonical consumers switch atomically"
)]
impl<O, P, D, Destination> AttributionReservationBatch<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: PublicationDestination,
{
    pub(crate) fn has_attribution_slot(&self) -> bool {
        self.attributions.len() < self.attribution_limit
            && self.attributions.len() < self.attributions.capacity()
    }

    pub(super) fn has_commitment_slot(&self) -> bool {
        self.commitments.len() < self.commitment_limit
            && self.commitments.len() < self.commitments.capacity()
    }

    pub(crate) fn try_push_attribution(
        &mut self,
        token: OperationAttributionReservation<O, P, D, Destination>,
    ) -> Result<(), OperationAttributionReservation<O, P, D, Destination>> {
        let Some(cover) = self.capacity_cover.as_ref() else {
            return Err(token);
        };
        let Some(owner) = self.owner.shared() else {
            return Err(token);
        };
        if !self.has_attribution_slot()
            || !cover.core.is_owned_by(owner)
            || !token.core.is_owned_by(owner)
        {
            return Err(token);
        }
        self.attributions.push(token);
        Ok(())
    }

    /// Resolves the newest attribution after its retained storage rollback was observed.
    ///
    /// A verified storage release drops the matching token. Uncertain cleanup keeps the live
    /// attribution fail-closed. This narrow suffix operation exists only for construction
    /// transaction rollback; publication paths never detach attribution.
    pub(crate) fn finish_last_attribution_after_storage_rollback(
        &mut self,
        storage_released: bool,
    ) -> bool {
        let Some(attribution) = self.attributions.pop() else {
            return false;
        };
        if storage_released {
            drop(attribution);
        } else {
            std::mem::forget(attribution);
        }
        true
    }

    pub(super) fn push_positioned_commitment(
        &mut self,
        commitment: OutputCommitment<D, Destination>,
    ) {
        debug_assert!(self.has_commitment_slot());
        debug_assert_ne!(commitment.dimension_position, usize::MAX);
        self.commitments.push(commitment);
    }

    pub(crate) fn attribution_len(&self) -> usize {
        self.attributions.len()
    }

    pub(crate) fn commitment_len(&self) -> usize {
        self.commitments.len()
    }

    pub(crate) fn attributed_bytes(&self) -> Option<u64> {
        self.attributions
            .iter()
            .try_fold(0_u64, |total, attribution| {
                total.checked_add(attribution.bytes())
            })
    }

    pub(super) fn absorb_proven_retaining_source_storage(&mut self, other: &mut Self) {
        self.attributions.append(&mut other.attributions);
        self.commitments.append(&mut other.commitments);
    }

    pub(super) fn can_absorb_sources<const N: usize>(&self, sources: [Option<&Self>; N]) -> bool {
        let Some(attribution_len) = sources
            .into_iter()
            .flatten()
            .try_fold(self.attributions.len(), |length, source| {
                length.checked_add(source.attributions.len())
            })
        else {
            return false;
        };
        let Some(commitment_len) = sources
            .into_iter()
            .flatten()
            .try_fold(self.commitments.len(), |length, source| {
                length.checked_add(source.commitments.len())
            })
        else {
            return false;
        };
        if attribution_len > self.attribution_limit
            || attribution_len > self.attributions.capacity()
            || commitment_len > self.commitment_limit
            || commitment_len > self.commitments.capacity()
        {
            return false;
        }
        true
    }

    pub(super) fn combined_attribution_count<const N: usize>(
        &self,
        sources: [Option<&Self>; N],
    ) -> Option<u64> {
        sources.into_iter().flatten().try_fold(
            u64::try_from(self.attributions.len()).ok()?,
            |count, source| count.checked_add(u64::try_from(source.attributions.len()).ok()?),
        )
    }

    pub(super) fn combined_attribution_bytes<const N: usize>(
        &self,
        sources: [Option<&Self>; N],
    ) -> Option<u64> {
        sources
            .into_iter()
            .flatten()
            .try_fold(self.attribution_bytes()?, |bytes, source| {
                bytes.checked_add(source.attribution_bytes()?)
            })
    }

    pub(crate) fn account_capacity_bytes(&self) -> u64 {
        self.capacity_cover
            .as_ref()
            .map_or(0, |cover| cover.core.bytes)
    }

    pub(super) fn validate_selected_owner(&self, ledger: &super::Ledger<O, P, D>) -> bool {
        self.validate_owner_view(&ledger.as_read())
    }

    pub(super) fn validate_owner_view(&self, ledger: &super::LedgerReadView<'_, O, P, D>) -> bool {
        match &self.owner {
            AttributionBatchOwner::Empty(identity) => {
                *identity == ledger.identity
                    && self.attributions.capacity() == 0
                    && self.commitments.capacity() == 0
                    && self.capacity_cover.is_none()
                    && self.attribution_limit == 0
                    && self.commitment_limit == 0
            }
            AttributionBatchOwner::Shared(owner) => {
                ledger.storage.owns(owner)
                    && self
                        .attributions
                        .iter()
                        .all(|token| token.core.active && token.core.is_owned_by(owner))
                    && self
                        .capacity_cover
                        .as_ref()
                        .is_none_or(|cover| cover.core.active && cover.core.is_owned_by(owner))
            }
        }
    }

    pub(super) fn is_empty_storage_shell(&self) -> bool {
        self.attributions.is_empty() && self.commitments.is_empty()
    }

    fn attribution_bytes(&self) -> Option<u64> {
        self.attributions
            .iter()
            .try_fold(0_u64, |total, token| total.checked_add(token.core.bytes))
    }

    pub(crate) fn active_count(&self) -> Option<u64> {
        u64::try_from(self.attributions.len())
            .ok()?
            .checked_add(u64::from(self.capacity_cover.is_some()))
    }

    pub(crate) fn live_bytes(&self) -> Option<u64> {
        self.attribution_bytes()?
            .checked_add(self.account_capacity_bytes())
    }

    pub(super) fn positioned_dimension_bytes(&self, position: usize) -> Option<u64> {
        let attribution = self
            .attributions
            .iter()
            .filter(|token| token.core.dimension_position == position)
            .try_fold(0_u64, |total, token| total.checked_add(token.core.bytes))?;
        let capacity = self
            .capacity_cover
            .as_ref()
            .filter(|cover| cover.core.dimension_position == position)
            .map_or(0, |cover| cover.core.bytes);
        attribution.checked_add(capacity)
    }

    pub(super) fn positioned_phase_bytes(&self, position: usize) -> Option<u64> {
        let attribution = self
            .attributions
            .iter()
            .filter(|token| token.core.phase_position == position)
            .try_fold(0_u64, |total, token| total.checked_add(token.core.bytes))?;
        let capacity = self
            .capacity_cover
            .as_ref()
            .filter(|cover| cover.core.phase_position == position)
            .map_or(0, |cover| cover.core.bytes);
        attribution.checked_add(capacity)
    }

    pub(super) fn positioned_commitment_amount(&self, position: usize) -> Option<u64> {
        self.commitments
            .iter()
            .filter(|commitment| commitment.dimension_position == position)
            .try_fold(0_u64, |total, commitment| {
                total.checked_add(commitment.amount)
            })
    }

    pub(super) fn qualified_commitment_amount(&self, position: usize) -> u64 {
        self.commitments
            .iter()
            .filter(|commitment| commitment.dimension_position == position)
            .fold(0_u64, |total, commitment| total + commitment.amount)
    }

    pub(super) fn bound_positions_are_in_bounds(
        &self,
        dimension_count: usize,
        phase_count: usize,
    ) -> bool {
        self.attributions.iter().all(|token| {
            token.core.dimension_position < dimension_count
                && token.core.phase_position < phase_count
        }) && self.capacity_cover.as_ref().is_none_or(|cover| {
            cover.core.dimension_position < dimension_count
                && cover.core.phase_position < phase_count
        }) && self
            .commitments
            .iter()
            .all(|commitment| commitment.dimension_position < dimension_count)
    }

    pub(super) fn discard_positions_are_in_bounds(
        &self,
        dimension_count: usize,
        phase_count: usize,
    ) -> bool {
        self.attributions.iter().all(|token| {
            token.core.dimension_position < dimension_count
                && token.core.phase_position < phase_count
        }) && self.capacity_cover.as_ref().is_none_or(|cover| {
            cover.core.dimension_position < dimension_count
                && cover.core.phase_position < phase_count
        })
    }

    pub(super) fn release_bound_attributions(&mut self, state: &mut StorageViewMut<'_, P, D>) {
        for token in &mut self.attributions {
            token.core.release_bound_locked(state);
        }
    }

    /// Called outside accounting guards after payload attributions have been released.
    pub(super) fn destroy_storage_then_release_bound_cover(&mut self) {
        drop(std::mem::take(&mut self.attributions));
        drop(std::mem::take(&mut self.commitments));
        if let Some(mut capacity_cover) = self.capacity_cover.take() {
            {
                let mut state = lock(
                    self.owner
                        .shared()
                        .expect("a capacity cover retains its actual shared owner"),
                );
                capacity_cover
                    .core
                    .release_bound_locked(&mut state.view_mut());
            }
            drop(capacity_cover);
        }
    }

    pub(super) fn detach_in_place(
        &mut self,
        expected: Option<&SharedStorage<P, D>>,
        identity: LedgerIdentity,
    ) -> DetachedAttributionBatch<O, P, D, Destination> {
        debug_assert!(match &self.owner {
            AttributionBatchOwner::Empty(_) => {
                self.attributions.capacity() == 0
                    && self.commitments.capacity() == 0
                    && self.capacity_cover.is_none()
            }
            AttributionBatchOwner::Shared(owner) => {
                expected.is_some_and(|expected| Arc::ptr_eq(owner, expected))
            }
        });
        for attribution in &mut self.attributions {
            attribution.core.detach_owner(
                expected.expect("a qualified attribution retains its actual shared owner"),
            );
        }
        if let Some(capacity_cover) = self.capacity_cover.as_mut() {
            capacity_cover.core.detach_owner(
                expected.expect("a qualified capacity cover retains its actual shared owner"),
            );
        }
        let attributions = std::mem::take(&mut self.attributions);
        let commitments = std::mem::take(&mut self.commitments);
        let capacity_cover = self.capacity_cover.take();
        self.retire_empty_owner(identity);
        DetachedAttributionBatch {
            attributions,
            commitments,
            capacity_cover,
        }
    }

    /// Called outside accounting guards after the actual batch storage has been destroyed or moved.
    pub(super) fn retire_empty_owner(&mut self, identity: LedgerIdentity) {
        debug_assert!(self.attributions.is_empty());
        debug_assert_eq!(self.attributions.capacity(), 0);
        debug_assert!(self.commitments.is_empty());
        debug_assert_eq!(self.commitments.capacity(), 0);
        debug_assert!(self.capacity_cover.is_none());
        let owner = std::mem::replace(&mut self.owner, AttributionBatchOwner::Empty(identity));
        self.attribution_limit = 0;
        self.commitment_limit = 0;
        drop(owner);
    }
}

impl<O, P, D, Destination> DetachedAttributionBatch<O, P, D, Destination>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
    Destination: DestinationState,
{
    pub(super) fn apply_commitments(&self, dimensions: &mut [DimensionEntry<D>]) {
        for commitment in &self.commitments {
            let entry = &mut dimensions[commitment.dimension_position];
            match Destination::KIND {
                DestinationKind::CanonicalOutput => {
                    entry.state.committed += commitment.amount;
                    entry.state.committed_canonical_output += commitment.amount;
                }
                DestinationKind::OutcomeEvidence => {
                    entry.state.published_outcome_evidence += commitment.amount;
                }
            }
        }
    }

    pub(super) fn release_attributions(&mut self, state: &mut StorageViewMut<'_, P, D>) {
        for attribution in &mut self.attributions {
            attribution.core.release_bound_locked(state);
        }
    }

    pub(super) fn destroy_storage_then_release_cover(
        &mut self,
        state: &mut StorageViewMut<'_, P, D>,
    ) {
        drop(std::mem::take(&mut self.attributions));
        drop(std::mem::take(&mut self.commitments));
        if let Some(mut capacity_cover) = self.capacity_cover.take() {
            #[cfg(test)]
            super::test_record_detached_cover_release(
                self.attributions.capacity() == 0 && self.commitments.capacity() == 0,
            );
            capacity_cover.core.release_bound_locked(state);
            drop(capacity_cover);
        }
    }

    #[cfg(test)]
    pub(super) fn active_count(&self) -> u64 {
        self.attributions.len() as u64 + u64::from(self.capacity_cover.is_some())
    }

    #[cfg(test)]
    pub(super) fn live_bytes(&self) -> u64 {
        self.attributions
            .iter()
            .map(|attribution| attribution.core.bytes)
            .sum::<u64>()
            + self
                .capacity_cover
                .as_ref()
                .map_or(0, |cover| cover.core.bytes)
    }
}
