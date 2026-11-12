use super::*;

#[test]
fn explicit_physical_limits_reject_zero() {
    assert_eq!(
        PhysicalStorageAccountFactoryLimits::new(0, 1),
        Err(PhysicalStorageLimitError::ZeroByteLimit)
    );
    assert_eq!(
        PhysicalStorageAccountLimits::new(1, 0),
        Err(PhysicalStorageLimitError::ZeroAllocationLimit)
    );
}

#[test]
fn inline_ceiling_covers_the_complete_extracted_ownership_header() {
    let factory = account_factory(1);
    let account = account(&factory, 16_384, 8);
    let result = retain(&account, empty_plan(), [0_u8; MAX_RETAINED_INLINE_BYTES]);

    assert!(matches!(
        result,
        Err(RetainedAllocationError::InlinePayloadTooLarge {
            bytes,
            limit: MAX_RETAINED_INLINE_BYTES,
        }) if bytes > MAX_RETAINED_INLINE_BYTES
    ));
}

#[test]
fn factory_enforces_exact_live_account_and_control_byte_limits() {
    let control_bytes =
        FinalOwnerAllocation::<AccountControlInner>::checked_layout_bytes().unwrap();
    let limits = PhysicalStorageAccountFactoryLimits::new(control_bytes, 1).unwrap();
    let factory = PhysicalStorageAccountFactory::try_new(limits).unwrap();
    let account_limits = PhysicalStorageAccountLimits::new(1_024, 8).unwrap();

    let first = factory.try_create_account(account_limits).unwrap();
    assert_eq!(factory.snapshot().live_accounts(), 1);
    assert_eq!(
        factory.snapshot().live_account_control_bytes(),
        control_bytes
    );
    assert!(matches!(
        factory.try_create_account(account_limits),
        Err(PhysicalStorageAccountCreateError::ControlByteLimitExceeded { .. })
            | Err(PhysicalStorageAccountCreateError::LiveAccountLimitExceeded { .. })
    ));

    drop(first);
    assert_eq!(factory.snapshot().live_accounts(), 0);
    assert_eq!(factory.snapshot().live_account_control_bytes(), 0);
}

#[test]
fn derived_factory_limits_cover_the_exact_live_account_envelope() {
    let live_accounts = NonZeroU64::new(2).unwrap();
    let control_bytes =
        FinalOwnerAllocation::<AccountControlInner>::checked_layout_bytes().unwrap();
    let factory = PhysicalStorageAccountFactory::try_new_for_live_accounts(live_accounts).unwrap();
    assert_eq!(factory.limits().max_live_accounts(), 2);
    assert_eq!(
        factory.limits().max_account_control_bytes(),
        control_bytes.checked_mul(2).unwrap()
    );

    let account_limits = PhysicalStorageAccountLimits::new(1_024, 8).unwrap();
    let first = factory.try_create_account(account_limits).unwrap();
    let second = factory.try_create_account(account_limits).unwrap();
    assert!(matches!(
        factory.try_create_account(account_limits),
        Err(PhysicalStorageAccountCreateError::ControlByteLimitExceeded { .. })
            | Err(PhysicalStorageAccountCreateError::LiveAccountLimitExceeded { .. })
    ));
    assert_eq!(factory.snapshot().live_accounts(), 2);
    assert_eq!(
        factory.snapshot().live_account_control_bytes(),
        control_bytes.checked_mul(2).unwrap()
    );

    drop((first, second));
    assert_eq!(factory.snapshot().live_accounts(), 0);
    assert_eq!(factory.snapshot().live_account_control_bytes(), 0);
}

#[test]
fn derived_factory_limits_reject_control_envelope_overflow_without_allocating() {
    assert_eq!(
        PhysicalStorageAccountFactory::try_new_for_live_accounts(NonZeroU64::MAX).err(),
        Some(PhysicalStorageAccountFactoryCreateError::AccountingOverflow)
    );
}

#[test]
fn account_control_allocation_failure_rolls_back_factory_admission() {
    let factory = account_factory(1);
    let account_limits = PhysicalStorageAccountLimits::new(1_024, 8).unwrap();

    fail_next_final_owner_allocation();
    assert_eq!(
        factory.try_create_account(account_limits).err(),
        Some(PhysicalStorageAccountCreateError::AllocationFailed)
    );
    assert_eq!(factory.snapshot().live_accounts(), 0);
    assert_eq!(factory.snapshot().live_account_control_bytes(), 0);
}

#[test]
fn last_account_control_owner_releases_factory_admission_during_unwind() {
    let factory = account_factory(1);
    let account_limits = PhysicalStorageAccountLimits::new(1_024, 8).unwrap();

    let result = catch_unwind(AssertUnwindSafe(|| {
        let _account = factory.try_create_account(account_limits).unwrap();
        panic!("drop the final account control owner during unwind");
    }));

    assert!(result.is_err());
    assert_eq!(factory.snapshot().live_accounts(), 0);
    assert_eq!(factory.snapshot().live_account_control_bytes(), 0);
}

#[test]
fn concurrent_factory_admission_cannot_oversubscribe_one_account_slot() {
    let control_bytes =
        FinalOwnerAllocation::<AccountControlInner>::checked_layout_bytes().unwrap();
    let limits = PhysicalStorageAccountFactoryLimits::new(control_bytes, 1).unwrap();
    let factory = PhysicalStorageAccountFactory::try_new(limits).unwrap();
    let account_limits = PhysicalStorageAccountLimits::new(1_024, 8).unwrap();
    let start = StdArc::new(Barrier::new(3));
    let attempts_complete = StdArc::new(Barrier::new(3));
    let release_owner = StdArc::new(Barrier::new(2));
    let successes = StdArc::new(AtomicU64::new(0));
    let mut threads = Vec::new();
    for _ in 0..2 {
        let factory = factory.clone();
        let start = StdArc::clone(&start);
        let attempts_complete = StdArc::clone(&attempts_complete);
        let release_owner = StdArc::clone(&release_owner);
        let successes = StdArc::clone(&successes);
        threads.push(thread::spawn(move || {
            start.wait();
            let account = factory.try_create_account(account_limits).ok();
            if account.is_some() {
                successes.fetch_add(1, Ordering::SeqCst);
            }
            attempts_complete.wait();
            if let Some(account) = account {
                release_owner.wait();
                drop(account);
            }
        }));
    }

    start.wait();
    attempts_complete.wait();
    assert_eq!(successes.load(Ordering::SeqCst), 1);
    release_owner.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn retained_admission_accepts_exact_limits_and_rejects_excess() {
    let outer = FinalOwnerAllocation::<
        RetainedFinalOwnerInner<RetainedPayload<u64>>,
    >::checked_layout_bytes()
    .unwrap();
    let factory = account_factory(1);
    let account = account(&factory, outer + 11, 2);
    let plan = AdmissionCharge::new(11, 1);

    let retained = retain(&account, plan, 7_u64).unwrap();
    assert_eq!(retained.allocation().charged_bytes(), outer + 11);
    assert_eq!(retained.allocation().charged_allocations(), 2);
    assert_eq!(account.snapshot().live_retained_bytes(), outer + 11);
    let shares = account.share_call_count();
    assert!(matches!(
        retain(&account, empty_plan(), 9_u64),
        Err(RetainedAllocationError::ByteLimitExceeded { .. })
            | Err(RetainedAllocationError::AllocationLimitExceeded { .. })
    ));
    assert_eq!(account.share_call_count(), shares);

    drop(retained);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn shared_handles_observe_one_latched_first_event_and_exact_event_count() {
    static DROP_COUNT: AtomicU64 = AtomicU64::new(0);

    DROP_COUNT.store(0, Ordering::SeqCst);
    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    let observer = account
        .share_after_test_admission()
        .unwrap_or_else(|_| panic!("observer share must be admitted before poison"));
    let first = retain(&account, empty_plan(), PanickingDropProbe(&DROP_COUNT))
        .unwrap_or_else(|_| panic!("first poison probe must retain"));
    let second = retain(&account, empty_plan(), PanickingDropProbe(&DROP_COUNT))
        .unwrap_or_else(|_| panic!("second poison probe must retain"));

    drop(first);
    let after_first = account.snapshot();
    assert_eq!(after_first, observer.snapshot());
    assert_eq!(after_first.poison_event_count(), 1);
    assert_eq!(
        after_first
            .first_poison_evidence()
            .map(AccountPoisonEvidence::reason),
        Some(AccountPoisonReason::RetainedStorageReleaseUnverified)
    );

    drop(second);
    let after_second = account.snapshot();
    assert_eq!(after_second, observer.snapshot());
    assert_eq!(after_second.poison_event_count(), 2);
    assert!(after_second.poison_event_count_exact());
    assert!(after_second.poison_event_domain_valid());
    assert_eq!(
        after_second.first_poison_evidence(),
        after_first.first_poison_evidence()
    );
    assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 2);

    let before_rejected_share = account.snapshot();
    let rejected_share = account.share_after_test_admission().unwrap_err();
    let RetainedAllocationError::AccountPoisoned(quarantine) = rejected_share else {
        panic!("the later share must retain its typed quarantine cause");
    };
    assert_eq!(
        Some(quarantine.first_poison_evidence()),
        after_first.first_poison_evidence()
    );
    assert_eq!(account.snapshot(), before_rejected_share);
}

#[test]
fn an_admitted_account_action_can_retain_after_poison_but_a_later_admission_is_rejected() {
    let factory = account_factory(1);
    let account = account(&factory, 4096, 8);
    let bytes = SharedRetainedStorage::<u64>::header_bytes().unwrap();
    let action = account.try_admit_account_action().unwrap();
    let shares = account.share_call_count();
    let quarantine = account.record_poison(AccountPoisonReason::OwnershipGraphUnverified);
    let mut admission = account
        .try_admit_retained_after_action(action, AdmissionCharge::new(bytes, 1))
        .unwrap();
    assert_eq!(account.share_call_count(), shares + 1);
    let poisoned = account.snapshot();
    assert_eq!(poisoned.live_retained_bytes(), bytes);
    assert_eq!(poisoned.live_retained_allocations(), 1);
    assert_eq!(poisoned.poison_event_count(), 1);
    assert_eq!(
        Some(quarantine.first_poison_evidence()),
        poisoned.first_poison_evidence()
    );
    let storage = RetainedStorageLease::from_admission(&mut admission)
        .try_bind_shared(37_u64)
        .unwrap();
    assert_eq!(*storage.as_ref(), 37);
    assert_eq!(account.snapshot(), poisoned);
    assert!(matches!(
        retain(&account, empty_plan(), 41_u64),
        Err(RetainedAllocationError::AccountPoisoned(_))
    ));
    assert_eq!(account.snapshot(), poisoned);
    drop(storage);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn a_foreign_account_action_is_rejected_before_charging_or_cloning() {
    let factory = account_factory(2);
    let first = account(&factory, 4096, 8);
    let second = account(&factory, 4096, 8);
    let action = first.try_admit_account_action().unwrap();
    let first_before = first.snapshot();
    let first_shares = first.share_call_count();
    let second_shares = second.share_call_count();

    let result = second.try_admit_retained_after_action(action, AdmissionCharge::new(7, 1));
    assert!(matches!(
        result,
        Err(RetainedAllocationError::AccountPoisoned(_))
    ));
    drop(result);
    assert_eq!(first.snapshot(), first_before);
    assert_eq!(first.share_call_count(), first_shares);
    assert_eq!(second.share_call_count(), second_shares);
    let rejected = second.snapshot();
    assert_eq!(rejected.live_retained_bytes(), 0);
    assert_eq!(rejected.live_retained_allocations(), 0);
    assert_eq!(rejected.poison_event_count(), 1);
    assert_eq!(
        rejected
            .first_poison_evidence()
            .map(AccountPoisonEvidence::reason),
        Some(AccountPoisonReason::OwnershipGraphUnverified)
    );
}

#[test]
fn release_underflow_latches_counter_invariant_without_saturating_event_count() {
    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);

    let _ = account.release_retained_charge(AdmissionCharge::new(1, 1));
    let first = account.snapshot();
    assert!(first.poisoned());
    assert_eq!(first.poison_event_count(), 1);
    assert!(first.poison_event_count_exact());
    assert!(!first.poison_event_domain_valid());
    assert_eq!(
        first
            .first_poison_evidence()
            .map(AccountPoisonEvidence::reason),
        Some(AccountPoisonReason::CounterInvariantViolated)
    );

    let _ = account.release_retained_charge(AdmissionCharge::new(1, 1));
    let second = account.snapshot();
    assert_eq!(second.poison_event_count(), 2);
    assert!(second.poison_event_count_exact());
    assert!(!second.poison_event_domain_valid());
    assert_eq!(
        second.first_poison_evidence(),
        first.first_poison_evidence()
    );
}

#[test]
fn pending_single_rollback_underflow_records_one_in_domain_counter_fault() {
    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    let charge = AdmissionCharge::new(1, 1);
    let admission = account
        .try_admit_retained(charge)
        .unwrap_or_else(|_| panic!("single pending charge must admit"));
    {
        let mut state = lock_recovering_poison(&account.inner.value().linear);
        state.counters.live_bytes = 0;
        state.counters.live_allocations = 0;
    }

    let rollback =
        admission.rollback_with_fault(Some(AccountPoisonReason::OwnershipGraphUnverified));
    assert!(matches!(
        rollback,
        PendingRetainedRollback::ChargeReleaseUnverified
    ));
    let snapshot = account.snapshot();
    assert_eq!(snapshot.poison_event_count(), 1);
    assert!(snapshot.poison_event_count_exact());
    assert!(snapshot.poison_event_domain_valid());
    assert_eq!(
        snapshot
            .first_poison_evidence()
            .map(AccountPoisonEvidence::reason),
        Some(AccountPoisonReason::CounterInvariantViolated)
    );
}

#[test]
fn action_admission_counter_exhaustion_is_a_clean_non_poisoning_rejection() {
    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    lock_recovering_poison(&account.inner.value().linear).admitted_account_actions = u64::MAX;
    let before = account.snapshot();

    let result = account.try_admit_account_action();
    assert!(matches!(
        result,
        Err(AccountActionAdmissionError::AccountingOverflow)
    ));
    assert_eq!(account.snapshot(), before);
    assert!(!account.snapshot().poisoned());
}

#[test]
fn private_shares_charge_once_and_release_only_after_the_final_owner() {
    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    let first = retain(&account, empty_plan(), *b"payload!").unwrap();
    let charged = first.allocation().charged_bytes();
    assert_eq!(first.allocation().share_call_count(), 0);
    let second = share(&first);

    assert!(std::ptr::eq(first.as_ref(), second.as_ref()));
    assert_eq!(first.allocation().share_call_count(), 1);
    assert_eq!(second.allocation().share_call_count(), 1);
    let third = share(&second);
    assert_eq!(first.allocation().share_call_count(), 2);
    assert_eq!(second.allocation().share_call_count(), 2);
    assert_eq!(third.allocation().share_call_count(), 2);
    assert_eq!(account.snapshot().live_retained_bytes(), charged);
    drop(first);
    assert_eq!(account.snapshot().live_retained_bytes(), charged);
    drop(second);
    assert_eq!(account.snapshot().live_retained_bytes(), charged);
    drop(third);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
}

#[test]
fn concurrent_shared_drops_select_exactly_one_final_owner() {
    static DROP_COUNT: AtomicU64 = AtomicU64::new(0);

    struct DropCount;

    impl Drop for DropCount {
        fn drop(&mut self) {
            DROP_COUNT.fetch_add(1, Ordering::SeqCst);
        }
    }

    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    DROP_COUNT.store(0, Ordering::SeqCst);
    let first = retain(&account, empty_plan(), DropCount).unwrap();
    let second = share(&first);
    let third = share(&first);
    let start = StdArc::new(Barrier::new(4));
    let mut threads = Vec::new();
    for retained in [first, second, third] {
        let start = StdArc::clone(&start);
        threads.push(thread::spawn(move || {
            start.wait();
            drop(retained);
        }));
    }

    start.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 1);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn healthy_single_and_shared_final_owners_release_during_unrelated_host_unwind() {
    static DROP_COUNT: AtomicU64 = AtomicU64::new(0);
    static OBSERVED_BYTES: AtomicU64 = AtomicU64::new(0);
    static OBSERVED_ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

    for shared in [false, true] {
        DROP_COUNT.store(0, Ordering::SeqCst);
        OBSERVED_BYTES.store(0, Ordering::SeqCst);
        OBSERVED_ALLOCATIONS.store(0, Ordering::SeqCst);
        let factory = account_factory(1);
        let account = account(&factory, 4_096, 8);
        let retained = retain(
            &account,
            empty_plan(),
            PhysicalDropObservation {
                account: account.share_after_test_admission().unwrap(),
                drop_count: &DROP_COUNT,
                observed_bytes: &OBSERVED_BYTES,
                observed_allocations: &OBSERVED_ALLOCATIONS,
            },
        )
        .unwrap();
        let charged = account.snapshot();
        assert_eq!(
            charged.live_retained_bytes(),
            retained.allocation().charged_bytes()
        );
        assert_eq!(charged.live_retained_allocations(), 1);

        if shared {
            let sibling = share(&retained);
            let result = catch_unwind(AssertUnwindSafe(move || {
                let _sibling = sibling;
                panic!("unrelated host panic");
            }));
            assert_eq!(
                result.unwrap_err().downcast_ref::<&str>(),
                Some(&"unrelated host panic")
            );
            assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 0);
            assert_eq!(account.snapshot(), charged);
        }

        let result = catch_unwind(AssertUnwindSafe(move || {
            let _retained = retained;
            panic!("unrelated host panic");
        }));
        assert_eq!(
            result.unwrap_err().downcast_ref::<&str>(),
            Some(&"unrelated host panic")
        );
        assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 1);
        assert_eq!(
            OBSERVED_BYTES.load(Ordering::SeqCst),
            charged.live_retained_bytes()
        );
        assert_eq!(
            OBSERVED_ALLOCATIONS.load(Ordering::SeqCst),
            charged.live_retained_allocations()
        );
        let released = account.snapshot();
        assert_eq!(released.live_retained_bytes(), 0);
        assert_eq!(released.live_retained_allocations(), 0);
        assert!(!released.poisoned());
        assert_eq!(released.poison_event_count(), 0);
        assert_eq!(released.first_poison_evidence(), None);
        drop(account);
        assert_eq!(factory.snapshot().live_accounts(), 0);
        assert_eq!(factory.snapshot().live_account_control_bytes(), 0);
    }
}

#[test]
fn final_shared_owner_contains_payload_drop_panic_and_retains_the_lease() {
    static DROP_COUNT: AtomicU64 = AtomicU64::new(0);

    struct PanickingDrop;

    impl Drop for PanickingDrop {
        fn drop(&mut self) {
            DROP_COUNT.fetch_add(1, Ordering::SeqCst);
            std::panic::panic_any(vec![0_u8; 8]);
        }
    }

    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    DROP_COUNT.store(0, Ordering::SeqCst);
    let first = retain(&account, empty_plan(), PanickingDrop).unwrap();
    let charged = first.allocation().charged_bytes();
    let second = share(&first);
    drop(first);

    assert!(catch_unwind(AssertUnwindSafe(|| drop(second))).is_ok());
    assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 1);
    assert_eq!(account.snapshot().live_retained_bytes(), charged);
    assert_eq!(account.snapshot().live_retained_allocations(), 1);
    drop(account);
    assert_eq!(factory.snapshot().live_accounts(), 1);
}

#[test]
fn payload_drop_panic_during_host_unwind_retains_its_charge() {
    static DROP_COUNT: AtomicU64 = AtomicU64::new(0);

    struct PanickingDrop;

    impl Drop for PanickingDrop {
        fn drop(&mut self) {
            DROP_COUNT.fetch_add(1, Ordering::SeqCst);
            panic!("payload destructor failure");
        }
    }

    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    DROP_COUNT.store(0, Ordering::SeqCst);
    let retained = retain(&account, empty_plan(), PanickingDrop).unwrap();
    let charged_bytes = retained.allocation().charged_bytes();
    let result = catch_unwind(AssertUnwindSafe(move || {
        let _retained = retained;
        panic!("unrelated host panic");
    }));

    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"unrelated host panic")
    );
    assert_eq!(DROP_COUNT.load(Ordering::SeqCst), 1);
    let failed = account.snapshot();
    assert!(failed.poisoned());
    assert_eq!(failed.live_retained_bytes(), charged_bytes);
    assert_eq!(failed.live_retained_allocations(), 1);
    drop(account);
    assert_eq!(factory.snapshot().live_accounts(), 1);
}

#[test]
fn payload_drop_barrier_keeps_headroom_unavailable_until_cleanup_finishes() {
    static ENTERED: Barrier = Barrier::new(2);
    static RELEASE: Barrier = Barrier::new(2);

    struct BlockingDrop;

    impl Drop for BlockingDrop {
        fn drop(&mut self) {
            ENTERED.wait();
            RELEASE.wait();
        }
    }

    let outer = FinalOwnerAllocation::<
        RetainedFinalOwnerInner<RetainedPayload<BlockingDrop>>,
    >::checked_layout_bytes()
    .unwrap();
    let factory = account_factory(1);
    let account = account(&factory, outer, 1);
    let retained = retain(&account, empty_plan(), BlockingDrop).unwrap();
    let drop_thread = thread::spawn(move || drop(retained));

    ENTERED.wait();
    assert!(matches!(
        retain(&account, empty_plan(), ()),
        Err(RetainedAllocationError::ByteLimitExceeded { .. })
            | Err(RetainedAllocationError::AllocationLimitExceeded { .. })
    ));
    RELEASE.wait();
    drop_thread.join().unwrap();
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    let replacement = retain(&account, empty_plan(), ())
        .expect("headroom becomes available after payload cleanup and lease release");
    drop(replacement);
}

#[test]
fn payload_drop_observes_charge_and_factory_outlives_public_account_handle() {
    static OBSERVED_LIVE_BYTES: AtomicU64 = AtomicU64::new(0);

    struct DropProbe {
        account: PhysicalStorageAccount,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            OBSERVED_LIVE_BYTES.store(
                self.account.snapshot().live_retained_bytes(),
                Ordering::SeqCst,
            );
        }
    }

    let factory = account_factory(1);
    let account = account(&factory, 4_096, 8);
    OBSERVED_LIVE_BYTES.store(0, Ordering::SeqCst);
    let retained = retain(
        &account,
        empty_plan(),
        DropProbe {
            account: account
                .share_after_test_admission()
                .unwrap_or_else(|_| panic!("test account share must be admitted")),
        },
    )
    .unwrap();
    let charged = retained.allocation().charged_bytes();

    drop(account);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(retained);
    assert_eq!(OBSERVED_LIVE_BYTES.load(Ordering::SeqCst), charged);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn account_identity_is_opaque_and_foreign_accounts_do_not_match() {
    let factory = account_factory(2);
    let first_account = account(&factory, 4_096, 8);
    let second_account = account(&factory, 4_096, 8);
    let retained = retain(&first_account, empty_plan(), 5_u64).unwrap();

    assert!(retained.belongs_to(&first_account));
    assert!(!retained.belongs_to(&second_account));
    let shared_first = first_account
        .share_after_test_admission()
        .unwrap_or_else(|_| panic!("test account share must be admitted"));
    assert!(first_account.is_same_account(&shared_first));
    assert!(!first_account.is_same_account(&second_account));
}

#[test]
fn concurrent_exact_limit_admission_is_linearizable() {
    let outer = FinalOwnerAllocation::<
        RetainedFinalOwnerInner<RetainedPayload<u64>>,
    >::checked_layout_bytes()
    .unwrap();
    let factory = account_factory(1);
    let account = account(&factory, outer, 1);
    let start = StdArc::new(Barrier::new(3));
    let attempts_complete = StdArc::new(Barrier::new(3));
    let release_owner = StdArc::new(Barrier::new(2));
    let successes = StdArc::new(AtomicU64::new(0));
    let mut threads = Vec::new();
    for value in [1_u64, 2_u64] {
        let account = account
            .share_after_test_admission()
            .unwrap_or_else(|_| panic!("test account share must be admitted"));
        let start = StdArc::clone(&start);
        let attempts_complete = StdArc::clone(&attempts_complete);
        let release_owner = StdArc::clone(&release_owner);
        let successes = StdArc::clone(&successes);
        threads.push(thread::spawn(move || {
            start.wait();
            let retained = retain(&account, empty_plan(), value).ok();
            if retained.is_some() {
                successes.fetch_add(1, Ordering::SeqCst);
            }
            attempts_complete.wait();
            if let Some(retained) = retained {
                release_owner.wait();
                drop(retained);
            }
        }));
    }

    start.wait();
    attempts_complete.wait();
    assert_eq!(successes.load(Ordering::SeqCst), 1);
    release_owner.wait();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
}
