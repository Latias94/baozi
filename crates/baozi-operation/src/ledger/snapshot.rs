//! Invocation high-water and completed work facts moved into their admitted backing.

use super::work::{WorkEntry, WorkHeader, WorkState};
use super::{DimensionState, LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerState};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DimensionSnapshot {
    attempted: u64,
    consumed: u64,
    peak_live_bytes: u64,
}

impl DimensionSnapshot {
    /// Returns cumulative attempted work.
    pub const fn attempted(&self) -> u64 {
        self.attempted
    }
    /// Returns cumulative completed work.
    pub const fn consumed(&self) -> u64 {
        self.consumed
    }
    /// Returns this dimension's invocation-owned capacity high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }
}

/// Immutable resource observations from the original invocation and its numeric roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreResourceUsage {
    peak_live_bytes: u64,
    peak_staging_bytes: u64,
    attempted_work: u64,
    consumed_work: u64,
}

impl StoreResourceUsage {
    /// Returns the invocation-wide owned capacity high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    /// Returns the original scratch dimension's capacity high-water mark.
    pub const fn peak_staging_bytes(&self) -> u64 {
        self.peak_staging_bytes
    }

    /// Returns cumulative attempted work from the original work dimension.
    pub const fn attempted_work(&self) -> u64 {
        self.attempted_work
    }

    /// Returns cumulative completed work from the original work dimension.
    pub const fn consumed_work(&self) -> u64 {
        self.consumed_work
    }
}

/// Immutable invocation observations in the closed owner's dimension order.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerSnapshot {
    dimensions: Vec<DimensionSnapshot>,
    peak_live_bytes: u64,
}

impl LedgerSnapshot {
    /// Returns an immutable row at the original owner's dimension position.
    pub fn dimension(&self, position: usize) -> Option<&DimensionSnapshot> {
        self.dimensions.get(position)
    }
    /// Returns the invocation-wide owned capacity high-water mark.
    pub const fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    #[cfg(test)]
    pub(crate) fn owned_backing_capacity(&self) -> Result<u64, LedgerEvidenceError> {
        snapshot_backing_capacity(&self.dimensions)
    }
}

impl<O, D> super::Ledger<O, D> {
    pub(crate) fn terminal_snapshot_backing_capacity(
        &self,
    ) -> Result<Option<u64>, LedgerEvidenceError> {
        self.state
            .read()
            .dimension_snapshot_staging
            .as_ref()
            .map(snapshot_backing_capacity)
            .transpose()
    }

    /// Destroy abandoned backing before its original reservation releases.
    pub(crate) fn discard_terminal_snapshot_backing(&mut self) {
        drop(self.state.write().dimension_snapshot_staging.take());
    }
}

fn snapshot_backing_capacity(
    dimensions: &Vec<DimensionSnapshot>,
) -> Result<u64, LedgerEvidenceError> {
    super::capacity_bytes(dimensions).map_err(|cause| LedgerEvidenceError::Capacity {
        purpose: LedgerEvidencePurpose::Dimensions,
        cause,
    })
}

pub(super) fn validate_rows<D>(
    rows: &[WorkEntry<D>],
    header: &WorkHeader,
    dimensions: usize,
    staging: Option<usize>,
) -> Result<(), LedgerCause<D>> {
    if header.integrity_fault {
        return Err(LedgerCause::FinalSnapshotShapeMismatch);
    }
    if header.producer_open || rows.iter().any(|row| row.state.pending_consumed != 0) {
        return Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 });
    }
    if rows.len() != dimensions || staging.is_some_and(|staging| dimensions != staging) {
        return Err(LedgerCause::FinalSnapshotShapeMismatch);
    }
    Ok(())
}

pub(super) fn validate_final_snapshot_shape<D>(
    state: &LedgerState<D>,
    work: &WorkState<D>,
) -> Result<(), LedgerCause<D>> {
    validate_rows(
        &work.rows,
        &work.header,
        state.dimensions.len(),
        state.dimension_snapshot_staging.as_ref().map(Vec::len),
    )
}

pub(super) fn take_final_snapshot<D>(
    state: &mut LedgerState<D>,
    work: &WorkState<D>,
) -> Result<LedgerSnapshot, LedgerCause<D>> {
    let staging = state
        .dimension_snapshot_staging
        .as_mut()
        .ok_or(LedgerCause::FinalSnapshotShapeMismatch)?;
    if work.rows.len() != state.dimensions.len() || staging.len() != state.dimensions.len() {
        return Err(LedgerCause::FinalSnapshotShapeMismatch);
    }
    for ((storage, row), staging) in state.dimensions.iter().zip(&work.rows).zip(staging) {
        *staging = dimension_snapshot(DimensionState::join(row.state, storage.state));
    }
    Ok(LedgerSnapshot {
        dimensions: state
            .dimension_snapshot_staging
            .take()
            .expect("full snapshot backing qualified before projection"),
        peak_live_bytes: state.peak_live_bytes,
    })
}

pub(super) fn resource_usage<D>(
    state: &LedgerState<D>,
    work: &WorkState<D>,
    work_dimension: usize,
    scratch_dimension: usize,
) -> Result<StoreResourceUsage, LedgerCause<D>> {
    let work = work
        .rows
        .get(work_dimension)
        .ok_or(LedgerCause::UnknownPosition {
            position: work_dimension,
        })?;
    let scratch = state
        .dimensions
        .get(scratch_dimension)
        .ok_or(LedgerCause::UnknownPosition {
            position: scratch_dimension,
        })?;
    Ok(StoreResourceUsage {
        peak_live_bytes: state.peak_live_bytes,
        peak_staging_bytes: scratch.state.peak_live_bytes,
        attempted_work: work.state.attempted,
        consumed_work: work.state.consumed,
    })
}

pub(super) const fn dimension_snapshot(state: DimensionState) -> DimensionSnapshot {
    DimensionSnapshot {
        attempted: state.attempted,
        consumed: state.consumed,
        peak_live_bytes: state.peak_live_bytes,
    }
}
