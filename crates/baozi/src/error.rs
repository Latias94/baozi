use baozi_import::{
    ImportDimension, ImportFailure, ImportInitializationError, ImportRunError, RegistryBuildError,
    RegistryRegistrationError, RequestError,
};
use baozi_io::{ImmutableMemoryAssetBuildError, MemoryAssetInsertError, PathError};
use baozi_operation::StoreCompletionError;
use thiserror::Error;

/// A facade-owned failure that preserves the typed lower-layer cause.
#[derive(Debug, Error)]
#[non_exhaustive]
#[allow(
    clippy::large_enum_variant,
    reason = "facade import failures retain complete bounded terminal evidence without failure-path allocation"
)]
pub enum Error {
    #[error(transparent)]
    RegistryRegistration(#[from] RegistryRegistrationError),

    #[error(transparent)]
    RegistryBuild(#[from] RegistryBuildError),

    #[error(transparent)]
    Request(#[from] RequestError),

    #[error(transparent)]
    Path(#[from] PathError),

    #[error(transparent)]
    MemoryAssetInsert(#[from] MemoryAssetInsertError),

    #[error(transparent)]
    ImmutableMemoryAssetBuild(#[from] ImmutableMemoryAssetBuildError),

    #[error("import operation initialization failed: {0}")]
    ImportInitialization(#[source] ImportInitializationError),

    #[error(transparent)]
    Import(#[from] ImportFailure),

    #[error("import terminal completion failed: {source}")]
    ImportFinalization {
        #[source]
        source: StoreCompletionError<ImportDimension>,
    },

    #[error(transparent)]
    ImportRun(ImportRunError),
}

impl From<ImportRunError> for Error {
    fn from(error: ImportRunError) -> Self {
        match error {
            ImportRunError::Initialization { source } => Self::ImportInitialization(source),
            ImportRunError::Operation { failure } => Self::Import(failure),
            ImportRunError::Finalization { source } => Self::ImportFinalization { source },
            other => Self::ImportRun(other),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_finalization_survives_the_facade_conversion() {
        let cause = baozi_operation::LedgerCause::LiveReservationsRemain { bytes: 17 };
        let error = Error::from(ImportRunError::Finalization {
            source: StoreCompletionError::Ledger(cause.clone()),
        });

        assert!(matches!(
            &error,
            Error::ImportFinalization {
                source: StoreCompletionError::Ledger(actual)
            } if actual == &cause
        ));
        let completion = std::error::Error::source(&error)
            .unwrap()
            .downcast_ref::<StoreCompletionError<ImportDimension>>()
            .unwrap();
        assert_eq!(completion, &StoreCompletionError::Ledger(cause));
    }
}
