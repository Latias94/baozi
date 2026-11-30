use baozi_import::{ByteReservation, ImportError};

pub(crate) const WORKING_BYTES: &str = "Draco working bytes";
pub(crate) const WORK_UNITS: &str = "Draco work units";
pub(crate) const OUTPUT_BYTES: &str = "Draco output bytes";
const UNREQUESTED_BYTES: &str = "Draco unrequested attribute bytes";
const UNREQUESTED_BASE_BYTES: u64 = 256 << 10;
const UNREQUESTED_BYTES_PER_OUTPUT_BYTE: u64 = 16;

/// Phase admission for the pinned codec, whose public limits cover faces and
/// decoded attribute bytes. The shared charge grows to the admitted working
/// high-water mark without charging the caller's packed output a second time.
pub(crate) struct Budget {
    max_bytes: u64,
    max_work: u64,
    output: u64,
    unrequested: u64,
    retained: u64,
    scratch: u64,
    work: u64,
    temporary: Option<ByteReservation>,
    charged: u64,
}

impl Budget {
    pub(crate) fn new(max_bytes: u64, max_work: u64, temporary: Option<ByteReservation>) -> Self {
        Self {
            max_bytes,
            max_work,
            output: 0,
            unrequested: 0,
            retained: 0,
            scratch: 0,
            work: 0,
            temporary,
            charged: 0,
        }
    }

    pub(crate) fn output(&mut self, bytes: u64) -> Result<(), ImportError> {
        self.output = bytes;
        self.check_memory()
    }

    pub(crate) fn unrequested(&mut self, bytes: u64) -> Result<(), ImportError> {
        let estimate = self.unrequested.saturating_add(bytes);
        let limit = self
            .output
            .saturating_mul(UNREQUESTED_BYTES_PER_OUTPUT_BYTE)
            .saturating_add(UNREQUESTED_BASE_BYTES);
        check(UNREQUESTED_BYTES, estimate, limit)?;
        self.unrequested = estimate;
        Ok(())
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

    pub(crate) fn check_temporary(&mut self, bytes: u64) -> Result<(), ImportError> {
        self.check_memory_with(bytes)
    }

    pub(crate) fn work(&mut self, units: u64) -> Result<(), ImportError> {
        let next = self.work.saturating_add(units);
        check(WORK_UNITS, next, self.max_work)?;
        self.work = next;
        Ok(())
    }

    pub(crate) fn work_used(&self) -> u64 {
        self.work
    }

    fn check_memory(&mut self) -> Result<(), ImportError> {
        self.check_memory_with(self.scratch)
    }

    fn check_memory_with(&mut self, scratch: u64) -> Result<(), ImportError> {
        let working = self.retained.saturating_add(scratch);
        check(
            WORKING_BYTES,
            working.saturating_add(self.output),
            self.max_bytes,
        )?;
        if let Some(temporary) = &mut self.temporary
            && working > self.charged
        {
            temporary.reserve_more(WORKING_BYTES, working - self.charged)?;
            self.charged = working;
        }
        Ok(())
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
    use baozi_import::{ImportErrorKind, SharedByteBudget};

    use super::{Budget, OUTPUT_BYTES, UNREQUESTED_BASE_BYTES, UNREQUESTED_BYTES, WORKING_BYTES};

    #[test]
    fn scratch_uses_the_shared_peak_without_counting_output_again() {
        let ledger = SharedByteBudget::new(100);
        let _output = ledger.reserve(OUTPUT_BYTES, 20).unwrap();
        let temporary = ledger.reserve(WORKING_BYTES, 0).unwrap();
        let mut budget = Budget::new(100, 0, Some(temporary));
        budget.output(20).unwrap();
        budget.retain(30).unwrap();
        assert_eq!(ledger.used(), 50);
        budget.check_temporary(50).unwrap();
        assert_eq!(ledger.used(), 100);
        assert!(budget.check_temporary(51).is_err());
        budget.retain(30).unwrap();
        budget.scratch(20).unwrap();
        assert!(budget.scratch(21).is_err());
        drop(budget);
        assert_eq!(ledger.used(), 20);
    }

    #[test]
    fn unrequested_estimates_accumulate_relative_to_packed_output() {
        let mut small = Budget::new(u64::MAX, 0, None);
        small.output(1).unwrap();
        small.unrequested(UNREQUESTED_BASE_BYTES).unwrap();
        small.unrequested(16).unwrap();
        let error = small.unrequested(1).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: UNREQUESTED_BYTES,
                actual,
                maximum,
            } if *actual == UNREQUESTED_BASE_BYTES + 17 && *maximum == actual - 1
        ));

        let mut larger = Budget::new(u64::MAX, 0, None);
        larger.output(2).unwrap();
        larger.unrequested(UNREQUESTED_BASE_BYTES + 17).unwrap();
    }
}
