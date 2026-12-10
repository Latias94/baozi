use baozi_core::{BlendMode, CancellationToken, ColorInterpretation, Vec3};

use crate::{check_cancelled, checkpoint};

use super::albedo::AlbedoTriangle;
use super::budget::reserve;
use super::camera::{Basis, Camera, Projected, Rect, Viewports};
use super::contact::ContactPaint;
use super::geometry::{Geometry, Triangle};
use super::scene::Recenter;
use super::shaded::{MaterialFragment, Studio};
use super::shading::{Painter, Shading};
use super::ssao;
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
    mode: PreviewMode,
    transparency: Option<Transparency>,
    section_mask: Vec<bool>,
    unlit: Vec<bool>,
}

pub(super) struct DrawPanel<'a> {
    pub(super) camera: &'a Camera,
    pub(super) basis: &'a Basis,
    pub(super) center: &'a Recenter,
    pub(super) config: &'a PreviewConfig,
    pub(super) cancellation: Option<&'a CancellationToken>,
}

impl DrawPanel<'_> {
    fn studio(&self) -> Studio {
        Studio::new(self.basis, self.camera, self.config)
    }
}

impl Frame {
    pub(super) fn new(
        config: &PreviewConfig,
        pixels: usize,
        translucent: usize,
        has_caps: bool,
        views: &Viewports,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, PreviewError> {
        let mut rgba = Vec::new();
        let mut depth = Vec::new();
        reserve(&mut rgba, 4 * pixels)?;
        reserve(&mut depth, pixels)?;
        let mut unlit = Vec::new();
        let track_unlit = ssao::needs_unlit_mask(config, views);
        if track_unlit {
            reserve(&mut unlit, pixels)?;
        }
        let width = config.width as usize;
        let depth_only = config.mode == PreviewMode::Depth;
        for y in 0..config.height as usize {
            check_cancelled(cancellation)?;
            let background = if depth_only {
                [0; 3]
            } else {
                let t = y as f32 / config.height.saturating_sub(1).max(1) as f32;
                mix([22, 26, 34], [30, 36, 48], t)
            };
            for x in 0..width {
                checkpoint(cancellation, x)?;
                let rgb =
                    if !depth_only && (views.divider_x == Some(x) || views.divider_y == Some(y)) {
                        [0x36, 0x41, 0x54]
                    } else {
                        background
                    };
                rgba.extend([rgb[0], rgb[1], rgb[2], 255]);
            }
            depth.resize(depth.len() + width, f32::INFINITY);
            if track_unlit {
                unlit.resize(unlit.len() + width, false);
            }
        }
        let transparency = (translucent != 0)
            .then(|| Transparency::new(pixels, translucent, cancellation))
            .transpose()?;
        let mut section_mask = Vec::new();
        if has_caps {
            reserve(&mut section_mask, pixels)?;
            section_mask.resize(pixels, false);
        }
        Ok(Self {
            rgba,
            depth,
            width,
            mode: config.mode,
            transparency,
            section_mask,
            unlit,
        })
    }

    pub(super) fn depth_at(&self, x: usize, y: usize) -> f32 {
        surface_depth(self.depth[y * self.width + x])
    }

    pub(super) fn is_unlit(&self, x: usize, y: usize) -> bool {
        self.unlit.get(y * self.width + x) == Some(&true)
    }

    fn mark_unlit(&mut self, index: usize, unlit: bool) {
        if let Some(flag) = self.unlit.get_mut(index) {
            *flag = unlit;
        }
    }

    pub(super) fn visible_depth_at(&self, x: usize, y: usize) -> f32 {
        surface_depth(self.visible_sample(y * self.width + x))
    }

    fn visible_sample(&self, index: usize) -> f32 {
        self.transparency
            .as_ref()
            .and_then(|pass| pass.front_depth(index))
            .unwrap_or(self.depth[index])
    }

    pub(super) fn blend(&mut self, x: usize, y: usize, rgb: [u8; 3], alpha: f32) {
        let index = y * self.width + x;
        let old = std::array::from_fn(|channel| self.rgba[4 * index + channel]);
        self.paint(index, mix(old, rgb, alpha));
    }

    fn paint(&mut self, index: usize, rgb: [u8; 3]) {
        self.rgba[4 * index..4 * index + 3].copy_from_slice(&rgb);
    }

    pub(super) fn draw(
        &mut self,
        panel: &DrawPanel<'_>,
        geometry: &mut Geometry<'_>,
        projected: &mut Vec<Projected>,
    ) -> Result<(usize, usize), PreviewError> {
        projected.clear();
        for (index, vertex) in geometry.vertices.iter().enumerate() {
            checkpoint(panel.cancellation, index)?;
            projected.push(panel.camera.project(vertex.position));
        }
        if geometry.shaded.is_some() {
            return self.draw_shaded(panel, geometry, projected);
        }
        let shading = Shading::new(panel.config, panel.camera, panel.basis);
        let mut textured_triangles = 0;
        for index in 0..geometry.triangles.len() {
            checkpoint(panel.cancellation, index)?;
            let triangle = &geometry.triangles[index];
            if triangle.ghost {
                if geometry.ghost_alpha != Some(0.0) {
                    self.queue(index, triangle.indices.map(|vertex| projected[vertex]));
                }
            } else {
                textured_triangles += usize::from(
                    self.draw_plain(panel, geometry, projected, index, &shading, None)?,
                );
            }
        }
        Ok((
            textured_triangles,
            self.draw_sections(panel, geometry.caps.as_ref())?,
        ))
    }

    fn draw_plain(
        &mut self,
        panel: &DrawPanel<'_>,
        geometry: &mut Geometry<'_>,
        projected: &[Projected],
        index: usize,
        shading: &Shading,
        ghost_alpha: Option<f32>,
    ) -> Result<bool, PreviewError> {
        let triangle = &geometry.triangles[index];
        let points = triangle.indices.map(|vertex| projected[vertex]);
        let normals = triangle
            .indices
            .map(|vertex| geometry.vertices[vertex].normal);
        let albedo = geometry
            .albedo
            .as_mut()
            .map(|triangles| &mut triangles[index]);
        let Some(triangle) =
            RasterTriangle::new(points, normals, triangle, shading, albedo.as_deref())
        else {
            return Ok(false);
        };
        let contact = geometry.contact.as_ref().map(|paints| paints[index]);
        let sampled = self.draw_triangle(
            panel.camera.viewport(),
            &triangle,
            contact,
            ghost_alpha,
            panel.cancellation,
        )?;
        Ok(sampled && albedo.is_some_and(AlbedoTriangle::record_sample))
    }

    fn draw_triangle(
        &mut self,
        rect: Rect,
        triangle: &RasterTriangle<'_>,
        contact: Option<ContactPaint>,
        ghost_alpha: Option<f32>,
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
                if let Some(opacity) = ghost_alpha {
                    let rgb = ColorInterpretation::srgb_to_linear_rgb(
                        rgb.map(|lane| f32::from(lane) / 255.0),
                    );
                    self.blend_translucent(
                        index,
                        (fragment.depth, triangle.backface),
                        MaterialFragment {
                            rgb,
                            opacity,
                            reflected_fraction: 1.0,
                            unlit: false,
                        },
                        BlendMode::Alpha,
                    );
                } else {
                    self.depth[index] = with_facing(fragment.depth, triangle.backface);
                    self.paint(
                        index,
                        contact.map_or(rgb, |contact| contact.color(fragment.x, fragment.y, rgb)),
                    );
                }
            }
        })?;
        Ok(sampled)
    }

    pub(super) fn report_panel(
        &mut self,
        view: PreviewView,
        panel: &DrawPanel<'_>,
    ) -> Result<PanelReport, PreviewError> {
        let camera = panel.camera;
        let cancellation = panel.cancellation;
        let rect = camera.viewport();
        let mut covered_pixels = 0;
        let mut backfacing_pixels = 0;
        let depth_range =
            (self.mode == PreviewMode::Depth).then(|| camera.depth_range(panel.center));
        let outline = match self.mode {
            PreviewMode::Clay | PreviewMode::Meshlets | PreviewMode::Albedo => {
                Some(([15, 19, 27], 0.21))
            }
            PreviewMode::EdgeHighlight => Some(([255, 190, 84], 0.9)),
            _ => None,
        };
        let discontinuity = (0.06 + 2.0 / camera.scale()) as f32;
        for y in rect.y()..rect.bottom() {
            check_cancelled(cancellation)?;
            for x in rect.x()..rect.right() {
                checkpoint(cancellation, x)?;
                let index = y * self.width + x;
                let sample = self.visible_sample(index);
                let depth = surface_depth(sample);
                if depth.is_finite() {
                    covered_pixels += 1;
                    backfacing_pixels += (sample.to_bits() & BACKFACE) as usize;
                    if let Some(range) = depth_range {
                        self.paint(index, [depth_gray(depth, range); 3]);
                    } else if let Some((color, opacity)) = outline {
                        let surface = self.depth_at(x, y);
                        if surface.is_finite()
                            && self.at_discontinuity(rect, x, y, surface, discontinuity)
                        {
                            self.blend(x, y, color, opacity);
                        }
                    }
                }
            }
        }
        Ok(PanelReport {
            view,
            label: super::overlay::panel_label(view)?,
            x: rect.x() as u32,
            y: rect.y() as u32,
            width: rect.width() as u32,
            height: rect.height() as u32,
            covered_pixels,
            backfacing_pixels,
        })
    }

    fn at_discontinuity(&self, rect: Rect, x: usize, y: usize, depth: f32, tolerance: f32) -> bool {
        x == rect.x()
            || x + 1 == rect.right()
            || y == rect.y()
            || y + 1 == rect.bottom()
            || self.depth_at(x - 1, y) > depth + tolerance
            || self.depth_at(x + 1, y) > depth + tolerance
            || self.depth_at(x, y - 1) > depth + tolerance
            || self.depth_at(x, y + 1) > depth + tolerance
    }
}

fn depth_gray(depth: f32, [near, far]: [f64; 2]) -> u8 {
    let span = far - near;
    if span <= 0.0 || !span.is_finite() {
        return 255;
    }
    let t = ((far - f64::from(depth)) / span).clamp(0.0, 1.0);
    (40.0 + 215.0 * t).round().clamp(40.0, 255.0) as u8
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
        let area = (b.x() - a.x()) * (c.y() - a.y()) - (b.y() - a.y()) * (c.x() - a.x());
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
        let [left, right] = pixel_range(self.points.map(|p| p.x()), rect.x(), rect.right());
        let [top, bottom] = pixel_range(self.points.map(|p| p.y()), rect.y(), rect.bottom());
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
                let depth = (weights[0] * a.depth()
                    + weights[1] * b.depth()
                    + weights[2] * c.depth()) as f32;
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
        let dx = b.x() - a.x();
        let dy = b.y() - a.y();
        Self {
            x: -dy,
            y: dx,
            constant: a.x() * b.y() - b.x() * a.y(),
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

#[cfg(test)]
#[path = "../../tests/m10_preview/depth_unit.rs"]
mod depth_tests;
