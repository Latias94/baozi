use crate::OperationOwner;
use crate::control::{
    CancellationOrigin, ControlCause, OperationControl, OperationPollControl, OwnedExtension,
    ProgressDecision, ProgressDeliveryLimits, ProgressEvent, ProgressObserver, ProgressPhase,
    ProgressStorageError, ProgressUnit, ProgressViolation, deliver_progress,
};
use crate::ledger::{ExclusiveStorage, Ledger, LedgerCause, LedgerLimits, LedgerView};
use std::fmt;

mod borrowed;
pub(crate) use borrowed::CoordinatorView;

#[cfg(test)]
mod tests;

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

struct ProgressRows<PP, U> {
    rows: Vec<((PP, U), ProgressState)>,
}

impl<PP: Copy + Ord, U: Copy + Ord> ProgressRows<PP, U> {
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
        let desired_capacity = self.rows.len().saturating_add(1);
        if desired_capacity > limit {
            return Err(ProgressStorageError::StateLimitExceeded {
                value: desired_capacity,
                limit,
            });
        }
        storage
            .try_grow_progress(&mut self.rows, desired_capacity)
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

/// Progress authority lent independently of the invocation-local work owner.
///
/// A producer can retain a borrowed work envelope while polling or reporting progress.
/// No callback runs while either accounting state is borrowed.
pub(crate) struct OperationProgressFields<'a, PP, U> {
    progress: &'a mut ProgressRows<PP, U>,
    delivery: &'a mut ProgressDeliveryState,
    observer: &'a mut Option<OwnedExtension<Box<dyn ProgressObserver<PP, U>>>>,
    limits: ProgressDeliveryLimits,
}

impl<PP, U> OperationProgressFields<'_, PP, U>
where
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(crate) fn report_progress<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        poll: &mut OperationPollControl,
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
        poll: &mut OperationPollControl,
        storage: &mut ExclusiveStorage<'_, O, D>,
        phase: PP,
        unit: U,
        completed: u64,
        total: Option<u64>,
        delivery: ProgressDelivery,
    ) -> Result<(), ControlCause> {
        poll.poll()?;
        if self.observer.is_none() {
            return Ok(());
        }
        if total.is_some_and(|total| completed > total) {
            return poll.reject(ControlCause::InvalidProgress {
                violation: ProgressViolation::CompletedExceededTotal,
            });
        }
        if self
            .delivery
            .last_phase_order
            .is_some_and(|last| phase.order() < last)
        {
            return poll.reject(ControlCause::InvalidProgress {
                violation: ProgressViolation::PhaseRegressed,
            });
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
                return poll.reject(ControlCause::InvalidProgress {
                    violation: ProgressViolation::CompletedRegressed,
                });
            }
            if matches!((previous.total, total), (Some(old), Some(new)) if new < old)
                || matches!((previous.total, total), (Some(_), None))
            {
                return poll.reject(ControlCause::InvalidProgress {
                    violation: ProgressViolation::TotalRegressed,
                });
            }
        }

        let previous_delivery = previous.and_then(|state| state.last_delivered);
        let should_deliver = match delivery {
            ProgressDelivery::Transient => {
                !unchanged
                    && previous_delivery.is_none_or(|previous| {
                        completed.saturating_sub(previous) >= self.limits.min_work_delta()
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
                    self.limits.max_states(),
                ) {
                    return poll.reject(ControlCause::ProgressStorage { cause });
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
                if self.delivery.delivered_events >= self.limits.max_events() {
                    return Ok(());
                }
                let encoded_bytes = estimated_event_bytes(phase, unit);
                if self.delivery.delivered_bytes.saturating_add(encoded_bytes)
                    > self.limits.max_encoded_bytes()
                {
                    return Ok(());
                }
                Some(encoded_bytes)
            }
            ProgressDelivery::Terminal => None,
        };

        let event = ProgressEvent::new(phase, unit, completed, total, self.delivery.next_sequence);
        let decision = match deliver_progress(self.observer, event) {
            Ok(decision) => decision,
            Err(cause) => return poll.reject(cause),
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
            return poll.reject(ControlCause::Cancelled {
                origin: CancellationOrigin::Observer,
            });
        }
        Ok(())
    }
}

pub(crate) struct CoordinatorControlState<PP, U> {
    control: OperationControl<PP, U>,
    delivery: ProgressDeliveryState,
}

impl<PP: ProgressPhase, U: ProgressUnit> CoordinatorControlState<PP, U> {
    fn new(mut control: OperationControl<PP, U>) -> Self {
        control.poll.begin_invocation();
        Self {
            control,
            delivery: ProgressDeliveryState::default(),
        }
    }

    fn recorded_control_cause(&self) -> Option<ControlCause> {
        self.control.poll.recorded_control_cause()
    }

    fn poll(&mut self) -> Result<(), ControlCause> {
        self.control.poll.poll()
    }

    fn split_progress<'a>(
        &'a mut self,
        progress: &'a mut ProgressRows<PP, U>,
    ) -> (
        &'a mut OperationPollControl,
        OperationProgressFields<'a, PP, U>,
    ) {
        (
            &mut self.control.poll,
            OperationProgressFields {
                progress,
                delivery: &mut self.delivery,
                observer: &mut self.control.observer,
                limits: self.control.progress_limits,
            },
        )
    }

    fn try_prepare_terminal_control<O: OperationOwner, D: Copy + fmt::Debug>(
        &mut self,
        ledger: &mut LedgerView<'_, O, D>,
        rows: &mut ProgressRows<PP, U>,
        final_progress: FinalProgress<PP, U>,
    ) -> Result<(), ControlCause> {
        let delivery = {
            let (poll, mut progress) = self.split_progress(rows);
            progress
                .report_progress_with_delivery(
                    poll,
                    &mut ledger.storage_view(),
                    final_progress.phase,
                    final_progress.unit,
                    final_progress.total,
                    Some(final_progress.total),
                    ProgressDelivery::Terminal,
                )
                .and_then(|()| poll.poll())
        };
        let disposal = self.control.dispose_extensions();
        delivery.and(disposal)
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
    progress: ProgressRows<PP, U>,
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
            progress: ProgressRows { rows: Vec::new() },
        })
    }

    pub(crate) fn view(&mut self) -> CoordinatorView<'_, O, PP, U, D> {
        CoordinatorView::new(
            &mut self.control_state,
            self.ledger.view(),
            &mut self.progress,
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

    #[cfg(test)]
    pub(crate) fn known_administrative_bytes(&self) -> Option<u64> {
        let progress_bytes = crate::ledger::capacity_bytes(&self.progress.rows).ok()?;
        self.ledger.known_administrative_bytes(progress_bytes)
    }
}

fn estimated_event_bytes<P: ProgressPhase, U: ProgressUnit>(phase: P, unit: U) -> usize {
    phase
        .stable_id()
        .len()
        .saturating_add(unit.stable_id().len())
        .saturating_add(32)
}
