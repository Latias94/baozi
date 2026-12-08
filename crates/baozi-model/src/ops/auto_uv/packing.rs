use std::cmp::Reverse;

use crate::ModelError;

use super::charts::{ChartBounds, Projection};
use super::{Atlas, UvTriangle, Work, invalid};

const SCALE_ATTEMPTS: usize = 24;

pub(super) struct Packer {
    atlas: Atlas,
    items: Vec<Item>,
    sort_scratch: Vec<Item>,
    free: Vec<Rect>,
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
        let Placement { rect, rotated } = self.placements[chart];
        let extent = bounds.extent();
        let pixels = pixel_extent(chart_bounds, self.largest, self.scale, self.guard);
        projection.map(|[u, v]| {
            let offsets = if rotated {
                [bounds.max[0] - u, v - bounds.min[1]]
            } else {
                [u - bounds.min[0], v - bounds.min[1]]
            };
            let origin = [rect.x, rect.y];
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
            free: Vec::new(),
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
                // MaxRects feasibility can change in either direction. Revisit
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
        for longest_first in [false, true] {
            work.sort(&mut self.items, &mut self.sort_scratch, |a, b| {
                a.order(longest_first).cmp(&b.order(longest_first))
            })?;
            if self.place(work)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn place(&mut self, work: &mut Work<'_>) -> Result<bool, ModelError> {
        self.trial.clear();
        for _ in 0..self.items.len() {
            work.step(1)?;
            work.push(&mut self.trial, Placement::default())?;
        }
        self.free.clear();
        let side = self.atlas.packing_side();
        work.push(&mut self.free, Rect::new(0, 0, side, side))?;
        for (i, item) in self.items.iter().enumerate() {
            work.step(1)?;
            let Some(placement) = choose(&self.free, item.size, work)? else {
                return Ok(false);
            };
            self.trial[item.id] = placement;
            if i + 1 < self.items.len() {
                occupy(&mut self.free, placement.rect, work)?;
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
    fn order(&self, longest_first: bool) -> (Reverse<[u64; 2]>, usize) {
        let [w, h] = self.size.map(u64::from);
        let area = w * h;
        let longest = w.max(h);
        let key = if longest_first {
            [longest, area]
        } else {
            [area, longest]
        };
        (Reverse(key), self.id)
    }
}

#[derive(Clone, Copy, Default)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Rect {
    fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(self) -> u32 {
        self.x + self.width
    }

    fn bottom(self) -> u32 {
        self.y + self.height
    }

    fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    fn contains(self, other: Self) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.right() >= other.right()
            && self.bottom() >= other.bottom()
    }

    fn split(self, used: Self) -> [Option<Self>; 4] {
        [
            (self.x < used.x).then(|| Self::new(self.x, self.y, used.x - self.x, self.height)),
            (self.y < used.y).then(|| Self::new(self.x, self.y, self.width, used.y - self.y)),
            (used.right() < self.right()).then(|| {
                Self::new(
                    used.right(),
                    self.y,
                    self.right() - used.right(),
                    self.height,
                )
            }),
            (used.bottom() < self.bottom()).then(|| {
                Self::new(
                    self.x,
                    used.bottom(),
                    self.width,
                    self.bottom() - used.bottom(),
                )
            }),
        ]
    }
}

#[derive(Clone, Copy, Default)]
struct Placement {
    rect: Rect,
    rotated: bool,
}

fn choose(
    free: &[Rect],
    [w, h]: [u32; 2],
    work: &mut Work<'_>,
) -> Result<Option<Placement>, ModelError> {
    let mut best = None;
    for &rect in free {
        for (rotated, [width, height]) in [(false, [w, h]), (true, [h, w])] {
            work.step(1)?;
            if width <= rect.width && height <= rect.height {
                let [dx, dy] = [rect.width - width, rect.height - height];
                let score = (dx.min(dy), dx.max(dy), rotated, rect.y, rect.x);
                if best.as_ref().is_none_or(|(current, _)| score < *current) {
                    best = Some((
                        score,
                        Placement {
                            rect: Rect::new(rect.x, rect.y, width, height),
                            rotated,
                        },
                    ));
                }
            }
        }
    }
    Ok(best.map(|(_, placement)| placement))
}

fn occupy(free: &mut Vec<Rect>, used: Rect, work: &mut Work<'_>) -> Result<(), ModelError> {
    for i in (0..free.len()).rev() {
        work.step(1)?;
        if free[i].intersects(used) {
            let rect = free.swap_remove(i);
            for piece in rect.split(used).into_iter().flatten() {
                work.step(1)?;
                work.push(free, piece)?;
            }
        }
    }
    let mut i = 0;
    while i < free.len() {
        work.step(1)?;
        let mut j = i + 1;
        let mut contained = false;
        while j < free.len() {
            work.step(1)?;
            if free[i].contains(free[j]) {
                free.swap_remove(j);
            } else if free[j].contains(free[i]) {
                contained = true;
                break;
            } else {
                j += 1;
            }
        }
        if contained {
            free.swap_remove(i);
        } else {
            i += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelLedger;

    #[test]
    fn short_side_fit_can_fail_when_a_bin_grows() {
        let fits = |side| {
            let mut ledger = ModelLedger::new(&Default::default());
            let mut work = Work {
                ledger: &mut ledger,
                control: Default::default(),
                until_poll: 0,
            };
            let mut free = vec![Rect::new(0, 0, side, side)];
            for size in [[10, 6], [3, 12], [2, 12]] {
                let Some(placement) = choose(&free, size, &mut work).unwrap() else {
                    return false;
                };
                occupy(&mut free, placement.rect, &mut work).unwrap();
            }
            true
        };
        assert!(fits(12));
        assert!(!fits(13));
    }
}
