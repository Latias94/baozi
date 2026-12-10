use baozi_core::ortho_camera::OrthoProjected;
use baozi_core::{
    ColorInterpretation, Image, ImageData, NormalMapHandedness, Scene, Texture, UvOrigin, Vec3,
};

use crate::{PassContext, PostProcessError};

use super::budget::{Buffer, Work, add, bytes, exhausted};
use super::config::view_index;
use super::geometry::{self, Geometry, Triangle};
use super::material::{self, Surface, SurfaceTriangle};
use super::normal::Frame;
use super::raster::{ScreenTriangle, View};
use super::staging::{self, MeshEdits};
use super::uv::{self, Atlas};
use super::{ImageDecoder, ProjectMultiviewConfig};

const PASS: &str = "project_multiview";

pub(super) fn run(
    scene: &mut Scene,
    config: &ProjectMultiviewConfig,
    decoder: Option<&ImageDecoder>,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    let work = Work::new(config, context);
    let mut inputs = [None; 6];
    let mut input_bytes = 0;
    let mut normal = false;
    let mut roughness = false;
    for view in config.views() {
        work.step()?;
        inputs[view_index(view.view())?] = Some(view);
        for image in view.images() {
            work.step()?;
            input_bytes = add(input_bytes, image.pixels().len())?;
        }
        normal |= view.normal().is_some();
        roughness |= view.roughness().is_some();
    }
    let _input_pixels = work.charge(input_bytes)?;
    let geometry = geometry::collect(scene, config, &work)?;
    if !geometry.draws.iter().any(|draw| geometry.projectable(draw)) {
        let has_blend = geometry.has_blend;
        drop(geometry);
        drop(_input_pixels);
        report_blend(context, has_blend);
        return Ok(());
    }
    // Validate borrowed streams before they are sampled or cloned into the staging arenas.
    validate(scene, &work)?;
    let atlas = uv::pack(&geometry, scene.space.uv_origin, config, &work)?;
    let textures = staging::atlas_textures(scene, normal, roughness)?;
    context.report_subprogress(PASS, 0.25)?;
    let staged = MeshEdits::prepare(scene, &geometry, &atlas, textures, &work)?;
    let pixels = {
        let cache = material::decode_sources(scene, &geometry, roughness, decoder, &work)?;
        let surfaces = material::surfaces(scene, &geometry, roughness, &cache, &work)?;
        let mut views = work.buffer();
        views.reserve(config.views().len())?;
        for view in inputs.into_iter().flatten() {
            work.step()?;
            views.push(View::rasterize(view, &geometry, &surfaces, &work)?)?;
        }
        context.report_subprogress(PASS, 0.50)?;
        let bake = Bake {
            geometry: &geometry,
            config,
            views: &views,
            surfaces: &surfaces,
            staged: &staged,
            bottom_left: scene.space.uv_origin == Some(UvOrigin::BottomLeft),
            srgb: std::array::from_fn(|i| {
                f64::from(ColorInterpretation::srgb_to_linear_channel(
                    i as f32 / 255.0,
                ))
            }),
        };
        bake.atlas(&atlas, normal, roughness, &work)?
    };
    drop(atlas);
    context.report_subprogress(PASS, 0.85)?;
    let resources = pixels.encode(scene, config.resolution() as usize, &work)?;
    let has_blend = geometry.has_blend;
    staging::commit(scene, &geometry, staged, resources, &work)?;
    drop(geometry);
    drop(_input_pixels);
    report_blend(context, has_blend);
    Ok(())
}

fn report_blend(context: &mut PassContext<'_>, has_blend: bool) {
    if has_blend {
        context.warn_with_code(PASS, "project_multiview.blended_surface", "Alpha-blended surfaces kept their original material and were excluded from orthographic depth coverage.");
    }
}

fn validate(scene: &Scene, work: &Work<'_, '_>) -> Result<(), PostProcessError> {
    // Scene validation uses arena-sized discovery tables for hierarchy, skins, and clips.
    let counts = add(
        add(scene.nodes.len(), scene.mesh_instances.len())?,
        add(scene.skins.len(), scene.animations.len())?,
    )?;
    let mut records = counts;
    for skin in &scene.skins {
        work.step()?;
        records = add(records, skin.joints.len())?;
    }
    for clip in &scene.animations {
        work.step()?;
        records = add(records, clip.channels.len())?;
    }
    let _validation = work.charge(bytes::<[u8; 64]>(records)?)?;
    if let Some(token) = work.context.cancellation() {
        scene.validate_with_cancellation(token)?;
    } else {
        scene.validate()?;
    }
    work.context.check_cancelled()
}

struct Bake<'a> {
    geometry: &'a Geometry<'a>,
    config: &'a ProjectMultiviewConfig,
    views: &'a [View<'a>],
    surfaces: &'a [Surface<'a>],
    staged: &'a MeshEdits<'a>,
    bottom_left: bool,
    srgb: [f64; 256],
}

impl Bake<'_> {
    fn atlas<'a>(
        &self,
        layout: &Atlas<'_>,
        normal: bool,
        roughness: bool,
        work: &'a Work<'_, '_>,
    ) -> Result<Pixels<'a>, PostProcessError> {
        let size = self.config.resolution() as usize;
        let count = size
            .checked_mul(size)
            .ok_or_else(|| exhausted("atlas pixels"))?;
        work.raster(count)?;
        let mut pixels = Pixels {
            albedo: work.filled(bytes::<[u8; 4]>(count)?, 0)?,
            normal: normal
                .then(|| work.filled(bytes::<[u8; 4]>(count)?, 0))
                .transpose()?,
            roughness: roughness
                .then(|| work.filled(bytes::<[u8; 4]>(count)?, 0))
                .transpose()?,
        };
        let mut covered = work.filled(count, false)?;
        let mut front = work.buffer();
        let mut next = work.buffer();
        for island in &*layout.islands {
            work.step()?;
            let mut sample = None;
            let mut written = false;
            for face in &layout.faces[island.faces.clone()] {
                work.step()?;
                let triangle = self.geometry.triangles[face.triangle];
                let draw = &self.geometry.draws[triangle.draw];
                let frame = Frame::new(
                    self.staged.primitive(draw),
                    triangle,
                    &self.geometry.placements[draw.placement],
                    normal,
                )?;
                let surface = self.surfaces[triangle.draw].triangle(triangle);
                let points = face.uv.map(|[u, v]| {
                    let v = if self.bottom_left { 1.0 - v } else { v };
                    OrthoProjected::new(f64::from(u) * size as f64, f64::from(v) * size as f64, 0.0)
                });
                let shade = Shade {
                    id: face.triangle,
                    placement: draw.placement,
                    triangle,
                    frame,
                    surface,
                };
                let screen = ScreenTriangle::new(points).ok_or_else(|| {
                    PostProcessError::invalid(
                        "multiview atlas contains a degenerate raster triangle",
                    )
                })?;
                screen.fragments([size; 2], work, |x, y, w, _| {
                    let index = y * size + x;
                    if covered[index] {
                        return Err(PostProcessError::invalid(
                            "multiview atlas chart triangles overlap at a texel center",
                        ));
                    }
                    work.raster(self.views.len())?;
                    self.texel(&shade, w, &mut pixels, index)?;
                    covered[index] = true;
                    written = true;
                    Ok(())
                })?;
                if sample.is_none() {
                    sample = Some((shade, points));
                }
            }
            if !written && let Some((shade, points)) = sample {
                // Subpixel islands still get a seed within their own packed cell.
                let x = (points.iter().map(|p| p.x()).sum::<f64>() / 3.0) as usize;
                let y = (points.iter().map(|p| p.y()).sum::<f64>() / 3.0) as usize;
                let index = y * size + x;
                work.raster(self.views.len())?;
                self.texel(&shade, [1.0 / 3.0; 3], &mut pixels, index)?;
                covered[index] = true;
            }
            dilate(
                &mut pixels,
                &mut covered,
                island.rect,
                size,
                self.config.dilation_px(),
                (&mut front, &mut next),
                work,
            )?;
        }
        Ok(pixels)
    }

    fn texel(
        &self,
        shade: &Shade<'_>,
        w: [f64; 3],
        pixels: &mut Pixels<'_>,
        index: usize,
    ) -> Result<(), PostProcessError> {
        let normal = shade.frame.normal(w).unwrap_or(Vec3::ZERO);
        let position = self.geometry.center.position(shade.triangle.point(w));
        let exponent = f64::from(self.config.blend_exponent());
        let chroma = self.config.background_chroma_key();
        let mut albedo = Weighted::new();
        let mut normals = Weighted::new();
        let mut roughness = Weighted::new();
        for view in self.views {
            let toward = view.camera.toward();
            let ndotv = normal.dot(toward);
            if ndotv <= 0.05 {
                continue;
            }
            let point = view.camera.project(position);
            if !view.visible(shade.id, shade.placement, point) {
                continue;
            }
            let facing = f64::from(ndotv);
            if let Some(rgb) = view.sample(
                view.input.albedo(),
                shade.id,
                shade.placement,
                point,
                chroma,
                |[r, g, b, _]| [r, g, b].map(|c| self.srgb[c as usize]),
            ) {
                albedo.add(rgb, facing, exponent);
            }
            if let Some(image) = view.input.normal()
                && let Some([x, y, z]) = view.sample(
                    image,
                    shade.id,
                    shade.placement,
                    point,
                    chroma,
                    |[r, g, b, _]| [r, g, b].map(|v| f64::from(v) * (2.0 / 255.0) - 1.0),
                )
            {
                let world = (view.camera.right() * x as f32
                    + view.camera.up() * y as f32
                    + toward * z as f32)
                    .normalize_or_zero();
                if world != Vec3::ZERO {
                    normals.add(world.to_array().map(f64::from), facing, exponent);
                }
            }
            if let Some(image) = view.input.roughness()
                && let Some(value) = view.sample(
                    image,
                    shade.id,
                    shade.placement,
                    point,
                    chroma,
                    |[_, g, _, _]| [f64::from(g) / 255.0],
                )
            {
                roughness.add(value, facing, exponent);
            }
        }
        let at = index * 4;
        let albedo = shade
            .surface
            .albedo(w, albedo.mean().map(|rgb| rgb.map(|v| v as f32)));
        pixels.albedo[at..at + 4].copy_from_slice(&albedo);
        if let Some(output) = &mut pixels.normal {
            output[at..at + 4].copy_from_slice(&shade.frame.encode(w, normal, normals.mean())?);
        }
        if let Some(output) = &mut pixels.roughness {
            let mr = shade
                .surface
                .metallic_roughness(w, roughness.mean().map(|[v]| v as f32));
            output[at..at + 4].copy_from_slice(&mr);
        }
        Ok(())
    }
}

struct Shade<'a> {
    id: usize,
    placement: usize,
    triangle: Triangle,
    frame: Frame,
    surface: SurfaceTriangle<'a>,
}

struct Weighted<const N: usize> {
    greatest_facing: f64,
    weight: f64,
    sum: [f64; N],
}

impl<const N: usize> Weighted<N> {
    fn new() -> Self {
        Self {
            greatest_facing: 0.0,
            weight: 0.0,
            sum: [0.0; N],
        }
    }

    fn add(&mut self, sample: [f64; N], facing: f64, exponent: f64) {
        // Rescale by the best available view to keep positive contributions even for large exponents.
        let scale = if facing > self.greatest_facing {
            let scale = (self.greatest_facing / facing).powf(exponent);
            self.greatest_facing = facing;
            scale
        } else {
            1.0
        };
        let weight = (facing / self.greatest_facing).powf(exponent);
        self.weight = self.weight * scale + weight;
        for (lane, sample) in self.sum.iter_mut().zip(sample) {
            *lane = *lane * scale + sample * weight;
        }
    }

    fn mean(self) -> Option<[f64; N]> {
        (self.weight > 0.0).then(|| self.sum.map(|lane| lane / self.weight))
    }
}

struct Pixels<'a> {
    albedo: Buffer<'a, u8>,
    normal: Option<Buffer<'a, u8>>,
    roughness: Option<Buffer<'a, u8>>,
}

impl Pixels<'_> {
    fn encode(
        self,
        scene: &Scene,
        size: usize,
        work: &Work<'_, '_>,
    ) -> Result<Vec<(Image, Texture)>, PostProcessError> {
        let work_bytes = crate::png::rgba8_encode_work_bytes([size; 2])
            .ok_or_else(|| exhausted("PNG memory"))?;
        let mut resources = work.buffer();
        let mut channels = [
            (
                Some(self.albedo),
                "projected_albedo",
                NormalMapHandedness::Unknown,
            ),
            (self.normal, "projected_normal", NormalMapHandedness::OpenGl),
            (
                self.roughness,
                "projected_roughness",
                NormalMapHandedness::Unknown,
            ),
        ];
        for (pixels, title, handedness) in &mut channels {
            let Some(pixels) = pixels.take() else {
                continue;
            };
            work.raster(size * size)?;
            let allocation = work.charge(work_bytes)?;
            let png = crate::png::encode_rgba8([size; 2], &pixels, work.context)?;
            drop(allocation);
            drop(pixels);
            work.charge(add(png.capacity(), 256)?)?.retain();
            let mut image = Image::new(ImageData::Encoded {
                bytes: png.into(),
                media_type: Some("image/png".into()),
                uri: None,
            });
            image.name = Some((*title).into());
            image.normal_handedness = *handedness;
            let mut texture = Texture::new(staging::atlas_image(scene, resources.len())?);
            texture.name = image.name.clone();
            resources.push((image, texture))?;
        }
        Ok(resources.into_retained())
    }

    fn copy(&mut self, source: usize, destination: usize) {
        let source = source * 4..source * 4 + 4;
        for rows in std::iter::once(&mut self.albedo)
            .chain(self.normal.iter_mut())
            .chain(self.roughness.iter_mut())
        {
            rows.copy_within(source.clone(), destination * 4);
        }
    }
}

fn dilate<'a>(
    pixels: &mut Pixels<'_>,
    covered: &mut [bool],
    rect: super::super::pack_uvs::layout::Rect,
    size: usize,
    rounds: u32,
    (front, next): (&mut Buffer<'a, u32>, &mut Buffer<'a, u32>),
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    if rounds == 0 {
        return Ok(());
    }
    front.clear();
    next.clear();
    let [left, top, right, bottom] =
        [rect.x, rect.y, rect.right(), rect.bottom()].map(|v| v as usize);
    let neighbors = |index: usize| {
        let (x, y) = (index % size, index / size);
        [
            (x > left).then(|| index - 1),
            (y > top).then(|| index - size),
            (x + 1 < right).then_some(index + 1),
            (y + 1 < bottom).then_some(index + size),
        ]
        .into_iter()
        .flatten()
    };
    for y in top..bottom {
        work.raster(right - left)?;
        for x in left..right {
            let index = y * size + x;
            if covered[index] && neighbors(index).any(|n| !covered[n]) {
                front.push(index as u32)?;
            }
        }
    }
    for _ in 0..rounds {
        if front.is_empty() {
            break;
        }
        work.raster(
            front
                .len()
                .checked_mul(4)
                .ok_or_else(|| exhausted("dilation work"))?,
        )?;
        for (index, &source) in front.iter().enumerate() {
            if index.is_multiple_of(1024) {
                work.context.check_cancelled()?;
            }
            let source = source as usize;
            for dest in neighbors(source) {
                if !std::mem::replace(&mut covered[dest], true) {
                    pixels.copy(source, dest);
                    next.push(dest as u32)?;
                }
            }
        }
        front.clear();
        std::mem::swap(front, next);
    }
    Ok(())
}
