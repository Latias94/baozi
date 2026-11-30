//! Shared parsing utilities for format importers.

pub mod alloc;
pub mod binary;
pub mod number;
pub mod text;
pub mod uri;
#[cfg(feature = "xml")]
pub mod xml;

pub use binary::BinaryRead;
