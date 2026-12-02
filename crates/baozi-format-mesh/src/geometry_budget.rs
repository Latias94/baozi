use baozi_import::ImportError;

pub(crate) fn array_bytes<T>(count: usize) -> Result<u64, ImportError> {
    (count as u64)
        .checked_mul(size_of::<T>() as u64)
        .ok_or_else(|| ImportError::invalid_data("geometry byte count overflow"))
}
