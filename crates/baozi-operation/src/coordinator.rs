use crate::OperationOwner;
use crate::control::{
    CancellationOrigin, ControlCause, OperationControl, ProgressDecision, ProgressEvent,
    ProgressPhase, ProgressStorageError, ProgressUnit, ProgressViolation, deliver_progress,
    discard_untrusted_panic_payload,
};
use crate::ledger::{
    ExclusiveStorage, Ledger, LedgerCause, LedgerLimits, LedgerSnapshot, LedgerView,
    StoreResourceUsage,
};
use std::fmt;
use std::panic::catch_unwind;
use std::sync::Arc;
use std::time::Instant;

mod borrowed;
pub(crate) use borrowed::CoordinatorView;

/// The one final progress event delivered immediately before durable publication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalProgress<P, U> {
    phase: P,
    unit: U,
    total: u64,
}

impl<P: Copy, U: Copy> FinalProgress<P, U> {
    /// Defines the owner-specific final phase, work unit, and completed total.
    pub const fn new(phase: P, unit: U, total: u64) -> Self {
        Self { phase, unit, total }
    }

    /// Returns the owner-defined final progress phase.
    pub const fn phase(self) -> P {
        self.phase
    }

    /// Returns the owner-defined final progress unit.
    pub const fn unit(self) -> U {
        self.unit
    }

    /// Returns the completed total delivered as both `completed` and `total`.
    pub const fn total(self) -> u64 {
        self.total
    }
}

/// A failure at the final control-to-publication boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PublicationCause<D> {
    /// Final progress delivery or the last cancellation/deadline poll failed.
    Control(ControlCause),
    /// The pending transaction did not belong to this ledger or could not publish atomically.
    Ledger(LedgerCause<D>),
}

impl<D: fmt::Debug> fmt::Display for PublicationCause<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Control(cause) => write!(formatter, "publication control failed: {cause}"),
            Self::Ledger(cause) => write!(formatter, "publication ledger failed: {cause}"),
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for PublicationCause<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Control(cause) => Some(cause),
            Self::Ledger(cause) => Some(cause),
        }
    }
}

impl<D> From<ControlCause> for PublicationCause<D> {
    fn from(cause: ControlCause) -> Self {
        Self::Control(cause)
    }
}

impl<D> From<LedgerCause<D>> for PublicationCause<D> {
    fn from(cause: LedgerCause<D>) -> Self {
        Self::Ledger(cause)
    }
}

#[derive(Debug, Clone, Copy)]
struct ProgressState {
    completed: u64,
    total: Option<u64>,
    last_delivered: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProgressDelivery {
    Transient,
    Terminal,
}

struct ProgressRows<'a, PP, U> {
    rows: &'a mut Vec<((PP, U), ProgressState)>,
    retained_bytes: &'a mut u64,
}

impl<PP, U> ProgressRows<'_, PP, U> {
    fn reborrow(&mut self) -> ProgressRows<'_, PP, U> {
        ProgressRows {
            rows: self.rows,
            retained_bytes: self.retained_bytes,
        }
    }
}

impl<PP: Copy + Ord, U: Copy + Ord> ProgressRows<'_, PP, U> {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn find(&self, key: (PP, U)) -> Result<usize, usize> {
        self.rows
            .binary_search_by_key(&key, |(stored_key, _)| *stored_key)
    }
    fn get(&self, position: usize) -> Option<&ProgressState> {
        self.rows.get(position).map(|(_, state)| state)
    }
    fn set(&mut self, position: usize, key: (PP, U), state: ProgressState) {
        self.rows[position] = (key, state);
    }
    fn insert<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        storage: &mut ExclusiveStorage<'_, O, D>,
        position: usize,
        key: (PP, U),
        state: ProgressState,
        limit: usize,
    ) -> Result<(), ProgressStorageError> {
        let desired_capacity = self.len().saturating_add(1);
        if desired_capacity > limit {
            return Err(ProgressStorageError::StateLimitExceeded {
                value: desired_capacity,
                limit,
            });
        }
        storage
            .try_grow_progress(self.rows, desired_capacity, self.retained_bytes)
            .map_err(|cause| ProgressStorageError::Evidence { cause })?;
        self.rows.insert(position, (key, state));
        Ok(())
    }
}

#[derive(Default)]
struct ProgressDeliveryState {
    last_phase_order: Option<u32>,
    delivered_events: usize,
    delivered_bytes: usize,
    next_sequence: u64,
}

/// Poll-only control authority whose borrow is disjoint from the operation ledger.
///
/// Retained construction uses this private checkpoint while the same coordinator's ledger is
/// borrowed independently for accounting. It deliberately excludes progress, reservation, and
/// publication authority.
pub(crate) struct OperationPollCheckpoint<'a, PP, U> {
    control: &'a mut OperationControl<PP, U>,
    terminal: &'a mut Option<ControlCause>,
}

impl<PP, U> OperationPollCheckpoint<'_, PP, U> {
    pub(crate) fn recorded_control_cause(&self) -> Option<ControlCause> {
        self.terminal.clone()
    }

    pub(crate) fn poll(&mut self) -> Result<(), ControlCause> {
        poll_operation_control(self.control, self.terminal)
    }
}

/// Progress authority lent independently of the invocation-local work owner.
///
/// A producer can retain a borrowed work envelope while polling or reporting progress.
/// No callback runs while either accounting state is borrowed.
pub(crate) struct OperationProgressFields<'a, PP, U> {
    progress: ProgressRows<'a, PP, U>,
    delivery: &'a mut ProgressDeliveryState,
}

impl<PP, U> OperationProgressFields<'_, PP, U>
where
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(crate) fn report_progress<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        poll: &mut OperationPollCheckpoint<'_, PP, U>,
        storage: &mut ExclusiveStorage<'_, O, D>,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
    ) -> Result<(), ControlCause> {
        self.report_progress_with_delivery(
            poll,
            storage,
            phase,
            unit,
            completed,
            total,
            ProgressDelivery::Transient,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "progress attributes and its temporary storage authority remain explicit at this boundary"
    )]
    fn report_progress_with_delivery<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        poll: &mut OperationPollCheckpoint<'_, PP, U>,
        storage: &mut ExclusiveStorage<'_, O, D>,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
        delivery: ProgressDelivery,
    ) -> Result<(), ControlCause> {
        poll.poll()?;
        if poll.control.observer.is_none() {
            return Ok(());
        }
        if total.is_some_and(|total| completed > total) {
            return self.fail(
                poll,
                ControlCause::InvalidProgress {
                    violation: ProgressViolation::CompletedExceededTotal,
                },
            );
        }
        if self
            .delivery
            .last_phase_order
            .is_some_and(|last| phase.order() < last)
        {
            return self.fail(
                poll,
                ControlCause::InvalidProgress {
                    violation: ProgressViolation::PhaseRegressed,
                },
            );
        }

        let key = (phase, unit);
        let progress_position = self.progress.find(key);
        let previous = progress_position
            .ok()
            .and_then(|position| self.progress.get(position))
            .copied();
        let unchanged = previous
            .is_some_and(|previous| previous.completed == completed && previous.total == total);
        if let Some(previous) = previous {
            if completed < previous.completed {
                return self.fail(
                    poll,
                    ControlCause::InvalidProgress {
                        violation: ProgressViolation::CompletedRegressed,
                    },
                );
            }
            if matches!((previous.total, total), (Some(old), Some(new)) if new < old)
                || matches!((previous.total, total), (Some(_), None))
            {
                return self.fail(
                    poll,
                    ControlCause::InvalidProgress {
                        violation: ProgressViolation::TotalRegressed,
                    },
                );
            }
        }

        let previous_delivery = previous.and_then(|state| state.last_delivered);
        let should_deliver = match delivery {
            ProgressDelivery::Transient => {
                !unchanged
                    && previous_delivery.is_none_or(|previous| {
                        completed.saturating_sub(previous)
                            >= poll.control.progress_limits.min_work_delta()
                            || total == Some(completed)
                    })
            }
            ProgressDelivery::Terminal => true,
        };
        let progress_state = ProgressState {
            completed,
            total,
            last_delivered: previous_delivery,
        };
        let progress_position = match progress_position {
            Ok(position) => {
                self.progress.set(position, key, progress_state);
                Some(position)
            }
            Err(_) if delivery == ProgressDelivery::Terminal => None,
            Err(position) => {
                if let Err(cause) = self.progress.insert(
                    storage,
                    position,
                    key,
                    progress_state,
                    poll.control.progress_limits.max_states(),
                ) {
                    return self.fail(poll, ControlCause::ProgressStorage { cause });
                }
                Some(position)
            }
        };
        self.delivery.last_phase_order = Some(phase.order());

        if !should_deliver {
            return Ok(());
        }
        let encoded_bytes = match delivery {
            ProgressDelivery::Transient => {
                if self.delivery.delivered_events >= poll.control.progress_limits.max_events() {
                    return Ok(());
                }
                let encoded_bytes = estimated_event_bytes(phase, unit);
                if self.delivery.delivered_bytes.saturating_add(encoded_bytes)
                    > poll.control.progress_limits.max_encoded_bytes()
                {
                    return Ok(());
                }
                Some(encoded_bytes)
            }
            ProgressDelivery::Terminal => None,
        };

        let event = ProgressEvent::new(phase, unit, completed, total, self.delivery.next_sequence);
        let decision = match deliver_progress(poll.control, event) {
            Ok(decision) => decision,
            Err(cause) => return self.fail(poll, cause),
        };

        if let Some(encoded_bytes) = encoded_bytes {
            self.delivery.delivered_events = self.delivery.delivered_events.saturating_add(1);
            self.delivery.delivered_bytes =
                self.delivery.delivered_bytes.saturating_add(encoded_bytes);
        }
        self.delivery.next_sequence = self.delivery.next_sequence.saturating_add(1);
        if let Some(position) = progress_position {
            self.progress.set(
                position,
                key,
                ProgressState {
                    last_delivered: Some(completed),
                    ..progress_state
                },
            );
        }
        if decision == ProgressDecision::Cancel {
            return self.fail(
                poll,
                ControlCause::Cancelled {
                    origin: CancellationOrigin::Observer,
                },
            );
        }
        Ok(())
    }

    fn fail(
        &mut self,
        poll: &mut OperationPollCheckpoint<'_, PP, U>,
        cause: ControlCause,
    ) -> Result<(), ControlCause> {
        *poll.terminal = Some(cause.clone());
        Err(cause)
    }
}

pub(crate) struct CoordinatorControlState<PP, U> {
    control: OperationControl<PP, U>,
    terminal: Option<ControlCause>,
    delivery: ProgressDeliveryState,
}

impl<PP: ProgressPhase, U: ProgressUnit> CoordinatorControlState<PP, U> {
    fn new(control: OperationControl<PP, U>) -> Self {
        Self {
            control,
            terminal: None,
            delivery: ProgressDeliveryState::default(),
        }
    }

    fn recorded_control_cause(&self) -> Option<ControlCause> {
        self.terminal.clone()
    }

    fn poll(&mut self) -> Result<(), ControlCause> {
        poll_operation_control(&mut self.control, &mut self.terminal)
    }

    fn split_progress<'a>(
        &'a mut self,
        progress: ProgressRows<'a, PP, U>,
    ) -> (
        OperationPollCheckpoint<'a, PP, U>,
        OperationProgressFields<'a, PP, U>,
    ) {
        (
            OperationPollCheckpoint {
                control: &mut self.control,
                terminal: &mut self.terminal,
            },
            OperationProgressFields {
                progress,
                delivery: &mut self.delivery,
            },
        )
    }

    fn try_prepare_terminal_control<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        ledger: &mut LedgerView<'_, O, D>,
        rows: ProgressRows<'_, PP, U>,
        final_progress: FinalProgress<PP, U>,
    ) -> Result<(), PublicationCause<D>> {
        let delivery = match ledger.seal_ordinary_work() {
            Ok(()) => {
                let (mut poll, mut progress) = self.split_progress(rows);
                progress
                    .report_progress_with_delivery(
                        &mut poll,
                        &mut ledger.storage_view(),
                        final_progress.phase,
                        final_progress.unit,
                        final_progress.total,
                        Some(final_progress.total),
                        ProgressDelivery::Terminal,
                    )
                    .and_then(|()| poll.poll())
                    .map_err(PublicationCause::Control)
            }
            Err(cause) => Err(PublicationCause::Ledger(cause)),
        };
        let disposal = self
            .dispose_control_owners()
            .map_err(PublicationCause::Control);
        delivery.and(disposal)
    }

    fn dispose_control_owners(&mut self) -> Result<(), ControlCause> {
        if let Err(cause) = self.control.dispose_extensions() {
            if self.terminal.is_none() {
                self.terminal = Some(cause.clone());
            }
            return Err(cause);
        }
        Ok(())
    }

    fn close_for_terminal_extraction<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        ledger: &mut LedgerView<'_, O, D>,
    ) -> Result<(), PublicationCause<D>> {
        let seal = ledger.seal_ordinary_work();
        let disposal = self.dispose_control_owners();
        let close = if seal.is_ok() {
            ledger.close_work()
        } else {
            Ok(())
        };
        seal?;
        disposal?;
        close?;
        Ok(())
    }
}

/// Serializes control and owns the original dense numerical ledger.
pub(crate) struct OperationCoordinator<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug,
{
    control_state: CoordinatorControlState<PP, U>,
    ledger: Ledger<O, D>,
    progress: Vec<((PP, U), ProgressState)>,
    progress_evidence_bytes: u64,
}

impl<O, PP, U, D> OperationCoordinator<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug,
{
    /// Creates one coordinator with the owning product's ordered numerical rows.
    pub fn try_new(
        control: OperationControl<PP, U>,
        ledger_limits: LedgerLimits<D>,
    ) -> Result<Self, LedgerCause<D>> {
        let ledger = Ledger::try_new(ledger_limits)?;
        Ok(Self {
            control_state: CoordinatorControlState::new(control),
            ledger,
            progress: Vec::new(),
            progress_evidence_bytes: 0,
        })
    }

    pub(crate) fn view(&mut self) -> CoordinatorView<'_, O, PP, U, D> {
        CoordinatorView::new(
            &mut self.control_state,
            self.ledger.view(),
            ProgressRows {
                rows: &mut self.progress,
                retained_bytes: &mut self.progress_evidence_bytes,
            },
        )
    }

    /// Reads the original cold control cause without polling or changing control state.
    pub(crate) fn recorded_control_cause(&self) -> Option<ControlCause> {
        self.control_state.recorded_control_cause()
    }

    /// Polls cancellation and deadline state.
    pub fn poll(&mut self) -> Result<(), ControlCause> {
        self.control_state.poll()
    }

    pub(crate) fn retained_ledger(&self) -> &Ledger<O, D> {
        &self.ledger
    }

    pub(crate) fn retained_ledger_mut(&mut self) -> &mut Ledger<O, D> {
        &mut self.ledger
    }

    pub(crate) fn take_terminal_snapshot(
        &mut self,
    ) -> Result<(LedgerSnapshot, Option<LedgerCause<D>>), LedgerCause<D>> {
        let actual_progress_bytes = crate::ledger::capacity_bytes(&self.progress).ok();
        let progress_covered = actual_progress_bytes == Some(self.progress_evidence_bytes);
        let (snapshot, cause) = self.ledger.take_terminal_snapshot(
            actual_progress_bytes.unwrap_or(self.progress_evidence_bytes),
        )?;
        if !progress_covered {
            return Ok((
                snapshot,
                cause.or(Some(LedgerCause::FinalSnapshotShapeMismatch)),
            ));
        }
        Ok((snapshot, cause))
    }

    pub(crate) fn take_terminal_resource_usage(
        &self,
        work_dimension: usize,
        scratch_dimension: usize,
    ) -> Result<(StoreResourceUsage, Option<LedgerCause<D>>), LedgerCause<D>> {
        let actual_progress_bytes = crate::ledger::capacity_bytes(&self.progress).ok();
        let progress_covered = actual_progress_bytes == Some(self.progress_evidence_bytes);
        let (usage, cause) = self.ledger.take_terminal_resource_usage(
            actual_progress_bytes.unwrap_or(self.progress_evidence_bytes),
            work_dimension,
            scratch_dimension,
        )?;
        if !progress_covered {
            return Ok((
                usage,
                cause.or(Some(LedgerCause::FinalSnapshotShapeMismatch)),
            ));
        }
        Ok((usage, cause))
    }

    #[cfg(test)]
    pub(crate) fn known_administrative_bytes(&self) -> Option<u64> {
        let progress_bytes = crate::ledger::capacity_bytes(&self.progress).ok()?;
        if progress_bytes != self.progress_evidence_bytes {
            return None;
        }
        self.ledger.known_administrative_bytes(progress_bytes)
    }
}

#[inline(always)]
pub(crate) fn poll_operation_control<PP, U>(
    control: &mut OperationControl<PP, U>,
    terminal: &mut Option<ControlCause>,
) -> Result<(), ControlCause> {
    if let Some(cause) = terminal.clone() {
        return Err(cause);
    }
    if let Some(cause) = control.disposal_failure().cloned() {
        return fail_operation_control(terminal, cause);
    }
    let cancellation = control
        .cancellation
        .as_ref()
        .and_then(|cancellation| cancellation.as_ref())
        .map(Arc::clone);
    let cancelled = catch_unwind(move || cancellation.is_some_and(|signal| signal.is_cancelled()));
    let cancelled = match cancelled {
        Ok(cancelled) => cancelled,
        Err(payload) => {
            control.discard_cancellation();
            discard_untrusted_panic_payload(payload);
            return fail_operation_control(terminal, ControlCause::CancellationSignalPanicked);
        }
    };
    if cancelled {
        return fail_operation_control(
            terminal,
            ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            },
        );
    }
    if control
        .deadline
        .is_some_and(|deadline| Instant::now() >= deadline)
    {
        return fail_operation_control(terminal, ControlCause::DeadlineExceeded);
    }
    Ok(())
}

fn fail_operation_control(
    terminal: &mut Option<ControlCause>,
    cause: ControlCause,
) -> Result<(), ControlCause> {
    *terminal = Some(cause.clone());
    Err(cause)
}

fn estimated_event_bytes<P: ProgressPhase, U: ProgressUnit>(phase: P, unit: U) -> usize {
    phase
        .stable_id()
        .len()
        .saturating_add(unit.stable_id().len())
        .saturating_add(32)
}

#[cfg(test)]
mod tests;
