use std::cmp::Reverse;

use super::super::pack_uvs::{
    geometry::Island,
    layout::{Placement, Rect},
};
use super::budget::{Buffer, Work};
use crate::PostProcessError;

#[derive(Clone, Copy)]
struct Item {
    index: usize,
    extent: [f64; 2],
    width: u32,
    height: u32,
    rotated: bool,
}

#[derive(Clone, Copy)]
struct ShelfParams {
    resolution: u32,
    padding: u32,
    ref_exp2: i32,
    largest: f64,
    guard: f64,
}

/// Packs large island sets deterministically in `O(N log N)` using height-sorted shelves
/// and bounded scale bisection, keeping work well inside `PostProcessBudget` on multi-hundred-part
/// assets where `O(N * F^2)` MaxRects free-rect pruning would exhaust comparison budgets.
///
/// Returns `Ok(None)` when no feasible layout exists at `padding_px` (allowing the caller to retry
/// with tighter padding without swallowing cancellation or budget errors).
pub(super) fn pack<'a>(
    islands: &[Island],
    resolution: u32,
    padding_px: u32,
    work: &'a Work<'_, '_>,
) -> Result<Option<Buffer<'a, Placement>>, PostProcessError> {
    if islands.is_empty() {
        return Ok(Some(work.buffer()));
    }
    let mut ref_exp2 = i32::MIN;
    for island in islands {
        work.step()?;
        ref_exp2 = ref_exp2.max(island.density_exp2);
    }
    let mut largest = 0.0_f64;
    for island in islands {
        work.step()?;
        let [width, height] = island.extent_shifted(ref_exp2);
        largest = largest.max(width.max(height));
    }
    if !largest.is_finite() || largest <= 0.0 {
        return Err(PostProcessError::invalid(
            "UV packing encountered zero or unrepresentable mesh-local island area",
        ));
    }
    let padding = padding_px.saturating_mul(2);
    if padding >= resolution {
        return Ok(None);
    }
    let content_size = f64::from(resolution - padding);
    let guard = (f64::from(resolution) * f64::from(f32::EPSILON)).min(content_size * 0.5);
    let params = ShelfParams {
        resolution,
        padding,
        ref_exp2,
        largest,
        guard,
    };
    let hard_upper = content_size - guard;
    let mut upper = hard_upper;
    let mut best_scale = 0.0_f64;
    let mut items = work.buffer();
    let mut trial = work.buffer();
    let mut best = work.buffer();

    const SEARCH_STEPS: usize = 24;
    for step in 0..SEARCH_STEPS {
        if best_scale == hard_upper {
            break;
        }
        work.step()?;
        let scale = match step {
            0 => hard_upper,
            1 if best_scale == 0.0 => upper.min((1.0 - guard).max(0.5) * 0.5),
            _ => best_scale + (upper - best_scale) * 0.5,
        };
        if scale <= best_scale || (scale == upper && step != 0) {
            continue;
        }
        if attempt(islands, params, scale, &mut items, &mut trial, work)? {
            std::mem::swap(&mut best, &mut trial);
            best_scale = scale;
        } else if scale < upper {
            upper = scale;
        }
    }
    if best.is_empty() {
        return Ok(None);
    }
    verify(&best, resolution, padding_px, work)?;
    Ok(Some(best))
}

fn attempt(
    islands: &[Island],
    params: ShelfParams,
    scale: f64,
    items: &mut Buffer<'_, Item>,
    trial: &mut Buffer<'_, Placement>,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    let resolution = params.resolution;
    let content = f64::from(resolution - params.padding);
    let atlas_area = u64::from(resolution) * u64::from(resolution);
    let mut total_area = 0u64;
    items.clear();
    items.reserve(islands.len())?;
    for (index, island) in islands.iter().enumerate() {
        work.step()?;
        let extent = island
            .extent_shifted(params.ref_exp2)
            .map(|length| length / params.largest * scale);
        let [raw_w, raw_h] = extent.map(|length| {
            (length + params.guard).ceil().max(1.0).min(content) as u32 + params.padding
        });
        let rotated = raw_h > raw_w;
        let (width, height) = if rotated {
            (raw_h, raw_w)
        } else {
            (raw_w, raw_h)
        };
        let area = u64::from(width) * u64::from(height);
        if area > atlas_area - total_area {
            return Ok(false);
        }
        total_area += area;
        items.push(Item {
            index,
            extent,
            width,
            height,
            rotated,
        })?;
    }
    work.sort(items, |a, b| {
        (Reverse(a.height), Reverse(a.width), a.index).cmp(&(
            Reverse(b.height),
            Reverse(b.width),
            b.index,
        ))
    })?;
    trial.clear();
    trial.reserve(items.len())?;
    for _ in 0..items.len() {
        work.step()?;
        trial.push(Placement::default())?;
    }
    let mut cursor_x = 0u32;
    let mut cursor_y = 0u32;
    let mut shelf_height = 0u32;
    for item in items.iter() {
        work.step()?;
        if item.width > resolution || item.height > resolution {
            return Ok(false);
        }
        if cursor_x + item.width > resolution {
            cursor_y = cursor_y.saturating_add(shelf_height);
            cursor_x = 0;
            shelf_height = 0;
        }
        if cursor_y + item.height > resolution {
            return Ok(false);
        }
        trial[item.index] = Placement {
            rect: Rect {
                x: cursor_x,
                y: cursor_y,
                width: item.width,
                height: item.height,
            },
            rotated: item.rotated,
            extent_px: item.extent,
        };
        cursor_x += item.width;
        shelf_height = shelf_height.max(item.height);
    }
    Ok(true)
}

fn verify(
    placements: &[Placement],
    resolution: u32,
    padding_px: u32,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let min_dim = padding_px.saturating_mul(2);
    for placement in placements {
        work.step()?;
        let rect = placement.rect;
        if rect.right() > resolution
            || rect.bottom() > resolution
            || rect.width <= min_dim
            || rect.height <= min_dim
        {
            return Err(PostProcessError::invalid(
                "multiview shelf layout failed atlas bounds or padding verification",
            ));
        }
    }
    Ok(())
}
