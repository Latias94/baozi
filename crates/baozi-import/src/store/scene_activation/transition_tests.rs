//! Failure pivots keep the original numerical root and actual typed Scene ownership.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use baozi_operation::{CancellationToken, ControlCause, ProgressDecision};

use super::super::tests::{
    request_scene_body, run_scene_body, submit_invalid_parent, submit_two_node,
};
use super::super::{ImportStoreInvocationRoot, ImportStoreTerminalClass};
use super::*;
use crate::ledger::ImportOperationControl;
use crate::limits::ResourceLimits;

#[test]
fn a_late_terminal_cancellation_preserves_the_already_selected_ledger_failure() {
    let cancellation = CancellationToken::new();
    let mut invocation_root = ImportStoreInvocationRoot::new();
    let (prepared, account) = run_scene_body(
        &mut invocation_root,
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
        terminal.evidence().cause().class(),
        ImportStoreTerminalClass::Ledger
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
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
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
    let mut root = ImportStoreInvocationRoot::new();
    let (prepared, account) = run_scene_body(
        &mut root,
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
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn terminal_cancellation_supplements_the_original_semantic_rejection() {
    let cancellation = CancellationToken::new();
    let mut root = ImportStoreInvocationRoot::new();
    let (prepared, account) = run_scene_body(
        &mut root,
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
        terminal.evidence().cause().class(),
        ImportStoreTerminalClass::Control
    );
    assert!(matches!(
        terminal.control_cause(),
        Some(ControlCause::Cancelled { .. })
    ));
    assert!(matches!(
        &terminal,
        ImportStoreTerminalOutcome::MinimalFallback {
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
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn foreign_candidates_are_rejected_before_final_control_on_the_original_roots() {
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
    let mut left_root = ImportStoreInvocationRoot::new();
    let mut right_root = ImportStoreInvocationRoot::new();
    let (left, left_account) = request_scene_body(
        &mut left_root,
        ResourceLimits::default(),
        control(),
        ImportParserOutcome::Accepted,
        |session, _| submit_two_node(session).unwrap(),
    );
    let (right, right_account) = request_scene_body(
        &mut right_root,
        ResourceLimits::default(),
        control(),
        ImportParserOutcome::Accepted,
        |session, _| submit_two_node(session).unwrap(),
    );
    let (left_operation, mut left_request) = left.unwrap();
    let (right_operation, mut right_request) = right.unwrap();
    std::mem::swap(&mut left_request.pending, &mut right_request.pending);
    let left = finish_scene(left_operation, left_request).unwrap();
    let right = finish_scene(right_operation, right_request).unwrap();
    assert!(!left.is_success());
    assert!(!right.is_success());
    assert_eq!(left.evidence().committed_scene_publications(), 0);
    assert_eq!(right.evidence().committed_scene_publications(), 0);
    assert_eq!(final_events.load(Ordering::Acquire), 0);
    drop((left, right));
    for account in [left_account, right_account] {
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }
}
