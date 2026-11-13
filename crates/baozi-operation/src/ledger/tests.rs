use super::*;

#[derive(Debug)]
struct Owner;
impl OperationOwner for Owner {}

// Labels are diagnostic row data; no ordering implementation is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dimension {
    Bytes,
    Records,
}
const BYTES: usize = 0;
const RECORDS: usize = 1;
fn limits() -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        16,
        [
            (
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(16, 16, 16),
            ),
            (Dimension::Records, DimensionPolicy::counter(16, 16)),
        ]
        .into_iter(),
    )
    .unwrap()
}
fn test_ledger(limits: LedgerLimits<Dimension>) -> Ledger<Owner, Dimension> {
    Ledger::try_new(limits).unwrap()
}
fn storage_backings<D>(storage: &DynamicStorage<D>) -> [(usize, usize, usize); 2] {
    let state = storage.read();
    [
        (
            state.dimensions.as_ptr() as usize,
            state.dimensions.len(),
            state.dimensions.capacity(),
        ),
        (
            state.dimension_snapshot_staging.as_ptr() as usize,
            state.dimension_snapshot_staging.len(),
            state.dimension_snapshot_staging.capacity(),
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
    let shared_bytes = size_of::<Mutex<Option<LedgerState<Dimension>>>>() as u64;
    ledger.state.write().evidence_byte_limit = before + shared_bytes - 1;
    assert_eq!(
        ledger.reserve(BYTES, 0).unwrap_err(),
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
    let first = ledger.reserve(BYTES, 0).unwrap();
    assert_eq!(ledger.state.read().active_reservations, 1);
    let second = ledger.reserve(BYTES, 0).unwrap();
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
fn dimension_policy_tightening_is_monotonic_and_preserves_existing_evidence() {
    let mut ledger = test_ledger(limits());
    ledger
        .tighten_dimension_policy(BYTES, DimensionPolicy::reservable_bytes(8, 8, 8))
        .expect("the initial policy must tighten");
    ledger
        .tighten_dimension_policy(BYTES, DimensionPolicy::reservable_bytes(12, 12, 12))
        .expect("a numerical relaxation request must preserve the tighter policy");
    ledger
        .work
        .view()
        .charge_attempted([BYTES], [8])
        .expect("the tightened attempted limit remains usable");
    assert!(matches!(
        ledger.work.view().charge_attempted([BYTES], [1]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 8,
        })
    ));

    let reservation = ledger
        .reserve(BYTES, 4)
        .expect("live state below the tightened bound must remain admitted");
    let before = ledger
        .dimension_evidence(BYTES)
        .expect("dimension evidence must remain available");
    assert!(matches!(
        ledger.tighten_dimension_policy(BYTES, DimensionPolicy::reservable_bytes(7, 7, 3),),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 7,
        })
    ));
    assert_eq!(
        ledger
            .dimension_evidence(BYTES)
            .expect("failed admission must preserve exact evidence"),
        before,
        "policy tightening must not fabricate a second ledger or rewrite prior evidence"
    );
    assert!(matches!(
        ledger.work.view().charge_attempted([BYTES], [0]),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Attempted,
            dimension: Dimension::Bytes,
            value: 9,
            limit: 7,
        })
    ));
    assert!(matches!(
        ledger.tighten_dimension_policy(BYTES, DimensionPolicy::counter(7, 7)),
        Err(LedgerCause::DimensionPolicyShapeMismatch {
            dimension: Dimension::Bytes,
        })
    ));
    drop(reservation);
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
        LedgerEvidencePurpose::Dimensions,
    )
    .expect_err("injected allocation failure");
    assert!(matches!(
        error,
        LedgerEvidenceError::AllocationFailed {
            purpose: LedgerEvidencePurpose::Dimensions,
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
        LedgerEvidencePurpose::Dimensions,
    )
    .expect_err("injected post-allocation envelope violation");

    assert!(matches!(
        error,
        LedgerEvidenceError::Capacity {
            purpose: LedgerEvidencePurpose::Dimensions,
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
        LedgerEvidencePurpose::Dimensions,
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
                drop(ledger.reserve(BYTES, 0).unwrap());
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
            drop(ledger.reserve(BYTES, 0).unwrap());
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
fn reservation_resize_is_atomic_at_both_live_limits_and_keeps_original_owner() {
    let mut ledger = test_ledger(limits());
    let mut reservation = ledger.reserve(BYTES, 8).unwrap();
    let zero = ledger.reserve(BYTES, 0).unwrap();
    let before = ledger.dimension_evidence(BYTES).unwrap();
    let original = Arc::clone(reservation.core.owner.as_ref().unwrap());
    assert!(matches!(
        ledger.resize_reservation(&mut reservation, 17),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension: Dimension::Bytes,
            value: 17,
            limit: 16
        })
    ));
    assert_eq!(ledger.dimension_evidence(BYTES).unwrap(), before);
    assert_eq!(reservation.bytes(), 8);
    assert_eq!(ledger.state.read().active_reservations, 2);
    ledger.resize_reservation(&mut reservation, 16).unwrap();
    assert_eq!(reservation.bytes(), 16);
    assert!(Arc::ptr_eq(
        reservation.core.owner.as_ref().unwrap(),
        &original
    ));
    let foreign = test_ledger(limits());
    assert!(matches!(
        foreign.resize_reservation(&mut reservation, 1),
        Err(LedgerCause::OwnerMismatch)
    ));
    assert_eq!(reservation.bytes(), 16);
    drop((reservation, zero));
    assert_eq!(ledger.state.read().current_live_bytes, 0);
    assert_eq!(ledger.state.read().active_reservations, 0);
    assert_eq!(
        ledger.dimension_evidence(BYTES).unwrap().peak_live_bytes(),
        16
    );
}

#[test]
fn invalid_storage_position_has_no_promotion_or_numeric_effects() {
    let mut ledger = test_ledger(limits());
    let before = storage_backings(&ledger.state);
    let administrative = ledger.known_administrative_bytes(0);
    assert!(matches!(
        ledger.reserve(2, 0),
        Err(LedgerCause::UnknownPosition { position: 2 })
    ));
    assert!(matches!(ledger.state, DynamicStorage::Inline(_)));
    assert_eq!(storage_backings(&ledger.state), before);
    assert_eq!(ledger.known_administrative_bytes(0), administrative);
    assert_eq!(ledger.state.read().active_reservations, 0);
    assert!(matches!(
        ledger.reserve(RECORDS, 1),
        Err(LedgerCause::DimensionNotReservable {
            dimension: Dimension::Records
        })
    ));
}

#[test]
fn aggregate_limit_rejects_a_second_dimension_without_mutation() {
    let mut ledger = Ledger::<Owner, Dimension>::try_new(
        LedgerLimits::new(
            10,
            [
                (
                    Dimension::Bytes,
                    DimensionPolicy::reservable_bytes(0, 0, 10),
                ),
                (
                    Dimension::Records,
                    DimensionPolicy::reservable_bytes(0, 0, 10),
                ),
            ]
            .into_iter(),
        )
        .unwrap(),
    )
    .unwrap();
    let first = ledger.reserve(BYTES, 6).unwrap();
    let mut second = ledger.reserve(RECORDS, 4).unwrap();
    let before = ledger.dimension_evidence(RECORDS).unwrap();
    assert!(matches!(
        ledger.resize_reservation(&mut second, 5),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension: Dimension::Records,
            value: 11,
            limit: 10
        })
    ));
    assert_eq!(second.bytes(), 4);
    assert_eq!(ledger.dimension_evidence(RECORDS).unwrap(), before);
    drop((first, second));
    assert_eq!(ledger.state.read().current_live_bytes, 0);
}

#[test]
fn finalization_never_enters_the_evidence_allocator() {
    let _guard = test_evidence_allocation_guard();
    for retain in [false, true] {
        let mut ledger = test_ledger(limits());
        let reservation = ledger.reserve(BYTES, 1).unwrap();
        let reservation = if retain {
            Some(reservation)
        } else {
            drop(reservation);
            None
        };
        let expected = ledger.known_administrative_bytes(0).unwrap();
        test_set_evidence_allocation_failure(true);
        assert_eq!(
            ledger
                .dimension_evidence(BYTES)
                .unwrap()
                .current_live_bytes(),
            u64::from(retain)
        );
        let (snapshot, cause) = ledger.take_terminal_snapshot(0);
        assert_eq!(snapshot.current_live_bytes(), u64::from(retain));
        assert_eq!(snapshot.current_administrative_bytes(), expected);
        assert!(test_evidence_allocation_failure_is_armed());
        assert_eq!(cause.is_some(), retain);
        test_set_evidence_allocation_failure(false);
        drop(reservation);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Progress {
    Work,
    Other,
}
impl crate::ProgressPhase for Progress {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Unit;
impl crate::ProgressUnit for Unit {
    fn stable_id(self) -> &'static str {
        "work"
    }
}

#[test]
fn actual_progress_growth_failure_restores_owned_capacity_and_latches_control() {
    use crate::coordinator::OperationCoordinator;
    use crate::{ControlCause, OperationControl, ProgressStorageError};
    let _guard = test_evidence_allocation_guard();
    fn report(
        coordinator: &mut OperationCoordinator<Owner, Progress, Unit, Dimension>,
        phase: Progress,
    ) -> Result<(), ControlCause> {
        let (mut poll, mut progress, ledger) =
            coordinator.view().into_exclusive_progress_and_ledger();
        let (_, mut storage) = ledger.into_service().unwrap();
        progress.report_progress(&mut poll, &mut storage, phase, Unit, 1, None)
    }
    for over_envelope in [false, true] {
        let mut coordinator = OperationCoordinator::<Owner, Progress, Unit, Dimension>::try_new(
            OperationControl::default()
                .with_progress_observer(|_| crate::ProgressDecision::Continue),
            limits(),
        )
        .unwrap();
        if over_envelope {
            report(&mut coordinator, Progress::Work).unwrap();
        }
        let before = coordinator.known_administrative_bytes().unwrap();
        if over_envelope {
            test_fail_next_evidence_over_envelope();
        } else {
            test_fail_next_evidence_allocation();
        }
        let error = report(
            &mut coordinator,
            if over_envelope {
                Progress::Other
            } else {
                Progress::Work
            },
        )
        .unwrap_err();
        if over_envelope {
            assert!(matches!(
                &error,
                ControlCause::ProgressStorage {
                    cause: ProgressStorageError::Evidence {
                        cause: LedgerEvidenceError::Capacity {
                            purpose: LedgerEvidencePurpose::Progress,
                            cause: CapacityPlanError::CapacityEnvelopeViolated { .. }
                        }
                    }
                }
            ));
        } else {
            assert!(matches!(
                &error,
                ControlCause::ProgressStorage {
                    cause: ProgressStorageError::Evidence {
                        cause: LedgerEvidenceError::AllocationFailed {
                            purpose: LedgerEvidencePurpose::Progress,
                            ..
                        }
                    }
                }
            ));
        }
        assert_eq!(coordinator.poll(), Err(error));
        assert_eq!(coordinator.known_administrative_bytes(), Some(before));
        let (snapshot, cause) = coordinator.take_terminal_snapshot();
        assert!(cause.is_none());
        assert_eq!(snapshot.current_administrative_bytes(), before);
        assert!(snapshot.peak_administrative_bytes() > before);
    }
}
