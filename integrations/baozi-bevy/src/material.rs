use baozi::{
    ImportLimits, Scene,
    image_codec::DecodeLimits,
    scene::{
        AlphaMode as BaoziAlphaMode, BlendMode, Image as BaoziImage, Material, MaterialId, Sampler,
        ShadingModel, TextureBinding, TextureRole,
    },
};
use bevy::{asset::LoadContext, prelude::*, render::render_resource::Face};

use crate::{BaoziLoadError, labeled, report::ProjectionDiagnostics};

mod textures;

pub(crate) use textures::DecodeImages;
use textures::{ImagePlan, ImageUpload, Slot};

pub(crate) struct MaterialAssets {
    authored: Vec<Handle<StandardMaterial>>,
    fallback: Handle<StandardMaterial>,
    uploads: Vec<ImageUpload>,
}

impl MaterialAssets {
    pub(crate) fn get(&self, id: Option<MaterialId>) -> &Handle<StandardMaterial> {
        id.map_or(&self.fallback, |id| &self.authored[id.index()])
    }

    pub(crate) fn finish_images(
        self,
        images: Vec<BaoziImage>,
        samplers: &[Sampler],
        limits: &ImportLimits,
        context: &mut LoadContext<'_>,
    ) -> Result<(), BaoziLoadError> {
        textures::finish_images(
            &self.uploads,
            images,
            samplers,
            DecodeLimits::from_import_limits(*limits),
            context,
        )
    }
}

pub(crate) fn project(
    source: &Scene,
    context: &mut LoadContext<'_>,
    limits: &ImportLimits,
    warnings: &mut ProjectionDiagnostics<'_>,
) -> Result<MaterialAssets, BaoziLoadError> {
    let mut images = ImagePlan::new(source, limits.max_image_bytes);
    let mut authored = Vec::with_capacity(source.materials.len());
    for (index, material) in source.materials.iter().enumerate() {
        let value = material_asset(material, &mut images, context, warnings)?;
        authored.push(labeled(context, format!("Material{index}"), value));
    }
    Ok(MaterialAssets {
        authored,
        fallback: labeled(
            context,
            "MaterialDefault".into(),
            StandardMaterial::default(),
        ),
        uploads: images.uploads,
    })
}

fn material_asset<'a>(
    material: &'a Material,
    images: &mut ImagePlan<'a>,
    context: &mut LoadContext<'_>,
    warnings: &mut ProjectionDiagnostics<'_>,
) -> Result<StandardMaterial, BaoziLoadError> {
    let factors = material.pbr_metallic_roughness.unwrap_or_default();
    let [red, green, blue, alpha] = factors.base_color;
    let mut out = StandardMaterial {
        base_color: Color::linear_rgba(red, green, blue, alpha),
        metallic: factors.metallic,
        perceptual_roughness: factors.roughness,
        alpha_mode: match material.alpha_mode {
            BaoziAlphaMode::Opaque => AlphaMode::Opaque,
            BaoziAlphaMode::Mask { cutoff } => AlphaMode::Mask(cutoff),
            BaoziAlphaMode::Blend(BlendMode::Alpha) => AlphaMode::Blend,
            BaoziAlphaMode::Blend(BlendMode::PremultipliedAlpha) => AlphaMode::Premultiplied,
            BaoziAlphaMode::Blend(BlendMode::Additive) => AlphaMode::Add,
            BaoziAlphaMode::Blend(BlendMode::Multiply) => AlphaMode::Multiply,
            _ => return Err(BaoziLoadError::Projection("unknown alpha mode".into())),
        },
        unlit: material.shading_model == ShadingModel::Unlit,
        double_sided: material.double_sided,
        cull_mode: (!material.double_sided).then_some(Face::Back),
        ..default()
    };
    if let Some(ior) = material.ior {
        let ratio = (f64::from(ior) - 1.0) / (f64::from(ior) + 1.0);
        out.reflectance = (ratio.abs() / 0.4) as f32;
        if ior > 0.0 {
            out.ior = ior;
        }
    }
    if let Some(transmission) = material.transmission {
        out.specular_transmission = transmission.factor;
    }
    if let Some(clearcoat) = material.clearcoat {
        out.clearcoat = clearcoat.factor;
        out.clearcoat_perceptual_roughness = clearcoat.roughness;
    }
    let bindings = Bindings::new(material, warnings);
    let mut emissive_gain = 1.0;
    let mut uv_transform = None;
    for (slot, binding) in [
        (Slot::Color, bindings.base_color.or(bindings.diffuse)),
        (Slot::Emissive, bindings.emissive),
        (Slot::MetallicRoughness, bindings.packed),
        (Slot::Normal, bindings.normal),
        (Slot::Occlusion, bindings.occlusion),
    ] {
        if slot == Slot::MetallicRoughness && binding.is_none() {
            let metallic = images.resolve(material, bindings.metallic, uv_transform, warnings)?;
            let mut roughness =
                images.resolve(material, bindings.roughness, uv_transform, warnings)?;
            if let (Some(metallic), Some(other)) = (metallic, roughness)
                && !metallic.can_pack_with(other)
            {
                warn_binding(
                    warnings,
                    material,
                    TextureRole::Roughness,
                    "cannot pack with the metallic texture (UVs, sampler or dimensions differ)",
                );
                roughness = None;
            }
            if let Some(first) = metallic.or(roughness) {
                out.metallic_roughness_texture =
                    Some(images.pack(first, metallic, roughness, context)?);
                out.metallic_roughness_channel = first.channel();
                uv_transform = Some(first.transform);
            }
            continue;
        }
        let Some(input) = images.resolve(material, binding, uv_transform, warnings)? else {
            continue;
        };
        let image = images.get(input, slot, context)?;
        uv_transform = Some(input.transform);
        match slot {
            Slot::Color => {
                out.base_color_texture = Some(image);
                out.base_color_channel = input.channel();
            }
            Slot::Emissive => {
                out.emissive_texture = Some(image);
                out.emissive_channel = input.channel();
                emissive_gain = input.binding.strength;
            }
            Slot::MetallicRoughness => {
                out.metallic_roughness_texture = Some(image);
                out.metallic_roughness_channel = input.channel();
            }
            Slot::Normal => {
                out.normal_map_texture = Some(image);
                out.normal_map_channel = input.channel();
            }
            Slot::Occlusion => {
                out.occlusion_texture = Some(image);
                out.occlusion_channel = input.channel();
            }
        }
    }
    out.emissive = emission(material, emissive_gain)?;
    if let Some(transform) = uv_transform {
        out.uv_transform = transform;
    }
    Ok(out)
}

fn emission(material: &Material, gain: f32) -> Result<LinearRgba, BaoziLoadError> {
    let multiplier = f64::from(material.emissive_strength) * f64::from(gain);
    let channels = material
        .emissive
        .map(|part| (f64::from(part) * multiplier) as f32);
    if !channels.into_iter().all(f32::is_finite) {
        return Err(BaoziLoadError::Projection("emission exceeds f32".into()));
    }
    let [red, green, blue] = channels;
    Ok(LinearRgba::rgb(red, green, blue))
}

#[derive(Default)]
struct Bindings<'a> {
    base_color: Option<&'a TextureBinding>,
    diffuse: Option<&'a TextureBinding>,
    emissive: Option<&'a TextureBinding>,
    packed: Option<&'a TextureBinding>,
    metallic: Option<&'a TextureBinding>,
    roughness: Option<&'a TextureBinding>,
    normal: Option<&'a TextureBinding>,
    occlusion: Option<&'a TextureBinding>,
}

impl<'a> Bindings<'a> {
    fn new(material: &'a Material, warnings: &mut ProjectionDiagnostics<'_>) -> Self {
        let mut slots = Self::default();
        for binding in &material.bindings {
            let slot = match binding.role {
                TextureRole::BaseColor => &mut slots.base_color,
                TextureRole::Diffuse => &mut slots.diffuse,
                TextureRole::Emissive => &mut slots.emissive,
                TextureRole::MetallicRoughness => &mut slots.packed,
                TextureRole::Metallic => &mut slots.metallic,
                TextureRole::Roughness => &mut slots.roughness,
                TextureRole::Normal => &mut slots.normal,
                TextureRole::Occlusion => &mut slots.occlusion,
                _ => {
                    warn_binding(
                        warnings,
                        material,
                        binding.role,
                        "not projected to StandardMaterial",
                    );
                    continue;
                }
            };
            if slot.is_some() {
                warn_binding(
                    warnings,
                    material,
                    binding.role,
                    "only the first layer is considered",
                );
            } else {
                *slot = Some(binding);
            }
        }
        if slots.base_color.is_some() && slots.diffuse.is_some() {
            warn_binding(
                warnings,
                material,
                TextureRole::Diffuse,
                "the base color texture takes precedence",
            );
        }
        if slots.packed.is_some() {
            for binding in [slots.metallic, slots.roughness].into_iter().flatten() {
                warn_binding(
                    warnings,
                    material,
                    binding.role,
                    "the packed metallic-roughness texture takes precedence",
                );
            }
        }
        slots
    }
}

fn warn_binding(
    warnings: &mut ProjectionDiagnostics<'_>,
    material: &Material,
    role: TextureRole,
    reason: &str,
) {
    let message = format_args!(
        "Baozi material {:?}, {role:?} texture: {reason}",
        material.name
    );
    bevy::log::warn!("{message}");
    warnings.warning("bevy-material-texture", message);
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
    };

    use baozi::{AssetPath, scene::TextureId};
    use bevy::log::{Level, tracing, tracing_subscriber};

    use super::*;

    struct LogCapture(Arc<Mutex<Vec<u8>>>);

    impl Write for LogCapture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn selected_diffuse_warns_about_extra_layers_and_unmapped_roles() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let output = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(Level::WARN)
            .without_time()
            .with_ansi(false)
            .with_writer(move || LogCapture(output.clone()))
            .finish();
        let mut material = Material::default();
        for (index, role) in [
            TextureRole::Diffuse,
            TextureRole::Diffuse,
            TextureRole::Opacity,
            TextureRole::Height,
        ]
        .into_iter()
        .enumerate()
        {
            material
                .bindings
                .push(TextureBinding::new(role, TextureId(index as u32)));
        }
        let mut warnings =
            ProjectionDiagnostics::new(None, AssetPath::new("model.obj").unwrap(), 0);
        tracing::subscriber::with_default(subscriber, || {
            let slots = Bindings::new(&material, &mut warnings);
            assert_eq!(slots.diffuse.unwrap().texture, TextureId(0));
        });
        let log = log.lock().unwrap();
        let log = std::str::from_utf8(&log).unwrap();
        assert_eq!(log.matches("Diffuse texture:").count(), 1);
        assert!(log.contains("Opacity texture: not projected"));
        assert!(log.contains("Height texture: not projected"));
    }
}

#[cfg(test)]
mod upload_tests;
