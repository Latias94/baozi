use std::{collections::HashMap, hash::Hash};

use baozi_import::util::alloc::{try_reserve_exact, try_reserve_map};
use baozi_import::{ByteReservation, ImportContext, ImportError};

use super::hash_table_bytes;

pub(crate) fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(256) {
        ctx.check_cancelled()?;
    }
    Ok(())
}

pub(crate) fn lookup<K: Eq + Hash, V>(
    count: usize,
    ctx: &ImportContext<'_>,
) -> Result<(HashMap<K, V>, ByteReservation), ImportError> {
    const RESOURCE: &str = "OpenUSD property path lookup";
    let reservation = ctx.reserve_bytes(RESOURCE, hash_table_bytes::<(K, V)>(count)?)?;
    let mut map = HashMap::new();
    try_reserve_map(&mut map, count, RESOURCE)?;
    Ok((map, reservation))
}

pub(crate) fn scratch<T>(
    count: usize,
    resource: &'static str,
    ctx: &ImportContext<'_>,
) -> Result<(Vec<T>, ByteReservation), ImportError> {
    let bytes = count
        .checked_mul(size_of::<T>())
        .ok_or_else(|| ImportError::invalid_data("OpenUSD property path scratch size overflow"))?;
    let reservation = ctx.reserve_bytes(resource, bytes as u64)?;
    let mut rows = Vec::new();
    try_reserve_exact(&mut rows, count, resource)?;
    Ok((rows, reservation))
}
