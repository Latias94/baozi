//! Literal outcomes through actual row loans and the original ledger's entry boundaries.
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

fn counters(view: &WorkView<'_, u8>) -> [(u64, u64, u64); 2] {
    std::array::from_fn(|index| {
        let state = view.rows[index].state;
        (state.attempted, state.consumed, state.pending_consumed)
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

fn duplicate_internal_trace(view: &mut WorkView<'_, u8>) {
    let positions = [1, 0, 1];
    view.validate_positions(positions).unwrap();
    let mut producer = view
        .admit_observed(positions, [2, 1, 3], WorkLane::Producer)
        .unwrap();
    assert_eq!(counters(view), [(1, 0, 1), (5, 0, 5)]);
    assert!(matches!(
        producer.complete_batch_with_outcome(view, [1, 1, 2]),
        LinearWorkCompletion::Completed
    ));
    assert_eq!(counters(view), [(1, 1, 0), (5, 3, 2)]);
    let internal = [1];
    view.validate_positions(internal).unwrap();
    let mut share = view
        .admit_observed(internal, [2], WorkLane::Internal)
        .unwrap();
    assert_eq!(counters(view), [(1, 1, 0), (7, 3, 4)]);
    assert_eq!(view.header.open_envelopes, 2);
    assert!(matches!(
        share.complete_batch_with_outcome(view, [1]),
        LinearWorkCompletion::Completed
    ));
    share.resolve(view, false).unwrap();
    assert_eq!(counters(view), [(1, 1, 0), (7, 4, 2)]);
    producer.resolve(view, false).unwrap();
    assert_eq!(counters(view), [(1, 1, 0), (7, 4, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn reserved_producer_row_transfers_the_actual_prefix_and_resolves_only_its_suffix() {
    for completed in 0..=3 {
        let mut rows = [row(1, 8, 8), row(2, 8, 8)];
        let mut header = WorkHeader::new();
        let mut view = WorkView {
            rows: &mut rows,
            header: &mut header,
        };
        let positions = [0];
        let mut internal = view
            .admit_observed(positions, [2], WorkLane::Internal)
            .unwrap();
        let mut producer = view
            .admit_observed(positions, [3], WorkLane::Producer)
            .unwrap();
        {
            let mut reserved = producer.borrow_reserved_producer_row(&mut view).unwrap();
            for prefix in 0..completed {
                assert_eq!(reserved.remaining(), 3 - prefix);
                reserved.complete_unit();
            }
            assert_eq!(reserved.remaining(), 3 - completed);
        }
        assert_eq!(counters(&view), [(5, completed, 5 - completed), (0, 0, 0)]);
        assert_eq!(producer.remaining, [3 - completed]);
        assert!(producer.active);
        assert_eq!(view.header.open_envelopes, 2);
        producer.resolve(&mut view, false).unwrap();
        assert_eq!(counters(&view), [(5, completed, 2), (0, 0, 0)]);
        assert!(!view.header.producer_open);
        internal.resolve(&mut view, false).unwrap();
        assert_eq!(counters(&view), [(5, completed, 0), (0, 0, 0)]);
        kernel::check_quiescent(view.rows, view.header).unwrap();
    }
}

#[test]
fn reserved_producer_row_keeps_admitted_headroom_at_the_counter_boundary() {
    let mut rows = [row(1, u64::MAX, u64::MAX), row(2, 8, 8)];
    rows[0].state = WorkDimensionState {
        attempted: u64::MAX - 3,
        consumed: u64::MAX - 3,
        pending_consumed: 0,
    };
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    let positions = [0];
    let mut producer = view
        .admit_observed(positions, [3], WorkLane::Producer)
        .unwrap();
    {
        let mut reserved = producer.borrow_reserved_producer_row(&mut view).unwrap();
        for _ in 0..3 {
            reserved.complete_unit();
        }
        assert_eq!(reserved.remaining(), 0);
    }
    assert_eq!(counters(&view), [(u64::MAX, u64::MAX, 0), (0, 0, 0)]);
    producer.resolve(&mut view, false).unwrap();
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn reserved_producer_row_rejects_a_tightened_existing_frame_without_completing_it() {
    let mut rows = [row(1, 8, 8), row(2, 8, 8)];
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    let positions = [0];
    let mut producer = view
        .admit_observed(positions, [3], WorkLane::Producer)
        .unwrap();
    view.rows[0].policy.consumed_limit = 2;
    assert!(matches!(
        producer.borrow_reserved_producer_row(&mut view),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 3,
            limit: 2,
        })
    ));
    assert_eq!(counters(&view), [(3, 0, 3), (0, 0, 0)]);
    assert_eq!(producer.remaining, [3]);
    producer.resolve(&mut view, false).unwrap();
    assert_eq!(counters(&view), [(3, 0, 0), (0, 0, 0)]);
}

#[test]
fn fixed_and_direct_state_rows_run_the_same_literal_duplicate_internal_trace() {
    let mut fixed = [row(1, 10, 10), row(2, 10, 10)];
    let mut fixed_header = WorkHeader::new();
    duplicate_internal_trace(&mut WorkView {
        rows: &mut fixed,
        header: &mut fixed_header,
    });

    let mut state = WorkState::new(vec![row(1, 10, 10), row(2, 10, 10)]);
    let mut view = state.view();
    duplicate_internal_trace(&mut view);
}

#[test]
fn denied_admission_commits_all_representable_attempts_with_attempted_precedence() {
    let mut rows = [row(1, 2, 2), row(2, 10, 0)];
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    let positions = [0, 1];
    assert!(matches!(
        view.admit_observed(positions, [3, 1], WorkLane::Producer),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: 1,
            value: 3,
            limit: 2,
        })
    ));
    assert_eq!(counters(&view), [(3, 0, 0), (1, 0, 0)]);
    assert_eq!(view.header.open_envelopes, 0);
}

#[test]
fn overflow_projects_all_rows_before_committing_any_attempt() {
    let mut rows = [row(1, u64::MAX, u64::MAX), row(2, u64::MAX, u64::MAX)];
    rows[0].state.attempted = 1;
    rows[1].state.attempted = u64::MAX;
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    let positions = [0, 1];
    assert!(matches!(
        view.admit_observed(positions, [1, 1], WorkLane::Producer),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: 2,
        })
    ));
    assert_eq!(counters(&view), [(1, 0, 0), (u64::MAX, 0, 0)]);
}

#[test]
fn completion_categories_keep_the_physical_prefix_and_resolve_only_the_suffix() {
    let mut rows = [row(1, 8, 8), row(2, 8, 8)];
    let mut header = WorkHeader::new();
    let mut view = WorkView {
        rows: &mut rows,
        header: &mut header,
    };
    let positions = [0];
    let mut frame = view
        .admit_observed(positions, [4], WorkLane::Producer)
        .unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [5]),
        LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit)
    ));
    assert_eq!(counters(&view), [(4, 0, 4), (0, 0, 0)]);
    view.rows[0].policy.consumed_limit = 2;
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1]),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: 1,
            value: 4,
            limit: 2,
        })
    ));
    assert_eq!(counters(&view), [(4, 1, 3), (0, 0, 0)]);
    assert_eq!(frame.remaining, [3]);
    frame.resolve(&mut view, false).unwrap();
    assert_eq!(counters(&view), [(4, 1, 0), (0, 0, 0)]);
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn zero_and_full_completion_still_own_a_frame_until_explicit_resolution() {
    for amount in [0, 1] {
        let mut state = WorkState::new(vec![row(1, 8, 8)]);
        let positions = [0];
        let mut view = state.view();
        let mut frame = view
            .admit_observed(positions, [amount], WorkLane::Producer)
            .unwrap();
        assert!(matches!(
            frame.complete_batch_with_outcome(&mut view, [amount]),
            LinearWorkCompletion::Completed
        ));
        assert!(matches!(
            kernel::check_quiescent(view.rows, view.header),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        ));
        frame.resolve(&mut view, false).unwrap();
        kernel::check_quiescent(view.rows, view.header).unwrap();
    }
}

#[test]
fn exclusive_entry_rejects_unresolved_zero_full_and_partial_frames() {
    for (amount, completed) in [(0, 0), (3, 3), (3, 1)] {
        let mut owner = ledger();
        {
            let (mut work, _storage) = owner.view().into_exclusive().unwrap();
            let positions = [0];
            let mut frame = work
                .work
                .admit_observed(positions, [amount], WorkLane::Producer)
                .unwrap();
            frame
                .complete_batch_with_outcome(&mut work.work, [completed])
                .into_result()
                .unwrap();
            assert_eq!(frame.remaining, [amount - completed]);
            let _unresolved_frame = frame;
        }
        assert_eq!(owner.work.header.open_envelopes, 1);
        assert!(owner.work.header.producer_open);
        assert_eq!(
            owner.work.rows[0].state,
            WorkDimensionState {
                attempted: amount,
                consumed: completed,
                pending_consumed: amount - completed,
            }
        );
        assert!(matches!(
            owner.view().into_exclusive(),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        ));
    }
}

#[test]
fn internal_reborrow_preserves_its_enclosing_frame_and_external_quiescence_gate() {
    let mut owner = ledger();
    let mut enclosing = {
        let (mut work, _storage) = owner.view().into_exclusive().unwrap();
        let positions = [0];
        work.work
            .admit_observed(positions, [3], WorkLane::Internal)
            .unwrap()
    };
    assert!(matches!(
        owner.view().into_exclusive(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    ));
    {
        let (mut internal, _storage) = owner.split_internal();
        let mut work = internal.reborrow().unwrap();
        let view = &mut work.work;
        let mut share = view.admit_observed([0], [2], WorkLane::Internal).unwrap();
        assert_eq!(view.header.open_envelopes, 2);
        assert!(matches!(
            share.complete_batch_with_outcome(view, [2]),
            LinearWorkCompletion::Completed
        ));
        share.resolve(view, false).unwrap();
        assert_eq!(view.header.open_envelopes, 1);
        assert_eq!(view.rows[0].state.pending_consumed, 3);
        assert!(matches!(
            enclosing.complete_batch_with_outcome(view, [1]),
            LinearWorkCompletion::Completed
        ));
        enclosing.resolve(view, false).unwrap();
    }
    let (work, _storage) = owner.view().into_exclusive().unwrap();
    let state = work.work.rows[0].state;
    assert_eq!(
        (state.attempted, state.consumed, state.pending_consumed),
        (5, 3, 0)
    );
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
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn borrowed_duplicate_positions_retain_the_physical_prefix_and_actual_row_label() {
    let mut state = diagnostic_work();
    let mut view = state.view();
    let mut frame = view
        .admit_observed([2, 0, 2], [2, 1, 3], WorkLane::Producer)
        .unwrap();
    assert!(matches!(
        frame.complete_batch_with_outcome(&mut view, [1, 1, 2]),
        LinearWorkCompletion::Completed
    ));
    view.rows[2].policy.consumed_limit = 4;
    let LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
        class: CounterClass::Consumed,
        dimension,
        value: 5,
        limit: 4,
    }) = frame.complete_batch_with_outcome(&mut view, [0, 0, 1])
    else {
        panic!("expected the applied physical prefix with the actual row's diagnostic");
    };
    assert_eq!(dimension.id, 90);
    assert_eq!(dimension.label, "actual row");
    assert_eq!(frame.remaining, [1, 0, 0]);
    let state = view.rows[2].state;
    assert_eq!(
        (state.attempted, state.consumed, state.pending_consumed),
        (5, 4, 1)
    );
    frame.resolve(&mut view, false).unwrap();
    let first = view.rows[0].state;
    assert_eq!(
        (first.attempted, first.consumed, first.pending_consumed),
        (1, 1, 0)
    );
    assert_eq!(view.rows[1].state, WorkDimensionState::default());
    let state = view.rows[2].state;
    assert_eq!(
        (state.attempted, state.consumed, state.pending_consumed),
        (5, 4, 0)
    );
    kernel::check_quiescent(view.rows, view.header).unwrap();
}

#[test]
fn actual_row_diagnostic_error_outlives_the_borrowed_owner() {
    let failure = {
        let mut state = diagnostic_work();
        let mut view = state.view();
        let Err(cause) = view.charge_attempted([2], [9]) else {
            panic!("expected the representable denied attempt");
        };
        let state = view.rows[2].state;
        assert_eq!(
            (state.attempted, state.consumed, state.pending_consumed),
            (9, 0, 0)
        );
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
fn internal_split_preserves_the_original_rows_header_and_deferred_faults() {
    for mode in [
        WorkMode::Ordinary,
        WorkMode::OrdinarySealed,
        WorkMode::Closed,
    ] {
        let mut owner = ledger();
        owner.work.header.mode = mode;
        owner.work.header.open_envelopes = 1;
        owner.work.header.integrity_fault = true;
        owner.work.rows[0].state = WorkDimensionState {
            attempted: 9,
            consumed: 4,
            pending_consumed: 3,
        };
        let rows = owner.work.rows.as_ptr();
        let header = std::ptr::from_ref(&owner.work.header);
        let (mut internal, _storage) = owner.split_internal();
        let state = internal.read_state();
        assert_eq!(state.rows.as_ptr(), rows);
        assert_eq!(std::ptr::from_ref(state.header), header);
        assert_eq!(state.header.mode, mode);
        assert_eq!(state.header.open_envelopes, 1);
        assert_eq!(state.rows[0].state.attempted, 9);
        assert_eq!(state.rows[0].state.consumed, 4);
        assert_eq!(state.rows[0].state.pending_consumed, 3);
        assert_eq!(
            internal.state.validate_positions([9]),
            Err(LedgerCause::UnknownPosition { position: 9 })
        );
        assert!(matches!(
            internal.read_state().ensure_active(),
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        ));
        assert!(matches!(
            internal.reborrow(),
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        ));
        assert_eq!(internal.state.rows[0].state.attempted, 9);
    }
}

#[test]
fn internal_position_validation_preserves_bounds_integrity_and_mode_precedence() {
    for mode in [
        WorkMode::Ordinary,
        WorkMode::OrdinarySealed,
        WorkMode::Closed,
    ] {
        for integrity_fault in [false, true] {
            for positions in [[0], [1], [9]] {
                let mut state = WorkState::new(vec![row(1, 8, 8), row(2, 8, 8)]);
                state.header.mode = mode;
                state.header.integrity_fault = integrity_fault;
                state.rows[0].state.attempted = 9;
                let expected = if positions == [9] {
                    Err(LedgerCause::UnknownPosition { position: 9 })
                } else if integrity_fault {
                    Err(LedgerCause::FinalSnapshotShapeMismatch)
                } else {
                    match mode {
                        WorkMode::Ordinary => Ok(()),
                        WorkMode::OrdinarySealed => Err(LedgerCause::PublicationAlreadyPending),
                        WorkMode::Closed => Err(LedgerCause::PublicationAlreadyCompleted),
                    }
                };
                assert_eq!(state.as_read().validate_positions(positions), expected);
                let internal = InternalWork::new(state.view());
                assert_eq!(internal.state.validate_positions(positions), expected);
                assert_eq!(internal.state.rows[0].state.attempted, 9);
                assert_eq!(internal.state.rows[1].state, WorkDimensionState::default());
                assert_eq!(internal.state.header.open_envelopes, 0);
            }
        }
    }
}

#[test]
fn internal_root_reborrows_active_internal_and_producer_frames_without_external_entry() {
    for lane in [WorkLane::Internal, WorkLane::Producer] {
        let mut owner = ledger();
        let mut enclosing = {
            let (mut work, _storage) = owner.view().into_exclusive().unwrap();
            let positions = [0];
            work.work.admit_observed(positions, [3], lane).unwrap()
        };
        assert!(matches!(
            owner.view().into_exclusive(),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        ));
        {
            let (mut internal, _storage) = owner.split_internal();
            let share_positions = [0];
            let mut loan = internal.loan();
            let mut work = loan.reborrow().unwrap();
            {
                let mut permission = work.work.reborrow();
                permission.validate_positions(share_positions).unwrap();
                let mut share = permission
                    .admit_observed(share_positions, [2], WorkLane::Internal)
                    .unwrap();
                assert!(matches!(
                    share.complete_batch_with_outcome(&mut permission, [2]),
                    LinearWorkCompletion::Completed
                ));
                share.resolve(&mut permission, false).unwrap();
            }
            assert_eq!(work.work.header.open_envelopes, 1);
            assert!(matches!(
                enclosing.complete_batch_with_outcome(&mut work.work, [1]),
                LinearWorkCompletion::Completed
            ));
            enclosing.resolve(&mut work.work, false).unwrap();
        }
        let (work, _storage) = owner.view().into_exclusive().unwrap();
        assert_eq!(counters(&work.work), [(5, 3, 0), (0, 0, 0)]);
    }
}

#[test]
fn internal_cleanup_releases_pending_suffix_after_a_header_integrity_fault() {
    for lane in [WorkLane::Internal, WorkLane::Producer] {
        let mut state = WorkState::new(vec![row(1, 8, 8), row(2, 8, 8)]);
        let positions = [0];
        let mut frame = {
            let mut view = state.view();
            let mut frame = view.admit_observed(positions, [3], lane).unwrap();
            assert!(matches!(
                frame.complete_batch_with_outcome(&mut view, [1]),
                LinearWorkCompletion::Completed
            ));
            view.header.integrity_fault = true;
            frame
        };
        {
            let mut internal = InternalWork::new(state.view());
            assert!(matches!(
                internal.reborrow(),
                Err(LedgerCause::FinalSnapshotShapeMismatch)
            ));
            assert_eq!(internal.read_state().rows[0].state.pending_consumed, 2);
            frame.resolve(&mut internal.loan().state, false).unwrap();
            assert!(!frame.active);
            assert_eq!(internal.state.rows[0].state.attempted, 3);
            assert_eq!(internal.state.rows[0].state.consumed, 1);
            assert_eq!(internal.state.rows[0].state.pending_consumed, 0);
            assert_eq!(internal.state.rows[1].state, WorkDimensionState::default());
            assert_eq!(internal.state.header.open_envelopes, 0);
            assert!(!internal.state.header.producer_open);
            assert_eq!(
                frame.resolve(&mut internal.state, false),
                Err(LedgerCause::InactiveLinearWorkPermit)
            );
        }
        assert!(state.header.integrity_fault);
        assert_eq!(state.rows[0].state.pending_consumed, 0);
        assert_eq!(
            state.as_read().check_quiescent(),
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        );
    }
}

#[test]
fn internal_cleanup_rejects_a_missing_owned_position_without_indexing_missing_rows() {
    let mut state = WorkState::new(vec![row(1, 8, 8)]);
    let mut frame = {
        let mut internal = InternalWork::new(state.view());
        let positions = [0];
        let mut work = internal.reborrow().unwrap();
        work.work
            .admit_observed(positions, [2], WorkLane::Internal)
            .unwrap()
    };
    state.rows.clear();
    let mut internal = InternalWork::new(state.view());
    assert_eq!(
        frame.resolve(&mut internal.state, false),
        Err(LedgerCause::UnknownPosition { position: 0 })
    );
    assert!(!frame.active);
    assert!(internal.state.header.integrity_fault);
    assert_eq!(
        internal.read_state().check_integrity(),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );
}

#[test]
fn internal_work_borrows_actual_fixed_rows_and_header_through_completion_and_cleanup() {
    let mut rows = [1, 2, 3, 4, 5, 6].map(|dimension| row(dimension, 16, 16));
    let mut header = WorkHeader::new();
    let original_rows = rows.as_ptr();
    let original_header = std::ptr::from_ref(&header);
    {
        let mut internal = InternalWork::new(WorkView {
            rows: &mut rows,
            header: &mut header,
        });
        assert_eq!(internal.read_state().rows.as_ptr(), original_rows);
        assert_eq!(
            std::ptr::from_ref(internal.read_state().header),
            original_header
        );
        let positions = [1, 4];
        let mut frame = {
            let mut work = internal.reborrow().unwrap();
            work.work
                .admit_observed(positions, [3, 4], WorkLane::Internal)
                .unwrap()
        };
        assert_eq!(internal.read_state().rows[1].state.pending_consumed, 3);
        assert_eq!(internal.read_state().rows[4].state.pending_consumed, 4);
        {
            let mut loan = internal.loan();
            let mut work = loan.reborrow().unwrap();
            frame
                .complete_batch_with_outcome(&mut work.work, [2, 1])
                .into_result()
                .unwrap();
        }
        frame.resolve(&mut internal.state, false).unwrap();
        assert!(!frame.active);
        assert_eq!(internal.read_state().header.open_envelopes, 0);
        assert_eq!(
            internal.state.validate_positions([9]),
            Err(LedgerCause::UnknownPosition { position: 9 })
        );
    }
    assert_eq!(rows.as_ptr(), original_rows);
    assert_eq!((rows[1].state.attempted, rows[1].state.consumed), (3, 2));
    assert_eq!((rows[4].state.attempted, rows[4].state.consumed), (4, 1));
    assert!(rows.iter().all(|entry| entry.state.pending_consumed == 0));
    for index in [0, 2, 3, 5] {
        assert_eq!(rows[index].state, WorkDimensionState::default());
    }
    kernel::check_quiescent(&rows, &header).unwrap();
}
