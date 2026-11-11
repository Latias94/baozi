use super::*;

pub(crate) struct DirectOperation<O, P, PP, U, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Ord + fmt::Debug,
{
    common: OperationInvocation<O, P, PP, U, D>,
    account: PhysicalStorageAccount,
    share_work: RetainedHandleSharePlan<D>,
}

pub(crate) struct DirectOperationFinished<T, G, P, D> {
    pub(crate) output: Option<(T, G, super::super::StoreOutputLineage)>,
    pub(crate) snapshot: crate::LedgerSnapshot<P, D>,
    pub(crate) cause: Option<PreparationFailureCode>,
    pub(crate) control_cause: Option<ControlCause>,
}

impl<O, P, PP, U, D> DirectOperation<O, P, PP, U, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Ord + fmt::Debug,
{
    pub(crate) fn try_new(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,
        phases: &[P],
        account: PhysicalStorageAccount,
        share_work: RetainedHandleSharePlan<D>,
    ) -> Result<Self, LedgerCause<D>> {
        Ok(Self {
            common: OperationInvocation {
                coordinator: OperationCoordinator::try_new(control, limits, phases)?,
                lifecycle: InvocationLifecycle::new(CanonicalLineageAuthority::fresh()),
            },
            account,
            share_work,
        })
    }

    pub(crate) fn try_new_derived(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,
        phases: &[P],
        source: &super::super::StoreOutputLineage,
        share_work: RetainedHandleSharePlan<D>,
    ) -> Result<Self, RetainedWriterError<D>> {
        let mut common = OperationInvocation {
            coordinator: OperationCoordinator::try_new(control, limits, phases)
                .map_err(RetainedWriterError::Ledger)?,
            lifecycle: InvocationLifecycle::new(CanonicalLineageAuthority::fresh()),
        };
        common
            .lifecycle
            .bind_output_source(source.account(), source)?;
        let account = {
            let (mut work, _) = common
                .coordinator
                .retained_ledger_mut()
                .view()
                .into_internal();
            super::super::operation_start::try_share_account(
                &mut work,
                source.account(),
                share_work,
            )?
        };
        Ok(Self {
            common,
            account,
            share_work,
        })
    }

    pub(crate) fn account(&self) -> &PhysicalStorageAccount {
        &self.account
    }

    pub(crate) fn snapshot_backing_capacity(
        &self,
    ) -> Result<(u64, u64), crate::LedgerEvidenceError> {
        self.common
            .coordinator
            .retained_ledger()
            .terminal_snapshot_backing_capacity()
    }

    pub(crate) fn discard_snapshot_backing(&mut self) {
        self.common
            .coordinator
            .retained_ledger_mut()
            .discard_terminal_snapshot_backing();
    }

    #[cfg(test)]
    pub(crate) fn dimension(&self, dimension: D) -> Option<DimensionSnapshot> {
        self.common
            .coordinator
            .retained_ledger()
            .dimension_evidence(dimension)
            .ok()
    }

    pub(crate) fn identity(&self) -> crate::ledger::LedgerIdentity {
        self.common
            .coordinator
            .retained_ledger()
            .as_read()
            .identity()
    }

    pub(crate) fn bind_output_source(
        &mut self,
        source: &super::super::StoreOutputLineage,
    ) -> Result<(), RetainedWriterError<D>> {
        self.common
            .lifecycle
            .bind_output_source(&self.account, source)
    }

    pub(crate) fn poll(&mut self) -> Result<(), ControlCause> {
        self.common.coordinator.poll().inspect_err(|cause| {
            record_terminal_cause_with_precedence(
                &self.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::from_control(cause),
            );
        })
    }

    pub(crate) fn reject_foreign_output(&self) {
        record_terminal_cause_with_precedence(
            &self.common.lifecycle.sticky_terminal_cause,
            PreparationFailureCode::product_graph(0x444f_0002),
        );
    }

    pub(crate) fn check_execution_running(&self) -> Result<(), ExecutionError<D>> {
        check_execution_state(
            &self.common.lifecycle.sticky_terminal_cause,
            &self.common.lifecycle.execution_state,
            || self.common.coordinator.recorded_control_cause(),
        )
    }

    pub(crate) fn settle_importer_return(&self) {
        StoreExecutionState::settle_caught_unwind(
            &self.common.lifecycle.execution_state,
            &self.common.lifecycle.sticky_terminal_cause,
        );
    }

    pub(crate) fn record_requested_failure(&self, code: u32) {
        record_terminal_cause_with_precedence(
            &self.common.lifecycle.sticky_terminal_cause,
            PreparationFailureCode::domain(code),
        );
    }

    pub(crate) fn exclusive_parts(
        &mut self,
    ) -> Result<ExclusiveOperationParts<'_, O, P, PP, U, D>, ExecutionError<D>> {
        self.common.preflight_exclusive()?;
        self.common
            .borrow_exclusive_parts(&self.account, self.share_work)
    }

    pub(crate) fn service_parts(
        &mut self,
    ) -> Result<ExclusiveOperationParts<'_, O, P, PP, U, D>, ExecutionError<D>> {
        check_service_state(
            &self.common.lifecycle.sticky_terminal_cause,
            &self.common.lifecycle.execution_state,
            || self.common.coordinator.recorded_control_cause(),
        )?;
        self.common
            .view()
            .into_service_parts(&self.account, self.share_work)
    }

    pub(crate) fn admit_service_work<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
        hints: [usize; N],
    ) -> Result<(), ExecutionError<D>> {
        self.common
            .view()
            .admit_service_work(dimensions, amounts, hints)
    }

    pub(crate) fn finish<T, G>(
        self,
        mut candidate: Option<T>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: Option<impl FnOnce() -> Result<G, u32>>,
    ) -> Result<DirectOperationFinished<T, G, P, D>, FinalizationContainmentError> {
        let mut guarded = scopeguard::guard(self, |mut owner| owner.discard_snapshot_backing());
        let owner = &mut *guarded;
        if let Some(code) = requested {
            owner.record_requested_failure(code);
        }
        owner.settle_importer_return();
        let output_required = reserve_generation.is_some();
        let state = owner.common.lifecycle.execution_state.get();
        let handled_body_error = !output_required
            && state == StoreExecutionState::KnownError
            && matches!(
                owner.common.lifecycle.sticky_terminal_cause.get(),
                Some(cause) if cause.class() == PreparationFailureClass::Requested
            );
        if (candidate.is_some() || !output_required)
            && state != StoreExecutionState::Running
            && !handled_body_error
        {
            record_terminal_cause_with_precedence(
                &owner.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::product_graph(StoreExecutionState::ABANDONED),
            );
        }
        if output_required
            && candidate.is_none()
            && owner.common.lifecycle.sticky_terminal_cause.get().is_none()
        {
            owner.record_requested_failure(0x444f_0001);
        }
        if owner.common.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let ledger = owner.common.coordinator.retained_ledger_mut();
        let admission = ledger
            .seal_ordinary_work()
            .and_then(|()| ledger.check_direct_output());
        if admission.is_err() {
            record_terminal_cause_with_precedence(
                &owner.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            drop(candidate.take());
        }
        let control = owner
            .common
            .coordinator
            .view()
            .try_prepare_terminal_control(progress);
        let control_cause = owner.common.lifecycle.record_terminal_gate(control);
        let disposal = owner.common.view().close_terminal_owners();
        let control_cause = control_cause.or(disposal);
        if owner.common.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let generation =
            if let (true, Some(reserve_generation)) = (candidate.is_some(), reserve_generation) {
                match catch_unwind(AssertUnwindSafe(reserve_generation)) {
                    Ok(Ok(generation)) => Some(generation),
                    Ok(Err(code)) => {
                        owner.record_requested_failure(code);
                        drop(candidate.take());
                        None
                    }
                    Err(payload) => {
                        let _ = owner
                            .account
                            .record_poison(AccountPoisonReason::OwnershipGraphUnverified);
                        drop(candidate.take());
                        std::panic::resume_unwind(payload);
                    }
                }
            } else {
                None
            };
        // No extension callback follows this eligibility interval. Numerical commit happens
        // while the real account lock excludes a concurrent poison transition.
        let health = owner
            .account
            .try_begin_account_preflight()
            .map_err(FinalizationContainmentError::from_quarantine)?;
        let set_id = if candidate.is_some() {
            match super::super::try_next_retained_set_id() {
                Some(set_id) => Some(set_id),
                None => {
                    return Err(FinalizationContainmentError::new(
                        health.poison_ownership_graph(),
                        AccountPoisonReason::OwnershipGraphUnverified,
                    ));
                }
            }
        } else {
            None
        };
        let committed = owner
            .common
            .coordinator
            .retained_ledger_mut()
            .finish_direct_output();
        drop(health);
        if committed.is_err() {
            record_terminal_cause_with_precedence(
                &owner.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            drop(candidate.take());
            let health = owner
                .account
                .try_begin_account_preflight()
                .map_err(FinalizationContainmentError::from_quarantine)?;
            if owner
                .common
                .coordinator
                .retained_ledger_mut()
                .finish_direct_output()
                .is_err()
            {
                return Err(FinalizationContainmentError::new(
                    health.poison_ownership_graph(),
                    AccountPoisonReason::OwnershipGraphUnverified,
                ));
            }
            drop(health);
        }
        let (snapshot, residue) = owner.common.coordinator.take_terminal_snapshot();
        if residue.is_some() {
            drop(candidate.take());
            return Err(FinalizationContainmentError::new(
                owner
                    .account
                    .record_poison(AccountPoisonReason::OwnershipGraphUnverified),
                AccountPoisonReason::OwnershipGraphUnverified,
            ));
        }
        let cause = owner.common.lifecycle.sticky_terminal_cause.get();
        let Self {
            common, account, ..
        } = scopeguard::ScopeGuard::into_inner(guarded);
        // Returned allocation owners contain weak attribution edges into this ledger.
        // Destroy it before the domain can drop or expose any of those physical owners.
        drop(common);
        let output = match (candidate, generation, set_id) {
            (Some(candidate), Some(generation), Some(set_id)) => Some((
                candidate,
                generation,
                super::super::StoreOutputLineage::from_committed(account, set_id),
            )),
            _ => None,
        };
        Ok(DirectOperationFinished {
            output,
            snapshot,
            cause,
            control_cause,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::concrete_store::{
        DirectStoreOperation, RetainedStoreSharePlan, StoreExecutionPolicy,
        StorePreparationFailureClass, StorePrepareError, StoreRuntimeError, StoreTerminalCause,
    };
    use crate::{PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits};

    struct Owner;
    impl OperationOwner for Owner {}

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Progress;
    impl ProgressPhase for Progress {
        fn order(self) -> u32 {
            0
        }
        fn stable_id(self) -> &'static str {
            "build"
        }
    }
    impl ProgressUnit for Progress {
        fn stable_id(self) -> &'static str {
            "items"
        }
    }

    #[test]
    fn derived_no_output_start_and_finish_never_request_a_publication_identity() {
        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let account = factory
            .try_create_account(crate::PhysicalStorageAccountLimits::new(u64::MAX, 128).unwrap())
            .unwrap();
        let limits =
            || LedgerLimits::new(4096, [(1_u8, DimensionPolicy::counter(16, 16, 0))]).unwrap();
        let progress = || FinalProgress::new(Progress, Progress, 1);
        let source = DirectOperation::<Owner, _, Progress, Progress, _>::try_new(
            OperationControl::default(),
            limits(),
            &[1_u8],
            account,
            RetainedHandleSharePlan::new(1, 1),
        )
        .unwrap()
        .finish(Some(()), None, progress(), Some(|| Ok(7)))
        .unwrap();
        let (_, _, lineage) = source.output.unwrap();
        drop(source.snapshot);
        let requests = super::super::super::test_retained_set_id_requests();
        let shares = lineage.account().share_call_count();
        let denied = DirectOperation::<Owner, _, Progress, Progress, _>::try_new_derived(
            OperationControl::default(),
            LedgerLimits::new(4096, [(1_u8, DimensionPolicy::counter(1, 1, 0))]).unwrap(),
            &[1_u8],
            &lineage,
            RetainedHandleSharePlan::new(1, 1),
        );
        assert!(matches!(
            denied,
            Err(RetainedWriterError::Ledger(LedgerCause::LimitExceeded {
                value: 2,
                limit: 1,
                ..
            }))
        ));
        assert_eq!(lineage.account().share_call_count(), shares);
        assert_eq!(
            super::super::super::test_retained_set_id_requests(),
            requests
        );
        for _ in 0..2 {
            let mut derived =
                DirectStoreOperation::<Owner, Progress, Progress, u8, u8>::try_new_derived(
                    OperationControl::default(),
                    LedgerLimits::new(
                        4096,
                        [
                            (1, DimensionPolicy::counter(16, 16, 0)),
                            (2, DimensionPolicy::reservable_bytes(16, 16, 0, 4096)),
                        ],
                    )
                    .unwrap(),
                    &[1_u8],
                    &lineage,
                    RetainedStoreSharePlan::new(1, 1),
                    StoreExecutionPolicy {
                        phase: 1,
                        work_dimension: 1,
                        scratch_dimension: 2,
                        retained_dimension: 2,
                        semantic_bytes_dimension: None,
                    },
                    1,
                )
                .unwrap();
            assert!(derived.account().is_same_account(lineage.account()));
            assert_eq!(
                super::super::super::test_retained_set_id_requests(),
                requests
            );
            let initial = derived
                .with_action_execution::<_, StoreRuntimeError<u8>>(|actions| {
                    actions.work_counters(1)
                })
                .unwrap();
            assert!(initial.0 >= 2);
            assert_eq!(initial.0, initial.1);
            let finished = derived.finish_without_output(None, progress()).unwrap();
            assert!(finished.output.is_none());
            assert_eq!(finished.terminal_cause, StoreTerminalCause::Success);
            let work = finished.snapshot.as_ref().dimension(1).unwrap();
            assert_eq!(
                (work.attempted(), work.consumed(), work.committed()),
                initial
            );
            assert_eq!(
                super::super::super::test_retained_set_id_requests(),
                requests
            );
        }
        drop(lineage);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn no_output_distinguishes_success_handled_body_rejection_and_swallowed_body_error() {
        for (known_error, requested) in [(false, None), (true, Some(41)), (true, None)] {
            let factory = PhysicalStorageAccountFactory::try_new(
                PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
            )
            .unwrap();
            let account = factory
                .try_create_account(
                    crate::PhysicalStorageAccountLimits::new(u64::MAX, 128).unwrap(),
                )
                .unwrap();
            let mut operation = DirectStoreOperation::<Owner, Progress, Progress, u8, u8>::try_new(
                OperationControl::default(),
                LedgerLimits::new(
                    4096,
                    [
                        (1, DimensionPolicy::reservable_bytes(128, 128, 0, 4096)),
                        (2, DimensionPolicy::counter(128, 128, 0)),
                    ],
                )
                .unwrap(),
                &[1],
                account,
                RetainedStoreSharePlan::new(2, 2),
                StoreExecutionPolicy {
                    phase: 1,
                    work_dimension: 2,
                    scratch_dimension: 1,
                    retained_dimension: 1,
                    semantic_bytes_dimension: None,
                },
                1,
            )
            .unwrap();
            let result = operation.with_action_execution::<_, StoreRuntimeError<u8>>(|actions| {
                actions.begin_action(1)?;
                actions.complete_action()?;
                if known_error {
                    Err(StoreRuntimeError::SuccessOutcomeRejected)
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.is_err(), known_error);
            let finished = operation
                .finish_without_output(requested, FinalProgress::new(Progress, Progress, 1))
                .unwrap();
            assert!(finished.output.is_none());
            match (known_error, requested, finished.terminal_cause) {
                (false, None, StoreTerminalCause::Success) => {}
                (true, Some(41), StoreTerminalCause::Failure(cause)) => {
                    assert_eq!(cause.class(), StorePreparationFailureClass::Requested);
                    assert_eq!(cause.code(), 41);
                }
                (true, None, StoreTerminalCause::Failure(cause)) => {
                    assert_eq!(cause.class(), StorePreparationFailureClass::ProductGraph);
                }
                _ => panic!("no-output completion lost the body's handling disposition"),
            }
            drop(finished);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }

    #[test]
    fn no_output_checks_account_eligibility_after_control_owner_cleanup() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        struct PoisonOnDrop {
            account: PhysicalStorageAccount,
            drops: Arc<AtomicUsize>,
        }
        impl crate::CancellationSignal for PoisonOnDrop {
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        impl Drop for PoisonOnDrop {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::Relaxed);
                self.account
                    .record_poison(AccountPoisonReason::OwnershipGraphUnverified);
            }
        }

        let factory = PhysicalStorageAccountFactory::try_new(
            PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
        )
        .unwrap();
        let account = factory
            .try_create_account(crate::PhysicalStorageAccountLimits::new(u64::MAX, 128).unwrap())
            .unwrap();
        let drops = Arc::new(AtomicUsize::new(0));
        let control = OperationControl::default().with_cancellation(PoisonOnDrop {
            account: account.share_after_test_admission().unwrap(),
            drops: Arc::clone(&drops),
        });
        let operation = DirectStoreOperation::<Owner, Progress, Progress, u8, u8>::try_new(
            control,
            LedgerLimits::new(
                4096,
                [
                    (1, DimensionPolicy::reservable_bytes(128, 128, 0, 4096)),
                    (2, DimensionPolicy::counter(128, 128, 0)),
                ],
            )
            .unwrap(),
            &[1],
            account,
            RetainedStoreSharePlan::new(2, 2),
            StoreExecutionPolicy {
                phase: 1,
                work_dimension: 2,
                scratch_dimension: 1,
                retained_dimension: 1,
                semantic_bytes_dimension: None,
            },
            1,
        )
        .unwrap();
        let result =
            operation.finish_without_output(None, FinalProgress::new(Progress, Progress, 1));
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert!(matches!(
            result,
            Err(StorePrepareError::FinalizationContainment(_))
        ));
    }

    #[test]
    fn consuming_failure_discards_terminal_backing_while_scratch_keeps_ledger_alive() {
        struct PanicOnDrop;
        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                panic!("candidate cleanup failed");
            }
        }

        for unwind in [false, true] {
            let account = PhysicalStorageAccountFactory::try_new(
                PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
            )
            .unwrap()
            .try_create_account(crate::PhysicalStorageAccountLimits::new(u64::MAX, 128).unwrap())
            .unwrap();
            let limits = LedgerLimits::new(
                4096,
                [(1_u8, DimensionPolicy::reservable_bytes(8, 8, 1, 4096))],
            )
            .unwrap();
            let mut owner = DirectOperation::<Owner, _, Progress, Progress, _>::try_new(
                OperationControl::default(),
                limits,
                &[1_u8],
                account,
                RetainedHandleSharePlan::new(1, 1),
            )
            .unwrap();
            let ledger = owner.common.coordinator.retained_ledger_mut();
            let scratch = ledger.reserve(1, 1, 7).unwrap();
            let probe = ledger.test_shared_probe();
            assert!(probe.terminal_backing_capacity() > 0);
            let result = catch_unwind(AssertUnwindSafe(|| {
                owner.finish(
                    unwind.then(|| PanicOnDrop),
                    Some(17),
                    FinalProgress::new(Progress, Progress, 1),
                    Some(|| Ok(())),
                )
            }));
            if unwind {
                assert!(result.is_err());
            } else {
                assert!(result.unwrap().is_err());
            }
            assert!(probe.is_available());
            assert_eq!(probe.terminal_backing_capacity(), 0);
            assert_eq!(probe.current_live_bytes(), 7);
            drop(scratch);
            assert!(!probe.is_available());
        }
    }
}
