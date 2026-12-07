use baozi_core::{
    AlphaMode, AttributeDomain, ColorChannel, ColorInterpretation, Material, Primitive,
    ShadingModel, TexcoordChannel, TexcoordValues, TexelFilter, TextureAddressMode, TextureBinding,
    TextureBlendOp, TextureChannel, TextureChannelSwizzle, TextureRole, UvOrigin,
};

use super::clip::Barycentric;
use super::scene::SceneInput;
use super::{CoverageReport, PreviewTexture};

const NEUTRAL: [f32; 4] = [0.78, 0.78, 0.78, 1.0];

pub(super) struct PrimitiveAlbedo<'a> {
    pub(super) factor: [f32; 4],
    pub(super) cutoff: Option<f32>,
    double_sided: bool,
    colors: Option<&'a ColorChannel>,
    has_binding: bool,
    texture: Option<PrimitiveTexture<'a>>,
}

impl<'a> PrimitiveAlbedo<'a> {
    pub(super) fn new(input: &SceneInput<'a>, primitive: &'a Primitive) -> Self {
        let material = primitive.material.and_then(|id| input.scene.material(id));
        Self::with_binding(
            input,
            primitive,
            material,
            material.and_then(albedo_texture_binding),
        )
    }

    pub(super) fn with_binding(
        input: &SceneInput<'a>,
        primitive: &'a Primitive,
        material: Option<&Material>,
        binding: Option<&TextureBinding>,
    ) -> Self {
        Self {
            factor: material
                .and_then(|m| base_color(m, None))
                .unwrap_or(NEUTRAL)
                .map(unit),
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
        face_index: usize,
        corners: [usize; 3],
        vertices: [usize; 3],
        coverage: &mut CoverageReport,
    ) -> AlbedoTriangle<'a> {
        let (triangle, missing_texture) = self.sample_triangle(face_index, corners, vertices);
        coverage.fallback_texture_triangles += usize::from(missing_texture);
        triangle
    }

    pub(super) fn sample_triangle(
        &self,
        face_index: usize,
        corners: [usize; 3],
        vertices: [usize; 3],
    ) -> (AlbedoTriangle<'a>, bool) {
        let colors = std::array::from_fn(|i| {
            let color = self
                .colors
                .and_then(|channel| {
                    let index =
                        attribute_index(channel.domain, face_index, corners[i], vertices[i])?;
                    let rgba = channel.values.get(index)?.map(unit);
                    Some(to_linear(rgba, channel.color_space))
                })
                .unwrap_or([1.0; 4]);
            std::array::from_fn(|channel| self.factor[channel] * color[channel])
        });
        let texture = self
            .texture
            .as_ref()
            .and_then(|source| source.triangle(face_index, corners, vertices));
        let missing_texture = self.has_binding && texture.is_none();
        (
            AlbedoTriangle {
                colors,
                texture,
                cutoff: self.cutoff,
                double_sided: self.double_sided,
                sampled: false,
            },
            missing_texture,
        )
    }
}

pub(super) fn albedo_texture_binding(material: &Material) -> Option<&TextureBinding> {
    let roles = match material.shading_model {
        ShadingModel::PbrSpecularGlossiness | ShadingModel::LegacyPhong => {
            [TextureRole::Diffuse, TextureRole::BaseColor]
        }
        _ => [TextureRole::BaseColor, TextureRole::Diffuse],
    };
    roles.into_iter().find_map(|role| material.binding(role))
}

/// Returns the base-color or diffuse texture supported by a single-layer renderer.
///
/// The error identifies the role of a binding that requires unsupported compositing.
/// Other texture roles do not participate in base color.
pub fn comparison_base_color_binding(
    material: &Material,
) -> Result<Option<&TextureBinding>, TextureRole> {
    let mut base = None;
    for binding in &material.bindings {
        if !matches!(binding.role, TextureRole::BaseColor | TextureRole::Diffuse) {
            continue;
        }
        if !matches!(
            binding.blend_op,
            TextureBlendOp::Replace | TextureBlendOp::Multiply
        ) || base.replace(binding).is_some()
        {
            return Err(binding.role);
        }
    }
    Ok(base)
}

pub(super) fn base_color(
    material: &Material,
    sampled_base_color: Option<[f32; 4]>,
) -> Option<[f32; 4]> {
    let metallic = sampled_base_color.or_else(|| {
        material
            .pbr_metallic_roughness
            .map(|factors| factors.base_color)
    });
    let diffuse = material
        .pbr_specular_glossiness
        .map(|factors| factors.diffuse);
    let legacy = material.legacy.map(|legacy| {
        let [r, g, b] = legacy.diffuse;
        [r, g, b, legacy.opacity]
    });
    match material.shading_model {
        ShadingModel::PbrSpecularGlossiness => diffuse.or(metallic),
        ShadingModel::LegacyPhong => legacy.or(metallic),
        _ => metallic.or(diffuse).or(legacy),
    }
}

pub(super) fn unit(value: f32) -> f32 {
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

pub(super) fn attribute_index(
    domain: AttributeDomain,
    face_index: usize,
    corner: usize,
    vertex: usize,
) -> Option<usize> {
    match domain {
        AttributeDomain::Face => Some(face_index),
        AttributeDomain::Corner => Some(corner),
        AttributeDomain::Vertex => Some(vertex),
        _ => None,
    }
}

pub(super) struct PrimitiveTexture<'a> {
    channel: &'a TexcoordChannel,
    jacobian: [[f64; 2]; 2],
    translation: [f64; 2],
    flip_v: bool,
    sampling: TextureSampling<'a>,
}

impl<'a> PrimitiveTexture<'a> {
    pub(super) fn new(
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
                strength: if binding.strength.is_finite() {
                    unit(binding.strength)
                } else {
                    1.0
                },
            },
        })
    }

    fn uv(&self, face_index: usize, corner: usize, vertex: usize) -> Option<[f64; 2]> {
        let index = attribute_index(self.channel.domain, face_index, corner, vertex)?;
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

    pub(super) fn triangle(
        &self,
        face_index: usize,
        corners: [usize; 3],
        vertices: [usize; 3],
    ) -> Option<TriangleTexture<'a>> {
        let [first, second, third] =
            std::array::from_fn(|i| self.uv(face_index, corners[i], vertices[i]));
        Some(TriangleTexture {
            uv: [first?, second?, third?],
            sampling: self.sampling,
        })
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
    pub(super) fn clip(&mut self, weights: Barycentric) {
        self.colors = weights.narrow(self.colors);
        if let Some(texture) = &mut self.texture {
            texture.uv = weights.wide(texture.uv);
        }
    }

    pub(super) fn has_texture(&self) -> bool {
        self.texture.is_some()
    }

    pub(super) fn color(&self, weights: [f64; 3], sampled: &mut bool) -> Option<[f32; 3]> {
        let [red, green, blue, alpha] = self.rgba(weights, sampled);
        if self.cutoff.is_some_and(|cutoff| alpha < cutoff) {
            return None;
        }
        Some([red, green, blue])
    }

    pub(super) fn rgba(&self, [_, b, c]: [f64; 3], sampled: &mut bool) -> [f32; 4] {
        let [r, g, b_color, alpha] = interpolate(self.colors, b as f32, c as f32);
        let sample = self.texture.as_ref().and_then(|texture| {
            let [r, g, b, a] = texture.sample([0.0, b, c])?;
            // ADR 0012 applies binding strength to linear RGB only.
            let strength = texture.sampling.strength;
            Some([r * strength, g * strength, b * strength, a])
        });
        *sampled |= sample.is_some();
        let [tr, tg, tb, ta] = sample.unwrap_or([1.0; 4]);
        [r * tr, g * tg, b_color * tb, alpha * ta]
    }

    pub(super) fn record_sample(&mut self) -> bool {
        !std::mem::replace(&mut self.sampled, true)
    }
}

fn interpolate([a, b, c]: [[f32; 4]; 3], u: f32, v: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u + (c[i] - a[i]) * v)
}

pub(super) struct TriangleTexture<'a> {
    pub(super) uv: [[f64; 2]; 3],
    sampling: TextureSampling<'a>,
}

impl TriangleTexture<'_> {
    pub(super) fn sample(&self, [_, b, c]: [f64; 3]) -> Option<[f32; 4]> {
        let [a_uv, b_uv, c_uv] = self.uv;
        self.sampling.sample(std::array::from_fn(|i| {
            a_uv[i] + (b_uv[i] - a_uv[i]) * b + (c_uv[i] - a_uv[i]) * c
        }))
    }
}

#[derive(Clone, Copy)]
struct TextureSampling<'a> {
    image: &'a PreviewTexture,
    address: [TextureAddressMode; 2],
    nearest: bool,
    interpretation: ColorInterpretation,
    swizzle: TextureChannelSwizzle,
    strength: f32,
}

impl TextureSampling<'_> {
    fn sample(self, [u, v]: [f64; 2]) -> Option<[f32; 4]> {
        let [wrap_u, wrap_v] = self.address;
        if outside_decal(u, wrap_u) || outside_decal(v, wrap_v) {
            return None;
        }
        let [width, height] = [self.image.width, self.image.height];
        let x = texel_position(u, width, wrap_u);
        let y = texel_position(v, height, wrap_v);
        if self.nearest {
            return Some(self.texel(
                texel_index(x.floor() as i64, width, wrap_u),
                texel_index(y.floor() as i64, height, wrap_v),
            ));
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
        Some(std::array::from_fn(|i| {
            let top = top_left[i] + tx * (top_right[i] - top_left[i]);
            let bottom = bottom_left[i] + tx * (bottom_right[i] - bottom_left[i]);
            top + ty * (bottom - top)
        }))
    }

    fn texel(self, x: Option<usize>, y: Option<usize>) -> [f32; 4] {
        let (Some(x), Some(y)) = (x, y) else {
            return [0.0; 4];
        };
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

fn outside_decal(uv: f64, address: TextureAddressMode) -> bool {
    address == TextureAddressMode::Decal && !(0.0..=1.0).contains(&uv)
}

fn texel_position(uv: f64, size: u32, address: TextureAddressMode) -> f64 {
    let size = f64::from(size);
    let uv = match address {
        TextureAddressMode::Repeat => uv.rem_euclid(1.0),
        TextureAddressMode::MirroredRepeat => 1.0 - (uv.rem_euclid(2.0) - 1.0).abs(),
        // One texel past either edge is enough for a fully outside footprint.
        TextureAddressMode::ClampToBorder => return (uv * size).clamp(-1.0, size + 1.0),
        _ => uv.clamp(0.0, 1.0),
    };
    uv * size
}

fn texel_index(index: i64, size: u32, address: TextureAddressMode) -> Option<usize> {
    let size = i64::from(size);
    let index = match address {
        TextureAddressMode::Repeat => index.rem_euclid(size),
        TextureAddressMode::ClampToBorder if !(0..size).contains(&index) => return None,
        _ => index.clamp(0, size - 1),
    };
    Some(index as usize)
}
