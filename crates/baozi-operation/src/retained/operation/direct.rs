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
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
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
        output_dimension: D,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
    ) -> Result<DirectOperationFinished<T, G, P, D>, FinalizationContainmentError> {
        let mut guarded = scopeguard::guard(self, |mut owner| owner.discard_snapshot_backing());
        let owner = &mut *guarded;
        if let Some(code) = requested {
            owner.record_requested_failure(code);
        }
        owner.settle_importer_return();
        if candidate.is_some()
            && owner.common.lifecycle.execution_state.get() != StoreExecutionState::Running
        {
            record_terminal_cause_with_precedence(
                &owner.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::product_graph(StoreExecutionState::ABANDONED),
            );
        }
        if candidate.is_none() && owner.common.lifecycle.sticky_terminal_cause.get().is_none() {
            owner.record_requested_failure(0x444f_0001);
        }
        if owner.common.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let ledger = owner.common.coordinator.retained_ledger_mut();
        let admission = ledger.seal_ordinary_work().and_then(|()| {
            ledger.check_direct_output(candidate.as_ref().map(|_| (output_dimension, 1)))
        });
        if admission.is_err() {
            record_terminal_cause_with_precedence(
                &owner.common.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            drop(candidate.take());
        }
        let was_outstanding =
            std::mem::replace(&mut owner.common.lifecycle.terminal_outstanding, true);
        let control = owner
            .common
            .coordinator
            .view()
            .try_prepare_terminal_control(progress);
        owner.common.lifecycle.terminal_outstanding = was_outstanding;
        let control_cause = owner.common.lifecycle.record_terminal_gate(control);
        let disposal = owner.common.view().close_terminal_owners();
        let control_cause = control_cause.or(disposal);
        if owner.common.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let generation = if candidate.is_some() {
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
            .finish_direct_output(candidate.as_ref().map(|_| (output_dimension, 1)));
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
                .finish_direct_output(None)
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
                    1,
                    FinalProgress::new(Progress, Progress, 1),
                    || Ok(()),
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
