//! Work arithmetic over the invocation's exclusively borrowed rows.
//! Batch transactions retain their caller/row ordering; observed hosts own local work loans.

use super::{CounterClass, LedgerCause, WorkDimensionState, WorkEntry, WorkHeader, WorkPolicy};

pub(crate) struct WorkView<'a, D> {
    pub(in crate::ledger) rows: &'a mut [WorkEntry<D>],
    pub(in crate::ledger) header: &'a mut WorkHeader,
}

pub(crate) struct WorkReadView<'a, D> {
    pub(in crate::ledger) rows: &'a [WorkEntry<D>],
    pub(in crate::ledger) header: &'a WorkHeader,
}

impl<D> WorkReadView<'_, D> {
    pub(in crate::ledger) fn ensure_active(&self) -> Result<(), LedgerCause<D>> {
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
}

impl<D> WorkView<'_, D> {
    pub(in crate::ledger) fn as_read(&self) -> WorkReadView<'_, D> {
        WorkReadView {
            rows: self.rows,
            header: self.header,
        }
    }

    #[cfg(test)]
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

    /// Completes the event host's pending unit on its original exclusively held row.
    /// Admission already established representability and attempted headroom. The host can
    /// only change policy meanwhile; failed tightening still requires a post-write limit check.
    pub(crate) fn complete_admitted_one(&mut self, position: usize) -> Result<(), LedgerCause<D>> {
        let row = &mut self.rows[position];
        row.state.consumed += 1;
        check_limit(
            CounterClass::Consumed,
            || row.dimension,
            row.state.consumed,
            row.policy.consumed_limit,
        )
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

    /// Admits a synchronous host's entire envelope before lending its actual completed counter.
    /// The exclusive loan prevents policy or competing work changes until the host returns it.
    pub(crate) fn admit_observed(
        &mut self,
        position: usize,
        amount: u64,
    ) -> Result<ObservedWork<'_>, LedgerCause<D>> {
        self.validate_positions([position])?;
        let row = &mut self.rows[position];
        let dimension = || row.dimension;
        // Both projections must be representable before even non-refundable attempts change.
        let attempted = add_attempted(row.state.attempted, amount, dimension)?;
        let effective = add_consumed(row.state.consumed, amount, dimension)?;
        let attempted_failure = check_limit(
            CounterClass::Attempted,
            dimension,
            attempted,
            row.policy.attempted_limit,
        )
        .err();
        let consumed_failure =
            check_effective(dimension, effective, attempted, row.policy.consumed_limit).err();
        row.state.attempted = attempted;
        if let Some(cause) = attempted_failure.or(consumed_failure) {
            return Err(cause);
        }
        Ok(ObservedWork {
            consumed: &mut row.state.consumed,
            remaining: amount,
        })
    }
}

/// A host-local suffix over its exclusively borrowed completed counter.
/// Dropping the suffix neither refunds attempts nor claims completion.
pub(crate) struct ObservedWork<'loan> {
    consumed: &'loan mut u64,
    remaining: u64,
}

impl ObservedWork<'_> {
    pub(crate) fn remaining(&self) -> u64 {
        self.remaining
    }

    /// Completes the returned prefix after its host checked this amount against the envelope.
    pub(crate) fn complete_units(&mut self, amount: u64) {
        *self.consumed += amount;
        self.remaining -= amount;
    }

    pub(crate) fn complete_all(&mut self) {
        *self.consumed += self.remaining;
        self.remaining = 0;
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

pub(super) fn check_active_mode<D>(header: &WorkHeader) -> Result<(), LedgerCause<D>> {
    match header.mode {
        super::WorkMode::Ordinary => Ok(()),
        super::WorkMode::Closed => Err(LedgerCause::PublicationAlreadyCompleted),
        super::WorkMode::OrdinarySealed => Err(LedgerCause::PublicationAlreadyPending),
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
    attempted: u64,
    limit: u64,
) -> Result<(), LedgerCause<D>> {
    if consumed > attempted {
        return Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: dimension(),
            consumed,
            attempted,
        });
    }
    check_limit(CounterClass::Consumed, dimension, consumed, limit)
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
    check_limit(
        CounterClass::Consumed,
        dimension,
        consumed,
        row.policy.consumed_limit,
    )
}

/// Joint policy validation includes only the addressed event host's local outstanding work.
pub(in crate::ledger) fn validate_work_state<D: Copy>(
    dimension: D,
    policy: WorkPolicy,
    state: WorkDimensionState,
    outstanding: u64,
) -> Result<(), LedgerCause<D>> {
    let effective = add_consumed(state.consumed, outstanding, || dimension)?;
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
