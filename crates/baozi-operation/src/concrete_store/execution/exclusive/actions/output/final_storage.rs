//! Incremental storage admission for one contained pending output.

use super::*;
use crate::ledger::RetainedStorageAttribution;
use std::alloc::Layout;
use std::sync::atomic::AtomicUsize;
use triomphe::{Arc, UniqueArc};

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

    pub fn share_storage<T: Send + Sync + 'static>(
        &mut self,
        source: &SharedOutputStorage<T>,
    ) -> Result<SharedOutputStorage<T>, StoreRuntimeError<D>> {
        self.execution
            .checkpoint()
            .map_err(StoreRuntimeError::from)?;
        Ok(source.share())
    }

    pub fn build_inline<T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.build_inline_prepared(
            capacities,
            work,
            semantic_bytes,
            |_| Ok(()),
            |(), control| build(control),
        )
    }

    pub fn build_inline_prepared<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.build_common(capacities, work, semantic_bytes, Ok(0), prepare, build)
    }

    pub fn build_shared<T: Send + Sync + 'static, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        build: impl FnOnce(
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        self.build_shared_prepared(
            capacities,
            work,
            semantic_bytes,
            |_| Ok(()),
            |(), control| build(control),
        )
    }

    pub fn build_shared_prepared<Prepared, T: Send + Sync + 'static, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<SharedOutputStorage<T>, StoreOutputStorageBuildError<R, D>> {
        let header_bytes =
            SharedOutputStorage::<T>::header_bytes().ok_or(StoreRuntimeError::AccountingOverflow);
        let value = self.build_common(
            capacities,
            work,
            semantic_bytes,
            header_bytes,
            prepare,
            build,
        )?;
        SharedOutputStorage::try_new(value).map_err(|()| StoreRuntimeError::AllocationFailed.into())
    }

    fn build_common<Prepared, T, R: Copy, const N: usize>(
        &mut self,
        capacities: [CapacityPlan; N],
        work: u64,
        semantic_bytes: u64,
        header_bytes: Result<u64, StoreRuntimeError<D>>,
        prepare: impl FnOnce(&mut Self) -> Result<Prepared, StoreRuntimeError<D>>,
        build: impl FnOnce(
            Prepared,
            &mut StoreOutputStorageBuildControl<'_, 'op, O, PP, U, D>,
        ) -> Result<(T, u64), StoreOutputStorageBuildError<R, D>>,
    ) -> Result<T, StoreOutputStorageBuildError<R, D>> {
        self.execution
            .checkpoint()
            .map_err(StoreRuntimeError::from)?;
        if semantic_bytes > work {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified.into());
        }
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
        let prepared =
            prepare(self).map_err(|cause| StoreRuntimeError::from(self.execution.reject(cause)))?;
        let result = self
            .execution
            .build_admitted_storage(work, semantic_bytes, prepared, build);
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
