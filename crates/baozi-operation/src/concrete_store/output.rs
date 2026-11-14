//! Typed storage construction and source-bound execution on the original operation.

use super::*;
use std::convert::Infallible;

/// Concrete numerical roles. The domain retains its own closed tables and validation result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreExecutionPolicy {
    pub work_dimension: usize,
    pub scratch_dimension: usize,
    pub retained_dimension: usize,
    pub semantic_bytes_dimension: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutputStorageBuildError<R: Copy, D> {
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

/// Binds a core-owned candidate to its original numeric invocation.
#[derive(Debug)]
pub struct StoreOutputOrigin {
    pub(in crate::concrete_store) identity: crate::ledger::LedgerIdentity,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
> DirectStoreOperation<O, PP, U, D>
{
    pub fn with_output_execution<R, E: From<StoreRuntimeError<D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let origin = StoreOutputOrigin {
            identity: self.raw.as_ref().expect("live direct operation").identity(),
        };
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, self.policy, origin, body)
    }
}

#[cfg(test)]
mod tests;
