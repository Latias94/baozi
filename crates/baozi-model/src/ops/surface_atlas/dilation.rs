use super::{RasterMaps, buffer};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;

// Read only original coverage. The closest foreground seed owns each empty texel,
// with stable row-major tie breaks along the islands’ Voronoi boundaries.
pub(super) fn dilate(
    maps: &mut RasterMaps,
    owners: &[u32],
    side: usize,
    dilation_px: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if dilation_px == 0 {
        return Ok(());
    }
    let radius_squared = dilation_px * dilation_px;
    ledger.charge_bake_work(product(owners.len(), 3)?)?;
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
        let rows = y.saturating_sub(dilation_px)..=(y + dilation_px).min(side - 1);
        ledger.charge_bake_work(rows.end() - rows.start() + 1)?;
        let mut best = (radius_squared + 1, u32::MAX);
        for row in rows {
            let seed = row_seeds[row * side + x];
            if seed != u32::MAX {
                let dx = x.abs_diff(seed as usize % side);
                let dy = y.abs_diff(row);
                best = best.min((dx * dx + dy * dy, seed));
            }
        }
        if best.0 <= radius_squared {
            maps.copy(pixel, best.1 as usize);
        }
    }
    drop(row_seeds);
    ledger.release_memory(product(owners.len(), size_of::<u32>())?);
    Ok(())
}
