use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::mem::size_of;

use baozi_core::{BlendMode, CancellationToken, ColorInterpretation};

use crate::{EvalError, check_cancelled, checkpoint};

use super::super::PreviewMode;
use super::super::section::Sections;
use super::super::shaded::{MaterialFragment, ShadedTriangle, Studio};
use super::{
    DrawPanel, Frame, Geometry, PreviewError, Projected, Rect, ScreenTriangle, Shading, Triangle,
    closer, reserve, with_facing,
};

pub(in crate::preview) struct Transparency {
    order: BinaryHeap<TransparentTriangle>,
    linear: Vec<LinearPixel>,
}

struct LinearPixel {
    rgb: [f32; 3],
    front_translucent: f32,
}

impl Transparency {
    pub(super) fn front_depth(&self, index: usize) -> Option<f32> {
        let depth = self.linear[index].front_translucent;
        depth.is_finite().then_some(depth)
    }

    pub(in crate::preview) fn bytes(pixels: usize, triangles: usize) -> Option<usize> {
        if triangles == 0 {
            return Some(0);
        }
        pixels
            .checked_mul(size_of::<LinearPixel>())?
            .checked_add(triangles.checked_mul(size_of::<TransparentTriangle>())?)
    }

    pub(super) fn new(
        pixels: usize,
        triangles: usize,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Self, PreviewError> {
        let mut order = BinaryHeap::new();
        order
            .try_reserve_exact(triangles)
            .map_err(EvalError::from)?;
        let mut linear = Vec::new();
        reserve(&mut linear, pixels)?;
        for index in 0..pixels {
            if index & 1023 == 0 {
                check_cancelled(cancellation)?;
            }
            linear.push(LinearPixel {
                rgb: [0.0; 3],
                front_translucent: f32::INFINITY,
            });
        }
        Ok(Self { order, linear })
    }
}

struct TransparentTriangle {
    index: usize,
    depth: f64,
}

impl Ord for TransparentTriangle {
    fn cmp(&self, other: &Self) -> Ordering {
        self.depth
            .total_cmp(&other.depth)
            .then_with(|| other.index.cmp(&self.index))
    }
}

impl PartialOrd for TransparentTriangle {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for TransparentTriangle {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for TransparentTriangle {}

enum Resolve {
    Legacy,
    Opaque,
    Context,
}

impl Frame {
    pub(in crate::preview) fn modulate(&mut self, x: usize, y: usize, factor: f64) {
        let index = y * self.width + x;
        let rgb = if self.mode == PreviewMode::Shaded
            && let Some(pass) = &mut self.transparency
            && !pass.order.is_empty()
            && self.depth[index].is_finite()
        {
            // SSAO runs between the opaque pass and the queued translucent pass.
            let rgb = &mut pass.linear[index].rgb;
            *rgb = rgb.map(|channel| (f64::from(channel) * factor) as f32);
            encode_rgb(*rgb)
        } else {
            std::array::from_fn(|channel| {
                (f64::from(self.rgba[4 * index + channel]) * factor).round() as u8
            })
        };
        self.paint(index, rgb);
    }

    pub(super) fn queue(&mut self, index: usize, points: [Projected; 3]) {
        let depth = points.into_iter().map(Projected::depth).sum::<f64>() / 3.0 + 0.0;
        self.transparency
            .as_mut()
            .expect("translucent triangles require admission")
            .order
            .push(TransparentTriangle { index, depth });
    }

    fn pop_translucent(&mut self) -> Option<usize> {
        self.transparency
            .as_mut()?
            .order
            .pop()
            .map(|entry| entry.index)
    }

    pub(super) fn draw_shaded(
        &mut self,
        panel: &DrawPanel<'_>,
        geometry: &mut Geometry<'_>,
        projected: &[Projected],
    ) -> Result<(usize, usize), PreviewError> {
        let studio = panel.studio();
        let triangles = &geometry.triangles;
        let materials = geometry
            .shaded
            .as_mut()
            .expect("shaded geometry has materials");
        let mut textured_triangles = 0;
        for (index, (triangle, material)) in triangles.iter().zip(&mut *materials).enumerate() {
            if index & 1023 == 0 {
                check_cancelled(panel.cancellation)?;
            }
            if triangle.ghost && geometry.ghost_alpha == Some(0.0) {
                continue;
            }
            let points = triangle.indices.map(|vertex| projected[vertex]);
            if triangle.ghost || material.blend_mode().is_some() {
                self.queue(index, points);
            } else if let Some(screen) = ScreenTriangle::new(points) {
                let draw = MaterialDraw::new(screen, &studio, material, triangle);
                textured_triangles += usize::from(self.draw_material(
                    draw,
                    panel.camera.viewport(),
                    None,
                    panel.cancellation,
                )?);
            }
        }
        let section_pixels = self.draw_sections(panel, geometry.caps.as_ref())?;
        let resolve = if geometry.ghost_alpha.is_some() {
            // Resolve the focused opaque layer for SSAO before compositing context.
            Resolve::Opaque
        } else {
            textured_triangles +=
                self.draw_material_queue(panel, &studio, geometry, projected, None)?;
            Resolve::Legacy
        };
        self.finish_transparency(panel.camera.viewport(), resolve, panel.cancellation)?;
        Ok((textured_triangles, section_pixels))
    }

    pub(super) fn draw_sections(
        &mut self,
        panel: &DrawPanel<'_>,
        sections: Option<&Sections>,
    ) -> Result<usize, PreviewError> {
        let Some(sections) = sections else {
            return Ok(0);
        };
        let mut count = 0;
        sections.rasterize(
            panel.camera,
            panel.center,
            panel.cancellation,
            |x, y, depth, rgb| {
                let index = y * self.width + x;
                if !closer(depth, false, self.depth[index]) {
                    return;
                }
                self.depth[index] = super::surface_depth(depth);
                self.mark_unlit(index, false);
                if self.mode == PreviewMode::Shaded
                    && let Some(pass) = &mut self.transparency
                {
                    pass.linear[index].rgb = ColorInterpretation::srgb_to_linear_rgb(
                        rgb.map(|channel| f32::from(channel) / 255.0),
                    );
                } else {
                    self.paint(index, rgb);
                }
                count += usize::from(!std::mem::replace(&mut self.section_mask[index], true));
            },
        )?;
        Ok(count)
    }

    pub(in crate::preview) fn draw_context(
        &mut self,
        panel: &DrawPanel<'_>,
        geometry: &mut Geometry<'_>,
        projected: &[Projected],
    ) -> Result<usize, PreviewError> {
        let Some(alpha) = geometry.ghost_alpha.filter(|_| {
            self.transparency
                .as_ref()
                .is_some_and(|pass| !pass.order.is_empty())
        }) else {
            return Ok(0);
        };
        let textured = if geometry.shaded.is_some() {
            self.draw_material_queue(panel, &panel.studio(), geometry, projected, Some(alpha))?
        } else {
            let shading = Shading::new(panel.config, panel.camera, panel.basis);
            let mut textured = 0;
            while let Some(index) = self.pop_translucent() {
                check_cancelled(panel.cancellation)?;
                textured += usize::from(self.draw_plain(
                    panel,
                    geometry,
                    projected,
                    index,
                    &shading,
                    Some(alpha),
                )?);
            }
            textured
        };
        self.finish_transparency(
            panel.camera.viewport(),
            Resolve::Context,
            panel.cancellation,
        )?;
        Ok(textured)
    }

    fn draw_material_queue(
        &mut self,
        panel: &DrawPanel<'_>,
        studio: &Studio,
        geometry: &mut Geometry<'_>,
        projected: &[Projected],
        context_alpha: Option<f32>,
    ) -> Result<usize, PreviewError> {
        let materials = geometry
            .shaded
            .as_mut()
            .expect("shaded geometry has materials");
        let mut textured_triangles = 0;
        while let Some(index) = self.pop_translucent() {
            check_cancelled(panel.cancellation)?;
            let triangle = &geometry.triangles[index];
            let points = triangle.indices.map(|vertex| projected[vertex]);
            if let Some(screen) = ScreenTriangle::new(points) {
                let draw = MaterialDraw::new(screen, studio, &mut materials[index], triangle);
                textured_triangles += usize::from(self.draw_material(
                    draw,
                    panel.camera.viewport(),
                    context_alpha,
                    panel.cancellation,
                )?);
            }
        }
        Ok(textured_triangles)
    }

    fn draw_material(
        &mut self,
        draw: MaterialDraw<'_, '_>,
        rect: Rect,
        context_alpha: Option<f32>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, PreviewError> {
        let MaterialDraw {
            screen,
            studio,
            material,
            backface,
            ghost,
        } = draw;
        let mode = material.blend_mode().or(ghost.then_some(BlendMode::Alpha));
        let ghost_alpha = context_alpha.filter(|_| ghost);
        let mut sampled = false;
        screen.fragments(rect, cancellation, |mut pixel| {
            let index = pixel.y * self.width + pixel.x;
            let stored = self.depth[index];
            if !closer(pixel.depth, backface, stored) {
                return;
            }
            if screen.reverse {
                pixel.weights.swap(1, 2);
            }
            let Some(mut fragment) =
                material.fragment(pixel.weights, backface, ghost, studio, &mut sampled)
            else {
                return;
            };
            if let Some(mode) = mode {
                if let Some(alpha) = ghost_alpha {
                    fragment.opacity *= alpha;
                    if mode == BlendMode::PremultipliedAlpha {
                        fragment.rgb = fragment.rgb.map(|channel| channel * alpha);
                    }
                }
                self.blend_translucent(index, (pixel.depth, backface), fragment, mode);
            } else {
                self.depth[index] = with_facing(pixel.depth, backface);
                self.mark_unlit(index, fragment.unlit);
                if let Some(pass) = &mut self.transparency {
                    pass.linear[index].rgb = fragment.rgb;
                } else {
                    self.paint(index, encode_rgb(fragment.rgb));
                }
            }
        })?;
        Ok(sampled && material.record_sample())
    }

    pub(super) fn blend_translucent(
        &mut self,
        index: usize,
        (depth, backface): (f32, bool),
        fragment: MaterialFragment,
        mode: BlendMode,
    ) {
        let pass = self.transparency.as_mut().expect("admitted translucency");
        let current = &mut pass.linear[index];
        // Shaded opaque fragments have already supplied their full linear color.
        if !current.front_translucent.is_finite()
            && (self.mode != PreviewMode::Shaded || !self.depth[index].is_finite())
        {
            current.rgb = ColorInterpretation::srgb_to_linear_rgb(std::array::from_fn(|channel| {
                f32::from(self.rgba[4 * index + channel]) / 255.0
            }));
        }
        let unlit = fragment.unlit;
        current.rgb = composite(current.rgb, fragment, mode);
        if closer(depth, backface, current.front_translucent) {
            current.front_translucent = with_facing(depth, backface);
            self.mark_unlit(index, unlit);
        }
    }

    fn finish_transparency(
        &mut self,
        rect: Rect,
        resolve: Resolve,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), PreviewError> {
        let Some(pass) = &self.transparency else {
            return Ok(());
        };
        for y in rect.y()..rect.bottom() {
            check_cancelled(cancellation)?;
            for x in rect.x()..rect.right() {
                checkpoint(cancellation, x - rect.x())?;
                let index = y * self.width + x;
                let pixel = &pass.linear[index];
                let paint = match resolve {
                    Resolve::Legacy => {
                        if pixel.front_translucent.is_finite() {
                            self.depth[index] = pixel.front_translucent;
                        }
                        self.depth[index].is_finite()
                    }
                    Resolve::Opaque => self.depth[index].is_finite(),
                    Resolve::Context => pixel.front_translucent.is_finite(),
                };
                if paint {
                    self.rgba[4 * index..4 * index + 3].copy_from_slice(&encode_rgb(pixel.rgb));
                }
            }
        }
        Ok(())
    }
}

struct MaterialDraw<'a, 'scene> {
    screen: ScreenTriangle,
    studio: &'a Studio,
    material: &'a mut ShadedTriangle<'scene>,
    backface: bool,
    ghost: bool,
}

impl<'a, 'scene> MaterialDraw<'a, 'scene> {
    fn new(
        screen: ScreenTriangle,
        studio: &'a Studio,
        material: &'a mut ShadedTriangle<'scene>,
        triangle: &Triangle,
    ) -> Self {
        Self {
            screen,
            studio,
            material,
            backface: triangle.normal.dot(studio.view) < 0.0,
            ghost: triangle.ghost,
        }
    }
}

fn composite(dst: [f32; 3], src: MaterialFragment, mode: BlendMode) -> [f32; 3] {
    let opacity = f64::from(src.opacity);
    std::array::from_fn(|i| {
        let destination = f64::from(dst[i]);
        let source = f64::from(src.rgb[i]);
        let color = match mode {
            BlendMode::PremultipliedAlpha => {
                source * f64::from(src.reflected_fraction) + destination * (1.0 - opacity)
            }
            BlendMode::Additive => destination + source * opacity,
            BlendMode::Multiply => destination * (1.0 - opacity + source * opacity),
            _ => source * opacity + destination * (1.0 - opacity),
        };
        color.min(f64::from(f32::MAX)) as f32
    })
}

fn encode_rgb(rgb: [f32; 3]) -> [u8; 3] {
    ColorInterpretation::linear_to_srgb_rgb(rgb.map(|value| value.clamp(0.0, 1.0)))
        .map(|value| (value * 255.0).round() as u8)
}
