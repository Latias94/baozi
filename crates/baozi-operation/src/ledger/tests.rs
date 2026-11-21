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
const RECORDS: usize = 0;
const BYTES: usize = 1;
fn limits() -> LedgerLimits<Dimension> {
    LedgerLimits::new(
        16,
        &[
            (Dimension::Records, DimensionPolicy::counter(16, 16)),
            (
                Dimension::Bytes,
                DimensionPolicy::reservable_bytes(16, 16, 16),
            ),
        ],
    )
    .unwrap()
}
fn test_ledger(limits: LedgerLimits<Dimension>) -> Ledger<Owner, Dimension> {
    Ledger::try_new(limits).unwrap()
}
fn storage_backing(storage: &DynamicStorage) -> (usize, usize, usize) {
    let state = storage.read();
    (
        state.rows.as_ptr() as usize,
        state.rows.len(),
        state.rows.capacity(),
    )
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
    let backing = storage_backing(&ledger.state);
    let shared_bytes = size_of::<Mutex<Option<LedgerState>>>() as u64;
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
    assert_eq!(storage_backing(&ledger.state), backing);
    assert_eq!(ledger.state.read().current_administrative_bytes, before);
    assert_eq!(ledger.state.read().active_reservations, 0);

    ledger.state.write().evidence_byte_limit = before + shared_bytes;
    let first = ledger.reserve(BYTES, 0).unwrap();
    assert_eq!(ledger.state.read().active_reservations, 1);
    let second = ledger.reserve(BYTES, 0).unwrap();
    let owner = ledger.state.shared().unwrap();
    assert!(first.core.attribution.is_owned_by(owner));
    assert!(second.core.attribution.is_owned_by(owner));
    assert_eq!(storage_backing(&ledger.state), backing);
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
        .dimension_state(BYTES)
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
            .dimension_state(BYTES)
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
fn startup_reports_allocation_failure_for_each_real_backing() {
    let _guard = test_evidence_allocation_guard();
    for (rows, requested_bytes) in [
        (
            [(Dimension::Records, DimensionPolicy::counter(0, 0))],
            size_of::<WorkEntry<Dimension>>() as u64,
        ),
        (
            [(Dimension::Bytes, DimensionPolicy::reservable_bytes(0, 0, 0))],
            size_of::<StorageEntry>() as u64,
        ),
    ] {
        test_fail_next_evidence_allocation();
        assert_eq!(
            LedgerLimits::new(0, &rows).unwrap_err(),
            LedgerLimitsError::Evidence {
                cause: LedgerEvidenceError::AllocationFailed {
                    purpose: LedgerEvidencePurpose::Dimensions,
                    requested_bytes,
                },
            }
        );
        assert!(!test_evidence_allocation_failure_is_armed());
        LedgerLimits::new(0, &rows).expect("fresh startup after allocation failure");
    }
}

#[test]
fn startup_rejects_actual_storage_capacity_outside_the_envelope() {
    let _guard = test_evidence_allocation_guard();
    let rows = [(Dimension::Bytes, DimensionPolicy::reservable_bytes(0, 0, 0))];
    test_fail_next_evidence_over_envelope();
    assert!(matches!(
        LedgerLimits::new(0, &rows),
        Err(LedgerLimitsError::Evidence {
            cause: LedgerEvidenceError::Capacity {
                purpose: LedgerEvidencePurpose::Dimensions,
                cause: CapacityPlanError::CapacityEnvelopeViolated {
                    desired_capacity: 1,
                    envelope_capacity: 1,
                    actual_capacity: 2,
                    ..
                },
            },
        })
    ));
    LedgerLimits::new(0, &rows).expect("fresh startup after over-envelope allocation");
}

#[test]
fn startup_admits_only_the_original_work_rows_and_reservable_storage_rows() {
    let rows = [
        (10_u8, DimensionPolicy::counter(4, 3)),
        (20, DimensionPolicy::reservable_bytes(0, 0, 0)),
        (30, DimensionPolicy::counter(8, 7)),
    ];
    let envelope = size_of::<StorageEntry>() as u64 + 4 * size_of::<WorkEntry<u8>>() as u64;
    assert_eq!(
        LedgerLimits::with_evidence_byte_limit(0, envelope - 1, &rows).unwrap_err(),
        LedgerLimitsError::Evidence {
            cause: LedgerEvidenceError::LimitExceeded {
                purpose: LedgerEvidencePurpose::Dimensions,
                value: envelope,
                limit: envelope - 1,
            },
        }
    );
    let limits = LedgerLimits::with_evidence_byte_limit(0, envelope, &rows).unwrap();
    assert_eq!(limits.storage_rows.len(), 1);
    assert_eq!(limits.storage_rows.capacity(), 1);
    assert_eq!(limits.storage_rows[0].live_byte_limit, 0);
    assert_eq!(limits.work_dimensions.len(), 3);
    assert!((3..=4).contains(&limits.work_dimensions.capacity()));
    assert_eq!(limits.work_dimensions[0].storage_slot, None);
    assert_eq!(
        limits.work_dimensions[1]
            .storage_slot
            .map(StorageSlot::index),
        Some(0)
    );
    assert_eq!(limits.work_dimensions[2].storage_slot, None);
    assert_eq!(
        limits.current_administrative_bytes,
        capacity_bytes(&limits.storage_rows).unwrap()
            + capacity_bytes(&limits.work_dimensions).unwrap(),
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
                }
                state.current_administrative_bytes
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
                assert_eq!(state.current_administrative_bytes, before);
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
            state.current_administrative_bytes
        };
        assert_eq!(ledger.known_administrative_bytes(0), Some(before));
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
        assert_eq!(state.current_administrative_bytes, before);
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
    let before = ledger.dimension_state(BYTES).unwrap();
    let original = Arc::clone(ledger.state.shared().unwrap());
    assert!(matches!(
        ledger.resize_reservation(&mut reservation, 17),
        Err(LedgerCause::LimitExceeded {
            class: CounterClass::Live,
            dimension: Dimension::Bytes,
            value: 17,
            limit: 16
        })
    ));
    assert_eq!(ledger.dimension_state(BYTES).unwrap(), before);
    assert_eq!(reservation.bytes(), 8);
    assert_eq!(ledger.state.read().active_reservations, 2);
    ledger.resize_reservation(&mut reservation, 16).unwrap();
    assert_eq!(reservation.bytes(), 16);
    assert!(reservation.core.attribution.is_owned_by(&original));
    let foreign = test_ledger(limits());
    assert!(matches!(
        foreign.resize_reservation(&mut reservation, 1),
        Err(LedgerCause::OwnerMismatch)
    ));
    assert_eq!(reservation.bytes(), 16);
    drop((reservation, zero));
    assert_eq!(ledger.state.read().current_live_bytes, 0);
    assert_eq!(ledger.state.read().active_reservations, 0);
    assert_eq!(ledger.dimension_state(BYTES).unwrap().peak_live_bytes(), 16);
}

#[test]
fn invalid_storage_position_has_no_promotion_or_numeric_effects() {
    let mut ledger = test_ledger(limits());
    let before = storage_backing(&ledger.state);
    let administrative = ledger.known_administrative_bytes(0);
    assert!(matches!(
        ledger.reserve(2, 0),
        Err(LedgerCause::UnknownPosition { position: 2 })
    ));
    assert!(matches!(ledger.state, DynamicStorage::Inline(_)));
    assert_eq!(storage_backing(&ledger.state), before);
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
            &[
                (
                    Dimension::Records,
                    DimensionPolicy::reservable_bytes(0, 0, 10),
                ),
                (
                    Dimension::Bytes,
                    DimensionPolicy::reservable_bytes(0, 0, 10),
                ),
            ],
        )
        .unwrap(),
    )
    .unwrap();
    let first = ledger.reserve(BYTES, 6).unwrap();
    let mut second = ledger.reserve(RECORDS, 4).unwrap();
    let before = ledger.dimension_state(RECORDS).unwrap();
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
    assert_eq!(ledger.dimension_state(RECORDS).unwrap(), before);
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
            ledger.dimension_state(BYTES).unwrap().current_live_bytes(),
            u64::from(retain)
        );
        let result = ledger.finish_direct_output(Some(0), RECORDS, BYTES);
        if retain {
            assert_eq!(
                result,
                Err(LedgerCause::LiveReservationsRemain { bytes: 1 })
            );
        } else {
            let usage = result.unwrap();
            assert_eq!(usage.peak_live_bytes(), 1);
            assert_eq!(usage.peak_staging_bytes(), 1);
        }
        assert_eq!(ledger.known_administrative_bytes(0), Some(expected));
        assert!(test_evidence_allocation_failure_is_armed());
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
        coordinator.finish_direct_output(RECORDS, BYTES).unwrap();
    }
}
