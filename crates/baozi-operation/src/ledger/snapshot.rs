#[cfg(test)]
use super::lock;
use super::storage::{DynamicStorage, StorageView};
use super::work::{WorkEntry, WorkHeader, WorkState};
use super::{
    AttributionReservationBatch, CanonicalOutput, DimensionState, LedgerCause, LedgerEvidenceError,
    LedgerEvidencePurpose, LedgerState, OutcomeEvidenceDestination, PhaseEntry, PhaseState,
    release_evidence,
};
use crate::{CapacityPlan, CapacityPlanError, OperationOwner};

/// Immutable evidence for one accounting dimension.
pub(crate) struct DimensionSnapshotScalars {
    pub(crate) attempted: u64,
    pub(crate) consumed: u64,
    pub(crate) current_live_bytes: u64,
    pub(crate) peak_live_bytes: u64,
    pub(crate) pending_publication: u64,
    pub(crate) committed: u64,
    pub(crate) committed_canonical_output: u64,
    pub(crate) published_outcome_evidence: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DimensionSnapshot {
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    pending_publication: u64,
    committed: u64,
    committed_canonical_output: u64,
    published_outcome_evidence: u64,
}

impl DimensionSnapshot {
    pub(crate) const fn from_terminal_evidence(values: DimensionSnapshotScalars) -> Self {
        Self {
            attempted: values.attempted,
            consumed: values.consumed,
            current_live_bytes: values.current_live_bytes,
            peak_live_bytes: values.peak_live_bytes,
            pending_publication: values.pending_publication,
            committed: values.committed,
            committed_canonical_output: values.committed_canonical_output,
            published_outcome_evidence: values.published_outcome_evidence,
        }
    }

    /// Returns cumulative attempted work.
    pub const fn attempted(&self) -> u64 {
        self.attempted
    }

    /// Returns cumulative consumed work.
    pub const fn consumed(&self) -> u64 {
        self.consumed
    }

    /// Returns currently retained live bytes.
    pub const fn current_live_bytes(&self) -> u64 {
        self.current_live_bytes
    }

    /// Returns the dimension's live-byte high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    /// Returns output admitted by pending transactions but not yet published.
    pub const fn pending_publication(&self) -> u64 {
        self.pending_publication
    }

    /// Returns durable published output amounts in this dimension's own unit.
    pub const fn committed(&self) -> u64 {
        self.committed
    }

    /// Returns output committed through the destination-typed canonical path.
    pub const fn committed_canonical_output(&self) -> u64 {
        self.committed_canonical_output
    }

    /// Returns evidence published through the destination-typed failure/report path.
    pub const fn published_outcome_evidence(&self) -> u64 {
        self.published_outcome_evidence
    }
}

/// Immutable live-byte evidence for one owner-defined ledger phase.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhaseSnapshot {
    current_live_bytes: u64,
    peak_live_bytes: u64,
}

impl PhaseSnapshot {
    pub(crate) const fn from_terminal_evidence(
        current_live_bytes: u64,
        peak_live_bytes: u64,
    ) -> Self {
        Self {
            current_live_bytes,
            peak_live_bytes,
        }
    }

    /// Returns currently retained live bytes in this phase.
    pub const fn current_live_bytes(&self) -> u64 {
        self.current_live_bytes
    }

    /// Returns this phase's live-byte high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }
}

/// Immutable owner-neutral operation ledger evidence.
///
/// Dimension and phase entries are stored in stable key order. Administrative observations count
/// actual vector capacities and the known shared payload at capture, including live progress and
/// terminal staging. Opaque Arc, runtime and allocator overhead is excluded.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerSnapshot<P, D> {
    dimensions: Vec<(D, DimensionSnapshot)>,
    phases: Vec<(P, PhaseSnapshot)>,
    last_completed_phase: Option<P>,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    active_reservations: u64,
    current_administrative_bytes: u64,
    peak_administrative_bytes: u64,
    covered_administrative_bytes: Option<u64>,
}

impl<P: Copy + Ord, D: Copy + Ord> LedgerSnapshot<P, D> {
    pub(crate) fn qualify_administrative_coverage(&mut self, bytes: Option<u64>) {
        self.covered_administrative_bytes =
            bytes.filter(|bytes| *bytes == self.current_administrative_bytes);
    }

    #[cfg(test)]
    pub(crate) fn has_exact_administrative_coverage(&self) -> bool {
        self.covered_administrative_bytes == Some(self.current_administrative_bytes)
    }

    /// Returns the latest phase explicitly completed by the operation owner.
    pub const fn last_completed_phase(&self) -> Option<P> {
        self.last_completed_phase
    }

    /// Returns evidence for one owner-defined dimension.
    pub fn dimension(&self, dimension: D) -> Option<&DimensionSnapshot> {
        self.dimensions
            .binary_search_by_key(&dimension, |(key, _)| *key)
            .ok()
            .map(|position| &self.dimensions[position].1)
    }

    /// Returns live-byte evidence for one owner-defined ledger phase.
    pub fn phase(&self, phase: P) -> Option<&PhaseSnapshot> {
        self.phases
            .binary_search_by_key(&phase, |(key, _)| *key)
            .ok()
            .map(|position| &self.phases[position].1)
    }

    /// Returns current operation-owned live bytes.
    pub const fn current_live_bytes(&self) -> u64 {
        self.current_live_bytes
    }

    /// Returns the operation-wide live-byte high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    /// Returns active linear reservation capabilities at the capture boundary.
    pub const fn active_reservations(&self) -> u64 {
        self.active_reservations
    }

    /// Returns known administrative payload and capacity bytes at the capture boundary.
    pub const fn current_administrative_bytes(&self) -> u64 {
        self.current_administrative_bytes
    }

    /// Returns the known administrative payload and capacity high-water mark.
    pub const fn peak_administrative_bytes(&self) -> u64 {
        self.peak_administrative_bytes
    }

    /// Iterates dimension evidence in stable key order.
    pub fn dimensions(&self) -> impl ExactSizeIterator<Item = (D, &DimensionSnapshot)> {
        self.dimensions
            .iter()
            .map(|(dimension, snapshot)| (*dimension, snapshot))
    }

    /// Iterates phase evidence in stable key order.
    pub fn phases(&self) -> impl ExactSizeIterator<Item = (P, &PhaseSnapshot)> {
        self.phases
            .iter()
            .map(|(phase, snapshot)| (*phase, snapshot))
    }
}

#[cfg(test)]
impl<P, D> LedgerSnapshot<P, D> {
    /// Returns actual owned vector backing bytes and allocation count, excluding inline fields.
    /// This observes the existing backing without allocating or copying snapshot rows.
    pub(crate) fn owned_backing_capacity(&self) -> Result<(u64, u64), LedgerEvidenceError> {
        snapshot_backing_capacity(&self.dimensions, &self.phases)
    }
}

impl<O, P, D> super::Ledger<O, P, D> {
    /// Measures the actual preallocated vectors that move into the terminal snapshot.
    /// The direct owner admits their retained physical lifetime before execution begins.
    pub(crate) fn terminal_snapshot_backing_capacity(
        &self,
    ) -> Result<(u64, u64), LedgerEvidenceError> {
        let state = self.state.read();
        snapshot_backing_capacity(
            &state.dimension_snapshot_staging,
            &state.phase_snapshot_staging,
        )
    }

    /// Destroys abandoned terminal backing before its physical coverage is released.
    /// Scratch owners may keep the shared ledger and its reservation rows alive.
    pub(crate) fn discard_terminal_snapshot_backing(&mut self) {
        let staging = {
            let mut state = self.state.write();
            (
                std::mem::take(&mut state.dimension_snapshot_staging),
                std::mem::take(&mut state.phase_snapshot_staging),
            )
        };
        drop(staging);
    }
}

fn snapshot_backing_capacity<P, D>(
    dimensions: &Vec<(D, DimensionSnapshot)>,
    phases: &Vec<(P, PhaseSnapshot)>,
) -> Result<(u64, u64), LedgerEvidenceError> {
    let dimension_bytes = super::capacity_bytes(dimensions).map_err(snapshot_capacity_error)?;
    let phase_bytes = super::capacity_bytes(phases).map_err(snapshot_capacity_error)?;
    let bytes = dimension_bytes
        .checked_add(phase_bytes)
        .ok_or_else(|| snapshot_capacity_error(CapacityPlanError::CapacityOverflow))?;
    let allocations = u64::from(dimension_bytes != 0) + u64::from(phase_bytes != 0);
    Ok((bytes, allocations))
}

struct SnapshotEvidenceAssembly<'a, P, D> {
    storage: &'a mut DynamicStorage<P, D>,
    dimensions: Vec<(D, DimensionSnapshot)>,
    phases: Vec<(P, PhaseSnapshot)>,
    admitted_bytes: u64,
}

impl<'a, P, D> SnapshotEvidenceAssembly<'a, P, D> {
    fn new(
        storage: &'a mut DynamicStorage<P, D>,
    ) -> Result<(Self, CapacityPlan, CapacityPlan), LedgerEvidenceError> {
        let (dimension_plan, phase_plan, admitted_bytes) = {
            let mut state = storage.write();
            if !phase_catalog_positions_are_valid(&state) {
                return Err(LedgerEvidenceError::PhaseCatalogShapeMismatch);
            }
            if state.dimensions.len() != state.dimension_snapshot_staging.len() {
                return Err(LedgerEvidenceError::SnapshotShapeMismatch);
            }
            let dimension_plan =
                CapacityPlan::for_type::<(D, DimensionSnapshot)>(0, 0, state.dimensions.len())
                    .map_err(snapshot_capacity_error)?;
            let phase_plan = CapacityPlan::for_type::<(P, PhaseSnapshot)>(0, 0, state.phases.len())
                .map_err(snapshot_capacity_error)?;
            let admitted_bytes = dimension_plan
                .envelope_delta_bytes()
                .map_err(snapshot_capacity_error)?
                .checked_add(
                    phase_plan
                        .envelope_delta_bytes()
                        .map_err(snapshot_capacity_error)?,
                )
                .ok_or_else(|| snapshot_capacity_error(CapacityPlanError::CapacityOverflow))?;
            let admitted = state
                .current_administrative_bytes
                .checked_add(admitted_bytes)
                .ok_or_else(|| snapshot_capacity_error(CapacityPlanError::CapacityOverflow))?;
            if admitted > state.evidence_byte_limit {
                return Err(LedgerEvidenceError::LimitExceeded {
                    purpose: LedgerEvidencePurpose::Snapshot,
                    value: admitted,
                    limit: state.evidence_byte_limit,
                });
            }
            state.current_administrative_bytes = admitted;
            state.peak_administrative_bytes = state.peak_administrative_bytes.max(admitted);
            (dimension_plan, phase_plan, admitted_bytes)
        };
        Ok((
            Self {
                storage,
                dimensions: Vec::new(),
                phases: Vec::new(),
                admitted_bytes,
            },
            dimension_plan,
            phase_plan,
        ))
    }

    fn allocate(
        &mut self,
        dimension_plan: CapacityPlan,
        phase_plan: CapacityPlan,
    ) -> Result<(), LedgerEvidenceError> {
        let dimension_bytes = allocate_snapshot_vec(&mut self.dimensions, dimension_plan)?;
        let phase_bytes = allocate_snapshot_vec(&mut self.phases, phase_plan)?;
        let actual_bytes = dimension_bytes
            .checked_add(phase_bytes)
            .ok_or_else(|| snapshot_capacity_error(CapacityPlanError::CapacityOverflow))?;
        let unused_bytes = self.admitted_bytes - actual_bytes;
        let mut state = self.storage.write();
        release_evidence(&mut state, unused_bytes);
        self.admitted_bytes = actual_bytes;
        Ok(())
    }
}

impl<P, D> Drop for SnapshotEvidenceAssembly<'_, P, D> {
    fn drop(&mut self) {
        // Backing must be gone before its owned admission is released against current counters.
        drop(std::mem::take(&mut self.phases));
        drop(std::mem::take(&mut self.dimensions));
        if self.admitted_bytes != 0 {
            release_evidence(&mut self.storage.write(), self.admitted_bytes);
        }
    }
}

fn snapshot_capacity_error(cause: CapacityPlanError) -> LedgerEvidenceError {
    LedgerEvidenceError::Capacity {
        purpose: LedgerEvidencePurpose::Snapshot,
        cause,
    }
}

fn allocate_snapshot_vec<T>(
    values: &mut Vec<T>,
    plan: CapacityPlan,
) -> Result<u64, LedgerEvidenceError> {
    plan.verify_preflight(values.len(), values.capacity())
        .map_err(snapshot_capacity_error)?;
    if plan.desired_capacity() <= values.capacity() {
        return plan
            .finish(values.len(), values.capacity())
            .map_err(snapshot_capacity_error);
    }
    let requested_bytes = plan
        .envelope_delta_bytes()
        .map_err(snapshot_capacity_error)?;
    #[cfg(test)]
    if super::test_take_evidence_allocation_failure() {
        return Err(LedgerEvidenceError::AllocationFailed {
            purpose: LedgerEvidencePurpose::Snapshot,
            requested_bytes,
        });
    }
    if values
        .try_reserve_exact(plan.allocator_additional())
        .is_err()
    {
        return Err(LedgerEvidenceError::AllocationFailed {
            purpose: LedgerEvidencePurpose::Snapshot,
            requested_bytes,
        });
    }
    #[cfg(test)]
    let observed_capacity = if super::test_take_evidence_over_envelope_failure() {
        plan.envelope_capacity().saturating_add(1)
    } else {
        values.capacity()
    };
    #[cfg(not(test))]
    let observed_capacity = values.capacity();
    plan.finish(values.len(), observed_capacity)
        .map_err(snapshot_capacity_error)
}

pub(super) fn try_snapshot<P, D>(
    storage: &mut DynamicStorage<P, D>,
    catalog: &[D],
    work: &WorkState<D>,
) -> Result<LedgerSnapshot<P, D>, LedgerEvidenceError>
where
    P: Copy + Ord,
    D: Copy + Ord,
{
    let (mut assembly, dimension_plan, phase_plan) = SnapshotEvidenceAssembly::new(storage)?;
    assembly.allocate(dimension_plan, phase_plan)?;

    // Sample work only after allocation, then hold the sole joint observation interval.
    work.check_integrity(catalog.len())
        .map_err(|_| LedgerEvidenceError::SnapshotShapeMismatch)?;
    let mut state = assembly.storage.write();
    if !phase_catalog_positions_are_valid(&state) {
        return Err(LedgerEvidenceError::PhaseCatalogShapeMismatch);
    }
    if state.dimensions.len() != work.rows.len()
        || state.dimensions.len() != state.dimension_snapshot_staging.len()
        || state.dimensions.len() != dimension_plan.desired_capacity()
        || state.phases.len() != phase_plan.desired_capacity()
    {
        return Err(LedgerEvidenceError::SnapshotShapeMismatch);
    }
    for (entry, row) in state.dimensions.iter().zip(&work.rows) {
        assembly.dimensions.push((
            entry.dimension,
            dimension_snapshot(DimensionState::join(row.state, entry.state)),
        ));
    }
    for entry in &state.phases {
        assembly.phases.push((
            entry.phase,
            phase_snapshot(state.phase_states[entry.state_position]),
        ));
    }
    release_evidence(&mut state, assembly.admitted_bytes);
    assembly.admitted_bytes = 0;
    let snapshot = LedgerSnapshot {
        dimensions: std::mem::take(&mut assembly.dimensions),
        phases: std::mem::take(&mut assembly.phases),
        last_completed_phase: state.last_completed_phase.map(|completed| completed.phase),
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
        active_reservations: state.active_reservations,
        current_administrative_bytes: state.current_administrative_bytes,
        peak_administrative_bytes: state.peak_administrative_bytes,
        covered_administrative_bytes: None,
    };
    drop(state);
    Ok(snapshot)
}

pub(super) struct SnapshotRows<'rows, P, D> {
    pub(super) storage: StorageView<'rows, P, D>,
    pub(super) phases: &'rows [PhaseEntry<P>],
    pub(super) work_rows: &'rows [WorkEntry<D>],
    pub(super) work_header: &'rows WorkHeader,
}

impl<P, D> SnapshotRows<'_, P, D> {
    fn dynamic<'rows>(
        state: &'rows LedgerState<P, D>,
        work: &'rows WorkState<D>,
    ) -> SnapshotRows<'rows, P, D> {
        SnapshotRows {
            storage: state.view(),
            phases: &state.phases,
            work_rows: &work.rows,
            work_header: &work.header,
        }
    }

    pub(super) fn validate_final_shape(
        &self,
        dimension_staging_len: usize,
        phase_staging_len: usize,
    ) -> Result<(), LedgerCause<D>> {
        if self.work_header.integrity_fault {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        if self.work_header.open_envelopes != 0
            || self.work_header.producer_open
            || self.work_header.protected_open
            || self
                .work_rows
                .iter()
                .any(|row| row.state.pending_consumed != 0)
        {
            return Err(LedgerCause::OutstandingLinearWorkPermits {
                count: self.work_header.open_envelopes.max(1),
            });
        }
        if self.storage.dimensions.len() != self.work_rows.len()
            || self.storage.dimensions.len() != dimension_staging_len
            || !super::storage::phase_positions_are_valid(
                self.phases,
                self.storage.phase_states.len(),
                phase_staging_len,
                self.storage
                    .last_completed_phase
                    .as_ref()
                    .map(|entry| entry.state_position),
            )
        {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        Ok(())
    }
}

impl<P: Copy, D: Copy> SnapshotRows<'_, P, D> {
    pub(super) fn write_current(
        &self,
        dimensions: &mut [(D, DimensionSnapshot)],
        phases: &mut [(P, PhaseSnapshot)],
    ) {
        for ((entry, row), staging) in self
            .storage
            .dimensions
            .iter()
            .zip(self.work_rows)
            .zip(dimensions)
        {
            staging.0 = entry.dimension;
            staging.1 = dimension_snapshot(DimensionState::join(row.state, entry.state));
        }
        for (entry, staging) in self.phases.iter().zip(phases) {
            staging.0 = entry.phase;
            staging.1 = self
                .storage
                .phase_states
                .get(entry.state_position)
                .copied()
                .map(phase_snapshot)
                .unwrap_or_default();
        }
    }

    /// Qualification proves all positioned sums and limits before this infallible projection.
    pub(super) fn write_terminal<O: OperationOwner>(
        &self,
        dimensions: &mut [(D, DimensionSnapshot)],
        phases: &mut [(P, PhaseSnapshot)],
        canonical: &AttributionReservationBatch<O, P, D, CanonicalOutput>,
        evidence: &AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
    ) where
        P: Ord,
        D: Ord,
    {
        for (index, ((entry, row), staging)) in self
            .storage
            .dimensions
            .iter()
            .zip(self.work_rows)
            .zip(dimensions)
            .enumerate()
        {
            let canonical_increment = canonical.qualified_commitment_amount(index);
            let evidence_increment = evidence.qualified_commitment_amount(index);
            let joined = DimensionState::join(row.state, entry.state);
            staging.0 = entry.dimension;
            staging.1 = DimensionSnapshot::from_terminal_evidence(DimensionSnapshotScalars {
                attempted: joined.attempted,
                consumed: joined.consumed,
                current_live_bytes: 0,
                peak_live_bytes: joined.peak_live_bytes,
                pending_publication: joined.pending_publication,
                committed: joined.committed + canonical_increment,
                committed_canonical_output: joined.committed_canonical_output + canonical_increment,
                published_outcome_evidence: joined.published_outcome_evidence + evidence_increment,
            });
        }
        for (entry, staging) in self.phases.iter().zip(phases) {
            staging.0 = entry.phase;
            staging.1 = PhaseSnapshot::from_terminal_evidence(
                0,
                self.storage.phase_states[entry.state_position].peak_live_bytes,
            );
        }
    }
}

pub(super) fn validate_final_snapshot_shape<P, D>(
    state: &LedgerState<P, D>,
    work: &WorkState<D>,
) -> Result<(), LedgerCause<D>> {
    SnapshotRows::dynamic(state, work).validate_final_shape(
        state.dimension_snapshot_staging.len(),
        state.phase_snapshot_staging.len(),
    )
}

fn phase_catalog_positions_are_valid<P, D>(state: &LedgerState<P, D>) -> bool {
    super::storage::phase_positions_are_valid(
        &state.phases,
        state.phase_states.len(),
        state.phase_snapshot_staging.len(),
        state
            .last_completed_phase
            .as_ref()
            .map(|completed| completed.state_position),
    )
}

pub(super) fn phase_catalog_shape_is_valid<P, D>(state: &LedgerState<P, D>) -> bool {
    // Keys and dense positions are frozen before the storage state is shared.
    phase_catalog_positions_are_valid(state)
}

pub(super) fn take_final_snapshot<P, D>(
    state: &mut LedgerState<P, D>,
    work: &WorkState<D>,
) -> LedgerSnapshot<P, D>
where
    P: Copy + Ord,
    D: Copy + Ord,
{
    let rows = SnapshotRows {
        storage: StorageView {
            dimensions: &state.dimensions,
            phase_states: &state.phase_states,
            header: &state.header,
        },
        phases: &state.phases,
        work_rows: &work.rows,
        work_header: &work.header,
    };
    rows.write_current(
        &mut state.dimension_snapshot_staging,
        &mut state.phase_snapshot_staging,
    );
    let retained_evidence = state.current_administrative_bytes;
    let last_completed_phase = state.last_completed_phase.map(|completed| completed.phase);
    LedgerSnapshot {
        dimensions: std::mem::take(&mut state.dimension_snapshot_staging),
        phases: std::mem::take(&mut state.phase_snapshot_staging),
        last_completed_phase,
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
        active_reservations: state.active_reservations,
        current_administrative_bytes: retained_evidence,
        peak_administrative_bytes: state.peak_administrative_bytes,
        covered_administrative_bytes: None,
    }
}

/// Moves the pre-admitted terminal staging into an immutable final projection without changing
/// the still-live ledger counters that back physical publication eligibility.
///
/// Qualification has already proved every positioned sum and destination limit. The projection
/// therefore performs no lookup, allocation, checked arithmetic, or owner-defined comparison.
pub(super) fn take_typed_terminal_projection<O, P, D>(
    state: &mut LedgerState<P, D>,
    work: &WorkState<D>,
    last_completed_phase: Option<P>,
    canonical: &AttributionReservationBatch<O, P, D, CanonicalOutput>,
    evidence: &AttributionReservationBatch<O, P, D, OutcomeEvidenceDestination>,
) -> LedgerSnapshot<P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    let rows = SnapshotRows {
        storage: StorageView {
            dimensions: &state.dimensions,
            phase_states: &state.phase_states,
            header: &state.header,
        },
        phases: &state.phases,
        work_rows: &work.rows,
        work_header: &work.header,
    };
    rows.write_terminal(
        &mut state.dimension_snapshot_staging,
        &mut state.phase_snapshot_staging,
        canonical,
        evidence,
    );
    LedgerSnapshot {
        dimensions: std::mem::take(&mut state.dimension_snapshot_staging),
        phases: std::mem::take(&mut state.phase_snapshot_staging),
        last_completed_phase,
        current_live_bytes: 0,
        peak_live_bytes: state.peak_live_bytes,
        active_reservations: 0,
        current_administrative_bytes: state.current_administrative_bytes,
        peak_administrative_bytes: state.peak_administrative_bytes,
        covered_administrative_bytes: None,
    }
}

pub(super) const fn dimension_snapshot(state: DimensionState) -> DimensionSnapshot {
    DimensionSnapshot {
        attempted: state.attempted,
        consumed: state.consumed,
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
        pending_publication: state.pending_publication,
        committed: state.committed,
        committed_canonical_output: state.committed_canonical_output,
        published_outcome_evidence: state.published_outcome_evidence,
    }
}

pub(super) const fn phase_snapshot(state: PhaseState) -> PhaseSnapshot {
    PhaseSnapshot {
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
    }
}

#[cfg(test)]
mod tests;
