use std::mem::size_of;

use baozi_import::{ImportError, ImportErrorKind, ImportLimits};

pub(crate) struct DecodeBudget {
    limits: ImportLimits,
    vertices: usize,
    indices: usize,
    used_bytes: u64,
}

impl DecodeBudget {
    pub(crate) fn new(limits: ImportLimits) -> Self {
        Self {
            limits,
            vertices: 0,
            indices: 0,
            used_bytes: 0,
        }
    }

    pub(crate) fn count_geometry(
        &mut self,
        vertices: usize,
        indices: usize,
    ) -> Result<(), ImportError> {
        self.vertices = self
            .vertices
            .checked_add(vertices)
            .ok_or_else(|| ImportError::invalid_data("vertex count overflow"))?;
        self.indices = self
            .indices
            .checked_add(indices)
            .ok_or_else(|| ImportError::invalid_data("index count overflow"))?;
        ImportLimits::check_count("vertices", self.vertices, self.limits.max_vertices)?;
        ImportLimits::check_count("indices", self.indices, self.limits.max_indices)
    }

    pub(crate) fn charge_arrays(&mut self, arrays: &[(usize, usize)]) -> Result<(), ImportError> {
        self.used_bytes = self.checked_total(arrays)?;
        Ok(())
    }

    pub(crate) fn check_array<T>(&self, count: usize) -> Result<(), ImportError> {
        self.checked_total(&[(count, size_of::<T>())]).map(|_| ())
    }

    fn checked_total(&self, arrays: &[(usize, usize)]) -> Result<u64, ImportError> {
        let actual = arrays
            .iter()
            .try_fold(self.used_bytes, |used, &(count, size)| {
                (count as u64)
                    .checked_mul(size as u64)
                    .and_then(|bytes| used.checked_add(bytes))
            })
            .ok_or_else(|| ImportError::invalid_data("glTF decoded byte count overflow"))?;
        let maximum = self.limits.max_total_bytes;
        if actual > maximum {
            return Err(ImportErrorKind::LimitExceeded {
                resource: "glTF decoded bytes",
                maximum,
                actual,
            }
            .into());
        }
        Ok(actual)
    }

    pub(crate) fn array<T>(
        &mut self,
        count: usize,
        resource: &'static str,
    ) -> Result<Vec<T>, ImportError> {
        self.charge_arrays(&[(count, size_of::<T>())])?;
        decoded_array(count, resource)
    }
}

pub(crate) fn decoded_array<T>(
    count: usize,
    resource: &'static str,
) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| ImportErrorKind::Allocation {
            resource,
            additional: count,
        })?;
    Ok(values)
}
