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
}

pub(super) struct Classification {
    pub(super) grid: Grid,
    pub(super) flags: Vec<u8>,
    pub(super) left_covered: u64,
    pub(super) right_covered: u64,
    pub(super) intersection: u64,
    pub(super) interior: u64,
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
        let mut result = Self {
            grid,
            flags: filled(pixels, 0, cancel)?,
            left_covered: 0,
            right_covered: 0,
            intersection: 0,
            interior: 0,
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
                || grid.neighbors(index).any(|other| {
                    sharp_step(left, index, other, step_m)
                        || sharp_step(right, index, other, step_m)
                })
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
        check_cancelled(cancel)?;
        Ok(result)
    }

    pub(super) fn fallback(&self) -> bool {
        self.interior == 0 && self.intersection > 0
    }

    pub(super) fn compared_pixels(&self) -> u64 {
        if self.fallback() {
            self.intersection
        } else {
            self.interior
        }
    }

    pub(super) fn compared(&self, index: usize) -> bool {
        let flags = self.flags[index];
        flags & INTERIOR != 0 || (self.fallback() && flags & BOTH == BOTH)
    }
}

fn sharp_step(surface: &ComparisonSurface, index: usize, other: usize, threshold: f64) -> bool {
    surface.surface_mask[other] != 0
        && (f64::from(surface.depth_m[index]) - f64::from(surface.depth_m[other])).abs() > threshold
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
