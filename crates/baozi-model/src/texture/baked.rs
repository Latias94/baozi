use baozi_core::{
    ColorInterpretation, Image, ImageData, Sampler, SamplerId, Scene, Texture, TextureAddressMode,
    TextureId,
};

use super::png::{Format, Layout};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

mod sample;

pub(crate) use sample::ImageSample;

/// Holds generated pixels for sampling during evaluation.
pub(crate) struct GeneratedTextures {
    // Scene textures are appended in ID order, with gaps for external images.
    pixels: Vec<(TextureId, RawPixels)>,
    sampler: Option<SamplerId>,
}

impl GeneratedTextures {
    pub(crate) fn new() -> Self {
        Self {
            pixels: Vec::new(),
            sampler: None,
        }
    }

    fn pixels(&self, id: TextureId) -> Option<(Layout, &[u8])> {
        let index = self
            .pixels
            .binary_search_by_key(&id, |entry| entry.0)
            .ok()?;
        let pixels = &self.pixels[index].1;
        Some((pixels.layout, pixels.bytes()))
    }

    pub(crate) fn baked_ids(&self, ledger: &mut ModelLedger) -> Result<Vec<TextureId>, ModelError> {
        let ids = self
            .pixels
            .iter()
            .filter_map(|(id, pixels)| matches!(pixels.data, PixelData::Baked(_)).then_some(*id));
        let baked_count = ids.clone().count();
        ledger.charge_buffer(baked_count, size_of::<TextureId>())?;
        let mut baked = Vec::new();
        reserve(&mut baked, baked_count)?;
        baked.extend(ids);
        Ok(baked)
    }

    pub(crate) fn release_pixels(self, ledger: &mut ModelLedger) {
        let entries = self.pixels.len();
        for (_, pixels) in self.pixels {
            let bytes = pixels.layout.pixel_bytes;
            drop(pixels);
            ledger.release_texture_bytes(bytes);
        }
        ledger.release_memory(entries * size_of::<(TextureId, RawPixels)>());
    }

    pub(crate) fn register(
        &mut self,
        scene: &mut Scene,
        pixels: BakedPixels,
        name: String,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<TextureId, ModelError> {
        let pixels = RawPixels {
            layout: pixels.layout,
            data: PixelData::Baked(pixels.data),
        };
        self.register_pixels(scene, pixels, name, true, ledger, control)
    }

    pub(super) fn register_pixels(
        &mut self,
        scene: &mut Scene,
        pixels: RawPixels,
        name: String,
        clamp: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<TextureId, ModelError> {
        let result = self.register_image(scene, &pixels, name, clamp, ledger, control);
        if let Ok(id) = result {
            self.pixels.push((id, pixels));
        } else {
            let bytes = pixels.layout.pixel_bytes;
            drop(pixels);
            ledger.release_texture_bytes(bytes);
        }
        result
    }

    fn register_image(
        &mut self,
        scene: &mut Scene,
        pixels: &RawPixels,
        name: String,
        clamp: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<TextureId, ModelError> {
        control.check()?;
        u32::try_from(scene.images.len()).map_err(|_| overflow())?;
        u32::try_from(scene.textures.len()).map_err(|_| overflow())?;
        let new_sampler = clamp && self.sampler.is_none();
        if new_sampler {
            u32::try_from(scene.samplers.len()).map_err(|_| overflow())?;
        }
        let overhead = size_of::<Image>()
            + size_of::<Texture>()
            + size_of::<(TextureId, RawPixels)>()
            + size_of::<Vec<u8>>()
            + 2 * size_of::<usize>()
            + usize::from(new_sampler) * size_of::<Sampler>()
            + "image/png".len();
        let metadata = name.len().checked_add(overhead).ok_or_else(overflow)?;
        ledger.charge_memory(metadata)?;
        let result = (|| {
            reserve(&mut scene.images, 1)?;
            reserve(&mut scene.textures, 1)?;
            reserve(&mut self.pixels, 1)?;
            if new_sampler {
                reserve(&mut scene.samplers, 1)?;
            }
            let layout = pixels.layout;
            let bytes = layout.encode(pixels.bytes(), ledger, control)?;
            ledger.charge_texture(bytes.len(), layout.width, layout.height)?;
            if new_sampler {
                let mut sampler = Sampler::default();
                sampler.address_u = TextureAddressMode::ClampToEdge;
                sampler.address_v = TextureAddressMode::ClampToEdge;
                self.sampler = Some(scene.add_sampler(sampler));
            }
            let mut image = Image::new(ImageData::Encoded {
                bytes: bytes.into(),
                media_type: Some("image/png".into()),
                uri: None,
            });
            image.name = Some(name.clone());
            let mut texture = Texture::new(scene.add_image(image));
            texture.name = Some(name);
            if clamp {
                texture.sampler = self.sampler;
            }
            Ok(scene.add_texture(texture))
        })();
        if result.is_err() {
            ledger.release_memory(metadata);
        }
        result
    }
}

pub(super) struct RawPixels {
    layout: Layout,
    data: PixelData,
}

enum PixelData {
    Authored(Vec<u8>),
    Baked(Vec<[u8; 4]>),
}

impl RawPixels {
    pub(super) fn authored(layout: Layout, data: Vec<u8>) -> Self {
        Self {
            layout,
            data: PixelData::Authored(data),
        }
    }

    pub(super) fn authored_rgba(pixels: BakedPixels) -> Self {
        Self::authored(pixels.layout, pixels.data.into_flattened())
    }

    fn bytes(&self) -> &[u8] {
        match &self.data {
            PixelData::Authored(bytes) => bytes,
            PixelData::Baked(pixels) => pixels.as_flattened(),
        }
    }
}

pub(crate) struct BakedPixels {
    layout: Layout,
    pub(crate) data: Vec<[u8; 4]>,
}

impl BakedPixels {
    pub(crate) fn size(&self) -> [u32; 2] {
        [self.layout.width, self.layout.height]
    }

    pub(crate) fn new(
        resolution: u32,
        empty_pixel: [u8; 4],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        Self::rectangular(resolution, resolution, empty_pixel, ledger, control)
    }

    pub(crate) fn rectangular(
        width: u32,
        height: u32,
        empty_pixel: [u8; 4],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        ledger.check_texture_dimensions(width, height)?;
        let layout = Layout::new(width, height, Format::Rgba)?;
        let count = layout.pixel_bytes / 4;
        ledger.charge_bake_work(count)?;
        ledger.charge_texture_scratch(layout.pixel_bytes)?;
        let result = (|| {
            let mut data = Vec::new();
            reserve(&mut data, count)?;
            for row in 1..=height as usize {
                control.check()?;
                data.resize(row * width as usize, empty_pixel);
            }
            Ok(Self { layout, data })
        })();
        if result.is_err() {
            ledger.release_texture_bytes(layout.pixel_bytes);
        }
        result
    }

    pub(crate) fn discard(self, ledger: &mut ModelLedger) {
        let bytes = self.layout.pixel_bytes;
        drop(self);
        ledger.release_texture_bytes(bytes);
    }
}

pub(crate) fn rgba_srgb(mut linear: [f32; 4]) -> [u8; 4] {
    for channel in &mut linear[..3] {
        *channel = ColorInterpretation::linear_to_srgb_channel(*channel);
    }
    linear.map(unit_byte)
}

pub(crate) fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn reserve<T>(vec: &mut Vec<T>, count: usize) -> Result<(), ModelError> {
    vec.try_reserve_exact(count)
        .map_err(|err| ModelError::new(ModelErrorKind::BudgetExceeded, err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelBudget;

    #[test]
    fn dual_bake_maps_keep_only_registered_pixels_and_release_them_after_sampling() {
        let raw_bytes = 64 * 64 * 4;
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mut scene = Scene::new();
        let mut generated = GeneratedTextures::new();
        let control = CsgControl::default();
        let unused = BakedPixels::new(64, [0; 4], &mut ledger, control).unwrap();
        assert_eq!(ledger.usage().textures, 0);
        assert_eq!(ledger.usage().texture_bytes, raw_bytes);
        unused.discard(&mut ledger);
        assert_eq!(ledger.usage().texture_bytes, 0);

        let base = BakedPixels::new(64, [0; 4], &mut ledger, control).unwrap();
        let orm = BakedPixels::new(64, [255, 255, 0, 255], &mut ledger, control).unwrap();
        let external_image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: b"external".as_slice().into(),
            media_type: None,
            uri: None,
        }));
        let base_id = generated
            .register(&mut scene, base, "base".into(), &mut ledger, control)
            .unwrap();
        let external_id = scene.add_texture(Texture::new(external_image));
        let raw = orm.data.as_flattened().as_ptr();
        let orm_id = generated
            .register(&mut scene, orm, "orm".into(), &mut ledger, control)
            .unwrap();
        assert!(generated.pixels(external_id).is_none());
        assert_eq!(generated.pixels(base_id).unwrap().1[..4], [0; 4]);
        assert_eq!(generated.pixels(orm_id).unwrap().1.as_ptr(), raw);

        let retained: usize = scene
            .images
            .into_iter()
            .skip(1)
            .map(|image| {
                let ImageData::Encoded { bytes, .. } = image.data else {
                    panic!("expected an encoded image");
                };
                let bytes = bytes.try_into_vec().unwrap();
                assert_eq!(bytes.len(), bytes.capacity());
                bytes.len()
            })
            .sum();
        let usage = ledger.usage();
        assert_eq!(usage.textures, 2);
        assert_eq!(usage.texture_bytes, retained + 2 * raw_bytes);
        assert!(usage.peak_texture_bytes > usage.texture_bytes);
        assert_eq!(generated.baked_ids(&mut ledger).unwrap(), [base_id, orm_id]);
        generated.release_pixels(&mut ledger);
        assert_eq!(ledger.usage().texture_bytes, retained);
        let freed = 2 * (raw_bytes + size_of::<(TextureId, RawPixels)>() - size_of::<TextureId>());
        assert_eq!(ledger.usage().memory_bytes, usage.memory_bytes - freed);
    }

    #[test]
    fn failed_registration_releases_raw_pixels_and_leaves_the_scene_unmodified() {
        let control = CsgControl::default();
        let mut ledger = ModelLedger::new(&ModelBudget {
            max_total_texture_bytes: 16 * 16 * 4,
            ..ModelBudget::default()
        });
        let mut scene = Scene::new();
        let mut generated = GeneratedTextures::new();
        let pixels = BakedPixels::new(16, [0; 4], &mut ledger, control).unwrap();
        assert_eq!(
            generated
                .register(&mut scene, pixels, "base".into(), &mut ledger, control)
                .unwrap_err()
                .kind,
            ModelErrorKind::BudgetExceeded
        );
        assert!(scene.textures.is_empty());
        assert!(scene.images.is_empty());
        assert!(scene.samplers.is_empty());
        assert_eq!(ledger.usage().textures, 0);
        assert_eq!(ledger.usage().texture_bytes, 0);
        assert_eq!(ledger.usage().memory_bytes, 0);
    }
}
