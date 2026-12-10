use baozi_core::{
    AlphaMode, ColorChannel, ColorInterpretation, ImageId, Material, PbrMetallicRoughness,
    Primitive, Scene, ShadingModel, TextureBinding, TextureId, TextureRole,
};

use crate::PostProcessError;

use super::ProjectMultiviewConfig;
use super::budget::{Buffer, Work};
use super::geometry::{Geometry, Triangle, interpolate};
use super::sampling::{ImageCache, TextureSource, TriangleTexture, linear_rgba};

#[derive(Clone, Copy)]
pub(super) struct DrawMode {
    pub project: bool,
    pub occludes: bool,
}

pub(super) fn draw_mode(
    scene: &Scene,
    primitive: &Primitive,
    config: &ProjectMultiviewConfig,
) -> DrawMode {
    let material = primitive.material.and_then(|id| scene.material(id));
    let occludes =
        material.is_none_or(|material| !matches!(material.alpha_mode, AlphaMode::Blend(_)));
    let emissive = material.is_some_and(|material| {
        material.emissive.iter().any(|&color| color > 0.0)
            || material.binding(TextureRole::Emissive).is_some()
    });
    DrawMode {
        occludes,
        project: occludes && !(config.preserve_emissive() && emissive),
    }
}

#[derive(Clone, Copy)]
pub(super) struct AtlasTextures {
    pub albedo: TextureId,
    pub normal: Option<TextureId>,
    pub roughness: Option<TextureId>,
}

pub(super) fn replace_bindings(material: &mut Material, textures: AtlasTextures, uv_set: u32) {
    let original = factors(Some(material));
    let mut factors = original;
    factors.base_color[..3].fill(1.0);
    if textures.roughness.is_some() {
        factors.metallic = 1.0;
        factors.roughness = 1.0;
        // These source lanes are now part of the combined atlas texture.
        material.bindings.retain(|binding| {
            !matches!(binding.role, TextureRole::Metallic | TextureRole::Roughness)
        });
    }
    material.pbr_metallic_roughness = Some(factors);
    if matches!(
        material.shading_model,
        ShadingModel::PbrSpecularGlossiness | ShadingModel::LegacyPhong
    ) {
        material.shading_model = ShadingModel::PbrMetallicRoughness;
    }
    for (role, texture) in [
        (TextureRole::BaseColor, Some(textures.albedo)),
        (TextureRole::Normal, textures.normal),
        (TextureRole::MetallicRoughness, textures.roughness),
    ] {
        if let Some(texture) = texture {
            material.bindings.retain(|binding| binding.role != role);
            let mut binding = TextureBinding::new(role, texture);
            binding.uv_set = uv_set;
            material.bindings.push(binding);
        }
    }
}

fn factors(material: Option<&Material>) -> PbrMetallicRoughness {
    let Some(material) = material else {
        return PbrMetallicRoughness::default();
    };
    let mut factors = material.pbr_metallic_roughness.unwrap_or_default();
    let specular = material.pbr_specular_glossiness.map(|value| value.diffuse);
    let legacy = material.legacy.map(|value| {
        let [r, g, b] = value.diffuse;
        [r, g, b, value.opacity]
    });
    let metallic = material
        .pbr_metallic_roughness
        .map(|value| value.base_color);
    factors.base_color = match material.shading_model {
        ShadingModel::PbrSpecularGlossiness => specular.or(metallic).or(legacy),
        ShadingModel::LegacyPhong => legacy.or(metallic).or(specular),
        _ => metallic.or(specular).or(legacy),
    }
    .unwrap_or(factors.base_color);
    factors
}

fn base_binding(material: &Material) -> Option<&TextureBinding> {
    let roles = match material.shading_model {
        ShadingModel::PbrSpecularGlossiness | ShadingModel::LegacyPhong => {
            [TextureRole::Diffuse, TextureRole::BaseColor]
        }
        _ => [TextureRole::BaseColor, TextureRole::Diffuse],
    };
    roles.into_iter().find_map(|role| material.binding(role))
}

struct Bindings<'a> {
    base: Option<&'a TextureBinding>,
    metallic_roughness: Option<&'a TextureBinding>,
    metallic: Option<&'a TextureBinding>,
    roughness: Option<&'a TextureBinding>,
}

impl<'a> Bindings<'a> {
    fn new(material: Option<&'a Material>, base: bool, roughness: bool) -> Self {
        let binding = |role| material.filter(|_| roughness).and_then(|m| m.binding(role));
        Self {
            base: material.filter(|_| base).and_then(base_binding),
            metallic_roughness: binding(TextureRole::MetallicRoughness),
            metallic: binding(TextureRole::Metallic),
            roughness: binding(TextureRole::Roughness),
        }
    }

    fn images(&self, scene: &Scene) -> impl Iterator<Item = ImageId> {
        [
            self.base,
            self.metallic_roughness,
            self.metallic,
            self.roughness,
        ]
        .into_iter()
        .flatten()
        .filter_map(|binding| scene.texture(binding.texture).map(|texture| texture.image))
    }
}

pub(super) struct Surface<'a> {
    factors: PbrMetallicRoughness,
    colors: Option<&'a ColorChannel>,
    bake_vertex_rgb: bool,
    cutoff: Option<f32>,
    base: Option<TextureSource<'a>>,
    metallic_roughness: Option<TextureSource<'a>>,
    metallic: Option<TextureSource<'a>>,
    roughness: Option<TextureSource<'a>>,
}

pub(super) fn surfaces<'a>(
    scene: &'a Scene,
    geometry: &Geometry<'_>,
    roughness: bool,
    cache: &'a ImageCache<'_>,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, Surface<'a>>, PostProcessError> {
    let mut output = work.buffer();
    output.reserve(geometry.draws.len())?;
    for draw in &*geometry.draws {
        work.step()?;
        let primitive = geometry.primitive(scene, draw);
        let material = primitive.material.and_then(|id| scene.material(id));
        let cutoff = material.and_then(|material| match material.alpha_mode {
            AlphaMode::Mask { cutoff } => Some(cutoff),
            _ => None,
        });
        let bindings = Bindings::new(
            material,
            draw.mode.project || cutoff.is_some(),
            draw.mode.project && roughness,
        );
        let texture = |binding: Option<&TextureBinding>| {
            binding.and_then(|binding| TextureSource::new(scene, primitive, binding, cache))
        };
        output.push(Surface {
            factors: factors(material),
            colors: primitive.primary_color(),
            bake_vertex_rgb: primitive.material_variants.is_empty(),
            cutoff,
            base: texture(bindings.base),
            metallic_roughness: texture(bindings.metallic_roughness),
            metallic: texture(bindings.metallic),
            roughness: texture(bindings.roughness),
        })?;
    }
    Ok(output)
}

pub(super) fn decode_sources<'a>(
    scene: &Scene,
    geometry: &Geometry<'_>,
    roughness: bool,
    decoder: Option<&super::ImageDecoder>,
    work: &'a Work<'_, '_>,
) -> Result<ImageCache<'a>, PostProcessError> {
    let mut cache = ImageCache::new(scene.images.len(), work)?;
    for draw in &*geometry.draws {
        work.step()?;
        let primitive = geometry.primitive(scene, draw);
        let material = primitive.material.and_then(|id| scene.material(id));
        let mask = material.is_some_and(|m| matches!(m.alpha_mode, AlphaMode::Mask { .. }));
        let bindings = Bindings::new(
            material,
            mask || draw.mode.project,
            roughness && draw.mode.project,
        );
        for image in bindings.images(scene) {
            work.step()?;
            cache.decode(image, &scene[image], decoder, work)?;
        }
    }
    Ok(cache)
}

impl Surface<'_> {
    pub fn masked(&self) -> bool {
        self.cutoff.is_some()
    }

    pub fn triangle(&self, triangle: Triangle) -> SurfaceTriangle<'_> {
        let colors = self.colors.map_or([[1.0; 4]; 3], |channel| {
            triangle.rows(channel.domain).map(|row| {
                linear_rgba(channel.values[row].map(unit), channel.color_space).map(f64::from)
            })
        });
        SurfaceTriangle {
            factors: self.factors,
            colors,
            bake_vertex_rgb: self.bake_vertex_rgb,
            cutoff: self.cutoff,
            base: self.base.and_then(|texture| texture.triangle(triangle)),
            metallic_roughness: self
                .metallic_roughness
                .and_then(|texture| texture.triangle(triangle)),
            metallic: self.metallic.and_then(|texture| texture.triangle(triangle)),
            roughness: self
                .roughness
                .and_then(|texture| texture.triangle(triangle)),
        }
    }
}

pub(super) struct SurfaceTriangle<'a> {
    factors: PbrMetallicRoughness,
    colors: [[f64; 4]; 3],
    bake_vertex_rgb: bool,
    cutoff: Option<f32>,
    base: Option<TriangleTexture<'a>>,
    metallic_roughness: Option<TriangleTexture<'a>>,
    metallic: Option<TriangleTexture<'a>>,
    roughness: Option<TriangleTexture<'a>>,
}

impl SurfaceTriangle<'_> {
    pub fn covered(&self, w: [f64; 3]) -> bool {
        self.cutoff.is_none_or(|cutoff| {
            let alpha = self.base.map_or(1.0, |texture| texture.sample(w)[3]);
            alpha * self.factors.base_color[3] * interpolate(self.colors, w)[3] as f32 >= cutoff
        })
    }

    pub fn albedo(&self, w: [f64; 3], projected: Option<[f32; 3]>) -> [u8; 4] {
        let texel = if projected.is_none() || self.cutoff.is_some() {
            self.base.map_or([1.0; 4], |texture| texture.sample(w))
        } else {
            [1.0; 4]
        };
        let rgb = projected.unwrap_or_else(|| {
            let colors = if self.bake_vertex_rgb {
                interpolate(self.colors, w)
            } else {
                [1.0; 4]
            };
            std::array::from_fn(|i| texel[i] * self.factors.base_color[i] * colors[i] as f32)
        });
        let [r, g, b] = ColorInterpretation::linear_to_srgb_rgb(rgb.map(unit)).map(byte);
        // The original factor and vertex alpha still multiply this texel at render time.
        [r, g, b, byte(texel[3])]
    }

    pub fn metallic_roughness(&self, w: [f64; 3], projected: Option<f32>) -> [u8; 4] {
        let mr = self
            .metallic_roughness
            .map_or([1.0; 4], |tex| tex.sample(w));
        let metallic = self.metallic.map_or(mr[0], |tex| tex.sample(w)[0]);
        let roughness = self.roughness.map_or(mr[1], |tex| tex.sample(w)[0]);
        [
            255,
            byte(projected.unwrap_or(roughness * self.factors.roughness)),
            byte(metallic * self.factors.metallic),
            255,
        ]
    }
}

pub(super) fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(super) fn byte(value: f32) -> u8 {
    (unit(value) * 255.0).round() as u8
}
