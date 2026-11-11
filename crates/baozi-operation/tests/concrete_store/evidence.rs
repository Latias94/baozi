use super::*;

#[test]
fn minimal_fallback_keeps_two_by_two_terminal_evidence_after_producer_unload() {
    let factory = factory(1);
    let account = account(&factory);
    let producer = fake_producer();
    let producer_unloaded = Arc::downgrade(&producer);
    let TestVocabulary { domain, keys } = test_vocabulary_for(producer.catalog);
    let dimension_ids = [
        keys.dimension,
        keys.other_dimension,
        keys.failure_terminal_dimension,
    ]
    .map(|key| {
        domain
            .resolve_dimension(key)
            .expect("owned dimension identity")
    });
    let phase_ids = [keys.phase, keys.other_phase]
        .map(|key| domain.resolve_phase(key).expect("owned phase identity"));
    let failure_terminal_work = RetainedStoreFailureTerminalWorkPlan::new(
        keys.failure_terminal_dimension,
        1,
        u64::MAX,
        u64::MAX,
    )
    .unwrap();
    let policy = DimensionPolicy::reservable_bytes(
        failure_terminal_work.ordinary_attempted_work_limit(),
        failure_terminal_work.ordinary_consumed_work_limit(),
        u64::MAX,
        u64::MAX,
    )
    .with_published_outcome_evidence_limit(u64::MAX);
    let secondary_policy = DimensionPolicy::reservable_bytes(0, 0, u64::MAX, u64::MAX)
        .with_published_outcome_evidence_limit(u64::MAX);
    let limits = LedgerLimits::new(
        u64::MAX,
        [
            (keys.dimension, policy),
            (keys.other_dimension, secondary_policy),
            (
                keys.failure_terminal_dimension,
                failure_terminal_work.requirement().dimension_policy(),
            ),
        ],
    )
    .unwrap();
    let ledger_plan =
        StoreLedgerPlan::try_new(domain, limits, &[keys.phase, keys.other_phase]).unwrap();
    let start = RetainedStoreStartPlan::new(
        writer_plan(keys, 32, 8),
        RetainedStoreSharePlan::new(keys.dimension, keys.dimension),
        StoreFallbackEnvelope::new(91),
        keys.dimension,
        1,
        keys.dimension,
        1,
        failure_terminal_work,
    );
    let mut invocation_root = TestInvocationRoot::new();
    let mut operation = TestOperation::try_start(
        &mut invocation_root,
        OperationControl::default(),
        ledger_plan,
        &account,
        start,
    )
    .unwrap();
    operation.try_complete_phase(keys.phase).unwrap();
    operation.try_complete_phase(keys.other_phase).unwrap();
    let prepared = operation.prepare_minimal_fallback(75).unwrap();

    drop(producer);
    assert!(
        producer_unloaded.upgrade().is_none(),
        "prepared fallback must not retain executable producer state"
    );
    let published = prepared.handoff();
    let fallback = published.fallback;
    let evidence = published.ledger_evidence;
    assert!(account.is_same_account(fallback.account()));
    assert_eq!(fallback.value().code(), 91);
    drop(fallback);

    assert_eq!(evidence.domain().catalog(), test_catalog());
    assert_eq!(
        evidence.domain().resolve_dimension(keys.dimension),
        Some(dimension_ids[0])
    );
    assert_eq!(
        evidence.domain().resolve_phase(keys.phase),
        Some(phase_ids[0])
    );
    assert_eq!(
        evidence.domain().resolve_dimension(foreign_dimension()),
        None
    );
    assert_eq!(evidence.domain().resolve_phase(foreign_phase()), None);
    let first_dimension = evidence
        .dimension_by_semantic(dimension_ids[0])
        .expect("first semantic dimension");
    let second_dimension = evidence
        .dimension_by_semantic(dimension_ids[1])
        .expect("second semantic dimension");
    let failure_terminal_dimension = evidence
        .dimension_by_semantic(dimension_ids[2])
        .expect("protected failure-terminal dimension");
    assert_eq!(evidence.dimension_at(0), Some(first_dimension));
    assert_eq!(evidence.dimension_at(1), Some(second_dimension));
    assert_eq!(evidence.dimension_at(2), Some(failure_terminal_dimension));
    assert_ne!(first_dimension.dimension(), second_dimension.dimension());
    assert_eq!(failure_terminal_dimension.attempted(), 0);
    assert_eq!(failure_terminal_dimension.consumed(), 0);

    let first_phase = evidence
        .phase_by_semantic(phase_ids[0])
        .expect("first semantic phase");
    let second_phase = evidence
        .phase_by_semantic(phase_ids[1])
        .expect("second semantic phase");
    assert_eq!(evidence.phase_at(0), Some(first_phase));
    assert_eq!(evidence.phase_at(1), Some(second_phase));
    assert_ne!(first_phase.phase(), second_phase.phase());
    assert_eq!(evidence.dimension_at(3), None);
    assert_eq!(evidence.phase_at(2), None);
    assert_eq!(evidence.header().dimension_count(), 3);
    assert_eq!(evidence.header().phase_count(), 2);

    drop(evidence);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
}
