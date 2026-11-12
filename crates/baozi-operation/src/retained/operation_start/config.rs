use crate::ledger::LedgerCause;
use crate::retained::allocation::RetainedAllocationError;
use std::fmt;

#[derive(Debug)]
pub(crate) enum RetainedWriterError<D> {
    Ledger(LedgerCause<D>),
    Physical(RetainedAllocationError),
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
            _ => None,
        }
    }
}
