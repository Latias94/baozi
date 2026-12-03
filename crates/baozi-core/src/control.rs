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
}

/// Throttles determinate progress updates for a stage with a known amount of work.
#[derive(Debug)]
pub struct ProgressCounter {
    total: u64,
    step: u64,
    reported: u64,
}

impl ProgressCounter {
    /// Sets the total units of work, minimum units between updates, and maximum update count.
    /// Completion can be closer to the preceding update than the minimum step.
    pub fn new(total: u64, min_step: u64, max_updates: u64) -> Self {
        Self {
            total,
            step: min_step.max(total.div_ceil(max_updates.max(1))),
            reported: 0,
        }
    }

    /// Returns the fraction to report when enough additional units have completed.
    /// Values at and beyond the total are reported as completion once. An empty stage emits
    /// no updates and can be marked complete by the caller.
    pub fn advance(&mut self, completed: u64) -> Option<f32> {
        let completed = completed.min(self.total);
        if completed <= self.reported
            || (completed < self.total && completed - self.reported < self.step)
        {
            return None;
        }
        self.reported = completed;
        if completed == self.total {
            Some(1.0)
        } else {
            Some(((completed as f64 / self.total as f64) as f32).min(1.0 - f32::EPSILON))
        }
    }
}
