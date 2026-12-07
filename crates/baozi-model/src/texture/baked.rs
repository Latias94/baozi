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

/// Tracks which encoded images use the model's internal stored-block PNG format.
pub(crate) struct GeneratedTextures {
    authored_count: usize,
    baked: Vec<TextureId>,
    sampler: Option<SamplerId>,
}

impl GeneratedTextures {
    pub(crate) fn new(authored_count: usize) -> Self {
        Self {
            authored_count,
            baked: Vec::new(),
            sampler: None,
        }
    }

    fn contains(&self, id: TextureId) -> bool {
        (id.0 as usize) < self.authored_count || self.baked.binary_search(&id).is_ok()
    }

    pub(crate) fn register(
        &mut self,
        scene: &mut Scene,
        pixels: BakedPixels,
        name: String,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<TextureId, ModelError> {
        control.check()?;
        u32::try_from(scene.images.len()).map_err(|_| overflow())?;
        u32::try_from(scene.textures.len()).map_err(|_| overflow())?;
        ledger.charge_memory(size_of::<Image>() + size_of::<Texture>() + size_of::<TextureId>())?;
        ledger.charge_memory(name.len().checked_add(9).ok_or_else(overflow)?)?;
        // SharedBytes moves the encoded Vec into an Arc, retaining its allocation.
        ledger.charge_memory(size_of::<Vec<u8>>() + 2 * size_of::<usize>())?;
        reserve(&mut scene.images, 1)?;
        reserve(&mut scene.textures, 1)?;
        reserve(&mut self.baked, 1)?;
        let sampler = if let Some(id) = self.sampler {
            id
        } else {
            u32::try_from(scene.samplers.len()).map_err(|_| overflow())?;
            ledger.charge_memory(size_of::<Sampler>())?;
            reserve(&mut scene.samplers, 1)?;
            let mut sampler = Sampler::default();
            sampler.address_u = TextureAddressMode::ClampToEdge;
            sampler.address_v = TextureAddressMode::ClampToEdge;
            let id = scene.add_sampler(sampler);
            self.sampler = Some(id);
            id
        };
        let bytes = pixels.layout.encode(pixels.data.as_flattened(), control)?;
        let mut image = Image::new(ImageData::Encoded {
            bytes: bytes.into(),
            media_type: Some("image/png".into()),
            uri: None,
        });
        image.name = Some(name.clone());
        let mut texture = Texture::new(scene.add_image(image));
        texture.name = Some(name);
        texture.sampler = Some(sampler);
        let id = scene.add_texture(texture);
        self.baked.push(id);
        Ok(id)
    }
}

pub(crate) struct BakedPixels {
    layout: Layout,
    pub(crate) data: Vec<[u8; 4]>,
}

impl BakedPixels {
    pub(crate) fn new(
        resolution: u32,
        empty_pixel: [u8; 4],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let layout = Layout::new(resolution, resolution, Format::Rgba)?;
        let bytes = layout.working_bytes()?;
        ledger.charge_texture(bytes, resolution, resolution)?;
        ledger.charge_work(bytes.checked_add(layout.png_bytes).ok_or_else(overflow)?)?;
        let rows = resolution as usize;
        let count = layout.pixel_bytes / 4;
        let mut data = Vec::new();
        reserve(&mut data, count)?;
        for row in 1..=rows {
            control.check()?;
            data.resize(row * rows, empty_pixel);
        }
        Ok(Self { layout, data })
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
    fn dual_bake_maps_reuse_the_charged_png_buffer() {
        let layout = Layout::new(64, 64, Format::Rgba).unwrap();
        let texture_bytes = 2 * layout.working_bytes().unwrap();
        let overhead = size_of::<Image>()
            + size_of::<Texture>()
            + size_of::<TextureId>()
            + size_of::<Vec<u8>>()
            + 2 * size_of::<usize>()
            + 9;
        let max_memory_bytes = texture_bytes + 2 * overhead + size_of::<Sampler>() + 7;
        let mut ledger = ModelLedger::new(&ModelBudget {
            max_memory_bytes,
            max_total_texture_bytes: texture_bytes,
            ..ModelBudget::default()
        });
        let mut scene = Scene::new();
        let mut generated = GeneratedTextures::new(0);
        let control = CsgControl::default();
        let base = BakedPixels::new(64, [0; 4], &mut ledger, control).unwrap();
        let orm = BakedPixels::new(64, [255, 255, 0, 255], &mut ledger, control).unwrap();
        for (name, pixels) in [("base", base), ("orm", orm)] {
            generated
                .register(&mut scene, pixels, name.into(), &mut ledger, control)
                .unwrap();
        }
        assert_eq!(scene.textures.len(), 2);
        assert_eq!(ledger.usage().memory_bytes, max_memory_bytes);
        assert_eq!(ledger.usage().texture_bytes, texture_bytes);
        assert_eq!(
            ledger.charge_memory(1).unwrap_err().kind,
            ModelErrorKind::BudgetExceeded
        );
    }
}
