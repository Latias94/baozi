use baozi::scene::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, Material, Primitive, ShadingModel,
    TangentBasis, TexcoordValues, TextureBinding, TextureBlendOp, TextureChannel, TextureRole,
    UvOrigin,
};
use bytemuck::{Pod, Zeroable};

use crate::{Error, Result};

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
    pub fn new(material: &'a Material, draw_id: u32) -> Result<Self> {
        let unlit = material.shading_model == ShadingModel::Unlit;
        let pbr = material.pbr_metallic_roughness.unwrap_or_default();
        let base = match material.shading_model {
            ShadingModel::PbrSpecularGlossiness => material
                .pbr_specular_glossiness
                .map_or(pbr.base_color, |spec| spec.diffuse),
            ShadingModel::LegacyPhong => material.legacy.map_or(pbr.base_color, |legacy| {
                [
                    legacy.diffuse[0],
                    legacy.diffuse[1],
                    legacy.diffuse[2],
                    legacy.opacity,
                ]
            }),
            _ => pbr.base_color,
        };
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
            AlphaMode::Blend(BlendMode::Alpha) => (2, 0.0),
            AlphaMode::Blend(mode) => {
                return Err(Error::Scene(format!("unsupported blend mode {mode:?}")));
            }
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

pub(crate) struct UvChannel<'a> {
    values: &'a TexcoordValues,
    rows: [[f32; 2]; 2],
    offset: [f32; 2],
    origin: Option<UvOrigin>,
}

impl<'a> UvChannel<'a> {
    pub fn new(
        primitive: &'a Primitive,
        binding: &TextureBinding,
        origin: Option<UvOrigin>,
    ) -> Result<Self> {
        let name = format!("TEXCOORD_{}", binding.uv_set);
        let maybe_channel = primitive
            .texcoords
            .iter()
            .find(|uv| uv.name.as_deref() == Some(name.as_str()))
            .or_else(|| {
                primitive
                    .texcoords
                    .get(binding.uv_set as usize)
                    .filter(|uv| {
                        !uv.name
                            .as_deref()
                            .is_some_and(|name| name.starts_with("TEXCOORD_"))
                    })
            });
        let channel = maybe_channel
            .ok_or_else(|| Error::Scene(format!("missing {name} for {:?}", binding.role)))?;
        if channel.domain != AttributeDomain::Vertex
            || channel.values.len() != primitive.positions.len()
        {
            return Err(Error::Scene(format!("{name} is not in the vertex domain")));
        }
        let transform = binding.transform;
        let [sx, sy] = transform.scale.to_array();
        let [px, py] = transform.pivot.to_array();
        let [ox, oy] = transform.offset.to_array();
        let (sin, cos) = transform.rotation.sin_cos();
        let rows = [[cos * sx, -sin * sy], [sin * sx, cos * sy]];
        let offset = [
            ox + px - rows[0][0] * px - rows[0][1] * py,
            oy + py - rows[1][0] * px - rows[1][1] * py,
        ];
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
        };
        let [u, v] = std::array::from_fn(|row| {
            self.rows[row][0] * u + self.rows[row][1] * v + self.offset[row]
        });
        [
            u,
            if self.origin == Some(UvOrigin::BottomLeft) {
                1.0 - v
            } else {
                v
            },
        ]
    }

    /// Returns the direction of the sampled U axis in tangent space and the UV orientation.
    pub fn tangent_frame(&self, primitive: &Primitive) -> [f32; 4] {
        if primitive
            .tangents
            .as_ref()
            .is_some_and(|tangent| tangent.basis == TangentBasis::MikkTSpace)
            && !primitive
                .texcoords
                .first()
                .is_some_and(|channel| std::ptr::eq(&channel.values, self.values))
        {
            return [0.0; 4];
        }
        let [[u_from_u, u_from_v], [v_from_u, v_from_v]] = self.rows.map(|row| row.map(f64::from));
        let determinant = u_from_u * v_from_v - u_from_v * v_from_u;
        if determinant == 0.0 {
            return [0.0; 4];
        }
        let uv_orientation = determinant.signum();
        let scale = v_from_u.abs().max(v_from_v.abs());
        let origin_orientation = if self.origin == Some(UvOrigin::BottomLeft) {
            -1.0
        } else {
            1.0
        };
        [
            (v_from_v * uv_orientation / scale) as f32,
            (-v_from_u * uv_orientation / scale) as f32,
            (uv_orientation * origin_orientation) as f32,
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
            primitive.colors.first().filter(|color| {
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

pub(crate) fn vertex_color(channel: &baozi::scene::ColorChannel, index: usize) -> [f32; 4] {
    let mut color = channel.values[index];
    if channel.color_space == ColorInterpretation::SrgbColor {
        for value in &mut color[..3] {
            *value = if *value <= 0.04045 {
                *value / 12.92
            } else {
                ((*value + 0.055) / 1.055).powf(2.4)
            };
        }
    }
    color
}
