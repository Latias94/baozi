use crate::ledger::LedgerCause;
use crate::retained::account::AccountPoisoned;
use crate::retained::allocation::RetainedAllocationError;
use crate::retained::physical::AccountActionAdmissionError;
use std::fmt;

/// Clone and typed-handle work charged before the actual physical share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RetainedHandleSharePlan {
    clone_dimension: usize,
    retained_handle_dimension: usize,
}

impl RetainedHandleSharePlan {
    pub const fn new(clone_dimension: usize, retained_handle_dimension: usize) -> Self {
        Self {
            clone_dimension,
            retained_handle_dimension,
        }
    }

    pub(crate) const fn charges(self) -> [(usize, u64); 2] {
        [
            (self.clone_dimension, 1),
            (self.retained_handle_dimension, 1),
        ]
    }
}

#[derive(Debug)]
pub(crate) enum RetainedWriterError<D> {
    Ledger(LedgerCause<D>),
    Physical(RetainedAllocationError),
    AccountPoisoned(AccountPoisoned),
    ForeignAccount,
    OwnershipUnverified,
}

impl<D: fmt::Debug> fmt::Display for RetainedWriterError<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ledger(cause) => write!(formatter, "retained ledger action failed: {cause}"),
            Self::Physical(cause) => write!(
                formatter,
                "retained physical storage action failed: {cause}"
            ),
            Self::AccountPoisoned(cause) => cause.fmt(formatter),
            Self::ForeignAccount => {
                formatter.write_str("retained storage belongs to a foreign physical account")
            }
            Self::OwnershipUnverified => {
                formatter.write_str("retained ownership could not be verified")
            }
        }
    }
}

impl<D: fmt::Debug + 'static> std::error::Error for RetainedWriterError<D> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ledger(cause) => Some(cause),
            Self::Physical(cause) => Some(cause),
            Self::AccountPoisoned(cause) => Some(cause),
            _ => None,
        }
    }
}

pub(in crate::retained) fn map_account_action_admission_error<D>(
    error: AccountActionAdmissionError,
) -> RetainedWriterError<D> {
    match error {
        AccountActionAdmissionError::AccountPoisoned(cause) => {
            RetainedWriterError::AccountPoisoned(cause)
        }
        AccountActionAdmissionError::AccountingOverflow => {
            RetainedWriterError::Physical(RetainedAllocationError::AccountingOverflow)
        }
    }
}
