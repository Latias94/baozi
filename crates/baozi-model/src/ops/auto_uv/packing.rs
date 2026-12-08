use std::cmp::Reverse;
use std::collections::BTreeSet;

use crate::ModelError;

use super::charts::{ChartBounds, Projection};
use super::{Atlas, UvTriangle, Work, invalid};

const SCALE_ATTEMPTS: usize = 24;

pub(super) struct Packer {
    atlas: Atlas,
    items: Vec<Item>,
    sort_scratch: Vec<Item>,
    shelves: Vec<u32>,
    available: BTreeSet<(u32, usize)>,
    trial: Vec<Placement>,
    best: Vec<Placement>,
}

pub(super) struct Layout<'a> {
    placements: &'a [Placement],
    largest: f64,
    scale: f64,
    inset: f64,
    guard: f64,
    resolution: f64,
}

impl Layout<'_> {
    pub(super) fn place(
        &self,
        chart: usize,
        chart_bounds: ChartBounds,
        projection: Projection,
    ) -> UvTriangle {
        let ChartBounds {
            bounds,
            density,
            protect_extent,
        } = chart_bounds;
        let Placement { origin, rotated } = self.placements[chart];
        let extent = bounds.extent();
        let pixels = pixel_extent(chart_bounds, self.largest, self.scale, self.guard);
        projection.map(|[u, v]| {
            let offsets = if rotated {
                [bounds.max[0] - u, v - bounds.min[1]]
            } else {
                [u - bounds.min[0], v - bounds.min[1]]
            };
            std::array::from_fn(|i| {
                let axis = if rotated { 1 - i } else { i };
                let offset = if protect_extent {
                    (offsets[axis] / extent[axis]) * pixels[axis]
                } else {
                    offsets[axis] * density / self.largest * self.scale
                };
                let px = f64::from(origin[i]) + self.inset + offset;
                (px / self.resolution) as f32
            })
        })
    }
}

impl Packer {
    pub(super) fn new(atlas: Atlas) -> Self {
        Self {
            atlas,
            items: Vec::new(),
            sort_scratch: Vec::new(),
            shelves: Vec::new(),
            available: BTreeSet::new(),
            trial: Vec::new(),
            best: Vec::new(),
        }
    }

    pub(super) fn pack<'a>(
        &'a mut self,
        charts: &[ChartBounds],
        work: &mut Work<'_>,
    ) -> Result<Layout<'a>, ModelError> {
        let atlas = self.atlas;
        let across = u64::from(atlas.packing_side() / (atlas.spacing + 1));
        let no_layout = || {
            invalid(format!(
                "auto_uv could not fit {} islands in {}×{} pixels with gutter_px {}",
                charts.len(),
                atlas.resolution,
                atlas.resolution,
                atlas.gutter,
            ))
        };
        if charts.len() as u64 > across * across {
            return Err(no_layout());
        }
        // At most one width-index entry per shelf, reused by all scale trials.
        work.ledger
            .charge_buffer(charts.len(), size_of::<(u32, usize)>() + 32)?;
        let mut largest: f64 = 0.0;
        for chart in charts {
            work.step(1)?;
            let [w, h] = chart.weighted_extent();
            if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
                return Err(invalid(
                    "auto_uv chart has a zero or unrepresentable extent",
                ));
            }
            largest = largest.max(w.max(h));
        }
        let side = f64::from(atlas.resolution);
        let content = f64::from(atlas.content());
        // Reserve room inside both edges of the content rectangle for f32 rounding.
        let guard = (side * f64::from(f32::EPSILON) * 0.5).min(content * 0.25);
        let limit = content - 2.0 * guard;
        let mut upper = limit;
        let mut best_scale = 0.0;
        let mut exploration = 0_u32;
        for step in 0..SCALE_ATTEMPTS {
            work.control.check()?;
            work.step(1)?;
            let scale = match step {
                0 => limit,
                1 => (limit * 0.5).min(0.5),
                // Rounded footprints can change shelf assignments. Revisit
                // the full range above the best layout at dyadic fractions.
                _ if step % 3 == 2 => {
                    exploration += 1;
                    let fraction = f64::from(exploration.reverse_bits()) / 4_294_967_296.0;
                    best_scale + (limit - best_scale) * fraction
                }
                _ => best_scale + (upper - best_scale) * 0.5,
            };
            if scale <= best_scale {
                continue;
            }
            if self.attempt(charts, largest, scale, guard, work)? {
                std::mem::swap(&mut self.best, &mut self.trial);
                best_scale = scale;
                if best_scale == limit {
                    break;
                }
                if upper <= best_scale {
                    upper = limit;
                }
            } else {
                upper = upper.min(scale);
            }
        }
        if best_scale == 0.0 {
            return Err(no_layout());
        }
        Ok(Layout {
            placements: &self.best,
            largest,
            scale: best_scale,
            inset: f64::from(atlas.gutter) + guard,
            guard,
            resolution: side,
        })
    }

    fn attempt(
        &mut self,
        charts: &[ChartBounds],
        largest: f64,
        scale: f64,
        guard: f64,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let atlas = self.atlas;
        let side = u64::from(atlas.packing_side());
        let mut area_left = side * side;
        self.items.clear();
        for (id, chart) in charts.iter().enumerate() {
            work.step(1)?;
            let size = pixel_extent(*chart, largest, scale, guard).map(|size| {
                let pixels = (size + 2.0 * guard).ceil() as u32;
                pixels.clamp(1, atlas.content()) + atlas.spacing
            });
            let [width, height] = size.map(u64::from);
            let area = width * height;
            if area > area_left {
                return Ok(false);
            }
            area_left -= area;
            work.push(&mut self.items, Item { id, size })?;
        }
        for wide in [Some(true), Some(false), None] {
            work.sort(&mut self.items, &mut self.sort_scratch, |a, b| {
                a.order(wide).cmp(&b.order(wide))
            })?;
            if self.place(wide, work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn place(&mut self, wide: Option<bool>, work: &mut Work<'_>) -> Result<bool, ModelError> {
        self.trial.clear();
        for _ in 0..self.items.len() {
            work.step(1)?;
            work.push(&mut self.trial, Placement::default())?;
        }
        self.shelves.clear();
        self.available.clear();
        let side = self.atlas.packing_side();
        let mut used_height = 0;
        // Items arrive by decreasing height, so every open shelf already has
        // sufficient height. Best-fit placement only needs a width lookup.
        for item in &self.items {
            let ([width, height], rotated) = item.oriented(wide);
            work.step(3 * (1 + self.available.len().checked_ilog2().unwrap_or(0) as usize))?;
            let (remaining, shelf) = if let Some(&entry) = self.available.range((width, 0)..).next()
            {
                self.available.remove(&entry);
                entry
            } else {
                if height > side - used_height {
                    return Ok(false);
                }
                let shelf = self.shelves.len();
                work.push(&mut self.shelves, used_height)?;
                used_height += height;
                (side, shelf)
            };
            self.trial[item.id] = Placement {
                origin: [side - remaining, self.shelves[shelf]],
                rotated,
            };
            if remaining > width {
                self.available.insert((remaining - width, shelf));
            }
        }
        Ok(true)
    }
}

fn pixel_extent(chart: ChartBounds, largest: f64, scale: f64, guard: f64) -> [f64; 2] {
    let minimum = if chart.protect_extent {
        2.0 * guard
    } else {
        0.0
    };
    chart
        .weighted_extent()
        .map(|extent| (extent / largest * scale).max(minimum))
}

#[derive(Clone, Copy)]
struct Item {
    id: usize,
    size: [u32; 2],
}

impl Item {
    fn oriented(self, wide: Option<bool>) -> ([u32; 2], bool) {
        let [w, h] = self.size;
        let rotated = wide.is_some_and(|wide| if wide { w < h } else { w > h });
        (if rotated { [h, w] } else { [w, h] }, rotated)
    }

    fn order(self, wide: Option<bool>) -> (Reverse<[u32; 2]>, usize) {
        let ([w, h], _) = self.oriented(wide);
        (Reverse([h, w]), self.id)
    }
}

#[derive(Clone, Copy, Default)]
struct Placement {
    origin: [u32; 2],
    rotated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelLedger;

    #[test]
    fn smaller_islands_fill_space_on_earlier_shelves() {
        let mut ledger = ModelLedger::new(&Default::default());
        let mut work = Work {
            ledger: &mut ledger,
            control: Default::default(),
            until_poll: 0,
        };
        let mut packer = Packer::new(Atlas::new(12, 0).unwrap());
        packer.items = [[7, 6], [8, 5], [5, 4], [4, 3]]
            .into_iter()
            .enumerate()
            .map(|(id, size)| Item { id, size })
            .collect();
        assert!(packer.place(None, &mut work).unwrap());
        assert_eq!(
            packer.trial.iter().map(|p| p.origin).collect::<Vec<_>>(),
            [[0, 0], [0, 6], [7, 0], [8, 6]],
        );
    }
}
