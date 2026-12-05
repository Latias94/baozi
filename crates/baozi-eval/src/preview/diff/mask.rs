use std::mem::size_of;

use baozi_core::CancellationToken;

use crate::{EvalError, check_cancelled, checkpoint};

use super::ComparisonSurface;
use super::raster::filled;

pub(super) const LEFT: u8 = 1;
pub(super) const RIGHT: u8 = 2;
pub(super) const BOTH: u8 = LEFT | RIGHT;
const BLOCKED: u8 = 4;
pub(super) const INTERIOR: u8 = 8;
pub(super) const OUT_OF_BAND: u8 = 16;
const VISITED: u8 = 32;
const FALLBACK: u8 = 64;
pub(super) const SCRATCH_BYTES_PER_PIXEL: usize = 1 + size_of::<usize>();

#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub(super) width: usize,
    pub(super) height: usize,
}

impl Grid {
    fn neighbors(self, index: usize) -> impl Iterator<Item = usize> {
        let (row, column) = (index / self.width, index % self.width);
        let cols = column.saturating_sub(1)..=(column + 1).min(self.width - 1);
        (row.saturating_sub(1)..=(row + 1).min(self.height - 1))
            .flat_map(move |row| cols.clone().map(move |column| row * self.width + column))
            .filter(move |&other| other != index)
    }

    fn offset(self, index: usize, x: isize, y: isize) -> Option<usize> {
        let row = (index / self.width).checked_add_signed(y)?;
        let column = (index % self.width).checked_add_signed(x)?;
        (row < self.height && column < self.width).then(|| row * self.width + column)
    }
}

pub(super) struct Classification {
    pub(super) grid: Grid,
    pub(super) flags: Vec<u8>,
    pub(super) left_covered: u64,
    pub(super) right_covered: u64,
    pub(super) intersection: u64,
    pub(super) interior: u64,
    fallback_pixels: u64,
    pub(super) out_of_band: u64,
    pub(super) max_component: u64,
    pub(super) left_backfaces: u64,
    pub(super) right_backfaces: u64,
}

impl Classification {
    pub(super) fn analyze(
        left: &ComparisonSurface,
        right: &ComparisonSurface,
        radius_px: u32,
        step_m: f64,
        cancel: Option<&CancellationToken>,
    ) -> Result<Self, EvalError> {
        let grid = Grid {
            width: left.width as usize,
            height: left.height as usize,
        };
        let pixels = grid.width * grid.height;
        let radius = radius_px as usize;
        let edges = DepthEdges {
            grid,
            surfaces: [left, right],
            threshold: step_m,
        };
        let mut result = Self {
            grid,
            flags: filled(pixels, 0, cancel)?,
            left_covered: 0,
            right_covered: 0,
            intersection: 0,
            interior: 0,
            fallback_pixels: 0,
            out_of_band: 0,
            max_component: 0,
            left_backfaces: 0,
            right_backfaces: 0,
        };
        for (index, flags) in result.flags.iter_mut().enumerate() {
            checkpoint(cancel, index)?;
            let (left_mask, right_mask) = (left.surface_mask[index], right.surface_mask[index]);
            *flags = (u8::from(left_mask != 0) * LEFT) | (u8::from(right_mask != 0) * RIGHT);
            result.left_covered += u64::from(left_mask != 0);
            result.right_covered += u64::from(right_mask != 0);
            result.left_backfaces += u64::from(left_mask == 2);
            result.right_backfaces += u64::from(right_mask == 2);
            if *flags == BOTH {
                result.intersection += 1;
            }
            if *flags != BOTH
                || grid
                    .neighbors(index)
                    .any(|other| edges.sharp_step(index, other))
            {
                *flags |= BLOCKED;
            }
        }
        let near = if radius == 0 {
            None
        } else {
            Some(dilate(&result.flags, grid, radius, cancel)?)
        };
        for (index, flags) in result.flags.iter_mut().enumerate() {
            checkpoint(cancel, index)?;
            let nearby = near.as_ref().map_or(*flags, |near| near[index]);
            *flags &= BOTH;
            match *flags {
                BOTH if nearby & BLOCKED == 0 && window_fits(grid, index, radius) => {
                    *flags |= INTERIOR;
                    result.interior += 1;
                }
                LEFT | RIGHT if nearby & (BOTH ^ *flags) == 0 => {
                    *flags |= OUT_OF_BAND;
                    result.out_of_band += 1;
                }
                _ => {}
            }
        }
        drop(near);
        if result.out_of_band != 0 {
            result.max_component =
                largest_component(&mut result.flags, grid, result.out_of_band as usize, cancel)?;
        }
        result.mark_fallback(&edges, cancel)?;
        check_cancelled(cancel)?;
        Ok(result)
    }

    fn mark_fallback(
        &mut self,
        edges: &DepthEdges<'_>,
        cancel: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        let excluded = (self.intersection - self.interior) as usize;
        if self.interior == 0 {
            self.fallback_pixels = self.intersection;
            return Ok(());
        }
        if excluded == 0 {
            return Ok(());
        }
        // Recover overlap regions with no interior along the same depth surface. Keep the
        // eroded bands of surfaces that have interior samples elsewhere in the region.
        let mut region = Vec::new();
        region.try_reserve_exact(excluded)?;
        for start in 0..self.flags.len() {
            checkpoint(cancel, start)?;
            if self.flags[start] & (BOTH | INTERIOR | VISITED) != BOTH {
                continue;
            }
            region.clear();
            region.push(start);
            self.flags[start] |= VISITED;
            let mut cursor = 0;
            let mut has_interior = false;
            while let Some(&index) = region.get(cursor) {
                checkpoint(cancel, cursor)?;
                cursor += 1;
                for other in self.grid.neighbors(index) {
                    let flags = self.flags[other];
                    if flags & (BOTH | VISITED) != BOTH || edges.sharp_step(index, other) {
                        continue;
                    }
                    if flags & INTERIOR != 0 {
                        has_interior = true;
                    } else {
                        self.flags[other] |= VISITED;
                        region.push(other);
                    }
                }
            }
            if !has_interior {
                self.fallback_pixels += region.len() as u64;
                for (offset, &index) in region.iter().enumerate() {
                    checkpoint(cancel, offset)?;
                    self.flags[index] |= FALLBACK;
                }
            }
        }
        Ok(())
    }

    pub(super) fn fallback(&self) -> bool {
        self.fallback_pixels != 0
    }

    pub(super) fn compared_pixels(&self) -> u64 {
        self.interior + self.fallback_pixels
    }

    pub(super) fn compared(&self, index: usize) -> bool {
        let flags = self.flags[index];
        flags & (INTERIOR | FALLBACK) != 0 || (self.interior == 0 && flags & BOTH == BOTH)
    }
}

struct DepthEdges<'a> {
    grid: Grid,
    surfaces: [&'a ComparisonSurface; 2],
    threshold: f64,
}

impl DepthEdges<'_> {
    fn sharp_step(&self, index: usize, other: usize) -> bool {
        let Grid { width, .. } = self.grid;
        self.surfaces.into_iter().any(|surface| {
            if surface.surface_mask[other] == 0 {
                return false;
            }
            let (a, b) = (
                f64::from(surface.depth_m[index]),
                f64::from(surface.depth_m[other]),
            );
            if (b - a).abs() <= self.threshold {
                return false;
            }
            let dx = (other % width) as isize - (index % width) as isize;
            let dy = (other / width) as isize - (index / width) as isize;
            let continuous = |sample: Option<usize>, center: f64, adjacent: f64| {
                sample.is_some_and(|sample| {
                    surface.surface_mask[sample] != 0
                        && (2.0 * center - adjacent - f64::from(surface.depth_m[sample])).abs()
                            <= self.threshold
                })
            };
            // At either endpoint, a covered opposing neighbor can establish a planar slope.
            !continuous(self.grid.offset(index, -dx, -dy), a, b)
                && !continuous(self.grid.offset(other, dx, dy), b, a)
        })
    }
}

fn window_fits(grid: Grid, index: usize, radius: usize) -> bool {
    let (row, column) = (index / grid.width, index % grid.width);
    row >= radius && grid.height - row > radius && column >= radius && grid.width - column > radius
}

fn dilate(
    flags: &[u8],
    grid: Grid,
    radius: usize,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<u8>, EvalError> {
    let mut horizontal = filled(flags.len(), 0, cancel)?;
    let mut square = filled(flags.len(), 0, cancel)?;
    for row in 0..grid.height {
        check_cancelled(cancel)?;
        dilate_line(
            flags,
            &mut horizontal,
            row * grid.width,
            1,
            grid.width,
            radius,
            cancel,
        )?;
    }
    for column in 0..grid.width {
        check_cancelled(cancel)?;
        dilate_line(
            &horizontal,
            &mut square,
            column,
            grid.width,
            grid.height,
            radius,
            cancel,
        )?;
    }
    Ok(square)
}

fn dilate_line(
    input: &[u8],
    output: &mut [u8],
    start: usize,
    stride: usize,
    length: usize,
    radius: usize,
    cancel: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let mut counts = [0; 3];
    let limit = radius.min(length - 1);
    let sample = |offset| input[start + offset * stride];
    let lanes = |flags| [LEFT, RIGHT, BLOCKED].map(|bit| u32::from(flags & bit != 0));
    for offset in 0..=limit {
        checkpoint(cancel, offset)?;
        for (count, added) in counts.iter_mut().zip(lanes(sample(offset))) {
            *count += added;
        }
    }
    for offset in 0..length {
        checkpoint(cancel, offset)?;
        output[start + offset * stride] = (u8::from(counts[0] > 0) * LEFT)
            | (u8::from(counts[1] > 0) * RIGHT)
            | (u8::from(counts[2] > 0) * BLOCKED);
        if offset >= radius {
            for (count, removed) in counts.iter_mut().zip(lanes(sample(offset - radius))) {
                *count -= removed;
            }
        }
        let next = offset.saturating_add(radius).saturating_add(1);
        if next < length {
            for (count, added) in counts.iter_mut().zip(lanes(sample(next))) {
                *count += added;
            }
        }
    }
    Ok(())
}

fn largest_component(
    flags: &mut [u8],
    grid: Grid,
    out_of_band: usize,
    cancel: Option<&CancellationToken>,
) -> Result<u64, EvalError> {
    let mut stack = Vec::new();
    stack.try_reserve_exact(out_of_band)?;
    let mut largest = 0;
    for start in 0..flags.len() {
        checkpoint(cancel, start)?;
        if flags[start] & (OUT_OF_BAND | VISITED) != OUT_OF_BAND {
            continue;
        }
        stack.push(start);
        flags[start] |= VISITED;
        let mut size = 0;
        while let Some(index) = stack.pop() {
            checkpoint(cancel, size)?;
            size += 1;
            for other in grid.neighbors(index) {
                if flags[other] & (OUT_OF_BAND | VISITED) == OUT_OF_BAND {
                    flags[other] |= VISITED;
                    stack.push(other);
                }
            }
        }
        largest = largest.max(size as u64);
    }
    Ok(largest)
}
