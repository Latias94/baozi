//! Invocation-local work accounting over the owner's actual dense rows.
//!
//! The parent must keep row identities and positions immutable, and may change numeric policy
//! only through its joint work/storage transaction.
//! Numeric errors use the addressed row's diagnostic label; invalid positions have no label.

use super::storage::StorageSlot;
use super::{CounterClass, DimensionPolicy, LedgerCause};

mod kernel;

pub(super) use kernel::validate_work_state;
pub(crate) use kernel::{ObservedWork, WorkView};
#[cfg(test)]
use kernel::{
    WorkReadView, add_attempted, add_consumed, charge_attempted_entry, check_limit,
    consume_observed_entry,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WorkPolicy {
    pub attempted_limit: u64,
    pub consumed_limit: u64,
}

impl From<DimensionPolicy> for WorkPolicy {
    fn from(policy: DimensionPolicy) -> Self {
        Self {
            attempted_limit: policy.attempted_limit(),
            consumed_limit: policy.consumed_limit(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct WorkDimensionState {
    pub attempted: u64,
    pub consumed: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct WorkEntry<D> {
    pub(super) dimension: D,
    // Only reservable dimensions have an entry in the byte backing.
    pub(super) storage_slot: Option<StorageSlot>,
    pub(super) policy: WorkPolicy,
    pub(super) state: WorkDimensionState,
}

pub(crate) fn validate_storage_position<D>(
    rows: &[WorkEntry<D>],
    position: usize,
) -> Result<(), LedgerCause<D>> {
    if position < rows.len() {
        Ok(())
    } else {
        Err(LedgerCause::UnknownPosition { position })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WorkMode {
    Ordinary,
    OrdinarySealed,
    Closed,
}

pub(super) struct WorkHeader {
    pub(super) mode: WorkMode,
}

impl WorkHeader {
    pub(super) const fn new() -> Self {
        Self {
            mode: WorkMode::Ordinary,
        }
    }
}

pub(super) struct WorkState<D> {
    pub(super) rows: Vec<WorkEntry<D>>,
    pub(super) header: WorkHeader,
}

impl<D> WorkState<D> {
    pub(super) fn new(rows: Vec<WorkEntry<D>>) -> Self {
        Self {
            rows,
            header: WorkHeader::new(),
        }
    }

    pub(super) fn view(&mut self) -> WorkView<'_, D> {
        WorkView {
            rows: &mut self.rows,
            header: &mut self.header,
        }
    }

    #[cfg(test)]
    pub(super) fn as_read(&self) -> WorkReadView<'_, D> {
        WorkReadView {
            rows: &self.rows,
            header: &self.header,
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod exclusive_tests;
