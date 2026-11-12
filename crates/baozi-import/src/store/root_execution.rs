//! Root-only IO/cache/graph work over a short loan of the actual numeric invocation.
use super::*;
use baozi_operation::__retained_store_integration::authority::StoreInvocation;
#[cfg(test)]
use baozi_operation::__retained_store_integration::authority::StoreStorageObservation;

type Numeric<'op> = StoreInvocation<
    'op,
    ImportOperationOwner,
    ImportProgressPhase,
    ImportProgressUnit,
    ImportDimension,
>;

pub(crate) struct ImportRootExecution<'loan, 'op> {
    pub(crate) raw: &'loan mut Numeric<'op>,
}

impl<'loan, 'op> ImportRootExecution<'loan, 'op> {
    pub(crate) fn new(raw: &'loan mut Numeric<'op>) -> Self {
        Self { raw }
    }

    pub(crate) fn reborrow(&mut self) -> ImportRootExecution<'_, 'op> {
        ImportRootExecution::new(self.raw)
    }

    pub(crate) fn poll(&mut self) -> Result<(), ImportStoreHostError> {
        self.raw.checkpoint().map_err(ImportStoreHostError::from)
    }

    pub(crate) fn report_progress(
        &mut self,
        phase: ImportProgressPhase,
        unit: ImportProgressUnit,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .report_progress(phase, unit, completed, total)
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn charge_attempted_group<const N: usize>(
        &mut self,
        dimensions: [ImportDimension; N],
        amounts: [u64; N],
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .charge_attempted(dimensions.map(|dimension| dimension as usize), amounts)
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn complete_observed_group<const N: usize>(
        &mut self,
        dimensions: [ImportDimension; N],
        amounts: [u64; N],
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .complete_observed(dimensions.map(|dimension| dimension as usize), amounts)
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn complete_direct_group<const N: usize>(
        &mut self,
        dimensions: [ImportDimension; N],
        amounts: [u64; N],
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .complete_direct(dimensions.map(|dimension| dimension as usize), amounts)
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn charge_attempted(
        &mut self,
        dimension: ImportDimension,
        amount: u64,
    ) -> Result<(), ImportStoreHostError> {
        self.charge_attempted_group([dimension], [amount])
    }

    pub(crate) fn charge_consumed(
        &mut self,
        dimension: ImportDimension,
        amount: u64,
    ) -> Result<(), ImportStoreHostError> {
        self.complete_observed_group([dimension], [amount])
    }

    pub(crate) fn charge_consumed_batch<const N: usize>(
        &mut self,
        charges: &[(ImportDimension, u64); N],
    ) -> Result<(), ImportStoreHostError> {
        self.complete_direct_group(
            charges.map(|(dimension, _)| dimension),
            charges.map(|(_, amount)| amount),
        )
    }

    /// A returned outer error leaves the attempted chunk unconsumed; the original error escapes.
    pub(crate) fn run_fallible_action<T, E, const N: usize>(
        &mut self,
        dimensions: [ImportDimension; N],
        amounts: [u64; N],
        action: impl FnOnce() -> Result<T, E>,
    ) -> Result<Result<T, E>, ImportStoreHostError> {
        self.poll()?;
        self.raw
            .run_observed_fallible_action(
                dimensions.map(|dimension| dimension as usize),
                amounts,
                action,
            )
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn dimension_state(
        &self,
        dimension: ImportDimension,
    ) -> Result<RetainedStoreDimensionState, ImportStoreHostError> {
        self.raw
            .dimension_state(dimension as usize)
            .map_err(ImportStoreHostError::from)
    }

    #[cfg(test)]
    pub(crate) fn observation_live_bytes(
        &self,
        observation: &StoreStorageObservation<'op, ImportDimension>,
    ) -> u64 {
        observation.live_bytes(self.raw)
    }

    #[cfg(test)]
    pub(crate) fn storage_observation(
        &self,
        dimension: ImportDimension,
    ) -> StoreStorageObservation<'op, ImportDimension> {
        self.raw
            .storage_observation(dimension as usize)
            .expect("the test observes an admitted storage dimension")
    }

    pub(crate) fn tighten_dimension_policy(
        &mut self,
        dimension: ImportDimension,
        policy: DimensionPolicy,
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .tighten_dimension_policy(dimension as usize, policy)
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn reserve(
        &mut self,
        dimension: ImportDimension,
        bytes: u64,
    ) -> Result<ImportStoreReservation, ImportStoreHostError> {
        self.raw
            .ordinary_storage()
            .reserve(dimension as usize, bytes)
            .map(|raw| ImportStoreReservation {
                raw: Some(raw),
                bytes,
            })
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn reserve_retained(
        &mut self,
        dimension: ImportDimension,
        bytes: u64,
        allocations: u64,
    ) -> Result<ImportStoreReservation, ImportStoreHostError> {
        self.raw
            .services()
            .reserve_retained(dimension as usize, bytes, allocations)
            .map(|raw| ImportStoreReservation {
                raw: Some(raw),
                bytes,
            })
            .map_err(ImportStoreHostError::from)
    }

    pub(crate) fn resize(
        &mut self,
        reservation: &mut ImportStoreReservation,
        bytes: u64,
    ) -> Result<(), ImportStoreHostError> {
        self.raw
            .services()
            .resize(
                reservation
                    .raw
                    .as_mut()
                    .expect("a live import reservation owns its backing"),
                bytes,
            )
            .map_err(ImportStoreHostError::from)?;
        reservation.bytes = bytes;
        Ok(())
    }
}
