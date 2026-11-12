use std::cell::Cell;

use super::kernel::check_effective;
use super::*;

fn owner<const N: usize>(policies: [(u8, u64, u64); N]) -> WorkState<u8> {
    WorkState::new(
        policies
            .into_iter()
            .map(|(dimension, attempted_limit, consumed_limit)| WorkEntry {
                dimension,
                policy: WorkPolicy {
                    attempted_limit,
                    consumed_limit,
                },
                state: WorkDimensionState::default(),
            })
            .collect(),
    )
}

fn counters<const N: usize>(state: &WorkState<u8>) -> [(u64, u64, u64); N] {
    row_counters(&state.rows)
}

fn row_counters<const N: usize>(rows: &[WorkEntry<u8>]) -> [(u64, u64, u64); N] {
    assert_eq!(rows.len(), N);
    std::array::from_fn(|index| {
        let row = rows[index].state;
        (row.attempted, row.consumed, row.pending_consumed)
    })
}

#[test]
fn direct_admission_keeps_duplicate_caller_order_without_claiming_completion() {
    let mut work = owner([(1, 4, 4), (2, 8, 8)]);
    assert!(matches!(
        work.view().charge_attempted([0, 0, 1], [2, 3, 1]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 5,
            limit: 4
        }),
    ));
    assert_eq!(counters::<2>(&work), [(5, 0, 0), (0, 0, 0)]);
}

#[test]
fn direct_admission_checks_all_positions_before_mutating_work() {
    let mut work = owner([(1, 8, 8), (2, 8, 8)]);
    assert_eq!(
        work.view().charge_attempted([0, 2], [1, 1]),
        Err(LedgerCause::UnknownPosition { position: 2 })
    );
    assert_eq!(counters::<2>(&work), [(0, 0, 0); 2]);
    assert_eq!(
        work.view().complete_observed([0, usize::MAX], [1, 1]),
        Err(LedgerCause::UnknownPosition {
            position: usize::MAX
        })
    );
    assert_eq!(
        work.view().charge_observed([0, 2], [1, 1]),
        Err(LedgerCause::UnknownPosition { position: 2 })
    );
    assert_eq!(
        work.view().complete_direct([0, 2], [1, 1]),
        Err(LedgerCause::UnknownPosition { position: 2 })
    );
    assert!(matches!(
        work.view()
            .admit_observed([0, 2], [1, 1], WorkLane::Producer),
        Err(LedgerCause::UnknownPosition { position: 2 })
    ));
    assert_eq!(counters::<2>(&work), [(0, 0, 0); 2]);
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn construction_transfers_existing_rows_and_preserves_capacity() {
    let mut rows = Vec::with_capacity(5);
    rows.push(WorkEntry {
        dimension: 37_u8,
        policy: WorkPolicy {
            attempted_limit: 10,
            consumed_limit: 10,
        },
        state: WorkDimensionState::default(),
    });
    let pointer = rows.as_ptr();
    let capacity = rows.capacity();
    let work = WorkState::new(rows);
    assert_eq!(work.rows.as_ptr(), pointer);
    assert_eq!(work.rows.capacity(), capacity);
    assert_eq!(work.as_read().rows[0].dimension, 37);
    work.check_integrity().unwrap();
}

#[test]
fn moving_state_preserves_exact_rows_and_outstanding_ownership() {
    let mut work = owner([(1, 20, 20)]);
    let rows_pointer = work.rows.as_ptr();
    {
        let positions = [0];
        let mut view = work.view();
        let mut frame = view
            .admit_observed(positions, [5], WorkLane::Producer)
            .unwrap();
        assert!(matches!(
            frame.complete_batch_with_outcome(&mut view, [2]),
            LinearWorkCompletion::Completed
        ));
        assert_eq!(frame.remaining, [3]);
        assert!(frame.active);
    }
    let state = work;
    assert_eq!(state.rows.as_ptr(), rows_pointer);
    assert_eq!(
        state.rows[0].state,
        WorkDimensionState {
            attempted: 5,
            consumed: 2,
            pending_consumed: 3,
        }
    );
    assert_eq!(state.header.open_envelopes, 1);
    assert!(state.header.producer_open);
}

#[test]
fn validation_checks_all_positions_in_caller_order_before_mode() {
    let mut work = owner([(37, 10, 10)]);
    for mode in [WorkMode::OrdinarySealed, WorkMode::Closed] {
        work.header.mode = mode;
        assert_eq!(
            work.view().validate_positions([3, 2]),
            Err(LedgerCause::UnknownPosition { position: 3 })
        );
        let expected = if mode == WorkMode::Closed {
            LedgerCause::PublicationAlreadyCompleted
        } else {
            LedgerCause::PublicationAlreadyPending
        };
        assert_eq!(work.view().validate_positions([0]), Err(expected));
        assert_eq!(counters(&work), [(0, 0, 0)]);
    }
}

#[test]
fn attempted_stops_in_caller_order_and_keeps_representable_limit_failure() {
    let mut work = owner([(1, 10, 10), (2, 5, 5)]);
    let positions = [1, 0, 1, 0];
    assert_eq!(
        work.view().charge_attempted(positions, [2, 4, 4, 3]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 2,
            value: 6,
            limit: 5,
        })
    );
    assert_eq!(counters(&work), [(4, 0, 0), (6, 0, 0)]);
}

#[test]
fn attempted_overflow_keeps_last_valid_value_and_earlier_entries() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    work.rows[1].state.attempted = u64::MAX - 1;
    let positions = [0, 1];
    assert_eq!(
        work.view().charge_attempted(positions, [3, 2]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 2
        })
    );
    assert_eq!(counters(&work), [(3, 0, 0), (u64::MAX - 1, 0, 0)]);
}

#[test]
fn direct_completion_orders_actual_positions_and_commits_duplicates_atomically() {
    let mut work = owner([(1, 20, 1), (2, 20, 0)]);
    let positions = [1, 0, 1];
    work.view().charge_attempted(positions, [3, 4, 2]).unwrap();
    assert_eq!(
        work.view().complete_direct(positions, [2, 2, 1]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 2,
            limit: 1,
        })
    );
    assert_eq!(counters(&work), [(4, 0, 0), (5, 0, 0)]);
    work.rows[0].policy.consumed_limit = 20;
    work.rows[1].policy.consumed_limit = 20;
    work.view().complete_direct(positions, [2, 2, 1]).unwrap();
    assert_eq!(counters(&work), [(4, 2, 0), (5, 3, 0)]);
}

#[test]
fn direct_completion_accounts_for_other_frames_pending_capacity() {
    let mut work = owner([(1, 10, 10)]);
    let mut frame = {
        let positions = [0];
        let mut view = work.view();
        view.admit_observed(positions, [4], WorkLane::Producer)
            .unwrap()
    };
    let positions = [0];
    work.view().charge_attempted(positions, [2]).unwrap();
    assert_eq!(
        work.view().complete_direct(positions, [3]),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 1,
            consumed: 7,
            attempted: 6,
        })
    );
    assert_eq!(counters(&work), [(6, 0, 4)]);
    work.view().complete_direct(positions, [2]).unwrap();
    {
        let mut view = work.view();
        assert!(matches!(
            frame.complete_batch_with_outcome(&mut view, [4]),
            LinearWorkCompletion::Completed
        ));
        assert_eq!(row_counters(view.rows), [(6, 6, 0)]);
        frame.resolve(&mut view, false).unwrap();
    }
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn direct_overflow_in_later_dimension_leaves_entire_consumed_group_unchanged() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    work.rows[0].state.attempted = 2;
    work.rows[1].state = WorkDimensionState {
        attempted: u64::MAX,
        consumed: u64::MAX,
        pending_consumed: 0,
    };
    let positions = [1, 0];
    assert_eq!(
        work.view().complete_direct(positions, [1, 2]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 2
        })
    );
    assert_eq!(counters(&work), [(2, 0, 0), (u64::MAX, u64::MAX, 0)]);
}

#[test]
fn direct_preserves_earlier_row_limit_before_later_duplicate_overflow() {
    let mut work = owner([(90, 1, 1), (10, u64::MAX, u64::MAX)]);
    work.rows[0].state.attempted = 2;
    work.rows[1].state.attempted = u64::MAX;
    assert_eq!(
        work.view().complete_direct([1, 0, 1], [u64::MAX, 2, 1]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 90,
            value: 2,
            limit: 1,
        })
    );
    assert_eq!(counters(&work), [(2, 0, 0), (u64::MAX, 0, 0)]);
}

#[test]
fn ordered_observation_keeps_prior_pairs_and_the_failing_physical_prefix() {
    let mut work = owner([(1, 10, 10), (2, 10, 2)]);
    let positions = [0, 1, 0];
    assert_eq!(
        work.view().charge_observed(positions, [3, 4, 5]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 2,
            value: 4,
            limit: 2
        })
    );
    assert_eq!(counters(&work), [(3, 3, 0), (4, 4, 0)]);
}

#[test]
fn ordered_observation_stops_before_consumed_on_attempted_limit_failure() {
    let mut work = owner([(1, 10, 10), (2, 2, 2)]);
    let positions = [0, 1];
    assert_eq!(
        work.view().charge_observed(positions, [3, 4]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 2,
            value: 4,
            limit: 2
        })
    );
    assert_eq!(counters(&work), [(3, 3, 0), (4, 0, 0)]);
}

#[test]
fn consumed_observation_uses_caller_order_without_debiting_attempts() {
    let mut work = owner([(1, 10, 10), (2, 10, 10)]);
    let attempted = [0, 1];
    work.view().charge_attempted(attempted, [3, 4]).unwrap();
    let positions = [1, 0, 1];
    assert_eq!(
        work.view().complete_observed(positions, [2, 2, 3]),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 2,
            consumed: 5,
            attempted: 4
        })
    );
    assert_eq!(counters(&work), [(3, 2, 0), (4, 2, 0)]);
}

#[test]
fn consumed_observation_retains_physical_prefix_on_pending_projection_failure() {
    let mut work = owner([(1, 10, 10)]);
    let mut frame = {
        let positions = [0];
        let mut view = work.view();
        view.admit_observed(positions, [4], WorkLane::Producer)
            .unwrap()
    };
    let positions = [0];
    assert_eq!(
        work.view().complete_observed(positions, [1]),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 1,
            consumed: 5,
            attempted: 4
        })
    );
    assert_eq!(counters(&work), [(4, 1, 4)]);
    frame.resolve(&mut work.view(), false).unwrap();
    assert_eq!(counters(&work), [(4, 1, 0)]);
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn consumed_observation_retains_limit_failure_but_not_unrepresentable_increment() {
    let mut work = owner([(1, u64::MAX, 2)]);
    let positions = [0];
    work.view().charge_attempted(positions, [u64::MAX]).unwrap();
    assert_eq!(
        work.view().complete_observed(positions, [3]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 3,
            limit: 2,
        })
    );
    assert_eq!(counters(&work), [(u64::MAX, 3, 0)]);
    assert_eq!(
        work.view().complete_observed(positions, [u64::MAX]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 1
        })
    );
    assert_eq!(counters(&work), [(u64::MAX, 3, 0)]);
}

#[test]
fn consumed_observation_stores_representable_prefix_before_effective_overflow() {
    let mut work = owner([(1, u64::MAX, u64::MAX)]);
    work.rows[0].state = WorkDimensionState {
        attempted: u64::MAX,
        consumed: u64::MAX - 1,
        pending_consumed: 2,
    };
    let positions = [0];
    assert_eq!(
        work.view().complete_observed(positions, [1]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 1
        })
    );
    assert_eq!(counters(&work), [(u64::MAX, u64::MAX, 2)]);
}

#[test]
fn repeated_duplicate_admission_uses_cumulative_rows_and_current_limits() {
    let mut work = owner([(1, 11, 11), (2, 20, 20)]);
    for _ in 0..3 {
        let mut view = work.view();
        let mut frame = view
            .admit_observed([1, 0, 0], [2, 2, 1], WorkLane::Internal)
            .unwrap();
        frame
            .complete_batch_with_outcome(&mut view, [2, 2, 1])
            .into_result()
            .unwrap();
        frame.resolve(&mut view, false).unwrap();
    }
    assert_eq!(counters(&work), [(9, 9, 0), (6, 6, 0)]);
    assert!(matches!(
        work.view()
            .admit_observed([1, 0, 0], [2, 2, 1], WorkLane::Internal),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 12,
            limit: 11,
        })
    ));
    assert_eq!(counters(&work), [(12, 9, 0), (8, 6, 0)]);
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn admission_uses_current_pending_and_current_policy() {
    let mut work = owner([(1, 20, 20)]);
    let mut frame = work
        .view()
        .admit_observed([0], [4], WorkLane::Internal)
        .unwrap();
    work.rows[0].policy.consumed_limit = 7;
    assert!(matches!(
        work.view()
            .admit_observed([0, 0], [2, 2], WorkLane::Internal),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 8,
            limit: 7,
        })
    ));
    assert_eq!(counters(&work), [(8, 0, 4)]);
    assert_eq!(work.header.open_envelopes, 1);
    frame.resolve(&mut work.view(), false).unwrap();
    assert_eq!(counters(&work), [(8, 0, 0)]);
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn admission_keeps_every_representable_attempt_and_prefers_attempted_failure() {
    let mut work = owner([(1, 20, 0), (2, 3, 3)]);
    let positions = [0, 1, 1];
    let mut view = work.view();
    assert!(matches!(
        view.admit_observed(positions, [2, 3, 2], WorkLane::Producer),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 2,
            value: 5,
            limit: 3
        })
    ));
    assert_eq!(row_counters(view.rows), [(2, 0, 0), (5, 0, 0)]);
    assert_eq!(view.header.open_envelopes, 0);
    assert!(!view.header.producer_open);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn consumed_admission_failure_keeps_attempts_without_claiming_a_lane() {
    let mut work = owner([(1, 10, 2)]);
    let positions = [0, 0];
    let mut view = work.view();
    assert!(matches!(
        view.admit_observed(positions, [2, 1], WorkLane::Producer),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 3,
            limit: 2
        })
    ));
    assert_eq!(row_counters(view.rows), [(3, 0, 0)]);
    assert_eq!(view.header.open_envelopes, 0);
    assert!(!view.header.producer_open);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn admission_attempted_and_duplicate_overflow_are_atomic() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    let distinct = [0, 1];
    let duplicate = [0, 0];
    let mut view = work.view();
    view.rows[1].state.attempted = u64::MAX;
    assert!(matches!(
        view.admit_observed(distinct, [3, 1], WorkLane::Internal),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 2
        })
    ));
    assert!(matches!(
        view.admit_observed(duplicate, [u64::MAX, 1], WorkLane::Internal),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 1
        })
    ));
    assert_eq!(row_counters(view.rows), [(0, 0, 0), (u64::MAX, 0, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn admission_pending_overflow_does_not_commit_an_earlier_projection() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    let positions = [0, 1];
    let mut view = work.view();
    view.rows[1].state.pending_consumed = u64::MAX;
    assert!(matches!(
        view.admit_observed(positions, [3, 1], WorkLane::Internal),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 2
        })
    ));
    assert_eq!(row_counters(view.rows), [(0, 0, 0), (0, 0, u64::MAX)]);
    assert_eq!(view.header.open_envelopes, 0);
}

#[test]
fn duplicate_batch_completion_and_resolution_preserve_exact_prefixes() {
    let mut work = owner([(1, 20, 20), (2, 20, 20)]);
    let positions = [1, 0, 1];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [3, 4, 2], WorkLane::Producer)
        .unwrap();
    assert_eq!(row_counters(view.rows), [(4, 0, 4), (5, 0, 5)]);
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 2, 1]),
        LinearWorkCompletion::Completed
    ));
    assert_eq!(frame.remaining, [2, 2, 1]);
    assert_eq!(row_counters(view.rows), [(4, 2, 2), (5, 2, 3)]);
    frame.resolve(&mut view, false).unwrap();
    assert!(!frame.active);
    assert_eq!(row_counters(view.rows), [(4, 2, 0), (5, 2, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn completion_overrun_and_inactive_frame_do_not_advance_any_prefix() {
    let mut work = owner([(1, 20, 20)]);
    let positions = [0, 0];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [2, 3], WorkLane::Producer)
        .unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 4]),
        LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit)
    ));
    assert_eq!(frame.remaining, [2, 3]);
    assert!(frame.active);
    assert!(!frame.faulted);
    assert_eq!(row_counters(view.rows), [(5, 0, 5)]);
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [2, 3]),
        LinearWorkCompletion::Completed
    ));
    frame.resolve(&mut view, false).unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [0, 0]),
        LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit)
    ));
    assert_eq!(
        frame.resolve(&mut view, false),
        Err(LedgerCause::InactiveLinearWorkPermit)
    );
    assert_eq!(frame.remaining, [0, 0]);
    assert_eq!(row_counters(view.rows), [(5, 5, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn internal_frames_compete_with_producer_and_retain_applied_limit_failures() {
    let mut work = owner([(1, 20, 20)]);
    let positions = [0];
    let mut view = work.view();
    let mut producer = view
        .admit_observed(positions, [4], WorkLane::Producer)
        .unwrap();
    let mut internal = view
        .admit_observed(positions, [2], WorkLane::Internal)
        .unwrap();
    assert!(matches!(
        view.admit_observed(positions, [1], WorkLane::Producer),
        Err(LedgerCause::InactiveLinearWorkPermit)
    ));
    assert_eq!(view.header.open_envelopes, 2);
    view.charge_attempted(positions, [2]).unwrap();
    view.complete_direct(positions, [2]).unwrap();
    view.rows[0].policy.consumed_limit = 5;
    assert!(matches!(
        producer.complete_batch_with_outcome(&mut view, [2]),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 8,
            limit: 5,
        })
    ));
    assert_eq!(producer.remaining, [2]);
    assert!(producer.faulted);
    assert_eq!(row_counters(view.rows), [(8, 4, 4)]);
    assert!(matches!(
        producer.complete_batch_with_outcome(&mut view, [1]),
        LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit)
    ));
    assert_eq!(producer.remaining, [2]);
    assert_eq!(row_counters(view.rows), [(8, 4, 4)]);
    producer.resolve(&mut view, false).unwrap();
    assert!(matches!(
        internal.complete_batch_with_outcome(&mut view, [1]),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 6,
            limit: 5,
        })
    ));
    assert_eq!(internal.remaining, [1]);
    internal.resolve(&mut view, false).unwrap();
    assert_eq!(row_counters(view.rows), [(8, 5, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn grouped_applied_failure_advances_every_duplicate_and_dimension_together() {
    let mut work = owner([(90, 20, 20), (10, 20, 20)]);
    let positions = [1, 0, 1];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [3, 4, 2], WorkLane::Internal)
        .unwrap();
    view.rows[0].policy.consumed_limit = 3;
    view.rows[1].policy.consumed_limit = 4;
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 2, 1]),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 90,
            value: 4,
            limit: 3,
        })
    ));
    assert_eq!(frame.remaining, [2, 2, 1]);
    assert!(frame.faulted);
    assert_eq!(row_counters(view.rows), [(4, 2, 2), (5, 2, 3)]);
    frame.resolve(&mut view, false).unwrap();
    assert_eq!(row_counters(view.rows), [(4, 2, 0), (5, 2, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn corrupt_unrepresentable_group_completion_changes_no_counter_or_remaining() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    let positions = [0, 1];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [2, 1], WorkLane::Internal)
        .unwrap();
    view.rows[1].state.consumed = u64::MAX;
    view.rows[1].state.attempted = u64::MAX;
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 1]),
        LinearWorkCompletion::NotCompleted(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 2,
        })
    ));
    assert_eq!(frame.remaining, [2, 1]);
    assert!(frame.faulted);
    assert_eq!(
        row_counters(view.rows),
        [(2, 0, 2), (u64::MAX, u64::MAX, 1)]
    );
    frame.resolve(&mut view, false).unwrap();
    assert_eq!(
        row_counters(view.rows),
        [(2, 0, 0), (u64::MAX, u64::MAX, 0)]
    );
    assert_eq!(
        kernel::check_quiescent(view.rows, view.header),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );
}

#[test]
fn fully_completed_unresolved_frame_keeps_ownership_after_metadata_leaves_scope() {
    let mut work = owner([(1, 10, 10)]);
    {
        let positions = [0];
        let mut view = work.view();
        let mut frame = view
            .admit_observed(positions, [0], WorkLane::Producer)
            .unwrap();
        for _ in 0..3 {
            frame.replenish_one(&mut view).unwrap();
            assert!(matches!(
                frame.complete_batch_with_outcome(&mut view, [1]),
                LinearWorkCompletion::Completed
            ));
        }
        assert_eq!(frame.remaining, [0]);
        assert!(frame.active);
        assert_eq!(row_counters(view.rows), [(3, 3, 0)]);
        assert_eq!(
            kernel::check_quiescent(view.rows, view.header),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        );
    }
    assert_eq!(counters(&work), [(3, 3, 0)]);
    assert!(work.header.producer_open);
    assert_eq!(
        work.as_read().check_quiescent(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    );
}

#[test]
fn zero_and_empty_envelopes_still_own_persistent_channels() {
    let mut work = owner([(1, 0, 0)]);
    {
        let positions = [0];
        let empty_positions = [];
        let mut view = work.view();
        let mut zero = view
            .admit_observed(positions, [0], WorkLane::Producer)
            .unwrap();
        let mut empty = view
            .admit_observed(empty_positions, [], WorkLane::Internal)
            .unwrap();
        assert_eq!(zero.remaining, [0]);
        assert_eq!(empty.remaining, []);
        assert_eq!(
            kernel::check_quiescent(view.rows, view.header),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 2 })
        );
        empty.resolve(&mut view, false).unwrap();
        zero.resolve(&mut view, false).unwrap();
        kernel::check_quiescent(view.rows, view.header).unwrap();
        let unresolved = view
            .admit_observed(positions, [0], WorkLane::Producer)
            .unwrap();
        assert!(unresolved.active);
    }
    assert_eq!(counters(&work), [(0, 0, 0)]);
    assert_eq!(
        work.as_read().check_quiescent(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    );
}

#[test]
fn replenishment_keeps_one_envelope_and_records_each_immediate_prefix() {
    let mut work = owner([(10, 8, 8), (90, 8, 8)]);
    {
        let positions = [1];
        let mut view = work.view();
        let mut frame = view
            .admit_observed(positions, [0], WorkLane::Producer)
            .unwrap();
        for completed in [1, 2, 3] {
            frame.replenish_one(&mut view).unwrap();
            assert_eq!(frame.remaining, [1]);
            let row = view.rows[1].state;
            assert_eq!(
                (row.attempted, row.consumed, row.pending_consumed),
                (completed, completed - 1, 1)
            );
            assert_eq!(
                frame.replenish_one(&mut view),
                Err(LedgerCause::InactiveLinearWorkPermit)
            );
            assert!(matches!(
                frame.complete_batch_with_outcome(&mut view, [1]),
                LinearWorkCompletion::Completed
            ));
            assert_eq!(frame.remaining, [0]);
            let row = view.rows[1].state;
            assert_eq!(
                (row.attempted, row.consumed, row.pending_consumed),
                (completed, completed, 0)
            );
            assert_eq!(view.rows[0].state, WorkDimensionState::default());
            assert_eq!(view.header.open_envelopes, 1);
            assert!(view.header.producer_open);
        }
        assert!(matches!(
            view.admit_observed(positions, [0], WorkLane::Producer),
            Err(LedgerCause::InactiveLinearWorkPermit)
        ));
        frame.resolve(&mut view, false).unwrap();
    }
    work.as_read().check_quiescent().unwrap();
    assert_eq!(counters(&work), [(0, 0, 0), (3, 3, 0)]);
}

#[test]
fn rejected_refill_and_fresh_admission_keep_the_same_attempted_prefix() {
    for (attempted, consumed, class) in [
        (1, 20, CounterClass::Attempted),
        (20, 1, CounterClass::Consumed),
        (1, 1, CounterClass::Attempted),
    ] {
        let expected = LedgerCause::LimitExceeded {
            class,
            dimension: 90,
            value: 2,
            limit: 1,
        };
        let mut fresh = owner([(90, attempted, consumed)]);
        let fresh_positions = [0];
        let mut fresh_view = fresh.view();
        let mut first = fresh_view
            .admit_observed(fresh_positions, [1], WorkLane::Producer)
            .unwrap();
        assert!(matches!(
            first.complete_batch_with_outcome(&mut fresh_view, [1]),
            LinearWorkCompletion::Completed
        ));
        first.resolve(&mut fresh_view, false).unwrap();
        assert!(matches!(
            fresh_view.admit_observed(fresh_positions, [1], WorkLane::Producer),
            Err(cause) if cause == expected
        ));
        assert_eq!(row_counters(fresh_view.rows), [(2, 1, 0)]);
        kernel::check_quiescent(fresh_view.rows, fresh_view.header).unwrap();

        let mut sequence = owner([(90, attempted, consumed)]);
        let sequence_positions = [0];
        let mut sequence_view = sequence.view();
        let mut frame = sequence_view
            .admit_observed(sequence_positions, [1], WorkLane::Producer)
            .unwrap();
        assert!(matches!(
            frame.complete_batch_with_outcome(&mut sequence_view, [1]),
            LinearWorkCompletion::Completed
        ));
        assert_eq!(frame.replenish_one(&mut sequence_view), Err(expected));
        assert_eq!(frame.remaining, [0]);
        assert_eq!(row_counters(sequence_view.rows), [(2, 1, 0)]);
        assert_eq!(
            kernel::check_quiescent(sequence_view.rows, sequence_view.header),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        );
        frame.resolve(&mut sequence_view, false).unwrap();
        kernel::check_quiescent(sequence_view.rows, sequence_view.header).unwrap();
    }
}

#[test]
fn refill_overflow_keeps_the_last_representable_prefix_without_pending_credit() {
    let mut work = owner([(90, u64::MAX, u64::MAX)]);
    let positions = [0];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [0], WorkLane::Producer)
        .unwrap();
    view.rows[0].state = WorkDimensionState {
        attempted: u64::MAX,
        consumed: u64::MAX,
        pending_consumed: 0,
    };
    assert_eq!(
        frame.replenish_one(&mut view),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 90,
        })
    );
    assert_eq!(frame.remaining, [0]);
    assert_eq!(row_counters(view.rows), [(u64::MAX, u64::MAX, 0)]);
    frame.resolve(&mut view, false).unwrap();
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn refill_counts_internal_pending_and_current_policy_without_refunding_attempts() {
    let mut work = owner([(90, 20, 20)]);
    let positions = [0];
    let mut view = work.view();
    let mut producer = view
        .admit_observed(positions, [1], WorkLane::Producer)
        .unwrap();
    assert!(matches!(
        producer.complete_batch_with_outcome(&mut view, [1]),
        LinearWorkCompletion::Completed
    ));
    let mut internal = view
        .admit_observed(positions, [2], WorkLane::Internal)
        .unwrap();
    view.rows[0].policy.consumed_limit = 3;
    assert_eq!(
        producer.replenish_one(&mut view),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 90,
            value: 4,
            limit: 3,
        })
    );
    assert_eq!(producer.remaining, [0]);
    assert_eq!(row_counters(view.rows), [(4, 1, 2)]);
    producer.resolve(&mut view, false).unwrap();
    assert_eq!(row_counters(view.rows), [(4, 1, 2)]);
    assert_eq!(view.header.open_envelopes, 1);
    internal.resolve(&mut view, false).unwrap();
    assert_eq!(row_counters(view.rows), [(4, 1, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn position_validation_rechecks_revoked_mode_without_work() {
    for mode in [WorkMode::OrdinarySealed, WorkMode::Closed] {
        let mut work = owner([(10, 20, 20), (90, 20, 20)]);
        let positions = [1];
        let mut view = work.view();
        let mut frame = view
            .admit_observed(positions, [0], WorkLane::Producer)
            .unwrap();
        view.header.mode = mode;
        let expected = if mode == WorkMode::Closed {
            LedgerCause::PublicationAlreadyCompleted
        } else {
            LedgerCause::PublicationAlreadyPending
        };
        assert_eq!(view.validate_positions(positions), Err(expected));
        assert_eq!(frame.remaining, [0]);
        assert_eq!(row_counters(view.rows), [(0, 0, 0); 2]);
        frame.resolve(&mut view, false).unwrap();
        kernel::check_quiescent(view.rows, view.header).unwrap();
    }
}

#[test]
fn internal_and_faulted_frames_cannot_replenish() {
    let mut work = owner([(90, 20, 20)]);
    let internal_positions = [0];
    let mut view = work.view();
    let mut internal = view
        .admit_observed(internal_positions, [0], WorkLane::Internal)
        .unwrap();
    assert_eq!(
        internal.replenish_one(&mut view),
        Err(LedgerCause::InactiveLinearWorkPermit)
    );
    internal.resolve(&mut view, false).unwrap();
    let mut work = owner([(90, 20, 20)]);
    let positions = [0];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [1], WorkLane::Producer)
        .unwrap();
    view.rows[0].policy.consumed_limit = 0;
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1]),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded { .. })
    ));
    assert_eq!(frame.remaining, [0]);
    assert!(frame.faulted);
    assert_eq!(
        frame.replenish_one(&mut view),
        Err(LedgerCause::InactiveLinearWorkPermit)
    );
    assert_eq!(row_counters(view.rows), [(1, 1, 0)]);
    frame.resolve(&mut view, false).unwrap();
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn abandoned_resolution_releases_only_pending_and_faults_even_after_full_completion() {
    let mut work = owner([(1, 10, 10)]);
    let positions = [0, 0];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [2, 3], WorkLane::Producer)
        .unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 2]),
        LinearWorkCompletion::Completed
    ));
    frame.resolve(&mut view, true).unwrap();
    assert!(!frame.active);
    assert_eq!(row_counters(view.rows), [(5, 3, 0)]);
    assert_eq!(view.header.open_envelopes, 0);
    assert!(!view.header.producer_open);
    assert_eq!(
        kernel::check_quiescent(view.rows, view.header),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );

    let mut work = owner([(1, 10, 10)]);
    let positions = [0];
    let mut view = work.view();
    let mut frame = view
        .admit_observed(positions, [2], WorkLane::Internal)
        .unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [2]),
        LinearWorkCompletion::Completed
    ));
    frame.resolve(&mut view, true).unwrap();
    assert_eq!(row_counters(view.rows), [(2, 2, 0)]);
    assert_eq!(view.header.open_envelopes, 0);
    assert_eq!(
        kernel::check_quiescent(view.rows, view.header),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );
}

#[test]
fn work_integrity_allows_pending_work_without_quiescence() {
    let mut work = owner([(1, 10, 10)]);
    let mut frame = {
        let positions = [0];
        let mut view = work.view();
        view.admit_observed(positions, [3], WorkLane::Producer)
            .unwrap()
    };
    work.check_integrity().unwrap();
    assert_eq!(
        work.as_read().check_quiescent(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    );
    frame.resolve(&mut work.view(), false).unwrap();
    assert!(!frame.active);
    assert_eq!(counters(&work), [(3, 0, 0)]);
    work.check_integrity().unwrap();
    work.as_read().check_quiescent().unwrap();
}

#[test]
fn work_integrity_retains_header_fault_after_pending_cleanup() {
    let mut work = owner([(1, 10, 10)]);
    let positions = [0];
    let mut frame = work
        .view()
        .admit_observed(positions, [3], WorkLane::Producer)
        .unwrap();
    work.header.integrity_fault = true;
    assert_eq!(
        work.check_integrity(),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );
    frame.resolve(&mut work.view(), false).unwrap();
    assert!(!frame.active);
    assert_eq!(counters(&work), [(3, 0, 0)]);
    assert_eq!(work.header.open_envelopes, 0);
    assert!(!work.header.producer_open);
    assert_eq!(
        work.check_integrity(),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );
}

#[test]
fn orphan_pending_work_prevents_quiescence() {
    let mut work = owner([(1, 10, 10)]);
    let view = work.view();
    view.rows[0].state.pending_consumed = 1;
    assert_eq!(
        kernel::check_quiescent(view.rows, view.header),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    );
}

#[test]
fn numeric_view_mutates_only_its_borrowed_rows_and_header() {
    let mut first = owner([(1, 10, 10)]);
    let second = owner([(1, 1, 1)]);
    let rows = first.rows.as_ptr();
    let header = std::ptr::from_ref(&first.header);
    {
        let mut view = first.view();
        assert_eq!(view.rows.as_ptr(), rows);
        assert_eq!(std::ptr::from_ref(&*view.header), header);
        view.charge_observed([0], [3]).unwrap();
    }
    assert_eq!(counters(&first), [(3, 3, 0)]);
    assert_eq!(counters(&second), [(0, 0, 0)]);
}

#[test]
fn invalid_positions_and_open_count_overflow_do_not_change_numeric_rows() {
    let mut empty = WorkState::<u8>::new(Vec::new());
    assert_eq!(
        empty.view().validate_positions([0]),
        Err(LedgerCause::UnknownPosition { position: 0 })
    );
    empty.as_read().check_quiescent().unwrap();
    let mut work = owner([(1, 10, 10)]);
    let mut view = work.view();
    view.header.open_envelopes = u64::MAX;
    assert!(matches!(
        view.admit_observed([0], [2], WorkLane::Internal),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    ));
    assert_eq!(row_counters(view.rows), [(0, 0, 0)]);
    assert_eq!(view.header.open_envelopes, u64::MAX);
    assert!(!view.header.producer_open);
}

#[test]
fn work_validation_preserves_effective_attempted_then_consumed_precedence() {
    let policy = WorkPolicy {
        attempted_limit: 5,
        consumed_limit: 4,
    };
    assert_eq!(
        validate_work_state(
            1_u8,
            policy,
            WorkDimensionState {
                attempted: 6,
                consumed: 5,
                pending_consumed: 2,
            }
        ),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 1,
            consumed: 7,
            attempted: 6
        })
    );
    assert_eq!(
        validate_work_state(
            1_u8,
            policy,
            WorkDimensionState {
                attempted: 6,
                consumed: 5,
                pending_consumed: 0,
            }
        ),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 6,
            limit: 5,
        })
    );
    assert_eq!(
        validate_work_state(
            1_u8,
            policy,
            WorkDimensionState {
                attempted: 5,
                consumed: 3,
                pending_consumed: 2,
            }
        ),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 5,
            limit: 4,
        })
    );
    assert_eq!(
        validate_work_state(
            1_u8,
            policy,
            WorkDimensionState {
                attempted: u64::MAX,
                consumed: u64::MAX,
                pending_consumed: 1,
            }
        ),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 1
        })
    );
}

#[test]
fn successful_numeric_helpers_never_resolve_diagnostic_keys() {
    let calls = Cell::new(0);
    let dimension = || {
        calls.set(calls.get() + 1);
        37_u8
    };
    assert_eq!(add_attempted(2, 3, dimension), Ok(5));
    assert_eq!(add_consumed(2, 3, dimension), Ok(5));
    assert_eq!(
        check_limit(CounterClass::Attempted, dimension, 5, 5),
        Ok(())
    );
    assert_eq!(check_effective(dimension, 2, 3, 5, 5), Ok(()));
    let mut row = WorkEntry {
        dimension: 37,
        policy: WorkPolicy {
            attempted_limit: 5,
            consumed_limit: 5,
        },
        state: WorkDimensionState::default(),
    };
    assert_eq!(charge_attempted_entry(&mut row, dimension, 2), Ok(()));
    assert_eq!(consume_observed_entry(&mut row, dimension, 2), Ok(()));
    assert_eq!(
        row.state,
        WorkDimensionState {
            attempted: 2,
            consumed: 2,
            pending_consumed: 0,
        }
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn numeric_helper_errors_resolve_their_exact_key_once() {
    let calls = Cell::new(0);
    let dimension = || {
        calls.set(calls.get() + 1);
        37_u8
    };
    assert_eq!(
        add_attempted(u64::MAX, 1, dimension),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 37,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        add_consumed(u64::MAX, 1, dimension),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 37,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        check_limit(CounterClass::Attempted, dimension, 6, 5),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 37,
            value: 6,
            limit: 5,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        check_effective(dimension, u64::MAX, 1, u64::MAX, u64::MAX),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 37,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        check_effective(dimension, 2, 3, 4, 0),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 37,
            consumed: 5,
            attempted: 4,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        check_effective(dimension, 2, 3, 5, 4),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 37,
            value: 5,
            limit: 4,
        })
    );
    assert_eq!(calls.replace(0), 1);
    let mut row = WorkEntry {
        dimension: 37,
        policy: WorkPolicy {
            attempted_limit: 1,
            consumed_limit: 1,
        },
        state: WorkDimensionState::default(),
    };
    assert_eq!(
        charge_attempted_entry(&mut row, dimension, 2),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 37,
            value: 2,
            limit: 1,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(row.state.attempted, 2);
    assert_eq!(
        consume_observed_entry(&mut row, dimension, 2),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 37,
            value: 2,
            limit: 1,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(row.state.consumed, 2);
    assert_eq!(
        consume_observed_entry(&mut row, dimension, 1),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 37,
            consumed: 3,
            attempted: 2,
        })
    );
    assert_eq!(calls.get(), 1);
    assert_eq!(row.state.consumed, 2);
}

#[test]
fn numeric_failures_copy_the_actual_row_label_without_comparison_traits() {
    #[derive(Debug, Clone, Copy)]
    struct DiagnosticLabel {
        id: u8,
        label: &'static str,
    }
    let mut work = WorkState::new(vec![WorkEntry {
        dimension: DiagnosticLabel {
            id: 90,
            label: "actual row",
        },
        policy: WorkPolicy {
            attempted_limit: 1,
            consumed_limit: 1,
        },
        state: WorkDimensionState::default(),
    }]);
    let failure = work.view().charge_attempted([0], [2]);
    let Err(LedgerCause::LimitExceeded {
        class: CounterClass::Attempted,
        dimension,
        value: 2,
        limit: 1,
    }) = failure
    else {
        panic!("expected the actual row's attempted limit failure");
    };
    assert_eq!(dimension.id, 90);
    assert_eq!(dimension.label, "actual row");
    assert!(matches!(
        work.view().validate_positions([1]),
        Err(LedgerCause::UnknownPosition { position: 1 })
    ));
}

#[test]
fn numeric_interfaces_accept_labels_without_debug_equality_or_ordering() {
    #[derive(Clone, Copy)]
    struct OpaqueLabel;
    let mut work = WorkState::new(vec![WorkEntry {
        dimension: OpaqueLabel,
        policy: WorkPolicy {
            attempted_limit: 10,
            consumed_limit: 10,
        },
        state: WorkDimensionState::default(),
    }]);
    assert!(work.check_integrity().is_ok());
    assert!(work.view().charge_observed([0], [1]).is_ok());
    assert!(work.view().charge_attempted([0], [1]).is_ok());
    assert!(work.view().complete_direct([0], [1]).is_ok());
    assert!(work.view().charge_attempted([0], [1]).is_ok());
    assert!(work.view().complete_observed([0], [1]).is_ok());
    {
        let mut view = work.view();
        let Ok(mut frame) = view.admit_observed([0], [1], WorkLane::Producer) else {
            panic!("valid opaque work envelope was rejected");
        };
        {
            let Ok(mut reserved) = frame.borrow_reserved_producer_row(&mut view) else {
                panic!("valid opaque row loan was rejected");
            };
            reserved.complete_unit();
        }
        assert!(frame.replenish_one(&mut view).is_ok());
        assert!(matches!(
            frame.complete_batch_with_outcome(&mut view, [1]),
            LinearWorkCompletion::Completed
        ));
        assert!(frame.resolve(&mut view, false).is_ok());
    }
    assert!(work.as_read().check_quiescent().is_ok());
    let row = work.rows[0].state;
    assert_eq!(
        (row.attempted, row.consumed, row.pending_consumed),
        (5, 5, 0)
    );
}
