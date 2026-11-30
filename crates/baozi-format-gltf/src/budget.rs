pub(crate) use baozi_import::DecodeBudget;
use baozi_import::ImportError;
use baozi_import::util::alloc::try_reserve_exact;

pub(crate) const DECODED_BYTES: &str = "glTF decoded bytes";

/// Allocates one part of a group already charged to the decode budget.
pub(crate) fn decoded_array<T>(
    count: usize,
    resource: &'static str,
) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    try_reserve_exact(&mut values, count, resource)?;
    Ok(values)
}
