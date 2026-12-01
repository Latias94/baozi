use baozi_core::{
    AlphaMode, AnisotropyFactors, BlendMode, ClearcoatFactors, LegacyMaterial, Material,
    MetadataMap, MetadataValue, PbrMetallicRoughness, Scene, ShadingModel, SheenFactors,
    TextureRole,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::number::{parse_f64, parse_i64};
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError,
    util::text::{TextScanner, decode_text},
};

use super::super::uncomment_quoted;
use super::{
    Statement, allocation, finite,
    maps::{Map, MapTarget, TextureCache, map_target},
    source_location, word,
};

const DISSOLVE_HALO: &str = "obj:dissolve_halo";
const CLEARCOAT_THICKNESS: &str = "obj:clearcoat_thickness";

pub(super) fn scan_mtl(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    mut visit: impl FnMut(Statement<'_>, &str, &str, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    ctx.check_cancelled()?;
    let (text, recovered) = decode_text(bytes, ctx.mode()).map_err(|error| {
        ImportError::invalid_at(error.to_string(), source_location(origin, None))
    })?;
    if recovered {
        ctx.warn(
            Diagnostic::warning("obj.mtl_encoding", "MTL text required fallback decoding")
                .at(source_location(origin, None)),
        );
    }

    let mut lines = TextScanner::new(&text);
    let mut continued = String::new();
    while let Some(line) = lines.next() {
        ctx.check_cancelled()?;
        let source = Statement {
            origin,
            line: line.number,
        };
        let mut quoted = false;
        let mut text = uncomment_quoted(line.text, &mut quoted).trim_ascii();
        continued.clear();
        while let Some(prefix) = text.strip_suffix('\\') {
            ctx.check_cancelled()?;
            let Some(next) = lines.next() else {
                source.issue(
                    ctx,
                    "obj.mtl_continuation",
                    "unfinished MTL line continuation",
                )?;
                text = prefix;
                break;
            };
            append_line(&mut continued, prefix)?;
            text = uncomment_quoted(next.text, &mut quoted).trim_ascii();
        }
        if !continued.is_empty() {
            append_line(&mut continued, text)?;
            text = continued.trim_ascii();
        }
        let (keyword, value) = word(text);
        if !keyword.is_empty() {
            visit(source, keyword, value, ctx)?;
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Definition {
    legacy: LegacyMaterial,
    roughness: Option<f32>,
    metallic: Option<f32>,
    sheen: Option<[f32; 3]>,
    clearcoat: Option<f32>,
    clearcoat_roughness: Option<f32>,
    anisotropy: Option<AnisotropyFactors>,
    metadata: MetadataMap,
    maps: Vec<Map>,
}

impl Definition {
    pub(super) fn read(
        &mut self,
        keyword: &str,
        value: &str,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        match keyword {
            "Ka" | "Kd" | "Ks" | "Ke" | "Tf" | "Ps" => {
                let color = rgb(value).and_then(|color| {
                    (keyword != "Ps" || color.iter().all(|&component| component <= 1.))
                        .then_some(color)
                        .ok_or("obj.mtl_bad_float")
                });
                let color = match color {
                    Ok(color) => color,
                    Err(code) => {
                        return source.issue(ctx, code, format!("invalid MTL {keyword} color"));
                    }
                };
                match keyword {
                    "Ka" => self.legacy.ambient = color,
                    "Kd" => self.legacy.diffuse = color,
                    "Ks" => self.legacy.specular = color,
                    "Ke" => self.legacy.emissive = color,
                    "Tf" => {
                        self.metadata.insert(
                            "obj:transmission_filter".to_owned(),
                            MetadataValue::Vec3(color),
                        );
                    }
                    _ => self.sheen = Some(color),
                }
            }
            "Ns" | "d" | "Tr" | "Ni" | "Pr" | "Pm" | "Pc" | "Pcr" | "aniso" | "anisor" => {
                let (first, rest) = word(value);
                let halo = keyword == "d" && first == "-halo";
                let value = if halo { rest } else { value };
                let number = finite(value).and_then(|number| match keyword {
                    "Ns" | "Pc" => (number >= 0.).then_some(number),
                    "Ni" => (number > 0.).then_some(number),
                    "anisor" => {
                        let radians = number * std::f32::consts::TAU;
                        radians.is_finite().then_some(radians)
                    }
                    _ => (0. ..=1.).contains(&number).then_some(number),
                });
                let Some(number) = number else {
                    return source.issue(
                        ctx,
                        "obj.mtl_bad_float",
                        format!("invalid MTL {keyword} value"),
                    );
                };
                match keyword {
                    "Ns" => self.legacy.shininess = number,
                    "d" | "Tr" => {
                        self.legacy.opacity = if keyword == "Tr" { 1. - number } else { number };
                        if halo {
                            self.metadata
                                .insert(DISSOLVE_HALO.to_owned(), MetadataValue::Bool(true));
                        } else {
                            self.metadata.remove(DISSOLVE_HALO);
                        }
                    }
                    "Ni" => self.legacy.optical_density = Some(number),
                    "Pr" => self.roughness = Some(number),
                    "Pm" => self.metallic = Some(number),
                    "Pc" => {
                        if number > 1. {
                            source.issue(
                                ctx,
                                "obj.mtl_clearcoat_clamped",
                                "MTL clearcoat thickness exceeds the supported unit factor",
                            )?;
                            self.metadata.insert(
                                CLEARCOAT_THICKNESS.to_owned(),
                                MetadataValue::Float(f64::from(number)),
                            );
                        } else {
                            self.metadata.remove(CLEARCOAT_THICKNESS);
                        }
                        self.clearcoat = Some(number.min(1.));
                    }
                    "Pcr" => self.clearcoat_roughness = Some(number),
                    "aniso" => self.anisotropy.get_or_insert_default().strength = number,
                    _ => self.anisotropy.get_or_insert_default().rotation = number,
                }
            }
            "illum" => {
                let Ok(model @ 0..=10) = parse_i64(value) else {
                    return source.issue(
                        ctx,
                        "obj.mtl_bad_illum",
                        "invalid MTL illumination model",
                    );
                };
                self.metadata
                    .insert("obj:illum".to_owned(), MetadataValue::Int(model));
            }
            "sharpness" => {
                let Ok(sharpness @ 0.0..=1000.0) = parse_f64(value) else {
                    return source.issue(
                        ctx,
                        "obj.mtl_bad_sharpness",
                        "MTL reflection sharpness must be a number in [0, 1000]",
                    );
                };
                self.metadata
                    .insert("obj:sharpness".to_owned(), MetadataValue::Float(sharpness));
            }
            _ => {
                let Some(target) = map_target(keyword) else {
                    return source.issue(
                        ctx,
                        "obj.mtl_unknown_statement",
                        format!("unsupported MTL statement {keyword:?}"),
                    );
                };
                if let Some(map) = Map::parse(target, value, source, ctx)? {
                    self.maps.retain(|prior| prior.target != map.target);
                    try_reserve(&mut self.maps, 1, "MTL maps")?;
                    self.maps.push(map);
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        name: String,
        origin: &AssetPath,
        ctx: &mut ImportContext<'_>,
        scene: &mut Scene,
        textures: &mut TextureCache,
    ) -> Result<Material, ImportError> {
        let has_map = |role| {
            self.maps
                .iter()
                .any(|map| map.target == MapTarget::Uv(role))
        };
        let metallic_map = has_map(TextureRole::Metallic);
        let sheen = self
            .sheen
            .or_else(|| has_map(TextureRole::SheenColor).then_some([1.; 3]))
            .map(|color| SheenFactors {
                color,
                ..SheenFactors::default()
            });
        let coat_factor = self
            .clearcoat
            .or_else(|| has_map(TextureRole::Clearcoat).then_some(1.));
        let coat_roughness = self
            .clearcoat_roughness
            .or_else(|| has_map(TextureRole::ClearcoatRoughness).then_some(1.));
        let clearcoat =
            (coat_factor.is_some() || coat_roughness.is_some()).then(|| ClearcoatFactors {
                factor: coat_factor.unwrap_or_default(),
                roughness: coat_roughness.unwrap_or_default(),
            });
        let pbr = self.roughness.is_some()
            || self.metallic.is_some()
            || sheen.is_some()
            || clearcoat.is_some()
            || self.anisotropy.is_some()
            || metallic_map
            || has_map(TextureRole::Roughness);
        let mut material = Material::default();
        material.name = Some(name);
        material.legacy = Some(self.legacy);
        material.emissive = self.legacy.emissive;
        material.ior = self.legacy.optical_density;
        material.sheen = sheen;
        material.clearcoat = clearcoat;
        material.anisotropy = self.anisotropy;
        material.shading_model = ShadingModel::LegacyPhong;
        material.metadata = self.metadata;
        if pbr {
            let [r, g, b] = self.legacy.diffuse.map(|component| component.min(1.));
            material.shading_model = ShadingModel::PbrMetallicRoughness;
            material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
                base_color: [r, g, b, self.legacy.opacity],
                metallic: self.metallic.unwrap_or(if metallic_map { 1. } else { 0. }),
                roughness: self.roughness.unwrap_or(1.),
            });
        }
        let mut blend = self.legacy.opacity < 1.;
        try_reserve(&mut material.bindings, self.maps.len(), "MTL bindings")?;
        for map in self.maps {
            let role = match map.target {
                MapTarget::Uv(role) => role,
                MapTarget::Reflection(key) => {
                    ctx.warn(
                        Diagnostic::warning(
                            "obj.mtl_reflection_unbound",
                            "MTL reflection map was preserved without a texture binding",
                        )
                        .at(source_location(origin, Some(map.line))),
                    );
                    material
                        .metadata
                        .insert(key.to_owned(), MetadataValue::String(map.path));
                    continue;
                }
            };
            let source = Statement {
                origin,
                line: map.line,
            };
            if let Some(texture) = textures.read(&map, source, ctx, scene)? {
                let role = if pbr && role == TextureRole::Diffuse {
                    TextureRole::BaseColor
                } else {
                    role
                };
                blend |= role == TextureRole::Opacity;
                material.bindings.push(map.binding(role, texture));
            }
        }
        if blend {
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
        }
        Ok(material)
    }
}

fn append_line(target: &mut String, text: &str) -> Result<(), ImportError> {
    let additional = text.len() + 1;
    target
        .try_reserve(additional)
        .map_err(|_| allocation("MTL line continuation", additional))?;
    target.push_str(text);
    target.push(' ');
    Ok(())
}

fn rgb(value: &str) -> Result<[f32; 3], &'static str> {
    let mut words = value.split_ascii_whitespace();
    let component = |word| {
        finite(word)
            .filter(|&value| value >= 0.)
            .ok_or("obj.mtl_bad_float")
    };
    let red = component(words.next().ok_or("obj.mtl_bad_color")?)?;
    let green = words.next().map(component).transpose()?.unwrap_or(red);
    let blue = words.next().map(component).transpose()?.unwrap_or(red);
    if words.next().is_some() {
        return Err("obj.mtl_bad_color");
    }
    Ok([red, green, blue])
}
