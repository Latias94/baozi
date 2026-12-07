use super::{RasterMaps, buffer};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;

// The atlas admits two disjoint gutters between islands. Propagate only from
// originally covered pixels, with a fixed Euclidean radius and stable seed IDs.
pub(super) fn dilate(
    maps: &mut RasterMaps,
    owners: &[u32],
    side: usize,
    gutter: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if gutter == 0 {
        return Ok(());
    }
    let radius = gutter * gutter;
    ledger.charge_work(product(owners.len(), 2 + side.min(2 * gutter + 1))?)?;
    let mut row_seeds = buffer(owners.len(), ledger)?;
    for (y, row) in owners.chunks_exact(side).enumerate() {
        control.check()?;
        let offset = y * side;
        let mut seed = u32::MAX;
        for (x, &owner) in row.iter().enumerate() {
            if owner != u32::MAX {
                seed = (offset + x) as u32;
            }
            row_seeds.push(seed);
        }
        seed = u32::MAX;
        for (x, &owner) in row.iter().enumerate().rev() {
            if owner != u32::MAX {
                seed = (offset + x) as u32;
            }
            let left = &mut row_seeds[offset + x];
            if seed != u32::MAX
                && (*left == u32::MAX || seed as usize - offset - x < x - (*left as usize - offset))
            {
                *left = seed;
            }
        }
    }
    for (pixel, &owner) in owners.iter().enumerate() {
        if pixel.is_multiple_of(128) {
            control.check()?;
        }
        if owner != u32::MAX {
            continue;
        }
        let x = pixel % side;
        let y = pixel / side;
        let mut best = (radius + 1, u32::MAX);
        for row in y.saturating_sub(gutter)..=(y + gutter).min(side - 1) {
            let seed = row_seeds[row * side + x];
            if seed != u32::MAX {
                let dx = x.abs_diff(seed as usize % side);
                let dy = y.abs_diff(row);
                best = best.min((dx * dx + dy * dy, seed));
            }
        }
        if best.0 <= radius {
            maps.copy(pixel, best.1 as usize);
        }
    }
    Ok(())
}
