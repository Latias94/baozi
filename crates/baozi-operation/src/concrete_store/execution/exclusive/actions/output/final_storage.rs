//! Incremental storage admission for one contained pending output.

use super::*;
use crate::ledger::RetainedStorageAttribution;
use crate::retained::RetainedStorage;
use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;
use triomphe::{Arc, UniqueArc};

/// One fallibly allocated field with exclusive mutation and no sharing operation.
pub struct UniqueOutputStorage<T> {
    value: UniqueArc<T>,
}

impl<T> UniqueOutputStorage<T> {
    fn try_new(value: T) -> Result<Self, ()> {
        #[cfg(test)]
        if crate::retained::take_injected_final_owner_allocation_failure() {
            return Err(());
        }
        UniqueArc::try_new(value)
            .map(|value| Self { value })
            .map_err(|_| ())
    }
}

impl<T> AsRef<T> for UniqueOutputStorage<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

impl<T> AsMut<T> for UniqueOutputStorage<T> {
    fn as_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

/// An ordinary immutable physical field. Its pending root owns construction accounting.
pub struct SharedOutputStorage<T> {
    value: Arc<T>,
}

impl<T> SharedOutputStorage<T> {
    fn header_bytes() -> Option<u64> {
        let (layout, _) = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<T>())
            .ok()?;
        u64::try_from(layout.pad_to_align().size()).ok()
    }

    fn try_new(value: T) -> Result<Self, ()> {
        #[cfg(test)]
        if crate::retained::take_injected_final_owner_allocation_failure() {
            return Err(());
        }
        UniqueArc::try_new(value)
            .map(|value| Self {
                value: value.shareable(),
            })
            .map_err(|_| ())
    }

    pub fn share(&self) -> Self {
        Self {
            value: Arc::clone(&self.value),
        }
    }
}

impl<T> AsRef<T> for SharedOutputStorage<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

/// Complete private output followed by its one rollback attribution in destruction order.
/// The concrete host keeps it intact until its original consuming completion accepts it.
pub struct StoreBuiltOutput<T> {
    value: T,
    _attribution: Option<RetainedStorageAttribution>,
}

impl<T> AsRef<T> for StoreBuiltOutput<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

impl<T> AsMut<T> for StoreBuiltOutput<T> {
    fn as_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> StoreBuiltOutput<T> {
    pub(crate) const fn new(value: T, attribution: Option<RetainedStorageAttribution>) -> Self {
        Self {
            value,
            _attribution: attribution,
        }
    }

    /// Unwraps accepted output after its owning host has consumed the original operation.
    pub fn into_inner(self) -> T {
        let Self {
            value,
            _attribution,
        } = self;
        drop(_attribution);
        value
    }
}

/// Original execution and one incrementally admitted private output reservation.
/// Every final-field failure aborts this whole root; partial values stay inside its callback.
pub struct StoreOutputStorage<
    'borrow,
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> {
    execution: &'borrow mut StoreOutputExecution<'op, O, PP, U, D>,
    reservation: Option<RetainedStoreReservation<O, D>>,
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreOutputExecution<'op, O, PP, U, D>
{
    pub fn with_output_storage<T, E: From<StoreRuntimeError<D>>>(
        &mut self,
        build: impl FnOnce(&mut StoreOutputStorage<'_, 'op, O, PP, U, D>) -> Result<T, E>,
    ) -> Result<StoreBuiltOutput<T>, E> {
        let mut storage = StoreOutputStorage {
            execution: self,
            reservation: None,
        };
        // All partial canonical values belong to this callback. Its complete cleanup precedes
        // the one reservation, including normal rejection and caught action unwind.
        let built = catch_unwind(AssertUnwindSafe(|| build(&mut storage)));
        let value = match built {
            Ok(Ok(value)) => value,
            Ok(Err(cause)) => return Err(cause),
            Err(payload) => {
                let cause = storage.execution.reject(StoreRuntimeError::BuilderPanicked);
                drop(storage);
                crate::control::discard_untrusted_panic_payload(payload);
                return Err(StoreRuntimeError::from(cause).into());
            }
        };
        if let Some(cause) = storage.execution.sticky.clone() {
            drop(value);
            return Err(cause.into());
        }
        let attribution = match storage.reservation.take() {
            None => None,
            Some(mut reservation) => {
                if let Err(cause) = reservation.raw.retain_for_output() {
                    drop(value);
                    drop(reservation);
                    return Err(StoreRuntimeError::Ledger(cause).into());
                }
                Some(reservation.raw.take_storage_owner())
            }
        };
        Ok(StoreBuiltOutput::new(value, attribution))
    }
}

impl<
    'op,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> StoreOutputStorage<'_, 'op, O, PP, U, D>
{
    pub fn execution(&mut self) -> &mut StoreOutputExecution<'op, O, PP, U, D> {
        self.execution
    }

    /// Moves actual scratch backing into the already-admitted pending output root.
    /// Accepts original ordinary or retained scratch attribution, or an unallocated empty Vec.
    /// The caller installs the returned Vec inside this root's construction callback.
    pub fn adopt_scratch_vec<T>(
        &mut self,
        source: RetainedStorage<Vec<T>>,
    ) -> Result<Vec<T>, StoreRuntimeError<D>> {
        if let Some(cause) = &self.execution.sticky {
            return Err(cause.clone());
        }
        let mut source = source.into_parts();
        let merged = (|| {
            if self.execution.actions.action_pending.is_some() {
                return Err(StoreRuntimeError::ObservedWorkOutstanding);
            }
            let root = self
                .reservation
                .as_mut()
                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
            if root.raw.dimension_position() != self.execution.policy.retained_dimension {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            let bytes = crate::ledger::capacity_bytes(&source.0)
                .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
            let Some(attribution) = source.1.as_mut() else {
                if bytes != 0 || !source.0.is_empty() {
                    return Err(StoreRuntimeError::ConstructionInvariantUnverified);
                }
                return self
                    .execution
                    .actions
                    .context
                    .parts
                    .ordinary
                    .running()
                    .map_err(map_execution_error);
            };
            if !attribution.is_at(self.execution.policy.scratch_dimension) {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            if attribution.bytes() != bytes {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified);
            }
            let ordinary = &self.execution.actions.context.parts.ordinary;
            ordinary.running().map_err(map_execution_error)?;
            ordinary
                .storage
                .merge_retained_into(attribution, &mut root.raw)
                .map_err(StoreRuntimeError::Ledger)
        })();
        if let Err(cause) = merged {
            return Err(self.execution.reject(cause).into());
        }
        // All fallible checks precede this move; paired cleanup always drops backing first.
        let (values, attribution) = source;
        drop(attribution);
        Ok(values)
    }

    fn bytes(&self) -> u64 {
        self.reservation
            .as_ref()
            .map_or(0, |reservation| reservation.raw.bytes())
    }

    fn resize(&mut self, bytes: u64) -> Result<(), StoreRuntimeError<D>> {
        match self.reservation.as_mut() {
            Some(reservation) => self.execution.actions.resize(reservation, bytes),
            None if bytes == 0 => Ok(()),
            None => {
                let ordinary = &mut self.execution.actions.context.parts.ordinary;
                let raw = runtime_ledger(
                    ordinary.failure,
                    ordinary
                        .storage
                        .reserve(self.execution.policy.retained_dimension, bytes),
                )?;
                self.reservation = Some(RetainedStoreReservation::live(raw));
                Ok(())
            }
        }
    }

    pub fn build_inline<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.build_inline_prepared(
            capacities,
            semantic_bytes,
            |_| Ok(()),
            |(), control| build(control),
        )
    }

    pub fn build_inline_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreOutputStorageBuildError<R, D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.build_common(capacities, semantic_bytes, Ok(0), prepare, build)
    }

    pub fn build_shared<T: Send + Sync + 'static, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        self.build_shared_prepared(
            capacities,
            semantic_bytes,
            |_| Ok(()),
            |(), control| build(control),
        )
    }

    pub fn build_shared_prepared<Prepared, T: Send + Sync + 'static, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreOutputStorageBuildError<R, D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        let header_bytes =
            SharedOutputStorage::<T>::header_bytes().ok_or(StoreRuntimeError::AccountingOverflow);
        let value = self.build_common(capacities, semantic_bytes, header_bytes, prepare, build)?;
        SharedOutputStorage::try_new(value).map_err(|()| StoreRuntimeError::AllocationFailed.into())
    }

    pub fn build_unique<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<UniqueOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        self.build_unique_prepared(
            capacities,
            semantic_bytes,
            |_| Ok(()),
            |(), execution| build(execution),
        )
    }

    pub fn build_unique_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreOutputStorageBuildError<R, D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<UniqueOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        let header_bytes =
            SharedOutputStorage::<T>::header_bytes().ok_or(StoreRuntimeError::AccountingOverflow);
        let value = self.build_common(capacities, semantic_bytes, header_bytes, prepare, build)?;
        UniqueOutputStorage::try_new(value).map_err(|()| StoreRuntimeError::AllocationFailed.into())
    }

    fn build_common<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        semantic_bytes: u64,
        header_bytes: Result<u64, StoreRuntimeError<D>>,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreOutputStorageBuildError<R, D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputExecution<'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.execution
            .checkpoint()
            .map_err(StoreRuntimeError::from)?;
        let header_bytes = header_bytes?;
        let mut envelope = header_bytes;
        for capacity in capacities {
            if capacity.original_len() != 0 || capacity.original_capacity() != 0 {
                return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
            }
            envelope = envelope
                .checked_add(
                    capacity
                        .envelope_delta_bytes()
                        .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?,
                )
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
        }
        self.execution.charge_semantic_bytes(semantic_bytes)?;
        let total = self
            .bytes()
            .checked_add(envelope)
            .ok_or(StoreRuntimeError::AccountingOverflow)?;
        self.resize(total)?;
        let prepared = match prepare(self) {
            Ok(value) => value,
            Err(StoreOutputStorageBuildError::Runtime(cause)) => {
                return Err(self.execution.reject(cause).into());
            }
            Err(cause) => return Err(cause),
        };
        if let Some(cause) = &self.execution.sticky {
            return Err(StoreOutputStorageBuildError::Runtime(cause.clone()));
        }
        if self.execution.actions.action_pending.is_some() {
            return Err(StoreRuntimeError::ObservedWorkOutstanding.into());
        }
        let running = self
            .execution
            .actions
            .context
            .parts
            .ordinary
            .running()
            .map_err(map_execution_error);
        self.execution.preserve(running)?;
        let result = build(prepared, self.execution);
        let (value, backing) = match result {
            Ok(value) => value,
            Err(StoreOutputStorageBuildError::Runtime(cause)) => {
                return Err(self.execution.reject(cause).into());
            }
            Err(cause) => return Err(cause),
        };
        let actual = header_bytes
            .checked_add(backing)
            .ok_or(StoreRuntimeError::AccountingOverflow);
        let actual = match actual {
            Ok(actual) if actual <= envelope => actual,
            Ok(_) => {
                let cause = self
                    .execution
                    .reject(StoreRuntimeError::ConstructionInvariantUnverified);
                drop(value);
                return Err(cause.into());
            }
            Err(cause) => {
                let cause = self.execution.reject(cause);
                drop(value);
                return Err(cause.into());
            }
        };
        let total = self
            .bytes()
            .checked_sub(envelope)
            .and_then(|bytes| bytes.checked_add(actual))
            .ok_or(StoreRuntimeError::AccountingOverflow)?;
        if let Err(cause) = self.resize(total) {
            drop(value);
            return Err(cause.into());
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests;
