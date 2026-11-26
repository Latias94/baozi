use std::{collections::HashMap, hash::Hash, io::ErrorKind};

use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Image, ImageData, ImageId, LegacyMaterial, Material,
    MaterialId, MetadataValue, PbrMetallicRoughness, Sampler, SamplerId, Scene, ShadingModel,
    SheenFactors, Texture, TextureAddressMode, TextureBinding, TextureChannel,
    TextureChannelSwizzle as Swizzle, TextureId, TextureRole, TextureTransform, Vec2,
};
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    IoError, SourceLocation, try_reserve,
    util::text::{TextScanner, decode_text},
};

type TextureCache = HashMap<(AssetPath, bool), TextureId>;

pub(super) fn read_mtl(
    bytes: &[u8],
    origin: &AssetPath,
    ctx: &mut ImportContext<'_>,
    scene: &mut Scene,
    handles: &mut HashMap<String, MaterialId>,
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
    let mut definitions = Vec::<Definition>::new();
    let mut names = HashMap::<String, usize>::new();
    let mut current: Option<usize> = None;
    while let Some(line) = lines.next() {
        ctx.check_cancelled()?;
        let source = Statement {
            origin,
            line: line.number,
        };
        let mut quoted = false;
        let mut text = uncomment(line.text, &mut quoted);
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
            text = uncomment(next.text, &mut quoted);
        }
        if !continued.is_empty() {
            append_line(&mut continued, text)?;
            text = continued.trim_ascii();
        }
        let (keyword, value) = word(text);
        if keyword.is_empty() {
            continue;
        }
        if keyword != "newmtl" {
            if let Some(index) = current {
                definitions[index].read(keyword, value, source, ctx)?;
            } else {
                source.issue(ctx, "obj.mtl_missing_name", "MTL property precedes newmtl")?;
            }
            continue;
        }
        if value.is_empty() || value.contains('\0') {
            source.issue(ctx, "obj.mtl_bad_name", "invalid MTL material name")?;
            current = None;
            continue;
        }
        let index = if let Some(&index) = names.get(value) {
            source.issue(
                ctx,
                "obj.mtl_duplicate_material",
                format!("redefined MTL material {value:?}"),
            )?;
            definitions[index] = Definition::new(value);
            index
        } else {
            try_reserve(&mut definitions, 1, "MTL definitions")?;
            reserve_map(&mut names, "MTL material names")?;
            let index = definitions.len();
            definitions.push(Definition::new(value));
            names.insert(value.to_owned(), index);
            index
        };
        current = Some(index);
    }

    let mut textures = HashMap::new();
    for definition in definitions {
        ctx.check_cancelled()?;
        // Libraries are searched in OBJ declaration order. Only effective maps acquire images.
        if handles.contains_key(&definition.name) {
            continue;
        }
        let id = MaterialId(arena_index(scene.materials.len(), "MTL materials")?);
        try_reserve(&mut scene.materials, 1, "MTL materials")?;
        reserve_map(handles, "OBJ material handles")?;
        let (name, material) = definition.finish(origin, ctx, scene, &mut textures)?;
        scene.materials.push(material);
        handles.insert(name, id);
    }
    Ok(())
}

#[derive(Default)]
struct Definition {
    name: String,
    legacy: LegacyMaterial,
    roughness: Option<f32>,
    metallic: Option<f32>,
    sheen: Option<f32>,
    illum: Option<i64>,
    maps: Vec<Map>,
}

impl Definition {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    fn read(
        &mut self,
        keyword: &str,
        value: &str,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        match keyword {
            "Ka" | "Kd" | "Ks" | "Ke" => match rgb(value) {
                Ok(color) => match keyword {
                    "Ka" => self.legacy.ambient = color,
                    "Kd" => self.legacy.diffuse = color,
                    "Ks" => self.legacy.specular = color,
                    _ => self.legacy.emissive = color,
                },
                Err(code) => {
                    return source.issue(ctx, code, format!("invalid MTL {keyword} color"));
                }
            },
            "Ns" | "d" | "Tr" | "Ni" | "Pr" | "Pm" | "Ps" => {
                let number = finite(value).filter(|&number| match keyword {
                    "Ns" => number >= 0.,
                    "Ni" => number > 0.,
                    _ => (0. ..=1.).contains(&number),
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
                    "d" => self.legacy.opacity = number,
                    "Tr" => self.legacy.opacity = 1. - number,
                    "Ni" => self.legacy.optical_density = Some(number),
                    "Pr" => self.roughness = Some(number),
                    "Pm" => self.metallic = Some(number),
                    _ => self.sheen = Some(number),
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
                self.illum = Some(model);
            }
            _ => {
                let Some(role) = map_role(keyword) else {
                    return source.issue(
                        ctx,
                        "obj.mtl_unknown_statement",
                        format!("unsupported MTL statement {keyword:?}"),
                    );
                };
                if let Some(map) = Map::parse(role, value, source, ctx)? {
                    // Replacing a role moves its effective declaration to the end.
                    self.maps.retain(|prior| prior.role != role);
                    try_reserve(&mut self.maps, 1, "MTL maps")?;
                    self.maps.push(map);
                }
            }
        }
        Ok(())
    }

    fn finish(
        self,
        origin: &AssetPath,
        ctx: &mut ImportContext<'_>,
        scene: &mut Scene,
        textures: &mut TextureCache,
    ) -> Result<(String, Material), ImportError> {
        let has_map = |role| self.maps.iter().any(|map| map.role == role);
        let metallic_map = has_map(TextureRole::Metallic);
        let pbr = self.roughness.is_some()
            || self.metallic.is_some()
            || self.sheen.is_some()
            || metallic_map
            || has_map(TextureRole::Roughness);
        let mut material = Material {
            name: Some(self.name.clone()),
            legacy: Some(self.legacy),
            emissive: self.legacy.emissive,
            ior: self.legacy.optical_density,
            sheen: self.sheen.map(|value| SheenFactors {
                color: [value; 3],
                ..Default::default()
            }),
            shading_model: ShadingModel::LegacyPhong,
            ..Material::default()
        };
        if let Some(model) = self.illum {
            material
                .metadata
                .insert("obj:illum".to_owned(), MetadataValue::Int(model));
        }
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
            let source = Statement {
                origin,
                line: map.line,
            };
            if let Some(texture) = read_texture(&map, source, ctx, scene, textures)? {
                let mut binding = map.binding(texture);
                if pbr && binding.role == TextureRole::Diffuse {
                    binding.role = TextureRole::BaseColor;
                }
                blend |= map.role == TextureRole::Opacity;
                material.bindings.push(binding);
            }
        }
        if blend {
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
        }
        Ok((self.name, material))
    }
}

fn map_role(keyword: &str) -> Option<TextureRole> {
    Some(match keyword {
        "map_Ka" => TextureRole::Ambient,
        "map_Kd" => TextureRole::Diffuse,
        "map_Ks" => TextureRole::Specular,
        "map_Ke" => TextureRole::Emissive,
        "map_d" => TextureRole::Opacity,
        "map_bump" | "map_Bump" | "bump" => TextureRole::Height,
        "norm" | "map_Kn" => TextureRole::Normal,
        "map_Ns" => TextureRole::Shininess,
        "map_Pr" => TextureRole::Roughness,
        "map_Pm" => TextureRole::Metallic,
        "disp" => TextureRole::Displacement,
        _ => return None,
    })
}

struct Map {
    path: String,
    line: usize,
    role: TextureRole,
    transform: TextureTransform,
    clamp: bool,
    strength: f32,
    channel: Option<TextureChannel>,
}

impl Map {
    fn parse(
        role: TextureRole,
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
                _ => {
                    source.issue(
                        ctx,
                        "obj.mtl_unsupported_texture_option",
                        format!("unsupported MTL texture option {option:?}"),
                    )?;
                    if !after.is_empty() && !argument.starts_with('-') && !argument.starts_with('"')
                    {
                        value = after;
                    }
                }
            }
        }
        let path = if let Some(quoted) = value.strip_prefix('"') {
            quoted
                .strip_suffix('"')
                .filter(|path| !path.contains('"'))
                .unwrap_or_default()
        } else if word(value).0.parse::<f32>().is_ok() {
            return source.bad_map(ctx, "unexpected numeric MTL texture operand");
        } else {
            value
        };
        if path.is_empty() {
            return source.bad_map(ctx, "missing MTL texture path");
        }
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
        Ok(Some(Self {
            path: path.to_owned(),
            line: source.line,
            role,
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

    fn binding(&self, texture: TextureId) -> TextureBinding {
        let (color_interpretation, swizzle) = match self.role {
            TextureRole::BaseColor | TextureRole::Diffuse => (
                ColorInterpretation::SrgbColor,
                self.channel.map_or(Swizzle::RGBA, |channel| {
                    Swizzle::Four([channel, channel, channel, TextureChannel::Alpha])
                }),
            ),
            TextureRole::Ambient | TextureRole::Specular | TextureRole::Emissive => (
                ColorInterpretation::SrgbColor,
                self.channel
                    .map_or(Swizzle::RGB, |channel| Swizzle::Three([channel; 3])),
            ),
            TextureRole::Normal => (ColorInterpretation::Data, Swizzle::RGB),
            _ => (
                ColorInterpretation::Data,
                Swizzle::One([self.channel.unwrap_or(TextureChannel::Red)]),
            ),
        };
        TextureBinding {
            texture,
            role: self.role,
            blend_op: Default::default(),
            transform: self.transform,
            uv_set: 0,
            swizzle,
            color_interpretation,
            strength: self.strength,
        }
    }
}

fn read_texture(
    map: &Map,
    source: Statement<'_>,
    ctx: &mut ImportContext<'_>,
    scene: &mut Scene,
    textures: &mut TextureCache,
) -> Result<Option<TextureId>, ImportError> {
    let read = ctx.read_relative(source.origin, &map.path);
    ctx.check_cancelled()?;
    let (path, bytes) = match read {
        Ok((path, bytes)) => {
            ctx.limits().check_image_bytes(bytes.len() as u64)?;
            if bytes.is_empty() {
                source.issue(
                    ctx,
                    "obj.mtl_empty_image",
                    format!("empty MTL texture image {path}"),
                )?;
                return Ok(None);
            }
            (path, Some(bytes))
        }
        Err(error) => match error.kind() {
            ImportErrorKind::Asset {
                path,
                source: IoError::Io(io),
            } if ctx.mode() == ImportMode::Lenient && io.kind() == ErrorKind::NotFound => {
                let path = if path == source.origin {
                    source.origin.resolve_from_file(&map.path)?
                } else {
                    path.clone()
                };
                (path, None)
            }
            _ => return Err(error),
        },
    };
    let key = (path, map.clamp);
    if let Some(&texture) = textures.get(&key) {
        return Ok(Some(texture));
    }
    reserve_map(textures, "MTL texture handles")?;
    let resolved = key.0.as_str();
    // The image name is the resolved identity. Encoded data keeps the authored URI.
    let image_index = scene
        .images
        .iter()
        .position(|image| image.name.as_deref() == Some(resolved));
    let image = ImageId(arena_index(
        image_index.unwrap_or(scene.images.len()),
        "MTL images",
    )?);
    if image_index.is_none() {
        try_reserve(&mut scene.images, 1, "MTL images")?;
        let media_type = image_media_type(&key.0);
        let data = if let Some(bytes) = bytes {
            ImageData::Encoded {
                bytes,
                media_type,
                uri: Some(map.path.clone()),
            }
        } else {
            source.issue(
                ctx,
                "obj.mtl_missing_image",
                format!("MTL texture image {resolved} is missing"),
            )?;
            ImageData::External {
                uri: resolved.to_owned(),
                media_type,
            }
        };
        scene.images.push(Image {
            name: Some(resolved.to_owned()),
            data,
            metadata: Default::default(),
        });
    }
    let address = if map.clamp {
        TextureAddressMode::Decal
    } else {
        TextureAddressMode::Repeat
    };
    let sampler = Sampler {
        address_u: address,
        address_v: address,
        ..Sampler::default()
    };
    let sampler = SamplerId(intern(&mut scene.samplers, sampler, "MTL samplers")?);
    let texture = Texture {
        image,
        sampler: Some(sampler),
        name: None,
        metadata: Default::default(),
    };
    let texture = TextureId(intern(&mut scene.textures, texture, "MTL textures")?);
    textures.insert(key, texture);
    Ok(Some(texture))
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

fn uncomment<'a>(text: &'a str, quoted: &mut bool) -> &'a str {
    for (index, token) in text.match_indices(['"', '#']) {
        if token == "\"" {
            *quoted = !*quoted;
        } else if !*quoted {
            return text[..index].trim_ascii();
        }
    }
    text.trim_ascii()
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

fn intern<T: PartialEq>(
    arena: &mut Vec<T>,
    value: T,
    resource: &'static str,
) -> Result<u32, ImportError> {
    if let Some(index) = arena.iter().position(|existing| *existing == value) {
        return arena_index(index, resource);
    }
    let index = arena_index(arena.len(), resource)?;
    try_reserve(arena, 1, resource)?;
    arena.push(value);
    Ok(index)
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
