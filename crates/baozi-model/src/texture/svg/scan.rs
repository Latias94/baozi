use std::ops::Range;

use crate::budget::{overflow, product};
use crate::error::ModelError;
use crate::texture::baked::rgba_srgb;

use super::paint::{Color, Paint, over, scale};
use super::scene::{Drawing, Scene};
use super::syntax::{Bounds, Point};
use super::{Resources, sort_factor};

const AA: usize = 4;
const SAMPLE_COUNT: usize = AA * AA;
const CHECK_INTERVAL: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Grid {
    width: usize,
    height: usize,
    sample_width: usize,
    sample_height: usize,
}

impl Grid {
    pub(super) fn new(width: u32, height: u32) -> Result<Self, ModelError> {
        let width = usize::try_from(width).map_err(|_| overflow())?;
        let height = usize::try_from(height).map_err(|_| overflow())?;
        Ok(Self {
            width,
            height,
            sample_width: product(width, AA)?,
            sample_height: product(height, AA)?,
        })
    }

    pub(super) fn size(self) -> Point {
        Point::new(self.width as f64, self.height as f64)
    }

    pub(super) fn clip(self, bounds: Bounds) -> Rect {
        Rect {
            x0: first_sample(bounds.min.x, self.sample_width),
            x1: first_sample(bounds.max.x, self.sample_width),
            y0: first_sample(bounds.min.y, self.sample_height),
            y1: first_sample(bounds.max.y, self.sample_height),
        }
    }

    fn x_span(self, left: f64, right: f64) -> Range<usize> {
        first_sample(left, self.sample_width)..first_sample(right, self.sample_width)
    }
}

/// Bounds in sample indices, clipped to the output, with exclusive upper ends.
#[derive(Clone, Copy, Default)]
pub(super) struct Rect {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

impl Rect {
    pub(super) fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub(super) fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(other.x0),
            x1: self.x1.max(other.x1),
            y0: self.y0.min(other.y0),
            y1: self.y1.max(other.y1),
        }
    }

    fn contains_y(self, y: usize) -> bool {
        !self.is_empty() && self.y0 <= y && y < self.y1
    }
}

fn first_sample(coordinate: f64, limit: usize) -> usize {
    ((coordinate * AA as f64 - 0.5).ceil() as usize).min(limit)
}

fn sample_center(index: usize) -> f64 {
    (index as f64 + 0.5) / AA as f64
}

/// Composite complete subpixel scanlines in linear light. Keep one scanline
/// per active opacity group, so 4x4 coverage never needs a supersampled image.
pub(super) fn render(
    scene: &Scene<'_>,
    grid: Grid,
    background: Color,
    pixels: &mut [[u8; 4]],
    resources: &mut Resources<'_, '_>,
) -> Result<(), ModelError> {
    if scene.nodes[0].bounds.is_empty() {
        resources.bake(pixels.len())?;
        let pixel = encode(background, 1.0);
        for chunk in pixels.chunks_mut(CHECK_INTERVAL) {
            resources.control.check()?;
            chunk.fill(pixel);
        }
        return Ok(());
    }

    // Bill sample initialization, accumulation and output conversion up front.
    resources.bake(product(pixels.len(), 2 * SAMPLE_COUNT + 4)?)?;
    let rows = resources.texture_buffer(product(grid.sample_width, scene.layers)?, [0.0; 4])?;
    let mut accumulation = resources.texture_buffer(grid.width, [0.0; 4])?;
    let mut crossings = Vec::new();
    let max_edges = scene
        .drawings
        .iter()
        .map(|drawing| drawing.outline.edges.len())
        .max()
        .unwrap_or(0);
    resources.reserve(&mut crossings, max_edges)?;
    let mut renderer = Renderer {
        scene,
        grid,
        rows,
        crossings,
        resources,
    };

    for (y, output) in pixels.chunks_exact_mut(grid.width).enumerate() {
        renderer.resources.control.check()?;
        accumulation.fill([0.0; 4]);
        for sub_y in 0..AA {
            for chunk in renderer.rows[..grid.sample_width].chunks_mut(CHECK_INTERVAL) {
                renderer.resources.control.check()?;
                chunk.fill(background);
            }
            renderer.node(0, y * AA + sub_y, 0)?;
            for (index, (sum, samples)) in accumulation
                .iter_mut()
                .zip(renderer.rows[..grid.sample_width].as_chunks::<AA>().0)
                .enumerate()
            {
                if index.is_multiple_of(CHECK_INTERVAL) {
                    renderer.resources.control.check()?;
                }
                for sample in samples {
                    for channel in 0..4 {
                        sum[channel] += sample[channel];
                    }
                }
            }
        }
        for (index, (pixel, sum)) in output.iter_mut().zip(&accumulation).enumerate() {
            if index.is_multiple_of(CHECK_INTERVAL) {
                renderer.resources.control.check()?;
            }
            *pixel = encode(*sum, SAMPLE_COUNT as f32);
        }
    }
    Ok(())
}

fn encode(color: Color, samples: f32) -> [u8; 4] {
    if color[3] <= 0.0 {
        return [0; 4];
    }
    rgba_srgb([
        color[0] / color[3],
        color[1] / color[3],
        color[2] / color[3],
        color[3] / samples,
    ])
}

#[derive(Clone, Copy)]
struct Crossing {
    x: f64,
    winding: i64,
}

struct Renderer<'scene, 'text, 'resources, 'ledger, 'control> {
    scene: &'scene Scene<'text>,
    grid: Grid,
    rows: Vec<Color>,
    crossings: Vec<Crossing>,
    resources: &'resources mut Resources<'ledger, 'control>,
}

impl Renderer<'_, '_, '_, '_, '_> {
    fn node(&mut self, index: usize, y: usize, parent_layer: usize) -> Result<(), ModelError> {
        self.resources.bake(1)?;
        let scene = self.scene;
        let node = &scene.nodes[index];
        if !node.bounds.contains_y(y) {
            return Ok(());
        }
        self.resources.control.check()?;
        let isolated = node.opacity < 1.0;
        let layer = parent_layer + usize::from(isolated);
        if isolated {
            let span = node.bounds.x0..node.bounds.x1;
            self.resources.bake(product(span.len(), 2)?)?;
            let offset = layer * self.grid.sample_width;
            for chunk in
                self.rows[offset + span.start..offset + span.end].chunks_mut(CHECK_INTERVAL)
            {
                self.resources.control.check()?;
                chunk.fill([0.0; 4]);
            }
        }

        for drawing in node.drawings.clone() {
            self.drawing(&scene.drawings[drawing], y, layer)?;
        }
        let mut child = index + 1;
        while child < node.end {
            self.node(child, y, layer)?;
            child = scene.nodes[child].end;
        }

        if isolated {
            let offset = layer * self.grid.sample_width;
            let parent_offset = parent_layer * self.grid.sample_width;
            let (parents, current) = self.rows.split_at_mut(offset);
            let source = &current[node.bounds.x0..node.bounds.x1];
            let destination =
                &mut parents[parent_offset + node.bounds.x0..parent_offset + node.bounds.x1];
            for (src, dst) in source
                .chunks(CHECK_INTERVAL)
                .zip(destination.chunks_mut(CHECK_INTERVAL))
            {
                self.resources.control.check()?;
                for (&src, dst) in src.iter().zip(dst) {
                    over(dst, scale(src, node.opacity));
                }
            }
        }
        Ok(())
    }

    fn drawing(&mut self, drawing: &Drawing, y: usize, layer: usize) -> Result<(), ModelError> {
        if !drawing.bounds.contains_y(y) {
            return Ok(());
        }
        let y = sample_center(y);
        // Intersection work is proportional to edges per active scanline;
        // only covered spans subsequently perform per-sample paint work.
        self.resources.bake(drawing.outline.edges.len())?;
        self.crossings.clear();
        for (index, edge) in drawing.outline.edges.iter().enumerate() {
            if index.is_multiple_of(CHECK_INTERVAL) {
                self.resources.control.check()?;
            }
            if let Some(x) = edge.crossing(y) {
                self.crossings.push(Crossing {
                    x,
                    winding: edge.winding,
                });
            }
        }
        self.resources.bake(product(
            self.crossings.len(),
            sort_factor(self.crossings.len()) + 1,
        )?)?;
        self.crossings.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        self.resources.control.check()?;
        let mut winding = 0;
        let mut left = 0.0;
        for index in 0..self.crossings.len() {
            if index.is_multiple_of(CHECK_INTERVAL) {
                self.resources.control.check()?;
            }
            let crossing = self.crossings[index];
            let was_inside = drawing.rule.contains(winding);
            winding += crossing.winding;
            let inside = drawing.rule.contains(winding);
            if !was_inside && inside {
                left = crossing.x;
            } else if was_inside && !inside {
                let span = self.grid.x_span(left, crossing.x);
                let span = span.start.max(drawing.bounds.x0)..span.end.min(drawing.bounds.x1);
                self.span(&drawing.paint, span, y, layer)?;
            }
        }
        Ok(())
    }

    fn span(
        &mut self,
        paint: &Paint,
        span: Range<usize>,
        y: f64,
        layer: usize,
    ) -> Result<(), ModelError> {
        if span.is_empty() {
            return Ok(());
        }
        let cost = match paint {
            Paint::None => return Ok(()),
            Paint::Solid(_) => 1,
            Paint::Gradient(gradient) => gradient.cost(&self.scene.gradients),
        };
        self.resources.bake(product(span.len(), cost)?)?;
        let offset = layer * self.grid.sample_width;
        let destination = &mut self.rows[offset + span.start..offset + span.end];
        for (chunk, samples) in destination.chunks_mut(CHECK_INTERVAL).enumerate() {
            self.resources.control.check()?;
            match paint {
                Paint::None => (),
                Paint::Solid(color) if color[3] == 1.0 => samples.fill(*color),
                Paint::Solid(color) => {
                    for sample in samples {
                        over(sample, *color);
                    }
                }
                Paint::Gradient(gradient) => {
                    let start = span.start + chunk * CHECK_INTERVAL;
                    for (index, sample) in samples.iter_mut().enumerate() {
                        let point = Point::new(sample_center(start + index), y);
                        over(sample, gradient.sample(point, &self.scene.gradients));
                    }
                }
            }
        }
        Ok(())
    }
}
