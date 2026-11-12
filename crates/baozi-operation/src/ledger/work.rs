//! Invocation-local work accounting over the owner's actual dense rows.
//!
//! The parent must keep row identities and positions immutable, and may change numeric policy
//! only through its joint work/storage transaction.
//! Numeric errors use the addressed row's diagnostic label; invalid positions have no label.

use super::{CounterClass, DimensionPolicy, LedgerCause, LinearWorkCompletion};

mod kernel;

pub(super) use kernel::validate_work_state;
pub(crate) use kernel::{ReservedProducerRow, WorkFrame, WorkReadView, WorkView};
#[cfg(test)]
use kernel::{
    add_attempted, add_consumed, charge_attempted_entry, check_limit, consume_observed_entry,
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
    pub pending_consumed: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct WorkEntry<D> {
    pub dimension: D,
    pub policy: WorkPolicy,
    pub state: WorkDimensionState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WorkMode {
    Ordinary,
    OrdinarySealed,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkLane {
    Producer,
    Internal,
}

pub(super) struct WorkHeader {
    pub(super) mode: WorkMode,
    pub(super) open_envelopes: u64,
    pub(super) producer_open: bool,
    pub(super) integrity_fault: bool,
}

impl WorkHeader {
    pub(super) const fn new() -> Self {
        Self {
            mode: WorkMode::Ordinary,
            open_envelopes: 0,
            producer_open: false,
            integrity_fault: false,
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

    pub(super) fn check_integrity(&self) -> Result<(), LedgerCause<D>> {
        self.as_read().check_integrity()
    }

    pub(super) fn view(&mut self) -> WorkView<'_, D> {
        WorkView {
            rows: &mut self.rows,
            header: &mut self.header,
        }
    }

    pub(super) fn as_read(&self) -> WorkReadView<'_, D> {
        WorkReadView {
            rows: &self.rows,
            header: &self.header,
        }
    }
}

pub(crate) struct InternalWork<'op, D> {
    pub(super) state: WorkView<'op, D>,
}

impl<'op, D> InternalWork<'op, D> {
    pub(super) fn new(state: WorkView<'op, D>) -> Self {
        Self { state }
    }

    #[cfg(test)]
    pub(crate) fn loan(&mut self) -> InternalWork<'_, D> {
        InternalWork::new(self.state.reborrow())
    }

    pub(super) fn read_state(&self) -> WorkReadView<'_, D> {
        self.state.as_read()
    }

    pub(crate) fn reborrow(&mut self) -> Result<super::ExclusiveWork<'_, D>, LedgerCause<D>> {
        self.read_state().check_integrity()?;
        Ok(super::ExclusiveWork {
            work: self.state.reborrow(),
        })
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod exclusive_tests;
