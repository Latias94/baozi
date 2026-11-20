use super::work::WorkState;
use super::{LedgerCause, LedgerState};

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

pub(super) fn resource_usage<D>(
    state: &LedgerState,
    work: &WorkState<D>,
    work_dimension: usize,
    scratch_dimension: usize,
) -> Result<StoreResourceUsage, LedgerCause<D>> {
    let rows = &work.rows;
    let work = rows
        .get(work_dimension)
        .ok_or(LedgerCause::UnknownPosition {
            position: work_dimension,
        })?;
    let scratch = rows
        .get(scratch_dimension)
        .ok_or(LedgerCause::UnknownPosition {
            position: scratch_dimension,
        })?;
    let scratch = state.view().dimension_state(scratch.storage_slot)?;
    Ok(StoreResourceUsage {
        peak_live_bytes: state.peak_live_bytes,
        peak_staging_bytes: scratch.map_or(0, |state| state.peak_live_bytes),
        attempted_work: work.state.attempted,
        consumed_work: work.state.consumed,
    })
}
