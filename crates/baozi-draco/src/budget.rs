use baozi_import::ImportError;

pub(crate) const WORKING_BYTES: &str = "Draco working bytes";
pub(crate) const WORK_UNITS: &str = "Draco work units";
pub(crate) const OUTPUT_BYTES: &str = "Draco output bytes";

/// Phase admission for the pinned codec, whose public limits cover faces and
/// decoded attribute bytes. These are conservative upper estimates of payload
/// capacity and iteration counts, independent of the caller's output allowance.
pub(crate) struct Budget {
    max_bytes: u64,
    max_work: u64,
    retained: u64,
    scratch: u64,
    work: u64,
}

impl Budget {
    pub(crate) fn new(max_bytes: u64, max_work: u64) -> Self {
        Self {
            max_bytes,
            max_work,
            retained: 0,
            scratch: 0,
            work: 0,
        }
    }

    pub(crate) fn retain(&mut self, bytes: u64) -> Result<(), ImportError> {
        self.retained = self.retained.saturating_add(bytes);
        self.check_memory()
    }

    // Codec phases release their temporary arrays before starting the next one.
    // Retained geometry, mappings and attribute values are charged separately.
    pub(crate) fn scratch(&mut self, bytes: u64) -> Result<(), ImportError> {
        self.scratch = self.scratch.max(bytes);
        self.check_memory()
    }

    pub(crate) fn check_temporary(&self, bytes: u64) -> Result<(), ImportError> {
        self.check_memory_with(bytes)
    }

    pub(crate) fn work(&mut self, units: u64) -> Result<(), ImportError> {
        self.work = self.work.saturating_add(units);
        check(WORK_UNITS, self.work, self.max_work)
    }

    fn check_memory(&self) -> Result<(), ImportError> {
        self.check_memory_with(self.scratch)
    }

    fn check_memory_with(&self, scratch: u64) -> Result<(), ImportError> {
        check(
            WORKING_BYTES,
            self.retained.saturating_add(scratch),
            self.max_bytes,
        )
    }
}

pub(crate) fn check(resource: &'static str, actual: u64, max: u64) -> Result<(), ImportError> {
    if actual > max {
        return Err(ImportError::limit_exceeded(resource, actual, max));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Budget;

    #[test]
    fn temporary_preflight_memory_does_not_survive_into_codec_phase() {
        let mut budget = Budget::new(100, 0);
        budget.retain(30).unwrap();
        budget.check_temporary(70).unwrap();
        assert!(budget.check_temporary(71).is_err());
        budget.retain(50).unwrap();
        budget.scratch(20).unwrap();
        assert!(budget.scratch(21).is_err());
    }
}
