use super::*;
use std::num::NonZeroUsize;
use std::ops::{Deref, DerefMut};
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_LEDGER_IDENTITY: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LedgerIdentity(NonZeroU64);

impl LedgerIdentity {
    pub(super) fn try_new() -> Option<Self> {
        Self::try_next(&NEXT_LEDGER_IDENTITY)
    }

    pub(super) fn try_next(sequence: &AtomicU64) -> Option<Self> {
        sequence
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .ok()
            .and_then(NonZeroU64::new)
            .map(Self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub(super) struct StorageSlot(NonZeroUsize);

impl StorageSlot {
    pub(super) fn from_index(index: usize) -> Self {
        Self(NonZeroUsize::new(index + 1).expect("a Vec index fits a one-based slot"))
    }

    pub(super) const fn index(self) -> usize {
        self.0.get() - 1
    }
}

pub(super) type SharedStorage = Arc<Mutex<Option<LedgerState>>>;
pub(super) type WeakStorage = std::sync::Weak<Mutex<Option<LedgerState>>>;

#[derive(Debug)]
pub(super) enum DynamicStorage {
    Inline(Option<LedgerState>),
    Shared(SharedStorage),
}

pub(super) enum StorageRead<'storage> {
    Inline(&'storage LedgerState),
    Shared(StorageGuard<'storage>),
}

pub(super) enum StorageWrite<'storage> {
    Inline(&'storage mut LedgerState),
    Shared(StorageGuard<'storage>),
}

pub(super) struct StorageOwner<'storage>(pub(super) &'storage mut DynamicStorage);

pub(super) struct SelectedStorageRead<'storage>(StorageRead<'storage>);
pub(super) struct SelectedStorageWrite<'storage>(StorageWrite<'storage>);

impl StorageOwner<'_> {
    pub(super) fn reborrow(&mut self) -> StorageOwner<'_> {
        StorageOwner(self.0)
    }
    pub(super) fn read(&self) -> SelectedStorageRead<'_> {
        SelectedStorageRead(self.0.read())
    }
    pub(super) fn write(&mut self) -> SelectedStorageWrite<'_> {
        SelectedStorageWrite(self.0.write())
    }
    pub(super) fn shared(&self) -> Option<&SharedStorage> {
        self.0.shared()
    }
    pub(super) fn ensure_shared(&mut self) -> Result<&SharedStorage, LedgerEvidenceError> {
        self.0.ensure_shared()
    }
}

impl SelectedStorageRead<'_> {
    pub(super) fn view(&self) -> StorageView<'_> {
        self.0.view()
    }
}

impl SelectedStorageWrite<'_> {
    pub(super) fn view(&self) -> StorageView<'_> {
        self.0.view()
    }
    pub(super) fn view_mut(&mut self) -> StorageViewMut<'_> {
        self.0.view_mut()
    }
}

impl Deref for SelectedStorageRead<'_> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.view().header
    }
}

impl Deref for SelectedStorageWrite<'_> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.view().header
    }
}

impl DerefMut for SelectedStorageWrite<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.view_mut().header
    }
}

pub(super) struct StorageGuard<'storage>(MutexGuard<'storage, Option<LedgerState>>);

struct PromotionAdmission<'storage> {
    source: &'storage mut Option<LedgerState>,
    bytes: u64,
}

impl Drop for PromotionAdmission<'_> {
    fn drop(&mut self) {
        if self.bytes != 0
            && let Some(state) = self.source.as_mut()
        {
            release_evidence(state, self.bytes);
        }
    }
}

impl Deref for StorageGuard<'_> {
    type Target = LedgerState;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("issued shared storage remains installed")
    }
}

impl DerefMut for StorageGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0
            .as_mut()
            .expect("issued shared storage remains installed")
    }
}

impl Deref for StorageRead<'_> {
    type Target = LedgerState;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl Deref for StorageWrite<'_> {
    type Target = LedgerState;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl DerefMut for StorageWrite<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl DynamicStorage {
    pub(super) fn read(&self) -> StorageRead<'_> {
        match self {
            Self::Inline(state) => StorageRead::Inline(
                state
                    .as_ref()
                    .expect("live inline storage remains installed"),
            ),
            Self::Shared(state) => StorageRead::Shared(lock_storage(state)),
        }
    }

    pub(super) fn write(&mut self) -> StorageWrite<'_> {
        match self {
            Self::Inline(state) => StorageWrite::Inline(
                state
                    .as_mut()
                    .expect("live inline storage remains installed"),
            ),
            Self::Shared(state) => StorageWrite::Shared(lock_storage(state)),
        }
    }

    pub(super) fn shared(&self) -> Option<&SharedStorage> {
        match self {
            Self::Inline(_) => None,
            Self::Shared(state) => Some(state),
        }
    }

    pub(super) fn ensure_shared(&mut self) -> Result<&SharedStorage, LedgerEvidenceError> {
        if let Self::Inline(source) = self {
            let state = source
                .as_ref()
                .ok_or(LedgerEvidenceError::StateShapeMismatch)?;
            let bytes = u64::try_from(size_of::<Mutex<Option<LedgerState>>>()).map_err(|_| {
                LedgerEvidenceError::Capacity {
                    purpose: LedgerEvidencePurpose::SharedStorage,
                    cause: CapacityPlanError::CapacityOverflow,
                }
            })?;
            let admitted = state
                .current_administrative_bytes
                .checked_add(bytes)
                .ok_or(LedgerEvidenceError::Capacity {
                    purpose: LedgerEvidencePurpose::SharedStorage,
                    cause: CapacityPlanError::CapacityOverflow,
                })?;
            if admitted > state.evidence_byte_limit {
                return Err(LedgerEvidenceError::LimitExceeded {
                    purpose: LedgerEvidencePurpose::SharedStorage,
                    value: admitted,
                    limit: state.evidence_byte_limit,
                });
            }
            let state = source
                .as_mut()
                .expect("promotion qualified the original source");
            state.current_administrative_bytes = admitted;
            let mut admission = PromotionAdmission { source, bytes };
            let mut candidate = Arc::new(Mutex::new(None));
            let vacant = Arc::get_mut(&mut candidate)
                .expect("an unissued shared candidate has one owner")
                .get_mut()
                .expect("an unissued shared candidate is unpoisoned");
            let state = admission
                .source
                .take()
                .expect("promotion qualified the owned source");
            admission.bytes = 0;
            *vacant = Some(state);
            drop(admission);
            *self = Self::Shared(candidate);
        }
        match self {
            Self::Shared(state) => Ok(state),
            Self::Inline(_) => unreachable!("promotion selects the installed shared owner"),
        }
    }
}

pub(super) struct StorageView<'storage> {
    pub(super) rows: &'storage [StorageEntry],
    pub(super) header: &'storage LedgerHeader,
}

pub(super) struct StorageViewMut<'storage> {
    pub(super) rows: &'storage mut [StorageEntry],
    pub(super) header: &'storage mut LedgerHeader,
}

impl StorageView<'_> {
    pub(super) fn dimension_state<D>(
        &self,
        slot: Option<StorageSlot>,
    ) -> Result<Option<StorageDimensionState>, LedgerCause<D>> {
        slot.map(|slot| {
            self.rows
                .get(slot.index())
                .map(|row| row.state)
                .ok_or(LedgerCause::StateShapeMismatch)
        })
        .transpose()
    }
}

impl Deref for StorageView<'_> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.header
    }
}

impl Deref for StorageViewMut<'_> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.header
    }
}

impl DerefMut for StorageViewMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.header
    }
}

impl LedgerState {
    pub(super) fn view(&self) -> StorageView<'_> {
        StorageView {
            rows: &self.rows,
            header: &self.header,
        }
    }

    pub(super) fn view_mut(&mut self) -> StorageViewMut<'_> {
        StorageViewMut {
            rows: &mut self.rows,
            header: &mut self.header,
        }
    }
}

impl Deref for LedgerState {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        &self.header
    }
}

impl DerefMut for LedgerState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.header
    }
}

pub(super) fn lock_storage(state: &Mutex<Option<LedgerState>>) -> StorageGuard<'_> {
    StorageGuard(
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}
