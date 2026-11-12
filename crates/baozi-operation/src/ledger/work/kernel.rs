//! The sole work arithmetic and ownership-state kernel over actual dense rows.
//! Each transaction resolves its own duplicate positions without allocation or key comparison.
//! Active frames retain their private positions and the pending work they own.

use super::{
    CounterClass, LedgerCause, LinearWorkCompletion, WorkDimensionState, WorkEntry, WorkHeader,
    WorkLane, WorkPolicy,
};

pub(crate) struct WorkView<'a, D> {
    pub(in crate::ledger) rows: &'a mut [WorkEntry<D>],
    pub(in crate::ledger) header: &'a mut WorkHeader,
}

pub(crate) struct WorkReadView<'a, D> {
    pub(in crate::ledger) rows: &'a [WorkEntry<D>],
    pub(in crate::ledger) header: &'a WorkHeader,
}

impl<D> WorkReadView<'_, D> {
    pub(in crate::ledger) fn check_integrity(&self) -> Result<(), LedgerCause<D>> {
        if self.header.integrity_fault {
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        Ok(())
    }

    pub(in crate::ledger) fn ensure_active(&self) -> Result<(), LedgerCause<D>> {
        self.check_integrity()?;
        check_active_mode(self.header)
    }

    pub(in crate::ledger) fn ensure_ordinary_open(&self) -> Result<(), LedgerCause<D>> {
        self.ensure_active()
    }

    pub(in crate::ledger) fn validate_positions<const N: usize>(
        &self,
        positions: [usize; N],
    ) -> Result<(), LedgerCause<D>> {
        validate_bounds(self.rows, positions)?;
        self.ensure_active()
    }

    pub(in crate::ledger) fn check_quiescent(&self) -> Result<(), LedgerCause<D>> {
        self.check_integrity()?;
        check_quiescent(self.rows, self.header)
    }
}

impl<D> WorkView<'_, D> {
    pub(in crate::ledger) fn as_read(&self) -> WorkReadView<'_, D> {
        WorkReadView {
            rows: self.rows,
            header: self.header,
        }
    }

    pub(in crate::ledger) fn reborrow(&mut self) -> WorkView<'_, D> {
        WorkView {
            rows: self.rows,
            header: self.header,
        }
    }

    pub(crate) fn validate_positions<const N: usize>(
        &self,
        positions: [usize; N],
    ) -> Result<(), LedgerCause<D>> {
        self.as_read().validate_positions(positions)
    }
}

impl<D: Copy> WorkView<'_, D> {
    /// Keeps the caller's attempted prefix, including a representable failing increment.
    pub(crate) fn charge_attempted<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions(positions)?;
        for (position, amount) in positions.into_iter().zip(amounts) {
            let row = &mut self.rows[position];
            let dimension = row.dimension;
            charge_attempted_entry(row, || dimension, amount)?;
        }
        Ok(())
    }

    /// Projects all rows before committing, with failures ordered by actual row position.
    pub(crate) fn complete_direct<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions(positions)?;
        let mut consumed = [0; N];
        let mut previous = None;
        while let Some(index) = next_position(&positions, previous) {
            let position = positions[index];
            previous = Some(position);
            let row = &self.rows[position];
            let dimension = || row.dimension;
            let mut total = 0;
            for (other, amount) in positions.into_iter().zip(amounts) {
                if other == position {
                    total = add_consumed(total, amount, dimension)?;
                }
            }
            consumed[index] = add_consumed(row.state.consumed, total, dimension)?;
            check_effective(
                dimension,
                consumed[index],
                row.state.pending_consumed,
                row.state.attempted,
                row.policy.consumed_limit,
            )?;
        }
        for index in 0..N {
            if !positions[..index].contains(&positions[index]) {
                self.rows[positions[index]].state.consumed = consumed[index];
            }
        }
        Ok(())
    }

    /// Records each physical completion in caller order without another attempted charge.
    pub(crate) fn complete_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions(positions)?;
        for (position, amount) in positions.into_iter().zip(amounts) {
            let row = &mut self.rows[position];
            let dimension = row.dimension;
            consume_observed_entry(row, || dimension, amount)?;
        }
        Ok(())
    }

    /// Retains prior pairs and the failing pair's representable physical evidence.
    pub(crate) fn charge_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        self.validate_positions(positions)?;
        for (position, amount) in positions.into_iter().zip(amounts) {
            let row = &mut self.rows[position];
            let dimension = row.dimension;
            charge_attempted_entry(row, || dimension, amount)?;
            consume_observed_entry(row, || dimension, amount)?;
        }
        Ok(())
    }

    pub(crate) fn admit_observed<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
        lane: WorkLane,
    ) -> Result<WorkFrame<N>, LedgerCause<D>> {
        self.validate_positions(positions)?;
        if lane == WorkLane::Producer && self.header.producer_open {
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        let totals = aggregate(self.rows, positions, amounts, CounterClass::Attempted)?;
        let open_envelopes = self
            .header
            .open_envelopes
            .checked_add(1)
            .ok_or(LedgerCause::FinalSnapshotShapeMismatch)?;
        self.admit_observed_totals(positions, totals)?;
        self.header.open_envelopes = open_envelopes;
        if lane == WorkLane::Producer {
            self.header.producer_open = true;
        }
        Ok(WorkFrame {
            positions,
            remaining: amounts,
            lane,
            active: true,
            faulted: false,
        })
    }

    /// Shares atomic numerical admission with singleton replenishment.
    fn admit_observed_totals<const N: usize>(
        &mut self,
        positions: [usize; N],
        totals: [u64; N],
    ) -> Result<(), LedgerCause<D>> {
        let mut attempted = [0; N];
        let mut pending = [0; N];
        let mut attempted_failure = None;
        let mut consumed_failure = None;
        // Arithmetic must all succeed before even non-refundable attempts can be committed.
        for (index, amount) in totals.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let row = &self.rows[positions[index]];
            let dimension = || row.dimension;
            attempted[index] = add_attempted(row.state.attempted, amount, dimension)?;
            pending[index] = add_consumed(row.state.pending_consumed, amount, dimension)?;
            let effective = add_consumed(row.state.consumed, pending[index], dimension)?;
            if attempted_failure.is_none() {
                attempted_failure = check_limit(
                    CounterClass::Attempted,
                    dimension,
                    attempted[index],
                    row.policy.attempted_limit,
                )
                .err();
            }
            if consumed_failure.is_none() {
                consumed_failure = check_effective(
                    dimension,
                    effective,
                    0,
                    attempted[index],
                    row.policy.consumed_limit,
                )
                .err();
            }
        }
        for (index, amount) in totals.into_iter().enumerate() {
            if amount != 0 {
                self.rows[positions[index]].state.attempted = attempted[index];
            }
        }
        if let Some(cause) = attempted_failure.or(consumed_failure) {
            return Err(cause);
        }
        for (index, amount) in totals.into_iter().enumerate() {
            if amount != 0 {
                self.rows[positions[index]].state.pending_consumed = pending[index];
            }
        }
        Ok(())
    }
}

fn validate_bounds<D, const N: usize>(
    rows: &[WorkEntry<D>],
    positions: [usize; N],
) -> Result<(), LedgerCause<D>> {
    for position in positions {
        if position >= rows.len() {
            return Err(LedgerCause::UnknownPosition { position });
        }
    }
    Ok(())
}

/// Returns the first occurrence of the next distinct row, without retaining an order table.
fn next_position<const N: usize>(positions: &[usize; N], previous: Option<usize>) -> Option<usize> {
    (0..N)
        .filter(|index| previous.is_none_or(|previous| positions[*index] > previous))
        .min_by_key(|index| positions[*index])
}

fn aggregate<D: Copy, const N: usize>(
    rows: &[WorkEntry<D>],
    positions: [usize; N],
    amounts: [u64; N],
    class: CounterClass,
) -> Result<[u64; N], LedgerCause<D>> {
    let mut totals = [0_u64; N];
    for (index, amount) in amounts.into_iter().enumerate() {
        let position = positions[index];
        let first = positions[..index]
            .iter()
            .position(|other| *other == position)
            .unwrap_or(index);
        totals[first] =
            totals[first]
                .checked_add(amount)
                .ok_or_else(|| LedgerCause::ArithmeticOverflow {
                    class,
                    dimension: rows[position].dimension,
                })?;
    }
    Ok(totals)
}

pub(super) fn check_active_mode<D>(header: &WorkHeader) -> Result<(), LedgerCause<D>> {
    match header.mode {
        super::WorkMode::Ordinary => Ok(()),
        super::WorkMode::Closed => Err(LedgerCause::PublicationAlreadyCompleted),
        super::WorkMode::OrdinarySealed => Err(LedgerCause::PublicationAlreadyPending),
    }
}

/// Linear host metadata. Positions can only be installed by actual admission on the owner.
pub(crate) struct WorkFrame<const N: usize> {
    positions: [usize; N],
    pub(crate) remaining: [u64; N],
    lane: WorkLane,
    pub(crate) active: bool,
    pub(crate) faulted: bool,
}

/// A singleton Producer row whose admitted envelope is held through an exclusive loan.
pub(crate) struct ReservedProducerRow<'loan, D> {
    row: &'loan mut WorkEntry<D>,
    remaining: &'loan mut u64,
}

impl<D> ReservedProducerRow<'_, D> {
    pub(crate) fn remaining(&self) -> u64 {
        *self.remaining
    }

    /// Completes one returned action after the caller checked its remaining envelope.
    pub(crate) fn complete_unit(&mut self) {
        debug_assert!(*self.remaining > 0);
        // The loan preserves representable C + P within attempted/limit and P >= R.
        // With R > 0, transferring a unit preserves both C + P and P - R.
        self.row.state.consumed += 1;
        self.row.state.pending_consumed -= 1;
        *self.remaining -= 1;
    }
}

impl<const N: usize> WorkFrame<N> {
    pub(crate) fn complete_batch_with_outcome<D: Copy>(
        &mut self,
        state: &mut WorkView<'_, D>,
        amounts: [u64; N],
    ) -> LinearWorkCompletion<D> {
        if !self.active
            || self.faulted
            || amounts
                .iter()
                .zip(self.remaining)
                .any(|(amount, remaining)| *amount > remaining)
        {
            return LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit);
        }
        if let Err(cause) = validate_bounds(state.rows, self.positions) {
            state.header.integrity_fault = true;
            self.faulted = true;
            return LinearWorkCompletion::NotCompleted(cause);
        }
        if !lane_is_open(state, self.lane) {
            state.header.integrity_fault = true;
            self.faulted = true;
            return LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit);
        }
        let totals = match aggregate(state.rows, self.positions, amounts, CounterClass::Consumed) {
            Ok(totals) => totals,
            Err(cause) => {
                state.header.integrity_fault = true;
                self.faulted = true;
                return LinearWorkCompletion::NotCompleted(cause);
            }
        };
        let mut consumed = [0; N];
        let mut pending = [0; N];
        let mut failure = None;
        let mut prefix_exceeds_attempted = false;
        let mut previous = None;
        while let Some(index) = next_position(&self.positions, previous) {
            let position = self.positions[index];
            previous = Some(position);
            let amount = totals[index];
            if amount == 0 {
                continue;
            }
            let row = &state.rows[position];
            let dimension = || row.dimension;
            let Some(next_pending) = row.state.pending_consumed.checked_sub(amount) else {
                state.header.integrity_fault = true;
                self.faulted = true;
                return LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit);
            };
            let next_consumed = match add_consumed(row.state.consumed, amount, dimension) {
                Ok(value) => value,
                Err(cause) => {
                    state.header.integrity_fault = true;
                    self.faulted = true;
                    return LinearWorkCompletion::NotCompleted(cause);
                }
            };
            consumed[index] = next_consumed;
            pending[index] = next_pending;
            prefix_exceeds_attempted |= next_consumed > row.state.attempted;
            if failure.is_none() {
                failure = check_effective(
                    dimension,
                    next_consumed,
                    next_pending,
                    row.state.attempted,
                    row.policy.consumed_limit,
                )
                .err();
            }
        }
        // All physical rows and frame remainders advance together after projection succeeds.
        for (index, amount) in totals.into_iter().enumerate() {
            if amount != 0 {
                let row = &mut state.rows[self.positions[index]];
                row.state.consumed = consumed[index];
                row.state.pending_consumed = pending[index];
            }
        }
        for (remaining, amount) in self.remaining.iter_mut().zip(amounts) {
            *remaining -= amount;
        }
        if let Some(cause) = failure {
            state.header.integrity_fault |= prefix_exceeds_attempted;
            self.faulted = true;
            LinearWorkCompletion::CompletedWithLedgerFailure(cause)
        } else {
            LinearWorkCompletion::Completed
        }
    }

    pub(crate) fn resolve<D: Copy>(
        &mut self,
        state: &mut WorkView<'_, D>,
        abandoned: bool,
    ) -> Result<(), LedgerCause<D>> {
        if !self.active {
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        // Cleanup remains available after a header fault or ordinary-work sealing.
        if let Err(cause) = validate_bounds(state.rows, self.positions) {
            state.header.integrity_fault = true;
            self.active = false;
            return Err(cause);
        }
        let totals = aggregate(
            state.rows,
            self.positions,
            self.remaining,
            CounterClass::Consumed,
        )?;
        if abandoned {
            state.header.integrity_fault = true;
        }
        // Check the complete pending suffix before releasing any row or channel.
        if !lane_is_open(state, self.lane)
            || totals.iter().enumerate().any(|(index, amount)| {
                state.rows[self.positions[index]].state.pending_consumed < *amount
            })
        {
            state.header.integrity_fault = true;
            self.active = false;
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        for (index, amount) in totals.into_iter().enumerate() {
            if amount != 0 {
                state.rows[self.positions[index]].state.pending_consumed -= amount;
            }
        }
        state.header.open_envelopes -= 1;
        if self.lane == WorkLane::Producer {
            state.header.producer_open = false;
        }
        self.active = false;
        Ok(())
    }
}

impl WorkFrame<1> {
    /// Lends the actual row, excluding work, policy changes and resolution for the loan.
    pub(crate) fn borrow_reserved_producer_row<'loan, D: Copy>(
        &'loan mut self,
        state: &'loan mut WorkView<'_, D>,
    ) -> Result<ReservedProducerRow<'loan, D>, LedgerCause<D>> {
        if !self.active || self.faulted || self.lane != WorkLane::Producer {
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        state.validate_positions(self.positions)?;
        if !lane_is_open(state, self.lane) {
            state.header.integrity_fault = true;
            self.faulted = true;
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        let position = self.positions[0];
        let row = &state.rows[position];
        let dimension = || row.dimension;
        let counters = row.state;
        check_effective(
            dimension,
            counters.consumed,
            counters.pending_consumed,
            counters.attempted,
            row.policy.consumed_limit,
        )?;
        if counters.pending_consumed < self.remaining[0] {
            state.header.integrity_fault = true;
            self.faulted = true;
            return Err(LedgerCause::FinalSnapshotShapeMismatch);
        }
        Ok(ReservedProducerRow {
            row: &mut state.rows[position],
            remaining: &mut self.remaining[0],
        })
    }

    /// Admits only the next real leaf while retaining the same owned envelope.
    pub(crate) fn replenish_one<D: Copy>(
        &mut self,
        state: &mut WorkView<'_, D>,
    ) -> Result<(), LedgerCause<D>> {
        if !self.active || self.faulted || self.lane != WorkLane::Producer || self.remaining != [0]
        {
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        state.validate_positions(self.positions)?;
        if !lane_is_open(state, self.lane) {
            state.header.integrity_fault = true;
            self.faulted = true;
            return Err(LedgerCause::InactiveLinearWorkPermit);
        }
        state.admit_observed_totals(self.positions, [1])?;
        self.remaining = [1];
        Ok(())
    }
}

fn lane_is_open<D>(state: &WorkView<'_, D>, lane: WorkLane) -> bool {
    state.header.open_envelopes != 0
        && match lane {
            WorkLane::Producer => state.header.producer_open,
            WorkLane::Internal => true,
        }
}

// Diagnostic closures only copy the addressed row's label; they never call user code.
pub(super) fn add_attempted<D>(
    value: u64,
    amount: u64,
    dimension: impl Fn() -> D + Copy,
) -> Result<u64, LedgerCause<D>> {
    value
        .checked_add(amount)
        .ok_or_else(|| LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: dimension(),
        })
}

pub(super) fn add_consumed<D>(
    value: u64,
    amount: u64,
    dimension: impl Fn() -> D + Copy,
) -> Result<u64, LedgerCause<D>> {
    value
        .checked_add(amount)
        .ok_or_else(|| LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: dimension(),
        })
}

pub(super) fn check_limit<D>(
    class: CounterClass,
    dimension: impl Fn() -> D + Copy,
    value: u64,
    limit: u64,
) -> Result<(), LedgerCause<D>> {
    if value > limit {
        return Err(LedgerCause::LimitExceeded {
            class,
            dimension: dimension(),
            value,
            limit,
        });
    }
    Ok(())
}

pub(super) fn check_effective<D: Copy>(
    dimension: impl Fn() -> D + Copy,
    consumed: u64,
    pending: u64,
    attempted: u64,
    limit: u64,
) -> Result<(), LedgerCause<D>> {
    let effective = add_consumed(consumed, pending, dimension)?;
    if effective > attempted {
        return Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: dimension(),
            consumed: effective,
            attempted,
        });
    }
    check_limit(CounterClass::Consumed, dimension, effective, limit)
}

pub(super) fn charge_attempted_entry<D: Copy>(
    row: &mut WorkEntry<D>,
    dimension: impl Fn() -> D + Copy,
    amount: u64,
) -> Result<(), LedgerCause<D>> {
    row.state.attempted = add_attempted(row.state.attempted, amount, dimension)?;
    check_limit(
        CounterClass::Attempted,
        dimension,
        row.state.attempted,
        row.policy.attempted_limit,
    )
}

pub(super) fn consume_observed_entry<D: Copy>(
    row: &mut WorkEntry<D>,
    dimension: impl Fn() -> D + Copy,
    amount: u64,
) -> Result<(), LedgerCause<D>> {
    let consumed = add_consumed(row.state.consumed, amount, dimension)?;
    if consumed > row.state.attempted {
        return Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: dimension(),
            consumed,
            attempted: row.state.attempted,
        });
    }
    row.state.consumed = consumed;
    check_effective(
        dimension,
        consumed,
        row.state.pending_consumed,
        row.state.attempted,
        row.policy.consumed_limit,
    )
}

/// The work prefix of the parent's joined validation, in the existing ledger precedence.
pub(in crate::ledger) fn validate_work_state<D: Copy>(
    dimension: D,
    policy: WorkPolicy,
    state: WorkDimensionState,
) -> Result<(), LedgerCause<D>> {
    let effective = add_consumed(state.consumed, state.pending_consumed, || dimension)?;
    if effective > state.attempted {
        return Err(LedgerCause::ConsumedExceedsAttempted {
            dimension,
            consumed: effective,
            attempted: state.attempted,
        });
    }
    check_limit(
        CounterClass::Attempted,
        || dimension,
        state.attempted,
        policy.attempted_limit,
    )?;
    check_limit(
        CounterClass::Consumed,
        || dimension,
        effective,
        policy.consumed_limit,
    )
}

/// Shared persistent ownership check. The aliasable adapter additionally checks borrow faults.
pub(in crate::ledger) fn check_quiescent<D>(
    rows: &[WorkEntry<D>],
    header: &WorkHeader,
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
    Ok(())
}
