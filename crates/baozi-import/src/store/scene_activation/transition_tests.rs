//! Rejected completion keeps the original operation and destroys actual typed Scene ownership.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use baozi_operation::{CancellationToken, ControlCause, ProgressDecision};

use super::super::tests::{
    request_scene_body, run_scene_body, submit_invalid_parent, submit_two_node, terminal_failure,
};
use super::*;
use crate::ledger::{ImportOperationControl, ImportTerminalFailureClass};
use crate::limits::ResourceLimits;

#[test]
fn a_late_terminal_cancellation_preserves_the_already_selected_ledger_failure() {
    let cancellation = CancellationToken::new();

    let (prepared, factory) = run_scene_body(
        ResourceLimits::default(),
        ImportOperationControl::default().with_cancellation(cancellation.clone()),
        ImportParserOutcome::Rejected,
        |session, _account| {
            session
                .with_root_execution(|execution| {
                    execution
                        .tighten_dimension_policy(
                            crate::ImportDimension::Records,
                            baozi_operation::DimensionPolicy::counter(0, 0, 0),
                        )
                        .unwrap();
                    assert!(matches!(
                        execution.charge_attempted(crate::ImportDimension::Records, 1),
                        Err(ImportStoreHostError::Ledger(
                            baozi_operation::LedgerCause::LimitExceeded {
                                dimension: crate::ImportDimension::Records,
                                ..
                            }
                        ))
                    ));
                    Ok::<_, ImportStoreHostError>(())
                })
                .unwrap();
            cancellation.cancel();
        },
    );
    let terminal = prepared.unwrap();
    assert_eq!(
        terminal_failure(terminal.evidence()).class(),
        ImportTerminalFailureClass::Ledger
    );
    assert!(matches!(
        terminal.control_cause(),
        Some(ControlCause::Cancelled {
            origin: baozi_operation::CancellationOrigin::Signal
        })
    ));
    let records = terminal
        .evidence()
        .dimension(crate::ImportDimension::Records)
        .unwrap();
    assert_eq!((records.attempted(), records.consumed()), (1, 0));
    assert_eq!(terminal.evidence().committed_scene_publications(), 0);
    drop(terminal);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn final_progress_rejection_drops_the_real_candidate_without_publication() {
    let final_observed = Arc::new(AtomicBool::new(false));
    let observed = Arc::clone(&final_observed);
    let control = ImportOperationControl::default().with_progress_observer(
        move |event: baozi_operation::ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Finalize {
                observed.store(true, Ordering::Release);
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );

    let (prepared, factory) = run_scene_body(
        ResourceLimits::default(),
        control,
        ImportParserOutcome::Accepted,
        |session, _| submit_two_node(session).unwrap(),
    );
    let terminal = prepared.unwrap();
    assert!(final_observed.load(Ordering::Acquire));
    assert!(!terminal.is_success());
    assert!(terminal.control_cause().is_some());
    assert_eq!(terminal.evidence().committed_scene_publications(), 0);
    assert_eq!(terminal.evidence().current_live_bytes(), 0);
    assert_eq!(terminal.evidence().active_reservations(), 0);
    drop(terminal);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn terminal_cancellation_supplements_the_original_semantic_rejection() {
    let cancellation = CancellationToken::new();

    let (prepared, factory) = run_scene_body(
        ResourceLimits::default(),
        ImportOperationControl::default().with_cancellation(cancellation.clone()),
        ImportParserOutcome::Rejected,
        |session, _| {
            assert!(matches!(
                submit_invalid_parent(session),
                Err(ImportStoreActivationError::SceneValidation(_))
            ));
            cancellation.cancel();
        },
    );
    let terminal = prepared.unwrap();
    assert_eq!(
        terminal_failure(terminal.evidence()).class(),
        ImportTerminalFailureClass::Control
    );
    assert!(matches!(
        terminal.control_cause(),
        Some(ControlCause::Cancelled { .. })
    ));
    assert!(matches!(
        &terminal,
        ImportStoreTerminalOutcome::Failure {
            cause_authority: ImportStoreFailureCauseAuthority::SceneValidation(
                baozi_core::SceneValidationError::ParentOutOfRange {
                    node: 1,
                    parent: 2,
                    node_count: 2
                }
            ),
            ..
        }
    ));
    assert_eq!(terminal.evidence().committed_scene_publications(), 0);
    assert_eq!(terminal.evidence().current_live_bytes(), 0);
    assert_eq!(terminal.evidence().active_reservations(), 0);
    drop(terminal);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn foreign_candidates_finish_on_the_original_operations_without_publication() {
    let final_events = Arc::new(AtomicUsize::new(0));
    let control = || {
        let events = Arc::clone(&final_events);
        ImportOperationControl::default().with_progress_observer(
            move |event: baozi_operation::ProgressEvent<
                ImportProgressPhase,
                ImportProgressUnit,
            >| {
                if event.phase() == ImportProgressPhase::Finalize {
                    events.fetch_add(1, Ordering::AcqRel);
                }
                ProgressDecision::Continue
            },
        )
    };

    let (left, left_account) = request_scene_body(
        ResourceLimits::default(),
        control(),
        ImportParserOutcome::Accepted,
        |session, _| submit_two_node(session).unwrap(),
    );
    let (right, right_account) = request_scene_body(
        ResourceLimits::default(),
        control(),
        ImportParserOutcome::Accepted,
        |session, _| submit_two_node(session).unwrap(),
    );
    let mut left = left;
    let mut right = right;
    std::mem::swap(&mut left.pending, &mut right.pending);
    let left = finish_scene(left).unwrap();
    let right = finish_scene(right).unwrap();
    assert!(!left.is_success());
    assert!(!right.is_success());
    assert_eq!(
        terminal_failure(left.evidence()).class(),
        ImportTerminalFailureClass::ProductGraph
    );
    assert_eq!(
        terminal_failure(right.evidence()).class(),
        ImportTerminalFailureClass::ProductGraph
    );
    assert_eq!(left.evidence().committed_scene_publications(), 0);
    assert_eq!(right.evidence().committed_scene_publications(), 0);
    assert_eq!(left.evidence().current_live_bytes(), 0);
    assert_eq!(right.evidence().current_live_bytes(), 0);
    assert_eq!(final_events.load(Ordering::Acquire), 2);
    drop((left, right));
    for factory in [left_account, right_account] {
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
