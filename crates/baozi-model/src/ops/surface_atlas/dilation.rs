use super::{RasterMaps, buffer};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;

const EMPTY: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Seed {
    pixel: u32,
    contested: bool,
}

impl Seed {
    fn new(pixel: u32) -> Self {
        Self {
            pixel,
            contested: false,
        }
    }

    fn merge(self, other: Self, island: impl Fn(u32) -> usize) -> Self {
        Self {
            pixel: self.pixel.min(other.pixel),
            contested: self.contested
                || other.contested
                || island(self.pixel) != island(other.pixel),
        }
    }
}

// Compute a bounded Euclidean Voronoi diagram from the original coverage.
// A row scan keeps every nearest owner via the contested bit. Comparing these
// row minima gives the exact circular dilation distance without order-dependent
// expansion. An unshaded island still owns its half of the gutter.
pub(super) fn dilate(
    maps: &mut RasterMaps,
    owners: &[u32],
    islands: &[usize],
    side: usize,
    dilation_px: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if dilation_px == 0 {
        return Ok(());
    }
    let radius_squared = product(dilation_px, dilation_px)?;
    let island = |pixel: u32| islands[owners[pixel as usize] as usize];
    ledger.charge_bake_work(product(owners.len(), 3)?)?;
    let mut row_seeds = buffer(owners.len(), ledger)?;
    for (y, row) in owners.chunks_exact(side).enumerate() {
        control.check()?;
        let offset = y * side;
        let mut seed = Seed::new(EMPTY);
        for (x, &owner) in row.iter().enumerate() {
            if owner != EMPTY {
                seed = Seed::new((offset + x) as u32);
            }
            row_seeds.push(seed);
        }
        seed = Seed::new(EMPTY);
        for (x, &owner) in row.iter().enumerate().rev() {
            let pixel = offset + x;
            if owner != EMPTY {
                seed = Seed::new(pixel as u32);
            }
            if seed.pixel == EMPTY {
                continue;
            }
            let left = &mut row_seeds[pixel];
            let right_distance = seed.pixel as usize - pixel;
            *left = match right_distance.cmp(&if left.pixel == EMPTY {
                usize::MAX
            } else {
                pixel - left.pixel as usize
            }) {
                std::cmp::Ordering::Less => seed,
                std::cmp::Ordering::Equal => left.merge(seed, island),
                std::cmp::Ordering::Greater => *left,
            };
        }
    }
    for (pixel, &owner) in owners.iter().enumerate() {
        if pixel.is_multiple_of(128) {
            control.check()?;
        }
        if owner != EMPTY {
            continue;
        }
        let x = pixel % side;
        let y = pixel / side;
        let rows = y.saturating_sub(dilation_px)..=y.saturating_add(dilation_px).min(side - 1);
        ledger.charge_bake_work(rows.end() - rows.start() + 1)?;
        let mut nearest = Seed::new(EMPTY);
        let mut best = radius_squared;
        for row in rows {
            let seed = row_seeds[row * side + x];
            if seed.pixel == EMPTY {
                continue;
            }
            let dx = x.abs_diff(seed.pixel as usize % side);
            let dy = y.abs_diff(row);
            let distance = dx * dx + dy * dy;
            if distance < best || (distance == best && nearest.pixel == EMPTY) {
                best = distance;
                nearest = seed;
            } else if distance == best {
                nearest = nearest.merge(seed, island);
            }
        }
        if nearest.pixel != EMPTY && !nearest.contested {
            maps.copy(pixel, nearest.pixel as usize);
        }
    }
    drop(row_seeds);
    ledger.release_memory(product(owners.len(), size_of::<Seed>())?);
    Ok(())
}
