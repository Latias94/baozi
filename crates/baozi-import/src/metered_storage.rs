use crate::dependency::DependencyOriginIssuer;
use crate::error::ScopeAbortCause;
use crate::scope::ImportStorageClass;
use crate::store::ImportStoreReservation;
use baozi_core::OrderedMap;
use baozi_operation::{CapacityPlan, CapacityPlanError, ReplacementCapacityPlan};
use std::cell::RefCell;
use std::fmt;
use std::ops::{Deref, DerefMut};

/// Import-owned vector storage coupled to the reservation covering its backing allocation.
///
/// Field order is part of the safety contract: elements and backing storage are dropped before the
/// capacity reservation is released.
#[must_use = "accounted storage must remain coupled until it is dropped or terminally transferred"]
pub(crate) struct AccountedVec<T> {
    values: Vec<T>,
    capacity: Option<ImportStoreReservation>,
}

pub(crate) struct AccountedVecIntoIter<T> {
    values: std::vec::IntoIter<T>,
    _capacity: Option<ImportStoreReservation>,
}

pub(crate) type AccountedReservationVec = AccountedVec<ImportStoreReservation>;

pub(crate) fn metered_replacement_plan_with_element_size(
    len: usize,
    capacity: usize,
    required_capacity: usize,
    element_size: usize,
) -> Result<CapacityPlan, CapacityPlanError> {
    let desired = capacity.saturating_mul(2).max(required_capacity).max(4);
    let growth = CapacityPlan::with_element_size(len, capacity, desired, element_size)?;
    CapacityPlan::with_element_size(0, 0, growth.envelope_capacity(), element_size)
}

pub(crate) fn metered_vec_replacement_plan<T>(
    len: usize,
    capacity: usize,
    required_capacity: usize,
) -> Result<CapacityPlan, CapacityPlanError> {
    metered_replacement_plan_with_element_size(
        len,
        capacity,
        required_capacity,
        std::mem::size_of::<T>(),
    )
}

/// Session-bound vector storage coupled to the reservation for its complete allocation.
///
/// The interface never exposes a mutable `Vec`, so capacity changes cannot bypass the meter.
/// Field order is part of the contract: elements and backing storage drop before the token.
#[must_use = "metered vector storage must remain coupled to its capacity reservation"]
pub struct MeteredVec<'scope, T> {
    pub(crate) values: Vec<T>,
    pub(crate) capacity: Option<ImportStoreReservation>,
    pub(crate) identity: StorageIdentity<'scope>,
    pub(crate) class: ImportStorageClass,
    pub(crate) resource: &'static str,
}

/// Session-bound string storage coupled to the reservation for its complete allocation.
#[must_use = "metered string storage must remain coupled to its capacity reservation"]
pub struct MeteredString<'scope> {
    pub(crate) value: String,
    pub(crate) capacity: Option<ImportStoreReservation>,
    pub(crate) identity: StorageIdentity<'scope>,
    pub(crate) class: ImportStorageClass,
    pub(crate) resource: &'static str,
}

/// Session-bound ordered-map storage coupled to the reservation for its complete allocation.
#[must_use = "metered map storage must remain coupled to its capacity reservation"]
pub struct MeteredOrderedMap<'scope, K, V> {
    pub(crate) value: OrderedMap<K, V>,
    pub(crate) capacity: Option<ImportStoreReservation>,
    pub(crate) identity: StorageIdentity<'scope>,
    pub(crate) class: ImportStorageClass,
    pub(crate) resource: &'static str,
}

/// Decoded text whose logical bytes and allocator slack are accounted independently.
///
/// Field order keeps the backing string alive until both reservations can be released.
#[must_use = "decoded text must remain coupled to its exact and allocator-slack reservations"]
pub struct MeteredDecodedText<'scope> {
    pub(crate) value: String,
    pub(crate) decoded_len: usize,
    pub(crate) decoded: Option<ImportStoreReservation>,
    pub(crate) allocator_slack: Option<ImportStoreReservation>,
    pub(crate) identity: StorageIdentity<'scope>,
    pub(crate) resource: &'static str,
}

/// A scoped conservative allowance for opaque backend allocations.
///
/// This owner is deliberately non-transferable to canonical scene storage.
#[must_use = "opaque backend work must retain its scoped allocation allowance"]
pub struct MeteredOpaqueAllowance<'scope> {
    pub(crate) reservation: Option<ImportStoreReservation>,
    pub(crate) scope: std::marker::PhantomData<&'scope ()>,
}

/// Independent session identity and the session's sole terminal latch.
/// This contains no store, context, execution or control capability.
#[derive(Clone, Copy)]
pub(crate) struct StorageIdentity<'session> {
    pub(crate) issuer: &'session DependencyOriginIssuer,
    pub(crate) terminal: &'session RefCell<Option<ScopeAbortCause>>,
}

impl<T> MeteredVec<'_, T> {
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn capacity(&self) -> usize {
        self.values.capacity()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.values
    }

    /// Provides mutable element access without permitting changes to the backing capacity.
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.values
    }

    pub fn pop(&mut self) -> Option<T> {
        self.values.pop()
    }

    pub fn truncate(&mut self, len: usize) {
        self.values.truncate(len);
    }

    pub fn swap_remove(&mut self, index: usize) -> T {
        self.values.swap_remove(index)
    }

    pub fn retain(&mut self, predicate: impl FnMut(&T) -> bool) {
        self.values.retain(predicate);
    }

    pub fn sort_unstable_by(&mut self, compare: impl FnMut(&T, &T) -> std::cmp::Ordering) {
        self.values.sort_unstable_by(compare);
    }
}

impl MeteredString<'_> {
    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn len(&self) -> usize {
        self.value.len()
    }

    pub fn capacity(&self) -> usize {
        self.value.capacity()
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn truncate(&mut self, len: usize) {
        self.value.truncate(len);
    }
}

impl MeteredDecodedText<'_> {
    pub fn as_str(&self) -> &str {
        &self.value
    }

    pub fn len(&self) -> usize {
        self.value.len()
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn decoded_bytes(&self) -> u64 {
        self.decoded
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes)
    }

    pub fn allocator_slack_bytes(&self) -> u64 {
        self.allocator_slack
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes)
    }
}

impl MeteredOpaqueAllowance<'_> {
    pub fn bytes(&self) -> u64 {
        self.reservation
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes)
    }
}

impl<K, V> MeteredOrderedMap<'_, K, V> {
    pub fn len(&self) -> usize {
        self.value.len()
    }

    pub fn capacity(&self) -> usize {
        self.value.capacity()
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&K, &V)> {
        self.value.iter()
    }
}

impl<K: Ord, V> MeteredOrderedMap<'_, K, V> {
    pub fn get(&self, key: &K) -> Option<&V> {
        self.value.get(key)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.value.contains_key(key)
    }
}

/// A fully admitted replacement that cannot mutate the live owner before commit.
#[must_use = "commit or drop the candidate without separating its allocation from its reservation"]
pub(crate) struct AccountedVecCandidate<'owner, T> {
    owner: &'owner mut AccountedVec<T>,
    replacement: AccountedVec<T>,
}

impl<T> AccountedVec<T> {
    pub(crate) const fn new() -> Self {
        Self {
            values: Vec::new(),
            capacity: None,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.values.capacity()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub(crate) fn has_slots(&self, additional: usize) -> bool {
        self.values
            .len()
            .checked_add(additional)
            .is_some_and(|required| required <= self.values.capacity())
    }

    pub(crate) fn capacity_bytes(&self) -> u64 {
        self.capacity
            .as_ref()
            .map_or(0, ImportStoreReservation::bytes)
    }

    pub(crate) fn prepare_replacement(
        &mut self,
        additional: usize,
        resource: &'static str,
        reserve: impl FnOnce(u64) -> Result<ImportStoreReservation, ScopeAbortCause>,
    ) -> Result<Option<AccountedVecCandidate<'_, T>>, ScopeAbortCause> {
        let required_capacity =
            self.values.len().checked_add(additional).ok_or_else(|| {
                capacity_plan_cause(resource, CapacityPlanError::CapacityOverflow)
            })?;
        self.prepare_replacement_capacity(required_capacity, resource, reserve)
    }

    pub(crate) fn prepare_replacement_capacity(
        &mut self,
        required_capacity: usize,
        resource: &'static str,
        reserve: impl FnOnce(u64) -> Result<ImportStoreReservation, ScopeAbortCause>,
    ) -> Result<Option<AccountedVecCandidate<'_, T>>, ScopeAbortCause> {
        if required_capacity <= self.values.capacity() {
            return Ok(None);
        }

        let replacement_plan = ReplacementCapacityPlan::for_type::<T>(
            self.values.len(),
            self.values.capacity(),
            required_capacity,
        )
        .map_err(|cause| capacity_plan_cause(resource, cause))?;
        let admitted = replacement_plan
            .candidate_envelope_bytes()
            .map_err(|cause| capacity_plan_cause(resource, cause))?;
        let capacity = if admitted == 0 {
            None
        } else {
            let capacity = reserve(admitted)?;
            if capacity.bytes() < admitted {
                return Err(ScopeAbortCause::DescriptorContract {
                    code: "accounted-capacity-reservation-under-covered",
                });
            }
            Some(capacity)
        };
        let mut replacement = Self {
            values: Vec::new(),
            capacity,
        };

        replacement_plan
            .verify_source(self.values.len(), self.values.capacity())
            .map_err(|cause| capacity_plan_cause(resource, cause))?;
        let candidate_plan = replacement_plan.candidate();
        candidate_plan
            .verify_preflight(replacement.values.len(), replacement.values.capacity())
            .map_err(|cause| capacity_plan_cause(resource, cause))?;
        if fail_next_allocation() {
            return Err(ScopeAbortCause::Allocation { resource });
        }
        replacement
            .values
            .try_reserve_exact(candidate_plan.allocator_additional())
            .map_err(|_| ScopeAbortCause::Allocation { resource })?;
        if fail_next_qualification() {
            return Err(capacity_plan_cause(
                resource,
                CapacityPlanError::CapacityEnvelopeViolated {
                    policy_revision: baozi_operation::CAPACITY_POLICY_REVISION,
                    desired_capacity: candidate_plan.desired_capacity(),
                    envelope_capacity: candidate_plan.envelope_capacity(),
                    actual_capacity: replacement.values.capacity(),
                },
            ));
        }
        candidate_plan
            .finish(replacement.values.len(), replacement.values.capacity())
            .map_err(|cause| capacity_plan_cause(resource, cause))?;

        Ok(Some(AccountedVecCandidate {
            owner: self,
            replacement,
        }))
    }

    pub(crate) fn try_reserve(
        &mut self,
        additional: usize,
        resource: &'static str,
        reserve: impl FnOnce(u64) -> Result<ImportStoreReservation, ScopeAbortCause>,
    ) -> Result<(), ScopeAbortCause> {
        if let Some(candidate) = self.prepare_replacement(additional, resource, reserve)? {
            candidate.commit();
        }
        Ok(())
    }

    pub(crate) fn try_reserve_capacity(
        &mut self,
        required_capacity: usize,
        resource: &'static str,
        reserve: impl FnOnce(u64) -> Result<ImportStoreReservation, ScopeAbortCause>,
    ) -> Result<(), ScopeAbortCause> {
        if let Some(candidate) =
            self.prepare_replacement_capacity(required_capacity, resource, reserve)?
        {
            candidate.commit();
        }
        Ok(())
    }

    pub(crate) fn try_push_reserved(&mut self, value: T) -> Result<(), T> {
        if !self.has_slots(1) {
            return Err(value);
        }
        self.values.push(value);
        Ok(())
    }

    pub(crate) fn push_reserved_infallible(&mut self, value: T) {
        assert!(
            self.has_slots(1),
            "a publication token may move only after its destination slot is admitted"
        );
        self.values.push(value);
    }

    pub(crate) fn try_extend_from_slice_reserved(&mut self, source: &[T]) -> Result<(), ()>
    where
        T: Copy,
    {
        if !self.has_slots(source.len()) {
            return Err(());
        }
        self.values.extend_from_slice(source);
        Ok(())
    }

    pub(crate) fn pop(&mut self) -> Option<T> {
        self.values.pop()
    }

    pub(crate) fn sort_unstable(&mut self)
    where
        T: Ord,
    {
        self.values.sort_unstable();
    }

    pub(crate) fn dedup(&mut self)
    where
        T: PartialEq,
    {
        self.values.dedup();
    }

    pub(crate) fn take(&mut self) -> Self {
        std::mem::take(self)
    }

    pub(crate) fn into_parts(mut self) -> (Vec<T>, Option<ImportStoreReservation>) {
        (std::mem::take(&mut self.values), self.capacity.take())
    }

    pub(crate) fn into_vec(self) -> Vec<T> {
        let (values, capacity) = self.into_parts();
        drop(capacity);
        values
    }
}

impl<T> Drop for AccountedVec<T> {
    fn drop(&mut self) {
        let values = std::mem::take(&mut self.values);
        if let Some(capacity) = self.capacity.take() {
            capacity.release_storage(values);
        } else {
            drop(values);
        }
    }
}

impl AccountedVec<u8> {
    pub(crate) fn append_snapshot(
        mut self,
        source: &[u8],
        eof: bool,
        exec: &mut crate::store::ImportRootExecution<'_, '_>,
        dimension: crate::ImportDimension,
    ) -> Result<Self, ScopeAbortCause> {
        if !self.has_slots(source.len()) {
            let required = self.values.len().checked_add(source.len()).ok_or_else(|| {
                capacity_plan_cause("asset-snapshot", CapacityPlanError::CapacityOverflow)
            })?;
            self = if eof {
                self.reserve_snapshot_capacity(required, exec, dimension)?
            } else {
                self.grow_snapshot(required, exec, dimension)?
            };
        }
        self.try_extend_from_slice_reserved(source).map_err(|()| {
            ScopeAbortCause::DescriptorContract {
                code: "asset-snapshot-slots-not-admitted",
            }
        })?;
        Ok(self)
    }

    /// Grows one unique acquisition allocation. A failed acquisition consumes the whole owner;
    /// no cache row or reusable source buffer needs a separately allocated replacement.
    pub(crate) fn grow_snapshot(
        self,
        required: usize,
        exec: &mut crate::store::ImportRootExecution<'_, '_>,
        dimension: crate::ImportDimension,
    ) -> Result<Self, ScopeAbortCause> {
        let plan =
            CapacityPlan::for_type::<u8>(self.values.len(), self.values.capacity(), required)
                .map_err(|cause| capacity_plan_cause("asset-snapshot", cause))?;
        self.reserve_snapshot_capacity(plan.envelope_capacity(), exec, dimension)
    }

    /// Admits one concrete byte-vector capacity. Exact readers can request their final length.
    pub(crate) fn reserve_snapshot_capacity(
        mut self,
        capacity: usize,
        exec: &mut crate::store::ImportRootExecution<'_, '_>,
        dimension: crate::ImportDimension,
    ) -> Result<Self, ScopeAbortCause> {
        const RESOURCE: &str = "asset-snapshot";
        if capacity <= self.values.capacity() {
            return Ok(self);
        }
        if capacity > isize::MAX as usize {
            return Err(capacity_plan_cause(
                RESOURCE,
                CapacityPlanError::AllocationTooLarge {
                    envelope_capacity: capacity,
                    element_size: 1,
                },
            ));
        }
        let bytes = capacity as u64;
        match &mut self.capacity {
            Some(reservation) => {
                exec.poll()
                    .map_err(|cause| cause.into_scope_abort_cause())?;
                exec.resize(reservation, bytes)
                    .map_err(|cause| cause.into_scope_abort_cause())?;
            }
            None => {
                self.capacity = Some(
                    exec.reserve(dimension, bytes)
                        .map_err(|cause| cause.into_scope_abort_cause())?,
                )
            }
        }
        if fail_next_allocation() {
            return Err(ScopeAbortCause::Allocation { resource: RESOURCE });
        }
        let additional = capacity - self.values.len();
        self.values
            .try_reserve_exact(additional)
            .map_err(|_| ScopeAbortCause::Allocation { resource: RESOURCE })?;
        let actual = self.values.capacity();
        if fail_next_qualification() || actual != capacity {
            return Err(capacity_plan_cause(
                RESOURCE,
                CapacityPlanError::CapacityEnvelopeViolated {
                    policy_revision: baozi_operation::CAPACITY_POLICY_REVISION,
                    desired_capacity: capacity,
                    envelope_capacity: capacity,
                    actual_capacity: actual,
                },
            ));
        }
        Ok(self)
    }
}

impl<T> AccountedVecCandidate<'_, T> {
    /// Atomically replaces the owner without allocator or ledger entry.
    pub(crate) fn commit(mut self) {
        assert!(
            self.replacement.has_slots(self.owner.len()),
            "an admitted replacement must hold every live element without allocation"
        );
        self.replacement.values.append(&mut self.owner.values);
        std::mem::swap(self.owner, &mut self.replacement);
    }
}

impl<T> Default for AccountedVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> IntoIterator for AccountedVec<T> {
    type Item = T;
    type IntoIter = AccountedVecIntoIter<T>;

    fn into_iter(mut self) -> Self::IntoIter {
        let values = std::mem::take(&mut self.values);
        let capacity = self.capacity.take();
        AccountedVecIntoIter {
            values: values.into_iter(),
            _capacity: capacity,
        }
    }
}

impl<T> Drop for AccountedVecIntoIter<T> {
    fn drop(&mut self) {
        let values = std::mem::replace(&mut self.values, Vec::new().into_iter());
        if let Some(capacity) = self._capacity.take() {
            capacity.release_storage(values);
        } else {
            drop(values);
        }
    }
}

impl<T> Iterator for AccountedVecIntoIter<T> {
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        self.values.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.values.size_hint()
    }
}

impl<T> ExactSizeIterator for AccountedVecIntoIter<T> {}

impl<T: PartialEq> PartialEq for AccountedVec<T> {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl<T: Eq> Eq for AccountedVec<T> {}

impl<T> Deref for AccountedVec<T> {
    type Target = [T];

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

impl<T> DerefMut for AccountedVec<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.values
    }
}

impl<T: fmt::Debug> fmt::Debug for AccountedVec<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountedVec")
            .field("values", &self.values)
            .field("capacity_bytes", &self.capacity_bytes())
            .finish()
    }
}

pub(crate) fn capacity_plan_cause(
    resource: &'static str,
    cause: CapacityPlanError,
) -> ScopeAbortCause {
    match cause {
        CapacityPlanError::CapacityOverflow | CapacityPlanError::AllocationTooLarge { .. } => {
            ScopeAbortCause::ResourceLimit {
                resource,
                limit: u64::MAX,
            }
        }
        CapacityPlanError::InvalidState { .. } | CapacityPlanError::StalePlan { .. } => {
            ScopeAbortCause::DescriptorContract {
                code: "capacity-plan-contract-failed",
            }
        }
        cause @ CapacityPlanError::CapacityEnvelopeViolated { .. } => {
            ScopeAbortCause::CapacityEnvelope { resource, cause }
        }
        _ => ScopeAbortCause::DescriptorContract {
            code: "capacity-plan-error-unknown",
        },
    }
}

#[cfg(test)]
std::thread_local! {
    static FAIL_NEXT_ALLOCATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_NEXT_QUALIFICATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn fail_next_allocation() -> bool {
    FAIL_NEXT_ALLOCATION.with(|fault| fault.replace(false))
}

#[cfg(not(test))]
const fn fail_next_allocation() -> bool {
    false
}

#[cfg(test)]
fn fail_next_qualification() -> bool {
    FAIL_NEXT_QUALIFICATION.with(|fault| fault.replace(false))
}

#[cfg(not(test))]
const fn fail_next_qualification() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{ImportDimension, ImportOperationControl};
    use crate::limits::ResourceLimits;
    use crate::store::{ImportStoreHostError, ImportStoreSessionOwner, try_import_store_plan};

    struct StoreHarness {
        owner: ImportStoreSessionOwner,
    }

    impl StoreHarness {
        fn new() -> Self {
            let limits = ResourceLimits::default();
            let plan = try_import_store_plan(&limits).expect("test import store plan is valid");

            let owner = ImportStoreSessionOwner::try_new(ImportOperationControl::default(), plan)
                .expect("test import store owner must start");
            Self { owner }
        }

        fn reserve(
            &mut self,
            dimension: ImportDimension,
            bytes: u64,
        ) -> Result<ImportStoreReservation, ScopeAbortCause> {
            self.owner
                .with_root_execution(|exec| exec.reserve(dimension, bytes))
                .map_err(|cause| cause.into_scope_abort_cause())
        }

        fn reserve_scratch(
            &mut self,
            bytes: u64,
        ) -> Result<ImportStoreReservation, ScopeAbortCause> {
            self.reserve(ImportDimension::ScratchBytes, bytes)
        }

        fn live_bytes(&mut self, dimension: ImportDimension) -> u64 {
            self.owner
                .with_root_execution(|exec| exec.dimension_state(dimension))
                .unwrap()
                .live_bytes()
        }
    }

    fn with_store_body(body: impl FnOnce(&mut StoreHarness)) {
        let mut store = StoreHarness::new();
        let baseline = ImportDimension::ALL.map(|dimension| store.live_bytes(dimension));
        body(&mut store);
        let after = ImportDimension::ALL.map(|dimension| store.live_bytes(dimension));
        assert_eq!(after, baseline);
    }

    #[test]
    fn unique_snapshot_growth_discards_its_owner_on_allocation_or_capacity_failure() {
        for qualification in [false, true] {
            with_store_body(|store| {
                store
                    .owner
                    .with_root_execution(|exec| {
                        let baseline = exec
                            .dimension_state(ImportDimension::PrimaryBytes)?
                            .live_bytes();
                        let mut bytes = AccountedVec::new()
                            .grow_snapshot(64, exec, ImportDimension::PrimaryBytes)
                            .unwrap();
                        bytes.try_extend_from_slice_reserved(&[7; 64]).unwrap();
                        if qualification {
                            FAIL_NEXT_QUALIFICATION.with(|fault| fault.set(true));
                        } else {
                            FAIL_NEXT_ALLOCATION.with(|fault| fault.set(true));
                        }
                        let failure = bytes
                            .grow_snapshot(128, exec, ImportDimension::PrimaryBytes)
                            .unwrap_err();
                        assert!(matches!(
                            failure,
                            ScopeAbortCause::Allocation {
                                resource: "asset-snapshot"
                            } | ScopeAbortCause::CapacityEnvelope {
                                resource: "asset-snapshot",
                                ..
                            }
                        ));
                        assert_eq!(
                            exec.dimension_state(ImportDimension::PrimaryBytes)?
                                .live_bytes(),
                            baseline
                        );
                        Ok::<_, ImportStoreHostError>(())
                    })
                    .unwrap();
            });
        }
    }

    #[test]
    fn empty_hinted_stream_never_attempts_a_speculative_payload_allocation() {
        with_store_body(|store| {
            store
                .owner
                .with_root_execution(|exec| {
                    let opened = baozi_io::OpenedAsset::new(
                        baozi_io::AuthorityDomain::new(),
                        baozi_io::AssetPath::new("empty.bin").unwrap(),
                        std::io::Cursor::new(Vec::<u8>::new()),
                        Some(baozi_io::AssetLength::Hint(1024 * 1024)),
                    );
                    FAIL_NEXT_ALLOCATION.with(|fault| fault.set(true));
                    let snapshot = crate::scope::read_opened_asset(
                        exec,
                        crate::asset_open::OpenedAssetOwner::new(opened),
                        crate::ImportProgressPhase::AcquirePrimary,
                        ImportDimension::PrimaryBytes,
                        2 * 1024 * 1024,
                        2 * 1024 * 1024,
                    )
                    .unwrap();
                    assert_eq!(snapshot.capacity_bytes(), 0);
                    assert!(FAIL_NEXT_ALLOCATION.with(|fault| fault.replace(false)));
                    Ok::<_, ImportStoreHostError>(())
                })
                .unwrap();
        });
    }

    struct DropProbe<'a> {
        observe_live_bytes: &'a dyn Fn() -> u64,
        expected_live_bytes: u64,
    }

    impl Drop for DropProbe<'_> {
        fn drop(&mut self) {
            assert_eq!(
                (self.observe_live_bytes)(),
                self.expected_live_bytes,
                "element storage must drop before its capacity attribution is refunded"
            );
        }
    }

    #[test]
    fn shared_replacement_capacity_policy_is_exact_at_one_four_and_five_elements() {
        fn assert_typed_policy<T>() {
            for (required, expected_envelope) in [(1, 4), (4, 4), (5, 8)] {
                let replacement = metered_vec_replacement_plan::<T>(0, 0, required)
                    .expect("small vector capacity plan must fit");
                assert_eq!(replacement.desired_capacity(), expected_envelope);
                assert_eq!(replacement.envelope_capacity(), expected_envelope);
                assert_eq!(
                    replacement
                        .envelope_delta_bytes()
                        .expect("small vector envelope bytes must fit"),
                    u64::try_from(
                        expected_envelope
                            .checked_mul(std::mem::size_of::<T>())
                            .expect("small vector envelope bytes must fit usize")
                    )
                    .expect("small vector envelope bytes must fit u64")
                );
            }
        }

        assert_typed_policy::<u8>();
        assert_typed_policy::<[usize; 3]>();

        let replacement = metered_replacement_plan_with_element_size(0, 0, 5, 1)
            .expect("small string capacity plan must fit");
        assert_eq!(replacement.envelope_capacity(), 8);
        assert_eq!(replacement.envelope_delta_bytes().unwrap(), 8);
    }

    #[test]
    fn owner_drops_elements_before_releasing_capacity() {
        with_store_body(|store| {
            store
                .owner
                .with_root_execution(|exec| {
                    let baseline = exec
                        .dimension_state(ImportDimension::ScratchBytes)?
                        .live_bytes();
                    let mut values = AccountedVec::new();
                    values
                        .try_reserve(1, "drop-order", |bytes| {
                            exec.reserve_retained(ImportDimension::ScratchBytes, bytes)
                                .map_err(ImportStoreHostError::into_scope_abort_cause)
                        })
                        .unwrap();
                    let capacity_bytes =
                        u64::try_from(values.capacity() * std::mem::size_of::<DropProbe<'_>>())
                            .unwrap();
                    assert_eq!(values.capacity_bytes(), capacity_bytes);
                    assert_eq!(
                        exec.dimension_state(ImportDimension::ScratchBytes)?
                            .live_bytes(),
                        baseline + capacity_bytes
                    );
                    let observe_live_bytes = || {
                        exec.dimension_state(ImportDimension::ScratchBytes)
                            .expect("the scratch dimension remains observable")
                            .live_bytes()
                    };
                    let mut values = values;
                    values
                        .try_push_reserved(DropProbe {
                            observe_live_bytes: &observe_live_bytes,
                            expected_live_bytes: baseline + capacity_bytes,
                        })
                        .unwrap_or_else(|_| panic!("reserved slot must accept the probe"));
                    drop(values);
                    assert_eq!(
                        exec.dimension_state(ImportDimension::ScratchBytes)?
                            .live_bytes(),
                        baseline
                    );
                    Ok::<_, ImportStoreHostError>(())
                })
                .unwrap();
        });
    }

    #[test]
    fn consuming_iteration_holds_capacity_until_remaining_elements_drop() {
        with_store_body(|store| {
            store
                .owner
                .with_root_execution(|exec| {
                    let baseline = exec
                        .dimension_state(ImportDimension::ScratchBytes)?
                        .live_bytes();
                    let mut values = AccountedVec::new();
                    values
                        .try_reserve(2, "into-iter-drop-order", |bytes| {
                            exec.reserve_retained(ImportDimension::ScratchBytes, bytes)
                                .map_err(ImportStoreHostError::into_scope_abort_cause)
                        })
                        .unwrap();
                    let capacity_bytes =
                        u64::try_from(values.capacity() * std::mem::size_of::<DropProbe<'_>>())
                            .unwrap();
                    assert_eq!(values.capacity_bytes(), capacity_bytes);
                    let expected_live_bytes = baseline + capacity_bytes;
                    let observe_live_bytes = || {
                        exec.dimension_state(ImportDimension::ScratchBytes)
                            .expect("the scratch dimension remains observable")
                            .live_bytes()
                    };
                    let mut values = values;
                    for _ in 0..2 {
                        values
                            .try_push_reserved(DropProbe {
                                observe_live_bytes: &observe_live_bytes,
                                expected_live_bytes: baseline + capacity_bytes,
                            })
                            .unwrap_or_else(|_| panic!("reserved slot must accept the probe"));
                    }
                    let mut values = values.into_iter();
                    drop(values.next());
                    assert_eq!(
                        exec.dimension_state(ImportDimension::ScratchBytes)?
                            .live_bytes(),
                        expected_live_bytes
                    );
                    drop(values);
                    assert_eq!(
                        exec.dimension_state(ImportDimension::ScratchBytes)?
                            .live_bytes(),
                        baseline
                    );
                    Ok::<_, ImportStoreHostError>(())
                })
                .unwrap();
        });
    }

    #[test]
    fn storage_drop_probe_rejects_refund_before_payload_drop() {
        with_store_body(|store| {
            store
                .owner
                .with_root_execution(|exec| {
                    let baseline = exec
                        .dimension_state(ImportDimension::ScratchBytes)?
                        .live_bytes();
                    let mut values = AccountedVec::new();
                    values
                        .try_reserve(1, "early-refund-witness", |bytes| {
                            exec.reserve_retained(ImportDimension::ScratchBytes, bytes)
                                .map_err(ImportStoreHostError::into_scope_abort_cause)
                        })
                        .unwrap();
                    let capacity_bytes =
                        u64::try_from(values.capacity() * std::mem::size_of::<DropProbe<'_>>())
                            .unwrap();
                    assert_eq!(values.capacity_bytes(), capacity_bytes);
                    let observe_live_bytes = || {
                        exec.dimension_state(ImportDimension::ScratchBytes)
                            .expect("the scratch dimension remains observable")
                            .live_bytes()
                    };
                    let mut values = values;
                    values
                        .try_push_reserved(DropProbe {
                            observe_live_bytes: &observe_live_bytes,
                            expected_live_bytes: baseline + capacity_bytes,
                        })
                        .unwrap_or_else(|_| panic!("reserved slot must accept the probe"));

                    values.capacity.take().unwrap().release_storage(());
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        drop(values);
                    }));
                    let payload = result.expect_err("the storage oracle must reject early refund");
                    assert!(payload.downcast_ref::<String>().is_some_and(|message| {
                        message.contains(
                            "element storage must drop before its capacity attribution is refunded",
                        )
                    }));
                    assert_eq!(
                        exec.dimension_state(ImportDimension::ScratchBytes)?
                            .live_bytes(),
                        baseline
                    );
                    Ok::<_, ImportStoreHostError>(())
                })
                .unwrap();
        });
    }

    #[test]
    fn failed_candidates_preserve_the_live_owner_and_release_candidate_capacity() {
        with_store_body(|store| {
            let mut values = AccountedVec::new();
            values
                .try_reserve(1, "candidate", |bytes| store.reserve_scratch(bytes))
                .expect("initial capacity");
            values
                .try_push_reserved(7_u64)
                .unwrap_or_else(|_| panic!("initial slot"));
            let original_capacity = values.capacity();
            let original_bytes = values.capacity_bytes();
            let original_live = store.live_bytes(ImportDimension::ScratchBytes);

            FAIL_NEXT_ALLOCATION.with(|fault| fault.set(true));
            assert!(matches!(
                values.try_reserve(1, "candidate", |bytes| store.reserve_scratch(bytes)),
                Err(ScopeAbortCause::Allocation {
                    resource: "candidate"
                })
            ));
            assert_eq!(&*values, &[7]);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(values.capacity_bytes(), original_bytes);
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                original_live
            );

            FAIL_NEXT_QUALIFICATION.with(|fault| fault.set(true));
            assert!(matches!(
                values.try_reserve(1, "candidate", |bytes| store.reserve_scratch(bytes)),
                Err(ScopeAbortCause::CapacityEnvelope {
                    resource: "candidate",
                    cause: CapacityPlanError::CapacityEnvelopeViolated { .. },
                })
            ));
            assert_eq!(&*values, &[7]);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(values.capacity_bytes(), original_bytes);
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                original_live
            );
        });
    }

    #[test]
    fn undercovered_capacity_reservation_is_rejected_before_allocation() {
        with_store_body(|store| {
            let baseline = store.live_bytes(ImportDimension::ScratchBytes);
            let mut values = AccountedVec::<u64>::new();

            let result = values.try_reserve(1, "undercovered-capacity", |bytes| {
                assert!(bytes > 0, "a non-ZST vector must require capacity coverage");
                store.reserve_scratch(bytes - 1)
            });

            assert!(matches!(
                result,
                Err(ScopeAbortCause::DescriptorContract {
                    code: "accounted-capacity-reservation-under-covered"
                })
            ));
            assert!(values.is_empty());
            assert_eq!(values.capacity(), 0);
            assert_eq!(store.live_bytes(ImportDimension::ScratchBytes), baseline);
            drop(values);
        });
    }

    #[test]
    fn failed_reservation_preserves_the_live_owner() {
        with_store_body(|store| {
            let mut values = AccountedVec::new();
            values
                .try_reserve(1, "reserve-failure", |bytes| store.reserve_scratch(bytes))
                .expect("initial capacity");
            values
                .try_push_reserved(5_u64)
                .unwrap_or_else(|_| panic!("initial slot"));
            let original_capacity = values.capacity();
            let original_live = store.live_bytes(ImportDimension::ScratchBytes);

            assert!(matches!(
                values.try_reserve(1, "reserve-failure", |_| {
                    Err(ScopeAbortCause::Allocation {
                        resource: "reserve-failure",
                    })
                }),
                Err(ScopeAbortCause::Allocation {
                    resource: "reserve-failure"
                })
            ));
            assert_eq!(&*values, &[5]);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                original_live
            );
        });
    }

    #[test]
    fn successful_replacement_accounts_overlap_then_retires_the_old_owner() {
        with_store_body(|store| {
            let baseline = store.live_bytes(ImportDimension::ScratchBytes);
            let mut values = AccountedVec::new();
            values
                .try_reserve(1, "replacement", |bytes| store.reserve_scratch(bytes))
                .expect("initial capacity");
            values
                .try_push_reserved(1_u64)
                .unwrap_or_else(|_| panic!("initial slot"));
            let old_bytes = values.capacity_bytes();

            let candidate = values
                .prepare_replacement(1, "replacement", |bytes| store.reserve_scratch(bytes))
                .expect("candidate preparation")
                .expect("growth requires a candidate");
            let replacement_bytes = candidate.replacement.capacity_bytes();
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                baseline + old_bytes + replacement_bytes
            );

            candidate.commit();
            assert_eq!(&*values, &[1]);
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                baseline + replacement_bytes
            );
            assert_eq!(values.capacity_bytes(), replacement_bytes);
            drop(values);
            assert_eq!(store.live_bytes(ImportDimension::ScratchBytes), baseline);
        });
    }

    #[test]
    fn abandoned_replacement_preserves_the_live_owner() {
        with_store_body(|store| {
            let mut values = AccountedVec::new();
            values
                .try_reserve(1, "abandoned-replacement", |bytes| {
                    store.reserve_scratch(bytes)
                })
                .expect("initial capacity");
            values
                .try_push_reserved(11_u64)
                .unwrap_or_else(|_| panic!("initial slot"));
            let original_capacity = values.capacity();
            let original_bytes = values.capacity_bytes();
            let original_live = store.live_bytes(ImportDimension::ScratchBytes);

            let candidate = values
                .prepare_replacement(1, "abandoned-replacement", |bytes| {
                    store.reserve_scratch(bytes)
                })
                .expect("candidate preparation")
                .expect("growth requires a candidate");
            assert!(store.live_bytes(ImportDimension::ScratchBytes) > original_live);
            drop(candidate);

            assert_eq!(&*values, &[11]);
            assert_eq!(values.capacity(), original_capacity);
            assert_eq!(values.capacity_bytes(), original_bytes);
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                original_live
            );
        });
    }

    #[test]
    fn retained_values_keep_capacity_until_the_actual_storage_is_destroyed() {
        struct TerminalValue<'a> {
            alive: &'a std::cell::Cell<bool>,
        }

        impl Drop for TerminalValue<'_> {
            fn drop(&mut self) {
                self.alive.set(false);
            }
        }

        with_store_body(|store| {
            let baseline = store.live_bytes(ImportDimension::ScratchBytes);
            let alive = std::cell::Cell::new(true);
            let mut values = AccountedVec::new();
            values
                .try_reserve(1, "terminal-owner", |bytes| store.reserve_scratch(bytes))
                .expect("terminal capacity");
            values
                .try_push_reserved(TerminalValue { alive: &alive })
                .unwrap_or_else(|_| panic!("reserved terminal slot"));

            let original_live = store.live_bytes(ImportDimension::ScratchBytes);
            assert_eq!(original_live, baseline + values.capacity_bytes());
            let moved = values;
            assert_eq!(moved.len(), 1);
            assert!(alive.get());
            assert_eq!(
                store.live_bytes(ImportDimension::ScratchBytes),
                original_live
            );

            drop(moved);
            assert_eq!(store.live_bytes(ImportDimension::ScratchBytes), baseline);
            assert!(!alive.get());
        });
    }
}
