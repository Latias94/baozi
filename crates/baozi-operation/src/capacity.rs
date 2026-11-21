use std::fmt;
use std::mem::size_of;

/// Identifies the deterministic capacity-request policy used by this crate.
///
/// This revision describes Baozi's request and post-allocation checks only. It is not a claim
/// about the allocator selected by the final binary, its toolchain, or its target. Those facts are
/// collected by the repository qualification probe and never enter an operation or semantic
/// digest.
pub const CAPACITY_POLICY_REVISION: u32 = 1;

/// A checked, allocation-free plan for one `Vec`-compatible capacity change.
///
/// Stable Rust does not specify an upper bound for allocator-provided spare capacity. Baozi
/// therefore admits a deterministic power-of-two envelope, requests only the desired capacity,
/// and treats any larger observed result as a capacity-envelope violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapacityPlan {
    original_len: usize,
    original_capacity: usize,
    desired_capacity: usize,
    envelope_capacity: usize,
    element_size: usize,
}

/// A source-container capacity plan paired with its complete replacement allocation.
///
/// The source plan preserves the caller's minimum required capacity. The candidate plan promotes
/// that requirement to the source envelope, so an empty replacement requests geometric spare
/// capacity while retaining the single meaning of [`CapacityPlan::allocator_additional`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplacementCapacityPlan {
    source: CapacityPlan,
    candidate: CapacityPlan,
}

impl ReplacementCapacityPlan {
    /// Plans a complete growable replacement for values of `T`.
    pub fn for_type<T>(
        source_len: usize,
        source_capacity: usize,
        desired_capacity: usize,
    ) -> Result<Self, CapacityPlanError> {
        Self::with_element_size(
            source_len,
            source_capacity,
            desired_capacity,
            size_of::<T>(),
        )
    }

    /// Plans a complete growable replacement using an explicit element size.
    pub fn with_element_size(
        source_len: usize,
        source_capacity: usize,
        desired_capacity: usize,
        element_size: usize,
    ) -> Result<Self, CapacityPlanError> {
        let source = CapacityPlan::with_element_size(
            source_len,
            source_capacity,
            desired_capacity,
            element_size,
        )?;
        if source.desired_capacity() <= source.original_capacity() {
            return Err(CapacityPlanError::ReplacementNotRequired {
                desired_capacity: source.desired_capacity(),
                current_capacity: source.original_capacity(),
            });
        }
        let candidate =
            CapacityPlan::with_element_size(0, 0, source.envelope_capacity(), element_size)?;
        Ok(Self { source, candidate })
    }

    /// Returns the plan that qualifies the current live container.
    pub const fn source(self) -> CapacityPlan {
        self.source
    }

    /// Returns the plan for the empty replacement candidate.
    pub const fn candidate(self) -> CapacityPlan {
        self.candidate
    }

    /// Verifies that the live source still matches the captured state.
    pub fn verify_source(self, len: usize, capacity: usize) -> Result<(), CapacityPlanError> {
        self.source.verify_preflight(len, capacity)
    }

    /// Returns the complete replacement envelope that must be admitted alongside the source.
    pub fn candidate_envelope_bytes(self) -> Result<u64, CapacityPlanError> {
        self.candidate.envelope_delta_bytes()
    }
}

impl CapacityPlan {
    /// Plans a new vector with exactly the known element count as its capacity envelope.
    /// Zero-sized elements use the empty vector's existing capacity and require no backing.
    pub fn for_exact_type<T>(count: usize) -> Result<Self, CapacityPlanError> {
        let element_size = size_of::<T>();
        let original_capacity = Vec::<T>::new().capacity();
        let envelope_capacity = count.max(original_capacity);
        validate_capacity(envelope_capacity, element_size)?;
        Ok(Self {
            original_len: 0,
            original_capacity,
            desired_capacity: count,
            envelope_capacity,
            element_size,
        })
    }

    /// Plans capacity for values of `T` without entering the allocator.
    pub fn for_type<T>(
        len: usize,
        capacity: usize,
        desired_capacity: usize,
    ) -> Result<Self, CapacityPlanError> {
        Self::with_element_size(len, capacity, desired_capacity, size_of::<T>())
    }

    /// Plans capacity from an explicit element size.
    pub fn with_element_size(
        len: usize,
        capacity: usize,
        desired_capacity: usize,
        element_size: usize,
    ) -> Result<Self, CapacityPlanError> {
        if len > capacity {
            return Err(CapacityPlanError::InvalidState { len, capacity });
        }

        let desired_capacity = desired_capacity.max(len);
        let envelope_capacity = if element_size == 0 || desired_capacity <= capacity {
            capacity.max(desired_capacity)
        } else {
            desired_capacity
                .checked_next_power_of_two()
                .ok_or(CapacityPlanError::CapacityOverflow)?
        };

        validate_capacity(envelope_capacity, element_size)?;

        Ok(Self {
            original_len: len,
            original_capacity: capacity,
            desired_capacity,
            envelope_capacity,
            element_size,
        })
    }

    pub const fn original_len(self) -> usize {
        self.original_len
    }

    pub const fn original_capacity(self) -> usize {
        self.original_capacity
    }

    pub const fn desired_capacity(self) -> usize {
        self.desired_capacity
    }

    pub const fn envelope_capacity(self) -> usize {
        self.envelope_capacity
    }

    /// Returns the requested growth argument for `try_reserve_exact` at the captured length.
    ///
    /// The request is intentionally based on `desired_capacity`, not the conservative envelope.
    /// The full envelope is admitted before allocator entry; `finish` accepts an allocator result
    /// anywhere in `desired_capacity..=envelope_capacity` and rejects over-envelope growth.
    pub const fn allocator_additional(self) -> usize {
        if self.element_size == 0 {
            0
        } else {
            self.desired_capacity.saturating_sub(self.original_len)
        }
    }

    /// Returns the reservation increase required before allocator entry.
    pub fn envelope_delta_bytes(self) -> Result<u64, CapacityPlanError> {
        if self.element_size == 0 {
            return Ok(0);
        }
        checked_bytes(
            self.envelope_capacity
                .checked_sub(self.original_capacity)
                .ok_or(CapacityPlanError::CapacityOverflow)?,
            self.element_size,
        )
    }

    /// Rejects use after the source container changed.
    pub fn verify_preflight(self, len: usize, capacity: usize) -> Result<(), CapacityPlanError> {
        if len != self.original_len || capacity != self.original_capacity {
            return Err(CapacityPlanError::StalePlan {
                expected_len: self.original_len,
                expected_capacity: self.original_capacity,
                actual_len: len,
                actual_capacity: capacity,
            });
        }
        Ok(())
    }

    /// Verifies that observed capacity stays inside the admitted envelope and returns growth bytes.
    pub fn finish(self, len: usize, capacity: usize) -> Result<u64, CapacityPlanError> {
        if len != self.original_len {
            return Err(CapacityPlanError::StalePlan {
                expected_len: self.original_len,
                expected_capacity: self.original_capacity,
                actual_len: len,
                actual_capacity: capacity,
            });
        }
        if self.element_size == 0 {
            return Ok(0);
        }
        if capacity < self.desired_capacity || capacity > self.envelope_capacity {
            return Err(CapacityPlanError::CapacityEnvelopeViolated {
                policy_revision: CAPACITY_POLICY_REVISION,
                desired_capacity: self.desired_capacity,
                envelope_capacity: self.envelope_capacity,
                actual_capacity: capacity,
            });
        }
        checked_bytes(
            capacity.checked_sub(self.original_capacity).ok_or(
                CapacityPlanError::CapacityEnvelopeViolated {
                    policy_revision: CAPACITY_POLICY_REVISION,
                    desired_capacity: self.desired_capacity,
                    envelope_capacity: self.envelope_capacity,
                    actual_capacity: capacity,
                },
            )?,
            self.element_size,
        )
    }
}

fn validate_capacity(
    envelope_capacity: usize,
    element_size: usize,
) -> Result<(), CapacityPlanError> {
    if let Some(maximum_capacity) = (isize::MAX as usize).checked_div(element_size) {
        if envelope_capacity > maximum_capacity {
            return Err(CapacityPlanError::AllocationTooLarge {
                envelope_capacity,
                element_size,
            });
        }
        checked_bytes(envelope_capacity, element_size)?;
    }
    Ok(())
}

/// A capacity plan could not be created or completed inside its admitted envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CapacityPlanError {
    InvalidState {
        len: usize,
        capacity: usize,
    },
    CapacityOverflow,
    AllocationTooLarge {
        envelope_capacity: usize,
        element_size: usize,
    },
    StalePlan {
        expected_len: usize,
        expected_capacity: usize,
        actual_len: usize,
        actual_capacity: usize,
    },
    ReplacementNotRequired {
        desired_capacity: usize,
        current_capacity: usize,
    },
    CapacityEnvelopeViolated {
        policy_revision: u32,
        desired_capacity: usize,
        envelope_capacity: usize,
        actual_capacity: usize,
    },
}

impl fmt::Display for CapacityPlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidState { len, capacity } => {
                write!(formatter, "length {len} exceeds capacity {capacity}")
            }
            Self::CapacityOverflow => formatter.write_str("capacity planning overflowed"),
            Self::AllocationTooLarge {
                envelope_capacity,
                element_size,
            } => write!(
                formatter,
                "capacity envelope {envelope_capacity} at {element_size} bytes per element exceeds the allocation contract"
            ),
            Self::StalePlan {
                expected_len,
                expected_capacity,
                actual_len,
                actual_capacity,
            } => write!(
                formatter,
                "capacity plan expected len/capacity {expected_len}/{expected_capacity}, observed {actual_len}/{actual_capacity}"
            ),
            Self::ReplacementNotRequired {
                desired_capacity,
                current_capacity,
            } => write!(
                formatter,
                "complete replacement requires growth, but desired capacity {desired_capacity} fits current capacity {current_capacity}"
            ),
            Self::CapacityEnvelopeViolated {
                policy_revision,
                desired_capacity,
                envelope_capacity,
                actual_capacity,
            } => write!(
                formatter,
                "capacity policy revision {policy_revision} required {desired_capacity}..={envelope_capacity}, allocator reported {actual_capacity}"
            ),
        }
    }
}

impl std::error::Error for CapacityPlanError {}

fn checked_bytes(capacity: usize, element_size: usize) -> Result<u64, CapacityPlanError> {
    let bytes = capacity
        .checked_mul(element_size)
        .ok_or(CapacityPlanError::CapacityOverflow)?;
    u64::try_from(bytes).map_err(|_| CapacityPlanError::CapacityOverflow)
}
