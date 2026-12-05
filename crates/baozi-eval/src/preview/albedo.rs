use baozi_core::{
    AlphaMode, AttributeDomain, ColorChannel, ColorInterpretation, Material, Primitive,
    TexcoordChannel, TexcoordValues, TexelFilter, TextureAddressMode, TextureBinding,
    TextureChannel, TextureChannelSwizzle, TextureRole, UvOrigin,
};

use super::scene::SceneInput;
use super::{CoverageReport, PreviewTexture};

const NEUTRAL: [f32; 4] = [0.78, 0.78, 0.78, 1.0];

pub(super) struct PrimitiveAlbedo<'a> {
    factor: [f32; 4],
    cutoff: Option<f32>,
    double_sided: bool,
    colors: Option<&'a ColorChannel>,
    has_binding: bool,
    texture: Option<PrimitiveTexture<'a>>,
}

impl<'a> PrimitiveAlbedo<'a> {
    pub(super) fn new(input: &SceneInput<'a>, primitive: &'a Primitive) -> Self {
        let material = primitive.material.and_then(|id| input.scene.material(id));
        let binding = material.and_then(|material| {
            material
                .binding(TextureRole::BaseColor)
                .or_else(|| material.binding(TextureRole::Diffuse))
        });
        Self {
            factor: material.map_or(NEUTRAL, base_color).map(unit),
            cutoff: match material.map(|material| material.alpha_mode) {
                Some(AlphaMode::Mask { cutoff }) if cutoff.is_finite() => Some(cutoff),
                _ => None,
            },
            double_sided: material.is_some_and(|material| material.double_sided),
            colors: primitive.primary_color(),
            has_binding: binding.is_some(),
            texture: binding.and_then(|binding| PrimitiveTexture::new(input, primitive, binding)),
        }
    }

    pub(super) fn triangle(
        &self,
        corners: [usize; 3],
        vertices: [usize; 3],
        coverage: &mut CoverageReport,
    ) -> AlbedoTriangle<'a> {
        let colors = std::array::from_fn(|i| {
            let color = self
                .colors
                .and_then(|channel| {
                    let index = attribute_index(channel.domain, corners[i], vertices[i])?;
                    let rgba = channel.values.get(index)?.map(unit);
                    Some(to_linear(rgba, channel.color_space))
                })
                .unwrap_or([1.0; 4]);
            std::array::from_fn(|channel| self.factor[channel] * color[channel])
        });
        let texture = self.texture.as_ref().and_then(|source| {
            let [a, b, c] = std::array::from_fn(|i| source.uv(corners[i], vertices[i]));
            Some(TriangleTexture {
                uv: [a?, b?, c?],
                sampling: source.sampling,
            })
        });
        coverage.fallback_texture_triangles += usize::from(self.has_binding && texture.is_none());
        AlbedoTriangle {
            colors,
            texture,
            cutoff: self.cutoff,
            double_sided: self.double_sided,
            sampled: false,
        }
    }
}

fn base_color(material: &Material) -> [f32; 4] {
    if let Some(factors) = material.pbr_metallic_roughness {
        factors.base_color
    } else if let Some(factors) = material.pbr_specular_glossiness {
        factors.diffuse
    } else if let Some(legacy) = material.legacy {
        let [r, g, b] = legacy.diffuse;
        [r, g, b, legacy.opacity]
    } else {
        NEUTRAL
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn to_linear([r, g, b, a]: [f32; 4], interpretation: ColorInterpretation) -> [f32; 4] {
    let [r, g, b] = if interpretation == ColorInterpretation::SrgbColor {
        ColorInterpretation::srgb_to_linear_rgb([r, g, b])
    } else {
        [r, g, b]
    };
    [r, g, b, a]
}

fn attribute_index(domain: AttributeDomain, corner: usize, vertex: usize) -> Option<usize> {
    match domain {
        AttributeDomain::Corner => Some(corner),
        AttributeDomain::Vertex => Some(vertex),
        _ => None,
    }
}

struct PrimitiveTexture<'a> {
    channel: &'a TexcoordChannel,
    jacobian: [[f64; 2]; 2],
    translation: [f64; 2],
    flip_v: bool,
    sampling: TextureSampling<'a>,
}

impl<'a> PrimitiveTexture<'a> {
    fn new(
        input: &SceneInput<'a>,
        primitive: &'a Primitive,
        binding: &TextureBinding,
    ) -> Option<Self> {
        let texture = input.scene.texture(binding.texture)?;
        if input.textures.unsupported_images.contains(&texture.image)
            || !binding.transform.is_valid()
        {
            return None;
        }
        let image = input.textures.images.get(&texture.image)?;
        let channel = primitive.texcoord(binding.uv_set)?;
        let sampler = texture.sampler.and_then(|id| input.scene.sampler(id));
        let (jacobian, translation) = binding.transform.to_affine2d();
        Some(Self {
            channel,
            jacobian,
            translation,
            flip_v: input.scene.space.uv_origin == Some(UvOrigin::BottomLeft),
            sampling: TextureSampling {
                image,
                address: sampler.map_or([TextureAddressMode::Repeat; 2], |s| {
                    [s.address_u, s.address_v]
                }),
                nearest: sampler.is_some_and(|s| s.magnification == TexelFilter::Nearest),
                interpretation: binding.color_interpretation,
                swizzle: binding.swizzle,
            },
        })
    }

    fn uv(&self, corner: usize, vertex: usize) -> Option<[f64; 2]> {
        let index = attribute_index(self.channel.domain, corner, vertex)?;
        let [u, v] = match &self.channel.values {
            TexcoordValues::Vec2(values) => *values.get(index)?,
            TexcoordValues::Vec3(values) => {
                let [u, v, _] = *values.get(index)?;
                [u, v]
            }
            _ => return None,
        }
        .map(f64::from);
        let [[a, b], [c, d]] = self.jacobian;
        let [tx, ty] = self.translation;
        let [u, v] = [a * u + b * v + tx, c * u + d * v + ty];
        // Bindings are authored in the scene's UV space. Convert to image row order after transforming.
        (u.is_finite() && v.is_finite()).then_some([u, if self.flip_v { 1.0 - v } else { v }])
    }
}

pub(super) struct AlbedoTriangle<'a> {
    colors: [[f32; 4]; 3],
    texture: Option<TriangleTexture<'a>>,
    cutoff: Option<f32>,
    pub(super) double_sided: bool,
    sampled: bool,
}

impl AlbedoTriangle<'_> {
    pub(super) fn color(&self, [_, b, c]: [f64; 3]) -> Option<[f32; 3]> {
        let [r, g, b_color, alpha] = interpolate(self.colors, b as f32, c as f32);
        let [tr, tg, tb, ta] = self.texture.as_ref().map_or([1.0; 4], |texture| {
            let [a_uv, b_uv, c_uv] = texture.uv;
            let uv = std::array::from_fn(|i| {
                a_uv[i] + (b_uv[i] - a_uv[i]) * b + (c_uv[i] - a_uv[i]) * c
            });
            texture.sampling.sample(uv)
        });
        if self.cutoff.is_some_and(|cutoff| alpha * ta < cutoff) {
            return None;
        }
        Some([r * tr, g * tg, b_color * tb])
    }

    pub(super) fn record_sample(&mut self) -> bool {
        if self.texture.is_some() && !self.sampled {
            self.sampled = true;
            return true;
        }
        false
    }
}

fn interpolate([a, b, c]: [[f32; 4]; 3], u: f32, v: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u + (c[i] - a[i]) * v)
}

struct TriangleTexture<'a> {
    uv: [[f64; 2]; 3],
    sampling: TextureSampling<'a>,
}

#[derive(Clone, Copy)]
struct TextureSampling<'a> {
    image: &'a PreviewTexture,
    address: [TextureAddressMode; 2],
    nearest: bool,
    interpretation: ColorInterpretation,
    swizzle: TextureChannelSwizzle,
}

impl TextureSampling<'_> {
    fn sample(self, [u, v]: [f64; 2]) -> [f32; 4] {
        let [wrap_u, wrap_v] = self.address;
        let [width, height] = [self.image.width, self.image.height];
        let x = texel_position(u, width, wrap_u);
        let y = texel_position(v, height, wrap_v);
        if self.nearest {
            return self.texel(
                texel_index(x.floor() as i64, width, wrap_u),
                texel_index(y.floor() as i64, height, wrap_v),
            );
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (tx, ty) = ((x - left) as f32, (y - top) as f32);
        let [x0, x1] = [left as i64, left as i64 + 1].map(|i| texel_index(i, width, wrap_u));
        let [y0, y1] = [top as i64, top as i64 + 1].map(|i| texel_index(i, height, wrap_v));
        let top_left = self.texel(x0, y0);
        let top_right = self.texel(x1, y0);
        let bottom_left = self.texel(x0, y1);
        let bottom_right = self.texel(x1, y1);
        std::array::from_fn(|i| {
            let top = top_left[i] + tx * (top_right[i] - top_left[i]);
            let bottom = bottom_left[i] + tx * (bottom_right[i] - bottom_left[i]);
            top + ty * (bottom - top)
        })
    }

    fn texel(self, x: usize, y: usize) -> [f32; 4] {
        let start = (y * self.image.width as usize + x) * 4;
        let rgba = &self.image.rgba[start..start + 4];
        let mut color = [1.0; 4];
        for (lane, channel) in color.iter_mut().zip(self.swizzle.as_slice()) {
            let byte = match channel {
                TextureChannel::Red => rgba[0],
                TextureChannel::Green => rgba[1],
                TextureChannel::Blue => rgba[2],
                TextureChannel::Alpha => rgba[3],
                TextureChannel::Zero => 0,
                TextureChannel::One => 255,
            };
            *lane = f32::from(byte) / 255.0;
        }
        to_linear(color, self.interpretation)
    }
}

fn texel_position(uv: f64, size: u32, address: TextureAddressMode) -> f64 {
    let uv = match address {
        TextureAddressMode::Repeat => uv.rem_euclid(1.0),
        TextureAddressMode::MirroredRepeat => 1.0 - (uv.rem_euclid(2.0) - 1.0).abs(),
        _ => uv.clamp(0.0, 1.0),
    };
    uv * f64::from(size)
}

fn texel_index(index: i64, size: u32, address: TextureAddressMode) -> usize {
    let size = i64::from(size);
    (if address == TextureAddressMode::Repeat {
        index.rem_euclid(size)
    } else {
        index.clamp(0, size - 1)
    }) as usize
}
