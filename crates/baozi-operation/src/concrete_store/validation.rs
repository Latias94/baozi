//! Original typed work, storage and control failures.

use super::{StoreDimensionKey, StorePlanError};
use crate::control::ControlCause;
use crate::ledger::LedgerCause;
use crate::retained::{AccountPoisoned, RetainedAllocationError, RetainedWriterError};
use std::fmt;

/// Failure issued by one borrowed operation-work capability.
///
/// Values of this type can be cloned for reporting, but a controlled callback accepts them as
/// authoritative only when its own capability observed the same sticky failure. This prevents a
/// cause captured from another operation from being replayed as current cancellation or budget
/// evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreWorkError<D = StoreDimensionKey> {
    cause: StoreRuntimeError<D>,
}

impl<D> StoreWorkError<D> {
    pub(in crate::concrete_store) fn from_runtime(cause: StoreRuntimeError<D>) -> Self {
        Self { cause }
    }

    pub fn runtime_cause(&self) -> Option<&StoreRuntimeError<D>> {
        match &self.cause {
            StoreRuntimeError::Control(_) | StoreRuntimeError::Ledger(_) => None,
            cause => Some(cause),
        }
    }

    /// Returns the operation control failure, when polling observed a terminal state.
    pub const fn control_cause(&self) -> Option<&ControlCause> {
        match &self.cause {
            StoreRuntimeError::Control(cause) => Some(cause),
            _ => None,
        }
    }

    /// Returns the work-ledger failure, when observed work could not be charged.
    pub const fn ledger_cause(&self) -> Option<&LedgerCause<D>> {
        match &self.cause {
            StoreRuntimeError::Ledger(cause) => Some(cause),
            _ => None,
        }
    }

    pub(super) fn into_runtime(self) -> StoreRuntimeError<D> {
        self.cause
    }
}

impl<D: fmt::Debug> fmt::Display for StoreWorkError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.cause {
            StoreRuntimeError::Control(cause) => {
                write!(formatter, "retained store control rejected work: {cause}")
            }
            StoreRuntimeError::Ledger(cause) => {
                write!(formatter, "retained store ledger rejected work: {cause}")
            }
            cause => cause.fmt(formatter),
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for StoreWorkError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.cause {
            StoreRuntimeError::Control(cause) => Some(cause),
            StoreRuntimeError::Ledger(cause) => Some(cause),
            cause => Some(cause),
        }
    }
}

impl<D> From<StoreWorkError<D>> for StoreRuntimeError<D> {
    fn from(cause: StoreWorkError<D>) -> Self {
        cause.into_runtime()
    }
}

/// Public failure vocabulary for the concrete retained store.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreRuntimeError<D = StoreDimensionKey> {
    Plan(StorePlanError),
    BatchAllocationFailed,
    Control(ControlCause),
    Ledger(LedgerCause<D>),
    /// The physical account is permanently quarantined; the snapshot retains its first evidence.
    AccountPoisoned(AccountPoisoned),
    /// The account was quarantined after this action's physical admission. The retained charge
    /// remains coupled fail-closed and must not be reported as an ordinary poison-first rejection.
    AccountPoisonedWithRetainedCharge(AccountPoisoned),
    AccountingOverflow,
    PhysicalByteLimit {
        requested: u64,
        limit: u64,
    },
    PhysicalAllocationLimit {
        requested: u64,
        limit: u64,
    },
    BuilderPanicked,
    /// Trusted retained-store construction violated a prequalified internal invariant.
    ConstructionInvariantUnverified,
    AllocationFailed,
    InvalidSourceSlot,
    ForeignAccount,
    MembershipExhausted,
    InvalidStoragePlan,
    /// The retained ownership graph could not be proven before attribution. The affected account
    /// is quarantined and any structurally coupled storage remains fail-closed.
    OwnershipUnverified,
    /// A retained physical charge could not be proven released. This does not assert that payload
    /// or nested storage destruction failed.
    ChargeReleaseUnverified,
    /// A controlled callback rejected the success path while preserving evidence publication.
    SuccessOutcomeRejected,
    /// Another producer observed-work owner is still unresolved.
    ObservedWorkOutstanding,
    /// Producer completion exceeded the action's admitted observed-work envelope.
    ObservedWorkExceedsAdmitted,
    /// Exact producer work completion left part of the admitted envelope unfinished.
    ObservedWorkIncomplete,
    ExecutionStopped,
}

impl<D: fmt::Debug> fmt::Display for StoreRuntimeError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(cause) => write!(formatter, "invalid retained store plan: {cause}"),
            Self::BatchAllocationFailed => {
                formatter.write_str("retained store batch allocation failed")
            }
            Self::Control(cause) => write!(formatter, "retained store control rejected work: {cause}"),
            Self::Ledger(cause) => {
                write!(formatter, "retained store ledger rejected action: {cause}")
            }
            Self::AccountPoisoned(cause) => cause.fmt(formatter),
            Self::AccountPoisonedWithRetainedCharge(cause) => write!(
                formatter,
                "{cause}; retained physical charge remains fail-closed"
            ),
            Self::AccountingOverflow => formatter.write_str("retained store accounting overflowed"),
            Self::PhysicalByteLimit { requested, limit } => write!(
                formatter,
                "retained store requested {requested} physical bytes above limit {limit}"
            ),
            Self::PhysicalAllocationLimit { requested, limit } => write!(
                formatter,
                "retained store requested {requested} allocations above limit {limit}"
            ),
            Self::BuilderPanicked => formatter.write_str(
                "retained store builder panicked; its physical charge remains fail-closed",
            ),
            Self::ConstructionInvariantUnverified => formatter.write_str(
                "retained store construction violated a qualified invariant; its physical charge remains fail-closed",
            ),
            Self::AllocationFailed => {
                formatter.write_str("retained store allocation failed before payload construction")
            }
            Self::InvalidSourceSlot => formatter.write_str("retained source reference is invalid"),
            Self::ForeignAccount => formatter.write_str("retained source uses a foreign account"),
            Self::MembershipExhausted => {
                formatter.write_str("retained publication identity space is exhausted")
            }
            Self::InvalidStoragePlan => {
                formatter.write_str("retained storage plan is inconsistent")
            }
            Self::OwnershipUnverified => {
                formatter.write_str("retained ownership could not be verified")
            }
            Self::ChargeReleaseUnverified => {
                formatter.write_str("retained physical charge release could not be verified")
            }
            Self::SuccessOutcomeRejected => {
                formatter.write_str("retained store success outcome was already rejected")
            }
            Self::ObservedWorkOutstanding => {
                formatter.write_str("retained store producer has unresolved observed work")
            }
            Self::ObservedWorkExceedsAdmitted => formatter.write_str(
                "retained store producer completed work beyond its admitted envelope",
            ),
            Self::ObservedWorkIncomplete => formatter
                .write_str("retained store observed work did not complete its admitted envelope"),
            Self::ExecutionStopped => {
                formatter.write_str("the original operation no longer admits execution")
            }
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for StoreRuntimeError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Plan(cause) => Some(cause),
            Self::Control(cause) => Some(cause),
            Self::Ledger(cause) => Some(cause),
            Self::AccountPoisoned(cause) | Self::AccountPoisonedWithRetainedCharge(cause) => {
                Some(cause)
            }
            _ => None,
        }
    }
}

pub(super) fn map_allocation_error<D>(error: &RetainedAllocationError) -> StoreRuntimeError<D> {
    match error {
        RetainedAllocationError::InlinePayloadTooLarge { .. } => {
            StoreRuntimeError::InvalidStoragePlan
        }
        RetainedAllocationError::AccountPoisoned(cause) => {
            StoreRuntimeError::AccountPoisoned(*cause)
        }
        RetainedAllocationError::AccountPoisonedWithRetainedCharge(cause) => {
            StoreRuntimeError::AccountPoisonedWithRetainedCharge(*cause)
        }
        RetainedAllocationError::AccountingOverflow => StoreRuntimeError::AccountingOverflow,
        RetainedAllocationError::ByteLimitExceeded { requested, limit } => {
            StoreRuntimeError::PhysicalByteLimit {
                requested: *requested,
                limit: *limit,
            }
        }
        RetainedAllocationError::AllocationLimitExceeded { requested, limit } => {
            StoreRuntimeError::PhysicalAllocationLimit {
                requested: *requested,
                limit: *limit,
            }
        }
        RetainedAllocationError::ConstructionInvariantUnverified => {
            StoreRuntimeError::ConstructionInvariantUnverified
        }
        RetainedAllocationError::AllocationFailed => StoreRuntimeError::AllocationFailed,
        RetainedAllocationError::ChargeReleaseUnverified => {
            StoreRuntimeError::ChargeReleaseUnverified
        }
    }
}

pub(super) fn map_writer_error<D: Clone>(error: &RetainedWriterError<D>) -> StoreRuntimeError<D> {
    match error {
        RetainedWriterError::Ledger(cause) => StoreRuntimeError::Ledger(cause.clone()),
        RetainedWriterError::AccountPoisoned(cause) => StoreRuntimeError::AccountPoisoned(*cause),
        RetainedWriterError::Physical(cause) => map_allocation_error(cause),
        RetainedWriterError::ForeignAccount => StoreRuntimeError::ForeignAccount,
        RetainedWriterError::OwnershipUnverified => StoreRuntimeError::OwnershipUnverified,
    }
}
