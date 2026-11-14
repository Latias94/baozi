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
    pub(crate) fn terminal_snapshot_backing_capacity(&self) -> Result<u64, LedgerEvidenceError> {
        snapshot_backing_capacity(&self.state.read().dimension_snapshot_staging)
    }

    /// Destroy abandoned backing before its original reservation releases.
    pub(crate) fn discard_terminal_snapshot_backing(&mut self) {
        drop(std::mem::take(
            &mut self.state.write().dimension_snapshot_staging,
        ));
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
    staging: usize,
) -> Result<(), LedgerCause<D>> {
    if header.integrity_fault {
        return Err(LedgerCause::FinalSnapshotShapeMismatch);
    }
    if header.producer_open || rows.iter().any(|row| row.state.pending_consumed != 0) {
        return Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 });
    }
    if rows.len() != dimensions || dimensions != staging {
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
        state.dimension_snapshot_staging.len(),
    )
}

pub(super) fn take_final_snapshot<D>(
    state: &mut LedgerState<D>,
    work: &WorkState<D>,
) -> LedgerSnapshot {
    for ((storage, row), staging) in state
        .dimensions
        .iter()
        .zip(&work.rows)
        .zip(&mut state.dimension_snapshot_staging)
    {
        *staging = dimension_snapshot(DimensionState::join(row.state, storage.state));
    }
    LedgerSnapshot {
        dimensions: std::mem::take(&mut state.dimension_snapshot_staging),
        peak_live_bytes: state.peak_live_bytes,
    }
}

pub(super) const fn dimension_snapshot(state: DimensionState) -> DimensionSnapshot {
    DimensionSnapshot {
        attempted: state.attempted,
        consumed: state.consumed,
        peak_live_bytes: state.peak_live_bytes,
    }
}
