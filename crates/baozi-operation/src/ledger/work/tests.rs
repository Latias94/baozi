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

fn counters<const N: usize>(state: &WorkState<u8>) -> [(u64, u64); N] {
    row_counters(&state.rows)
}

fn row_counters<const N: usize>(rows: &[WorkEntry<u8>]) -> [(u64, u64); N] {
    assert_eq!(rows.len(), N);
    std::array::from_fn(|index| {
        let row = rows[index].state;
        (row.attempted, row.consumed)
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
    assert_eq!(counters::<2>(&work), [(5, 0), (0, 0)]);
}

#[test]
fn direct_admission_checks_all_positions_before_mutating_work() {
    let mut work = owner([(1, 8, 8), (2, 8, 8)]);
    assert_eq!(
        work.view().charge_attempted([0, 2], [1, 1]),
        Err(LedgerCause::UnknownPosition { position: 2 })
    );
    assert_eq!(counters::<2>(&work), [(0, 0); 2]);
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
        work.view().admit_observed(2, 1),
        Err(LedgerCause::UnknownPosition { position: 2 })
    ));
    assert_eq!(counters::<2>(&work), [(0, 0); 2]);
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
}

#[test]
fn moving_state_after_partial_work_preserves_actual_rows_without_refunding_attempts() {
    let mut work = owner([(1, 20, 20)]);
    let rows_pointer = work.rows.as_ptr();
    {
        let mut view = work.view();
        let mut observed = view.admit_observed(0, 5).unwrap();
        observed.complete_units(1);
        observed.complete_units(1);
        assert_eq!(observed.remaining(), 3);
    }
    let state = work;
    assert_eq!(state.rows.as_ptr(), rows_pointer);
    assert_eq!(
        state.rows[0].state,
        WorkDimensionState {
            attempted: 5,
            consumed: 2,
        }
    );
    assert_eq!(state.header.mode, WorkMode::Ordinary);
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
        assert_eq!(counters(&work), [(0, 0)]);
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
    assert_eq!(counters(&work), [(4, 0), (6, 0)]);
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
    assert_eq!(counters(&work), [(3, 0), (u64::MAX - 1, 0)]);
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
    assert_eq!(counters(&work), [(4, 0), (5, 0)]);
    work.rows[0].policy.consumed_limit = 20;
    work.rows[1].policy.consumed_limit = 20;
    work.view().complete_direct(positions, [2, 2, 1]).unwrap();
    assert_eq!(counters(&work), [(4, 2), (5, 3)]);
}

#[test]
fn direct_overflow_in_later_dimension_leaves_entire_consumed_group_unchanged() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    work.rows[0].state.attempted = 2;
    work.rows[1].state = WorkDimensionState {
        attempted: u64::MAX,
        consumed: u64::MAX,
    };
    let positions = [1, 0];
    assert_eq!(
        work.view().complete_direct(positions, [1, 2]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 2
        })
    );
    assert_eq!(counters(&work), [(2, 0), (u64::MAX, u64::MAX)]);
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
    assert_eq!(counters(&work), [(2, 0), (u64::MAX, 0)]);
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
    assert_eq!(counters(&work), [(3, 3), (4, 4)]);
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
    assert_eq!(counters(&work), [(3, 3), (4, 0)]);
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
    assert_eq!(counters(&work), [(3, 2), (4, 2)]);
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
    assert_eq!(counters(&work), [(u64::MAX, 3)]);
    assert_eq!(
        work.view().complete_observed(positions, [u64::MAX]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 1
        })
    );
    assert_eq!(counters(&work), [(u64::MAX, 3)]);
}

#[test]
fn repeated_duplicate_observation_uses_cumulative_rows_and_current_limits() {
    let mut work = owner([(1, 11, 11), (2, 20, 20)]);
    for _ in 0..3 {
        work.view().charge_observed([1, 0, 0], [2, 2, 1]).unwrap();
    }
    assert_eq!(counters(&work), [(9, 9), (6, 6)]);
    assert_eq!(
        work.view().charge_observed([1, 0, 0], [2, 2, 1]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 12,
            limit: 11,
        })
    );
    assert_eq!(counters(&work), [(12, 11), (8, 8)]);
}

#[test]
fn observed_admission_keeps_representable_attempts_and_prefers_attempted_failure() {
    let mut work = owner([(1, 3, 0), (2, 20, 20)]);
    let mut view = work.view();
    assert!(matches!(
        view.admit_observed(0, 5),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 5,
            limit: 3
        })
    ));
    assert_eq!(row_counters(view.rows), [(5, 0), (0, 0)]);
}

#[test]
fn consumed_admission_failure_keeps_attempts_without_claiming_completion() {
    let mut work = owner([(1, 10, 2)]);
    let mut view = work.view();
    assert!(matches!(
        view.admit_observed(0, 3),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 3,
            limit: 2
        })
    ));
    assert_eq!(row_counters(view.rows), [(3, 0)]);
}

#[test]
fn observed_admission_overflow_preserves_attempts_and_other_rows() {
    let mut work = owner([(1, u64::MAX, u64::MAX), (2, u64::MAX, u64::MAX)]);
    let mut view = work.view();
    view.rows[1].state.attempted = u64::MAX;
    assert!(matches!(
        view.admit_observed(1, 1),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 2
        })
    ));
    assert_eq!(row_counters(view.rows), [(0, 0), (u64::MAX, 0)]);
}

#[test]
fn direct_duplicate_overflow_does_not_commit_an_earlier_row_projection() {
    let mut work = owner([(1, 3, 3), (2, u64::MAX, u64::MAX)]);
    work.view().charge_attempted([0, 1], [3, u64::MAX]).unwrap();
    assert_eq!(
        work.view().complete_direct([0, 1, 1], [3, u64::MAX, 1]),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 2
        })
    );
    assert_eq!(counters(&work), [(3, 0), (u64::MAX, 0)]);
}

#[test]
fn zero_observed_admission_preserves_counters_at_zero_and_at_the_counter_boundary() {
    for value in [0, u64::MAX] {
        let mut work = owner([(1, value, value)]);
        work.rows[0].state = WorkDimensionState {
            attempted: value,
            consumed: value,
        };
        let mut view = work.view();
        for _ in 0..2 {
            let mut observed = view.admit_observed(0, 0).unwrap();
            assert_eq!(observed.remaining(), 0);
            observed.complete_all();
            assert_eq!(observed.remaining(), 0);
        }
        assert_eq!(row_counters(view.rows), [(value, value)]);
    }
}

#[test]
fn successive_observed_admissions_record_each_actual_prefix() {
    let mut work = owner([(10, 8, 8), (90, 8, 8)]);
    let mut view = work.view();
    for completed in [1, 2, 3] {
        {
            let mut observed = view.admit_observed(1, 1).unwrap();
            assert_eq!(observed.remaining(), 1);
            observed.complete_units(1);
            assert_eq!(observed.remaining(), 0);
        }
        assert_eq!(row_counters(view.rows), [(0, 0), (completed, completed)]);
    }
}

#[test]
fn denied_next_admission_keeps_the_completed_prefix_and_new_attempt() {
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
        let mut work = owner([(90, attempted, consumed)]);
        let mut view = work.view();
        {
            let mut observed = view.admit_observed(0, 1).unwrap();
            observed.complete_units(1);
            assert_eq!(observed.remaining(), 0);
        }
        assert_eq!(row_counters(view.rows), [(1, 1)]);
        assert!(matches!(view.admit_observed(0, 1), Err(cause) if cause == expected));
        assert_eq!(row_counters(view.rows), [(2, 1)]);
    }
}

#[test]
fn next_admission_overflow_keeps_the_last_representable_completed_prefix() {
    let mut work = owner([(90, u64::MAX, u64::MAX)]);
    work.rows[0].state = WorkDimensionState {
        attempted: u64::MAX - 1,
        consumed: u64::MAX - 1,
    };
    let mut view = work.view();
    {
        let mut observed = view.admit_observed(0, 1).unwrap();
        observed.complete_units(1);
    }
    assert!(matches!(
        view.admit_observed(0, 1),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 90,
        })
    ));
    assert_eq!(row_counters(view.rows), [(u64::MAX, u64::MAX)]);
}

#[test]
fn observed_admission_rechecks_sealed_and_closed_mode_before_charging_work() {
    for mode in [WorkMode::OrdinarySealed, WorkMode::Closed] {
        let mut work = owner([(10, 20, 20), (90, 20, 20)]);
        let mut view = work.view();
        view.header.mode = mode;
        let expected = if mode == WorkMode::Closed {
            LedgerCause::PublicationAlreadyCompleted
        } else {
            LedgerCause::PublicationAlreadyPending
        };
        assert_eq!(view.validate_positions([1]), Err(expected.clone()));
        assert!(matches!(view.admit_observed(1, 1), Err(cause) if cause == expected));
        assert_eq!(row_counters(view.rows), [(0, 0); 2]);
    }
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
    assert_eq!(counters(&first), [(3, 3)]);
    assert_eq!(counters(&second), [(0, 0)]);
}

#[test]
fn invalid_positions_on_empty_work_do_not_change_numeric_rows() {
    let mut empty = WorkState::<u8>::new(Vec::new());
    assert_eq!(
        empty.view().validate_positions([0]),
        Err(LedgerCause::UnknownPosition { position: 0 })
    );
    assert!(empty.rows.is_empty());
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
                consumed: 6,
            },
            1,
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
            },
            0,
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
                consumed: 4,
            },
            1,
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
            },
            1,
        ),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Consumed,
            dimension: 1
        })
    );
}

#[test]
fn tightened_actual_policy_validates_local_outstanding_before_recording_completion() {
    let mut work = owner([(1, 8, 8)]);
    work.view().charge_observed([0], [2]).unwrap();
    work.view().charge_attempted([0], [1]).unwrap();
    let tightened = WorkPolicy {
        attempted_limit: 3,
        consumed_limit: 2,
    };
    work.rows[0].policy = tightened;
    let row = &work.rows[0];
    assert_eq!(
        validate_work_state(row.dimension, row.policy, row.state, 0),
        Ok(())
    );
    let expected = LedgerCause::LimitExceeded {
        class: CounterClass::Consumed,
        dimension: 1,
        value: 3,
        limit: 2,
    };
    assert_eq!(
        validate_work_state(row.dimension, row.policy, row.state, 1),
        Err(expected.clone())
    );
    assert_eq!(work.rows[0].policy, tightened);
    assert_eq!(counters(&work), [(3, 2)]);
    assert_eq!(
        work.view().complete_observed([0], [1]),
        Err(expected.clone())
    );
    assert_eq!(counters(&work), [(3, 3)]);
    let row = &work.rows[0];
    assert_eq!(
        validate_work_state(row.dimension, row.policy, row.state, 0),
        Err(expected)
    );
    assert_eq!(row.policy, tightened);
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
    assert_eq!(check_effective(dimension, 5, 5, 5), Ok(()));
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
        check_effective(dimension, 5, 4, 0),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: 37,
            consumed: 5,
            attempted: 4,
        })
    );
    assert_eq!(calls.replace(0), 1);
    assert_eq!(
        check_effective(dimension, 5, 5, 4),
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
    assert!(work.view().charge_observed([0], [1]).is_ok());
    assert!(work.view().charge_attempted([0], [1]).is_ok());
    assert!(work.view().complete_direct([0], [1]).is_ok());
    assert!(work.view().charge_attempted([0], [1]).is_ok());
    assert!(work.view().complete_observed([0], [1]).is_ok());
    {
        let mut view = work.view();
        let Ok(mut observed) = view.admit_observed(0, 2) else {
            panic!("valid opaque work envelope was rejected");
        };
        assert_eq!(observed.remaining(), 2);
        observed.complete_units(1);
        assert_eq!(observed.remaining(), 1);
        observed.complete_all();
        assert_eq!(observed.remaining(), 0);
    }
    let row = work.rows[0].state;
    assert_eq!((row.attempted, row.consumed), (5, 5));
}
