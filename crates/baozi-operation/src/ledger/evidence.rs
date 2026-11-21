use super::storage::StorageOwner;
use super::{LedgerEvidenceError, LedgerEvidencePurpose, capacity_bytes, release_evidence};
use crate::{CapacityPlan, CapacityPlanError, ReplacementCapacityPlan};

pub(super) fn try_allocate_dimension_rows<T>(
    count: usize,
    current_administrative_bytes: &mut u64,
    evidence_byte_limit: u64,
) -> Result<Vec<T>, LedgerEvidenceError> {
    let purpose = LedgerEvidencePurpose::Dimensions;
    let mut rows = Vec::new();
    let plan = CapacityPlan::for_type::<T>(0, rows.capacity(), count)
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let envelope_bytes = plan
        .envelope_delta_bytes()
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    let admitted = current_administrative_bytes
        .checked_add(envelope_bytes)
        .ok_or(LedgerEvidenceError::Capacity {
            purpose,
            cause: CapacityPlanError::CapacityOverflow,
        })?;
    if admitted > evidence_byte_limit {
        return Err(LedgerEvidenceError::LimitExceeded {
            purpose,
            value: admitted,
            limit: evidence_byte_limit,
        });
    }
    let actual_bytes = allocate_evidence(&mut rows, plan, purpose, envelope_bytes)?;
    *current_administrative_bytes += actual_bytes;
    Ok(rows)
}

pub(super) fn try_grow_selected_evidence_vec<T>(
    storage: StorageOwner<'_>,
    values: &mut Vec<T>,
    desired_capacity: usize,
    purpose: LedgerEvidencePurpose,
) -> Result<(), LedgerEvidenceError> {
    if desired_capacity <= values.capacity() {
        return Ok(());
    }
    let original_bytes =
        capacity_bytes(values).map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    storage
        .read()
        .current_administrative_bytes
        .checked_sub(original_bytes)
        .ok_or(LedgerEvidenceError::Capacity {
            purpose,
            cause: CapacityPlanError::CapacityOverflow,
        })?;
    let plan =
        ReplacementCapacityPlan::for_type::<T>(values.len(), values.capacity(), desired_capacity)
            .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?
            .candidate();
    let mut candidate = StorageCandidate::admit(storage, plan, purpose)?;
    candidate.allocate(plan, purpose)?;
    candidate.values.append(values);
    std::mem::swap(values, &mut candidate.values);
    drop(std::mem::take(&mut candidate.values));
    release_evidence(&mut candidate.admission.storage.write(), original_bytes);
    // The installed vector keeps the replacement's charge.
    candidate.admission.bytes = 0;
    Ok(())
}

struct StorageAdmission<'a> {
    storage: StorageOwner<'a>,
    bytes: u64,
}

impl<'a> StorageAdmission<'a> {
    fn new(
        mut storage: StorageOwner<'a>,
        bytes: u64,
        purpose: LedgerEvidencePurpose,
    ) -> Result<Self, LedgerEvidenceError> {
        if bytes != 0 {
            let mut state = storage.write();
            let admitted = state
                .current_administrative_bytes
                .checked_add(bytes)
                .ok_or(LedgerEvidenceError::Capacity {
                    purpose,
                    cause: CapacityPlanError::CapacityOverflow,
                })?;
            if admitted > state.evidence_byte_limit {
                return Err(LedgerEvidenceError::LimitExceeded {
                    purpose,
                    value: admitted,
                    limit: state.evidence_byte_limit,
                });
            }
            state.current_administrative_bytes = admitted;
        }
        Ok(Self { storage, bytes })
    }

    fn retain_actual_bytes(&mut self, actual_bytes: u64) {
        let unused_bytes = self.bytes - actual_bytes;
        if unused_bytes != 0 {
            release_evidence(&mut self.storage.write(), unused_bytes);
        }
        self.bytes = actual_bytes;
    }
}

impl Drop for StorageAdmission<'_> {
    fn drop(&mut self) {
        if self.bytes != 0 {
            release_evidence(&mut self.storage.write(), self.bytes);
        }
    }
}

struct StorageCandidate<'a, T> {
    // Fields drop in declaration order, including unwind: backing precedes its admission.
    values: Vec<T>,
    admission: StorageAdmission<'a>,
}

impl<'a, T> StorageCandidate<'a, T> {
    fn admit(
        storage: StorageOwner<'a>,
        plan: CapacityPlan,
        purpose: LedgerEvidencePurpose,
    ) -> Result<Self, LedgerEvidenceError> {
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
        let admission = StorageAdmission::new(storage, bytes, purpose)?;
        Ok(Self {
            values: Vec::new(),
            admission,
        })
    }

    fn allocate(
        &mut self,
        plan: CapacityPlan,
        purpose: LedgerEvidencePurpose,
    ) -> Result<(), LedgerEvidenceError> {
        let actual_bytes =
            allocate_evidence(&mut self.values, plan, purpose, self.admission.bytes)?;
        self.admission.retain_actual_bytes(actual_bytes);
        Ok(())
    }
}

fn allocate_evidence<T>(
    values: &mut Vec<T>,
    plan: CapacityPlan,
    purpose: LedgerEvidencePurpose,
    requested_bytes: u64,
) -> Result<u64, LedgerEvidenceError> {
    plan.verify_preflight(values.len(), values.capacity())
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })?;
    if plan.desired_capacity() <= values.capacity() {
        return plan
            .finish(values.len(), values.capacity())
            .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause });
    }
    let allocation_failed = || LedgerEvidenceError::AllocationFailed {
        purpose,
        requested_bytes,
    };
    #[cfg(test)]
    if super::test_take_evidence_allocation_failure() {
        return Err(allocation_failed());
    }
    values
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| allocation_failed())?;
    #[cfg(test)]
    let observed_capacity = if super::test_take_evidence_over_envelope_failure() {
        plan.envelope_capacity().saturating_add(1)
    } else {
        values.capacity()
    };
    #[cfg(not(test))]
    let observed_capacity = values.capacity();
    plan.finish(values.len(), observed_capacity)
        .map_err(|cause| LedgerEvidenceError::Capacity { purpose, cause })
}

#[cfg(test)]
mod tests {
    use super::super::storage::DynamicStorage;
    use super::super::{LedgerState, lock};
    use super::super::{
        PublicationState, test_evidence_allocation_guard, test_fail_next_evidence_allocation,
        test_fail_next_evidence_over_envelope,
    };
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    const BASE_EVIDENCE: u64 = 128;

    fn storage() -> Arc<Mutex<Option<LedgerState>>> {
        Arc::new(Mutex::new(Some(LedgerState {
            rows: Vec::new(),
            header: super::super::LedgerHeader {
                current_live_bytes: 0,
                peak_live_bytes: 0,
                active_reservations: 0,
                retained_output_bytes: 0,
                retained_output_reservations: 0,
                evidence_byte_limit: u64::MAX,
                current_administrative_bytes: BASE_EVIDENCE,
                publication: PublicationState::Open,
            },
        })))
    }

    struct DropProbe {
        storage: Arc<Mutex<Option<LedgerState>>>,
        observed_bytes: Arc<AtomicU64>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            let state = self
                .storage
                .try_lock()
                .expect("destructor runs without the storage guard");
            self.observed_bytes.store(
                state
                    .as_ref()
                    .expect("installed test storage")
                    .current_administrative_bytes,
                Ordering::SeqCst,
            );
        }
    }

    #[test]
    fn backing_drops_before_owned_charge_after_concurrent_counter_changes() {
        let storage = storage();
        let observed_bytes = Arc::new(AtomicU64::new(0));
        let mut selected = DynamicStorage::Shared(Arc::clone(&storage));
        let plan = CapacityPlan::for_exact_type::<DropProbe>(1).unwrap();
        let mut evidence = StorageCandidate::admit(
            StorageOwner(&mut selected),
            plan,
            LedgerEvidencePurpose::Progress,
        )
        .expect("evidence admission");
        evidence
            .allocate(plan, LedgerEvidencePurpose::Progress)
            .unwrap();
        evidence.values.push(DropProbe {
            storage: Arc::clone(&storage),
            observed_bytes: Arc::clone(&observed_bytes),
        });
        let owned_bytes = evidence.admission.bytes;
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let mut state = lock(&storage);
                    state.current_administrative_bytes += 29;
                    release_evidence(&mut state, 17);
                })
                .join()
                .expect("concurrent evidence owner");
        });
        drop(evidence);
        assert_eq!(
            observed_bytes.load(Ordering::SeqCst),
            BASE_EVIDENCE + owned_bytes + 12
        );
        let state = lock(&storage);
        assert_eq!(state.current_administrative_bytes, BASE_EVIDENCE + 12);
    }

    #[test]
    fn failed_allocation_releases_only_its_actual_admission() {
        let _guard = test_evidence_allocation_guard();
        for over_envelope in [false, true] {
            let storage = storage();
            let mut selected = DynamicStorage::Shared(Arc::clone(&storage));
            let plan = CapacityPlan::for_type::<u64>(0, 0, 4).unwrap();
            let mut evidence = StorageCandidate::<u64>::admit(
                StorageOwner(&mut selected),
                plan,
                LedgerEvidencePurpose::Progress,
            )
            .expect("evidence envelope admission");
            {
                let mut state = lock(&storage);
                state.current_administrative_bytes += 29;
                release_evidence(&mut state, 17);
            }
            if over_envelope {
                test_fail_next_evidence_over_envelope();
            } else {
                test_fail_next_evidence_allocation();
            }
            let error = evidence
                .allocate(plan, LedgerEvidencePurpose::Progress)
                .expect_err("injected allocation or capacity failure");
            if over_envelope {
                assert!(matches!(
                    error,
                    LedgerEvidenceError::Capacity {
                        purpose: LedgerEvidencePurpose::Progress,
                        cause: CapacityPlanError::CapacityEnvelopeViolated { .. },
                    }
                ));
            } else {
                assert!(matches!(
                    error,
                    LedgerEvidenceError::AllocationFailed {
                        purpose: LedgerEvidencePurpose::Progress,
                        requested_bytes: 32,
                    }
                ));
            }
            drop(evidence);
            let state = lock(&storage);
            assert_eq!(state.current_administrative_bytes, BASE_EVIDENCE + 12);
        }
    }

    #[test]
    fn selected_spare_capacity_preserves_backing_without_entering_the_allocator() {
        let _guard = test_evidence_allocation_guard();
        for shared in [false, true] {
            let state = Arc::try_unwrap(storage()).unwrap().into_inner().unwrap();
            let mut storage = DynamicStorage::Inline(state);
            if shared {
                storage.ensure_shared().unwrap();
            }
            let baseline = storage.read().current_administrative_bytes;
            let mut values = Vec::<u64>::new();
            try_grow_selected_evidence_vec(
                StorageOwner(&mut storage),
                &mut values,
                4,
                LedgerEvidencePurpose::Progress,
            )
            .unwrap();
            values.extend([11, 22]);
            let original_pointer = values.as_ptr();
            let original_capacity = values.capacity();
            let original_bytes = capacity_bytes(&values).unwrap();
            let before = storage.read().current_administrative_bytes;
            super::super::test_set_evidence_allocation_failure(true);
            try_grow_selected_evidence_vec(
                StorageOwner(&mut storage),
                &mut values,
                3,
                LedgerEvidencePurpose::Progress,
            )
            .unwrap();
            assert!(super::super::test_evidence_allocation_failure_is_armed());
            assert_eq!(values, [11, 22]);
            assert_eq!(values.as_ptr(), original_pointer);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(storage.read().current_administrative_bytes, before);
            super::super::test_set_evidence_allocation_failure(false);
            drop(values);
            release_evidence(&mut storage.write(), original_bytes);
            assert_eq!(storage.read().current_administrative_bytes, baseline);
        }
    }

    #[test]
    fn selected_replacement_keeps_original_owner_on_failure_and_charges_actual_capacity() {
        let _guard = test_evidence_allocation_guard();
        for shared in [false, true] {
            let state = Arc::try_unwrap(storage()).unwrap().into_inner().unwrap();
            let mut storage = DynamicStorage::Inline(state);
            if shared {
                storage.ensure_shared().unwrap();
            }
            let baseline = storage.read().current_administrative_bytes;
            let mut values = Vec::with_capacity(4);
            values.extend([11_u64, 22]);
            let original_capacity = values.capacity();
            let original_pointer = values.as_ptr();
            let original_bytes = capacity_bytes(&values).expect("source bytes");
            {
                let mut state = storage.write();
                state.current_administrative_bytes += original_bytes;
            }
            let desired_capacity = original_capacity + 1;
            let envelope =
                ReplacementCapacityPlan::for_type::<u64>(2, original_capacity, desired_capacity)
                    .expect("replacement plan")
                    .candidate_envelope_bytes()
                    .expect("replacement envelope");
            let limit = baseline + original_bytes + envelope;
            storage.write().evidence_byte_limit = limit - 1;
            let refused = try_grow_selected_evidence_vec(
                StorageOwner(&mut storage),
                &mut values,
                desired_capacity,
                LedgerEvidencePurpose::Progress,
            )
            .unwrap_err();
            assert_eq!(
                refused,
                LedgerEvidenceError::LimitExceeded {
                    purpose: LedgerEvidencePurpose::Progress,
                    value: limit,
                    limit: limit - 1,
                }
            );
            assert_eq!(values.as_ptr(), original_pointer);
            assert_eq!(
                storage.read().current_administrative_bytes,
                baseline + original_bytes
            );
            storage.write().evidence_byte_limit = limit;
            for over_envelope in [false, true] {
                if over_envelope {
                    test_fail_next_evidence_over_envelope();
                } else {
                    test_fail_next_evidence_allocation();
                }
                assert!(
                    try_grow_selected_evidence_vec(
                        StorageOwner(&mut storage),
                        &mut values,
                        desired_capacity,
                        LedgerEvidencePurpose::Progress,
                    )
                    .is_err()
                );
                assert_eq!(values, [11, 22]);
                assert_eq!(values.as_ptr(), original_pointer);
                assert_eq!(values.capacity(), original_capacity);
                let state = storage.read();
                assert_eq!(
                    state.current_administrative_bytes,
                    baseline + original_bytes
                );
            }
            try_grow_selected_evidence_vec(
                StorageOwner(&mut storage),
                &mut values,
                desired_capacity,
                LedgerEvidencePurpose::Progress,
            )
            .expect("qualified replacement");
            assert_eq!(values, [11, 22]);
            let replacement_bytes = capacity_bytes(&values).expect("replacement bytes");
            assert_eq!(
                storage.read().current_administrative_bytes,
                baseline + replacement_bytes
            );
            drop(values);
            release_evidence(&mut storage.write(), replacement_bytes);
            assert_eq!(storage.read().current_administrative_bytes, baseline);
        }
    }
}
