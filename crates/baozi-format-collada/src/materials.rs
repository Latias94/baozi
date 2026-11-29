use std::{collections::HashMap, mem::size_of};

use baozi_core::{
    AlphaMode, BlendMode, LegacyMaterial, Material, MaterialId, MetadataValue,
    PbrMetallicRoughness, Scene, ShadingModel, TextureBinding, TextureChannelSwizzle, TextureRole,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportErrorKind, ImportMode};

use crate::xml::{Document, Element};
use crate::{copy_text, extra, fragment, invalid, push, reserve_map};

mod images;
mod textures;
mod uv;

pub(crate) use images::{image_reference, normalize_image_reference};
use textures::Textures;
pub(crate) use uv::{BoundMaterial, UvVariants};

const SHADING: &str = "collada.shading";
const TEXCOORD_SEMANTICS: &str = "collada.texcoord_semantics";
const TRANSPARENT_OPAQUE: &str = "collada.transparent_opaque";
const TRANSPARENT_COLOR: &str = "collada.transparent_color";
const TRANSPARENCY: &str = "collada.transparency";
const COLOR_BINDINGS: [(&str, TextureRole); 4] = [
    ("emission", TextureRole::Emissive),
    ("ambient", TextureRole::Ambient),
    ("diffuse", TextureRole::Diffuse),
    ("specular", TextureRole::Specular),
];
const MAX_BINDINGS: usize = COLOR_BINDINGS.len() + 1;

#[derive(Default)]
pub(crate) struct Materials<'a> {
    pub(crate) ids: HashMap<&'a str, MaterialId>,
    extra_sources: Vec<(MaterialId, Element<'a>)>,
}

impl<'a> Materials<'a> {
    fn extra_source(&self, id: MaterialId) -> Option<Element<'a>> {
        let index = self
            .extra_sources
            .binary_search_by_key(&id, |(id, _)| *id)
            .ok()?;
        Some(self.extra_sources[index].1)
    }

    pub(crate) fn capture_extras(
        &self,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        // Base materials serve as effect and UV-variant templates until projection finishes.
        for &(id, source) in &self.extra_sources {
            extra::capture(source, &mut scene[id].metadata, budget, ctx)?;
        }
        Ok(())
    }
}

pub(crate) fn read<'a>(
    doc: &'a Document<'_>,
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Materials<'a>, ImportError> {
    let mut materials = Materials::default();
    let capture_extra = extra::selection(ctx).is_some();
    let mut effects = HashMap::new();
    let mut textures = Textures::default();
    for library in doc.root().children_named("library_materials") {
        for element in library.children_named("material") {
            ctx.check_cancelled()?;
            let id = element.attr("id").filter(|id| !id.is_empty());
            let mut template = None;
            let material = material_effect(doc, element).and_then(|effect| {
                if let Some(&id) = effects.get(&effect.index()) {
                    return copy_material(&scene[id], budget);
                }
                template = Some(effect.index());
                read_effect(doc, effect, &mut textures, scene, budget, ctx)
            });
            let mut material = match material {
                Ok(material) => material,
                Err(error)
                    if ctx.mode() == ImportMode::Lenient
                        && matches!(error.kind(), ImportErrorKind::InvalidData { .. }) =>
                {
                    ctx.recover("collada.effect", error.to_string(), None)?;
                    Material::default()
                }
                Err(error) => return Err(error),
            };
            material.name = element
                .attr("name")
                .or(id)
                .map(|name| copy_text(name, ctx))
                .transpose()?;
            let material_id = append_material(scene, material, ctx)?;
            if capture_extra && element.child("extra").is_some() {
                push(&mut materials.extra_sources, (material_id, element), ctx)?;
            }
            if let Some(index) = template {
                reserve_map(&mut effects, budget, "COLLADA effect material IDs")?;
                effects.insert(index, material_id);
            }
            if let Some(id) = id {
                reserve_map(&mut materials.ids, budget, "COLLADA material IDs")?;
                materials.ids.insert(id, material_id);
            }
        }
    }
    Ok(materials)
}

fn material_effect<'a>(
    doc: &'a Document<'_>,
    material: Element<'a>,
) -> Result<Element<'a>, ImportError> {
    let instance = material
        .child("instance_effect")
        .ok_or_else(|| invalid("material is missing instance_effect"))?;
    let url = instance
        .attr("url")
        .ok_or_else(|| invalid("instance_effect is missing its URL"))?;
    doc.get(fragment(url)?)
        .filter(|effect| effect.name() == "effect")
        .ok_or_else(|| invalid("instance_effect does not reference an effect"))
}

pub(crate) struct EffectScopes<'a> {
    effect: Element<'a>,
    profile: Option<Element<'a>>,
    technique: Option<Element<'a>>,
}

impl<'a> EffectScopes<'a> {
    pub(crate) fn new(effect: Element<'a>) -> Self {
        let profile = effect.child("profile_COMMON");
        let technique = profile.and_then(|profile| profile.child("technique"));
        Self {
            effect,
            profile,
            technique,
        }
    }

    pub(crate) fn elements(self) -> impl Iterator<Item = Element<'a>> {
        [Some(self.effect), self.profile, self.technique]
            .into_iter()
            .flatten()
    }
}

fn read_effect(
    doc: &Document<'_>,
    effect: Element<'_>,
    textures: &mut Textures,
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Material, ImportError> {
    let scopes = EffectScopes::new(effect);
    let technique = scopes.technique.ok_or_else(|| {
        if scopes.profile.is_some() {
            invalid("profile_COMMON has no technique")
        } else {
            invalid("effect has no profile_COMMON")
        }
    })?;
    let shader = technique
        .children()
        .find(|child| matches!(child.name(), "phong" | "blinn" | "lambert" | "constant"))
        .ok_or_else(|| invalid("profile_COMMON has no supported shading model"))?;
    let params = Parameters::read(scopes, budget, ctx)?;
    let constant = shader.name() == "constant";
    let reflected = matches!(shader.name(), "phong" | "blinn");
    let transparency = Transparency::read(shader, &params)?;
    let alpha_color = transparency.color(shader, &params)?;
    let opacity = transparency.opacity(alpha_color);
    let ior = float(shader, "index_of_refraction", &params)?;
    let emission = color(shader, "emission", &params, [0.0; 3])?;

    let mut material = Material {
        ior,
        ..Material::default()
    };
    if constant {
        material.shading_model = ShadingModel::Unlit;
        if emission.into_iter().any(|channel| channel > 1.0) {
            ctx.recover(
                "collada.constant_color",
                "constant emission is outside Baozi's unlit base color range",
                None,
            )?;
        }
        let [r, g, b] = emission.map(|channel| channel.min(1.0));
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
            base_color: [r, g, b, opacity],
            metallic: 0.0,
            roughness: 1.0,
        });
    } else {
        material.shading_model = ShadingModel::LegacyPhong;
        material.emissive = emission;
        material.legacy = Some(LegacyMaterial {
            ambient: color(shader, "ambient", &params, [0.0; 3])?,
            diffuse: color(shader, "diffuse", &params, [1.0; 3])?,
            specular: if reflected {
                color(shader, "specular", &params, [0.0; 3])?
            } else {
                [0.0; 3]
            },
            emissive: emission,
            shininess: if reflected {
                float(shader, "shininess", &params)?.unwrap_or(0.0)
            } else {
                0.0
            },
            opacity,
            optical_density: ior.filter(|value| *value > 0.0),
        });
    }

    let mut semantics = [None; MAX_BINDINGS];
    for (property, mut role) in COLOR_BINDINGS {
        match (constant, reflected, role) {
            (true, _, TextureRole::Emissive) => role = TextureRole::BaseColor,
            (true, _, _) | (false, false, TextureRole::Specular) => continue,
            _ => {}
        }
        if let Some(texture) = shader
            .child(property)
            .and_then(|field| field.child("texture"))
            && let Some(id) = textures.read(doc, &params, texture, scene, budget, ctx)?
        {
            let mut binding = TextureBinding::new(role, id);
            if matches!(role, TextureRole::Diffuse | TextureRole::BaseColor) {
                // The common profile samples coverage from the transparent term.
                binding.swizzle = TextureChannelSwizzle::RGB;
            }
            attach_binding(&mut material, &mut semantics, binding, texture, ctx)?;
        }
    }
    if let Some(texture) = shader
        .child("transparent")
        .and_then(|field| field.child("texture"))
        && let Some(id) = textures.read(doc, &params, texture, scene, budget, ctx)?
    {
        let mut binding = TextureBinding::new(TextureRole::Opacity, id);
        if !transparency.rgb {
            binding.swizzle = TextureChannelSwizzle::ALPHA;
        }
        // RGB luminance and inverted alpha require the mode metadata in addition
        // to the sampled channel. Baozi's typed opacity role has one data lane.
        binding.strength = transparency.factor;
        attach_binding(&mut material, &mut semantics, binding, texture, ctx)?;
        put_text(&mut material, TRANSPARENT_OPAQUE, transparency.mode, ctx)?;
    }
    if transparency.rgb
        && let Some(color) = alpha_color
    {
        put_text(&mut material, TRANSPARENT_OPAQUE, transparency.mode, ctx)?;
        put_metadata(
            &mut material,
            TRANSPARENT_COLOR,
            MetadataValue::Vec4(color),
            ctx,
        )?;
        put_metadata(
            &mut material,
            TRANSPARENCY,
            MetadataValue::Float(f64::from(transparency.factor)),
            ctx,
        )?;
    }
    material.alpha_mode = if opacity < 1.0 || material.binding(TextureRole::Opacity).is_some() {
        AlphaMode::Blend(BlendMode::Alpha)
    } else {
        AlphaMode::Opaque
    };
    put_text(&mut material, SHADING, shader.name(), ctx)?;
    if semantics.iter().any(Option::is_some) {
        let semantics = &semantics[..material.bindings.len()];
        let mut values = budget.array(semantics.len(), "COLLADA texture coordinate semantics")?;
        for semantic in semantics {
            values.push(match semantic {
                Some(value) => MetadataValue::String(copy_text(value, ctx)?),
                None => MetadataValue::Null,
            });
        }
        put_metadata(
            &mut material,
            TEXCOORD_SEMANTICS,
            MetadataValue::Array(values),
            ctx,
        )?;
    }
    Ok(material)
}

fn attach_binding<'a>(
    material: &mut Material,
    semantics: &mut [Option<&'a str>; MAX_BINDINGS],
    mut binding: TextureBinding,
    element: Element<'a>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let semantic = element.attr("texcoord").filter(|value| !value.is_empty());
    binding.uv_set = semantic.and_then(implicit_uv_set).unwrap_or(0);
    semantics[material.bindings.len()] = semantic;
    push(&mut material.bindings, binding, ctx)
}

fn implicit_uv_set(semantic: &str) -> Option<u32> {
    ["TEXCOORD_", "TEXCOORD", "CHANNEL", "UVSET", "TEX", "UV"]
        .into_iter()
        .find_map(|prefix| semantic.strip_prefix(prefix)?.parse().ok())
}

fn put_text(
    material: &mut Material,
    key: &str,
    value: &str,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    put_metadata(
        material,
        key,
        MetadataValue::String(copy_text(value, ctx)?),
        ctx,
    )
}

fn put_metadata(
    material: &mut Material,
    key: &str,
    value: MetadataValue,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    charge_metadata(&material.metadata, ctx)?;
    material.metadata.insert(copy_text(key, ctx)?, value);
    Ok(())
}

fn charge_metadata(
    metadata: &baozi_core::MetadataMap,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if metadata.is_empty() {
        // One small B-tree node holds all metadata emitted for a common material.
        ctx.reserve_bytes("COLLADA material metadata", METADATA_ALLOCATION as u64)?
            .commit();
    }
    Ok(())
}

const METADATA_ALLOCATION: usize = 16 * size_of::<(String, MetadataValue)>();

fn append_material(
    scene: &mut Scene,
    material: Material,
    ctx: &ImportContext<'_>,
) -> Result<MaterialId, ImportError> {
    let id = MaterialId::try_from(scene.materials.len())
        .map_err(|_| invalid("material ID exceeds u32"))?;
    push(&mut scene.materials, material, ctx)?;
    Ok(id)
}

fn copy_material(material: &Material, budget: &DecodeBudget) -> Result<Material, ImportError> {
    let string_bytes = |value: &MetadataValue| match value {
        MetadataValue::String(text) => text.len(),
        _ => 0,
    };
    let mut text_bytes = material.name.as_ref().map_or(0, String::len);
    let mut coordinates = 0;
    for (key, value) in &material.metadata {
        text_bytes += key.len() + string_bytes(value);
        if let MetadataValue::Array(values) = value {
            coordinates += values.len();
            text_bytes += values.iter().map(string_bytes).sum::<usize>();
        }
    }
    budget.charge_arrays(&[
        (text_bytes, 1),
        (coordinates, size_of::<MetadataValue>()),
        (material.bindings.len(), size_of::<TextureBinding>()),
        (
            usize::from(!material.metadata.is_empty()),
            METADATA_ALLOCATION,
        ),
    ])?;
    Ok(material.clone())
}

#[derive(Default)]
struct Parameters<'a> {
    values: HashMap<&'a str, Element<'a>>,
    images: HashMap<&'a str, Element<'a>>,
}

impl<'a> Parameters<'a> {
    fn read(
        scopes: EffectScopes<'a>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut params = Self::default();
        for scope in scopes.elements() {
            for child in scope.children() {
                ctx.check_cancelled()?;
                if child.name() == "newparam" {
                    let sid = child
                        .attr("sid")
                        .filter(|sid| !sid.is_empty())
                        .ok_or_else(|| invalid("newparam is missing a sid"))?;
                    reserve_map(&mut params.values, budget, "COLLADA effect parameters")?;
                    params.values.insert(sid, child);
                } else if child.name() == "image"
                    && let Some(id) = child.attr("id")
                {
                    reserve_map(&mut params.images, budget, "COLLADA effect image IDs")?;
                    params.images.insert(id, child);
                }
            }
        }
        Ok(params)
    }

    fn get(&self, sid: &str) -> Option<Element<'a>> {
        self.values.get(sid).copied()
    }

    fn property(&self, field: Element<'a>, kind: &str) -> Result<Option<Element<'a>>, ImportError> {
        let Some(reference) = field.child("param") else {
            return Ok(field.child(kind));
        };
        let value = reference
            .attr("ref")
            .and_then(|sid| self.get(sid))
            .and_then(|parameter| {
                parameter.child(kind).or_else(|| {
                    if kind == "color" {
                        parameter.child("float4")
                    } else {
                        None
                    }
                })
            })
            .ok_or_else(|| invalid("material param does not resolve to the required value type"))?;
        Ok(Some(value))
    }
}

fn color(
    shader: Element<'_>,
    property: &str,
    params: &Parameters<'_>,
    default: [f32; 3],
) -> Result<[f32; 3], ImportError> {
    let Some(field) = shader.child(property) else {
        return Ok(default);
    };
    if field.child("texture").is_some() {
        return Ok([1.0; 3]);
    }
    let value = params
        .property(field, "color")?
        .ok_or_else(|| invalid("material color is missing its value"))?;
    let [r, g, b, _] = rgba(value.text())?;
    Ok([r, g, b])
}

fn float(
    shader: Element<'_>,
    property: &str,
    params: &Parameters<'_>,
) -> Result<Option<f32>, ImportError> {
    let Some(field) = shader.child(property) else {
        return Ok(None);
    };
    let value = params
        .property(field, "float")?
        .ok_or_else(|| invalid("material scalar is missing its value"))?;
    nonnegative(value.text().trim()).map(Some)
}

fn rgba(text: &str) -> Result<[f32; 4], ImportError> {
    let mut values = text.split_ascii_whitespace();
    let mut channels = [1.0; 4];
    for channel in &mut channels[..3] {
        *channel = nonnegative(
            values
                .next()
                .ok_or_else(|| invalid("material color needs RGB components"))?,
        )?;
    }
    if let Some(alpha) = values.next() {
        channels[3] = nonnegative(alpha)?;
    }
    if values.next().is_some() {
        return Err(invalid("material color has too many components"));
    }
    Ok(channels)
}

fn nonnegative(text: &str) -> Result<f32, ImportError> {
    text.parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or_else(|| invalid("material value must be finite and nonnegative"))
}

struct Transparency<'a> {
    mode: &'a str,
    rgb: bool,
    inverted: bool,
    factor: f32,
}

impl<'a> Transparency<'a> {
    fn read(shader: Element<'a>, params: &Parameters<'_>) -> Result<Self, ImportError> {
        let mode = shader
            .child("transparent")
            .and_then(|field| field.attr("opaque"))
            .unwrap_or("A_ONE");
        let (rgb, inverted) = match mode {
            "A_ONE" => (false, false),
            "RGB_ZERO" => (true, true),
            "A_ZERO" => (false, true),
            "RGB_ONE" => (true, false),
            _ => return Err(invalid("unknown material opaque mode")),
        };
        let factor = float(shader, "transparency", params)?.unwrap_or(1.0);
        if factor > 1.0 {
            return Err(invalid("material transparency factor exceeds one"));
        }
        Ok(Self {
            mode,
            rgb,
            inverted,
            factor,
        })
    }

    fn color(
        &self,
        shader: Element<'_>,
        params: &Parameters<'_>,
    ) -> Result<Option<[f32; 4]>, ImportError> {
        if let Some(field) = shader.child("transparent") {
            if field.child("texture").is_some() {
                return Ok(None);
            }
            let color = params
                .property(field, "color")?
                .ok_or_else(|| invalid("transparent is missing its color or texture"))?;
            return rgba(color.text()).map(Some);
        }
        Ok(Some([0.0, 0.0, 0.0, 1.0]))
    }

    fn opacity(&self, color: Option<[f32; 4]>) -> f32 {
        let Some(rgba) = color else {
            return 1.0;
        };
        let [r, g, b, a] = rgba.map(f64::from);
        let value = if self.rgb {
            0.212_671 * r + 0.715_160 * g + 0.072_169 * b
        } else {
            a
        } * f64::from(self.factor);
        let opacity = if self.inverted { 1.0 - value } else { value };
        opacity.clamp(0.0, 1.0) as f32
    }
}
