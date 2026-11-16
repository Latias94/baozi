//! Literal outcomes through local observed-work loans and the original ledger's work view.
use super::*;
use crate::OperationOwner;
use crate::ledger::{Ledger, LedgerLimits};

struct Owner;

impl OperationOwner for Owner {}

fn ledger() -> Ledger<Owner, u8> {
    Ledger::try_new(
        LedgerLimits::new(
            0,
            [
                (1, DimensionPolicy::counter(8, 8)),
                (2, DimensionPolicy::counter(8, 8)),
            ]
            .into_iter(),
        )
        .unwrap(),
    )
    .unwrap()
}

fn row(dimension: u8, attempted: u64, consumed: u64) -> WorkEntry<u8> {
    WorkEntry {
        dimension,
        policy: WorkPolicy {
            attempted_limit: attempted,
            consumed_limit: consumed,
        },
        state: WorkDimensionState::default(),
    }
}

fn counters(view: &WorkView<'_, u8>) -> [(u64, u64); 2] {
    std::array::from_fn(|index| {
        let state = view.rows[index].state;
        (state.attempted, state.consumed)
    })
}

#[derive(Debug, Clone, Copy)]
struct DiagnosticLabel {
    id: u8,
    label: &'static str,
}

fn diagnostic_work() -> WorkState<DiagnosticLabel> {
    WorkState::new(
        [1, 37, 90]
            .map(|id| WorkEntry {
                dimension: DiagnosticLabel {
                    id,
                    label: "actual row",
                },
                policy: WorkPolicy {
                    attempted_limit: 8,
                    consumed_limit: 8,
                },
                state: WorkDimensionState::default(),
            })
            .into_iter()
            .collect(),
    )
}

fn duplicate_completion_trace(view: &mut WorkView<'_, u8>) {
    let positions = [1, 0, 1];
    view.validate_positions(positions).unwrap();
    view.charge_attempted(positions, [2, 1, 3]).unwrap();
    assert_eq!(counters(view), [(1, 0), (5, 0)]);
    view.complete_observed(positions, [1, 1, 2]).unwrap();
    assert_eq!(counters(view), [(1, 1), (5, 3)]);
    view.complete_observed(positions, [0, 0, 1]).unwrap();
    assert_eq!(counters(view), [(1, 1), (5, 4)]);
}

#[test]
fn observed_work_records_the_actual_prefix_and_drops_only_its_local_suffix() {
    for completed in 0..=3 {
        let mut rows = [row(1, 8, 8), row(2, 8, 8)];
        let mut header = WorkHeader::new();
        let mut view = WorkView {
            rows: &mut rows,
            header: &mut header,
        };
        {
            let mut observed = view.admit_observed(0, 3).unwrap();
            for prefix in 0..completed {
                assert_eq!(observed.remaining(), 3 - prefix);
                observed.complete_units(1);
            }
            assert_eq!(observed.remaining(), 3 - completed);
        }
        assert_eq!(counters(&view), [(3, completed), (0, 0)]);
    }
}

#[test]
fn observed_work_keeps_admitted_headroom_at_the_counter_boundary() {
    let mut rows = [row(1, u64::MAX, u64::MAX), row(2, 8, 8)];
    rows[0].state = WorkDimensionState {
        attempted: u64::MAX - 3,
        consumed: u64::MAX - 3,
    };
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    {
        let mut observed = view.admit_observed(0, 3).unwrap();
        for _ in 0..3 {
            assert!(observed.remaining() > 0);
            observed.complete_units(1);
        }
        assert_eq!(observed.remaining(), 0);
    }
    assert_eq!(counters(&view), [(u64::MAX, u64::MAX), (0, 0)]);
}

#[test]
fn observed_work_completes_the_entire_remainder_at_zero_and_the_counter_boundary() {
    for amount in [0, 3, u64::MAX] {
        let mut rows = [row(1, u64::MAX, u64::MAX), row(2, 8, 8)];
        let mut header = WorkHeader::new();
        let mut view = WorkView {
            rows: &mut rows,
            header: &mut header,
        };
        {
            let mut observed = view.admit_observed(0, amount).unwrap();
            assert_eq!(observed.remaining(), amount);
            if observed.remaining() > 0 {
                observed.complete_units(1);
                assert_eq!(observed.remaining(), amount - 1);
            }
            observed.complete_all();
            assert_eq!(observed.remaining(), 0);
            observed.complete_all();
            assert_eq!(observed.remaining(), 0);
        }
        assert_eq!(counters(&view), [(amount, amount), (0, 0)]);
    }
}

#[test]
fn fixed_and_direct_state_rows_run_the_same_literal_duplicate_completion_trace() {
    let mut fixed = [row(1, 10, 10), row(2, 10, 10)];
    let mut fixed_header = WorkHeader::new();
    duplicate_completion_trace(&mut WorkView {
        rows: &mut fixed,
        header: &mut fixed_header,
    });

    let mut state = WorkState::new(vec![row(1, 10, 10), row(2, 10, 10)]);
    let mut view = state.view();
    duplicate_completion_trace(&mut view);
}

#[test]
fn borrowed_positions_validate_without_changing_the_actual_rows() {
    let mut state = diagnostic_work();
    let view = state.view();
    view.validate_positions([2, 0, 2]).unwrap();
    assert!(matches!(
        view.validate_positions([2, 30]),
        Err(LedgerCause::UnknownPosition { position: 30 })
    ));
    for row in view.rows.iter() {
        assert_eq!(row.state, WorkDimensionState::default());
    }
}

#[test]
fn borrowed_duplicate_positions_retain_the_physical_prefix_and_actual_row_label() {
    let mut state = diagnostic_work();
    let mut view = state.view();
    view.charge_attempted([2, 0, 2], [2, 1, 3]).unwrap();
    view.complete_observed([2, 0, 2], [1, 1, 2]).unwrap();
    view.rows[2].policy.consumed_limit = 3;
    let Err(LedgerCause::LimitExceeded {
        class: CounterClass::Consumed,
        dimension,
        value: 4,
        limit: 3,
    }) = view.complete_observed([2, 0, 2], [0, 0, 1])
    else {
        panic!("expected the applied physical prefix with the actual row's diagnostic");
    };
    assert_eq!(dimension.id, 90);
    assert_eq!(dimension.label, "actual row");
    let first = view.rows[0].state;
    assert_eq!((first.attempted, first.consumed), (1, 1));
    assert_eq!(view.rows[1].state, WorkDimensionState::default());
    let state = view.rows[2].state;
    assert_eq!((state.attempted, state.consumed), (5, 4));
}

#[test]
fn actual_row_diagnostic_error_outlives_the_borrowed_owner() {
    let failure = {
        let mut state = diagnostic_work();
        let mut view = state.view();
        let Err(cause) = view.admit_observed(2, 9) else {
            panic!("expected the representable denied attempt");
        };
        let state = view.rows[2].state;
        assert_eq!((state.attempted, state.consumed), (9, 0));
        cause
    };
    let LedgerCause::LimitExceeded {
        class: CounterClass::Attempted,
        dimension,
        value: 9,
        limit: 8,
    } = failure
    else {
        panic!("expected an owned row diagnostic after its original owner was dropped");
    };
    assert_eq!(dimension.id, 90);
    assert_eq!(dimension.label, "actual row");
}

#[test]
fn work_view_preserves_the_original_rows_header_and_mode() {
    for mode in [
        WorkMode::Ordinary,
        WorkMode::OrdinarySealed,
        WorkMode::Closed,
    ] {
        let mut owner = ledger();
        owner.work.header.mode = mode;
        owner.work.rows[0].state = WorkDimensionState {
            attempted: 9,
            consumed: 4,
        };
        let rows = owner.work.rows.as_ptr();
        let header = std::ptr::from_ref(&owner.work.header);
        let mut view = owner.work.view();
        let state = view.as_read();
        assert_eq!(state.rows.as_ptr(), rows);
        assert_eq!(std::ptr::from_ref(state.header), header);
        assert_eq!(state.header.mode, mode);
        assert_eq!(state.rows[0].state.attempted, 9);
        assert_eq!(state.rows[0].state.consumed, 4);
        assert_eq!(
            view.validate_positions([9]),
            Err(LedgerCause::UnknownPosition { position: 9 })
        );
        let expected = match mode {
            WorkMode::Ordinary => Ok(()),
            WorkMode::OrdinarySealed => Err(LedgerCause::PublicationAlreadyPending),
            WorkMode::Closed => Err(LedgerCause::PublicationAlreadyCompleted),
        };
        assert_eq!(view.as_read().ensure_active(), expected);
        let loan = view.reborrow();
        assert_eq!(loan.rows.as_ptr(), rows);
        assert_eq!(std::ptr::from_ref(&*loan.header), header);
        assert_eq!(loan.as_read().ensure_active(), expected);
        assert_eq!(view.rows[0].state.attempted, 9);
    }
}

#[test]
fn work_position_validation_preserves_bounds_before_mode_without_numeric_revalidation() {
    for mode in [
        WorkMode::Ordinary,
        WorkMode::OrdinarySealed,
        WorkMode::Closed,
    ] {
        for positions in [[0], [1], [9]] {
            let mut state = WorkState::new(vec![row(1, 8, 8), row(2, 8, 8)]);
            state.header.mode = mode;
            state.rows[0].state.attempted = 9;
            let expected = if positions == [9] {
                Err(LedgerCause::UnknownPosition { position: 9 })
            } else {
                match mode {
                    WorkMode::Ordinary => Ok(()),
                    WorkMode::OrdinarySealed => Err(LedgerCause::PublicationAlreadyPending),
                    WorkMode::Closed => Err(LedgerCause::PublicationAlreadyCompleted),
                }
            };
            assert_eq!(state.as_read().validate_positions(positions), expected);
            let view = state.view();
            assert_eq!(view.validate_positions(positions), expected);
            assert_eq!(view.rows[0].state.attempted, 9);
            assert_eq!(view.rows[1].state, WorkDimensionState::default());
        }
    }
}

#[test]
fn work_view_reborrows_actual_fixed_rows_and_header_for_local_observed_work() {
    let mut rows = [1, 2, 3, 4, 5, 6].map(|dimension| row(dimension, 16, 16));
    let mut header = WorkHeader::new();
    let original_rows = rows.as_ptr();
    let original_header = std::ptr::from_ref(&header);
    {
        let mut view = WorkView {
            rows: &mut rows,
            header: &mut header,
        };
        assert_eq!(view.as_read().rows.as_ptr(), original_rows);
        assert_eq!(std::ptr::from_ref(view.as_read().header), original_header);
        {
            let mut loan = view.reborrow();
            let mut observed = loan.admit_observed(1, 3).unwrap();
            observed.complete_units(1);
            observed.complete_units(1);
            assert_eq!(observed.remaining(), 1);
        }
        assert_eq!(
            (view.rows[1].state.attempted, view.rows[1].state.consumed),
            (3, 2)
        );
        {
            let mut loan = view.reborrow();
            let mut observed = loan.admit_observed(4, 4).unwrap();
            observed.complete_units(1);
            assert_eq!(observed.remaining(), 3);
        }
        assert_eq!(
            (view.rows[4].state.attempted, view.rows[4].state.consumed),
            (4, 1)
        );
        assert_eq!(view.rows.as_ptr(), original_rows);
        assert_eq!(std::ptr::from_ref(&*view.header), original_header);
        assert_eq!(
            view.validate_positions([9]),
            Err(LedgerCause::UnknownPosition { position: 9 })
        );
    }
    assert_eq!(rows.as_ptr(), original_rows);
    assert_eq!((rows[1].state.attempted, rows[1].state.consumed), (3, 2));
    assert_eq!((rows[4].state.attempted, rows[4].state.consumed), (4, 1));
    for index in [0, 2, 3, 5] {
        assert_eq!(rows[index].state, WorkDimensionState::default());
    }
    assert_eq!(header.mode, WorkMode::Ordinary);
}
