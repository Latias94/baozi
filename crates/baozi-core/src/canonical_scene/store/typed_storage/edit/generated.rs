//! Actual generated backing and its original scratch admission, until field retention.

use baozi_operation::__retained_store_integration::authority::RetainedStorage;

use super::VectorValues;

/// Temporary generated vectors. The backing always drops before its original reservation.
pub struct SceneGeneratedVectorBuffer<const N: usize> {
    pub(super) storage: GeneratedVectorStorage<N>,
}

pub(super) enum GeneratedVectorStorage<const N: usize> {
    F32(RetainedStorage<Vec<[f32; N]>>),
    F64(RetainedStorage<Vec<[f64; N]>>),
}

impl<const N: usize> SceneGeneratedVectorBuffer<N> {
    pub fn from_f32(storage: RetainedStorage<Vec<[f32; N]>>) -> Self {
        Self {
            storage: GeneratedVectorStorage::F32(storage),
        }
    }

    pub fn from_f64(storage: RetainedStorage<Vec<[f64; N]>>) -> Self {
        Self {
            storage: GeneratedVectorStorage::F64(storage),
        }
    }

    pub fn values(&self) -> VectorValues<'_, N> {
        match &self.storage {
            GeneratedVectorStorage::F32(storage) => VectorValues::F32(storage.as_ref()),
            GeneratedVectorStorage::F64(storage) => VectorValues::F64(storage.as_ref()),
        }
    }

    pub fn len(&self) -> usize {
        self.values().len()
    }

    pub fn is_empty(&self) -> bool {
        self.values().is_empty()
    }

    pub fn is_f64(&self) -> bool {
        self.values().is_f64()
    }
}
