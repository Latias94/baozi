//! Actual generated backing and its original scratch admission, until field retention.

use baozi_operation::__retained_store_integration::authority::RetainedStoreReservation;
use baozi_operation::OperationOwner;

use super::VectorValues;

/// Temporary generated vectors. The backing always drops before its original reservation.
pub struct SceneGeneratedVectorBuffer<const N: usize, O: OperationOwner, D: Copy> {
    pub(super) storage: GeneratedVectorStorage<N, O, D>,
}

pub(super) enum GeneratedVectorStorage<const N: usize, O: OperationOwner, D: Copy> {
    F32(Vec<[f32; N]>, RetainedStoreReservation<O, D>),
    F64(Vec<[f64; N]>, RetainedStoreReservation<O, D>),
}

impl<const N: usize, O: OperationOwner, D: Copy> SceneGeneratedVectorBuffer<N, O, D> {
    pub fn from_f32(values: Vec<[f32; N]>, reservation: RetainedStoreReservation<O, D>) -> Self {
        Self {
            storage: GeneratedVectorStorage::F32(values, reservation),
        }
    }

    pub fn from_f64(values: Vec<[f64; N]>, reservation: RetainedStoreReservation<O, D>) -> Self {
        Self {
            storage: GeneratedVectorStorage::F64(values, reservation),
        }
    }

    pub fn values(&self) -> VectorValues<'_, N> {
        match &self.storage {
            GeneratedVectorStorage::F32(values, _) => VectorValues::F32(values),
            GeneratedVectorStorage::F64(values, _) => VectorValues::F64(values),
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
