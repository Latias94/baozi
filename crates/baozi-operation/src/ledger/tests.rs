use super::*;
use crate::coordinator::OperationCoordinator;
use crate::{ControlCause, OperationControl, ProgressPhase, ProgressStorageError, ProgressUnit};
use std::sync::atomic::AtomicUsize;

#[derive(Debug)]
struct Owner;

impl OperationOwner for Owner {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Build,
    Finalize,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Dimension {
    Bytes,
    Records,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Progress {
    Work,
    Other,
}

impl ProgressPhase for Progress {
    fn order(self) -> u32 {
        match self {
            Self::Work => 0,
            Self::Other => 1,
        }
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Unit {
    Work,
}

impl ProgressUnit for Unit {
    fn stable_id(self) -> &'static str {
        "work"
    }
}

fn limits() -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        16,
        [
            (
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(16, 16, 16, 16),
            ),
            (Dimension::Records, DimensionPolicy::counter(16, 16, 16)),
        ],
    )
    .expect("test policy")
}

const COMPLETE_PHASES: &[Phase] = &[Phase::Build, Phase::Finalize, Phase::Unknown];

fn test_ledger(limits: LedgerLimits<Dimension>) -> Ledger<Owner, Phase, Dimension> {
    Ledger::try_new(limits, COMPLETE_PHASES).expect("complete test phase catalog")
}

fn storage_backings<P, D>(storage: &DynamicStorage<P, D>) -> [(usize, usize, usize); 5] {
    let state = storage.read();
    [
        (
            state.dimensions.as_ptr() as usize,
            state.dimensions.len(),
            state.dimensions.capacity(),
        ),
        (
            state.phases.as_ptr() as usize,
            state.phases.len(),
            state.phases.capacity(),
        ),
        (
            state.phase_states.as_ptr() as usize,
            state.phase_states.len(),
            state.phase_states.capacity(),
        ),
        (
            state.dimension_snapshot_staging.as_ptr() as usize,
            state.dimension_snapshot_staging.len(),
            state.dimension_snapshot_staging.capacity(),
        ),
        (
            state.phase_snapshot_staging.as_ptr() as usize,
            state.phase_snapshot_staging.len(),
            state.phase_snapshot_staging.capacity(),
        ),
    ]
}

#[test]
fn ledger_owner_identities_stop_at_exhaustion_without_reuse() {
    let sequence = std::sync::atomic::AtomicU64::new(u64::MAX - 1);
    let last = LedgerIdentity::try_next(&sequence).expect("the final fresh identity is available");
    assert_eq!(sequence.load(Ordering::Relaxed), u64::MAX);
    assert_eq!(LedgerIdentity::try_next(&sequence), None);
    assert_eq!(LedgerIdentity::try_next(&sequence), None);
    assert_eq!(sequence.load(Ordering::Relaxed), u64::MAX);

    let ordinary = std::sync::atomic::AtomicU64::new(1);
    let first = LedgerIdentity::try_next(&ordinary).unwrap();
    let second = LedgerIdentity::try_next(&ordinary).unwrap();
    assert_ne!(first, second);
    assert_ne!(second, last);
}

#[test]
fn zero_byte_tokens_admit_one_shared_payload_and_preserve_existing_backing() {
    let mut ledger = test_ledger(limits());
    let before = ledger.state.read().current_administrative_bytes;
    let backings = storage_backings(&ledger.state);
    let shared_bytes = size_of::<Mutex<Option<LedgerState<Phase, Dimension>>>>() as u64;
    ledger.state.write().evidence_byte_limit = before + shared_bytes - 1;
    assert_eq!(
        ledger
            .reserve(Phase::Build, Dimension::Bytes, 0)
            .unwrap_err(),
        LedgerCause::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::SharedStorage,
                value: before + shared_bytes,
                limit: before + shared_bytes - 1,
            },
        }
    );
    assert!(matches!(ledger.state, DynamicStorage::Inline(Some(_))));
    assert_eq!(storage_backings(&ledger.state), backings);
    assert_eq!(ledger.state.read().current_administrative_bytes, before);
    assert_eq!(ledger.state.read().active_reservations, 0);

    ledger.state.write().evidence_byte_limit = before + shared_bytes;
    let first = ledger.reserve(Phase::Build, Dimension::Bytes, 0).unwrap();
    assert_eq!(ledger.state.read().active_reservations, 1);
    let second = ledger.reserve(Phase::Build, Dimension::Bytes, 0).unwrap();
    assert!(Arc::ptr_eq(
        first.core.owner.as_ref().unwrap(),
        second.core.owner.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        ledger.state.shared().unwrap(),
        first.core.owner.as_ref().unwrap()
    ));
    assert_eq!(storage_backings(&ledger.state), backings);
    assert_eq!(ledger.state.read().current_live_bytes, 0);
    assert_eq!(ledger.state.read().active_reservations, 2);
    assert_eq!(
        ledger.state.read().current_administrative_bytes,
        before + shared_bytes
    );
    drop((first, second));
    assert_eq!(ledger.state.read().active_reservations, 0);
    assert_eq!(
        ledger.state.read().current_administrative_bytes,
        before + shared_bytes
    );
}

#[test]
fn empty_transition_preserves_literal_causes_and_never_promotes_inline_storage() {
    let cases = [
        (Phase::Build, Dimension::Bytes, 0, Ok(())),
        (
            Phase::Unknown,
            Dimension::Bytes,
            0,
            Err(LedgerCause::UnknownPhase),
        ),
        (
            Phase::Build,
            Dimension::Unknown,
            0,
            Err(LedgerCause::UnknownDimension {
                dimension: Dimension::Unknown,
            }),
        ),
        (
            Phase::Unknown,
            Dimension::Records,
            0,
            Err(LedgerCause::DimensionNotReservable {
                dimension: Dimension::Records,
            }),
        ),
        (
            Phase::Unknown,
            Dimension::Unknown,
            1,
            Err(LedgerCause::SplitExceedsReservation {
                requested: 1,
                available: 0,
            }),
        ),
    ];
    for promoted in [false, true] {
        for publication in [
            PublicationState::Open,
            PublicationState::Closing,
            PublicationState::Published,
        ] {
            for (phase, dimension, bytes, ordinary) in &cases {
                let mut ledger =
                    Ledger::<Owner, Phase, Dimension>::try_new(limits(), &[Phase::Build]).unwrap();
                if promoted {
                    drop(ledger.reserve(Phase::Build, Dimension::Bytes, 0).unwrap());
                }
                ledger.state.write().publication = publication;
                let before = {
                    let state = ledger.state.read();
                    (
                        state.current_live_bytes,
                        state.peak_live_bytes,
                        state.active_reservations,
                        state.current_administrative_bytes,
                        state.peak_administrative_bytes,
                    )
                };
                let backings = storage_backings(&ledger.state);
                let expected = match (*bytes, publication) {
                    (0, PublicationState::Closing) => Err(LedgerCause::PublicationAlreadyPending),
                    (0, PublicationState::Published) => {
                        Err(LedgerCause::PublicationAlreadyCompleted)
                    }
                    _ => ordinary.clone(),
                };
                assert_eq!(
                    ledger.transition_reservations(&mut [], *phase, *dimension, *bytes),
                    expected
                );
                assert_eq!(ledger.state.shared().is_some(), promoted);
                assert_eq!(storage_backings(&ledger.state), backings);
                let state = ledger.state.read();
                assert_eq!(
                    (
                        state.current_live_bytes,
                        state.peak_live_bytes,
                        state.active_reservations,
                        state.current_administrative_bytes,
                        state.peak_administrative_bytes,
                    ),
                    before
                );
            }
        }
    }
}

#[test]
fn tight_shared_phase_reservation_captures_the_actual_capacity_without_snapshot_allocation() {
    let _guard = test_evidence_allocation_guard();
    for denied in [false, true] {
        let mut ledger = test_ledger(limits());
        let before = ledger.known_administrative_bytes(0).unwrap();
        let peak = ledger.state.read().peak_administrative_bytes;
        let backings = storage_backings(&ledger.state);
        let shared_bytes = size_of::<Mutex<Option<LedgerState<Phase, Dimension>>>>() as u64;
        let expected = before + shared_bytes;
        let limit = expected - u64::from(denied);
        ledger.state.write().evidence_byte_limit = limit;
        test_fail_next_evidence_allocation();
        let reservation = ledger.reserve(Phase::Build, Dimension::Bytes, 1);
        if denied {
            assert!(matches!(
                reservation,
                Err(LedgerCause::Evidence {
                    cause: LedgerEvidenceError::LimitExceeded {
                        purpose: LedgerEvidencePurpose::SharedStorage,
                        value,
                        limit: rejected_limit,
                    }
                }) if value == expected && rejected_limit == limit
            ));
            assert!(ledger.state.shared().is_none());
            assert_eq!(ledger.state.read().current_administrative_bytes, before);
            assert_eq!(ledger.state.read().peak_administrative_bytes, peak);
        } else {
            drop(reservation.unwrap());
            assert!(ledger.state.shared().is_some());
            assert_eq!(ledger.known_administrative_bytes(0), Some(expected));
            assert_eq!(ledger.state.read().current_administrative_bytes, expected);
        }
        assert_eq!(storage_backings(&ledger.state), backings);
        let expected_capture = if denied { before } else { expected };
        let snapshot = ledger.finish().unwrap();
        assert_eq!(snapshot.current_administrative_bytes(), expected_capture);
        assert!(snapshot.has_exact_administrative_coverage());
        assert_eq!(snapshot.current_live_bytes(), 0);
        assert_eq!(snapshot.active_reservations(), 0);
        assert_eq!(snapshot.peak_live_bytes(), u64::from(!denied));
        assert!(test_evidence_allocation_failure_is_armed());
        test_set_evidence_allocation_failure(false);
    }
}

#[test]
fn consuming_direct_work_retains_catalog_shape_failure_before_live_owner_errors() {
    let mut ledger = test_ledger(limits());
    ledger.charge_attempted(Dimension::Records, 3).unwrap();
    ledger.charge_consumed(Dimension::Records, 1).unwrap();
    let reservation = ledger.reserve(Phase::Build, Dimension::Bytes, 1).unwrap();
    ledger.work_catalog.pop();

    let failure = ledger
        .finish()
        .expect_err("catalog corruption must retain dirty evidence");

    assert_eq!(*failure.cause(), LedgerCause::FinalSnapshotShapeMismatch);
    assert_eq!(failure.snapshot().current_live_bytes(), 1);
    assert_eq!(failure.snapshot().active_reservations(), 1);
    let work = failure.snapshot().dimension(Dimension::Records).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (3, 1));
    drop(reservation);
}

#[test]
fn frozen_phase_catalog_rejects_duplicates_instead_of_rewriting_lifecycle_order() {
    let rejected = Ledger::<Owner, Phase, Dimension>::try_new(
        limits(),
        &[Phase::Build, Phase::Finalize, Phase::Build],
    );

    assert!(matches!(rejected, Err(LedgerCause::DuplicatePhase)));
}

#[test]
fn frozen_phase_catalog_prebuilds_complete_final_evidence_shape() {
    let ledger =
        Ledger::<Owner, Phase, Dimension>::try_new(limits(), &[Phase::Build, Phase::Finalize])
            .expect("frozen phase catalog");

    let state = ledger.state.read();
    assert_eq!(state.phases.len(), 2);
    assert_eq!(state.phase_states.len(), 2);
    assert_eq!(state.phase_snapshot_staging.len(), 2);
    assert_eq!(state.phases[0].phase, Phase::Build);
    assert_eq!(state.phases[1].phase, Phase::Finalize);
    assert_eq!(state.phase_snapshot_staging[0].0, Phase::Build);
    assert_eq!(state.phase_snapshot_staging[1].0, Phase::Finalize);
    drop(state);

    assert_eq!(
        ledger.phase_evidence(Phase::Build),
        Some(PhaseSnapshot::default())
    );
    assert_eq!(
        ledger.phase_evidence(Phase::Finalize),
        Some(PhaseSnapshot::default())
    );
}

#[test]
fn frozen_phase_catalog_rejects_unknown_phase_without_allocation_or_counter_mutation() {
    let mut ledger =
        Ledger::<Owner, Phase, Dimension>::try_new(limits(), &[Phase::Build, Phase::Finalize])
            .expect("frozen phase catalog");
    let frozen_catalogue_before = (
        ledger.phase_catalogue.as_ptr(),
        ledger.phase_catalogue.len(),
        ledger.phase_catalogue.capacity(),
    );
    let before = {
        let work = &ledger.work;
        let state = ledger.state.read();
        (
            state.phases.len(),
            state.phases.capacity(),
            state.phase_states.len(),
            state.phase_states.capacity(),
            state.phase_snapshot_staging.len(),
            state.phase_snapshot_staging.capacity(),
            state.current_administrative_bytes,
            state.peak_administrative_bytes,
            state.current_live_bytes,
            state.peak_live_bytes,
            state.active_reservations,
            dimension_snapshot(DimensionState::join(
                work.rows[0].state,
                state.dimensions[0].state,
            )),
        )
    };

    let rejected = ledger.reserve(Phase::Unknown, Dimension::Bytes, 1);

    assert!(matches!(rejected, Err(LedgerCause::UnknownPhase)));
    let after = {
        let work = &ledger.work;
        let state = ledger.state.read();
        (
            state.phases.len(),
            state.phases.capacity(),
            state.phase_states.len(),
            state.phase_states.capacity(),
            state.phase_snapshot_staging.len(),
            state.phase_snapshot_staging.capacity(),
            state.current_administrative_bytes,
            state.peak_administrative_bytes,
            state.current_live_bytes,
            state.peak_live_bytes,
            state.active_reservations,
            dimension_snapshot(DimensionState::join(
                work.rows[0].state,
                state.dimensions[0].state,
            )),
        )
    };
    assert_eq!(after, before);
    assert_eq!(
        (
            ledger.phase_catalogue.as_ptr(),
            ledger.phase_catalogue.len(),
            ledger.phase_catalogue.capacity(),
        ),
        frozen_catalogue_before
    );
}

#[test]
fn aggregate_reservation_preflight_enforces_operation_headroom_without_mutation() {
    let limits = LedgerLimits::new(
        6,
        [(
            Dimension::Bytes,
            DimensionPolicy::reservable_bytes(16, 16, 16, 16),
        )],
    )
    .expect("aggregate preflight policy");
    let mut ledger = Ledger::<Owner, Phase, Dimension>::try_new(limits, &[Phase::Build])
        .expect("aggregate preflight ledger");
    let existing = ledger
        .reserve(Phase::Build, Dimension::Bytes, 2)
        .expect("existing live reservation");
    let before = {
        let state = ledger.state.read();
        (
            state.current_live_bytes,
            state.peak_live_bytes,
            state.active_reservations,
            state.dimensions[0].state,
            state.phase_states[0].current_live_bytes,
            state.phase_states[0].peak_live_bytes,
        )
    };

    assert!(matches!(
        ledger.as_read().preflight_reservation_batch(
            Phase::Build,
            Dimension::Bytes,
            5,
            NonZeroU64::new(2).expect("nonzero batch"),
        ),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension: Dimension::Bytes,
            value: 7,
            limit: 6,
        })
    ));
    let after_rejection = {
        let state = ledger.state.read();
        (
            state.current_live_bytes,
            state.peak_live_bytes,
            state.active_reservations,
            state.dimensions[0].state,
            state.phase_states[0].current_live_bytes,
            state.phase_states[0].peak_live_bytes,
        )
    };
    assert_eq!(after_rejection, before);

    ledger
        .as_read()
        .preflight_reservation_batch(
            Phase::Build,
            Dimension::Bytes,
            4,
            NonZeroU64::new(2).expect("nonzero retry batch"),
        )
        .expect("smaller aggregate remains retryable");
    let after_retry = {
        let state = ledger.state.read();
        (
            state.current_live_bytes,
            state.peak_live_bytes,
            state.active_reservations,
            state.dimensions[0].state,
            state.phase_states[0].current_live_bytes,
            state.phase_states[0].peak_live_bytes,
        )
    };
    assert_eq!(after_retry, before);

    let first = ledger
        .reserve(Phase::Build, Dimension::Bytes, 2)
        .expect("first preflighted item");
    let second = ledger
        .reserve(Phase::Build, Dimension::Bytes, 2)
        .expect("second preflighted item");
    assert_eq!(ledger.test_probe().current_live_bytes(), 6);
    drop((first, second, existing));
    assert_eq!(ledger.test_probe().current_live_bytes(), 0);
}

fn phase_shape_probe(
    ledger: &Ledger<Owner, Phase, Dimension>,
) -> (Vec<usize>, Option<Phase>, u64, u64) {
    let state = ledger.state.read();
    (
        state
            .phases
            .iter()
            .map(|entry| entry.state_position)
            .collect(),
        state.last_completed_phase,
        state.current_administrative_bytes,
        state.peak_administrative_bytes,
    )
}

#[test]
fn phase_catalog_shape_faults_reject_direct_completion_and_snapshot_without_mutation() {
    for duplicate in [false, true] {
        let mut ledger =
            Ledger::<Owner, Phase, Dimension>::try_new(limits(), &[Phase::Build, Phase::Finalize])
                .unwrap();
        {
            let mut state = ledger.state.write();
            state.phases[1].state_position = if duplicate {
                state.phases[0].state_position
            } else {
                state.phase_states.len()
            };
        }
        let before = phase_shape_probe(&ledger);
        assert_eq!(
            ledger.try_snapshot(),
            Err(LedgerEvidenceError::PhaseCatalogShapeMismatch)
        );
        assert_eq!(
            ledger.check_direct_output(),
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        );
        assert_eq!(
            ledger.finish_direct_output(),
            Err(LedgerCause::FinalSnapshotShapeMismatch)
        );
        assert_eq!(phase_shape_probe(&ledger), before);
    }
}

#[test]
fn frozen_dimension_count_matches_the_canonical_dimension_vocabulary() {
    let limits = limits();

    assert_eq!(limits.dimension_count(), 2);
    assert!(limits.dimension(Dimension::Bytes).is_some());
    assert!(limits.dimension(Dimension::Records).is_some());
}

#[test]
fn consumed_batch_is_atomic_and_aggregates_duplicate_dimensions() {
    let mut ledger = test_ledger(limits());
    ledger
        .charge_attempted(Dimension::Bytes, 2)
        .expect("byte work must be admitted");
    ledger
        .charge_attempted(Dimension::Records, 1)
        .expect("record work must be admitted");

    assert!(matches!(
        ledger.charge_consumed_batch(&[
            (Dimension::Bytes, 1),
            (Dimension::Bytes, 1),
            (Dimension::Records, 2),
        ]),
        Err(LedgerCause::ConsumedExceedsAttempted {
            dimension: Dimension::Records,
            consumed: 2,
            attempted: 1,
        })
    ));
    assert_eq!(
        ledger
            .dimension_evidence(Dimension::Bytes)
            .expect("byte evidence")
            .consumed(),
        0,
        "a later batch failure must not retain an earlier charge"
    );
    assert_eq!(
        ledger
            .dimension_evidence(Dimension::Records)
            .expect("record evidence")
            .consumed(),
        0
    );

    assert!(matches!(
        ledger.charge_consumed_batch(&[(Dimension::Records, 1), (Dimension::Bytes, 1),]),
        Err(LedgerCause::ConsumedBatchOutOfOrder {
            previous: Dimension::Records,
            dimension: Dimension::Bytes,
        })
    ));

    ledger
        .charge_consumed_batch(&[
            (Dimension::Bytes, 1),
            (Dimension::Bytes, 1),
            (Dimension::Records, 1),
        ])
        .expect("the admitted batch must commit");
    assert_eq!(
        ledger
            .dimension_evidence(Dimension::Bytes)
            .expect("byte evidence")
            .consumed(),
        2
    );
    assert_eq!(
        ledger
            .dimension_evidence(Dimension::Records)
            .expect("record evidence")
            .consumed(),
        1
    );
}

#[test]
fn linear_work_admission_records_attempted_before_consumed_completion() {
    let mut ledger = test_ledger(limits());

    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [3], WorkLane::Internal)
            .expect("three linear work units fit both counters");
        (layout, frame)
    };
    let admitted = ledger
        .dimension_evidence(Dimension::Records)
        .expect("admitted work evidence");
    assert_eq!((admitted.attempted(), admitted.consumed()), (3, 0));

    frame
        .complete_batch_with_outcome(
            &layout,
            &mut ledger.split_internal().0.reborrow().unwrap().work,
            [2],
        )
        .into_result()
        .expect("the completed prefix fits the admitted envelope");
    let prefix = ledger
        .dimension_evidence(Dimension::Records)
        .expect("completed-prefix evidence");
    assert_eq!((prefix.attempted(), prefix.consumed()), (3, 2));

    frame
        .complete_batch_with_outcome(
            &layout,
            &mut ledger.split_internal().0.reborrow().unwrap().work,
            [1],
        )
        .into_result()
        .expect("the exact completed suffix fits the admitted envelope");
    let complete = ledger
        .dimension_evidence(Dimension::Records)
        .expect("completed linear work evidence");
    assert_eq!((complete.attempted(), complete.consumed()), (3, 3));
    assert!(matches!(
        ledger.as_read().check_work_quiescent(),
        Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
    ));
    assert_eq!(frame.remaining, [0]);
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, false)
        .expect("fully completed work still needs explicit resolution");
    ledger.as_read().check_work_quiescent().unwrap();
}

#[test]
fn linear_work_admission_preserves_attempted_when_consumed_capacity_is_short() {
    let constrained = LedgerLimits::new(
        16,
        [(Dimension::Records, DimensionPolicy::counter(4, 2, 0))],
    )
    .expect("linear work limits");
    let mut ledger = test_ledger(constrained);

    let admission = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        layout.admit_observed(&mut work.work, [3], WorkLane::Internal)
    };
    assert!(matches!(
        admission,
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    let rejected = ledger
        .dimension_evidence(Dimension::Records)
        .expect("rejected admission evidence");
    assert_eq!(
        (rejected.attempted(), rejected.consumed()),
        (3, 0),
        "consumed preflight rejection must retain attempted-only evidence"
    );
}

#[test]
fn linear_work_batch_aggregates_one_dimension_before_recording_attempted() {
    let constrained = LedgerLimits::new(
        16,
        [(Dimension::Records, DimensionPolicy::counter(4, 1, 0))],
    )
    .expect("linear batch limits");
    let mut ledger = test_ledger(constrained);

    let admission = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records, Dimension::Records])
            .unwrap();
        layout.admit_observed(&mut work.work, [1, 1], WorkLane::Internal)
    };
    assert!(matches!(
        admission,
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 2,
            limit: 1,
        })
    ));
    let rejected = ledger
        .dimension_evidence(Dimension::Records)
        .expect("rejected batch evidence");
    assert_eq!(
        (rejected.attempted(), rejected.consumed()),
        (2, 0),
        "a rejected batch retains its exact attempted envelope without fabricating completion"
    );
}

#[test]
fn linear_work_batch_aggregate_overflow_is_side_effect_free() {
    let mut ledger = test_ledger(limits());

    let admission = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Bytes, Dimension::Bytes])
            .unwrap();
        layout.admit_observed(&mut work.work, [u64::MAX, 1], WorkLane::Internal)
    };
    assert!(matches!(
        admission,
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
        })
    ));
    let unchanged = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("overflow dimension evidence");
    assert_eq!((unchanged.attempted(), unchanged.consumed()), (0, 0));
}

#[test]
fn linear_work_group_completion_commits_every_dimension_under_one_preflight() {
    let mut ledger = test_ledger(limits());
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Bytes, Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [3, 4], WorkLane::Internal)
            .expect("the grouped work envelope is admitted");
        (layout, frame)
    };

    let completion = frame.complete_batch_with_outcome(
        &layout,
        &mut ledger.split_internal().0.reborrow().unwrap().work,
        [2, 3],
    );
    assert!(completion.into_result().is_ok());

    let bytes = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence");
    let records = ledger
        .dimension_evidence(Dimension::Records)
        .expect("record evidence");
    assert_eq!((bytes.attempted(), bytes.consumed()), (3, 2));
    assert_eq!((records.attempted(), records.consumed()), (4, 3));
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, false)
        .expect("release only the grouped unfinished suffix");
}

#[test]
fn linear_work_group_completion_rejects_the_whole_invalid_prefix() {
    let mut ledger = test_ledger(limits());
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Bytes, Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [3, 4], WorkLane::Internal)
            .expect("the grouped work envelope is admitted");
        (layout, frame)
    };

    assert!(matches!(
        frame.complete_batch_with_outcome(
            &layout,
            &mut ledger.split_internal().0.reborrow().unwrap().work,
            [2, 5],
        ),
        LinearWorkCompletion::NotCompleted(LedgerCause::InactiveLinearWorkPermit)
    ));

    let bytes = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence");
    let records = ledger
        .dimension_evidence(Dimension::Records)
        .expect("record evidence");
    assert_eq!((bytes.attempted(), bytes.consumed()), (3, 0));
    assert_eq!((records.attempted(), records.consumed()), (4, 0));
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, false)
        .expect("an invalid prefix must leave the admitted suffix releasable");
}

#[test]
fn linear_work_group_completion_preserves_every_prefix_after_competing_observed_work() {
    let constrained = LedgerLimits::new(
        16,
        [
            (Dimension::Bytes, DimensionPolicy::counter(3, 2, 0)),
            (Dimension::Records, DimensionPolicy::counter(3, 3, 0)),
        ],
    )
    .expect("grouped pending observed-work limits");
    let mut ledger = test_ledger(constrained);
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Bytes, Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [2, 2], WorkLane::Internal)
            .expect("the grouped frame reserves both consumed envelopes");
        (layout, frame)
    };

    assert!(matches!(
        ledger.charge_observed_batch(&[(Dimension::Bytes, 1)]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Bytes,
            value: 3,
            limit: 2,
        })
    ));
    ledger
        .charge_observed_batch(&[(Dimension::Records, 1)])
        .expect("the second competing action also completes before grouped completion");
    assert!(matches!(
        frame.complete_batch_with_outcome(
            &layout,
            &mut ledger.split_internal().0.reborrow().unwrap().work,
            [1, 1],
        ),
        LinearWorkCompletion::CompletedWithLedgerFailure(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Bytes,
            value: 3,
            limit: 2,
        })
    ));
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, false)
        .expect("resolve the unfinished suffix after the applied failure");

    let snapshot = ledger
        .finish()
        .expect("the terminal projection failure preserves a valid final evidence shape");
    let bytes = snapshot
        .dimension(Dimension::Bytes)
        .expect("final byte evidence");
    let records = snapshot
        .dimension(Dimension::Records)
        .expect("final record evidence");
    assert_eq!((bytes.attempted(), bytes.consumed()), (3, 2));
    assert_eq!((records.attempted(), records.consumed()), (3, 2));
}

#[test]
fn linear_work_pending_capacity_prevents_oversell_and_partial_finish_releases_the_suffix() {
    let constrained = LedgerLimits::new(
        16,
        [(Dimension::Records, DimensionPolicy::counter(8, 2, 0))],
    )
    .expect("pending-work limits");
    let mut ledger = test_ledger(constrained);
    let (layout, mut first) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        let first = layout
            .admit_observed(&mut work.work, [2], WorkLane::Internal)
            .expect("the first frame reserves the complete consumed envelope");
        (layout, first)
    };

    let competing = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        layout.admit_observed(&mut work.work, [1], WorkLane::Internal)
    };
    assert!(matches!(
        competing,
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    assert!(matches!(
        ledger
            .as_read()
            .preflight_repeated_observed_batch(&[(Dimension::Records, 1)], NonZeroU64::MIN,),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    let reserved = ledger
        .dimension_evidence(Dimension::Records)
        .expect("pending-work evidence");
    assert_eq!(
        (reserved.attempted(), reserved.consumed()),
        (3, 0),
        "rejected admission and preflight paths cannot fabricate completed work"
    );
    {
        let state = &ledger.work;
        let entry = state
            .rows
            .iter()
            .find(|entry| entry.dimension == Dimension::Records)
            .expect("record dimension remains frozen");
        assert_eq!(entry.state.pending_consumed, 2);
        assert_eq!(state.header.open_envelopes, 1);
    }

    ledger
        .split_internal()
        .0
        .resolve(layout, &mut first, false)
        .unwrap();
    {
        let state = &ledger.work;
        let entry = state
            .rows
            .iter()
            .find(|entry| entry.dimension == Dimension::Records)
            .expect("record dimension remains frozen");
        assert_eq!(entry.state.pending_consumed, 0);
        assert_eq!(state.header.open_envelopes, 0);
    }
    ledger
        .charge_consumed(Dimension::Records, 1)
        .expect("explicit partial finish releases the pending suffix");
}

#[test]
fn linear_completion_preserves_prefix_after_competing_observed_work() {
    let constrained = LedgerLimits::new(
        16,
        [(Dimension::Records, DimensionPolicy::counter(3, 2, 0))],
    )
    .expect("pending observed-work limits");
    let mut ledger = test_ledger(constrained);
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [2], WorkLane::Internal)
            .expect("the linear frame reserves the consumed envelope");
        (layout, frame)
    };

    assert!(matches!(
        ledger.charge_observed_batch(&[(Dimension::Records, 1)]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    let rejected = ledger
        .dimension_evidence(Dimension::Records)
        .expect("the rejected observed prefix remains visible");
    assert_eq!((rejected.attempted(), rejected.consumed()), (3, 1));

    assert!(matches!(
        frame
            .complete_batch_with_outcome(
                &layout,
                &mut ledger.split_internal().0.reborrow().unwrap().work,
                [1],
            )
            .into_result(),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    assert!(matches!(
        frame
            .complete_batch_with_outcome(
                &layout,
                &mut ledger.split_internal().0.reborrow().unwrap().work,
                [1],
            )
            .into_result(),
        Err(LedgerCause::InactiveLinearWorkPermit)
    ));
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, false)
        .unwrap();
    {
        let state = &ledger.work;
        let entry = state
            .rows
            .iter()
            .find(|entry| entry.dimension == Dimension::Records)
            .expect("record dimension remains frozen");
        assert_eq!(entry.state.pending_consumed, 0);
        assert_eq!(state.header.open_envelopes, 0);
        assert!(!state.header.integrity_fault);
    }
    let snapshot = ledger
        .finish()
        .expect("the terminal Ledger cause does not corrupt final evidence shape");
    let records = snapshot
        .dimension(Dimension::Records)
        .expect("the final snapshot exposes the committed prefix");
    assert_eq!((records.attempted(), records.consumed()), (3, 2));
}

#[test]
fn abandoned_linear_frame_preserves_observed_prefix_but_rejects_finalization() {
    let constrained = LedgerLimits::new(
        16,
        [(Dimension::Records, DimensionPolicy::counter(3, 2, 0))],
    )
    .expect("pending observed-work limits");
    let mut ledger = test_ledger(constrained);
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [2], WorkLane::Internal)
            .expect("the linear frame reserves the consumed envelope");
        (layout, frame)
    };

    assert!(matches!(
        ledger.charge_observed_batch(&[(Dimension::Records, 1)]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Consumed,
            dimension: Dimension::Records,
            value: 3,
            limit: 2,
        })
    ));
    ledger
        .split_internal()
        .0
        .resolve(layout, &mut frame, true)
        .expect("abandonment releases pending capacity and latches the integrity fault");
    {
        let state = &ledger.work;
        assert_eq!(state.rows[0].state.pending_consumed, 0);
        assert_eq!(state.header.open_envelopes, 0);
        assert!(state.header.integrity_fault);
    }

    let error = ledger
        .finish()
        .expect_err("abandoning a frame faults finalization even after releasing pending capacity");
    assert_eq!(error.cause(), &LedgerCause::FinalSnapshotShapeMismatch);
    let records = error
        .snapshot()
        .dimension(Dimension::Records)
        .expect("the final snapshot exposes the observed prefix");
    assert_eq!((records.attempted(), records.consumed()), (3, 1));
}

#[test]
fn unresolved_linear_work_frame_blocks_direct_completion_and_final_snapshot() {
    for (admitted, completed) in [(1, 0), (1, 1), (0, 0)] {
        let mut ledger = test_ledger(limits());
        {
            let (mut internal, _) = ledger.split_internal();
            let layout = internal.bind_ordinary([Dimension::Records]).unwrap();
            let mut frame = layout
                .admit_observed(
                    &mut internal.reborrow().unwrap().work,
                    [admitted],
                    WorkLane::Producer,
                )
                .expect("the producer envelope is admitted even when empty");
            frame
                .complete_batch_with_outcome(
                    &layout,
                    &mut internal.reborrow().unwrap().work,
                    [completed],
                )
                .into_result()
                .unwrap();
        }

        assert!(matches!(
            ledger.check_direct_output(),
            Err(LedgerCause::OutstandingLinearWorkPermits { count: 1 })
        ));
        let error = ledger
            .finish()
            .expect_err("unresolved ownership must fail closed even with no pending capacity");
        assert_eq!(
            error.cause(),
            &LedgerCause::OutstandingLinearWorkPermits { count: 1 }
        );
        let evidence = error
            .snapshot()
            .dimension(Dimension::Records)
            .expect("final failure retains record evidence");
        assert_eq!(
            (evidence.attempted(), evidence.consumed()),
            (admitted, completed)
        );
    }
}

#[test]
fn corrupt_pending_frame_release_rejects_final_snapshot() {
    let mut ledger = test_ledger(limits());
    let (layout, mut frame) = {
        let (mut work, layout) = ledger
            .view()
            .bind_internal_work([Dimension::Records])
            .unwrap();
        let frame = layout
            .admit_observed(&mut work.work, [1], WorkLane::Internal)
            .expect("one work unit is admitted");
        (layout, frame)
    };
    {
        let state = &mut ledger.work;
        let entry = state
            .rows
            .iter_mut()
            .find(|entry| entry.dimension == Dimension::Records)
            .expect("record dimension remains frozen");
        entry.state.pending_consumed = 0;
    }
    assert_eq!(
        ledger.split_internal().0.resolve(layout, &mut frame, false),
        Err(LedgerCause::FinalSnapshotShapeMismatch)
    );

    let error = ledger
        .finish()
        .expect_err("a corrupted frame release must fault final evidence");
    assert_eq!(error.cause(), &LedgerCause::FinalSnapshotShapeMismatch);
}

#[test]
fn observed_batch_preserves_the_ordered_non_refundable_prefix_on_failure() {
    let mut ledger = test_ledger(limits());
    ledger
        .charge_attempted(Dimension::Records, 16)
        .expect("record attempted budget must reach its exact limit");

    assert!(matches!(
        ledger.charge_observed_batch(&[(Dimension::Bytes, 1), (Dimension::Records, 1)]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Records,
            value: 17,
            limit: 16,
        })
    ));
    let bytes = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence");
    assert_eq!(bytes.attempted(), 1);
    assert_eq!(bytes.consumed(), 1);
    let records = ledger
        .dimension_evidence(Dimension::Records)
        .expect("record evidence");
    assert_eq!(records.attempted(), 17);
    assert_eq!(records.consumed(), 0);
}

#[test]
fn repeated_observed_preflight_aggregates_duplicate_dimensions_without_mutation() {
    let ledger = test_ledger(limits());
    let exact = NonZeroU64::new(8).expect("exact repetition count");

    ledger
        .as_read()
        .preflight_repeated_observed_batch(&[(Dimension::Bytes, 1), (Dimension::Bytes, 1)], exact)
        .expect("two charges repeated eight times fit the exact limit");
    let unchanged = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence");
    assert_eq!(unchanged.attempted(), 0);
    assert_eq!(unchanged.consumed(), 0);

    ledger
        .as_read()
        .preflight_repeated_observed_batch(
            &[(Dimension::Bytes, 0), (Dimension::Bytes, 0)],
            NonZeroU64::new(u64::MAX).expect("maximum repetition count"),
        )
        .expect("zero work remains zero for every nonzero repetition count");
    let zero_unchanged = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence after zero-work preflight");
    assert_eq!(zero_unchanged.attempted(), 0);
    assert_eq!(zero_unchanged.consumed(), 0);

    let excess = NonZeroU64::new(9).expect("excess repetition count");
    assert!(matches!(
        ledger.as_read().preflight_repeated_observed_batch(
            &[(Dimension::Bytes, 1), (Dimension::Bytes, 1)],
            excess,
        ),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 18,
            limit: 16,
        })
    ));
    let still_unchanged = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("byte evidence after rejection");
    assert_eq!(still_unchanged.attempted(), 0);
    assert_eq!(still_unchanged.consumed(), 0);
}

#[test]
fn repeated_observed_preflight_binds_distinct_dimensions_and_checks_arithmetic() {
    let ledger = test_ledger(limits());
    ledger
        .as_read()
        .preflight_repeated_observed_batch(
            &[(Dimension::Bytes, 1), (Dimension::Records, 2)],
            NonZeroU64::new(8).expect("repetition count"),
        )
        .expect("distinct dimensions fit their exact limits");

    assert!(matches!(
        ledger.as_read().preflight_repeated_observed_batch(
            &[(Dimension::Unknown, 1), (Dimension::Bytes, 1)],
            NonZeroU64::new(1).expect("repetition count"),
        ),
        Err(LedgerCause::UnknownDimension {
            dimension: Dimension::Unknown,
        })
    ));
    assert!(matches!(
        ledger.as_read().preflight_repeated_observed_batch(
            &[(Dimension::Bytes, u64::MAX), (Dimension::Records, 1)],
            NonZeroU64::new(2).expect("repetition count"),
        ),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
        })
    ));
    assert!(matches!(
        ledger.as_read().preflight_repeated_observed_batch(
            &[(Dimension::Bytes, u64::MAX), (Dimension::Bytes, 1)],
            NonZeroU64::new(1).expect("repetition count"),
        ),
        Err(LedgerCause::ArithmeticOverflow {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
        })
    ));
    for dimension in [Dimension::Bytes, Dimension::Records] {
        let evidence = ledger
            .dimension_evidence(dimension)
            .expect("preflight dimension evidence");
        assert_eq!(evidence.attempted(), 0);
        assert_eq!(evidence.consumed(), 0);
    }
}

#[test]
fn dimension_policy_tightening_is_monotonic_and_preserves_existing_evidence() {
    let mut ledger = test_ledger(limits());
    ledger
        .tighten_dimension_policy(
            Dimension::Bytes,
            DimensionPolicy::reservable_bytes(8, 8, 8, 8),
        )
        .expect("the initial policy must tighten");
    ledger
        .tighten_dimension_policy(
            Dimension::Bytes,
            DimensionPolicy::reservable_bytes(12, 12, 12, 12),
        )
        .expect("a numerical relaxation request must preserve the tighter policy");
    ledger
        .charge_attempted(Dimension::Bytes, 8)
        .expect("the tightened attempted limit remains usable");
    assert!(matches!(
        ledger.charge_attempted(Dimension::Bytes, 1),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 8,
        })
    ));

    let reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, 4)
        .expect("live state below the tightened bound must remain admitted");
    let before = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("dimension evidence must remain available");
    assert!(matches!(
        ledger.tighten_dimension_policy(
            Dimension::Bytes,
            DimensionPolicy::reservable_bytes(7, 7, 7, 3),
        ),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 7,
        })
    ));
    assert_eq!(
        ledger
            .dimension_evidence(Dimension::Bytes)
            .expect("failed admission must preserve exact evidence"),
        before,
        "policy tightening must not fabricate a second ledger or rewrite prior evidence"
    );
    assert!(matches!(
        ledger.charge_attempted(Dimension::Bytes, 0),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 7,
        })
    ));
    assert!(matches!(
        ledger.tighten_dimension_policy(Dimension::Bytes, DimensionPolicy::counter(7, 7, 7)),
        Err(LedgerCause::DimensionPolicyShapeMismatch {
            dimension: Dimension::Bytes,
        })
    ));
    drop(reservation);
}

#[test]
fn failed_snapshot_allocation_releases_only_its_owned_evidence_admission() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    for over_envelope in [false, true] {
        let mut ledger = test_ledger(limits());
        let reservation = ledger.reserve(Phase::Build, Dimension::Bytes, 3).unwrap();
        ledger
            .charge_observed_batch(&[(Dimension::Bytes, 2)])
            .unwrap();
        let before = {
            let state = ledger.state.read();
            (
                state.current_administrative_bytes,
                state.peak_administrative_bytes,
            )
        };
        if over_envelope {
            test_fail_next_evidence_over_envelope();
        } else {
            test_set_evidence_allocation_failure(true);
        }
        let failure = ledger
            .try_snapshot()
            .expect_err("snapshot allocation must fail");
        if over_envelope {
            assert!(matches!(
                failure,
                LedgerEvidenceError::Capacity {
                    purpose: LedgerEvidencePurpose::Snapshot,
                    cause: CapacityPlanError::CapacityEnvelopeViolated { .. },
                }
            ));
        } else {
            assert!(matches!(
                failure,
                LedgerEvidenceError::AllocationFailed {
                    purpose: LedgerEvidencePurpose::Snapshot,
                    ..
                }
            ));
        }
        {
            let state = ledger.state.read();
            assert_eq!(state.current_administrative_bytes, before.0);
            assert!(state.peak_administrative_bytes >= before.1);
            assert!(state.peak_administrative_bytes > before.0);
            assert_eq!(state.current_live_bytes, 3);
            assert_eq!(state.active_reservations, 1);
        }
        let snapshot = ledger
            .try_snapshot()
            .expect("owned failure cleanup permits a later snapshot");
        assert_eq!(snapshot.current_administrative_bytes(), before.0);
        let bytes = snapshot.dimension(Dimension::Bytes).unwrap();
        assert_eq!(
            (
                bytes.attempted(),
                bytes.consumed(),
                bytes.current_live_bytes()
            ),
            (2, 2, 3)
        );
        drop(reservation);
        let expected_administration = ledger.known_administrative_bytes(0).unwrap();
        assert_eq!(
            ledger.finish().unwrap().current_administrative_bytes(),
            expected_administration
        );
    }
}

#[test]
fn snapshot_postallocation_work_failure_releases_admission_and_preserves_other_owners() {
    let mut ledger = test_ledger(limits());
    let reservation = ledger.reserve(Phase::Build, Dimension::Bytes, 3).unwrap();
    ledger
        .charge_observed_batch(&[(Dimension::Records, 2)])
        .unwrap();
    let evidence_before = ledger.state.read().current_administrative_bytes;
    ledger.work.header.integrity_fault = true;
    assert!(matches!(
        ledger.try_snapshot(),
        Err(LedgerEvidenceError::SnapshotShapeMismatch)
    ));
    assert_eq!(
        ledger.work.rows[1].state,
        WorkDimensionState {
            attempted: 2,
            consumed: 2,
            pending_consumed: 0,
        }
    );
    {
        let state = ledger.state.read();
        assert_eq!(state.current_administrative_bytes, evidence_before);
        assert!(state.peak_administrative_bytes > evidence_before);
        assert_eq!(state.current_live_bytes, 3);
        assert_eq!(state.active_reservations, 1);
    }
    drop(reservation);
    let error = ledger
        .finish()
        .expect_err("the work integrity fault remains terminal");
    assert_eq!(error.cause(), &LedgerCause::FinalSnapshotShapeMismatch);
    let records = error.snapshot().dimension(Dimension::Records).unwrap();
    assert_eq!((records.attempted(), records.consumed()), (2, 2));
}

#[test]
fn combined_snapshot_admission_failure_preserves_exact_evidence_accounting() {
    let mut ledger = test_ledger(limits());
    let (evidence_before, peak_before, original_limit) = {
        let mut state = ledger.state.write();
        let dimension_plan =
            CapacityPlan::for_type::<(Dimension, DimensionSnapshot)>(0, 0, state.dimensions.len())
                .expect("dimension snapshot capacity plan");
        let dimension_envelope = dimension_plan
            .envelope_delta_bytes()
            .expect("dimension snapshot envelope");
        let evidence_before = state.current_administrative_bytes;
        let peak_before = state.peak_administrative_bytes;
        let original_limit = state.evidence_byte_limit;
        state.evidence_byte_limit = evidence_before
            .checked_add(dimension_envelope)
            .expect("dimension snapshot fits the test limit");
        (evidence_before, peak_before, original_limit)
    };

    let error = ledger
        .try_snapshot()
        .expect_err("the combined snapshot envelope must exceed the tightened limit");
    assert!(matches!(
        error,
        LedgerEvidenceError::LimitExceeded {
            purpose: LedgerEvidencePurpose::Snapshot,
            ..
        }
    ));

    {
        let mut state = ledger.state.write();
        assert_eq!(
            state.current_administrative_bytes, evidence_before,
            "failed snapshot storage must release its complete local accounting"
        );
        assert_eq!(
            state.peak_administrative_bytes, peak_before,
            "atomic admission rejection occurs before either snapshot allocation"
        );
        state.evidence_byte_limit = original_limit;
    }
    assert_eq!(
        ledger
            .try_snapshot()
            .expect("a later snapshot remains usable")
            .current_administrative_bytes(),
        evidence_before
    );
}

#[test]
fn injected_allocator_failure_releases_current_evidence_but_preserves_peak() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    let mut values = Vec::<u64>::new();
    let mut current = 0;
    let mut peak = 0;
    test_set_evidence_allocation_failure(true);
    let error = try_grow_evidence_vec(
        &mut values,
        1,
        &mut current,
        &mut peak,
        1024,
        LedgerEvidencePurpose::Snapshot,
    )
    .expect_err("injected allocation failure");
    assert!(matches!(
        error,
        LedgerEvidenceError::AllocationFailed {
            purpose: LedgerEvidencePurpose::Snapshot,
            requested_bytes: 8,
        }
    ));
    assert_eq!(values.capacity(), 0);
    assert_eq!(current, 0);
    assert_eq!(peak, 8);
}

#[test]
fn injected_over_envelope_failure_preserves_non_empty_local_vec_and_accounting() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    let mut values = Vec::with_capacity(2);
    values.extend([11_u64, 22]);
    let original_values = values.clone();
    let original_len = values.len();
    let original_capacity = values.capacity();
    let original_bytes = capacity_bytes(&values).expect("test capacity bytes");
    let mut current = original_bytes;
    let mut peak = original_bytes;

    test_fail_next_evidence_over_envelope();
    let error = try_grow_evidence_vec(
        &mut values,
        original_capacity.saturating_add(1),
        &mut current,
        &mut peak,
        u64::MAX,
        LedgerEvidencePurpose::Snapshot,
    )
    .expect_err("injected post-allocation envelope violation");

    assert!(matches!(
        error,
        LedgerEvidenceError::Capacity {
            purpose: LedgerEvidencePurpose::Snapshot,
            cause: CapacityPlanError::CapacityEnvelopeViolated { .. },
        }
    ));
    assert_eq!(values, original_values);
    assert_eq!(values.len(), original_len);
    assert_eq!(values.capacity(), original_capacity);
    assert_eq!(current, original_bytes);
    assert!(peak > original_bytes);
}

#[test]
fn replacement_growth_accounts_the_complete_transient_candidate() {
    let mut values = Vec::with_capacity(2);
    values.extend([11_u64, 22]);
    let original_values = values.clone();
    let original_bytes = capacity_bytes(&values).expect("test capacity bytes");
    let desired_capacity = values.capacity().saturating_add(1);
    let replacement_plan =
        CapacityPlan::for_type::<u64>(0, 0, desired_capacity).expect("replacement capacity plan");
    let replacement_envelope_bytes = replacement_plan
        .envelope_delta_bytes()
        .expect("replacement envelope bytes");
    let mut current = original_bytes;
    let mut peak = original_bytes;

    try_grow_evidence_vec(
        &mut values,
        desired_capacity,
        &mut current,
        &mut peak,
        u64::MAX,
        LedgerEvidencePurpose::Snapshot,
    )
    .expect("replacement growth");

    assert_eq!(values, original_values);
    assert!(values.capacity() >= desired_capacity);
    assert_eq!(
        current,
        capacity_bytes(&values).expect("replacement capacity bytes")
    );
    assert_eq!(
        peak,
        original_bytes + replacement_envelope_bytes,
        "the old backing and complete candidate envelope overlap at allocation time"
    );
}

#[test]
fn shared_growth_rejects_missing_ownership_and_underreserved_accounting_before_allocation() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    for promoted in [false, true] {
        for underreserved in [false, true] {
            let mut ledger = test_ledger(limits());
            if promoted {
                drop(ledger.reserve(Phase::Build, Dimension::Bytes, 0).unwrap());
            }
            let original_owner = ledger.state.shared().cloned();
            let baseline = ledger.state.read().current_administrative_bytes;
            let mut values = vec![11_u64, 22];
            let original_pointer = values.as_ptr();
            let original_capacity = values.capacity();
            let owned_bytes = capacity_bytes(&values).expect("tracked backing capacity");
            let mut retained_bytes = if underreserved { owned_bytes } else { 0 };
            let before = {
                let mut state = ledger.state.write();
                if underreserved {
                    // Inject corrupt aggregate coverage while the vector's own charge is exact.
                    state.current_administrative_bytes = owned_bytes - 1;
                } else {
                    state.current_administrative_bytes += owned_bytes;
                    state.peak_administrative_bytes = state
                        .peak_administrative_bytes
                        .max(state.current_administrative_bytes);
                }
                (
                    state.current_administrative_bytes,
                    state.peak_administrative_bytes,
                )
            };
            test_set_evidence_allocation_failure(true);
            let error = super::evidence::try_grow_selected_evidence_vec(
                StorageOwner(&mut ledger.state),
                &mut values,
                original_capacity + 1,
                &mut retained_bytes,
                LedgerEvidencePurpose::Progress,
            )
            .expect_err("invalid coverage must reject before allocating a candidate");
            let expected = if underreserved {
                LedgerEvidenceError::Capacity {
                    purpose: LedgerEvidencePurpose::Progress,
                    cause: CapacityPlanError::CapacityOverflow,
                }
            } else {
                LedgerEvidenceError::TrackedStorageCoverageMismatch {
                    purpose: LedgerEvidencePurpose::Progress,
                    retained_bytes: 0,
                    capacity_bytes: owned_bytes,
                }
            };
            assert_eq!(error, expected);
            assert_eq!(values, [11, 22]);
            assert_eq!(values.as_ptr(), original_pointer);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(retained_bytes, if underreserved { owned_bytes } else { 0 });
            assert_eq!(ledger.state.shared().is_some(), promoted);
            if let Some(original) = original_owner {
                assert!(Arc::ptr_eq(ledger.state.shared().unwrap(), &original));
            }
            {
                let state = ledger.state.read();
                assert_eq!(
                    (
                        state.current_administrative_bytes,
                        state.peak_administrative_bytes
                    ),
                    before
                );
            }
            assert!(
                test_evidence_allocation_failure_is_armed(),
                "coverage validation precedes allocation"
            );
            test_set_evidence_allocation_failure(false);
            drop(values);
            if !underreserved {
                release_evidence(&mut ledger.state.write(), owned_bytes);
                assert_eq!(ledger.state.read().current_administrative_bytes, baseline);
            }
        }
    }
}

#[test]
fn zero_sized_shared_storage_preserves_the_existing_ledger_evidence_charge() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    for promoted in [false, true] {
        let mut ledger = test_ledger(limits());
        if promoted {
            drop(ledger.reserve(Phase::Build, Dimension::Bytes, 0).unwrap());
        }
        let original_owner = ledger.state.shared().cloned();
        let before = {
            let state = ledger.state.read();
            (
                state.current_administrative_bytes,
                state.peak_administrative_bytes,
            )
        };
        assert_eq!(ledger.known_administrative_bytes(0), Some(before.0));
        let mut values = vec![(), ()];
        let original_pointer = values.as_ptr();
        let original_capacity = values.capacity();
        let mut retained_bytes = 0;
        test_set_evidence_allocation_failure(true);
        super::evidence::try_grow_selected_evidence_vec(
            StorageOwner(&mut ledger.state),
            &mut values,
            usize::MAX,
            &mut retained_bytes,
            LedgerEvidencePurpose::Progress,
        )
        .expect("zero-sized storage already has logical capacity");
        assert_eq!(values, [(), ()]);
        assert_eq!(values.as_ptr(), original_pointer);
        assert_eq!(values.capacity(), original_capacity);
        assert_eq!(retained_bytes, 0);
        assert_eq!(ledger.state.shared().is_some(), promoted);
        if let Some(original) = original_owner {
            assert!(Arc::ptr_eq(ledger.state.shared().unwrap(), &original));
        }
        let state = ledger.state.read();
        assert_eq!(
            (
                state.current_administrative_bytes,
                state.peak_administrative_bytes
            ),
            before
        );
        assert!(
            test_evidence_allocation_failure_is_armed(),
            "zero-sized growth creates no replacement backing"
        );
        test_set_evidence_allocation_failure(false);
    }
}

#[test]
fn injected_progress_allocation_failure_is_atomic_and_latched() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    let limits = limits();
    let mut coordinator = OperationCoordinator::<Owner, Phase, Progress, Unit, Dimension>::try_new(
        OperationControl::default(),
        limits,
        COMPLETE_PHASES,
    )
    .expect("complete test phase catalog");
    let frozen_administrative_bytes = coordinator
        .try_ledger_snapshot()
        .expect("complete frozen evidence baseline")
        .current_administrative_bytes();

    test_set_evidence_allocation_failure(true);
    let error = coordinator
        .report_progress(Progress::Work, Unit::Work, 1, None)
        .expect_err("injected progress allocation failure");
    assert!(matches!(
        error,
        ControlCause::ProgressStorage {
            cause: ProgressStorageError::Evidence {
                cause: LedgerEvidenceError::AllocationFailed {
                    purpose: LedgerEvidencePurpose::Progress,
                    ..
                }
            }
        }
    ));
    assert_eq!(coordinator.poll(), Err(error.clone()));

    let interim = coordinator
        .try_ledger_snapshot()
        .expect("allocation failure leaves capturable evidence");
    assert_eq!(
        interim.current_administrative_bytes(),
        frozen_administrative_bytes,
        "failed growth must roll back current evidence bytes"
    );
    assert!(
        interim.peak_administrative_bytes() > frozen_administrative_bytes,
        "the rejected allocator envelope remains visible in the high-water mark"
    );

    let expected_administration = coordinator.known_administrative_bytes().unwrap();
    assert_eq!(expected_administration, frozen_administrative_bytes);
    let failure = coordinator
        .finish()
        .expect_err("the accepted progress failure remains terminal");
    let (cause, final_snapshot) = failure.into_parts();
    assert_eq!(cause, crate::PublicationCause::Control(error));
    assert_eq!(
        final_snapshot.current_administrative_bytes(),
        expected_administration
    );
    assert!(final_snapshot.peak_administrative_bytes() > frozen_administrative_bytes);
}

#[test]
fn injected_progress_over_envelope_failure_preserves_storage_and_releases_on_finish() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    let limits = limits();
    let mut coordinator = OperationCoordinator::<Owner, Phase, Progress, Unit, Dimension>::try_new(
        OperationControl::default(),
        limits,
        COMPLETE_PHASES,
    )
    .expect("complete test phase catalog");
    coordinator
        .report_progress(Progress::Work, Unit::Work, 1, None)
        .expect("initial progress state");
    let frozen_administrative_bytes = coordinator
        .try_ledger_snapshot()
        .expect("progress evidence baseline")
        .current_administrative_bytes();

    test_fail_next_evidence_over_envelope();
    let error = coordinator
        .report_progress(Progress::Other, Unit::Work, 1, None)
        .expect_err("injected post-allocation envelope violation");
    assert!(matches!(
        &error,
        ControlCause::ProgressStorage {
            cause: ProgressStorageError::Evidence {
                cause: LedgerEvidenceError::Capacity {
                    purpose: LedgerEvidencePurpose::Progress,
                    cause: CapacityPlanError::CapacityEnvelopeViolated { .. },
                }
            }
        }
    ));
    assert_eq!(coordinator.poll(), Err(error.clone()));
    assert_eq!(
        coordinator.reported_progress(Progress::Work, Unit::Work),
        Some((1, None)),
        "failed replacement must leave the previous progress entry intact"
    );
    let interim = coordinator
        .try_ledger_snapshot()
        .expect("terminal coordinator retains capturable evidence");
    assert_eq!(
        interim.current_administrative_bytes(),
        frozen_administrative_bytes,
        "failed growth must restore current evidence exactly"
    );
    assert!(
        interim.peak_administrative_bytes() > frozen_administrative_bytes,
        "the transient candidate envelope remains visible in the high-water mark"
    );

    let expected_administration = coordinator.known_administrative_bytes().unwrap();
    assert_eq!(expected_administration, frozen_administrative_bytes);
    let failure = coordinator
        .finish()
        .expect_err("the envelope failure remains terminal");
    let (cause, final_snapshot) = failure.into_parts();
    assert_eq!(cause, crate::PublicationCause::Control(error));
    assert_eq!(
        final_snapshot.current_administrative_bytes(),
        expected_administration
    );
}

#[test]
fn finalization_never_enters_the_evidence_allocator() {
    let _guard = EVIDENCE_ALLOCATION_TEST_LOCK
        .lock()
        .expect("allocation test lock");
    let mut ledger = test_ledger(limits());
    let reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, 1)
        .expect("live reservation");
    drop(reservation);
    test_set_evidence_allocation_failure(true);
    let evidence = ledger
        .dimension_evidence(Dimension::Bytes)
        .expect("scalar evidence is allocation-free");
    assert_eq!(evidence.current_live_bytes(), 0);
    assert!(test_evidence_allocation_failure_is_armed());
    let expected_administration = ledger.known_administrative_bytes(0).unwrap();
    let snapshot = ledger.finish().expect("clean finalization");
    assert_eq!(
        snapshot.current_administrative_bytes(),
        expected_administration
    );
    assert!(test_evidence_allocation_failure_is_armed());
    test_set_evidence_allocation_failure(false);

    let mut ledger = test_ledger(limits());
    let reservation = ledger
        .reserve(Phase::Build, Dimension::Bytes, 1)
        .expect("retained reservation");
    let expected_administration = ledger.known_administrative_bytes(0).unwrap();
    test_set_evidence_allocation_failure(true);
    let error = ledger
        .finish()
        .expect_err("live state is an invariant failure");
    assert_eq!(error.snapshot().current_live_bytes(), 1);
    assert_eq!(
        error.snapshot().current_administrative_bytes(),
        expected_administration
    );
    assert!(test_evidence_allocation_failure_is_armed());
    test_set_evidence_allocation_failure(false);
    drop(reservation);
}

static PANIC_ON_BOUND_ORD: AtomicBool = AtomicBool::new(false);
static REVERSE_BOUND_ORD: AtomicBool = AtomicBool::new(false);
static BOUND_ORD_COMPARISONS_REMAINING: AtomicUsize = AtomicUsize::new(usize::MAX);
static BOUND_ORD_COMPARISON_COUNT: AtomicUsize = AtomicUsize::new(0);
static PANIC_ON_BOUND_LOOKUP_TARGET: AtomicUsize = AtomicUsize::new(usize::MAX);
static BOUND_ORD_TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy)]
struct StatefulOrd(u8);

impl PartialEq for StatefulOrd {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for StatefulOrd {}

impl PartialOrd for StatefulOrd {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for StatefulOrd {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        BOUND_ORD_COMPARISON_COUNT.fetch_add(1, Ordering::SeqCst);
        assert_ne!(
            PANIC_ON_BOUND_LOOKUP_TARGET.load(Ordering::SeqCst),
            usize::from(other.0),
            "injected lookup comparator panic"
        );
        assert!(
            !PANIC_ON_BOUND_ORD.load(Ordering::SeqCst),
            "operation called owner-defined Ord after positions were bound"
        );
        let remaining = BOUND_ORD_COMPARISONS_REMAINING.load(Ordering::SeqCst);
        if remaining != usize::MAX {
            assert_ne!(
                remaining, 0,
                "operation called owner-defined Ord after its lookup preflight"
            );
            BOUND_ORD_COMPARISONS_REMAINING.fetch_sub(1, Ordering::SeqCst);
        }
        let ordering = self.0.cmp(&other.0);
        if REVERSE_BOUND_ORD.load(Ordering::SeqCst) {
            ordering.reverse()
        } else {
            ordering
        }
    }
}

fn stateful_ord_limits() -> LedgerLimits<StatefulOrd> {
    LedgerLimits::new(
        u64::MAX,
        [(
            StatefulOrd(7),
            DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX, u64::MAX)
                .with_published_outcome_evidence_limit(u64::MAX),
        )],
    )
    .expect("stateful Ord test policy")
}

fn stateful_multi_dimension_limits() -> LedgerLimits<StatefulOrd> {
    let policy = DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX, u64::MAX)
        .with_published_outcome_evidence_limit(u64::MAX);
    LedgerLimits::new(
        u64::MAX,
        [(StatefulOrd(7), policy), (StatefulOrd(9), policy)],
    )
    .expect("stateful multi-dimension test policy")
}

fn stateful_ledger(
    limits: LedgerLimits<StatefulOrd>,
    phases: &[StatefulOrd],
) -> Ledger<Owner, StatefulOrd, StatefulOrd> {
    Ledger::try_new(limits, phases).expect("complete stateful phase catalog")
}

#[test]
fn consumed_batch_never_compares_owner_keys_after_its_lookup_preflight() {
    let _guard = BOUND_ORD_TEST_LOCK.lock().expect("bound Ord test lock");
    let first = StatefulOrd(7);
    let second = StatefulOrd(9);
    let mut ledger = stateful_ledger(stateful_multi_dimension_limits(), &[StatefulOrd(2)]);
    ledger.charge_attempted(first, 1).unwrap();
    ledger.charge_attempted(second, 1).unwrap();
    let (mut work, roles) = ledger
        .view()
        .bind_internal_work([first, first, second])
        .expect("all keys bind once");
    let comparisons = BOUND_ORD_COMPARISON_COUNT.load(Ordering::SeqCst);
    PANIC_ON_BOUND_ORD.store(true, Ordering::SeqCst);
    let charged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        work.complete_direct(roles, [0, 1, 1])
    }));
    PANIC_ON_BOUND_ORD.store(false, Ordering::SeqCst);
    charged
        .expect("bound completion must not compare keys")
        .expect("completed work fits");
    assert_eq!(
        BOUND_ORD_COMPARISON_COUNT.load(Ordering::SeqCst),
        comparisons
    );
    let work = &ledger.work;
    for row in &work.rows {
        assert_eq!(
            row.state,
            WorkDimensionState {
                attempted: 1,
                consumed: 1,
                pending_consumed: 0,
            }
        );
    }
}

fn probe_values<P, D>(probe: &LedgerTestProbe<P, D>) -> (u64, u64) {
    (probe.active_reservations(), probe.current_live_bytes())
}

#[test]
fn reservation_transition_never_compares_owner_keys_after_its_lookup_preflight() {
    let _guard = BOUND_ORD_TEST_LOCK.lock().expect("bound Ord test lock");
    let phase = StatefulOrd(2);
    let dimension = StatefulOrd(7);
    let mut ledger = stateful_ledger(stateful_ord_limits(), &[phase]);
    let probe = ledger.test_probe();
    let first = ledger
        .reserve(phase, dimension, 2)
        .expect("first transition source");
    let second = ledger
        .reserve(phase, dimension, 3)
        .expect("second transition source");
    let mut reservations = [first, second];

    BOUND_ORD_COMPARISONS_REMAINING.store(2, Ordering::SeqCst);
    let transition = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ledger.transition_reservations(&mut reservations, phase, dimension, 4)
    }));
    let remaining = BOUND_ORD_COMPARISONS_REMAINING.swap(usize::MAX, Ordering::SeqCst);

    assert_eq!(
        remaining, 0,
        "dimension and phase lookup must each compare once"
    );
    transition
        .expect("transition compared owner keys after releasing source bytes")
        .expect("same-dimension transition must succeed");
    assert_eq!(reservations[0].bytes(), 2);
    assert_eq!(reservations[1].bytes(), 2);
    assert_eq!(probe_values(&probe), (2, 4));
    drop(reservations);
    assert_eq!(probe_values(&probe), (0, 0));
}

#[test]
fn reservation_construction_binds_keys_once_and_resize_uses_only_bound_positions() {
    let _guard = BOUND_ORD_TEST_LOCK.lock().expect("bound Ord test lock");
    let phase = StatefulOrd(2);
    let dimension = StatefulOrd(7);
    let mut ledger = stateful_ledger(stateful_ord_limits(), &[phase]);

    BOUND_ORD_COMPARISONS_REMAINING.store(2, Ordering::SeqCst);
    let reservation = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ledger.reserve(phase, dimension, 3)
    }));
    let remaining = BOUND_ORD_COMPARISONS_REMAINING.swap(usize::MAX, Ordering::SeqCst);
    assert_eq!(
        remaining, 0,
        "reservation admission resolves dimension and phase exactly once"
    );
    let mut reservation = reservation
        .expect("reservation admission repeated an owner-key lookup")
        .expect("predeclared reservation must fit");

    PANIC_ON_BOUND_ORD.store(true, Ordering::SeqCst);
    let resize = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ledger.resize_reservation(&mut reservation, 5)
    }));
    PANIC_ON_BOUND_ORD.store(false, Ordering::SeqCst);
    resize
        .expect("resize compared keys already bound into the reservation")
        .expect("bound reservation resize must fit");
    assert_eq!(reservation.bytes(), 5);
    assert_eq!(ledger.test_probe().current_live_bytes(), 5);
    drop(reservation);
    assert_eq!(ledger.test_probe().current_live_bytes(), 0);
}

#[test]
fn consumed_batch_binds_every_dimension_before_its_numeric_mutation_tail() {
    let _guard = BOUND_ORD_TEST_LOCK.lock().expect("bound Ord test lock");
    let first = StatefulOrd(7);
    let second = StatefulOrd(9);
    let charges = [(first, 1), (second, 1)];
    {
        let mut ledger = stateful_ledger(stateful_multi_dimension_limits(), &[StatefulOrd(2)]);
        ledger.charge_attempted(first, 2).unwrap();
        ledger.charge_attempted(second, 2).unwrap();
        ledger.charge_consumed(first, 1).unwrap();
        let before = [ledger.work.rows[0].state, ledger.work.rows[1].state];
        PANIC_ON_BOUND_LOOKUP_TARGET.store(usize::from(second.0), Ordering::SeqCst);
        let binding = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ledger.charge_consumed_batch(&charges)
        }));
        PANIC_ON_BOUND_LOOKUP_TARGET.store(usize::MAX, Ordering::SeqCst);
        assert!(
            binding.is_err(),
            "the second key must panic before numeric mutation"
        );
        assert!(
            ledger
                .state
                .shared()
                .is_none_or(|state| !state.is_poisoned()),
            "key comparison must not hold the storage mutex"
        );
        let observation = &ledger.work;
        assert_eq!(
            [observation.rows[0].state, observation.rows[1].state],
            before
        );
        assert_eq!(observation.header.open_envelopes, 0);
        ledger
            .work
            .check_integrity(ledger.work_catalog.len())
            .expect("binding panic preserves numeric integrity");
        ledger
            .charge_consumed_batch(&charges)
            .expect("restoring the comparator permits the unchanged batch to complete");
        let work = &ledger.work;
        assert_eq!(
            work.rows[0].state,
            WorkDimensionState {
                attempted: 2,
                consumed: 2,
                pending_consumed: 0,
            }
        );
        assert_eq!(
            work.rows[1].state,
            WorkDimensionState {
                attempted: 2,
                consumed: 1,
                pending_consumed: 0,
            }
        );
    }
}

#[test]
fn internal_split_keeps_storage_rejection_ahead_of_deferred_numeric_binding() {
    let mut ledger = test_ledger(limits());
    assert!(ledger.charge_attempted(Dimension::Records, 17).is_err());
    ledger.seal_ordinary_work().unwrap();
    ledger.work.header.integrity_fault = true;

    {
        let (internal, mut storage) = ledger.split_internal();
        let prepared = internal.bind_ordinary([Dimension::Unknown]);
        assert!(matches!(
            storage.reserve(Phase::Build, Dimension::Unknown, 1),
            Err(LedgerCause::PublicationAlreadyPending)
        ));
        assert!(matches!(
            prepared,
            Err(LedgerCause::UnknownDimension {
                dimension: Dimension::Unknown,
            })
        ));
        assert_eq!(storage.planning_state().current_live_bytes(), 0);
        assert_eq!(storage.planning_state().active_reservations(), 0);
    }
    let work = &ledger.work;
    assert_eq!(work.rows[1].state.attempted, 17);
    assert_eq!(work.rows[1].state.consumed, 0);
    assert_eq!(work.rows[1].state.pending_consumed, 0);
}

#[test]
fn exclusive_storage_planning_observes_independent_live_reservation_release() {
    let mut ledger = test_ledger(limits());
    let first = ledger.reserve(Phase::Build, Dimension::Bytes, 2).unwrap();
    let before = ledger.as_read().planning_state();
    let (_, mut storage) = ledger.split_internal();
    assert_eq!(
        storage.planning_state().current_live_bytes(),
        before.current_live_bytes()
    );
    assert_eq!(
        storage.planning_state().active_reservations(),
        before.active_reservations()
    );
    let second = storage
        .reborrow()
        .reserve(Phase::Build, Dimension::Bytes, 3)
        .unwrap();
    assert_eq!(storage.planning_state().current_live_bytes(), 5);
    assert_eq!(storage.planning_state().active_reservations(), 2);
    drop(first);
    assert_eq!(storage.planning_state().current_live_bytes(), 3);
    assert_eq!(storage.planning_state().active_reservations(), 1);
    drop(second);
    assert_eq!(storage.planning_state().current_live_bytes(), 0);
    assert_eq!(storage.planning_state().active_reservations(), 0);
}
