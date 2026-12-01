use std::collections::hash_map::Entry;

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, Material, MaterialId, Primitive,
    ShadingModel, TexcoordValues, TextureRole, TextureTransform, Vec2,
};

use baozi_export::{ExportContext, ExportError};

use super::super::{ResourceIds, xml::checked_attribute};
use super::{Appearance, BASE_GROUP, Base, COLOR_GROUP, FaceLosses, Property, Style, table_index};

impl<'a> Appearance<'a> {
    pub(crate) fn plan_style(
        &mut self,
        primitive: &'a Primitive,
        label: &str,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Style<'a>, ExportError> {
        let color = match primitive.primary_color() {
            Some(color) if color.color_space == ColorInterpretation::Data => {
                ctx.warn_loss(
                    "3mf.color_semantics",
                    format!("{label}: 3MF cannot store non-color values in a color group"),
                )?;
                None
            }
            color => color,
        };
        if primitive.colors.len() > 1 || color.is_some_and(|channel| channel.name.is_some()) {
            ctx.warn_loss(
                "3mf.color_channels",
                format!("{label}: 3MF has one unnamed color channel"),
            )?;
        }
        let mut base = None;
        if let Some(id) = primitive.material {
            let material = &self.scene[id];
            if self.used_materials.insert(id) {
                check_material(material, id, ctx)?;
            }
            let factor = display_color(material);
            if let Some(binding) = material.binding(TextureRole::BaseColor)
                && let Some((texture, channel)) =
                    self.plan_texture_binding(primitive, binding, label, ids, ctx)?
            {
                if color.is_some() || factor != [1.0; 4] {
                    ctx.warn_loss("3mf.property_layers", format!("{label}: 3MF keeps the texture and omits the color factor or corner-color layer"))?;
                }
                if material.name.is_some() {
                    ctx.warn_loss(
                        "3mf.material_name",
                        format!("{label}: a 3MF texture group cannot carry a material name"),
                    )?;
                }
                if material.alpha_mode != AlphaMode::Opaque {
                    ctx.warn_loss(
                        "3mf.alpha_mode",
                        format!("{label}: single-layer 3MF textures are opaque"),
                    )?;
                }
                return Ok(Style::Texture(texture, channel, binding.transform));
            }
            base = Some((id, factor));
        }
        if !primitive.texcoords.is_empty() {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: 3MF only stores UVs attached to a supported texture"),
            )?;
        }
        Ok(match (color, base) {
            (Some(channel), base) => {
                if base.is_some() {
                    ctx.warn_loss(
                        "3mf.property_layers",
                        format!(
                            "{label}: 3MF keeps corner colors and omits the base material layer"
                        ),
                    )?;
                }
                Style::Colors(channel)
            }
            (None, Some((id, factor))) => Style::Base(self.base(id, factor, ctx)?),
            (None, None) => Style::Plain,
        })
    }

    fn base(
        &mut self,
        id: MaterialId,
        mut color: [f32; 4],
        ctx: &mut ExportContext<'_>,
    ) -> Result<Property, ExportError> {
        let index = match self.base_indices.entry(id) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let material = &self.scene[id];
                match material.alpha_mode {
                    AlphaMode::Opaque if color[3] == 1.0 => (),
                    AlphaMode::Blend(BlendMode::Alpha) if color[3] < 1.0 => (),
                    _ => {
                        ctx.warn_loss("3mf.alpha_mode", format!("material {id}: 3MF only has opaque or straight-alpha base display colors"))?;
                        color[3] = 1.0;
                    }
                }
                let name = checked_attribute(
                    material.name.as_deref(),
                    ctx,
                    "3mf.material_name",
                    format_args!("material {id} name"),
                )?
                .unwrap_or_default();
                let ([r, g, b], rgb_loss) = rgb(
                    [color[0], color[1], color[2]],
                    ColorInterpretation::LinearColor,
                );
                let alpha = quantize(color[3]);
                if rgb_loss || f32::from(alpha) / 255.0 != color[3] {
                    ctx.warn_loss(
                        "3mf.color_precision",
                        format!(
                            "material {id}: 3MF display color was quantized to 8-bit sRGB and alpha"
                        ),
                    )?;
                }
                let index = table_index(self.bases.len())?;
                self.bases.push(Base {
                    name,
                    rgba: [r, g, b, alpha],
                });
                *entry.insert(index)
            }
        };
        Ok(Property {
            group: BASE_GROUP,
            indices: [index; 3],
        })
    }

    pub(crate) fn face_properties(
        &mut self,
        style: &Style<'_>,
        face: usize,
        (corners, vertices): ([usize; 3], [usize; 3]),
        flip_v: bool,
        losses: &mut FaceLosses,
    ) -> Result<Option<Property>, ExportError> {
        let (group, indices) = match *style {
            Style::Plain => return Ok(None),
            Style::Base(property) => return Ok(Some(property)),
            Style::Colors(channel) => {
                let domain = domain_indices(channel.domain, face, corners, vertices);
                let mut indices = [0; 3];
                for (index, source) in indices.iter_mut().zip(domain) {
                    let [r, g, b, alpha] = channel.values[source];
                    let (color, precision) = rgb([r, g, b], channel.color_space);
                    losses.color_precision |= precision;
                    losses.color_alpha |= alpha != 1.0;
                    *index = self.colors.get_or_insert(color)?;
                }
                (COLOR_GROUP, indices)
            }
            Style::Texture(texture, channel, transform) => {
                let texture = &mut self.textures[texture];
                let domain = domain_indices(channel.domain, face, corners, vertices);
                let mut indices = [0; 3];
                for (index, source) in indices.iter_mut().zip(domain) {
                    let [mut u, mut v] = match &channel.values {
                        TexcoordValues::Vec2(values) => values[source],
                        TexcoordValues::Vec3(values) => [values[source][0], values[source][1]],
                        _ => return Err(ExportError::invalid_data("unrecognized UV layout")),
                    };
                    if transform != TextureTransform::IDENTITY {
                        [u, v] = transform.apply(Vec2::new(u, v)).to_array();
                    }
                    if flip_v {
                        let flipped = 1.0 - v;
                        losses.uv_precision |=
                            1.0 - flipped != v || f64::from(flipped) != 1.0 - f64::from(v);
                        v = flipped;
                    }
                    if !u.is_finite() || !v.is_finite() {
                        return Err(ExportError::invalid_data(
                            "transformed 3MF UV coordinate overflows",
                        ));
                    }
                    *index = texture.uv.get_or_insert([u.to_bits(), v.to_bits()])?;
                }
                (texture.group, indices)
            }
        };
        Ok(Some(Property { group, indices }))
    }
}

fn check_material(
    material: &Material,
    id: MaterialId,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if material.shading_model != ShadingModel::PbrMetallicRoughness
        || material
            .pbr_metallic_roughness
            .is_some_and(|pbr| pbr.metallic != 0.0 || pbr.roughness != 1.0)
        || material.pbr_specular_glossiness.is_some()
        || material.legacy.is_some()
        || material.emissive != [0.0; 3]
        || material.emissive_strength != 1.0
        || material.ior.is_some()
        || material.dispersion.is_some()
        || material.specular.is_some()
        || material.clearcoat.is_some()
        || material.transmission.is_some()
        || material.diffuse_transmission.is_some()
        || material.volume.is_some()
        || material.sheen.is_some()
        || material.anisotropy.is_some()
        || material.iridescence.is_some()
        || material.toon.is_some()
    {
        ctx.warn_loss(
            "3mf.material_lobes",
            format!("material {id}: 3MF keeps only the base display color and texture"),
        )?;
    }
    if material.double_sided {
        ctx.warn_loss(
            "3mf.double_sided",
            format!("material {id}: 3MF cannot declare double-sided shading"),
        )?;
    }
    if material.bindings.len() > usize::from(material.binding(TextureRole::BaseColor).is_some()) {
        ctx.warn_loss(
            "3mf.texture_binding",
            format!("material {id}: 3MF omits extra texture layers and non-base-color bindings"),
        )?;
    }
    if !material.metadata.is_empty() {
        ctx.warn_loss(
            "3mf.metadata",
            format!("material {id}: 3MF omits material metadata"),
        )?;
    }
    Ok(())
}

fn display_color(material: &Material) -> [f32; 4] {
    let base = material
        .pbr_metallic_roughness
        .map_or([1.0; 4], |pbr| pbr.base_color);
    match material.shading_model {
        ShadingModel::PbrSpecularGlossiness => material
            .pbr_specular_glossiness
            .map_or(base, |pbr| pbr.diffuse),
        ShadingModel::LegacyPhong => material.legacy.map_or(base, |legacy| {
            let [r, g, b] = legacy.diffuse;
            [r, g, b, legacy.opacity]
        }),
        _ => base,
    }
}

fn domain_indices(
    domain: AttributeDomain,
    face: usize,
    corners: [usize; 3],
    vertices: [usize; 3],
) -> [usize; 3] {
    match domain {
        AttributeDomain::Vertex => vertices,
        AttributeDomain::Corner => corners,
        AttributeDomain::Face => [face; 3],
        _ => unreachable!("validated attribute domain"),
    }
}

fn quantize(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb(values: [f32; 3], space: ColorInterpretation) -> ([u8; 3], bool) {
    let mut rounded = false;
    let encoded = values.map(|value| {
        let linear = space == ColorInterpretation::LinearColor;
        let srgb = if linear {
            ColorInterpretation::linear_to_srgb_channel(value)
        } else {
            value
        };
        let byte = quantize(srgb);
        let decoded = f32::from(byte) / 255.0;
        if linear {
            // The importer applies the transfer in f32. Accept that lattice and the core one.
            let imported = if decoded <= 0.04045 {
                decoded / 12.92
            } else {
                ((decoded + 0.055) / 1.055).powf(2.4)
            };
            rounded |=
                value != imported && value != ColorInterpretation::srgb_to_linear_channel(decoded);
        } else {
            rounded |= value != decoded;
        }
        byte
    });
    (encoded, rounded)
}
