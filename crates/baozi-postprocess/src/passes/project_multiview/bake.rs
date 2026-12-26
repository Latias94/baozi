use baozi_core::ortho_camera::OrthoProjected;
use baozi_core::{
    ColorInterpretation, Image, ImageData, NormalMapHandedness, Scene, Texture, UvOrigin, Vec3,
};

use crate::{ArenaEdit, PassContext, PostProcessError};

use super::budget::{Buffer, Work, add, bytes, exhausted};
use super::config::view_index;
use super::geometry::{self, Geometry, Triangle};
use super::material::{self, Surface};
use super::normal::Frame;
use super::raster::{ScreenTriangle, View};
use super::staging::{self, MeshEdits};
use super::uv::{self, Atlas};
use super::{ImageDecoder, MultiviewViewInput, ProjectMultiviewConfig};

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
        let bake = Bake {
            geometry: &geometry,
            config,
            surfaces: &surfaces,
            staged: &staged,
            bottom_left: scene.space.uv_origin == Some(UvOrigin::BottomLeft),
            srgb: std::array::from_fn(|i| {
                f64::from(ColorInterpretation::srgb_to_linear_channel(
                    i as f32 / 255.0,
                ))
            }),
        };
        bake.atlas(&inputs, &atlas, normal, roughness, &work)?
    };
    drop(atlas);
    context.report_subprogress(PASS, 0.85)?;
    let resources = pixels.encode(scene, config.resolution() as usize, &work)?;
    let has_blend = geometry.has_blend;
    let mesh_origins = staging::commit(scene, &geometry, staged, resources, &work)?;
    drop(geometry);
    drop(_input_pixels);
    if let Some(origins) = mesh_origins {
        context.record_arena_edit(ArenaEdit::MeshOrigins(origins));
    }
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
    surfaces: &'a [Surface<'a>],
    staged: &'a MeshEdits<'a>,
    bottom_left: bool,
    srgb: [f64; 256],
}

struct Accumulators<'a> {
    albedo: Buffer<'a, Weighted<3>>,
    normal: Option<Buffer<'a, Weighted<3>>>,
    roughness: Option<Buffer<'a, Weighted<1>>>,
}

impl Bake<'_> {
    fn atlas<'a>(
        &self,
        inputs: &[Option<&MultiviewViewInput>; 6],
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
        let mut covered = work.filled(count, false)?;
        let mut acc = Accumulators {
            albedo: work.filled(count, Weighted::new())?,
            normal: normal
                .then(|| work.filled(count, Weighted::new()))
                .transpose()?,
            roughness: roughness
                .then(|| work.filled(count, Weighted::new()))
                .transpose()?,
        };
        let active_views: Vec<&MultiviewViewInput> = inputs.iter().copied().flatten().collect();
        let total_views = active_views.len().max(1);
        // Stream one orthographic view Z-buffer at a time to cut peak RAM by ~5-6x on 2K inputs.
        for (view_idx, &view_input) in active_views.iter().enumerate() {
            work.step()?;
            let view = View::rasterize(view_input, self.geometry, self.surfaces, work)?;
            self.accumulate_view(&view, view_idx == 0, layout, &mut covered, &mut acc, work)?;
            drop(view);
            let frac = 0.25 + 0.45 * ((view_idx + 1) as f32 / total_views as f32);
            work.context.report_subprogress(PASS, frac)?;
        }

        let mut pixels = Pixels {
            albedo: work.filled(bytes::<[u8; 4]>(count)?, 0)?,
            normal: normal
                .then(|| work.filled(bytes::<[u8; 4]>(count)?, 0))
                .transpose()?,
            roughness: roughness
                .then(|| work.filled(bytes::<[u8; 4]>(count)?, 0))
                .transpose()?,
        };
        let mut any_transparent = false;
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
                let points = self.face_points(face.uv, size);
                let screen = ScreenTriangle::new(points).ok_or_else(|| {
                    PostProcessError::invalid(
                        "multiview atlas contains a degenerate raster triangle",
                    )
                })?;
                screen.fragments([size; 2], work, |x, y, w, _| {
                    let index = y * size + x;
                    let alpha =
                        self.finalize_texel(&frame, &surface, w, &acc, &mut pixels, index)?;
                    any_transparent |= alpha < 255;
                    written = true;
                    Ok(())
                })?;
                if sample.is_none() {
                    sample = Some((frame, surface, points));
                }
            }
            if !written && let Some((frame, surface, points)) = sample {
                let (x, y) = centroid_pixel(points);
                let index = y * size + x;
                let alpha = self.finalize_texel(
                    &frame,
                    &surface,
                    [1.0 / 3.0; 3],
                    &acc,
                    &mut pixels,
                    index,
                )?;
                any_transparent |= alpha < 255;
            }
        }
        drop(acc);

        let mut front = work.buffer();
        let mut next = work.buffer();
        for island in &*layout.islands {
            work.step()?;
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
        fill_uncovered_gutters(&mut pixels, &covered, !any_transparent, work)?;
        Ok(pixels)
    }

    fn face_points(&self, uv: [[f32; 2]; 3], size: usize) -> [OrthoProjected; 3] {
        uv.map(|[u, v]| {
            let v = if self.bottom_left { 1.0 - v } else { v };
            OrthoProjected::new(f64::from(u) * size as f64, f64::from(v) * size as f64, 0.0)
        })
    }

    fn accumulate_view(
        &self,
        view: &View<'_>,
        first_view: bool,
        layout: &Atlas<'_>,
        covered: &mut [bool],
        acc: &mut Accumulators<'_>,
        work: &Work<'_, '_>,
    ) -> Result<(), PostProcessError> {
        let size = self.config.resolution() as usize;
        let want_normal = acc.normal.is_some();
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
                    want_normal,
                )?;
                let points = self.face_points(face.uv, size);
                let screen = ScreenTriangle::new(points).ok_or_else(|| {
                    PostProcessError::invalid(
                        "multiview atlas contains a degenerate raster triangle",
                    )
                })?;
                let target = SampleTarget {
                    tri_id: face.triangle,
                    placement: draw.placement,
                    triangle,
                    frame,
                };
                screen.fragments([size; 2], work, |x, y, w, _| {
                    let index = y * size + x;
                    if first_view {
                        if covered[index] {
                            return Err(PostProcessError::invalid(
                                "multiview atlas chart triangles overlap at a texel center",
                            ));
                        }
                        covered[index] = true;
                    }
                    work.raster(1)?;
                    self.sample_view_texel(view, &target, w, acc, index);
                    written = true;
                    Ok(())
                })?;
                if sample.is_none() {
                    sample = Some((target, points));
                }
            }
            if !written && let Some((target, points)) = sample {
                let (x, y) = centroid_pixel(points);
                let index = y * size + x;
                if first_view {
                    covered[index] = true;
                }
                work.raster(1)?;
                self.sample_view_texel(view, &target, [1.0 / 3.0; 3], acc, index);
            }
        }
        Ok(())
    }

    fn sample_view_texel(
        &self,
        view: &View<'_>,
        target: &SampleTarget,
        w: [f64; 3],
        acc: &mut Accumulators<'_>,
        index: usize,
    ) {
        let normal = target.frame.normal(w).unwrap_or(Vec3::ZERO);
        let toward = view.camera.toward();
        let ndotv = normal.dot(toward);
        if ndotv <= 0.05 {
            return;
        }
        let position = self.geometry.center.position(target.triangle.point(w));
        let point = view.camera.project(position);
        if !view.visible(target.tri_id, target.placement, point) {
            return;
        }
        let facing = f64::from(ndotv);
        let exponent = f64::from(self.config.blend_exponent());
        let chroma = self.config.background_chroma_key();
        if let Some(rgb) = view.sample(
            view.input.albedo(),
            target.tri_id,
            target.placement,
            point,
            chroma,
            |[r, g, b, _]| [r, g, b].map(|c| self.srgb[c as usize]),
        ) {
            acc.albedo[index].add(rgb, facing, exponent);
        }
        if let Some(normal_acc) = &mut acc.normal
            && let Some(image) = view.input.normal()
            && let Some([x, y, z]) = view.sample(
                image,
                target.tri_id,
                target.placement,
                point,
                chroma,
                |[r, g, b, _]| [r, g, b].map(|v| f64::from(v) * (2.0 / 255.0) - 1.0),
            )
        {
            let world =
                (view.camera.right() * x as f32 + view.camera.up() * y as f32 + toward * z as f32)
                    .normalize_or_zero();
            if world != Vec3::ZERO {
                normal_acc[index].add(world.to_array().map(f64::from), facing, exponent);
            }
        }
        if let Some(roughness_acc) = &mut acc.roughness
            && let Some(image) = view.input.roughness()
            && let Some(value) = view.sample(
                image,
                target.tri_id,
                target.placement,
                point,
                chroma,
                |[_, g, _, _]| [f64::from(g) / 255.0],
            )
        {
            roughness_acc[index].add(value, facing, exponent);
        }
    }

    fn finalize_texel(
        &self,
        frame: &Frame,
        surface: &material::SurfaceTriangle<'_>,
        w: [f64; 3],
        acc: &Accumulators<'_>,
        pixels: &mut Pixels<'_>,
        index: usize,
    ) -> Result<u8, PostProcessError> {
        let at = index * 4;
        let albedo = surface.albedo(w, acc.albedo[index].mean().map(|rgb| rgb.map(|v| v as f32)));
        pixels.albedo[at..at + 4].copy_from_slice(&albedo);
        if let Some(output) = &mut pixels.normal {
            let normal = frame.normal(w).unwrap_or(Vec3::ZERO);
            let projected = acc.normal.as_ref().and_then(|buf| buf[index].mean());
            output[at..at + 4].copy_from_slice(&frame.encode(w, normal, projected)?);
        }
        if let Some(output) = &mut pixels.roughness {
            let projected = acc
                .roughness
                .as_ref()
                .and_then(|buf| buf[index].mean())
                .map(|[v]| v as f32);
            let mr = surface.metallic_roughness(w, projected);
            output[at..at + 4].copy_from_slice(&mr);
        }
        Ok(albedo[3])
    }
}

struct SampleTarget {
    tri_id: usize,
    placement: usize,
    triangle: Triangle,
    frame: Frame,
}

fn centroid_pixel(points: [OrthoProjected; 3]) -> (usize, usize) {
    let x = (points.iter().map(|p| p.x()).sum::<f64>() / 3.0) as usize;
    let y = (points.iter().map(|p| p.y()).sum::<f64>() / 3.0) as usize;
    (x, y)
}

fn fill_uncovered_gutters(
    pixels: &mut Pixels<'_>,
    covered: &[bool],
    opaque_albedo: bool,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    for (index, &is_covered) in covered.iter().enumerate() {
        if index.is_multiple_of(4096) {
            work.context.check_cancelled()?;
        }
        if is_covered {
            continue;
        }
        let at = index * 4;
        if opaque_albedo {
            pixels.albedo[at + 3] = 255;
        }
        if let Some(normal) = &mut pixels.normal {
            normal[at..at + 4].copy_from_slice(&[128, 128, 255, 255]);
        }
        if let Some(roughness) = &mut pixels.roughness {
            roughness[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Weighted<const N: usize> {
    greatest_facing: f32,
    weight: f32,
    sum: [f32; N],
}

impl<const N: usize> Weighted<N> {
    const fn new() -> Self {
        Self {
            greatest_facing: 0.0,
            weight: 0.0,
            sum: [0.0; N],
        }
    }

    fn add(&mut self, sample: [f64; N], facing: f64, exponent: f64) {
        let mut greatest = f64::from(self.greatest_facing);
        // Rescale by the best available view to keep positive contributions even for large exponents.
        let scale = if facing > greatest {
            let scale = (greatest / facing).powf(exponent);
            greatest = facing;
            scale
        } else {
            1.0
        };
        let weight = (facing / greatest).powf(exponent);
        self.greatest_facing = greatest as f32;
        self.weight = (f64::from(self.weight) * scale + weight) as f32;
        for (lane, sample) in self.sum.iter_mut().zip(sample) {
            *lane = (f64::from(*lane) * scale + sample * weight) as f32;
        }
    }

    fn mean(self) -> Option<[f64; N]> {
        let weight = f64::from(self.weight);
        (weight > 0.0).then(|| self.sum.map(|lane| f64::from(lane) / weight))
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
