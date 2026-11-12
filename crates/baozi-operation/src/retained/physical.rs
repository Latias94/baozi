use super::*;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

struct FactoryState {
    limits: PhysicalStorageAccountFactoryLimits,
    counters: Mutex<CounterState>,
}

impl FactoryState {
    fn snapshot(&self) -> PhysicalStorageAccountFactorySnapshot {
        let counters = *self
            .counters
            .lock()
            .expect("factory counters mutex poisoned");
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
            counters: Mutex::new(CounterState::default()),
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
    pub(super) counters: Mutex<CounterState>,
}

type FactoryControlLease = AdmissionLease<Arc<FactoryState>>;

pub(super) struct AccountControlInner {
    value: Option<AccountState>,
    lease: Option<FactoryControlLease>,
    #[cfg(test)]
    share_calls: AtomicUsize,
}

impl AccountControlInner {
    const fn unarmed() -> Self {
        Self {
            value: None,
            lease: None,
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
        drop(value);
        drop(self.lease.take());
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
        self.unique.lease = Some(lease);
        self.unique.value = Some(value);
        FinalOwnerAllocation::from_shared(self.unique.shareable())
    }
}

/// Owns one admitted charge until it is rolled back or transferred to the actual allocation.
pub(super) struct PendingRetainedAdmission<'account> {
    account: Option<&'account PhysicalStorageAccount>,
    pub(super) charge: AdmissionCharge,
}

impl PendingRetainedAdmission<'_> {
    pub(super) fn into_lease(mut self) -> AdmissionLease<PhysicalStorageAccount> {
        let owner = self
            .account
            .expect("a pending retained admission owns its rollback")
            .share();
        self.account = None;
        AdmissionLease::new(owner, self.charge)
    }
}

impl Drop for PendingRetainedAdmission<'_> {
    fn drop(&mut self) {
        if let Some(account) = self.account.take() {
            account.release_retained_charge(self.charge);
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
        let counters = *self
            .inner
            .value()
            .counters
            .lock()
            .expect("retained counters mutex poisoned");
        PhysicalStorageAccountSnapshot::from_counters(counters)
    }

    pub fn is_same_account(&self, other: &Self) -> bool {
        self.inner.ptr_eq(&other.inner)
    }

    pub(super) fn share(&self) -> Self {
        Self {
            inner: self.inner.share(),
        }
    }

    pub(super) fn try_admit_retained(
        &self,
        charge: AdmissionCharge,
    ) -> Result<PendingRetainedAdmission<'_>, RetainedAllocationError> {
        let mut counters = self
            .inner
            .value()
            .counters
            .lock()
            .expect("retained counters mutex poisoned");
        try_admit_locked(&mut counters, self.limits().counter_limits(), charge)
            .map_err(map_retained_admission_error)?;
        let admission = PendingRetainedAdmission {
            account: Some(self),
            charge,
        };
        drop(counters);
        Ok(admission)
    }

    pub(super) fn release_retained_charge(&self, charge: AdmissionCharge) {
        release(&self.inner.value().counters, charge);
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
