use baozi_core::{CancellationToken, Vec3};

use crate::{check_cancelled, checkpoint};

use super::albedo::AlbedoTriangle;
use super::budget::reserve;
use super::camera::{Basis, Camera, Projected, Rect, Viewports};
use super::contact::ContactPaint;
use super::geometry::{Geometry, Triangle};
use super::shaded::Studio;
use super::shading::{Painter, Shading};
use super::{PanelReport, PreviewConfig, PreviewError, PreviewMode, PreviewView};

mod shaded;

pub(super) use shaded::Transparency;

// Store facing in the least significant mantissa bit. Keeping signed, camera-relative
// depths preserves the precision of thin surfaces near the recentering origin.
const BACKFACE: u32 = 1;

pub(super) struct Frame {
    pub(super) rgba: Vec<u8>,
    depth: Vec<f32>,
    width: usize,
    transparency: Option<Transparency>,
}

impl Frame {
    pub(super) fn new(
        config: &PreviewConfig,
        pixels: usize,
        translucent: usize,
        views: &Viewports,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, PreviewError> {
        let mut rgba = Vec::new();
        let mut depth = Vec::new();
        reserve(&mut rgba, 4 * pixels)?;
        reserve(&mut depth, pixels)?;
        let width = config.width as usize;
        for y in 0..config.height as usize {
            check_cancelled(cancellation)?;
            let t = y as f32 / config.height.saturating_sub(1).max(1) as f32;
            let background = mix([22, 26, 34], [30, 36, 48], t);
            for x in 0..width {
                checkpoint(cancellation, x)?;
                let rgb = if views.divider_x == Some(x) || views.divider_y == Some(y) {
                    [0x36, 0x41, 0x54]
                } else {
                    background
                };
                rgba.extend([rgb[0], rgb[1], rgb[2], 255]);
            }
            depth.resize(depth.len() + width, f32::INFINITY);
        }
        let transparency = (translucent != 0)
            .then(|| Transparency::new(pixels, translucent, cancellation))
            .transpose()?;
        Ok(Self {
            rgba,
            depth,
            width,
            transparency,
        })
    }

    pub(super) fn depth_at(&self, x: usize, y: usize) -> f32 {
        surface_depth(self.depth[y * self.width + x])
    }

    pub(super) fn blend(&mut self, x: usize, y: usize, rgb: [u8; 3], alpha: f32) {
        let index = y * self.width + x;
        let old = std::array::from_fn(|channel| self.rgba[4 * index + channel]);
        self.paint(index, mix(old, rgb, alpha));
    }

    pub(super) fn modulate(&mut self, x: usize, y: usize, factor: f64) {
        let start = 4 * (y * self.width + x);
        for channel in &mut self.rgba[start..start + 3] {
            *channel = (f64::from(*channel) * factor).round() as u8;
        }
    }

    fn paint(&mut self, index: usize, rgb: [u8; 3]) {
        self.rgba[4 * index..4 * index + 3].copy_from_slice(&rgb);
    }

    pub(super) fn draw(
        &mut self,
        camera: &Camera,
        basis: &Basis,
        config: &PreviewConfig,
        geometry: &mut Geometry<'_>,
        projected: &mut Vec<Projected>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<usize, PreviewError> {
        projected.clear();
        for (index, vertex) in geometry.vertices.iter().enumerate() {
            checkpoint(cancellation, index)?;
            projected.push(camera.project(vertex.position));
        }
        if let Some(shaded) = &mut geometry.shaded {
            let studio = Studio::new(basis, camera, config.highlight_backfaces);
            return self.draw_shaded(
                camera,
                &studio,
                &geometry.triangles,
                shaded,
                projected,
                cancellation,
            );
        }
        let shading = Shading::new(config, camera, basis);
        let mut textured_triangles = 0;
        for (index, triangle) in geometry.triangles.iter().enumerate() {
            checkpoint(cancellation, index)?;
            let points = triangle.indices.map(|vertex| projected[vertex]);
            let normals = triangle
                .indices
                .map(|vertex| geometry.vertices[vertex].normal);
            let albedo = geometry
                .albedo
                .as_mut()
                .map(|triangles| &mut triangles[index]);
            if let Some(triangle) =
                RasterTriangle::new(points, normals, triangle, &shading, albedo.as_deref())
            {
                let contact = geometry.contact.as_ref().map(|paints| paints[index]);
                let sampled = self.draw_triangle(camera.rect, &triangle, contact, cancellation)?;
                if sampled && let Some(albedo) = albedo {
                    textured_triangles += usize::from(albedo.record_sample());
                }
            }
        }
        Ok(textured_triangles)
    }

    fn draw_triangle(
        &mut self,
        rect: Rect,
        triangle: &RasterTriangle<'_>,
        contact: Option<ContactPaint>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, PreviewError> {
        let mut sampled = false;
        triangle.screen.fragments(rect, cancellation, |fragment| {
            let index = fragment.y * self.width + fragment.x;
            if closer(fragment.depth, triangle.backface, self.depth[index])
                && let Some(rgb) =
                    triangle
                        .painter
                        .color(fragment.weights, fragment.edges, &mut sampled)
            {
                self.depth[index] = with_facing(fragment.depth, triangle.backface);
                self.paint(
                    index,
                    contact.map_or(rgb, |contact| contact.color(fragment.x, fragment.y, rgb)),
                );
            }
        })?;
        Ok(sampled)
    }

    pub(super) fn report_panel(
        &mut self,
        view: PreviewView,
        camera: &Camera,
        mode: PreviewMode,
        cancellation: Option<&CancellationToken>,
    ) -> Result<PanelReport, PreviewError> {
        let rect = camera.rect;
        let mut covered_pixels = 0;
        let mut backfacing_pixels = 0;
        let draw_silhouettes = matches!(
            mode,
            PreviewMode::Clay | PreviewMode::Meshlets | PreviewMode::Albedo
        );
        let discontinuity = (0.06 + 2.0 / camera.scale) as f32;
        for y in rect.y..rect.bottom() {
            check_cancelled(cancellation)?;
            for x in rect.x..rect.right() {
                checkpoint(cancellation, x)?;
                let sample = self.depth[y * self.width + x];
                let depth = surface_depth(sample);
                if depth.is_finite() {
                    covered_pixels += 1;
                    backfacing_pixels += (sample.to_bits() & BACKFACE) as usize;
                    if draw_silhouettes && self.at_discontinuity(rect, x, y, depth, discontinuity) {
                        self.blend(x, y, [15, 19, 27], 0.21);
                    }
                }
            }
        }
        Ok(PanelReport {
            view,
            label: view.label(),
            x: rect.x as u32,
            y: rect.y as u32,
            width: rect.width as u32,
            height: rect.height as u32,
            covered_pixels,
            backfacing_pixels,
        })
    }

    fn at_discontinuity(&self, rect: Rect, x: usize, y: usize, depth: f32, tolerance: f32) -> bool {
        x == rect.x
            || x + 1 == rect.right()
            || y == rect.y
            || y + 1 == rect.bottom()
            || self.depth_at(x - 1, y) > depth + tolerance
            || self.depth_at(x + 1, y) > depth + tolerance
            || self.depth_at(x, y - 1) > depth + tolerance
            || self.depth_at(x, y + 1) > depth + tolerance
    }
}

fn surface_depth(sample: f32) -> f32 {
    let depth = f32::from_bits(sample.to_bits() & !BACKFACE);
    if depth == 0.0 { 0.0 } else { depth }
}

fn closer(depth: f32, backface: bool, stored: f32) -> bool {
    match depth.total_cmp(&surface_depth(stored)) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Equal => !backface && (stored.to_bits() & BACKFACE) != 0,
        std::cmp::Ordering::Greater => false,
    }
}

fn with_facing(depth: f32, backface: bool) -> f32 {
    f32::from_bits(depth.to_bits() | u32::from(backface))
}

struct RasterTriangle<'a> {
    screen: ScreenTriangle,
    backface: bool,
    painter: Painter<'a>,
}

impl<'a> RasterTriangle<'a> {
    fn new(
        points: [Projected; 3],
        mut normals: [Vec3; 3],
        triangle: &Triangle,
        shading: &'a Shading,
        albedo: Option<&'a AlbedoTriangle<'a>>,
    ) -> Option<Self> {
        let screen = ScreenTriangle::new(points)?;
        if screen.reverse {
            normals.swap(1, 2);
        }
        let backface = triangle.normal.dot(shading.toward) < 0.0;
        let painter = shading.painter(
            triangle,
            normals,
            backface,
            albedo.map(|triangle| (triangle, screen.reverse)),
            || screen.edges.map(|edge| edge.x.hypot(edge.y).recip()),
        );
        Some(Self {
            screen,
            backface,
            painter,
        })
    }
}

struct Fragment {
    x: usize,
    y: usize,
    depth: f32,
    weights: [f64; 3],
    edges: [f64; 3],
}

struct ScreenTriangle {
    points: [Projected; 3],
    edges: [Edge; 3],
    reverse: bool,
}

impl ScreenTriangle {
    fn new(mut points: [Projected; 3]) -> Option<Self> {
        let [a, b, c] = points;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area == 0.0 {
            return None;
        }
        let reverse = area < 0.0;
        if reverse {
            points.swap(1, 2);
        }
        let [a, b, c] = points;
        let edges = [Edge::new(b, c), Edge::new(c, a), Edge::new(a, b)];
        Some(Self {
            points,
            edges,
            reverse,
        })
    }

    fn fragments(
        &self,
        rect: Rect,
        cancellation: Option<&CancellationToken>,
        mut visit: impl FnMut(Fragment),
    ) -> Result<(), PreviewError> {
        let [left, right] = pixel_range(self.points.map(|p| p.x), rect.x, rect.right());
        let [top, bottom] = pixel_range(self.points.map(|p| p.y), rect.y, rect.bottom());
        let [a, b, c] = self.points;
        for y in top..bottom {
            check_cancelled(cancellation)?;
            for x in left..right {
                if (x - left) & 1023 == 1023 {
                    check_cancelled(cancellation)?;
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
                // Normalize edge distances to keep depth within the vertices' depth range.
                let reciprocal_sum = (edges[0] + edges[1] + edges[2]).recip();
                let weights = edges.map(|distance| distance * reciprocal_sum);
                let depth =
                    (weights[0] * a.depth + weights[1] * b.depth + weights[2] * c.depth) as f32;
                visit(Fragment {
                    x,
                    y,
                    depth: surface_depth(depth),
                    weights,
                    edges,
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Edge {
    x: f64,
    y: f64,
    constant: f64,
    inclusive: bool,
}

impl Edge {
    pub(super) fn new(a: Projected, b: Projected) -> Self {
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        Self {
            x: -dy,
            y: dx,
            constant: a.x * b.y - b.x * a.y,
            // With screen Y pointing down, shared edges belong to the top or left face.
            inclusive: dy < 0.0 || (dy == 0.0 && dx > 0.0),
        }
    }

    pub(super) fn at(self, x: f64, y: f64) -> f64 {
        self.x * x + self.y * y + self.constant
    }

    pub(super) fn includes(self, distance: f64) -> bool {
        distance > 0.0 || (distance == 0.0 && self.inclusive)
    }
}

pub(super) fn pixel_range([a, b, c]: [f64; 3], start: usize, end: usize) -> [usize; 2] {
    [
        (a.min(b).min(c).floor() as usize).clamp(start, end),
        (a.max(b).max(c).ceil() as usize).clamp(start, end),
    ]
}

pub(super) fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|channel| {
        let a = f32::from(a[channel]);
        (a + (f32::from(b[channel]) - a) * t).round() as u8
    })
}
