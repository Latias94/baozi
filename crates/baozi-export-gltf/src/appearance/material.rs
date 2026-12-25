use std::collections::{BTreeMap, HashSet};

use baozi_core::{
    AlphaMode, BlendMode, Material, MetadataValue, PbrMetallicRoughness, ShadingModel,
    TextureBinding, TextureBlendOp, TextureChannelSwizzle as Swizzle, TextureRole,
};
use serde_json::{Value, json};

use super::binding::{self, Group};
use super::{
    Builder, JsonObject, Target, TextureSource, appearance_host_object, appearance_object,
    metadata_map, mtoon,
};
use baozi_export::{ExportContext, ExportError};

pub(super) const PBR: &str = "pbrMetallicRoughness";
const UNLIT: &str = "KHR_materials_unlit";
const EMISSIVE_STRENGTH: &str = "KHR_materials_emissive_strength";
const IOR: &str = "KHR_materials_ior";
const DISPERSION: &str = "KHR_materials_dispersion";
pub(super) const SPEC_GLOSS: &str = "KHR_materials_pbrSpecularGlossiness";
pub(super) const CLEARCOAT: &str = "KHR_materials_clearcoat";
pub(super) const SHEEN: &str = "KHR_materials_sheen";
pub(super) const SPECULAR: &str = "KHR_materials_specular";
pub(super) const TRANSMISSION: &str = "KHR_materials_transmission";
pub(super) const DIFFUSE_TRANSMISSION: &str = "KHR_materials_diffuse_transmission";
pub(super) const VOLUME: &str = "KHR_materials_volume";
pub(super) const ANISOTROPY: &str = "KHR_materials_anisotropy";
pub(super) const IRIDESCENCE: &str = "KHR_materials_iridescence";
pub(super) const MTOON: &str = "VRMC_materials_mtoon";

const MATERIAL_EXTENSIONS: &[&str] = &[
    UNLIT,
    EMISSIVE_STRENGTH,
    IOR,
    DISPERSION,
    SPEC_GLOSS,
    CLEARCOAT,
    SHEEN,
    SPECULAR,
    TRANSMISSION,
    DIFFUSE_TRANSMISSION,
    VOLUME,
    ANISOTROPY,
    IRIDESCENCE,
    MTOON,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Pbr,
    SpecGloss,
    Unlit,
    Toon,
}

impl Model {
    fn allows(self, extension: &str) -> bool {
        match extension {
            UNLIT => matches!(self, Self::Unlit | Self::Toon),
            EMISSIVE_STRENGTH => self != Self::Unlit,
            SPEC_GLOSS => self == Self::SpecGloss,
            MTOON => self == Self::Toon,
            _ => matches!(self, Self::Pbr | Self::Toon),
        }
    }
}

struct MaterialRow {
    core: JsonObject,
    pbr: JsonObject,
    extensions: BTreeMap<&'static str, JsonObject>,
    model: Model,
}

impl MaterialRow {
    fn has_slot(&self, slot: binding::Slot) -> bool {
        match slot.group {
            Group::Material => self.core.contains_key(slot.field),
            Group::Pbr => self.pbr.contains_key(slot.field),
            Group::Extension(name) => self
                .extensions
                .get(name)
                .is_some_and(|row| row.contains_key(slot.field)),
        }
    }

    fn group(&mut self, group: Group) -> &mut JsonObject {
        match group {
            Group::Material => &mut self.core,
            Group::Pbr => &mut self.pbr,
            Group::Extension(extension) => self.extensions.entry(extension).or_default(),
        }
    }

    fn extension<const N: usize>(
        &mut self,
        ctx: &mut ExportContext<'_>,
        location: &str,
        name: &'static str,
        fields: [(&str, Value); N],
    ) -> Result<(), ExportError> {
        if !self.model.allows(name) {
            return ctx.warn_loss(
                "gltf.material_extension",
                format!("{location} cannot use {name} with its glTF shading model"),
            );
        }
        self.group(Group::Extension(name)).extend(
            fields
                .into_iter()
                .map(|(field, value)| (field.into(), value)),
        );
        Ok(())
    }
}

pub(super) fn write<'scene>(
    builder: &mut Builder<'scene, '_>,
    texture_ids: &[Option<TextureSource>],
    index: usize,
    material: &'scene Material,
) -> Result<JsonObject, ExportError> {
    let location = match material.name.as_deref().filter(|name| !name.is_empty()) {
        Some(name) => format!("material {index} ({name})"),
        None => format!("material {index}"),
    };
    let core = appearance_host_object(
        builder,
        Target::Material(index),
        material.name.as_deref(),
        &material.metadata,
        &location,
        |field| {
            field == PBR
                || field == crate::xmp::EXTENSION
                || MATERIAL_EXTENSIONS.contains(&field)
                || binding::is_slot_field(Group::Material, field)
        },
    )?;
    let pbr_metadata = metadata_map(&material.metadata, PBR);
    let authored_factors = match pbr_metadata.get("gltf.authoredFactors") {
        Some(MetadataValue::Uint(mask)) if *mask < 0b111 => Some(*mask),
        _ => None,
    };
    let pbr = appearance_object(builder.ctx, None, pbr_metadata, &location, |field| {
        field == "gltf.authoredFactors" || binding::is_slot_field(Group::Pbr, field)
    })?;
    let mut row = MaterialRow {
        core,
        pbr,
        extensions: BTreeMap::new(),
        model: model(builder.ctx, material, &location)?,
    };
    let pbr = pbr_factors(builder.ctx, material, &location)?;
    if let Some(factors) = pbr {
        for (index, (field, value, is_default)) in [
            (
                "baseColorFactor",
                json!(factors.base_color),
                factors.base_color == [1.0; 4],
            ),
            (
                "metallicFactor",
                json!(factors.metallic),
                factors.metallic == 1.0,
            ),
            (
                "roughnessFactor",
                json!(factors.roughness),
                factors.roughness == 1.0,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if row.model != Model::SpecGloss
                || !is_default
                || authored_factors.is_none_or(|mask| mask & (1 << index) != 0)
            {
                row.pbr.insert(field.into(), value);
            }
        }
    }
    if material.double_sided {
        row.core.insert("doubleSided".into(), json!(true));
    }
    match material.alpha_mode {
        AlphaMode::Opaque => {}
        AlphaMode::Mask { cutoff } => {
            row.core.insert("alphaMode".into(), json!("MASK"));
            row.core.insert("alphaCutoff".into(), json!(cutoff));
        }
        AlphaMode::Blend(mode) => {
            if mode != BlendMode::Alpha {
                builder.ctx.warn_loss(
                    "gltf.material_alpha",
                    format!(
                        "{location} cannot express {mode:?} blending; using straight alpha blending"
                    ),
                )?;
            }
            row.core.insert("alphaMode".into(), json!("BLEND"));
        }
        _ => {
            builder.ctx.warn_loss(
                "gltf.material_alpha",
                format!("{location} cannot express its alpha mode; exported as opaque"),
            )?;
        }
    }

    if row.model == Model::Unlit {
        row.extensions.entry(UNLIT).or_default();
        if material.metadata.get("vrm0_transparent_with_z_write")
            == Some(&MetadataValue::Bool(true))
        {
            builder.ctx.warn_loss(
                "gltf.material_alpha",
                format!(
                    "{location} cannot represent VRM/UnlitTransparentZWrite depth-write semantics in KHR_materials_unlit"
                ),
            )?;
        }
    }
    if row.model == Model::SpecGloss || material.pbr_specular_glossiness.is_some() {
        let factors = material.pbr_specular_glossiness.unwrap_or_default();
        row.extension(
            builder.ctx,
            &location,
            SPEC_GLOSS,
            [
                ("diffuseFactor", json!(factors.diffuse)),
                ("specularFactor", json!(factors.specular)),
                ("glossinessFactor", json!(factors.glossiness)),
            ],
        )?;
    }
    if row.model == Model::Toon {
        row.extensions
            .insert(MTOON, mtoon::write(builder.ctx, material, &location)?);
    } else if material.toon.is_some() {
        builder.ctx.warn_loss(
            "gltf.material_extension",
            format!("{location} has toon factors outside the toon shading model"),
        )?;
    }
    write_emissive(&mut row, builder.ctx, material, &location)?;
    write_lobes(&mut row, builder.ctx, material, &location)?;
    write_bindings(
        builder,
        &mut row,
        texture_ids,
        (index, material),
        pbr.unwrap_or_default(),
        &location,
    )?;
    for &(_, slot) in binding::SLOTS {
        if !row.has_slot(slot) {
            binding::warn_omitted_extensions(
                builder.ctx,
                slot,
                slot.metadata(&material.metadata),
                &location,
            )?;
        }
    }

    if row.extensions.contains_key(VOLUME) && !row.extensions.contains_key(DIFFUSE_TRANSMISSION) {
        // A zero transmission factor keeps an otherwise independent volume inactive.
        row.extensions.entry(TRANSMISSION).or_default();
    }
    if row.model == Model::Toon && material.metadata.contains_key(UNLIT) {
        row.extensions.entry(UNLIT).or_default();
    }
    if !row.pbr.is_empty() || (authored_factors.is_some() && pbr.is_some()) {
        row.core.insert(PBR.into(), Value::Object(row.pbr));
    }
    let mut extensions = JsonObject::new();
    for &name in MATERIAL_EXTENSIONS {
        let Some(mut extension) = row.extensions.remove(name) else {
            if material.metadata.contains_key(name) {
                builder.ctx.warn_loss(
                    "gltf.material_extension",
                    format!("{location} has {name} metadata without a writable extension"),
                )?;
            }
            continue;
        };
        if name != MTOON {
            let extension_location = format!("{location} {name}");
            extension.extend(appearance_object(
                builder.ctx,
                None,
                metadata_map(&material.metadata, name),
                &extension_location,
                |field| binding::is_slot_field(Group::Extension(name), field),
            )?);
        }
        builder.extend(name);
        extensions.insert(name.into(), Value::Object(extension));
    }
    if !extensions.is_empty() {
        row.core
            .insert("extensions".into(), Value::Object(extensions));
    }
    builder.attach_xmp(&mut row.core, &material.metadata, &location)?;
    Ok(row.core)
}

fn model(
    ctx: &mut ExportContext<'_>,
    material: &Material,
    location: &str,
) -> Result<Model, ExportError> {
    let model = match &material.shading_model {
        ShadingModel::PbrMetallicRoughness => Model::Pbr,
        ShadingModel::PbrSpecularGlossiness => Model::SpecGloss,
        ShadingModel::Unlit => Model::Unlit,
        ShadingModel::Toon => Model::Toon,
        ShadingModel::LegacyPhong
            if matches!(
                material.metadata.get("obj:illum"),
                Some(MetadataValue::Int(0) | MetadataValue::Uint(0))
            ) =>
        {
            Model::Unlit
        }
        shading => {
            ctx.warn_loss(
                "gltf.shading_model",
                format!(
                    "{location} cannot express {shading:?} shading; using metallic-roughness PBR"
                ),
            )?;
            Model::Pbr
        }
    };
    for key in material.metadata.keys() {
        let unsupported = match key.as_str() {
            "obj:illum" => {
                !matches!(
                    material.metadata.get(key),
                    Some(MetadataValue::Int(0) | MetadataValue::Uint(0))
                ) || model != Model::Unlit
            }
            "obj:dissolve_halo" | "obj:transmission_filter" | "obj:clearcoat_thickness" => true,
            _ => key.starts_with("obj:reflection_"),
        };
        if unsupported {
            ctx.warn_loss(
                "gltf.obj_material",
                format!("{location} retains {key:?} only as descriptive extras"),
            )?;
        }
    }
    Ok(model)
}

fn pbr_factors(
    ctx: &mut ExportContext<'_>,
    material: &Material,
    location: &str,
) -> Result<Option<PbrMetallicRoughness>, ExportError> {
    let Some(legacy) = material.legacy else {
        return Ok(material.pbr_metallic_roughness);
    };
    let legacy_is_primary = material.shading_model == ShadingModel::LegacyPhong;
    let mut pbr = material.pbr_metallic_roughness;
    if legacy_is_primary && pbr.is_none() {
        let [r, g, b] = bounded_color(ctx, location, "legacy diffuse color", legacy.diffuse)?;
        pbr = Some(PbrMetallicRoughness {
            base_color: [r, g, b, legacy.opacity],
            metallic: 0.0,
            roughness: (2.0 / (f64::from(legacy.shininess) + 2.0)).sqrt() as f32,
        });
    }
    let base_color = pbr.unwrap_or_default().base_color;
    if legacy.ambient != [0.0; 3]
        || legacy.specular != [0.0; 3]
        || legacy.shininess != 0.0
        || base_color
            != [
                legacy.diffuse[0],
                legacy.diffuse[1],
                legacy.diffuse[2],
                legacy.opacity,
            ]
        || (material.emissive != legacy.emissive
            && (!legacy_is_primary || material.emissive != [0.0; 3]))
        || legacy
            .optical_density
            .is_some_and(|ior| match material.ior {
                Some(typed) => ior != typed,
                None => !legacy_is_primary,
            })
    {
        ctx.warn_loss(
            "gltf.legacy_material",
            format!("{location} has legacy factors without an exact glTF representation"),
        )?;
    }
    Ok(pbr)
}

fn write_emissive(
    row: &mut MaterialRow,
    ctx: &mut ExportContext<'_>,
    material: &Material,
    location: &str,
) -> Result<(), ExportError> {
    let mut rgb = material.emissive;
    if material.shading_model == ShadingModel::LegacyPhong
        && rgb == [0.0; 3]
        && let Some(legacy) = material.legacy
    {
        rgb = legacy.emissive;
    }
    let peak = rgb.into_iter().fold(1.0, f32::max);
    let mut strength = material.emissive_strength;
    if peak > 1.0 && row.model != Model::Unlit {
        ctx.warn_loss(
            "gltf.emissive_range",
            format!("{location} moves its HDR emissive factor into emissiveStrength"),
        )?;
        rgb = rgb.map(|component| component / peak);
        let scaled = f64::from(strength) * f64::from(peak);
        if scaled > f64::from(f32::MAX) {
            ctx.warn_loss(
                "gltf.emissive_range",
                format!("{location} effective emissive strength exceeds the finite f32 range"),
            )?;
        }
        strength = scaled.min(f64::from(f32::MAX)) as f32;
    } else {
        rgb = bounded_color(ctx, location, "emissiveFactor", rgb)?;
    }
    if rgb != [0.0; 3] {
        row.core.insert("emissiveFactor".into(), json!(rgb));
    }
    if strength != 1.0 || material.metadata.contains_key(EMISSIVE_STRENGTH) {
        row.extension(
            ctx,
            location,
            EMISSIVE_STRENGTH,
            [("emissiveStrength", json!(strength))],
        )?;
    }
    Ok(())
}

pub(super) fn bounded_color(
    ctx: &mut ExportContext<'_>,
    location: &str,
    field: &str,
    color: [f32; 3],
) -> Result<[f32; 3], ExportError> {
    if color.iter().any(|&channel| channel > 1.0) {
        ctx.warn_loss(
            "gltf.material_color",
            format!("{location} {field} exceeds the glTF unit range; clamping"),
        )?;
        return Ok(color.map(|channel| channel.min(1.0)));
    }
    Ok(color)
}

fn write_lobes(
    row: &mut MaterialRow,
    ctx: &mut ExportContext<'_>,
    material: &Material,
    location: &str,
) -> Result<(), ExportError> {
    let legacy_ior = material.legacy.and_then(|legacy| legacy.optical_density);
    let ior = if material.shading_model == ShadingModel::LegacyPhong {
        material.ior.or(legacy_ior)
    } else {
        material.ior
    };
    if let Some(ior) = ior {
        if ior == 0.0 || ior >= 1.0 {
            row.extension(ctx, location, IOR, [("ior", json!(ior))])?;
        } else {
            ctx.warn_loss(
                "gltf.ior",
                format!("{location} has an index of refraction between zero and one"),
            )?;
        }
    }
    if let Some(dispersion) = material.dispersion {
        row.extension(
            ctx,
            location,
            DISPERSION,
            [("dispersion", json!(dispersion))],
        )?;
    }
    if let Some(factors) = material.clearcoat {
        row.extension(
            ctx,
            location,
            CLEARCOAT,
            [
                ("clearcoatFactor", json!(factors.factor)),
                ("clearcoatRoughnessFactor", json!(factors.roughness)),
            ],
        )?;
    }
    if let Some(factors) = material.sheen {
        row.extension(
            ctx,
            location,
            SHEEN,
            [
                ("sheenColorFactor", json!(factors.color)),
                ("sheenRoughnessFactor", json!(factors.roughness)),
            ],
        )?;
    }
    if let Some(factors) = material.specular {
        row.extension(
            ctx,
            location,
            SPECULAR,
            [
                ("specularFactor", json!(factors.factor)),
                ("specularColorFactor", json!(factors.color)),
            ],
        )?;
    }
    if let Some(factors) = material.transmission {
        row.extension(
            ctx,
            location,
            TRANSMISSION,
            [("transmissionFactor", json!(factors.factor))],
        )?;
    }
    if let Some(factors) = material.diffuse_transmission {
        row.extension(
            ctx,
            location,
            DIFFUSE_TRANSMISSION,
            [
                ("diffuseTransmissionFactor", json!(factors.factor)),
                ("diffuseTransmissionColorFactor", json!(factors.color)),
            ],
        )?;
    }
    if let Some(factors) = material.volume {
        row.extension(
            ctx,
            location,
            VOLUME,
            [
                ("thicknessFactor", json!(factors.thickness)),
                ("attenuationColor", json!(factors.attenuation_color)),
            ],
        )?;
        if let Some(distance) = factors.attenuation_distance
            && let Some(volume) = row.extensions.get_mut(VOLUME)
        {
            volume.insert("attenuationDistance".into(), json!(distance));
        }
    }
    if let Some(factors) = material.anisotropy {
        row.extension(
            ctx,
            location,
            ANISOTROPY,
            [
                ("anisotropyStrength", json!(factors.strength)),
                ("anisotropyRotation", json!(factors.rotation)),
            ],
        )?;
    }
    if let Some(factors) = material.iridescence {
        row.extension(
            ctx,
            location,
            IRIDESCENCE,
            [
                ("iridescenceFactor", json!(factors.factor)),
                ("iridescenceIor", json!(factors.ior)),
                ("iridescenceThicknessMinimum", json!(factors.thickness_min)),
                ("iridescenceThicknessMaximum", json!(factors.thickness_max)),
            ],
        )?;
    }
    Ok(())
}

fn write_bindings<'scene>(
    builder: &mut Builder<'scene, '_>,
    row: &mut MaterialRow,
    texture_ids: &[Option<TextureSource>],
    (material_index, material): (usize, &'scene Material),
    pbr: PbrMetallicRoughness,
    location: &str,
) -> Result<(), ExportError> {
    use TextureRole::*;

    let packed = packed_binding(material, pbr);
    let mut seen = HashSet::new();
    for mut binding in material.bindings.iter().copied() {
        let original = binding.role;
        let location = format!("{location} {original:?} binding");
        if !seen.insert(original) {
            builder.ctx.warn_loss(
                "gltf.texture_duplicate",
                format!("{location} repeats an earlier role"),
            )?;
            continue;
        }
        match original {
            Diffuse if material.shading_model == ShadingModel::LegacyPhong => {
                binding.role = BaseColor
            }
            Metallic | Roughness if packed == Some(original) => {
                binding.role = MetallicRoughness;
                binding.swizzle = Swizzle::BLUE_GREEN;
            }
            Roughness if packed == Some(Metallic) => continue,
            _ => {}
        }
        if matches!(binding.role, BaseColor | Diffuse)
            && binding.swizzle == Swizzle::RGB
            && !row.core.contains_key("alphaMode")
        {
            // glTF ignores sampled alpha for an opaque material, including 3MF display textures.
            binding.swizzle = Swizzle::RGBA;
        }
        let Some(slot) = binding::slot(binding.role) else {
            builder.ctx.warn_loss(
                "gltf.texture_role",
                format!("{location} has no equivalent glTF texture slot"),
            )?;
            continue;
        };
        if let Group::Extension(name) = slot.group
            && !row.model.allows(name)
        {
            builder.ctx.warn_loss(
                "gltf.texture_role",
                format!("{location} cannot use {name} with its glTF shading model"),
            )?;
            continue;
        }
        let Some(source) = texture_ids[binding.texture.index()] else {
            builder.ctx.warn_loss(
                "gltf.texture_missing",
                format!("{location} references a texture whose image could not be exported"),
            )?;
            continue;
        };
        if row.has_slot(slot) {
            builder.ctx.warn_loss(
                "gltf.texture_duplicate",
                format!("{location} shares the occupied {} slot", slot.field),
            )?;
            continue;
        }
        let Some(texture) =
            source.binding_index(builder.ctx, binding.color_interpretation, &location)?
        else {
            continue;
        };
        let metadata = slot.metadata(&material.metadata);
        let target = Target::TextureInfo {
            material: material_index,
            role: binding.role,
        };
        if let Some(info) =
            binding::write(builder, binding, slot, texture, metadata, &location, target)?
        {
            row.group(slot.group)
                .insert(slot.field.into(), Value::Object(info));
        }
    }
    Ok(())
}

fn packed_binding(material: &Material, factors: PbrMetallicRoughness) -> Option<TextureRole> {
    use TextureRole::{Metallic, MetallicRoughness, Roughness};

    if material.binding(MetallicRoughness).is_some() {
        return None;
    }
    let matches = |binding: &TextureBinding, swizzle| {
        binding.swizzle == swizzle
            && binding.blend_op == TextureBlendOp::Replace
            && binding.strength == 1.0
    };
    match (material.binding(Metallic), material.binding(Roughness)) {
        (Some(metallic), Some(roughness))
            if matches(metallic, Swizzle::BLUE)
                && matches(roughness, Swizzle::GREEN)
                && metallic.texture == roughness.texture
                && metallic.uv_set == roughness.uv_set
                && metallic.transform == roughness.transform =>
        {
            Some(Metallic)
        }
        (Some(metallic), None) if factors.roughness == 0.0 && matches(metallic, Swizzle::BLUE) => {
            Some(Metallic)
        }
        (None, Some(roughness))
            if factors.metallic == 0.0 && matches(roughness, Swizzle::GREEN) =>
        {
            Some(Roughness)
        }
        _ => None,
    }
}
