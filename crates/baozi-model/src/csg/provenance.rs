use std::mem::size_of;
use std::sync::Arc;

use manifold_rust::types::MeshRelationD;

use crate::budget::{ModelLedger, overflow, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::TagInterner;

use super::{CsgControl, ProvenanceTable};

pub(super) fn compact_mesh_ids(
    relation: &mut MeshRelationD,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let count = relation.mesh_id_transform.len();
    ledger.charge_buffer(count, size_of::<i32>())?;
    ledger.charge_work(product(
        count
            .checked_add(relation.tri_ref.len())
            .ok_or_else(overflow)?,
        search_cost(count),
    )?)?;
    // Manifold adds the first of N reserved IDs to each right-hand mesh ID.
    // A dense range stays inside that reservation even in a nested robust Boolean.
    let mut previous = Vec::with_capacity(count);
    for (index, (id, entry)) in std::mem::take(&mut relation.mesh_id_transform)
        .into_iter()
        .enumerate()
    {
        control.check()?;
        previous.push(id);
        relation
            .mesh_id_transform
            .insert(i32::try_from(index).map_err(|_| overflow())?, entry);
    }
    for reference in &mut relation.tri_ref {
        control.check()?;
        let index = previous.binary_search(&reference.mesh_id).map_err(|_| {
            ModelError::new(
                ModelErrorKind::UnknownProvenance,
                format!("unregistered backend mesh ID {}", reference.mesh_id),
            )
        })?;
        reference.mesh_id = index as i32;
    }
    ledger.release_memory(count * size_of::<i32>());
    Ok(())
}

pub(super) fn charge_name(ledger: &mut ModelLedger, name: &str) -> Result<(), ModelError> {
    ledger.charge_buffer(2, name.len())?;
    ledger.charge_buffer(4, size_of::<String>())
}

pub(super) fn charge_interner(
    ledger: &mut ModelLedger,
    interner: &TagInterner,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    for name in interner.names() {
        control.check()?;
        charge_name(ledger, name)?;
    }
    Ok(())
}

pub(super) fn stamp(
    provenance: &mut ProvenanceTable,
    name: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    // Prepare the additions first so an interruption leaves the input intact.
    control.check()?;
    let mut updated = Vec::new();
    for (&id, run) in &provenance.runs {
        control.check()?;
        ledger.charge_work(1 + search_cost(run.origin_names.len()))?;
        let Err(insertion) = run.origin_names.binary_search_by(|s| s.as_str().cmp(name)) else {
            continue;
        };
        let count = run.origin_names.len().checked_add(1).ok_or_else(overflow)?;
        ledger.charge_buffer(count, 2 * size_of::<String>())?;
        // Include capacity slack in the staging vector and the new Arc header.
        ledger.charge_buffer(2, size_of::<(u32, Arc<[String]>)>() + size_of::<usize>())?;
        ledger.charge_memory(name.len())?;
        let mut names = Vec::with_capacity(count);
        for (index, old) in run.origin_names.iter().enumerate() {
            control.check()?;
            ledger.charge_work(1)?;
            if index == insertion {
                names.push(name.to_owned());
            }
            ledger.charge_memory(old.len())?;
            names.push(old.clone());
        }
        if insertion == count - 1 {
            names.push(name.to_owned());
        }
        updated.push((id, Arc::<[String]>::from(names)));
    }
    control.check()?;
    for (id, names) in updated {
        provenance
            .runs
            .get_mut(&id)
            .expect("existing run")
            .origin_names = names;
    }
    Ok(())
}

pub(super) fn search_cost(len: usize) -> usize {
    1 + len.checked_ilog2().unwrap_or(0) as usize
}

#[cfg(test)]
#[path = "../../tests/m9_csg_recovery/stamping.rs"]
mod tests;
