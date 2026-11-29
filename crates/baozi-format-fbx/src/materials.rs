use std::collections::HashMap;

use baozi_core::{
    AlphaMode, BlendMode, ClearcoatFactors, LegacyMaterial, Material, MaterialId,
    PbrMetallicRoughness, Scene, ShadingModel, SheenFactors, SpecularFactors, TextureBinding,
    TextureRole,
};
use baozi_import::{DecodeBudget, ImageLoadPolicy, ImportContext, ImportError};

use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::tree::{FbxNode, push, reserve_one};
use crate::{copy_string, invalid};

mod slots;
mod textures;
mod uv_sets;

use slots::{PropertyName, TextureSlot};
use uv_sets::NamedUvSets;

#[derive(Default)]
pub(crate) struct Materials<'tree> {
    pub(crate) ids: HashMap<i64, MaterialId>,
    named_uv_sets: HashMap<MaterialId, (i64, NamedUvSets<'tree>)>,
}

impl Materials<'_> {
    pub(crate) fn resolve_uv_sets(
        mut self,
        scene: &mut Scene,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.named_uv_sets.is_empty() {
            return Ok(());
        }
        for (mesh_index, mesh) in scene.meshes.iter().enumerate() {
            context.check_cancelled()?;
            for primitive in &mesh.primitives {
                context.check_cancelled()?;
                let Some((source, sets)) = primitive
                    .material
                    .and_then(|id| self.named_uv_sets.get_mut(&id))
                else {
                    continue;
                };
                sets.observe(primitive, *source, mesh_index, context)?;
            }
        }
        for (id, (_, sets)) in self.named_uv_sets {
            sets.apply(&mut scene[id], context)?;
        }
        Ok(())
    }
}

pub(crate) fn read<'tree>(
    doc: &Document<'tree, '_>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<Materials<'tree>, ImportError> {
    let mut materials = Materials::default();
    let mut textures = textures::Textures::default();
    for object in doc.objects("Material") {
        context.check_cancelled()?;
        let (material, uv_sets) =
            read_material(doc, object, &mut textures, scene, budget, context)?;
        let id = MaterialId::try_from(scene.materials.len())
            .map_err(|_| invalid("material ID exceeds u32"))?;
        reserve_one(&mut scene.materials, context)?;
        reserve_map(&mut materials.ids, budget, "FBX material IDs")?;
        scene.materials.push(material);
        materials.ids.insert(object.id, id);
        if !uv_sets.is_empty() {
            reserve_map(
                &mut materials.named_uv_sets,
                budget,
                "FBX named UV materials",
            )?;
            materials.named_uv_sets.insert(id, (object.id, uv_sets));
        }
    }
    Ok(materials)
}

fn read_material<'tree>(
    doc: &Document<'tree, '_>,
    object: Object<'tree, '_>,
    textures: &mut textures::Textures<'tree>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(Material, NamedUvSets<'tree>), ImportError> {
    let model = object
        .element
        .child("ShadingModel")
        .and_then(|n| n.text(0))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| object.subtype());
    let phong = model.eq_ignore_ascii_case("phong");
    let template_name = if phong {
        "FbxSurfacePhong"
    } else {
        "FbxSurfaceLambert"
    };
    let authored = PropertySet::new(object.element, None);
    let template = doc.template("Material", Some(template_name));
    let props = PropertySet::new(object.element, template);
    let inputs = PbrInputs::read(object.element, context)?;
    let creator = doc
        .root("FBXHeaderExtension")
        .and_then(|node| node.child("Creator"))
        .or_else(|| doc.root("Creator"))
        .and_then(|node| node.text(0));
    let blender = phong && creator.is_some_and(|name| name.starts_with("Blender (stable FBX IO)"));
    let blender_metallic = if blender {
        authored.number("ReflectionFactor")?
    } else {
        None
    };
    let mut pbr = inputs.has_pbr_factors()
        || blender_metallic.is_some()
        || ["StingrayPBS", "PBR", "Principled BSDF", "standard_surface"]
            .iter()
            .any(|name| model.eq_ignore_ascii_case(name));
    let load_textures = context.image_load_policy() != ImageLoadPolicy::Skip;
    let mut slots = Vec::new();
    for link in doc.incoming(object.id) {
        context.check_cancelled()?;
        let Some(source) = doc
            .object(link.source)
            .filter(|source| textures::is_texture(*source))
        else {
            continue;
        };
        let Some(property) = link.property.filter(|property| !property.is_empty()) else {
            context.recover(
                "fbx.texture_slot",
                format!("FBX material {} has an unnamed texture slot", object.id),
                None,
            )?;
            continue;
        };
        let Some(slot) = TextureSlot::read(property, blender) else {
            context.recover(
                "fbx.texture_slot",
                format!(
                    "FBX material {} uses unsupported texture slot {:?}",
                    object.id,
                    short_name(property)
                ),
                None,
            )?;
            continue;
        };
        if slot.enabled(property, authored)? {
            pbr |= slot.pbr;
            if load_textures {
                push(&mut slots, (source, slot), context)?;
            }
        }
    }
    if !pbr && !model.is_empty() && !phong && !model.eq_ignore_ascii_case("lambert") {
        context.recover(
            "fbx.material_shader",
            format!(
                "FBX material {} uses unsupported shading model {:?}",
                object.id,
                short_name(model)
            ),
            None,
        )?;
    }

    let mut material = Material {
        name: object
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?,
        double_sided: props
            .integer_any(&["DoubleSided", "double_sided", "main|DoubleSided"])?
            .is_some_and(|value| value != 0),
        ..Material::default()
    };
    authored.capture_user_metadata(&mut material.metadata, budget, context)?;
    let mut uv_sets = NamedUvSets::default();
    for (source, slot) in slots {
        let role = slot.role(pbr);
        let Some(texture) = textures.load(doc, source, scene, budget, context)? else {
            continue;
        };
        let mut binding = TextureBinding::new(role, texture.id);
        binding.transform = texture.transform;
        if let Some(name) = texture.uv_set {
            uv_sets.add(name, material.bindings.len(), budget, context)?;
        }
        binding.strength = match role {
            TextureRole::Normal => {
                let value = inputs
                    .number(PbrField::NormalStrength)?
                    .or(props.number("BumpFactor")?);
                narrow(value.unwrap_or(1.0))?
            }
            TextureRole::Height => narrow(props.number("BumpFactor")?.unwrap_or(1.0))?,
            TextureRole::Displacement => {
                let strength = match inputs.number(PbrField::DisplacementStrength)? {
                    Some(value) => value,
                    None => props.number("DisplacementFactor")?.unwrap_or(1.0),
                };
                narrow(strength)?
            }
            _ => 1.0,
        };
        push(&mut material.bindings, binding, context)?;
    }

    let bindings = &material.bindings;
    let has = |role| bindings.iter().any(|binding| binding.role == role);
    let diffuse = weighted_color(
        object.element,
        template,
        &["DiffuseColor", "Diffuse"],
        "DiffuseFactor",
        [1.0; 3],
    )?;
    let ambient = weighted_color(
        object.element,
        template,
        &["AmbientColor", "Ambient"],
        "AmbientFactor",
        [0.0; 3],
    )?;
    let legacy_emit_default = if has(TextureRole::Emissive) {
        [1.0; 3]
    } else {
        [0.0; 3]
    };
    let emission = weighted_color(
        object.element,
        template,
        &["EmissiveColor", "Emissive"],
        "EmissiveFactor",
        legacy_emit_default,
    )?;
    let transparency = |props: PropertySet<'_, '_>| {
        props
            .number_any(&["TransparencyFactor", "TransparentFactor"])
            .map(|value| value.map(|value| 1.0 - value))
    };
    let explicit_opacity = inputs.number(PbrField::Opacity)?;
    let authored_transparency = transparency(authored)?;
    let opacity = if let Some(value) = explicit_opacity {
        value
    } else if blender && let Some(value) = authored_transparency {
        value
    } else if let Some(value) = authored.number("Opacity")?.or(authored_transparency) {
        value
    } else if let Some(value) = props.number("Opacity")? {
        value
    } else {
        transparency(props)?.unwrap_or(1.0)
    };
    let legacy = LegacyMaterial {
        ambient,
        diffuse,
        specular: if phong || has(TextureRole::Specular) {
            weighted_color(
                object.element,
                template,
                &["SpecularColor", "Specular"],
                "SpecularFactor",
                [1.0; 3],
            )?
        } else {
            [0.0; 3]
        },
        emissive: emission,
        shininess: narrow(
            props
                .number_any(&["ShininessExponent", "Shininess"])?
                .unwrap_or(0.0)
                .max(0.0),
        )?,
        opacity: unit(opacity),
        ..LegacyMaterial::default()
    };
    material.emissive = emission;
    let alpha = if pbr {
        let use_glossiness = props.integer("3dsMax|main|useGlossiness")? == Some(1);
        apply_pbr(
            &mut material,
            &inputs,
            legacy,
            blender,
            blender_metallic,
            use_glossiness,
        )?
    } else {
        material.shading_model = ShadingModel::LegacyPhong;
        material.legacy = Some(legacy);
        legacy.opacity
    };
    material.alpha_mode = if let Some(cutoff) = inputs.number(PbrField::AlphaCutoff)? {
        AlphaMode::Mask {
            cutoff: unit(cutoff),
        }
    } else if alpha < 1.0 || material.binding(TextureRole::Opacity).is_some() {
        AlphaMode::Blend(BlendMode::Alpha)
    } else {
        AlphaMode::Opaque
    };
    Ok((material, uv_sets))
}

fn apply_pbr(
    material: &mut Material,
    inputs: &PbrInputs<'_, '_>,
    legacy: LegacyMaterial,
    blender: bool,
    blender_metallic: Option<f64>,
    use_glossiness: bool,
) -> Result<f32, ImportError> {
    use PbrField::*;

    let bindings = &material.bindings;
    let has = |role| bindings.iter().any(|binding| binding.role == role);
    let texture_factor = |role| f64::from(u8::from(has(role)));
    let (base, base_alpha) = inputs
        .color(BaseColor)?
        .unwrap_or((legacy.diffuse.map(f64::from), None));
    let base_weight = inputs.number(BaseWeight)?.unwrap_or(1.0);
    let [r, g, b] = base.map(|value| unit(value * base_weight));
    let alpha = inputs
        .number(Opacity)?
        .or(base_alpha)
        .map_or(legacy.opacity, unit);
    let metallic = inputs.number(Metallic)?.or(blender_metallic).unwrap_or(
        texture_factor(TextureRole::Metallic).max(texture_factor(TextureRole::MetallicRoughness)),
    );
    let roughness = inputs
        .number(Roughness)?
        .map(|value| if use_glossiness { 1.0 - value } else { value })
        .or_else(|| blender.then(|| 1.0 - f64::from(legacy.shininess).sqrt() * 0.1));
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color: [r, g, b, alpha],
        metallic: unit(metallic),
        roughness: unit(roughness.unwrap_or(1.0)),
    });
    if let Some(([r, g, b], _)) = inputs.color(Emissive)? {
        material.emissive = [nonnegative(r)?, nonnegative(g)?, nonnegative(b)?];
    }
    material.emissive_strength = nonnegative(inputs.number(EmissiveStrength)?.unwrap_or(1.0))?;

    let (coat, coat_roughness) = (inputs.number(Coat)?, inputs.number(CoatRoughness)?);
    if coat.is_some()
        || coat_roughness.is_some()
        || [
            TextureRole::Clearcoat,
            TextureRole::ClearcoatRoughness,
            TextureRole::ClearcoatNormal,
        ]
        .into_iter()
        .any(has)
    {
        material.clearcoat = Some(ClearcoatFactors {
            factor: unit(coat.unwrap_or(texture_factor(TextureRole::Clearcoat))),
            roughness: unit(
                coat_roughness.unwrap_or(texture_factor(TextureRole::ClearcoatRoughness)),
            ),
        });
    }
    let (sheen, sheen_color, sheen_roughness) = (
        inputs.number(Sheen)?,
        inputs.color(SheenColor)?,
        inputs.number(SheenRoughness)?,
    );
    if sheen.is_some()
        || sheen_color.is_some()
        || sheen_roughness.is_some()
        || has(TextureRole::SheenColor)
        || has(TextureRole::SheenRoughness)
    {
        let weight = sheen.unwrap_or(1.0);
        let (color, _) = sheen_color.unwrap_or(([1.0; 3], None));
        material.sheen = Some(SheenFactors {
            color: color.map(|channel| unit(channel * weight)),
            roughness: unit(sheen_roughness.unwrap_or(texture_factor(TextureRole::SheenRoughness))),
        });
    }
    let (specular, specular_color) = (inputs.number(Specular)?, inputs.color(SpecularColor)?);
    if specular.is_some()
        || specular_color.is_some()
        || has(TextureRole::SpecularFactor)
        || has(TextureRole::SpecularColor)
    {
        let ([r, g, b], _) = specular_color.unwrap_or(([1.0; 3], None));
        material.specular = Some(SpecularFactors {
            factor: unit(specular.unwrap_or(1.0)),
            color: [nonnegative(r)?, nonnegative(g)?, nonnegative(b)?],
        });
    }
    Ok(alpha)
}

fn short_name(value: &str) -> &str {
    &value[..value
        .char_indices()
        .nth(80)
        .map_or(value.len(), |(end, _)| end)]
}

fn weighted_color(
    object: &FbxNode<'_>,
    template: Option<&FbxNode<'_>>,
    names: &[&str],
    factor: &str,
    default: [f64; 3],
) -> Result<[f32; 3], ImportError> {
    let props = PropertySet::new(object, template);
    let mut color = default;
    'find: for source in [Some(object), template].into_iter().flatten() {
        let properties = PropertySet::new(source, None);
        for name in names {
            if let Some(value) = properties.vec3(name)? {
                color = value;
                break 'find;
            }
        }
    }
    let factor = props.number(factor)?.unwrap_or(1.0).max(0.0);
    let [r, g, b] = color.map(|channel| channel * factor);
    Ok([nonnegative(r)?, nonnegative(g)?, nonnegative(b)?])
}

fn unit(value: f64) -> f32 {
    value.clamp(0.0, 1.0) as f32
}

fn nonnegative(value: f64) -> Result<f32, ImportError> {
    narrow(value.max(0.0))
}

fn narrow(value: f64) -> Result<f32, ImportError> {
    let value = value as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid("material value exceeds the finite f32 range"))
    }
}

#[derive(Clone, Copy)]
enum PbrField {
    BaseColor,
    BaseWeight,
    Metallic,
    Roughness,
    NormalStrength,
    DisplacementStrength,
    Emissive,
    EmissiveStrength,
    Coat,
    CoatRoughness,
    Sheen,
    SheenColor,
    SheenRoughness,
    Specular,
    SpecularColor,
    Opacity,
    AlphaCutoff,
}

impl PbrField {
    const COUNT: usize = Self::AlphaCutoff as usize + 1;

    fn read(key: &str) -> Option<Self> {
        use PbrField::*;
        if key == "3dsMax|main|glossiness" {
            // 3ds Max uses glossiness for its specular workflow and roughness for metalness.
            return Some(Roughness);
        }
        if matches!(
            key,
            "Emissive"
                | "EmissiveColor"
                | "Specular"
                | "SpecularFactor"
                | "SpecularColor"
                | "Opacity"
        ) {
            return None;
        }
        Some(match PropertyName::new(key, false)?.as_bytes() {
            b"basecolor" | b"color" => BaseColor,
            b"baseweight" | b"basefactor" => BaseWeight,
            b"metallic" | b"metalness" => Metallic,
            b"roughness" | b"specularroughness" => Roughness,
            b"normalstrength" | b"normalscale" | b"bumpmapamt" => NormalStrength,
            b"displacementamt" => DisplacementStrength,
            b"emissive" | b"emissivecolor" | b"emissioncolor" | b"emitcolor" => Emissive,
            b"emissiveintensity" | b"emissivestrength" | b"emissionstrength" | b"emission" => {
                EmissiveStrength
            }
            b"coat" | b"coating" | b"coatweight" | b"clearcoat" | b"clearcoatfactor"
            | b"coatfactor" => Coat,
            b"coatroughness" | b"coatrough" | b"clearcoatroughness" => CoatRoughness,
            b"sheen" | b"sheenweight" => Sheen,
            b"sheencolor" | b"sheentint" => SheenColor,
            b"sheenroughness" => SheenRoughness,
            b"specular" | b"specularfactor" | b"speculariorlevel" => Specular,
            b"specularcolor" | b"reflcolor" => SpecularColor,
            b"opacity" | b"alpha" => Opacity,
            b"alphacutoff" | b"alphathreshold" => AlphaCutoff,
            _ => return None,
        })
    }
}

type Input<'tree, 'source> = (&'tree FbxNode<'source>, usize);
type ColorFactor = ([f64; 3], Option<f64>);

struct PbrInputs<'tree, 'source>([Option<Input<'tree, 'source>>; PbrField::COUNT]);

impl<'tree, 'source> PbrInputs<'tree, 'source> {
    fn read(
        object: &'tree FbxNode<'source>,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut fields = Self([None; PbrField::COUNT]);
        for (table, tag, start) in [("Properties70", "P", 4), ("Properties60", "Property", 3)] {
            if let Some(table) = object.child(table) {
                for row in table.children.iter().rev().filter(|row| row.name == tag) {
                    context.check_cancelled()?;
                    if matches!(row.text(1), Some("Reference" | "object"))
                        && row.properties.len() == start
                    {
                        continue;
                    }
                    if let Some(field) = row.text(0).and_then(PbrField::read) {
                        fields.0[field as usize].get_or_insert((row, start));
                    }
                }
            }
        }
        for node in &object.children {
            context.check_cancelled()?;
            if let Some(field) = PbrField::read(node.name) {
                fields.0[field as usize].get_or_insert((node, 0));
            }
        }
        Ok(fields)
    }

    fn has_pbr_factors(&self) -> bool {
        use PbrField::*;
        [
            BaseColor,
            BaseWeight,
            Metallic,
            Roughness,
            Emissive,
            EmissiveStrength,
            Coat,
            CoatRoughness,
            Sheen,
            SheenColor,
            SheenRoughness,
            Specular,
            SpecularColor,
        ]
        .into_iter()
        .any(|field| self.0[field as usize].is_some())
    }

    fn number(&self, field: PbrField) -> Result<Option<f64>, ImportError> {
        let Some((node, index)) = self.0[field as usize] else {
            return Ok(None);
        };
        number(node, index).map(Some)
    }

    fn color(&self, field: PbrField) -> Result<Option<ColorFactor>, ImportError> {
        let Some((node, index)) = self.0[field as usize] else {
            return Ok(None);
        };
        let alpha = node
            .properties
            .get(index + 3)
            .map(|_| number(node, index + 3))
            .transpose()?;
        Ok(Some((
            [
                number(node, index)?,
                number(node, index + 1)?,
                number(node, index + 2)?,
            ],
            alpha,
        )))
    }
}

fn number(node: &FbxNode<'_>, index: usize) -> Result<f64, ImportError> {
    node.number(index)
        .filter(|value| value.is_finite())
        .ok_or_else(|| {
            invalid(format_args!(
                "material property {:?} requires finite numbers",
                if node.name == "P" || node.name == "Property" {
                    node.text(0).unwrap_or(node.name)
                } else {
                    node.name
                }
            ))
        })
}
