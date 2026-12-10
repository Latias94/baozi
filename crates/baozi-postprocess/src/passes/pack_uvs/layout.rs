use std::cmp::Reverse;

use super::{
    PackUvs,
    budget::{Buffer, Work, exhausted},
    geometry::Island,
};
use crate::PostProcessError;

#[derive(Clone, Copy, Default)]
pub(in crate::passes) struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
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

    pub fn right(self) -> u32 {
        self.x + self.width
    }

    pub fn bottom(self) -> u32 {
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
pub(in crate::passes) struct Placement {
    pub rect: Rect,
    pub rotated: bool,
    pub extent_px: [f64; 2],
}

#[derive(Clone, Copy)]
struct Item {
    // Local index into the group's output, in mesh/primitive/island traversal order.
    index: usize,
    extent: [f64; 2],
    width: u32,
    height: u32,
}

pub(in crate::passes) fn pack<'a>(
    islands: &[Island],
    pass: PackUvs,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, Placement>, PostProcessError> {
    let mut order = work.buffer();
    order.reserve_exact(islands.len())?;
    for (index, island) in islands.iter().enumerate() {
        work.tick(1)?;
        order.push((island.group, index))?;
    }
    work.sort(&mut order, Ord::cmp)?;
    let mut placements = work.filled(islands.len(), Placement::default())?;
    let mut atlas = Atlas::new(pass, work);
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        while end < order.len() && order[end].0 == order[start].0 {
            work.tick(1)?;
            end += 1;
        }
        let group = &order[start..end];
        atlas.find(group, islands)?;
        for (&(_, index), &placement) in group.iter().zip(&*atlas.best) {
            work.tick(1)?;
            placements[index] = placement;
        }
        start = end;
    }
    Ok(placements)
}

struct Atlas<'a, 'context, 'ctx> {
    pass: PackUvs,
    work: &'a Work<'context, 'ctx>,
    items: Buffer<'a, Item>,
    free: Buffer<'a, Rect>,
    trial: Buffer<'a, Placement>,
    best: Buffer<'a, Placement>,
}

impl<'a, 'context, 'ctx> Atlas<'a, 'context, 'ctx> {
    fn new(pass: PackUvs, work: &'a Work<'context, 'ctx>) -> Self {
        Self {
            pass,
            work,
            items: work.buffer(),
            free: work.buffer(),
            trial: work.buffer(),
            best: work.buffer(),
        }
    }

    fn find(
        &mut self,
        group: &[(usize, usize)],
        islands: &[Island],
    ) -> Result<(), PostProcessError> {
        let mut ref_exp2 = i32::MIN;
        for &(_, index) in group {
            self.work.tick(1)?;
            ref_exp2 = ref_exp2.max(islands[index].density_exp2);
        }
        let mut largest = 0.0_f64;
        for &(_, index) in group {
            self.work.tick(1)?;
            let [width, height] = islands[index].extent_shifted(ref_exp2);
            largest = largest.max(width.max(height));
        }
        if !largest.is_finite() || largest <= 0.0 {
            return Err(PostProcessError::invalid(
                "UV packing encountered zero or unrepresentable mesh-local island area",
            ));
        }
        let side = self.pass.target_resolution;
        let content_size = f64::from(side - self.pass.padding_px * 2);
        // Leave space for rounding the content origin upwards and the transformed endpoints
        // to nearest f32. This stays below a pixel at ordinary texture resolutions.
        let guard = (f64::from(side) * f64::from(f32::EPSILON)).min(content_size * 0.5);
        let hard_upper = content_size - guard;
        let mut upper = hard_upper;
        let mut best = 0.0;
        let mut exploration = 0u64;
        let mut attempts = self.pass.limits.max_search_steps;
        self.best.clear();
        for step in 0..self.pass.limits.max_search_steps {
            if attempts == 0 || best == hard_upper {
                break;
            }
            self.work.tick(1)?;
            self.work.context.check_cancelled()?;
            let scale = match step {
                0 => hard_upper,
                // Probe a positive scale with minimal pixel footprints if the largest scale fails.
                1 if best == 0.0 => upper.min((1.0 - guard).max(0.5) * 0.5),
                // Greedy feasibility is non-monotonic. Periodically revisit the interval above
                // the failed bracket with a deterministic dyadic sequence (1/2, 1/4, 3/4, ...).
                _ if step % 4 == 3 => {
                    exploration += 1;
                    let fraction = exploration.reverse_bits() as f64 / 18_446_744_073_709_551_616.0;
                    best + (hard_upper - best) * fraction
                }
                _ => best + (upper - best) * 0.5,
            };
            if scale <= best || (scale == upper && step != 0) {
                continue;
            }
            attempts -= 1;
            if self.attempt(
                group,
                islands,
                ref_exp2,
                largest,
                scale,
                guard,
                &mut attempts,
            )? {
                std::mem::swap(&mut self.best, &mut self.trial);
                best = scale;
                if best >= upper {
                    upper = hard_upper;
                }
            } else if scale < upper {
                upper = scale;
            }
        }
        if self.best.is_empty() {
            return Err(PostProcessError::invalid(format!(
                "UV packing bounded search found no feasible layout for {} islands at {side}px with {}px padding",
                group.len(),
                self.pass.padding_px,
            )));
        }
        self.verify(side)
    }

    #[allow(clippy::too_many_arguments)]
    fn attempt(
        &mut self,
        group: &[(usize, usize)],
        islands: &[Island],
        ref_exp2: i32,
        largest: f64,
        scale: f64,
        guard: f64,
        attempts: &mut usize,
    ) -> Result<bool, PostProcessError> {
        let side = self.pass.target_resolution;
        let padding = self.pass.padding_px * 2;
        let content = f64::from(side - padding);
        let atlas_area = u64::from(side) * u64::from(side);
        let mut area = 0;
        self.items.clear();
        self.items.reserve_exact(group.len())?;
        for (index, &(_, island)) in group.iter().enumerate() {
            self.work.tick(1)?;
            let extent = islands[island]
                .extent_shifted(ref_exp2)
                .map(|length| length / largest * scale);
            let [width, height] =
                extent.map(|length| (length + guard).ceil().max(1.0).min(content) as u32 + padding);
            let padded_area = u64::from(width) * u64::from(height);
            if padded_area > atlas_area - area {
                return Ok(false);
            }
            area += padded_area;
            self.items.push(Item {
                index,
                extent,
                width,
                height,
            })?;
        }
        if self.place(false)? {
            return Ok(true);
        }
        if *attempts == 0 {
            return Ok(false);
        }
        // A long thin island can be blocked by an earlier wide placement. Try the same
        // dimensions with longest-side-first ordering before moving the scale bracket.
        *attempts -= 1;
        self.place(true)
    }

    fn place(&mut self, longest_first: bool) -> Result<bool, PostProcessError> {
        self.work.sort(&mut self.items, |a, b| {
            item_key(a, longest_first).cmp(&item_key(b, longest_first))
        })?;
        self.trial.clear();
        self.trial.reserve_exact(self.items.len())?;
        for _ in 0..self.items.len() {
            self.work.tick(1)?;
            self.trial.push(Placement::default())?;
        }
        self.free.clear();
        let side = self.pass.target_resolution;
        self.free.push(Rect::new(0, 0, side, side))?;
        for (step, &item) in self.items.iter().enumerate() {
            self.work.tick(1)?;
            let Some(placement) = choose(&self.free, item, self.pass.allow_rotation, self.work)?
            else {
                return Ok(false);
            };
            self.trial[item.index] = placement;
            // No later placements can use the last free list.
            if step + 1 < self.items.len() {
                occupy(&mut self.free, placement.rect, self.work)?;
            }
        }
        Ok(true)
    }

    fn verify(&self, side: u32) -> Result<(), PostProcessError> {
        // Sorting intervals on X avoids comparisons against rectangles that start farther right.
        let mut ordered = self.work.buffer();
        ordered.reserve_exact(self.best.len())?;
        for (index, placement) in self.best.iter().enumerate() {
            self.work.tick(1)?;
            let rect = placement.rect;
            if rect.right() > side
                || rect.bottom() > side
                || rect.width <= self.pass.padding_px * 2
                || rect.height <= self.pass.padding_px * 2
            {
                return Err(PostProcessError::invalid(
                    "UV packing layout failed atlas bounds or padding verification",
                ));
            }
            ordered.push((rect.x, index))?;
        }
        self.work.sort(&mut ordered, Ord::cmp)?;
        for (i, &(_, index)) in ordered.iter().enumerate() {
            self.work.tick(1)?;
            let rect = self.best[index].rect;
            for &(x, index) in &ordered[i + 1..] {
                self.work.tick(1)?;
                if x >= rect.right() {
                    break;
                }
                // The padded rectangles may share a boundary. Their content lies at least
                // one padding width inward on each side, verified again during writeback.
                if rect.intersects(self.best[index].rect) {
                    return Err(PostProcessError::invalid(
                        "UV packing layout contains intersecting padded rectangles",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn item_key(item: &Item, longest_first: bool) -> (Reverse<[u64; 2]>, usize) {
    let area = u64::from(item.width) * u64::from(item.height);
    let longest = u64::from(item.width.max(item.height));
    let size = if longest_first {
        [longest, area]
    } else {
        [area, longest]
    };
    (Reverse(size), item.index)
}

fn choose(
    free: &[Rect],
    item: Item,
    rotate: bool,
    work: &Work<'_, '_>,
) -> Result<Option<Placement>, PostProcessError> {
    let mut best = None;
    for &rect in free {
        for rotated in [false, true].into_iter().take(if rotate { 2 } else { 1 }) {
            work.tick(1)?;
            let (width, height) = if rotated {
                (item.height, item.width)
            } else {
                (item.width, item.height)
            };
            if width <= rect.width && height <= rect.height {
                let horizontal = rect.width - width;
                let vertical = rect.height - height;
                let score = (
                    horizontal.min(vertical),
                    horizontal.max(vertical),
                    rotated,
                    rect.y,
                    rect.x,
                );
                if best.as_ref().is_none_or(|(previous, _)| score < *previous) {
                    best = Some((
                        score,
                        Placement {
                            rect: Rect::new(rect.x, rect.y, width, height),
                            rotated,
                            extent_px: item.extent,
                        },
                    ));
                }
            }
        }
    }
    Ok(best.map(|(_, placement)| placement))
}

fn occupy(
    free: &mut Buffer<'_, Rect>,
    used: Rect,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    // Split every intersecting free rectangle. Reverse traversal keeps entries swapped in by
    // removal outside the unprocessed prefix.
    for index in (0..free.len()).rev() {
        work.tick(1)?;
        if free[index].intersects(used) {
            let rect = free.swap_remove(index);
            for piece in rect.split(used).into_iter().flatten() {
                if free.len() == work.limits.max_free_rects {
                    return Err(exhausted("max_free_rects"));
                }
                free.push(piece)?;
            }
        }
    }
    let mut i = 0;
    while i < free.len() {
        work.tick(1)?;
        let mut j = i + 1;
        let mut contained = false;
        while j < free.len() {
            work.tick(1)?;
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
    use crate::PassContext;

    #[test]
    fn bssf_feasibility_is_not_monotone() {
        let context = PassContext::new();
        let pass = PackUvs::default();
        let work = Work::new(pass.limits, &context);
        let mut free = work.buffer();
        let fits = |side, free: &mut Buffer<'_, Rect>| {
            free.clear();
            free.push(Rect::new(0, 0, side, side)).unwrap();
            for (index, (width, height)) in [(10, 6), (3, 12), (2, 12)].into_iter().enumerate() {
                let item = Item {
                    index,
                    extent: [0.0; 2],
                    width,
                    height,
                };
                let Some(placement) = choose(free, item, true, &work).unwrap() else {
                    return false;
                };
                occupy(free, placement.rect, &work).unwrap();
            }
            true
        };
        assert!(fits(12, &mut free));
        assert!(!fits(13, &mut free));
    }
}
