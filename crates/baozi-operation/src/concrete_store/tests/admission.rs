use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Polls(Arc<AtomicUsize>);

impl crate::CancellationSignal for Polls {
    fn is_cancelled(&self) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        false
    }
}

#[test]
fn startup_rejects_phase_before_dimension_without_running_control_callbacks() {
    for foreign in [false, true] {
        for bad_phase in [0, 1, 2] {
            let factory = test_factory();
            let (_domain, keys) = test_vocabulary();
            let (_foreign_domain, foreign_keys) = test_vocabulary();
            let rejected_phase = if foreign {
                foreign_keys.phase
            } else {
                keys.unregistered_phase
            };
            let rejected_dimension = if foreign {
                foreign_keys.dimension
            } else {
                keys.unregistered_dimension
            };
            let mut policy = execution_policy(keys);
            policy.work_dimension = rejected_dimension;
            if bad_phase == 1 {
                policy.phase = rejected_phase;
            }
            let snapshot_phase = if bad_phase == 2 {
                rejected_phase
            } else {
                keys.snapshot_phase
            };
            let polls = Arc::new(AtomicUsize::new(0));
            let events = Arc::new(AtomicUsize::new(0));
            let observed = Arc::clone(&events);
            let control = OperationControl::default()
                .with_cancellation(Polls(Arc::clone(&polls)))
                .with_progress_observer(move |_| {
                    observed.fetch_add(1, Ordering::SeqCst);
                    crate::ProgressDecision::Continue
                });
            let result = TestOperation::try_new(
                control,
                direct_limits(keys, 8),
                &[keys.phase, keys.snapshot_phase],
                test_account(&factory),
                RetainedStoreSharePlan::new(keys.share_dimension, keys.share_dimension),
                policy,
                snapshot_phase,
            );
            let cause = match result {
                Err(cause) => cause,
                Ok(_) => panic!("startup accepted unregistered labels"),
            };
            assert_eq!(
                cause,
                StoreRuntimeError::Ledger(if bad_phase == 0 {
                    LedgerCause::UnknownDimension {
                        dimension: rejected_dimension,
                    }
                } else {
                    LedgerCause::UnknownPhase
                })
            );
            assert_eq!(polls.load(Ordering::SeqCst), 0);
            assert_eq!(events.load(Ordering::SeqCst), 0);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }
}

#[test]
fn initial_storage_rejects_missing_and_foreign_labels_before_work_or_physical_admission() {
    for foreign in [false, true] {
        for reject_phase in [false, true] {
            let factory = test_factory();
            let polls = Arc::new(AtomicUsize::new(0));
            let (mut operation, keys) = direct_operation(
                OperationControl::default().with_cancellation(Polls(Arc::clone(&polls))),
                test_account(&factory),
                8,
            );
            let (_foreign_domain, foreign_keys) = test_vocabulary();
            let phase = if reject_phase {
                if foreign {
                    foreign_keys.phase
                } else {
                    keys.unregistered_phase
                }
            } else {
                keys.phase
            };
            let dimension = if foreign {
                foreign_keys.dimension
            } else {
                keys.unregistered_dimension
            };
            let before_account = operation.account().snapshot();
            let before_share = operation
                .raw
                .as_ref()
                .unwrap()
                .dimension(keys.share_dimension);
            let result = operation.reserve_initial_storage(phase, dimension, 8, 1);
            let expected = StoreRuntimeError::Ledger(if reject_phase {
                LedgerCause::UnknownPhase
            } else {
                LedgerCause::UnknownDimension { dimension }
            });
            assert_eq!(result.as_ref().err(), Some(&expected));
            assert_eq!(operation.account().snapshot(), before_account);
            assert_eq!(
                operation
                    .raw
                    .as_ref()
                    .unwrap()
                    .dimension(keys.share_dimension),
                before_share
            );
            assert_eq!(polls.load(Ordering::SeqCst), 0);
            drop(result);
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }
}

#[test]
fn frozen_phase_catalog_allocation_failure_never_enters_control_callbacks() {
    let _guard = crate::ledger::test_evidence_allocation_guard();
    let factory = test_factory();
    let (_domain, keys) = test_vocabulary();
    let polls = Arc::new(AtomicUsize::new(0));
    let before_catalogs = crate::ledger::test_phase_catalog_construction_entries();
    let limits = direct_limits(keys, 8);
    crate::ledger::test_fail_next_evidence_allocation();
    let result = TestOperation::try_new(
        OperationControl::default().with_cancellation(Polls(Arc::clone(&polls))),
        limits,
        &[keys.phase, keys.snapshot_phase],
        test_account(&factory),
        RetainedStoreSharePlan::new(keys.share_dimension, keys.share_dimension),
        execution_policy(keys),
        keys.snapshot_phase,
    );
    assert!(matches!(
        result,
        Err(StoreRuntimeError::Ledger(LedgerCause::Evidence { .. }))
    ));
    assert_eq!(
        crate::ledger::test_phase_catalog_construction_entries(),
        before_catalogs + 1
    );
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
