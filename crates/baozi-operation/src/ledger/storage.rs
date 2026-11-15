use super::*;
use std::ops::{Deref, DerefMut};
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

pub(super) type SharedStorage<D> = Arc<Mutex<Option<LedgerState<D>>>>;
pub(super) type WeakStorage<D> = std::sync::Weak<Mutex<Option<LedgerState<D>>>>;

#[derive(Debug)]
pub(super) enum DynamicStorage<D> {
    Inline(Option<LedgerState<D>>),
    Shared(SharedStorage<D>),
}

pub(super) enum StorageRead<'storage, D> {
    Inline(&'storage LedgerState<D>),
    Shared(StorageGuard<'storage, D>),
}

pub(super) enum StorageWrite<'storage, D> {
    Inline(&'storage mut LedgerState<D>),
    Shared(StorageGuard<'storage, D>),
}

pub(super) struct StorageOwner<'storage, D>(pub(super) &'storage mut DynamicStorage<D>);
pub(super) struct StorageRef<'storage, D>(pub(super) &'storage DynamicStorage<D>);

impl<D> StorageRef<'_, D> {
    pub(super) fn read(&self) -> SelectedStorageRead<'_, D> {
        SelectedStorageRead(self.0.read())
    }
}

pub(super) struct SelectedStorageRead<'storage, D>(StorageRead<'storage, D>);
pub(super) struct SelectedStorageWrite<'storage, D>(StorageWrite<'storage, D>);

impl<D> StorageOwner<'_, D> {
    pub(super) fn reborrow(&mut self) -> StorageOwner<'_, D> {
        StorageOwner(self.0)
    }
    pub(super) fn read(&self) -> SelectedStorageRead<'_, D> {
        SelectedStorageRead(self.0.read())
    }
    pub(super) fn write(&mut self) -> SelectedStorageWrite<'_, D> {
        SelectedStorageWrite(self.0.write())
    }
    pub(super) fn shared(&self) -> Option<&SharedStorage<D>> {
        self.0.shared()
    }
    pub(super) fn ensure_shared(&mut self) -> Result<&SharedStorage<D>, LedgerEvidenceError> {
        self.0.ensure_shared()
    }
}

impl<D> SelectedStorageRead<'_, D> {
    pub(super) fn snapshot_staging_len(&self) -> Option<usize> {
        self.0.dimension_snapshot_staging.as_ref().map(Vec::len)
    }

    pub(super) fn view(&self) -> StorageView<'_, D> {
        self.0.view()
    }
}

impl<D> SelectedStorageWrite<'_, D> {
    pub(super) fn view(&self) -> StorageView<'_, D> {
        self.0.view()
    }
    pub(super) fn view_mut(&mut self) -> StorageViewMut<'_, D> {
        self.0.view_mut()
    }
}

impl<D> Deref for SelectedStorageRead<'_, D> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.view().header
    }
}

impl<D> Deref for SelectedStorageWrite<'_, D> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.view().header
    }
}

impl<D> DerefMut for SelectedStorageWrite<'_, D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.view_mut().header
    }
}

pub(super) struct StorageGuard<'storage, D>(MutexGuard<'storage, Option<LedgerState<D>>>);

struct PromotionAdmission<'storage, D> {
    source: &'storage mut Option<LedgerState<D>>,
    bytes: u64,
}

impl<D> Drop for PromotionAdmission<'_, D> {
    fn drop(&mut self) {
        if self.bytes != 0
            && let Some(state) = self.source.as_mut()
        {
            release_evidence(state, self.bytes);
        }
    }
}

impl<D> Deref for StorageGuard<'_, D> {
    type Target = LedgerState<D>;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("issued shared storage remains installed")
    }
}

impl<D> DerefMut for StorageGuard<'_, D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0
            .as_mut()
            .expect("issued shared storage remains installed")
    }
}

impl<D> Deref for StorageRead<'_, D> {
    type Target = LedgerState<D>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl<D> Deref for StorageWrite<'_, D> {
    type Target = LedgerState<D>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl<D> DerefMut for StorageWrite<'_, D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Inline(state) => state,
            Self::Shared(state) => state,
        }
    }
}

impl<D> DynamicStorage<D> {
    pub(super) fn read(&self) -> StorageRead<'_, D> {
        match self {
            Self::Inline(state) => StorageRead::Inline(
                state
                    .as_ref()
                    .expect("live inline storage remains installed"),
            ),
            Self::Shared(state) => StorageRead::Shared(lock(state)),
        }
    }

    pub(super) fn write(&mut self) -> StorageWrite<'_, D> {
        match self {
            Self::Inline(state) => StorageWrite::Inline(
                state
                    .as_mut()
                    .expect("live inline storage remains installed"),
            ),
            Self::Shared(state) => StorageWrite::Shared(lock(state)),
        }
    }

    pub(super) fn shared(&self) -> Option<&SharedStorage<D>> {
        match self {
            Self::Inline(_) => None,
            Self::Shared(state) => Some(state),
        }
    }

    pub(super) fn ensure_shared(&mut self) -> Result<&SharedStorage<D>, LedgerEvidenceError> {
        if let Self::Inline(source) = self {
            let state = source
                .as_ref()
                .ok_or(LedgerEvidenceError::SnapshotShapeMismatch)?;
            if state
                .dimension_snapshot_staging
                .as_ref()
                .is_some_and(|staging| state.dimensions.len() != staging.len())
            {
                return Err(LedgerEvidenceError::SnapshotShapeMismatch);
            }
            let bytes =
                u64::try_from(size_of::<Mutex<Option<LedgerState<D>>>>()).map_err(|_| {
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

pub(super) struct StorageView<'storage, D> {
    pub(super) dimensions: &'storage [DimensionEntry<D>],
    pub(super) header: &'storage LedgerHeader,
}

pub(super) struct StorageViewMut<'storage, D> {
    pub(super) dimensions: &'storage mut [DimensionEntry<D>],
    pub(super) header: &'storage mut LedgerHeader,
}

impl<D> Deref for StorageView<'_, D> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.header
    }
}

impl<D> Deref for StorageViewMut<'_, D> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        self.header
    }
}

impl<D> DerefMut for StorageViewMut<'_, D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.header
    }
}

impl<D> LedgerState<D> {
    pub(super) fn view(&self) -> StorageView<'_, D> {
        StorageView {
            dimensions: &self.dimensions,
            header: &self.header,
        }
    }

    pub(super) fn view_mut(&mut self) -> StorageViewMut<'_, D> {
        StorageViewMut {
            dimensions: &mut self.dimensions,
            header: &mut self.header,
        }
    }
}

impl<D> Deref for LedgerState<D> {
    type Target = LedgerHeader;

    fn deref(&self) -> &Self::Target {
        &self.header
    }
}

impl<D> DerefMut for LedgerState<D> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.header
    }
}

pub(super) fn lock_storage<D>(state: &Mutex<Option<LedgerState<D>>>) -> StorageGuard<'_, D> {
    StorageGuard(
        state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}
