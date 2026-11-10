//! Directory-free publication of typed owners held by the concrete domain session.

use super::*;

pub(super) struct TypedOutputTerminal<P, D> {
    roles: RetainedTypedOutputRoles<P, D>,
    pub(super) commitments: Option<crate::ledger::TypedOutputCommitmentPair<D>>,
}

impl<P, D> TypedOutputTerminal<P, D> {
    pub(super) fn new(roles: RetainedTypedOutputRoles<P, D>) -> Self {
        Self {
            roles,
            commitments: None,
        }
    }
}

impl<O: OperationOwner, P: Copy + Ord, D: Copy + Ord, CB, EB>
    PublicationAssemblyFields<O, P, D, CB, EB>
{
    pub(super) fn has_exact_typed_output_storage(&self) -> bool {
        let Some(account) = self.account.as_ref() else {
            return false;
        };
        self.mode == RetainedOutcomeMode::TypedOutput
            && self.typed_output.is_some()
            && self.canonical_plan.is_none()
            && self.canonical_table.is_none()
            && self.canonical_batch.is_none()
            && match (
                self.evidence_table.as_ref(),
                self.evidence_batch.as_ref(),
                self.evidence_plan,
            ) {
                (Some(table), Some(batch), Some(_)) => retained_block_table_is_exact(
                    table,
                    batch,
                    account,
                    self.set_id,
                    RetainedMembershipDestination::OutcomeEvidence,
                ),
                (None, None, None) => true,
                _ => false,
            }
    }
}

/// Inline account and exact publication identity carried by the domain's immutable output.
/// It contains no payload table, count directory, or owner registry.
pub struct StoreOutputLineage {
    account: PhysicalStorageAccount,
    set_id: RetainedSetId,
}

impl StoreOutputLineage {
    pub fn account(&self) -> &PhysicalStorageAccount {
        &self.account
    }

    pub fn is_same_publication(&self, other: &Self) -> bool {
        self.set_id == other.set_id && self.account.is_same_account(&other.account)
    }

    pub(crate) fn share_storage_with<T, D, W>(
        &self,
        account: &PhysicalStorageAccount,
        source: &SharedRetainedStorage<T>,
        admit: impl FnOnce() -> Result<W, RetainedWriterError<D>>,
    ) -> Result<SharedRetainedStorage<T>, RetainedWriterError<D>>
    where
        T: Send + Sync + 'static,
        W: AdmittedShareWork<D>,
    {
        let preflight = account
            .try_begin_account_preflight()
            .map_err(RetainedWriterError::AccountPoisoned)?;
        if !self.account.is_same_account(account) || !source.belongs_to(account) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        let action = preflight
            .admit_action()
            .map_err(map_account_action_admission_error)?;
        let admitted = admit()?;
        action
            .run(|_| admitted.try_share_storage(source))
            .map_err(|failure| {
                let (allocation, cause) = failure.into_parts();
                drop(allocation);
                RetainedWriterError::Ledger(cause)
            })
    }

    pub(super) fn from_committed(account: PhysicalStorageAccount, set_id: RetainedSetId) -> Self {
        Self { account, set_id }
    }
}

impl fmt::Debug for StoreOutputLineage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoreOutputLineage").finish_non_exhaustive()
    }
}

pub(crate) enum RetainedTypedOutputFreezeDecision<D> {
    Ready,
    Interrupted { control_cause: Option<ControlCause> },
    DestinationRejected { cause: RetainedWriterError<D> },
}

/// Exact physical evidence closure. Semantic Scene validation stays private to core.
pub(crate) struct RetainedTypedOutputClosure {
    set_id: RetainedSetId,
    evidence_count: usize,
    evidence_root: Option<RetainedSlotIdentity>,
}

impl<'inv, O, P, PP, U, D, F, CB, EB> RetainedOperationLoan<'inv, O, P, PP, U, D, F, CB, EB>
where
    O: OperationOwner,
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
    F: Send + Sync + 'static,
    CB: Send + Sync + 'static,
    EB: Send + Sync + 'static,
{
    pub(crate) fn output_identity(&self) -> crate::ledger::LedgerIdentity {
        self.common.as_read().identity()
    }

    /// Binds sharing to one published source, before admitting any source handles.
    pub(crate) fn bind_output_source(
        &mut self,
        source: &StoreOutputLineage,
    ) -> Result<(), RetainedWriterError<D>> {
        let preflight = self
            .account()
            .try_begin_account_preflight()
            .map_err(RetainedWriterError::AccountPoisoned)?;
        if !self.account().is_same_account(source.account()) {
            return Err(RetainedWriterError::ForeignAccount);
        }
        let lineage = self.common.lifecycle().canonical_lineage;
        let compatible = matches!(lineage, CanonicalLineageAuthority::Fresh)
            || matches!(lineage, CanonicalLineageAuthority::TypedDerived { source_set }
                if source_set == source.set_id);
        if !compatible {
            return Err(RetainedWriterError::OwnershipUnverified);
        }
        drop(preflight);
        self.common.lifecycle_mut().canonical_lineage = CanonicalLineageAuthority::TypedDerived {
            source_set: source.set_id,
        };
        Ok(())
    }
}

impl<'inv, O, P, PP, U, D, F, CB, EB>
    RetainedPublicationAssemblyLoan<'inv, O, P, PP, U, D, F, CB, EB>
where
    O: OperationOwner,
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
    F: Send + Sync + 'static,
    CB: Send + Sync + 'static,
    EB: Send + Sync + 'static,
{
    #[expect(
        clippy::type_complexity,
        reason = "the typed-output assembly lends its exact original numeric operation"
    )]
    pub(crate) fn typed_output_operation(
        &mut self,
    ) -> Result<
        &mut RetainedOperationLoan<'inv, O, P, PP, U, D, F, CB, EB>,
        RetainedPublicationError<D>,
    > {
        if self.fields.containment != AssemblyContainmentProvenance::Healthy {
            return Err(RetainedPublicationError::Poisoned);
        }
        if self.fields.mode != RetainedOutcomeMode::TypedOutput {
            return Err(RetainedPublicationError::WrongOutcomeMode);
        }
        if self.fields.success_outcome_rejected {
            return Err(RetainedPublicationError::SuccessOutcomeRejected);
        }
        self.operation
            .as_mut()
            .ok_or(RetainedPublicationError::Poisoned)
    }

    pub(crate) fn matches_output_identity(&self, identity: crate::ledger::LedgerIdentity) -> bool {
        self.operation
            .as_ref()
            .is_some_and(|operation| operation.output_identity() == identity)
            && self.typed_output_storage_is_exact()
    }

    pub(super) fn typed_output_storage_is_exact(&self) -> bool {
        let (Some(account), Some(operation)) =
            (self.fields.account.as_ref(), self.operation.as_ref())
        else {
            return false;
        };
        self.fields.has_exact_typed_output_storage()
            && account.is_same_account(operation.retained.baseline.account())
    }

    pub(crate) fn qualify_typed_output_without_evidence(
        &mut self,
    ) -> Result<RetainedTypedOutputClosure, RetainedPublicationError<D>> {
        if !self.typed_output_storage_is_exact() || self.fields.evidence_table.is_some() {
            return Err(RetainedPublicationError::Poisoned);
        }
        Ok(RetainedTypedOutputClosure {
            set_id: self.fields.set_id,
            evidence_count: 0,
            evidence_root: None,
        })
    }

    pub(crate) fn qualify_typed_output_evidence<Tag>(
        &mut self,
        root: OutcomeEvidenceRetainedSlot<EB, Tag>,
        validate: impl for<'a> FnOnce(
            &mut RetainedEvidenceClosureSession<'a, EB>,
            OutcomeEvidenceRetainedSlot<EB, Tag>,
        ) -> bool,
    ) -> Result<RetainedTypedOutputClosure, RetainedPublicationError<D>>
    where
        Tag: Copy + Send + Sync + 'static,
    {
        if !self.typed_output_storage_is_exact() {
            return Err(RetainedPublicationError::Poisoned);
        }
        let proof = self
            .try_validate_rich_failure(root, validate)
            .map_err(|_| RetainedPublicationError::SuccessOutcomeRejected)?;
        Ok(RetainedTypedOutputClosure {
            set_id: proof.set_id,
            evidence_count: proof.evidence_count,
            evidence_root: Some(proof.evidence_root),
        })
    }

    pub(crate) fn issue_typed_output_freeze(
        &mut self,
        closure: &RetainedTypedOutputClosure,
        output_dimension: D,
        evidence_dimension: D,
        progress: FinalProgress<PP, U>,
    ) -> Result<RetainedTypedOutputFreezeDecision<D>, FinalizationContainmentError> {
        if !self.typed_output_closure_is_current(closure)
            || self.fields.typed_output.as_ref().is_none_or(|typed| {
                typed.commitments.is_some()
                    || typed.roles.output_dimension != output_dimension
                    || typed.roles.evidence_dimension != evidence_dimension
            })
            || self.outcome_evidence_commitment_len() != 0
        {
            return Err(self.contain_activation_fault());
        }
        let staged = {
            let operation = self.operation.as_ref().expect("original typed operation");
            let fields = &*self.fields;
            operation.retained.baseline.batch_read().map(|baseline| {
                operation.common.as_read().try_qualify_typed_output_pair(
                    baseline,
                    fields.evidence_batch.as_ref(),
                    output_dimension,
                    evidence_dimension,
                    closure.evidence_count as u64,
                )
            })
        };
        match staged {
            Some(Ok(pair)) => {
                self.fields
                    .typed_output
                    .as_mut()
                    .expect("typed terminal")
                    .commitments = Some(pair);
            }
            Some(Err(cause)) => {
                self.record_terminal_cause(PreparationFailureCode::ledger());
                let cause = RetainedWriterError::Ledger(cause);
                return Ok(RetainedTypedOutputFreezeDecision::DestinationRejected { cause });
            }
            None => return Err(self.contain_activation_fault()),
        }
        let operation = self.operation.as_mut().expect("original typed operation");
        let mut control_cause = operation.prepare_terminal_control(progress);
        let disposal_cause = operation.close_terminal_owners();
        if control_cause.is_none() {
            control_cause = disposal_cause;
        }
        if operation.sticky_terminal_cause().is_some() {
            return Ok(RetainedTypedOutputFreezeDecision::Interrupted { control_cause });
        }
        Ok(RetainedTypedOutputFreezeDecision::Ready)
    }

    fn typed_output_closure_is_current(&self, closure: &RetainedTypedOutputClosure) -> bool {
        self.typed_output_storage_is_exact()
            && closure.set_id == self.fields.set_id
            && self.outcome_evidence_len() == closure.evidence_count
            && match (self.fields.evidence_table.as_ref(), closure.evidence_root) {
                (None, None) => true,
                (Some(table), Some(root)) => table.as_ref().member(root, closure.set_id).is_some(),
                _ => false,
            }
    }

    pub(crate) fn prepare_typed_output_deferred(
        mut self,
        closure: RetainedTypedOutputClosure,
    ) -> Result<DeferredAttachedTerminal, RetainedPublicationPrepareError> {
        if !self.typed_output_closure_is_current(&closure)
            || self
                .fields
                .typed_output
                .as_ref()
                .and_then(|typed| typed.commitments.as_ref())
                .is_none_or(|pair| pair.evidence_count() != closure.evidence_count as u64)
            || self.outcome_evidence_commitment_len() != 0
            || self
                .operation
                .as_ref()
                .is_none_or(|op| op.sticky_terminal_cause().is_some())
        {
            return Err(RetainedPublicationPrepareError::FinalizationContainment(
                self.contain_activation_fault(),
            ));
        }
        let operation = self.operation.take().expect("original typed operation");
        let fields = self.fields.take();
        let RetainedOperationLoan {
            retained,
            common,
            terminal,
            ..
        } = operation;
        let ledger = common.into_terminal();
        let (physical, baseline, batches) = terminal.install(retained.baseline, Some(fields));
        TerminalPrimaryGuard::new(ledger, baseline, batches, physical)
            .prepare_typed_output(closure.set_id, closure.evidence_root)
    }
}

impl<'inv, O, P, PP, U, D, F, CB, EB> RetainedPublicationAssembly<'inv, O, P, PP, U, D, F, CB, EB>
where
    O: OperationOwner,
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
    F: Send + Sync + 'static,
    CB: Send + Sync + 'static,
    EB: Send + Sync + 'static,
{
    pub(crate) fn finish_typed_output(
        self,
        closure: RetainedTypedOutputClosure,
    ) -> Result<PreparedRetainedPublication<CB, EB, F, P, D>, RetainedPublicationPrepareError> {
        let fields =
            operation::DynamicTerminalRootFields::from_assembly(self).map_err(|mut assembly| {
                RetainedPublicationPrepareError::FinalizationContainment(
                    assembly.loan_mut().contain_activation_fault(),
                )
            })?;
        fields.finish_typed_output(closure)
    }
}

/// Exact ownership transfer after primary commit; no fallible work remains here.
pub(crate) struct CommittedTypedOutput<EB, P, D> {
    pub(crate) lineage: StoreOutputLineage,
    pub(crate) outcome_evidence: Option<PublishedOutcomeEvidenceOutput<EB>>,
    pub(crate) ledger_evidence: PublishedLedgerEvidence<P, D>,
}
impl<CB, EB, F, P, D> PreparedRetainedPublication<CB, EB, F, P, D> {
    pub(crate) fn into_typed_output(self) -> CommittedTypedOutput<EB, P, D> {
        let RetainedPublicationPayload::TypedOutput {
            lineage,
            outcome_evidence,
            outcome_evidence_root,
        } = self.payload
        else {
            unreachable!("exact typed primary output")
        };
        CommittedTypedOutput {
            lineage,
            outcome_evidence: outcome_evidence.map(|aggregate| PublishedOutcomeEvidenceOutput {
                aggregate,
                root: outcome_evidence_root.expect("validated evidence root"),
            }),
            ledger_evidence: PublishedLedgerEvidence {
                evidence: self.evidence,
            },
        }
    }
}
impl<EB> PublishedOutcomeEvidenceOutput<EB> {
    pub(crate) fn identifies_root(&self, root: RetainedSlotIdentity) -> bool {
        self.root == root
    }
}

impl<O, P, PP, U, D, F, CB, EB> RetainedPublicationAssemblyLoan<'_, O, P, PP, U, D, F, CB, EB>
where
    O: OperationOwner,
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
    F: Send + Sync + 'static,
    CB: Send + Sync + 'static,
    EB: Send + Sync + 'static,
{
    /// Typed output has no canonical table. Retire real evidence before its numeric batch,
    /// then let the original baseline produce its usual minimal fallback.
    pub(crate) fn discard_typed_output_for_fallback(
        &mut self,
    ) -> Result<(), FinalizationContainmentError> {
        if !self.typed_output_storage_is_exact() {
            return Err(self.contain_activation_fault());
        }
        match self.drop_tables_before_attribution() {
            RetainedStorageDropOutcome::Clean => {}
            _ => return Err(self.contain_activation_fault()),
        }
        self.fields
            .typed_output
            .as_mut()
            .expect("typed terminal")
            .commitments = None;
        drop(self.fields.evidence_batch.take());
        drop(self.fields.account.take());
        Ok(())
    }
}

impl<'inv, O, P, PP, U, D, F, CB, EB> RetainedPublicationAssembly<'inv, O, P, PP, U, D, F, CB, EB>
where
    O: OperationOwner,
    P: TerminalEvidenceKey,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: TerminalEvidenceKey + fmt::Debug,
    F: Send + Sync + 'static,
    CB: Send + Sync + 'static,
    EB: Send + Sync + 'static,
{
    pub(crate) fn finish_typed_output_fallback(
        self,
        cause: PreparationFailureCode,
    ) -> Result<PreparedRetainedPublication<CB, EB, F, P, D>, RetainedPublicationPrepareError> {
        let fields =
            operation::DynamicTerminalRootFields::from_assembly(self).map_err(|mut assembly| {
                RetainedPublicationPrepareError::FinalizationContainment(
                    assembly.loan_mut().contain_activation_fault(),
                )
            })?;
        fields.finish_typed_output_fallback(cause)
    }
}
