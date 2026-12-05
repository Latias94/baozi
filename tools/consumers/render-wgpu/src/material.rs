use baozi::scene::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, Material, Primitive, ShadingModel,
    TexcoordValues, TextureBinding, TextureBlendOp, TextureChannel, TextureRole, UvOrigin,
};
use bytemuck::{Pod, Zeroable};

use crate::{Error, RenderMode, Result};

pub(crate) const BASE: usize = 0;
pub(crate) const MR: usize = 1;
pub(crate) const NORMAL: usize = 2;
pub(crate) const EMISSION: usize = 3;
pub(crate) const OCCLUSION: usize = 4;
pub(crate) const SLOTS: usize = 5;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct MaterialUniform {
    base: [f32; 4],
    emissive_metallic: [f32; 4],
    parameters: [f32; 4],
    flags: [u32; 4],
    textures: [[u32; 4]; SLOTS],
    normal_tangent_frame: [f32; 4],
}

pub(crate) struct Surface<'a> {
    pub uniform: MaterialUniform,
    pub bindings: [Option<&'a TextureBinding>; SLOTS],
    pub blend: bool,
    pub double_sided: bool,
}

impl<'a> Surface<'a> {
    pub fn new(material: &'a Material, draw_id: u32, mode: RenderMode) -> Result<Self> {
        let albedo = mode == RenderMode::UnlitAlbedo;
        let unlit = material.shading_model == ShadingModel::Unlit;
        let pbr = material.pbr_metallic_roughness.unwrap_or_default();
        let base = material
            .pbr_metallic_roughness
            .map(|factors| factors.base_color);
        let diffuse = material
            .pbr_specular_glossiness
            .map(|factors| factors.diffuse);
        let legacy = material.legacy.map(|factors| {
            let [red, green, blue] = factors.diffuse;
            [red, green, blue, factors.opacity]
        });
        let base = match material.shading_model {
            ShadingModel::PbrSpecularGlossiness => diffuse.or(base),
            ShadingModel::LegacyPhong => legacy.or(base),
            _ if albedo => base.or(diffuse).or(legacy),
            _ => base,
        };
        let base = base.unwrap_or(pbr.base_color);
        let base = if albedo { base.map(unit) } else { base };
        let metallic = if material.shading_model == ShadingModel::PbrMetallicRoughness {
            pbr.metallic
        } else {
            0.0
        };
        let [red, green, blue] = material
            .emissive
            .map(|channel| channel * material.emissive_strength);
        let (alpha_mode, cutoff) = match material.alpha_mode {
            AlphaMode::Opaque => (0, 0.0),
            AlphaMode::Mask { cutoff } => (1, cutoff),
            AlphaMode::Blend(_) if albedo => {
                return Err(Error::Scene(
                    "albedo comparison does not support alpha blending".into(),
                ));
            }
            AlphaMode::Blend(BlendMode::Alpha) => (2, 0.0),
            AlphaMode::Blend(mode) => {
                return Err(Error::Scene(format!("unsupported blend mode {mode:?}")));
            }
            _ => return Err(Error::Scene("unsupported alpha mode".into())),
        };
        let mut surface = Self {
            uniform: MaterialUniform {
                base,
                emissive_metallic: [red, green, blue, metallic],
                parameters: [pbr.roughness, cutoff, 0.0, 0.0],
                flags: [u32::from(unlit), alpha_mode, draw_id, 0],
                textures: [[0; 4]; SLOTS],
                normal_tangent_frame: [0.0; 4],
            },
            bindings: [None; SLOTS],
            blend: alpha_mode == 2,
            double_sided: material.double_sided,
        };
        if albedo {
            let roles = match material.shading_model {
                ShadingModel::PbrSpecularGlossiness | ShadingModel::LegacyPhong => {
                    [TextureRole::Diffuse, TextureRole::BaseColor]
                }
                _ => [TextureRole::BaseColor, TextureRole::Diffuse],
            };
            if let Some(binding) = roles.into_iter().find_map(|role| material.binding(role)) {
                surface.bindings[BASE] = Some(binding);
                let strength = if binding.strength.is_finite() {
                    unit(binding.strength)
                } else {
                    1.0
                };
                surface.uniform.textures[BASE] = [1, 0, 0, strength.to_bits()];
            }
            return Ok(surface);
        }
        for binding in &material.bindings {
            let slot = match binding.role {
                TextureRole::BaseColor | TextureRole::Diffuse => BASE,
                _ if unlit => continue,
                TextureRole::MetallicRoughness => MR,
                TextureRole::Normal => NORMAL,
                TextureRole::Emissive if red != 0.0 || green != 0.0 || blue != 0.0 => EMISSION,
                TextureRole::Occlusion => OCCLUSION,
                _ => continue,
            };
            if !matches!(
                binding.blend_op,
                TextureBlendOp::Replace | TextureBlendOp::Multiply
            ) || surface.bindings[slot].replace(binding).is_some()
            {
                return Err(Error::Scene(format!(
                    "unsupported texture layering for {:?}",
                    binding.role
                )));
            }
            let mut selection = [TextureChannel::One; 4];
            let channels = binding.swizzle.as_slice();
            selection[..channels.len()].copy_from_slice(channels);
            let codes = selection
                .into_iter()
                .enumerate()
                .fold(0, |bits, (index, lane)| {
                    let code = match lane {
                        TextureChannel::Red => 0,
                        TextureChannel::Green => 1,
                        TextureChannel::Blue => 2,
                        TextureChannel::Alpha => 3,
                        TextureChannel::Zero => 4,
                        TextureChannel::One => 5,
                    };
                    bits | (code << (index * 4))
                });
            surface.uniform.textures[slot] =
                [1, codes, channels.len() as u32, binding.strength.to_bits()];
        }
        Ok(surface)
    }

    pub fn set_normal_tangent_frame(&mut self, frame: [f32; 4]) {
        self.uniform.normal_tangent_frame = frame;
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub(crate) struct UvChannel<'a> {
    values: &'a TexcoordValues,
    rows: [[f64; 2]; 2],
    offset: [f64; 2],
    origin: Option<UvOrigin>,
}

impl<'a> UvChannel<'a> {
    pub fn new(
        primitive: &'a Primitive,
        binding: &TextureBinding,
        origin: Option<UvOrigin>,
    ) -> Result<Self> {
        let name = format!("TEXCOORD_{}", binding.uv_set);
        let channel = primitive
            .texcoord(binding.uv_set)
            .ok_or_else(|| Error::Scene(format!("missing {name} for {:?}", binding.role)))?;
        if channel.domain != AttributeDomain::Vertex
            || channel.values.len() != primitive.positions.len()
        {
            return Err(Error::Scene(format!("{name} is not in the vertex domain")));
        }
        if !matches!(
            channel.values,
            TexcoordValues::Vec2(_) | TexcoordValues::Vec3(_)
        ) {
            return Err(Error::Scene(format!("unsupported {name} encoding")));
        }
        let (rows, offset) = binding.transform.to_affine2d();
        Ok(Self {
            values: &channel.values,
            rows,
            offset,
            origin,
        })
    }

    pub fn get(&self, index: usize) -> [f32; 2] {
        let [u, v] = match self.values {
            TexcoordValues::Vec2(values) => values[index],
            TexcoordValues::Vec3(values) => [values[index][0], values[index][1]],
            _ => unreachable!("only supported UV encodings are admitted"),
        }
        .map(f64::from);
        let [u, v] = std::array::from_fn(|row| {
            self.rows[row][0] * u + self.rows[row][1] * v + self.offset[row]
        });
        [
            u as f32,
            if self.origin == Some(UvOrigin::BottomLeft) {
                1.0 - v
            } else {
                v
            } as f32,
        ]
    }

    /// Returns the direction of the sampled U axis in tangent space and the UV orientation.
    pub fn tangent_frame(&self, primitive: &Primitive) -> [f32; 4] {
        let tangent_uv_set = primitive
            .tangents
            .as_ref()
            .and_then(|tangent| tangent.uv_set());
        if tangent_uv_set.is_some_and(|set| {
            !primitive
                .texcoord(set)
                .is_some_and(|channel| std::ptr::eq(&channel.values, self.values))
        }) {
            return [0.0; 4];
        }
        let [[u_from_u, u_from_v], [v_from_u, v_from_v]] = self.rows;
        let determinant = u_from_u * v_from_v - u_from_v * v_from_u;
        if determinant == 0.0 {
            return [0.0; 4];
        }
        let uv_orientation = determinant.signum();
        let scale = v_from_u.abs().max(v_from_v.abs());
        let image_up = if self.origin == Some(UvOrigin::BottomLeft) {
            1.0
        } else {
            -1.0
        };
        [
            (v_from_v * uv_orientation / scale) as f32,
            (-v_from_u * uv_orientation * image_up / scale) as f32,
            uv_orientation as f32,
            0.0,
        ]
    }
}

pub(crate) fn color_channel(primitive: &Primitive) -> Result<Option<&baozi::scene::ColorChannel>> {
    let color = primitive
        .colors
        .iter()
        .find(|color| color.name.as_deref() == Some("COLOR_0"))
        .or_else(|| {
            primitive.primary_color().filter(|color| {
                !color
                    .name
                    .as_deref()
                    .is_some_and(|name| name.starts_with("COLOR_"))
            })
        });
    if color.is_some_and(|color| {
        color.domain != AttributeDomain::Vertex || color.values.len() != primitive.positions.len()
    }) {
        return Err(Error::Scene("color is not in the vertex domain".into()));
    }
    Ok(color)
}

pub(crate) fn vertex_color(
    channel: &baozi::scene::ColorChannel,
    index: usize,
    mode: RenderMode,
) -> [f32; 4] {
    let mut color = channel.values[index];
    if mode == RenderMode::UnlitAlbedo {
        color = color.map(unit);
    }
    if channel.color_space == ColorInterpretation::SrgbColor {
        for value in &mut color[..3] {
            *value = ColorInterpretation::srgb_to_linear_channel(*value);
        }
    }
    color
}
