use super::storage::{SharedStorage, WeakStorage};
use super::{LedgerCause, LedgerState, lock, release_positioned_locked};
use crate::OperationOwner;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, Weak};

mod storage_owner;
pub(crate) use storage_owner::RetainedStorageAttribution;
pub use storage_owner::RetainedStorageAttributionError;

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
    /// remain coupled and the unique finalizer owns the complete output until direct completion.
    /// Ownership of live attribution moves into existing catalog rows. The weak edge to that same
    /// ledger allocation supports exact rollback before publication without another shared header.
    /// Direct completion retires attribution while the physical lease remains allocation-bound.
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
