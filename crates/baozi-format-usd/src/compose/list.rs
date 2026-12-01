use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

use baozi_import::{
    ByteReservation, DecodeBudget, ImportContext, ImportError,
    util::alloc::{try_reserve_map, try_reserve_set},
};

use crate::{
    invalid,
    layer::{ListOp, Name, Value, push},
};

use super::{Composer, Site};

#[derive(Clone, Copy)]
pub(super) struct Item {
    pub(super) site: Site,
    field: usize,
    row: usize,
}

pub(super) fn items<'a, 'data>(value: &'a Value<'data>) -> &'a [Value<'data>] {
    match value {
        Value::Array(items) => items,
        Value::None => &[],
        item => std::slice::from_ref(item),
    }
}

impl Composer<'_, '_, '_, '_> {
    pub(super) fn item(&self, slot: Item) -> &Value<'_> {
        &items(&self.prim(slot.site).fields[slot.field].value)[slot.row]
    }

    pub(super) fn list<K: Hash + Eq>(
        &self,
        sites: &[Site],
        names: &[&str],
        key: impl Fn(Item) -> Result<K, ImportError>,
    ) -> Result<Vec<Item>, ImportError> {
        let mut result = Vec::new();
        for &site in sites.iter().rev() {
            const ORDER: [Option<ListOp>; 6] = [
                None,
                Some(ListOp::Delete),
                Some(ListOp::Add),
                Some(ListOp::Prepend),
                Some(ListOp::Append),
                Some(ListOp::Reorder),
            ];
            let mut edits = [None; ORDER.len()];
            for (index, field) in self.prim(site).fields.iter().enumerate() {
                self.context.check_cancelled()?;
                if !names.contains(&field.name.as_ref()) {
                    continue;
                }
                let slot = match field.operation {
                    None => {
                        edits.fill(None);
                        0
                    }
                    Some(ListOp::Delete) => 1,
                    Some(ListOp::Add) => 2,
                    Some(ListOp::Prepend) => 3,
                    Some(ListOp::Append) => 4,
                    Some(ListOp::Reorder) => 5,
                };
                if slot != 0 {
                    edits[0] = None;
                }
                edits[slot] = Some(index);
            }
            for (field, operation) in edits
                .into_iter()
                .zip(ORDER)
                .filter_map(|(field, operation)| Some((field?, operation)))
            {
                let count = items(&self.prim(site).fields[field].value).len();
                apply(
                    &mut result,
                    (0..count).map(|row| Item { site, field, row }),
                    count,
                    operation,
                    &key,
                    self.budget,
                    self.context,
                )?;
            }
        }
        Ok(result)
    }
}

pub(super) fn compose_paths<'data>(
    mut opinions: Vec<(Option<ListOp>, Vec<Option<Name<'data>>>)>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Value<'data>, ImportError> {
    let mut result: Vec<(usize, usize)> = Vec::new();
    for (op_index, (operation, paths)) in opinions.iter().enumerate().rev() {
        ctx.check_cancelled()?;
        let count = paths.len();
        apply(
            &mut result,
            (0..count).map(|row| (op_index, row)),
            count,
            *operation,
            &|(op, row)| {
                Ok(opinions[op].1[row]
                    .as_deref()
                    .expect("path list item stays populated during composition"))
            },
            budget,
            ctx,
        )?;
    }
    let mut values = budget.array(result.len(), "OpenUSD composed property paths")?;
    for (op, row) in result {
        ctx.check_cancelled()?;
        let path = opinions[op].1[row]
            .take()
            .expect("composed path list items are unique");
        values.push(Value::Path(path));
    }
    Ok(Value::Array(values))
}

pub(super) fn map<K: Eq + Hash, V>(
    capacity: usize,
    ctx: &ImportContext<'_>,
) -> Result<(HashMap<K, V>, ByteReservation), ImportError> {
    let charge = hash_budget::<(K, V)>(capacity, ctx)?;
    let mut map = HashMap::new();
    try_reserve_map(&mut map, capacity, "OpenUSD composition lookup")?;
    Ok((map, charge))
}

fn hash_budget<T>(
    capacity: usize,
    ctx: &ImportContext<'_>,
) -> Result<ByteReservation, ImportError> {
    let bytes = if capacity == 0 {
        0
    } else {
        capacity
            .max(4)
            .checked_mul(2 * (size_of::<T>() + 1))
            .and_then(|n| n.checked_add(32))
            .ok_or_else(|| invalid("composition lookup size overflows"))?
    };
    ctx.reserve_bytes("OpenUSD composition lookup", bytes as u64)
}

fn apply<T: Copy, K: Hash + Eq>(
    result: &mut Vec<T>,
    items: impl Iterator<Item = T>,
    count: usize,
    operation: Option<ListOp>,
    key: &impl Fn(T) -> Result<K, ImportError>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if operation.is_none() {
        result.clear();
    }
    if count == 0 {
        return Ok(());
    }
    if operation == Some(ListOp::Reorder) {
        return reorder(result, items, count, key, budget, ctx);
    }
    let capacity = count
        .checked_add(result.len())
        .ok_or_else(|| invalid("list edit length overflows"))?;
    let _reservation = hash_budget::<K>(capacity, ctx)?;
    let mut seen = HashSet::new();
    try_reserve_set(&mut seen, capacity, "OpenUSD composition list keys")?;
    if operation == Some(ListOp::Add) {
        for &item in result.iter() {
            ctx.check_cancelled()?;
            seen.insert(key(item)?);
        }
    }
    let mut edit = budget.array(count, "OpenUSD list edit items")?;
    for item in items {
        ctx.check_cancelled()?;
        if seen.insert(key(item)?) {
            edit.push(item);
        }
    }
    if matches!(
        operation,
        Some(ListOp::Delete | ListOp::Prepend | ListOp::Append)
    ) {
        let mut write = 0;
        for row in 0..result.len() {
            ctx.check_cancelled()?;
            if !seen.contains(&key(result[row])?) {
                result[write] = result[row];
                write += 1;
            }
        }
        result.truncate(write);
    }
    if operation == Some(ListOp::Delete) {
        return Ok(());
    }
    let old_len = result.len();
    for item in edit {
        ctx.check_cancelled()?;
        push(result, item, budget)?;
    }
    if operation == Some(ListOp::Prepend) {
        result.rotate_left(old_len);
    }
    Ok(())
}

fn reorder<T: Copy, K: Eq + Hash>(
    result: &mut [T],
    items: impl Iterator<Item = T>,
    count: usize,
    key: &impl Fn(T) -> Result<K, ImportError>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let (mut order, _reservation) = map(count, ctx)?;
    for (row, item) in items.enumerate() {
        ctx.check_cancelled()?;
        order.entry(key(item)?).or_insert(row + 1);
    }
    // Each ordered item carries the contiguous run of unmentioned items following it.
    let mut rows = budget.array(result.len(), "OpenUSD reordered list")?;
    let mut group = 0;
    for (row, &item) in result.iter().enumerate() {
        ctx.check_cancelled()?;
        group = order.get(&key(item)?).copied().unwrap_or(group);
        rows.push((group, row, item));
    }
    rows.sort_unstable_by_key(|&(group, row, _)| (group, row));
    for (dst, (_, _, src)) in result.iter_mut().zip(rows) {
        ctx.check_cancelled()?;
        *dst = src;
    }
    Ok(())
}
