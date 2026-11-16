use crate::ledger::RetainedStorageAttribution;

/// Inline owned storage followed by its real reservation in destruction order.
/// Used for independent scratch/evidence leases and one pending output root.
#[must_use = "storage must keep its payload and invocation attribution together"]
pub struct RetainedStorage<T> {
    value: T,
    _attribution: Option<RetainedStorageAttribution>,
}

impl<T> RetainedStorage<T> {
    pub(crate) const fn new(value: T, attribution: Option<RetainedStorageAttribution>) -> Self {
        Self {
            value,
            _attribution: attribution,
        }
    }
}

impl<T> AsRef<T> for RetainedStorage<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

#[cfg(test)]
mod tests;
