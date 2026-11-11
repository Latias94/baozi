//! Typed storage construction and source-bound execution on the original operation.

use super::*;
use crate::retained::StoreOutputLineage;
use std::convert::Infallible;

/// Concrete numerical roles. The domain retains its own closed tables and validation result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreExecutionPolicy<P, D> {
    pub phase: P,
    pub work_dimension: D,
    pub scratch_dimension: D,
    pub retained_dimension: D,
    pub semantic_bytes_dimension: Option<D>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutputStorageBuildError<R: Copy, D = StoreDimensionKey> {
    Runtime(StoreRuntimeError<D>),
    Rejected(R),
}
impl<R: Copy, D> From<StoreRuntimeError<D>> for StoreOutputStorageBuildError<R, D> {
    fn from(cause: StoreRuntimeError<D>) -> Self {
        Self::Runtime(cause)
    }
}
impl<R: Copy, D> From<StoreWorkError<D>> for StoreOutputStorageBuildError<R, D> {
    fn from(cause: StoreWorkError<D>) -> Self {
        Self::Runtime(cause.into())
    }
}
impl<D> StoreOutputStorageBuildError<Infallible, D> {
    pub fn into_runtime(self) -> StoreRuntimeError<D> {
        match self {
            Self::Runtime(cause) => cause,
            Self::Rejected(cause) => match cause {},
        }
    }
}

/// Binds a core-owned candidate to its original numeric invocation and immutable account.
#[derive(Debug)]
pub struct StoreOutputOrigin {
    pub(in crate::concrete_store) identity: crate::ledger::LedgerIdentity,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> DirectStoreOperation<O, PP, U, P, D>
{
    pub fn with_output_execution<R, E: From<StoreRuntimeError<D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U, P, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.with_output_execution_source(None, body)
    }

    /// Lends typed output execution only for the operation's exact bound source.
    pub fn with_output_execution_from<R, E: From<StoreRuntimeError<D>>>(
        &mut self,
        source: &StoreOutputLineage,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U, P, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.with_output_execution_source(Some(source), body)
    }

    fn with_output_execution_source<R, E: From<StoreRuntimeError<D>>>(
        &mut self,
        source: Option<&StoreOutputLineage>,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U, P, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        if let Some(source) = source {
            self.raw
                .as_mut()
                .expect("live direct operation")
                .bind_output_source(source)
                .map_err(|cause| map_writer_error(&cause))?;
        }
        let origin = StoreOutputOrigin {
            identity: self.raw.as_ref().expect("live direct operation").identity(),
        };
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, self.policy, source, origin, body)
    }
}

#[cfg(test)]
mod tests;
