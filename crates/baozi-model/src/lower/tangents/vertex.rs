use std::collections::{BTreeMap, btree_map::Entry};

use baozi_core::{AttributeDomain, Material, Positions, Primitive};

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(in crate::lower) fn prepare_generated(
    primitive: &mut Primitive,
    materials: &[Material],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    super::prepare(primitive, materials, None, ledger, control)?;
    let Some(tangents) = &mut primitive.tangents else {
        return Ok(());
    };
    let (Some(indices), Positions::F64(positions)) =
        (&mut primitive.indices, &mut primitive.positions)
    else {
        return Ok(());
    };
    if tangents.domain != AttributeDomain::Corner {
        return Ok(());
    }
    // Generated normals and UVs stay in corner order. An index can be shared
    // only by corners with an identical tangent frame, including handedness.
    ledger.charge_buffer(positions.len(), size_of::<[f32; 4]>())?;
    ledger.charge_work(positions.len())?;
    ledger.charge_work(crate::budget::product(
        indices.len(),
        indices.len().checked_ilog2().unwrap_or(0) as usize + 1,
    )?)?;
    let mut values = vec![[0.0; 4]; positions.len()];
    let mut split = BTreeMap::new();
    for (corner, (index, &tangent)) in indices.iter_mut().zip(&tangents.values).enumerate() {
        super::checkpoint(control, corner)?;
        let old = *index as usize;
        if values[old][3] == 0.0 {
            values[old] = tangent;
        } else if values[old] != tangent {
            *index = match split.entry((*index, tangent.map(f32::to_bits))) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    let new = u32::try_from(positions.len()).map_err(|_| overflow())?;
                    ledger.charge_geometry(1, 0)?;
                    ledger.charge_buffer(1, size_of::<[f64; 3]>() + size_of::<[f32; 4]>() + 64)?;
                    if let Some(rows) = &mut primitive.influences {
                        let range = rows.offsets[old] as usize..rows.offsets[old + 1] as usize;
                        ledger.charge_buffer(range.len(), size_of::<(u32, f32)>())?;
                        ledger.charge_buffer(1, size_of::<u32>())?;
                        rows.joints.extend_from_within(range.clone());
                        rows.weights.extend_from_within(range);
                        rows.offsets
                            .push(u32::try_from(rows.joints.len()).map_err(|_| overflow())?);
                    }
                    positions.push(positions[old]);
                    values.push(tangent);
                    *entry.insert(new)
                }
            };
        }
    }
    tangents.domain = AttributeDomain::Vertex;
    tangents.values = values;
    Ok(())
}
