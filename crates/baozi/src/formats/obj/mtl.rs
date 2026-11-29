use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
    sync::Arc,
};

use baozi_core::{
    AlphaMode, AnisotropyFactors, BlendMode, ClearcoatFactors, ColorInterpretation, Image,
    ImageData, ImageId, LegacyMaterial, Material, MetadataMap, MetadataValue, PbrMetallicRoughness,
    Sampler, SamplerId, Scene, ShadingModel, SheenFactors, Texture, TextureAddressMode,
    TextureBinding, TextureChannel, TextureChannelSwizzle as Swizzle, TextureId, TextureRole,
    TextureTransform, Vec2,
};
use baozi_import::{
    AssetHandle, AssetPath, DecodeBudget, Diagnostic, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, SourceLocation, try_reserve, try_reserve_set,
    util::text::{TextScanner, decode_text},
};

use super::{not_found, path_operand, uncomment_quoted};

const DISSOLVE_HALO: &str = "obj:dissolve_halo";
const CLEARCOAT_THICKNESS: &str = "obj:clearcoat_thickness";
const SPHERE_REFLECTION: &str = "obj:reflection_sphere";

pub(super) type Definitions = HashMap<String, (Arc<AssetPath>, Definition)>;

pub(super) fn read_mtl(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    definitions: &mut Definitions,
) -> Result<(), ImportError> {
    let mut parsed = HashMap::new();
    let mut current: Option<(String, Definition)> = None;
    scan_mtl(bytes, origin, ctx, |source, keyword, value, ctx| {
        if keyword != "newmtl" {
            if let Some((_, definition)) = &mut current {
                definition.read(keyword, value, source, ctx)?;
            } else {
                source.issue(ctx, "obj.mtl_missing_name", "MTL property precedes newmtl")?;
            }
            return Ok(());
        }
        if let Some((name, definition)) = current.take() {
            parsed.insert(name, definition);
        }
        if value.is_empty() || value.contains('\0') {
            return source.issue(ctx, "obj.mtl_bad_name", "invalid MTL material name");
        }
        if parsed.contains_key(value) {
            source.issue(
                ctx,
                "obj.mtl_duplicate_material",
                format!("redefined MTL material {value:?}"),
            )?;
        } else {
            reserve_map(&mut parsed, "MTL definitions")?;
        }
        current = Some((value.to_owned(), Definition::default()));
        Ok(())
    })?;
    if let Some((name, definition)) = current {
        parsed.insert(name, definition);
    }

    let origin = Arc::new(origin.clone());
    for (name, definition) in parsed {
        ctx.check_cancelled()?;
        if !definitions.contains_key(&name) {
            reserve_map(definitions, "OBJ material definitions")?;
            definitions.insert(name, (Arc::clone(&origin), definition));
        }
    }
    Ok(())
}

pub(super) fn visit_texture_paths(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    mut visit: impl FnMut(String, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    scan_mtl(bytes, origin, ctx, |source, keyword, value, ctx| {
        if let Some(target) = map_target(keyword)
            && let Some(map) = Map::parse(target, value, source, ctx)?
        {
            visit(map.path, ctx)?;
        }
        Ok(())
    })
}

fn scan_mtl(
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
    fn read(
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
                let Ok(model @ 0..=10) = value.parse::<i64>() else {
                    return source.issue(
                        ctx,
                        "obj.mtl_bad_illum",
                        "invalid MTL illumination model",
                    );
                };
                self.metadata
                    .insert("obj:illum".to_owned(), MetadataValue::Int(model));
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
        let mut material = Material {
            name: Some(name),
            legacy: Some(self.legacy),
            emissive: self.legacy.emissive,
            ior: self.legacy.optical_density,
            sheen,
            clearcoat,
            anisotropy: self.anisotropy,
            shading_model: ShadingModel::LegacyPhong,
            metadata: self.metadata,
            ..Material::default()
        };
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum MapTarget {
    Uv(TextureRole),
    Reflection(&'static str),
}

fn map_target(keyword: &str) -> Option<MapTarget> {
    Some(MapTarget::Uv(match keyword.to_ascii_lowercase().as_str() {
        "map_ka" => TextureRole::Ambient,
        "map_kd" => TextureRole::Diffuse,
        "map_ks" => TextureRole::Specular,
        "map_ke" => TextureRole::Emissive,
        "map_d" | "map_tr" => TextureRole::Opacity,
        "map_bump" | "bump" => TextureRole::Height,
        "norm" | "map_kn" => TextureRole::Normal,
        "map_ns" => TextureRole::Shininess,
        "map_pr" => TextureRole::Roughness,
        "map_pm" => TextureRole::Metallic,
        "map_ps" => TextureRole::SheenColor,
        "map_pc" => TextureRole::Clearcoat,
        "map_pcr" => TextureRole::ClearcoatRoughness,
        "disp" | "map_disp" => TextureRole::Displacement,
        "refl" | "map_refl" => return Some(MapTarget::Reflection(SPHERE_REFLECTION)),
        _ => return None,
    }))
}

fn reflection_key(projection: &str) -> Option<&'static str> {
    Some(match projection.to_ascii_lowercase().as_str() {
        "sphere" => SPHERE_REFLECTION,
        "cube_top" => "obj:reflection_cube_top",
        "cube_bottom" => "obj:reflection_cube_bottom",
        "cube_front" => "obj:reflection_cube_front",
        "cube_back" => "obj:reflection_cube_back",
        "cube_left" => "obj:reflection_cube_left",
        "cube_right" => "obj:reflection_cube_right",
        _ => return None,
    })
}

struct Map {
    path: String,
    line: usize,
    target: MapTarget,
    transform: TextureTransform,
    clamp: bool,
    strength: f32,
    channel: Option<TextureChannel>,
}

impl Map {
    fn parse(
        mut target: MapTarget,
        mut value: &str,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let mut offset = [0.; 3];
        let mut scale = [1.; 3];
        let mut clamp = false;
        let mut strength = None;
        let mut channel = None;
        while value.starts_with('-') {
            ctx.check_cancelled()?;
            let (option, rest) = word(value);
            value = rest;
            let (argument, after) = word(rest);
            match option {
                "-o" | "-s" => {
                    let (target, default) = if option == "-o" {
                        (&mut offset, 0.)
                    } else {
                        (&mut scale, 1.)
                    };
                    let Some(components) = uv_tuple(&mut value, default) else {
                        return source.bad_map(ctx, "invalid MTL texture offset or scale");
                    };
                    *target = components;
                }
                "-clamp" => {
                    clamp = match argument {
                        "on" => true,
                        "off" => false,
                        _ => return source.bad_map(ctx, "expected on or off after MTL -clamp"),
                    };
                    value = after;
                }
                "-bm" => {
                    let Some(number) = finite(argument) else {
                        return source.bad_map(ctx, "expected a finite number after MTL -bm");
                    };
                    strength = Some(number);
                    value = after;
                }
                "-imfchan" => {
                    channel = Some(match argument {
                        "r" => Some(TextureChannel::Red),
                        "g" => Some(TextureChannel::Green),
                        "b" => Some(TextureChannel::Blue),
                        "m" | "a" => Some(TextureChannel::Alpha),
                        "l" | "z" => None,
                        _ => return source.bad_map(ctx, "invalid MTL -imfchan channel"),
                    });
                    value = after;
                }
                "-type" if matches!(target, MapTarget::Reflection(_)) => {
                    let Some(key) = reflection_key(argument) else {
                        return source.bad_map(ctx, "invalid MTL reflection projection");
                    };
                    target = MapTarget::Reflection(key);
                    value = after;
                }
                _ => {
                    source.issue(
                        ctx,
                        "obj.mtl_unsupported_texture_option",
                        format!("unsupported MTL texture option {option:?}"),
                    )?;
                    match option {
                        "-mm" => {
                            let (gain, rest) = word(after);
                            if finite(argument).is_none() || finite(gain).is_none() {
                                return source.bad_map(ctx, "invalid MTL texture option tuple");
                            }
                            value = rest;
                        }
                        "-t" => {
                            if uv_tuple(&mut value, 0.).is_none() {
                                return source.bad_map(ctx, "invalid MTL texture option tuple");
                            }
                        }
                        _ if !after.is_empty()
                            && !argument.starts_with('-')
                            && !argument.starts_with('"') =>
                        {
                            value = after;
                        }
                        _ => {}
                    }
                }
            }
        }
        let Some(path) = path_operand(value) else {
            return source.bad_map(ctx, "missing or invalid MTL texture path");
        };
        if let MapTarget::Uv(role) = target {
            if offset[2] != 0. || scale[2] != 1. {
                source.issue(
                    ctx,
                    "obj.mtl_texture_w_omitted",
                    "MTL texture W transform cannot be used with 2D UVs",
                )?;
            }
            if strength.is_some() && !matches!(role, TextureRole::Height | TextureRole::Normal) {
                source.issue(
                    ctx,
                    "obj.mtl_texture_strength_omitted",
                    "MTL -bm requires a bump or normal map",
                )?;
                strength = None;
            }
            if channel == Some(None) || (channel.is_some() && role == TextureRole::Normal) {
                source.issue(
                    ctx,
                    "obj.mtl_texture_channel_omitted",
                    "MTL -imfchan requires a representable channel and map role",
                )?;
                channel = None;
            }
        }
        Ok(Some(Self {
            path: path.to_owned(),
            line: source.line,
            target,
            transform: TextureTransform {
                offset: Vec2::new(offset[0], offset[1]),
                scale: Vec2::new(scale[0], scale[1]),
                ..TextureTransform::IDENTITY
            },
            clamp,
            strength: strength.unwrap_or(1.),
            channel: channel.flatten(),
        }))
    }

    fn binding(&self, role: TextureRole, texture: TextureId) -> TextureBinding {
        let mut binding = TextureBinding::new(role, texture);
        let swizzle = match role {
            TextureRole::BaseColor | TextureRole::Diffuse => self
                .channel
                .map(|channel| Swizzle::Four([channel, channel, channel, TextureChannel::Alpha])),
            TextureRole::Ambient
            | TextureRole::Specular
            | TextureRole::Emissive
            | TextureRole::SheenColor => self.channel.map(|channel| Swizzle::Three([channel; 3])),
            TextureRole::Normal => None,
            _ => {
                binding.color_interpretation = ColorInterpretation::Data;
                Some(Swizzle::One([self.channel.unwrap_or(TextureChannel::Red)]))
            }
        };
        if let Some(swizzle) = swizzle {
            binding.swizzle = swizzle;
        }
        binding.transform = self.transform;
        binding.strength = self.strength;
        binding
    }
}

pub(super) struct TextureCache {
    budget: DecodeBudget,
    payloads: HashSet<(*const u8, usize)>,
    images: HashMap<AssetPath, ImageId>,
    textures: HashMap<(ImageId, bool), TextureId>,
    samplers: [Option<SamplerId>; 2],
}

impl TextureCache {
    pub(super) fn new(ctx: &ImportContext<'_>) -> Self {
        Self {
            budget: DecodeBudget::new(*ctx.limits(), ctx.budget()),
            payloads: HashSet::new(),
            images: HashMap::new(),
            textures: HashMap::new(),
            samplers: [None; 2],
        }
    }

    fn read(
        &mut self,
        map: &Map,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
        scene: &mut Scene,
    ) -> Result<Option<TextureId>, ImportError> {
        let Some(image) = self.read_image(map, source, ctx, &mut scene.images)? else {
            return Ok(None);
        };
        let key = (image, map.clamp);
        if let Some(&texture) = self.textures.get(&key) {
            return Ok(Some(texture));
        }
        let texture_id = TextureId(arena_index(scene.textures.len(), "MTL textures")?);
        try_reserve(&mut scene.textures, 1, "MTL textures")?;
        reserve_map(&mut self.textures, "MTL texture handles")?;
        let sampler_slot = &mut self.samplers[usize::from(map.clamp)];
        let sampler = if let Some(id) = *sampler_slot {
            id
        } else {
            let id = SamplerId(arena_index(scene.samplers.len(), "MTL samplers")?);
            try_reserve(&mut scene.samplers, 1, "MTL samplers")?;
            let address = if map.clamp {
                TextureAddressMode::Decal
            } else {
                TextureAddressMode::Repeat
            };
            let mut sampler = Sampler::default();
            sampler.address_u = address;
            sampler.address_v = address;
            scene.samplers.push(sampler);
            *sampler_slot = Some(id);
            id
        };
        let mut texture = Texture::new(image);
        texture.sampler = Some(sampler);
        scene.textures.push(texture);
        self.textures.insert(key, texture_id);
        Ok(Some(texture_id))
    }

    fn read_image(
        &mut self,
        map: &Map,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
        images: &mut Vec<Image>,
    ) -> Result<Option<ImageId>, ImportError> {
        let identity = |bytes: &[u8]| (bytes.as_ptr(), bytes.len());
        let mut empty = false;
        let read = ctx.read_relative_checked(source.origin, &map.path, |handle, size| {
            if size == 0 {
                empty = true;
                return Err(ImportError::invalid_data("empty MTL texture image"));
            }
            if !matches!(handle, AssetHandle::Bytes(bytes) if self.payloads.contains(&identity(bytes))) {
                self.budget.check_image_bytes(size)?;
            }
            Ok(())
        });
        ctx.check_cancelled()?;
        let (path, bytes) = match read {
            Ok((path, bytes)) => (path, Some(bytes)),
            Err(_) if empty => {
                source.issue(
                    ctx,
                    "obj.mtl_empty_image",
                    format!("empty MTL texture image {}", map.path),
                )?;
                return Ok(None);
            }
            Err(error) if ctx.mode() == ImportMode::Lenient && not_found(&error) => {
                let path = match error.kind() {
                    ImportErrorKind::Asset { path, .. } => path.clone(),
                    _ => source.origin.resolve_from_file(&map.path)?,
                };
                (path, None)
            }
            Err(error) => return Err(error),
        };
        if let Some(&image) = self.images.get(&path) {
            return Ok(Some(image));
        }
        let media_type = image_media_type(&path);
        let data = if let Some(bytes) = bytes {
            let key = identity(&bytes);
            if !self.payloads.contains(&key) {
                self.budget.count_image_bytes(bytes.len() as u64)?;
                try_reserve_set(&mut self.payloads, 1, "MTL image payloads")?;
                self.payloads.insert(key);
            }
            ImageData::Encoded {
                bytes,
                media_type,
                uri: Some(map.path.clone()),
            }
        } else {
            source.issue(
                ctx,
                "obj.mtl_missing_image",
                format!("MTL texture image {path} is missing"),
            )?;
            ImageData::External {
                uri: path.as_str().to_owned(),
                media_type,
            }
        };
        let image_id = ImageId(arena_index(images.len(), "MTL images")?);
        try_reserve(images, 1, "MTL images")?;
        reserve_map(&mut self.images, "MTL image handles")?;
        let mut image = Image::new(data);
        image.name = Some(path.as_str().to_owned());
        images.push(image);
        self.images.insert(path, image_id);
        Ok(Some(image_id))
    }
}

fn image_media_type(path: &AssetPath) -> Option<String> {
    let extension = path.extension()?.to_ascii_lowercase();
    let subtype = match extension.as_str() {
        "jpg" => "jpeg",
        "tif" => "tiff",
        "tga" => "x-tga",
        "dds" => "vnd-ms.dds",
        "png" | "jpeg" | "webp" | "gif" | "bmp" | "tiff" | "ktx" | "ktx2" => &extension,
        _ => return None,
    };
    Some(format!("image/{subtype}"))
}

#[derive(Clone, Copy)]
struct Statement<'a> {
    origin: &'a AssetPath,
    line: usize,
}

impl Statement<'_> {
    fn issue(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ImportError> {
        let location = source_location(self.origin, Some(self.line));
        if ctx.mode() == ImportMode::Strict {
            Err(ImportError::invalid_at(message, location))
        } else {
            ctx.warn(Diagnostic::warning(code, message).at(location));
            Ok(())
        }
    }

    fn bad_map(
        self,
        ctx: &mut ImportContext<'_>,
        message: &'static str,
    ) -> Result<Option<Map>, ImportError> {
        self.issue(ctx, "obj.mtl_bad_map", message).map(|()| None)
    }
}

fn source_location(origin: &AssetPath, line: Option<usize>) -> SourceLocation {
    SourceLocation {
        path: Some(origin.clone()),
        line,
        ..SourceLocation::default()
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

fn word(text: &str) -> (&str, &str) {
    text.split_once(|ch: char| ch.is_ascii_whitespace())
        .map_or((text, ""), |(word, rest)| (word, rest.trim_ascii_start()))
}

fn finite(value: &str) -> Option<f32> {
    value.parse::<f32>().ok().filter(|value| value.is_finite())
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

fn uv_tuple(value: &mut &str, default: f32) -> Option<[f32; 3]> {
    let (first, rest) = word(value);
    let mut components = [finite(first)?, default, default];
    *value = rest;
    for component in &mut components[1..] {
        let (token, rest) = word(value);
        let Ok(number) = token.parse::<f32>() else {
            break;
        };
        if !number.is_finite() {
            return None;
        }
        *component = number;
        *value = rest;
    }
    Some(components)
}

fn arena_index(index: usize, resource: &'static str) -> Result<u32, ImportError> {
    ImportLimits::check_count(resource, index, u32::MAX as usize)?;
    Ok(index as u32)
}

fn reserve_map<K: Eq + Hash, V>(
    values: &mut HashMap<K, V>,
    resource: &'static str,
) -> Result<(), ImportError> {
    values.try_reserve(1).map_err(|_| allocation(resource, 1))
}

fn allocation(resource: &'static str, additional: usize) -> ImportError {
    ImportErrorKind::Allocation {
        resource,
        additional,
    }
    .into()
}
