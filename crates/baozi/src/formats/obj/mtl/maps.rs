use std::collections::{HashMap, HashSet};

use baozi_core::{
    ColorInterpretation, Image, ImageData, ImageId, Sampler, SamplerId, Scene, Texture,
    TextureAddressMode, TextureBinding, TextureChannel, TextureChannelSwizzle as Swizzle,
    TextureId, TextureRole, TextureTransform, Vec2,
};
use baozi_import::util::alloc::{try_reserve, try_reserve_set};
use baozi_import::util::number::parse_f32;
use baozi_import::{
    AssetHandle, AssetPath, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError,
    ImportErrorKind, ImportLimits,
};

use super::super::{ObjMaterialOptions, path_operand};
use super::{Statement, accepts_missing, finite, reserve_map, word};

const SPHERE_REFLECTION: &str = "obj:reflection_sphere";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MapTarget {
    Uv(TextureRole),
    Reflection(&'static str),
}

pub(super) fn map_target(keyword: &str) -> Option<MapTarget> {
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

pub(super) struct Map {
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) target: MapTarget,
    transform: TextureTransform,
    clamp: bool,
    strength: f32,
    channel: Option<TextureChannel>,
}

impl Map {
    pub(super) fn parse(
        mut target: MapTarget,
        mut value: &str,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        if target != MapTarget::Uv(TextureRole::Diffuse)
            && ObjMaterialOptions::get(ctx).diffuse_only_textures
        {
            return Ok(None);
        }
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
                        "-t" if uv_tuple(&mut value, 0.).is_none() => {
                            return source.bad_map(ctx, "invalid MTL texture option tuple");
                        }
                        "-t" => {}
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

    pub(super) fn binding(&self, role: TextureRole, texture: TextureId) -> TextureBinding {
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

    pub(super) fn read(
        &mut self,
        map: &Map,
        source: Statement<'_>,
        ctx: &mut ImportContext<'_>,
        scene: &mut Scene,
    ) -> Result<Option<TextureId>, ImportError> {
        if ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok(None);
        }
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
        let reference_only = ctx.image_load_policy() == ImageLoadPolicy::ExternalRefOnly;
        let (path, bytes) = if reference_only {
            (ctx.resolve_reference(source.origin, &map.path)?, None)
        } else {
            let read = ctx.read_relative_checked(source.origin, &map.path, |handle, size| {
                if !matches!(handle, AssetHandle::Bytes(bytes) if self.payloads.contains(&identity(bytes))) {
                    self.budget.check_image_bytes(size)?;
                }
                Ok(())
            });
            ctx.check_cancelled()?;
            match read {
                Ok((path, bytes)) if bytes.is_empty() => {
                    ctx.mark_asset_failed(&path);
                    source
                        .issue(
                            ctx,
                            "obj.mtl_empty_image",
                            format!("empty MTL texture image {}", map.path),
                        )
                        .map_err(|error| error.with_asset_path(path))?;
                    return Ok(None);
                }
                Ok((path, bytes)) => (path, Some(bytes)),
                Err(error) if accepts_missing(ctx, &error) => {
                    let path = match error.kind() {
                        ImportErrorKind::Asset { path, .. } => path.clone(),
                        _ => source.origin.resolve_from_file(&map.path)?,
                    };
                    (path, None)
                }
                Err(error) => return Err(error),
            }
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
            if !reference_only {
                source.warn(
                    ctx,
                    "obj.mtl_missing_image",
                    format!("MTL texture image {path} is missing"),
                );
            }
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

fn uv_tuple(value: &mut &str, default: f32) -> Option<[f32; 3]> {
    let (first, rest) = word(value);
    let mut components = [finite(first)?, default, default];
    *value = rest;
    for component in &mut components[1..] {
        let (token, rest) = word(value);
        let Ok(number) = parse_f32(token) else {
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
