use baozi_core::ortho_camera::{OrthoCamera, OrthoProjected, OrthoRecenter, OrthoViewport};

use crate::PostProcessError;

use super::budget::{Buffer, Work, exhausted};
use super::geometry::{Geometry, Triangle};
use super::material::Surface;
use super::sampling::{bilinear_taps, dimensions, rgba};
use super::{MultiviewViewInput, ProjectedViewImage};

const NONE: u32 = u32::MAX;
const BACKFACE: u32 = 1;

pub(super) struct View<'a> {
    pub input: &'a MultiviewViewInput,
    pub camera: OrthoCamera,
    size: [usize; 2],
    coverage: Buffer<'a, Sample>,
    planes: Buffer<'a, Option<Plane>>,
}

#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    placement: u32,
    triangle: u32,
}

impl Sample {
    const EMPTY: Self = Self {
        depth: f32::INFINITY,
        placement: NONE,
        triangle: NONE,
    };
}

impl<'a> View<'a> {
    pub fn rasterize(
        input: &'a MultiviewViewInput,
        geometry: &Geometry<'_>,
        surfaces: &[Surface<'_>],
        work: &'a Work<'_, '_>,
    ) -> Result<Self, PostProcessError> {
        let size @ [width, height] = dimensions(input.albedo());
        let camera = OrthoCamera::for_view(
            input.view(),
            OrthoViewport::new(0, 0, width, height),
            &geometry.basis,
            &geometry.center,
        );
        let pixels = width
            .checked_mul(height)
            .ok_or_else(|| exhausted("raster-pixel"))?;
        work.raster(pixels)?;
        let mut coverage = work.filled(pixels, Sample::EMPTY)?;
        let mut planes = work.filled(geometry.triangles.len(), None)?;
        for (id, &triangle) in geometry.triangles.iter().enumerate() {
            work.step()?;
            let draw = &geometry.draws[triangle.draw];
            let Some(normal) = triangle.preview_normal.filter(|_| draw.mode.occludes) else {
                continue;
            };
            let projected = project_triangle(&camera, &geometry.center, triangle);
            let Some(screen) = ScreenTriangle::new(projected) else {
                continue;
            };
            let backface = normal.dot(camera.toward()) < 0.0;
            let placement = u32::try_from(draw.placement).map_err(|_| exhausted("placement ID"))?;
            let surface = &surfaces[triangle.draw];
            let mask = surface.masked().then(|| surface.triangle(triangle));
            planes[id] = Plane::new(projected);
            screen.fragments(size, work, |x, y, weights, depth| {
                let stored = &mut coverage[y * width + x];
                let depth = surface_depth(depth);
                let previous = surface_depth(stored.depth);
                // Use the preview's depth quantization and its front-facing tie break.
                if (depth < previous
                    || depth == previous && !backface && stored.depth.to_bits() & BACKFACE != 0)
                    && mask.as_ref().is_none_or(|mask| mask.covered(weights))
                {
                    *stored = Sample {
                        depth: f32::from_bits(depth.to_bits() | u32::from(backface)),
                        placement,
                        triangle: id as u32,
                    };
                }
                Ok(())
            })?;
        }
        Ok(Self {
            input,
            camera,
            size,
            coverage,
            planes,
        })
    }

    pub fn visible(&self, triangle: usize, placement: usize, point: OrthoProjected) -> bool {
        let pixel = [point.x().floor() as i64, point.y().floor() as i64];
        self.covered_by(triangle, placement, pixel)
    }

    fn covered_by(&self, triangle: usize, placement: usize, [x, y]: [i64; 2]) -> bool {
        let [width, height] = self.size;
        if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
            return false;
        }
        let sample = self.coverage[y as usize * width + x as usize];
        if sample.placement == NONE || sample.placement as usize != placement {
            return false;
        }
        if sample.triangle as usize == triangle {
            return true;
        }
        // Evaluate the target plane at the tap center. Testing against the query depth
        // would need a slope-sized tolerance and could see through other faces of a mesh.
        let Some(plane) = self.planes[triangle] else {
            return false;
        };
        let expected = plane.at(x as f64 + 0.5, y as f64 + 0.5);
        let stored = f64::from(surface_depth(sample.depth));
        let epsilon = f64::from(f32::EPSILON) * 8.0 * stored.abs().max(expected.abs()).max(1.0);
        (expected - stored).abs() <= epsilon
    }

    pub fn sample<const N: usize>(
        &self,
        image: &ProjectedViewImage,
        triangle: usize,
        placement: usize,
        point: OrthoProjected,
        chroma_key: Option<u8>,
        convert: impl Fn([u8; 4]) -> [f64; N],
    ) -> Option<[f64; N]> {
        let dims = dimensions(image);
        let scale: [f64; 2] =
            std::array::from_fn(|axis| dims[axis] as f64 / self.size[axis] as f64);
        let position = [point.x() * scale[0], point.y() * scale[1]];
        let border = chroma_key.map(|tolerance| (rgba(image, 0), tolerance));
        let mut total = 0.0;
        let mut sum = [0.0; N];
        for ([x, y], weight) in bilinear_taps(position) {
            if weight == 0.0 || x < 0 || y < 0 || x as usize >= dims[0] || y as usize >= dims[1] {
                continue;
            }
            let tap = [x, y].map(|value| value as f64 + 0.5);
            let geometry_pixel =
                std::array::from_fn(|axis| (tap[axis] / scale[axis]).floor() as i64);
            if !self.covered_by(triangle, placement, geometry_pixel) {
                continue;
            }
            let pixel = rgba(image, y as usize * dims[0] + x as usize);
            if pixel[3] < 128
                || border.is_some_and(|(color, tolerance)| {
                    pixel[..3]
                        .iter()
                        .zip(color)
                        .all(|(&value, corner)| value.abs_diff(corner) <= tolerance)
                })
            {
                continue;
            }
            for (lane, value) in sum.iter_mut().zip(convert(pixel)) {
                *lane += weight * value;
            }
            total += weight;
        }
        (total > 0.0).then(|| sum.map(|sum| sum / total))
    }
}

fn project_triangle(
    camera: &OrthoCamera,
    center: &OrthoRecenter,
    triangle: Triangle,
) -> [OrthoProjected; 3] {
    triangle
        .world
        .map(|point| camera.project(center.position(point)))
}

fn surface_depth(depth: f32) -> f32 {
    let value = f32::from_bits(depth.to_bits() & !BACKFACE);
    if value == 0.0 { 0.0 } else { value }
}

#[derive(Clone, Copy)]
struct Plane {
    origin: OrthoProjected,
    slopes: [f64; 2],
}

impl Plane {
    fn new([a, b, c]: [OrthoProjected; 3]) -> Option<Self> {
        let x = [b.x() - a.x(), c.x() - a.x()];
        let y = [b.y() - a.y(), c.y() - a.y()];
        let z = [b.depth() - a.depth(), c.depth() - a.depth()];
        let det = x[0] * y[1] - y[0] * x[1];
        (det != 0.0).then(|| Self {
            origin: a,
            slopes: [
                (z[0] * y[1] - y[0] * z[1]) / det,
                (x[0] * z[1] - z[0] * x[1]) / det,
            ],
        })
    }

    fn at(self, x: f64, y: f64) -> f64 {
        self.origin.depth()
            + (x - self.origin.x()) * self.slopes[0]
            + (y - self.origin.y()) * self.slopes[1]
    }
}

pub(super) struct ScreenTriangle {
    points: [OrthoProjected; 3],
    edges: [Edge; 3],
    reverse: bool,
}

impl ScreenTriangle {
    pub fn new(mut points: [OrthoProjected; 3]) -> Option<Self> {
        let [a, b, c] = points;
        let area = (b.x() - a.x()) * (c.y() - a.y()) - (b.y() - a.y()) * (c.x() - a.x());
        if area == 0.0 || !area.is_finite() {
            return None;
        }
        let reverse = area < 0.0;
        if reverse {
            points.swap(1, 2);
        }
        let [a, b, c] = points;
        Some(Self {
            points,
            edges: [Edge::new(b, c), Edge::new(c, a), Edge::new(a, b)],
            reverse,
        })
    }

    pub fn fragments(
        &self,
        [width, height]: [usize; 2],
        work: &Work<'_, '_>,
        mut visit: impl FnMut(usize, usize, [f64; 3], f32) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        let [left, right] = pixel_range(self.points.map(OrthoProjected::x), width);
        let [top, bottom] = pixel_range(self.points.map(OrthoProjected::y), height);
        let [a, b, c] = self.points;
        for y in top..bottom {
            work.raster(right - left)?;
            for x in left..right {
                if (x - left) & 1023 == 1023 {
                    work.context.check_cancelled()?;
                }
                let edges = self
                    .edges
                    .map(|edge| edge.at(x as f64 + 0.5, y as f64 + 0.5));
                if !self
                    .edges
                    .iter()
                    .zip(edges)
                    .all(|(edge, distance)| edge.includes(distance))
                {
                    continue;
                }
                let reciprocal_sum = (edges[0] + edges[1] + edges[2]).recip();
                let mut w = edges.map(|distance| distance * reciprocal_sum);
                let depth = (w[0] * a.depth() + w[1] * b.depth() + w[2] * c.depth()) as f32;
                if self.reverse {
                    w.swap(1, 2);
                }
                visit(x, y, w, depth)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Edge {
    x: f64,
    y: f64,
    constant: f64,
    inclusive: bool,
}

impl Edge {
    fn new(a: OrthoProjected, b: OrthoProjected) -> Self {
        let dx = b.x() - a.x();
        let dy = b.y() - a.y();
        Self {
            x: -dy,
            y: dx,
            constant: a.x() * b.y() - b.x() * a.y(),
            // This is the preview rule for top and left edges in a downward pixel Y axis.
            inclusive: dy < 0.0 || (dy == 0.0 && dx > 0.0),
        }
    }

    fn at(self, x: f64, y: f64) -> f64 {
        self.x * x + self.y * y + self.constant
    }

    fn includes(self, distance: f64) -> bool {
        distance > 0.0 || (distance == 0.0 && self.inclusive)
    }
}

fn pixel_range([a, b, c]: [f64; 3], end: usize) -> [usize; 2] {
    [
        (a.min(b).min(c).floor() as usize).min(end),
        (a.max(b).max(c).ceil() as usize).min(end),
    ]
}
