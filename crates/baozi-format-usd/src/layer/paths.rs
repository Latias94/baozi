use std::{collections::HashMap, hash::Hash, mem::size_of};

use baozi_import::util::alloc::{try_reserve_exact, try_reserve_map};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};

use super::Value;

pub(crate) struct PathEdits<'a, T> {
    pub(crate) added: &'a [T],
    pub(crate) prepended: &'a [T],
    pub(crate) appended: &'a [T],
    pub(crate) ordered: &'a [T],
}

/// Applies a single spec's list edits over an empty weaker list.
pub(crate) fn combine<'a, 'rows, T, K: Eq + Hash>(
    edits: PathEdits<'rows, T>,
    key: impl Fn(&'rows T) -> K,
    mut decode: impl FnMut(&'rows T) -> Result<Value<'a>, ImportError>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Value<'a>, ImportError> {
    // Delete is applied to the empty base, then Add, Prepend, Append, and Reorder.
    let PathEdits {
        added,
        prepended,
        appended,
        ordered,
    } = edits;
    let front = prepended.len() + added.len();
    let count = front + appended.len();
    if count == 0 {
        return Ok(Value::Array(Vec::new()));
    }
    let source = prepended.iter().chain(added).chain(appended);
    let (mut positions, _positions) = lookup(count.max(ordered.len()), ctx)?;
    for (index, row) in source.clone().enumerate() {
        checkpoint(index, ctx)?;
        let key = key(row);
        if index < front {
            positions.entry(key).or_insert(index);
        } else {
            // Appended items move to the end even when already present.
            positions.insert(key, index);
        }
    }
    let (mut paths, _paths) = scratch(positions.len(), "OpenUSD effective property paths", ctx)?;
    for (index, row) in source.enumerate() {
        checkpoint(index, ctx)?;
        if positions.get(&key(row)) == Some(&index) {
            paths.push(row);
        }
    }

    let mut output = budget.array(paths.len(), "OpenUSD property paths")?;
    let mut emit = |paths: &[&'rows T]| {
        for (index, row) in paths.iter().enumerate() {
            checkpoint(index, ctx)?;
            output.push(decode(row)?);
        }
        Ok(())
    };
    if ordered.is_empty() {
        emit(&paths)?;
    } else {
        positions.clear();
        for (index, row) in ordered.iter().enumerate() {
            checkpoint(index, ctx)?;
            positions.entry(key(row)).or_insert(index);
        }
        reorder(&paths, ordered.len(), &key, &positions, emit, ctx)?;
    }
    Ok(Value::Array(output))
}

fn reorder<'rows, T, K: Eq + Hash>(
    paths: &[&'rows T],
    order_len: usize,
    key: impl Fn(&'rows T) -> K,
    positions: &HashMap<K, usize>,
    mut emit: impl FnMut(&[&'rows T]) -> Result<(), ImportError>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let (mut runs, _runs) = scratch(order_len, "OpenUSD property path order runs", ctx)?;
    for index in 0..order_len {
        checkpoint(index, ctx)?;
        runs.push(None);
    }
    // Each ordered path moves with its following unlisted paths. The unlisted prefix stays.
    let mut previous = None;
    let mut start = 0;
    for (index, row) in paths.iter().enumerate() {
        checkpoint(index, ctx)?;
        if let Some(&next) = positions.get(&key(row)) {
            if let Some(row) = previous {
                runs[row] = Some((start, index));
            } else {
                emit(&paths[..index])?;
            }
            previous = Some(next);
            start = index;
        }
    }
    let Some(row) = previous else {
        return emit(paths);
    };
    runs[row] = Some((start, paths.len()));
    for (index, run) in runs.into_iter().enumerate() {
        checkpoint(index, ctx)?;
        if let Some((start, end)) = run {
            emit(&paths[start..end])?;
        }
    }
    Ok(())
}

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
    // Account for vacant buckets, control bytes, and their trailing group.
    let bytes = count
        .max(4)
        .checked_mul(2 * (size_of::<(K, V)>() + 1))
        .and_then(|bytes| bytes.checked_add(32))
        .ok_or_else(|| ImportError::invalid_data("OpenUSD property path lookup size overflow"))?;
    let reservation = ctx.reserve_bytes(RESOURCE, bytes as u64)?;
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
