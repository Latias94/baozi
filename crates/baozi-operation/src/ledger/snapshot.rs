//! Terminal numerical observations, written once into their original admitted backing.

use super::work::{WorkEntry, WorkHeader, WorkState};
use super::{DimensionState, LedgerCause, LedgerEvidenceError, LedgerEvidencePurpose, LedgerState};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DimensionSnapshot {
    attempted: u64,
    consumed: u64,
    current_live_bytes: u64,
    peak_live_bytes: u64,
}

impl DimensionSnapshot {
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
}

/// Dense terminal observations in the closed owner's dimension order.
/// Administrative bytes count actual backing and known shared payload, excluding allocator overhead.
#[derive(Debug, PartialEq, Eq)]
pub struct LedgerSnapshot {
    dimensions: Vec<DimensionSnapshot>,
    current_live_bytes: u64,
    peak_live_bytes: u64,
    active_reservations: u64,
    current_administrative_bytes: u64,
    peak_administrative_bytes: u64,
}

impl LedgerSnapshot {
    /// Returns an immutable row at the original owner's dimension position.
    pub fn dimension(&self, position: usize) -> Option<&DimensionSnapshot> {
        self.dimensions.get(position)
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

    #[cfg(test)]
    pub(crate) fn owned_backing_capacity(&self) -> Result<(u64, u64), LedgerEvidenceError> {
        snapshot_backing_capacity(&self.dimensions)
    }
}

impl<O, D> super::Ledger<O, D> {
    pub(crate) fn terminal_snapshot_backing_capacity(
        &self,
    ) -> Result<(u64, u64), LedgerEvidenceError> {
        snapshot_backing_capacity(&self.state.read().dimension_snapshot_staging)
    }

    /// Destroy abandoned backing before its physical coverage releases.
    pub(crate) fn discard_terminal_snapshot_backing(&mut self) {
        let staging = std::mem::take(&mut self.state.write().dimension_snapshot_staging);
        drop(staging);
    }
}

fn snapshot_backing_capacity(
    dimensions: &Vec<DimensionSnapshot>,
) -> Result<(u64, u64), LedgerEvidenceError> {
    let bytes =
        super::capacity_bytes(dimensions).map_err(|cause| LedgerEvidenceError::Capacity {
            purpose: LedgerEvidencePurpose::Dimensions,
            cause,
        })?;
    Ok((bytes, u64::from(bytes != 0)))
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
    if header.open_envelopes != 0
        || header.producer_open
        || rows.iter().any(|row| row.state.pending_consumed != 0)
    {
        return Err(LedgerCause::OutstandingLinearWorkPermits {
            count: header.open_envelopes.max(1),
        });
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
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
        active_reservations: state.active_reservations,
        current_administrative_bytes: state.current_administrative_bytes,
        peak_administrative_bytes: state.peak_administrative_bytes,
    }
}

pub(super) const fn dimension_snapshot(state: DimensionState) -> DimensionSnapshot {
    DimensionSnapshot {
        attempted: state.attempted,
        consumed: state.consumed,
        current_live_bytes: state.current_live_bytes,
        peak_live_bytes: state.peak_live_bytes,
    }
}
