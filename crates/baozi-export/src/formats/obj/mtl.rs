use std::{
    collections::{BTreeMap, HashSet},
    io::{self, Write},
};

use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Image, ImageData, ImageId, Material, MetadataValue,
    Scene, ShadingModel, TextureAddressMode, TextureBinding, TextureBlendOp, TextureChannel,
    TextureChannelSwizzle, TextureRole, Vec2,
};

use crate::{ExportContext, ExportError};

use super::statement_name;

pub(super) struct Library<'a> {
    pub(super) filename: String,
    pub(super) names: Vec<String>,
    bytes: Vec<u8>,
    images: BTreeMap<ImageId, (String, &'a [u8])>,
}

impl Library<'_> {
    pub(super) fn write_sidecars(&self, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
        for (name, bytes) in self.images.values() {
            ctx.write_sidecar(name, bytes)?;
        }
        ctx.write_sidecar(&self.filename, &self.bytes)
    }
}

pub(super) fn prepare<'a>(
    scene: &'a Scene,
    flip_v: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<Library<'a>>, ExportError> {
    if !ctx.supports_sidecars() {
        if !scene.materials.is_empty()
            || !scene.textures.is_empty()
            || !scene.images.is_empty()
            || !scene.samplers.is_empty()
        {
            ctx.warn_loss(
                "obj.material_sidecars",
                "OBJ materials and textures need a companion MTL library",
            )?;
        }
        return Ok(None);
    }
    check_unbound_resources(scene, ctx)?;
    if scene.materials.is_empty() {
        return Ok(None);
    }

    let stem = ctx.sidecar_stem().to_owned();
    let names = material_names(&scene.materials, ctx)?;
    let mut library = Library {
        filename: format!("{stem}.mtl"),
        names,
        bytes: Vec::new(),
        images: BTreeMap::new(),
    };
    for (index, material) in scene.materials.iter().enumerate() {
        let name = &library.names[index];
        let mut maps = Vec::new();
        for binding in &material.bindings {
            prepare_maps(scene, material, binding, flip_v, &mut maps, ctx)?;
        }
        if index != 0 {
            writeln!(library.bytes)?;
        }
        writeln!(library.bytes, "newmtl {name}")?;
        write_material(&mut library.bytes, material, &mut maps, flip_v, ctx)?;
        for map in maps {
            let (filename, _) = library.images.entry(map.image).or_insert_with(|| {
                (
                    format!("{stem}_image_{}.{}", map.image.index(), map.extension),
                    map.bytes,
                )
            });
            map.write(&mut library.bytes, filename)?;
        }
    }
    Ok(Some(library))
}

fn check_unbound_resources(scene: &Scene, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
    let mut textures = vec![false; scene.textures.len()];
    let mut images = vec![false; scene.images.len()];
    let mut samplers = vec![false; scene.samplers.len()];
    for binding in scene
        .materials
        .iter()
        .flat_map(|material| &material.bindings)
    {
        let texture = &scene[binding.texture];
        textures[binding.texture.index()] = true;
        images[texture.image.index()] = true;
        if let Some(sampler) = texture.sampler {
            samplers[sampler.index()] = true;
        }
    }
    if textures
        .into_iter()
        .chain(images)
        .chain(samplers)
        .any(|used| !used)
    {
        ctx.warn_loss(
            "obj.texture_resources",
            "MTL omits images, textures, and samplers without a material binding",
        )?;
    }
    Ok(())
}

fn material_names(
    materials: &[Material],
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<String>, ExportError> {
    let mut used = HashSet::new();
    let mut names = Vec::with_capacity(materials.len());
    for material in materials {
        let name = material
            .name
            .as_deref()
            .map(|name| statement_name(name, "material", ctx))
            .transpose()?;
        let name = match name {
            Some(name) if !name.is_empty() && used.insert(name.clone()) => Some(name),
            Some(name) => {
                ctx.warn_loss(
                    "obj.material_name",
                    format!("MTL needs a unique, nonempty name for material {name:?}"),
                )?;
                None
            }
            None => None,
        };
        names.push(name);
    }
    Ok(names
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            name.map_or_else(
                || {
                    let mut candidate = format!("material_{index}");
                    while !used.insert(candidate.clone().into()) {
                        candidate.push('_');
                    }
                    candidate
                },
                |name| name.into_owned(),
            )
        })
        .collect())
}

fn write_material(
    writer: &mut impl Write,
    material: &Material,
    maps: &mut Vec<Map<'_>>,
    flip_v: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut legacy = material.legacy.unwrap_or_default();
    let legacy_active = material.shading_model == ShadingModel::LegacyPhong;
    let pbr_active = material.shading_model == ShadingModel::PbrMetallicRoughness;
    let mut pbr = material.pbr_metallic_roughness;
    if legacy_active {
        if pbr.is_some()
            || material.clearcoat.is_some()
            || material.sheen.is_some()
            || material.anisotropy.is_some()
            || maps.iter().any(Map::implies_pbr)
        {
            ctx.warn_loss(
                "obj.material_shading",
                "MTL PBR extensions would override the Legacy shading model",
            )?;
            pbr = None;
            maps.retain(|map| !map.implies_pbr());
        }
    } else if pbr_active {
        pbr = Some(pbr.unwrap_or_default());
    } else {
        ctx.warn_loss(
            "obj.material_shading",
            format!("MTL cannot retain {:?} shading", material.shading_model),
        )?;
    }
    if material.pbr_specular_glossiness.is_some()
        || material.specular.is_some()
        || material.transmission.is_some()
        || material.volume.is_some()
        || material.iridescence.is_some()
        || material.toon.is_some()
    {
        ctx.warn_loss("obj.material_extensions", "MTL cannot store specular-glossiness, dielectric specular, transmission, volume, iridescence, or toon factors")?;
    }
    if material.double_sided {
        ctx.warn_loss(
            "obj.material_sidedness",
            "MTL cannot declare a double-sided material",
        )?;
    }

    if let Some(pbr) = pbr {
        let [r, g, b, a] = pbr.base_color;
        let same_color = legacy.diffuse.map(|value| value.min(1.0)) == [r, g, b];
        let same_opacity = legacy.opacity == a;
        if material.legacy.is_some() && (!same_color || !same_opacity) {
            ctx.warn_loss(
                "obj.material_base_color",
                "MTL shares one diffuse color and opacity across Legacy and PBR shading",
            )?;
        }
        if material.legacy.is_none() || !same_color {
            legacy.diffuse = [r, g, b];
        }
        if material.legacy.is_none() || !same_opacity {
            legacy.opacity = a;
        }
    } else if material.legacy.is_none()
        && let Some(factors) = material.pbr_specular_glossiness
    {
        let [r, g, b, a] = factors.diffuse;
        legacy.diffuse = [r, g, b];
        legacy.specular = factors.specular;
        legacy.opacity = a;
    }

    let fallback_emissive = legacy_active && material.emissive == [0.0; 3];
    let independent_emissive = material.legacy.is_some_and(|legacy| {
        legacy.emissive != material.emissive && (!legacy_active || legacy.emissive != [0.0; 3])
    });
    if independent_emissive && !fallback_emissive {
        ctx.warn_loss(
            "obj.material_emissive",
            "MTL shares one emissive color across Legacy and PBR shading",
        )?;
    }
    let emissive = if fallback_emissive {
        legacy.emissive
    } else {
        material.emissive
    };
    let emissive = if material.emissive_strength == 1.0 {
        emissive
    } else {
        ctx.warn_loss(
            "obj.material_emissive",
            "MTL folds the emissive strength into the emissive color",
        )?;
        emissive.map(|component| (component * material.emissive_strength).min(f32::MAX))
    };

    if material.ior == Some(0.0)
        || material
            .ior
            .zip(legacy.optical_density)
            .is_some_and(|(ior, optical)| ior != optical)
    {
        ctx.warn_loss(
            "obj.material_ior",
            "MTL stores one positive optical density per material",
        )?;
    }
    let ior = material.ior.filter(|&ior| ior > 0.0);
    let ior = if legacy_active {
        legacy.optical_density.or(ior)
    } else {
        ior.or(legacy.optical_density)
    };

    let opacity_map = maps.iter().any(|map| map.keyword == "map_d");
    match material.alpha_mode {
        AlphaMode::Opaque if legacy.opacity != 1.0 || opacity_map => {
            ctx.warn_loss(
                "obj.material_alpha",
                "MTL cannot store opacity factors or maps that an opaque material ignores",
            )?;
            legacy.opacity = 1.0;
            maps.retain(|map| map.keyword != "map_d");
        }
        AlphaMode::Blend(BlendMode::Alpha) if legacy.opacity == 1.0 && !opacity_map => {
            ctx.warn_loss(
                "obj.material_alpha",
                "MTL cannot declare blending without non-opaque dissolve or an opacity map",
            )?;
        }
        AlphaMode::Opaque | AlphaMode::Blend(BlendMode::Alpha) => {}
        _ => ctx.warn_loss(
            "obj.material_alpha",
            "MTL only supports straight alpha blending through dissolve and opacity maps",
        )?,
    }
    write_rgb(writer, "Ka", legacy.ambient)?;
    write_rgb(writer, "Kd", legacy.diffuse)?;
    write_rgb(writer, "Ks", legacy.specular)?;
    write_rgb(writer, "Ke", emissive)?;
    writeln!(writer, "Ns {}", legacy.shininess)?;
    if let Some(ior) = ior {
        writeln!(writer, "Ni {ior}")?;
    }
    let halo = material.metadata.get("obj:dissolve_halo") == Some(&MetadataValue::Bool(true));
    let dissolve = if halo { "d -halo" } else { "d" };
    writeln!(writer, "{dissolve} {}", legacy.opacity)?;
    if let Some(pbr) = pbr {
        writeln!(writer, "Pr {}\nPm {}", pbr.roughness, pbr.metallic)?;
    }
    if let Some(coat) = material.clearcoat.filter(|_| !legacy_active) {
        writeln!(writer, "Pc {}\nPcr {}", coat.factor, coat.roughness)?;
    }
    if let Some(sheen) = material.sheen.filter(|_| !legacy_active) {
        if sheen.roughness != 0.0 {
            ctx.warn_loss(
                "obj.material_sheen",
                "MTL stores sheen color without its roughness factor",
            )?;
        }
        write_rgb(writer, "Ps", sheen.color)?;
    }
    if let Some(anisotropy) = material.anisotropy.filter(|_| !legacy_active) {
        let tau = std::f32::consts::TAU;
        let mut turns = anisotropy.rotation / tau;
        if !(turns * tau).is_finite() || (turns == 0.0 && anisotropy.rotation != 0.0) {
            ctx.warn_loss(
                "obj.material_anisotropy",
                "MTL rotation in turns cannot represent this anisotropy angle",
            )?;
            if turns > 0.0 {
                turns = turns.next_down();
            } else if turns < 0.0 {
                turns = turns.next_up();
            }
        }
        if flip_v {
            turns = -turns;
        }
        writeln!(writer, "aniso {}\nanisor {turns}", anisotropy.strength)?;
    }
    write_mtl_metadata(writer, material, halo, ctx)
}

fn write_rgb(writer: &mut impl Write, keyword: &str, [r, g, b]: [f32; 3]) -> io::Result<()> {
    writeln!(writer, "{keyword} {r} {g} {b}")
}

fn write_mtl_metadata(
    writer: &mut impl Write,
    material: &Material,
    halo: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut has_illum = false;
    for (key, value) in &material.metadata {
        match (key.as_str(), value) {
            ("obj:illum", MetadataValue::Int(model @ 0..=10)) => {
                writeln!(writer, "illum {model}")?;
                has_illum = true;
            }
            ("obj:transmission_filter", MetadataValue::Vec3(color))
                if color.iter().all(|value| value.is_finite() && *value >= 0.0) =>
            {
                write_rgb(writer, "Tf", *color)?;
            }
            ("obj:dissolve_halo", _) if halo => {}
            _ => ctx.warn_loss(
                "obj.material_metadata",
                format!("MTL cannot retain material metadata {key:?}"),
            )?,
        }
    }
    if !has_illum && material.shading_model == ShadingModel::Unlit {
        writeln!(writer, "illum 0")?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct MapOptions {
    offset: Vec2,
    scale: Vec2,
    clamp: bool,
    strength: f32,
}

struct Map<'a> {
    keyword: &'static str,
    channel: Option<char>,
    options: MapOptions,
    image: ImageId,
    extension: &'static str,
    bytes: &'a [u8],
}

impl Map<'_> {
    fn implies_pbr(&self) -> bool {
        matches!(
            self.keyword,
            "map_Pm" | "map_Pr" | "map_Ps" | "map_Pc" | "map_Pcr"
        )
    }

    fn write(self, writer: &mut impl Write, filename: &str) -> io::Result<()> {
        write!(writer, "{}", self.keyword)?;
        let MapOptions {
            offset,
            scale,
            clamp,
            strength,
        } = self.options;
        if offset != Vec2::ZERO {
            write!(writer, " -o {} {}", offset.x, offset.y)?;
        }
        if scale != Vec2::ONE {
            write!(writer, " -s {} {}", scale.x, scale.y)?;
        }
        if clamp {
            writer.write_all(b" -clamp on")?;
        }
        if strength != 1.0 {
            write!(writer, " -bm {strength}")?;
        }
        if let Some(channel) = self.channel {
            write!(writer, " -imfchan {channel}")?;
        }
        if filename.starts_with('-') {
            writeln!(writer, " \"{filename}\"")
        } else {
            writeln!(writer, " {filename}")
        }
    }
}

fn prepare_maps<'a>(
    scene: &'a Scene,
    material: &Material,
    binding: &TextureBinding,
    flip_v: bool,
    maps: &mut Vec<Map<'a>>,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let Some(routes) = map_routes(binding) else {
        return ctx.warn_loss(
            "obj.texture_role",
            format!("MTL cannot represent a {:?} texture", binding.role),
        );
    };
    if binding.uv_set != 0 {
        return ctx.warn_loss(
            "obj.texture_uv_set",
            "MTL maps can only use texture coordinate channel zero",
        );
    }
    match binding.color_interpretation {
        ColorInterpretation::SrgbColor | ColorInterpretation::Data => {}
        ColorInterpretation::LinearColor => {
            ctx.warn_loss(
                "obj.texture_color_space",
                "MTL color maps use the sRGB transfer function",
            )?;
        }
        _ => {
            return ctx.warn_loss(
                "obj.texture_color_space",
                "MTL omits maps with unsupported color interpretations",
            );
        }
    }
    if binding.blend_op != TextureBlendOp::Replace {
        ctx.warn_loss(
            "obj.texture_blend",
            "MTL cannot declare texture blend operations",
        )?;
    }

    let texture = &scene[binding.texture];
    let image = &scene[texture.image];
    let sampler = texture.sampler.map(|id| &scene[id]);
    if texture.name.is_some()
        || !texture.metadata.is_empty()
        || !image.metadata.is_empty()
        || sampler.is_some_and(|sampler| sampler.name.is_some() || !sampler.metadata.is_empty())
    {
        ctx.warn_loss(
            "obj.texture_metadata",
            "MTL omits texture and sampler names and texture resource metadata",
        )?;
    }
    let ImageData::Encoded { bytes, .. } = &image.data else {
        return ctx.warn_loss(
            "obj.texture_image",
            "MTL texture sidecars require encoded image bytes",
        );
    };
    let Some(extension) = encoded_extension(image) else {
        return ctx.warn_loss(
            "obj.texture_image",
            "MTL texture sidecars need a recognized image format",
        );
    };

    let mut clamp = false;
    if let Some(sampler) = sampler {
        use TextureAddressMode::{ClampToBorder, ClampToEdge, Decal, Repeat};

        let axes = (sampler.address_u, sampler.address_v);
        if !matches!(axes, (Repeat, Repeat) | (Decal, Decal))
            || sampler.address_w != Repeat
            || (sampler.minification, sampler.magnification, sampler.mipmap) != Default::default()
        {
            ctx.warn_loss(
                "obj.texture_sampler",
                "MTL only stores a shared repeat or clamp setting for U and V",
            )?;
        }
        let clamps = |mode| matches!(mode, Decal | ClampToEdge | ClampToBorder);
        clamp = clamps(axes.0) && clamps(axes.1);
    }
    let mut transform = binding.transform;
    if transform.rotation != 0.0 {
        ctx.warn_loss(
            "obj.texture_transform",
            "MTL texture transforms omit rotation",
        )?;
    }
    transform.rotation = 0.0;
    let (_, mut offset) = transform.to_affine2d();
    if flip_v {
        // Fold the flipped pivot directly to keep small offsets through cancellation.
        let pivot_v = 1.0 - f64::from(transform.pivot.y);
        offset[1] = (1.0 - f64::from(transform.scale.y)) * pivot_v - f64::from(transform.offset.y);
    }
    let offset = Vec2::from(offset.map(|value| value as f32));
    if !offset.is_finite() {
        return ctx.warn_loss(
            "obj.texture_transform",
            "MTL cannot express the resulting texture offset",
        );
    }
    let strength = if matches!(binding.role, TextureRole::Height | TextureRole::Normal) {
        binding.strength
    } else {
        if binding.strength != 1.0 {
            ctx.warn_loss(
                "obj.texture_strength",
                "MTL only stores texture strength for bump and normal maps",
            )?;
        }
        1.0
    };
    let options = MapOptions {
        offset,
        scale: transform.scale,
        clamp,
        strength,
    };

    for (keyword, swizzle) in routes.into_iter().flatten() {
        let ignore_alpha = material.alpha_mode == AlphaMode::Opaque || extension == "jpg";
        let channel = match map_channel(keyword, swizzle, ignore_alpha) {
            Some(channel) => channel,
            None => {
                ctx.warn_loss(
                    "obj.texture_channels",
                    format!("MTL {keyword} cannot represent the texture channel mapping"),
                )?;
                let Some(channel) = map_channel(keyword, swizzle, true) else {
                    continue;
                };
                channel
            }
        };
        if let Some(index) = maps.iter().position(|map| map.keyword == keyword) {
            ctx.warn_loss(
                "obj.texture_layers",
                format!("MTL can store only one {keyword} texture per material"),
            )?;
            maps.remove(index);
        }
        maps.push(Map {
            keyword,
            channel,
            options,
            image: texture.image,
            extension,
            bytes,
        });
    }
    Ok(())
}

fn map_routes(
    binding: &TextureBinding,
) -> Option<[Option<(&'static str, TextureChannelSwizzle)>; 2]> {
    use TextureRole::*;

    let keyword = match binding.role {
        Ambient => "map_Ka",
        BaseColor | Diffuse => "map_Kd",
        Specular => "map_Ks",
        Emissive => "map_Ke",
        Opacity => "map_d",
        Height => "bump",
        Normal => "norm",
        Shininess => "map_Ns",
        Metallic => "map_Pm",
        Roughness => "map_Pr",
        SheenColor => "map_Ps",
        Clearcoat => "map_Pc",
        ClearcoatRoughness => "map_Pcr",
        Displacement => "disp",
        MetallicRoughness => {
            let TextureChannelSwizzle::Two([metallic, roughness]) = binding.swizzle else {
                return None;
            };
            return Some([
                Some(("map_Pm", TextureChannelSwizzle::One([metallic]))),
                Some(("map_Pr", TextureChannelSwizzle::One([roughness]))),
            ]);
        }
        _ => return None,
    };
    Some([Some((keyword, binding.swizzle)), None])
}

fn map_channel(
    keyword: &str,
    swizzle: TextureChannelSwizzle,
    ignore_alpha: bool,
) -> Option<Option<char>> {
    use TextureChannel::*;

    let lane = |channel| match channel {
        Red => Some('r'),
        Green => Some('g'),
        Blue => Some('b'),
        Alpha => Some('m'),
        Zero | One => None,
    };
    let channels = swizzle.as_slice();
    match (keyword, channels) {
        ("map_Kd", [Red, Green, Blue, Alpha]) => Some(None),
        ("map_Kd", [Red, Green, Blue]) if ignore_alpha => Some(None),
        ("map_Kd", [Red, Green, Blue, _]) if ignore_alpha => Some(None),
        ("map_Kd", [r, g, b, a]) if r == g && r == b && (*a == Alpha || ignore_alpha) => {
            lane(*r).map(Some)
        }
        ("map_Kd", [r, g, b]) if r == g && r == b && ignore_alpha => lane(*r).map(Some),
        ("map_Ka" | "map_Ks" | "map_Ke" | "map_Ps" | "norm", [Red, Green, Blue]) => Some(None),
        ("map_Ka" | "map_Ks" | "map_Ke" | "map_Ps", [r, g, b]) if r == g && r == b => {
            lane(*r).map(Some)
        }
        (_, [channel]) => lane(*channel).map(Some),
        _ => None,
    }
}

const IMAGE_FORMATS: &[(&str, &[&str], &[&str])] = &[
    ("png", &["png"], &["image/png"]),
    ("jpg", &["jpg", "jpeg"], &["image/jpeg", "image/jpg"]),
    ("webp", &["webp"], &["image/webp"]),
    ("gif", &["gif"], &["image/gif"]),
    ("bmp", &["bmp"], &["image/bmp"]),
    ("tiff", &["tif", "tiff"], &["image/tiff"]),
    ("tga", &["tga"], &["image/x-tga", "image/x-targa"]),
    ("dds", &["dds"], &["image/vnd-ms.dds", "image/x-dds"]),
    ("ktx", &["ktx"], &["image/ktx"]),
    ("ktx2", &["ktx2"], &["image/ktx2"]),
];

fn encoded_extension(image: &Image) -> Option<&'static str> {
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = &image.data
    else {
        return None;
    };
    if let Some(media_type) = media_type
        .as_deref()
        .filter(|mime| !mime.eq_ignore_ascii_case("application/octet-stream"))
    {
        return IMAGE_FORMATS
            .iter()
            .find_map(|&(extension, _, media_types)| {
                media_types
                    .iter()
                    .any(|mime| mime.eq_ignore_ascii_case(media_type))
                    .then_some(extension)
            });
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("jpg");
    }
    if matches!(
        bytes.as_ref(),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..
        ]
    ) {
        return Some("webp");
    }
    [uri.as_deref(), image.name.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|name| {
            let (_, extension) = name.split(['?', '#']).next()?.rsplit_once('.')?;
            IMAGE_FORMATS
                .iter()
                .find_map(|&(canonical, extensions, _)| {
                    extensions
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
                        .then_some(canonical)
                })
        })
}
