use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A cooperative cancellation flag shared by all clones of the token.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    /// Creates a token that has not been cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation for all operations using this token or a clone.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Returns whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Borrows the shared flag for APIs that accept a raw cancellation flag.
    pub fn as_atomic(&self) -> &AtomicBool {
        &self.0
    }

    /// Borrows the shared flag, as in [`Self::as_atomic`].
    pub fn flag(&self) -> &AtomicBool {
        self.as_atomic()
    }
}
