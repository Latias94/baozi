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

    pub(crate) fn attribution(&self) -> Option<&RetainedStorageAttribution> {
        self._attribution.as_ref()
    }

    /// Keeps payload-before-attribution destruction order while consuming the physical owner.
    pub(crate) fn into_parts(self) -> (T, Option<RetainedStorageAttribution>) {
        (self.value, self._attribution)
    }
}

impl<T> AsRef<T> for RetainedStorage<T> {
    fn as_ref(&self) -> &T {
        &self.value
    }
}

impl<T> RetainedStorage<Vec<T>> {
    /// Creates an empty vector without allocating backing or issuing a reservation.
    pub const fn empty() -> Self {
        Self::new(Vec::new(), None)
    }
}

#[cfg(test)]
mod tests;
