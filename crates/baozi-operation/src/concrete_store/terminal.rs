//! Allocation-free terminal classifications.

use crate::retained::{PreparationFailureClass, PreparationFailureCode};

/// Final classification of the original operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreTerminalCause {
    /// The requested direct completion succeeded.
    Success,
    /// Preparation terminated with the contained failure.
    Failure(StorePreparationFailure),
}

/// Public classification of the frozen terminal preparation cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorePreparationFailureClass {
    Requested,
    Control,
    ProductGraph,
    Ledger,
}

/// Allocation-free frozen terminal cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorePreparationFailure {
    class: StorePreparationFailureClass,
    code: u32,
}

impl StorePreparationFailure {
    pub(super) const fn from_raw(raw: PreparationFailureCode) -> Self {
        let class = match raw.class() {
            PreparationFailureClass::Requested => StorePreparationFailureClass::Requested,
            PreparationFailureClass::Control => StorePreparationFailureClass::Control,
            PreparationFailureClass::ProductGraph => StorePreparationFailureClass::ProductGraph,
            PreparationFailureClass::Ledger => StorePreparationFailureClass::Ledger,
        };
        Self {
            class,
            code: raw.code(),
        }
    }

    /// Returns the frozen cause class.
    pub const fn class(self) -> StorePreparationFailureClass {
        self.class
    }

    /// Returns the class-specific code.
    pub const fn code(self) -> u32 {
        self.code
    }
}
