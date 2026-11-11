use super::*;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

struct FactoryControlLeaseGuard {
    lease: Option<FactoryControlLease>,
}

impl FactoryControlLeaseGuard {
    const fn unarmed() -> Self {
        Self { lease: None }
    }

    fn arm(&mut self, lease: FactoryControlLease) {
        self.lease = Some(lease);
    }

    fn release_trusted_after_verified_value_drop(&mut self) {
        let Some(lease) = self.lease.take() else {
            return;
        };
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(lease))) {
            discard_untrusted_panic_payload(payload);
        }
    }
}

impl Drop for FactoryControlLeaseGuard {
    fn drop(&mut self) {
        self.release_trusted_after_verified_value_drop();
    }
}

struct FactoryState {
    limits: PhysicalStorageAccountFactoryLimits,
    counters: Mutex<CounterState>,
}

impl FactoryState {
    fn snapshot(&self) -> PhysicalStorageAccountFactorySnapshot {
        let counters = *lock_recovering_poison(&self.counters);
        PhysicalStorageAccountFactorySnapshot::from_counters(counters)
    }
}

impl AdmissionOwner for Arc<FactoryState> {
    fn release_admission(&self, charge: AdmissionCharge) {
        release(&self.counters, charge);
    }
}

/// Failure to allocate the host-owned fixed factory control object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PhysicalStorageAccountFactoryCreateError {
    AccountingOverflow,
    AllocationFailed,
}

impl fmt::Display for PhysicalStorageAccountFactoryCreateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountingOverflow => {
                formatter.write_str("physical storage account factory accounting overflowed")
            }
            Self::AllocationFailed => {
                formatter.write_str("physical storage account factory allocation failed")
            }
        }
    }
}

impl std::error::Error for PhysicalStorageAccountFactoryCreateError {}

/// Failure to admit or allocate one account-control block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PhysicalStorageAccountCreateError {
    AccountingOverflow,
    ControlByteLimitExceeded { requested: u64, limit: u64 },
    LiveAccountLimitExceeded { requested: u64, limit: u64 },
    AllocationFailed,
}

impl fmt::Display for PhysicalStorageAccountCreateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountingOverflow => {
                formatter.write_str("account-control accounting overflowed")
            }
            Self::ControlByteLimitExceeded { requested, limit } => write!(
                formatter,
                "account-control bytes {requested} exceed factory limit {limit}"
            ),
            Self::LiveAccountLimitExceeded { requested, limit } => write!(
                formatter,
                "live account count {requested} exceeds factory limit {limit}"
            ),
            Self::AllocationFailed => formatter.write_str("account-control allocation failed"),
        }
    }
}

impl std::error::Error for PhysicalStorageAccountCreateError {}

/// Explicit host-owned authority for creating bounded physical storage accounts.
///
/// The factory's own fixed control block is the host recursion boundary. Every account-control block
/// created by it remains charged until the last account handle and retained-allocation lease drop.
pub struct PhysicalStorageAccountFactory {
    state: Arc<FactoryState>,
}

impl PhysicalStorageAccountFactory {
    /// Creates a factory with the exact control-storage envelope for a live-account limit.
    ///
    /// Hosts specify only the durable concurrency/retention bound. The private account-control
    /// layout stays owned by this crate and cannot drift into facade configuration.
    pub fn try_new_for_live_accounts(
        max_live_accounts: NonZeroU64,
    ) -> Result<Self, PhysicalStorageAccountFactoryCreateError> {
        let control_bytes = FinalOwnerAllocation::<AccountControlInner>::checked_layout_bytes()
            .map_err(|_| PhysicalStorageAccountFactoryCreateError::AccountingOverflow)?;
        let max_account_control_bytes = control_bytes
            .checked_mul(max_live_accounts.get())
            .ok_or(PhysicalStorageAccountFactoryCreateError::AccountingOverflow)?;
        let limits = PhysicalStorageAccountFactoryLimits::new(
            max_account_control_bytes,
            max_live_accounts.get(),
        )
        .map_err(|_| PhysicalStorageAccountFactoryCreateError::AccountingOverflow)?;
        Self::try_new(limits)
    }

    pub fn try_new(
        limits: PhysicalStorageAccountFactoryLimits,
    ) -> Result<Self, PhysicalStorageAccountFactoryCreateError> {
        let state = Arc::try_new(FactoryState {
            limits,
            counters: Mutex::new(CounterState::default()),
        })
        .map_err(|_| PhysicalStorageAccountFactoryCreateError::AllocationFailed)?;
        Ok(Self { state })
    }

    pub fn limits(&self) -> PhysicalStorageAccountFactoryLimits {
        self.state.limits
    }

    pub fn snapshot(&self) -> PhysicalStorageAccountFactorySnapshot {
        self.state.snapshot()
    }

    pub fn try_create_account(
        &self,
        limits: PhysicalStorageAccountLimits,
    ) -> Result<PhysicalStorageAccount, PhysicalStorageAccountCreateError> {
        let bytes = FinalOwnerAllocation::<AccountControlInner>::checked_layout_bytes()
            .map_err(map_account_control_final_owner_error)?;
        let charge = AdmissionCharge::new(bytes, 1);
        let owner = Arc::clone(&self.state);
        try_admit(&owner.counters, owner.limits.counter_limits(), charge)
            .map_err(map_factory_admission_error)?;
        let lease = AdmissionLease::new(owner, charge);
        let unarmed = UnarmedAccountControlFinalOwner::try_allocate()
            .map_err(map_account_control_final_owner_error)?;
        let state = AccountState {
            limits,
            linear: Mutex::new(AccountLinearState::default()),
        };
        let inner = unarmed.arm(state, lease);
        Ok(PhysicalStorageAccount { inner })
    }
}

impl Clone for PhysicalStorageAccountFactory {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl fmt::Debug for PhysicalStorageAccountFactory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhysicalStorageAccountFactory")
            .field("limits", &self.limits())
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}

fn map_factory_admission_error(error: AdmissionError) -> PhysicalStorageAccountCreateError {
    match error {
        AdmissionError::AccountingOverflow => PhysicalStorageAccountCreateError::AccountingOverflow,
        AdmissionError::ByteLimitExceeded { requested, limit } => {
            PhysicalStorageAccountCreateError::ControlByteLimitExceeded { requested, limit }
        }
        AdmissionError::AllocationLimitExceeded { requested, limit } => {
            PhysicalStorageAccountCreateError::LiveAccountLimitExceeded { requested, limit }
        }
    }
}

fn map_account_control_final_owner_error(
    error: FinalOwnerAllocationError,
) -> PhysicalStorageAccountCreateError {
    match error {
        FinalOwnerAllocationError::AccountingOverflow => {
            PhysicalStorageAccountCreateError::AccountingOverflow
        }
        FinalOwnerAllocationError::AllocationFailed => {
            PhysicalStorageAccountCreateError::AllocationFailed
        }
    }
}

pub(super) struct AccountState {
    pub(super) limits: PhysicalStorageAccountLimits,
    pub(super) linear: Mutex<AccountLinearState>,
}

type FactoryControlLease = AdmissionLease<Arc<FactoryState>>;

pub(super) struct AccountControlInner {
    value: Option<AccountState>,
    lease: FactoryControlLeaseGuard,
    #[cfg(test)]
    share_calls: AtomicUsize,
}

impl AccountControlInner {
    const fn unarmed() -> Self {
        Self {
            value: None,
            lease: FactoryControlLeaseGuard::unarmed(),
            #[cfg(test)]
            share_calls: AtomicUsize::new(0),
        }
    }

    fn value(&self) -> &AccountState {
        match self.value.as_ref() {
            Some(value) => value,
            None => unreachable_final_owner_state(),
        }
    }

    fn release_trusted(&mut self) {
        let Some(value) = self.value.take() else {
            return;
        };
        {
            let _value = value;
        }
        self.lease.release_trusted_after_verified_value_drop();
    }
}

impl FinalOwnerInnerDrop for AccountControlInner {
    fn release_for_drop(&mut self) {
        self.release_trusted();
    }

    #[cfg(test)]
    fn record_share(&self) {
        self.share_calls.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    fn share_call_count(&self) -> usize {
        self.share_calls.load(Ordering::Relaxed)
    }
}

impl FinalOwnerAllocation<AccountControlInner> {
    pub(super) fn value(&self) -> &AccountState {
        self.inner().value()
    }
}

struct UnarmedAccountControlFinalOwner {
    unique: UniqueArc<AccountControlInner>,
}

impl UnarmedAccountControlFinalOwner {
    fn try_allocate() -> Result<Self, FinalOwnerAllocationError> {
        #[cfg(test)]
        if take_injected_final_owner_allocation_failure() {
            return Err(FinalOwnerAllocationError::AllocationFailed);
        }

        let unique = UniqueArc::try_new(AccountControlInner::unarmed())
            .map_err(|_| FinalOwnerAllocationError::AllocationFailed)?;
        Ok(Self { unique })
    }

    fn arm(
        mut self,
        value: AccountState,
        lease: FactoryControlLease,
    ) -> FinalOwnerAllocation<AccountControlInner> {
        self.unique.lease.arm(lease);
        self.unique.value = Some(value);
        FinalOwnerAllocation::from_shared(self.unique.shareable())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum AccountPoisonState {
    #[default]
    Healthy,
    Poisoned {
        event_count: u128,
        count_exact: bool,
        event_domain_valid: bool,
        first_evidence: AccountPoisonEvidence,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct AccountLinearState {
    pub(super) counters: CounterState,
    pub(super) admitted_retained_owners: u64,
    pub(super) admitted_account_actions: u64,
    poison: AccountPoisonState,
}

impl AccountLinearState {
    pub(super) fn snapshot(self) -> PhysicalStorageAccountSnapshot {
        let (
            poisoned,
            poison_event_count,
            poison_event_count_exact,
            poison_event_domain_valid,
            first_poison_evidence,
        ) = match self.poison {
            AccountPoisonState::Healthy => (false, 0, true, true, None),
            AccountPoisonState::Poisoned {
                event_count,
                count_exact,
                event_domain_valid,
                first_evidence,
            } => (
                true,
                event_count,
                count_exact,
                event_domain_valid,
                Some(first_evidence),
            ),
        };
        PhysicalStorageAccountSnapshot::from_parts(
            self.counters,
            poisoned,
            poison_event_count,
            poison_event_count_exact,
            poison_event_domain_valid,
            first_poison_evidence,
        )
    }

    pub(super) fn poisoned_error(&self) -> Option<AccountPoisoned> {
        match self.poison {
            AccountPoisonState::Healthy => None,
            AccountPoisonState::Poisoned { first_evidence, .. } => {
                Some(AccountPoisoned::new(first_evidence))
            }
        }
    }

    pub(super) fn record_poison(&mut self, reason: AccountPoisonReason) -> AccountPoisoned {
        let event_limit =
            u128::from(self.admitted_retained_owners) + u128::from(self.admitted_account_actions);
        let (poison, first_evidence) = match self.poison {
            AccountPoisonState::Healthy => {
                let first_evidence = AccountPoisonEvidence::new(reason, 1);
                (
                    AccountPoisonState::Poisoned {
                        event_count: 1,
                        count_exact: true,
                        event_domain_valid: event_limit >= 1,
                        first_evidence,
                    },
                    first_evidence,
                )
            }
            AccountPoisonState::Poisoned {
                event_count,
                count_exact,
                event_domain_valid,
                first_evidence,
            } => {
                let poison = match event_count.checked_add(1) {
                    Some(next) => AccountPoisonState::Poisoned {
                        event_count: next,
                        count_exact,
                        event_domain_valid: event_domain_valid && next <= event_limit,
                        first_evidence,
                    },
                    None => AccountPoisonState::Poisoned {
                        event_count,
                        count_exact: false,
                        event_domain_valid: false,
                        first_evidence,
                    },
                };
                (poison, first_evidence)
            }
        };
        self.poison = poison;
        AccountPoisoned::new(first_evidence)
    }
}

/// A single-use account-branded admission for work that does not add a physical charge.
///
/// The account lock admits the attempt and is released before generic ledger, ordering, allocator,
/// or reference-count code runs. Poison racing after admission therefore has explicit
/// admission-first semantics without exposing a reusable eligibility permit.
pub(super) struct PendingAccountActionAdmission<'account> {
    pub(super) account: &'account PhysicalStorageAccount,
}

pub(super) struct AccountPreflightGuard<'account> {
    account: &'account PhysicalStorageAccount,
    state: MutexGuard<'account, AccountLinearState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AccountActionAdmissionError {
    AccountPoisoned(AccountPoisoned),
    AccountingOverflow,
}

impl PendingAccountActionAdmission<'_> {
    pub(super) fn account(&self) -> &PhysicalStorageAccount {
        self.account
    }

    pub(super) fn run<T>(self, action: impl FnOnce(&PhysicalStorageAccount) -> T) -> T {
        action(self.account)
    }

    pub(super) fn complete(self) {
        let Self { account: _ } = self;
    }
}

impl<'account> AccountPreflightGuard<'account> {
    pub(super) fn poison_ownership_graph(mut self) -> AccountPoisoned {
        self.state
            .record_poison(AccountPoisonReason::OwnershipGraphUnverified)
    }

    pub(super) fn admit_action(
        self,
    ) -> Result<PendingAccountActionAdmission<'account>, AccountActionAdmissionError> {
        let mut this = self;
        let admitted = this
            .state
            .admitted_account_actions
            .checked_add(1)
            .ok_or(AccountActionAdmissionError::AccountingOverflow)?;
        this.state.admitted_account_actions = admitted;
        drop(this.state);
        Ok(PendingAccountActionAdmission {
            account: this.account,
        })
    }
}

pub(super) struct PendingRetainedAdmission<'account> {
    pub(super) account: &'account PhysicalStorageAccount,
    pub(super) charge: AdmissionCharge,
    state: PendingRetainedAdmissionState,
    /// The one account handle reserved for commit, rollback, or containment.
    ///
    /// This owner is created at admission time, after its share work has been admitted.  No
    /// failure path is allowed to acquire another account clone.
    lease_owner: Option<PhysicalStorageAccount>,
}

enum PendingRetainedAdmissionState {
    Pending,
    RolledBack,
    Transferred,
    Contained { _lease: RetainedLeaseGuard },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingRetainedRollback {
    Clean,
    FaultRecorded(AccountPoisoned),
    ChargeReleaseUnverified,
    /// The admission linearized before an external poison event; its charge is not refundable.
    ChargeRetainedAfterPoison(AccountPoisoned),
}

/// Test-only proof for physical-account fixtures that bypass operation-ledger work.
///
/// Production writers borrow the invocation's share frame, which admits Attempted separately and records
/// Consumed only after the physical clone and handle construction complete.
#[cfg(test)]
pub(super) struct AdmittedRetainedShareWork {
    pub(super) private: (),
}

pub(super) enum RetainedShareAdmissionError<D> {
    Ledger(LedgerCause<D>),
    Physical(RetainedAllocationError),
}

#[cfg(test)]
impl AdmittedRetainedShareWork {
    pub(super) fn consume_account(
        self,
        account: &PhysicalStorageAccount,
    ) -> PhysicalStorageAccount {
        let Self { private: () } = self;
        PhysicalStorageAccount {
            inner: account.inner.share(),
        }
    }
}

impl PendingRetainedAdmission<'_> {
    pub(super) const fn is_pending(&self) -> bool {
        matches!(&self.state, PendingRetainedAdmissionState::Pending)
    }

    pub(super) fn take_lease_owner(&mut self) -> PhysicalStorageAccount {
        if !self.is_pending() {
            unreachable_final_owner_state();
        }
        match self.lease_owner.take() {
            Some(owner) => owner,
            None => unreachable_final_owner_state(),
        }
    }

    pub(super) fn commit_lease(&mut self) -> AdmissionLease<PhysicalStorageAccount> {
        let owner = self.take_lease_owner();
        self.state = PendingRetainedAdmissionState::Transferred;
        AdmissionLease::new(owner, self.charge)
    }

    pub(super) fn rollback_with_fault(
        mut self,
        outer_reason: Option<AccountPoisonReason>,
    ) -> PendingRetainedRollback {
        self.rollback_in_place(outer_reason)
    }

    pub(super) fn rollback_in_place(
        &mut self,
        outer_reason: Option<AccountPoisonReason>,
    ) -> PendingRetainedRollback {
        if !self.is_pending() {
            unreachable_final_owner_state();
        }
        let owner = self.take_lease_owner();
        let rollback = self
            .account
            .rollback_pending_retained_charge(self.charge, outer_reason);
        match rollback {
            PendingRetainedRollback::ChargeReleaseUnverified
            | PendingRetainedRollback::ChargeRetainedAfterPoison(_) => {
                self.state = PendingRetainedAdmissionState::Contained {
                    _lease: RetainedLeaseGuard {
                        lease: Some(AdmissionLease::new(owner, self.charge)),
                    },
                };
            }
            PendingRetainedRollback::Clean | PendingRetainedRollback::FaultRecorded(_) => {
                self.state = PendingRetainedAdmissionState::RolledBack;
                drop(owner);
            }
        }
        rollback
    }
}

impl Drop for PendingRetainedAdmission<'_> {
    fn drop(&mut self) {
        if self.is_pending() {
            let owner = match self.lease_owner.take() {
                Some(owner) => owner,
                None => {
                    let _ = self
                        .account
                        .record_poison(AccountPoisonReason::OwnershipGraphUnverified);
                    return;
                }
            };
            let rollback = self
                .account
                .rollback_pending_retained_charge(self.charge, None);
            if matches!(
                rollback,
                PendingRetainedRollback::ChargeReleaseUnverified
                    | PendingRetainedRollback::ChargeRetainedAfterPoison(_)
            ) {
                self.state = PendingRetainedAdmissionState::Contained {
                    _lease: RetainedLeaseGuard {
                        lease: Some(AdmissionLease::new(owner, self.charge)),
                    },
                };
            } else {
                self.state = PendingRetainedAdmissionState::RolledBack;
                drop(owner);
            }
        }
    }
}

/// One opaque physical owner for retained allocations across operation and Scene generations.
///
/// Account identity is observable only through same-account predicates. It is not a semantic Scene
/// value and is intentionally absent from equality, ordering, serialization, and digest APIs.
pub struct PhysicalStorageAccount {
    pub(super) inner: FinalOwnerAllocation<AccountControlInner>,
}

impl PhysicalStorageAccount {
    pub fn limits(&self) -> PhysicalStorageAccountLimits {
        self.inner.value().limits
    }

    pub fn snapshot(&self) -> PhysicalStorageAccountSnapshot {
        (*lock_recovering_poison(&self.inner.value().linear)).snapshot()
    }

    pub fn is_same_account(&self, other: &Self) -> bool {
        self.inner.ptr_eq(&other.inner)
    }

    pub(super) fn record_poison(&self, reason: AccountPoisonReason) -> AccountPoisoned {
        lock_recovering_poison(&self.inner.value().linear).record_poison(reason)
    }

    pub(super) fn try_admit_account_action(
        &self,
    ) -> Result<PendingAccountActionAdmission<'_>, AccountActionAdmissionError> {
        self.try_begin_account_preflight()
            .map_err(AccountActionAdmissionError::AccountPoisoned)?
            .admit_action()
    }

    pub(super) fn try_begin_account_preflight(
        &self,
    ) -> Result<AccountPreflightGuard<'_>, AccountPoisoned> {
        let state = lock_recovering_poison(&self.inner.value().linear);
        if let Some(error) = state.poisoned_error() {
            return Err(error);
        }
        Ok(AccountPreflightGuard {
            account: self,
            state,
        })
    }

    #[cfg(test)]
    pub(super) fn try_admit_retained(
        &self,
        charge: AdmissionCharge,
        admitted_share_work: AdmittedRetainedShareWork,
    ) -> Result<PendingRetainedAdmission<'_>, RetainedAllocationError> {
        let mut state = lock_recovering_poison(&self.inner.value().linear);
        if let Some(error) = state.poisoned_error() {
            return Err(RetainedAllocationError::AccountPoisoned(error));
        }
        let admitted_retained_owners = state
            .admitted_retained_owners
            .checked_add(1)
            .ok_or(RetainedAllocationError::AccountingOverflow)?;
        let limits = self.limits().counter_limits();
        try_admit_locked(&mut state.counters, limits, charge)
            .map_err(map_retained_admission_error)?;
        state.admitted_retained_owners = admitted_retained_owners;
        drop(state);
        let lease_owner = admitted_share_work.consume_account(self);
        Ok(PendingRetainedAdmission {
            account: self,
            charge,
            state: PendingRetainedAdmissionState::Pending,
            lease_owner: Some(lease_owner),
        })
    }

    /// Completes a retained admission whose account poison/action gate already linearized.
    ///
    /// The second account lock only commits the physical counter; it deliberately does not
    /// re-check the poison latch.  The single-use action capability is the proof that this retain
    /// began before any later poison transition.
    pub(super) fn try_admit_retained_after_action<D, W>(
        &self,
        action: PendingAccountActionAdmission<'_>,
        charge: AdmissionCharge,
        admitted_share_work: W,
    ) -> Result<PendingRetainedAdmission<'_>, RetainedShareAdmissionError<D>>
    where
        W: AdmittedShareWork<D>,
    {
        if !action.account().is_same_account(self) {
            let poisoned = self.record_poison(AccountPoisonReason::OwnershipGraphUnverified);
            admitted_share_work
                .finish_partial()
                .map_err(RetainedShareAdmissionError::Ledger)?;
            return Err(RetainedShareAdmissionError::Physical(
                RetainedAllocationError::AccountPoisoned(poisoned),
            ));
        }
        let mut state = lock_recovering_poison(&self.inner.value().linear);
        let Some(admitted_retained_owners) = state.admitted_retained_owners.checked_add(1) else {
            drop(state);
            admitted_share_work
                .finish_partial()
                .map_err(RetainedShareAdmissionError::Ledger)?;
            return Err(RetainedShareAdmissionError::Physical(
                RetainedAllocationError::AccountingOverflow,
            ));
        };
        let limits = self.limits().counter_limits();
        if let Err(cause) = try_admit_locked(&mut state.counters, limits, charge) {
            drop(state);
            admitted_share_work
                .finish_partial()
                .map_err(RetainedShareAdmissionError::Ledger)?;
            return Err(RetainedShareAdmissionError::Physical(
                map_retained_admission_error(cause),
            ));
        }
        state.admitted_retained_owners = admitted_retained_owners;
        drop(state);
        let lease_owner = match admitted_share_work.try_share_account(self) {
            Ok(owner) => owner,
            Err(failure) => {
                let (owner, cause) = failure.into_parts();
                let pending = PendingRetainedAdmission {
                    account: self,
                    charge,
                    state: PendingRetainedAdmissionState::Pending,
                    lease_owner: Some(owner),
                };
                return Err(match pending.rollback_with_fault(None) {
                    PendingRetainedRollback::Clean => RetainedShareAdmissionError::Ledger(cause),
                    PendingRetainedRollback::FaultRecorded(poisoned) => {
                        RetainedShareAdmissionError::Physical(
                            RetainedAllocationError::AccountPoisoned(poisoned),
                        )
                    }
                    PendingRetainedRollback::ChargeReleaseUnverified => {
                        RetainedShareAdmissionError::Physical(
                            RetainedAllocationError::ChargeReleaseUnverified,
                        )
                    }
                    PendingRetainedRollback::ChargeRetainedAfterPoison(poisoned) => {
                        RetainedShareAdmissionError::Physical(
                            RetainedAllocationError::AccountPoisonedWithRetainedCharge(poisoned),
                        )
                    }
                });
            }
        };
        action.complete();
        Ok(PendingRetainedAdmission {
            account: self,
            charge,
            state: PendingRetainedAdmissionState::Pending,
            lease_owner: Some(lease_owner),
        })
    }

    pub(super) fn release_retained_charge(
        &self,
        charge: AdmissionCharge,
    ) -> Result<(), AccountPoisoned> {
        let mut state = lock_recovering_poison(&self.inner.value().linear);
        if !release_locked(&mut state.counters, charge) {
            let reason = AccountPoisonReason::CounterInvariantViolated;
            return Err(state.record_poison(reason));
        }
        Ok(())
    }

    pub(super) fn rollback_pending_retained_charge(
        &self,
        charge: AdmissionCharge,
        outer_reason: Option<AccountPoisonReason>,
    ) -> PendingRetainedRollback {
        let mut state = lock_recovering_poison(&self.inner.value().linear);
        if state.poisoned_error().is_some() {
            let poisoned = match outer_reason {
                Some(reason) => state.record_poison(reason),
                None => match state.poisoned_error() {
                    Some(poisoned) => poisoned,
                    None => unreachable_final_owner_state(),
                },
            };
            return PendingRetainedRollback::ChargeRetainedAfterPoison(poisoned);
        }
        if !release_locked(&mut state.counters, charge) {
            let _ = state.record_poison(AccountPoisonReason::CounterInvariantViolated);
            return PendingRetainedRollback::ChargeReleaseUnverified;
        }
        match outer_reason {
            Some(reason) => PendingRetainedRollback::FaultRecorded(state.record_poison(reason)),
            None => PendingRetainedRollback::Clean,
        }
    }

    #[cfg(test)]
    pub(super) fn share_after_test_admission(&self) -> Result<Self, RetainedAllocationError> {
        let admission = self
            .try_admit_account_action()
            .map_err(|cause| match cause {
                AccountActionAdmissionError::AccountPoisoned(cause) => {
                    RetainedAllocationError::AccountPoisoned(cause)
                }
                AccountActionAdmissionError::AccountingOverflow => {
                    RetainedAllocationError::AccountingOverflow
                }
            })?;
        Ok(admission.run(|account| Self {
            inner: account.inner.share(),
        }))
    }

    #[cfg(test)]
    pub(super) fn share_call_count(&self) -> usize {
        self.inner.share_call_count()
    }
}

impl fmt::Debug for PhysicalStorageAccount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhysicalStorageAccount")
            .field("limits", &self.limits())
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}
