//! Byte reservations and decode quotas shared by importers and resource readers.

use std::cell::Cell;
use std::mem::size_of;
use std::sync::{Arc, Mutex, PoisonError};

use baozi_core::MetadataValue;

use crate::util::alloc::try_reserve_exact;
use crate::{ImportError, ImportLimits, IoError};

/// A thread-safe ledger for total bytes and custom properties across an import.
#[derive(Debug, Clone)]
pub struct SharedByteBudget(Arc<ByteBudget>);

#[derive(Debug)]
struct ByteBudget {
    usage: Mutex<BudgetUsage>,
    maximum: u64,
}

#[derive(Debug, Default)]
struct BudgetUsage {
    bytes: u64,
    custom_properties: usize,
    custom_property_bytes: u64,
}

impl SharedByteBudget {
    /// Creates an empty budget with the given byte limit.
    pub fn new(maximum: u64) -> Self {
        Self(Arc::new(ByteBudget {
            usage: Mutex::default(),
            maximum,
        }))
    }

    /// Returns the bytes currently reserved or committed across all clones.
    pub fn used(&self) -> u64 {
        self.0
            .usage
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bytes
    }

    /// Charges bytes to the budget and returns a guard that can commit or roll back the charge.
    pub fn reserve(
        &self,
        resource: &'static str,
        length: u64,
    ) -> Result<ByteReservation, ImportError> {
        self.reserve_io(resource, length).map_err(import_limit)
    }

    /// Reserves bytes for an asset backend. Exceeding the shared budget returns
    /// [`IoError::LimitExceeded`]. Dropping the reservation before committing releases its bytes.
    pub fn reserve_io(
        &self,
        resource: &'static str,
        length: u64,
    ) -> Result<ByteReservation, IoError> {
        self.charge_io(resource, length)?;
        Ok(ByteReservation {
            budget: self.clone(),
            length,
        })
    }

    fn charge_io(&self, resource: &'static str, length: u64) -> Result<(), IoError> {
        let mut usage = self.0.usage.lock().unwrap_or_else(PoisonError::into_inner);
        usage.bytes = self.checked_total(resource, usage.bytes, length)?;
        Ok(())
    }

    pub(crate) fn check_io(&self, resource: &'static str, length: u64) -> Result<(), IoError> {
        self.checked_total(resource, self.used(), length)
            .map(|_| ())
    }

    fn checked_total(
        &self,
        resource: &'static str,
        used: u64,
        length: u64,
    ) -> Result<u64, IoError> {
        let maximum = self.0.maximum;
        let total = used
            .checked_add(length)
            .ok_or_else(|| IoError::LimitExceeded {
                resource,
                actual: length,
                maximum: maximum - used,
            })?;
        IoError::check_limit(resource, total, maximum)?;
        Ok(total)
    }

    pub(crate) fn release(&self, length: u64) {
        if length != 0 {
            self.0
                .usage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .bytes -= length;
        }
    }

    fn charge_custom_property(&self, limits: ImportLimits, length: u64) -> Result<(), ImportError> {
        let mut usage = self.0.usage.lock().unwrap_or_else(PoisonError::into_inner);
        let count = usage
            .custom_properties
            .checked_add(1)
            .ok_or_else(|| ImportError::invalid_data("custom property count overflow"))?;
        ImportLimits::check_count("custom properties", count, limits.max_custom_properties)?;
        let bytes = usage
            .custom_property_bytes
            .checked_add(length)
            .ok_or_else(|| ImportError::invalid_data("custom property byte count overflow"))?;
        let resource = "custom property bytes";
        ImportLimits::check_bytes(resource, bytes, limits.max_custom_property_bytes)?;
        usage.bytes = self
            .checked_total(resource, usage.bytes, length)
            .map_err(import_limit)?;
        usage.custom_properties = count;
        usage.custom_property_bytes = bytes;
        Ok(())
    }
}

fn import_limit(error: IoError) -> ImportError {
    ImportError::from_io(error, |source| {
        crate::ImportErrorKind::Processing(Box::new(source))
    })
}

/// An owned reservation that releases its bytes on drop unless committed.
#[derive(Debug)]
#[must_use = "an uncommitted byte reservation is rolled back on drop"]
pub struct ByteReservation {
    budget: SharedByteBudget,
    length: u64,
}

impl ByteReservation {
    /// Charges more bytes to this reservation on the same shared budget.
    ///
    /// On failure the existing charge is unchanged. Dropping the guard releases
    /// its uncommitted bytes.
    pub fn reserve_more(&mut self, resource: &'static str, length: u64) -> Result<(), ImportError> {
        self.budget
            .charge_io(resource, length)
            .map_err(import_limit)?;
        self.length += length;
        Ok(())
    }

    /// Keeps part of this reservation charged for the lifetime of the shared budget.
    /// The shared budget already counts these bytes, so this only reduces the rollback amount.
    ///
    /// Returns `false` without changing the reservation if `length` exceeds the
    /// number of bytes still eligible for rollback.
    #[must_use]
    pub fn commit_bytes(&mut self, length: u64) -> bool {
        let Some(remaining) = self.length.checked_sub(length) else {
            return false;
        };
        self.length = remaining;
        true
    }

    /// Keeps the reserved bytes charged for the lifetime of the shared budget.
    pub fn commit(mut self) {
        self.length = 0;
    }
}

impl Drop for ByteReservation {
    fn drop(&mut self) {
        self.budget.release(self.length);
    }
}

/// Per-decoder geometry and image quotas backed by a shared byte and custom property budget.
#[derive(Debug)]
pub struct DecodeBudget {
    limits: ImportLimits,
    bytes: SharedByteBudget,
    resource: &'static str,
    vertices: Cell<usize>,
    indices: Cell<usize>,
    image_bytes: Cell<u64>,
}

impl DecodeBudget {
    /// Starts with empty geometry and image quotas on the supplied ledger.
    pub fn new(limits: ImportLimits, bytes: SharedByteBudget) -> Self {
        Self {
            limits,
            bytes,
            resource: "decoded bytes",
            vertices: Cell::new(0),
            indices: Cell::new(0),
            image_bytes: Cell::new(0),
        }
    }

    /// Sets the resource label used when decoded bytes exceed the shared limit.
    pub fn with_resource(mut self, resource: &'static str) -> Self {
        self.resource = resource;
        self
    }

    /// Adds vertex and index counts after both cumulative limits pass.
    pub fn count_geometry(&self, vertices: usize, indices: usize) -> Result<(), ImportError> {
        let vertices = self
            .vertices
            .get()
            .checked_add(vertices)
            .ok_or_else(|| ImportError::invalid_data("vertex count overflow"))?;
        let indices = self
            .indices
            .get()
            .checked_add(indices)
            .ok_or_else(|| ImportError::invalid_data("index count overflow"))?;
        ImportLimits::check_count("vertices", vertices, self.limits.max_vertices)?;
        ImportLimits::check_count("indices", indices, self.limits.max_indices)?;
        self.vertices.set(vertices);
        self.indices.set(indices);
        Ok(())
    }

    /// Counts unique image bytes already charged by a resource reader or decoder.
    pub fn count_image_bytes(&self, length: u64) -> Result<(), ImportError> {
        self.image_bytes.set(self.checked_image_bytes(length)?);
        Ok(())
    }

    /// Checks additional image bytes against the image quota without charging them.
    pub fn check_image_bytes(&self, length: u64) -> Result<(), ImportError> {
        self.checked_image_bytes(length).map(|_| ())
    }

    /// Charges a new image allocation against both the image quota and the shared budget.
    pub fn charge_image_bytes(&self, length: u64) -> Result<(), ImportError> {
        let image_total = self.checked_image_bytes(length)?;
        let charge = self.bytes.reserve(self.resource, length)?;
        self.image_bytes.set(image_total);
        charge.commit();
        Ok(())
    }

    fn checked_image_bytes(&self, length: u64) -> Result<u64, ImportError> {
        let total = self
            .image_bytes
            .get()
            .checked_add(length)
            .ok_or_else(|| ImportError::invalid_data("image byte count overflow"))?;
        self.limits.check_image_bytes(total)?;
        Ok(total)
    }

    /// Charges one captured property before allocating its owned key or value.
    ///
    /// The supplied sizes include the key bytes and any owned value payload.
    /// The charge also accounts for one metadata map entry and shares the total import budget.
    pub fn charge_custom_property(
        &self,
        key_bytes: usize,
        payload_bytes: usize,
    ) -> Result<(), ImportError> {
        let length = array_bytes(&[
            (1, size_of::<(String, MetadataValue)>()),
            (key_bytes, 1),
            (payload_bytes, 1),
        ])?;
        self.bytes.charge_custom_property(self.limits, length)
    }

    /// Charges arrays specified by `(element count, element size in bytes)` pairs.
    pub fn charge_arrays(&self, arrays: &[(usize, usize)]) -> Result<(), ImportError> {
        self.bytes
            .reserve(self.resource, array_bytes(arrays)?)?
            .commit();
        Ok(())
    }

    /// Checks whether an array would fit without reserving any bytes.
    pub fn check_array<T>(&self, count: usize) -> Result<(), ImportError> {
        let length = array_bytes(&[(count, size_of::<T>())])?;
        self.bytes
            .checked_total(self.resource, self.bytes.used(), length)
            .map(|_| ())
            .map_err(import_limit)
    }

    /// Allocates an empty vector with room for `count` elements and charges its bytes.
    /// A failed allocation releases the reservation.
    pub fn array<T>(&self, count: usize, resource: &'static str) -> Result<Vec<T>, ImportError> {
        let length = array_bytes(&[(count, size_of::<T>())])?;
        let charge = self.bytes.reserve(self.resource, length)?;
        let mut array = Vec::new();
        try_reserve_exact(&mut array, count, resource)?;
        charge.commit();
        Ok(array)
    }
}

fn array_bytes(arrays: &[(usize, usize)]) -> Result<u64, ImportError> {
    arrays
        .iter()
        .try_fold(0u64, |total, &(count, size)| {
            (count as u64)
                .checked_mul(size as u64)
                .and_then(|bytes| total.checked_add(bytes))
        })
        .ok_or_else(|| ImportError::invalid_data("decoded byte count overflow"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_partial_commit_keeps_only_the_committed_bytes_after_drop() {
        let budget = SharedByteBudget::new(15);
        let peer = budget.reserve("peer decoder", 5).unwrap();
        let mut batch = budget.reserve("batch", 10).unwrap();

        assert!(batch.commit_bytes(4));
        assert!(!batch.commit_bytes(7));
        assert_eq!(budget.used(), 15);

        drop(batch);
        assert_eq!(budget.used(), 9);
        drop(peer);
        assert_eq!(budget.used(), 4);
    }

    #[test]
    fn growing_a_reservation_charges_the_live_ledger_and_rolls_back_its_own_bytes() {
        let budget = SharedByteBudget::new(20);
        let peer = budget.reserve("peer decoder", 5).unwrap();
        let mut batch = budget.reserve("batch", 4).unwrap();
        batch.reserve_more("array", 9).unwrap();
        assert_eq!(budget.used(), 18);
        let error = batch.reserve_more("array", 3).unwrap_err();
        assert!(matches!(
            error.kind(),
            crate::ImportErrorKind::LimitExceeded {
                resource: "array",
                actual: 21,
                maximum: 20,
                ..
            }
        ));
        assert_eq!(budget.used(), 18);
        drop(batch);
        assert_eq!(budget.used(), 5);
        peer.commit();
        assert_eq!(budget.used(), 5);
    }
}
