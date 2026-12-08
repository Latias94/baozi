use std::{borrow::Cow, cmp::Reverse, collections::HashMap};

use baozi_core::{
    AlphaMode, BlendMode, GeometryRoleFlags, Image, ImageData, ImageId, Material, MaterialId,
    MetadataValue, MipmapFilter, PixelFormat, Sampler, SamplerId, Scene, TexcoordValues, Texture,
    TextureAddressMode, TextureId, TextureRole, TextureTransform, UvOrigin,
};

use crate::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};

use super::{
    redundant_materials::{AppearanceEdits, MaterialKey, appearance_id, protected_materials},
    scene_references::{has_blocking_geometry_pointer, is_pinned},
    topology::checkpoint,
    vertex_map::{filled, reserved},
};

mod card;
mod png;

const MAX_SIDE: usize = 2048;
const EXTRUSION: usize = 2;
const PADDING: usize = EXTRUSION + 2;
const PACKED_ATLAS: &str = "baozi:decal_atlas";

/// Packs compatible decal images into one power-of-two atlas.
///
/// Supports RGBA8 pixels and the model compiler's RGBA8 PNG subset. Masked draws require
/// visual-only placements. Alpha-blended draws on visual-only or default-role placements
/// require a decal name, a `baozi:decal` marker, or a two-triangle quad with rectangular UVs.
/// All draws require unit-range UV0, unskinned placements without instance transforms, and
/// one base-color binding.
/// The first compatible group that fits and decodes shares one new material. Encoded inputs
/// yield a PNG atlas. Pixel-only inputs yield RGBA8 pixels. Mipmaps are disabled to keep
/// tiles isolated at all scales, and padded edge texels preserve base-level addressing.
/// Shared source resources survive packing, and unused replaced resources are compacted.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PackDecalAtlas;

impl PostProcessPass for PackDecalAtlas {
    fn name(&self) -> &'static str {
        "pack_decal_atlas"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        if scene.images.len() < 2
            || scene.mesh_instances.is_empty()
            || !has_candidate_materials(scene, context)?
        {
            return Ok(());
        }
        if let Some(token) = context.cancellation() {
            scene.validate_with_cancellation(token)?;
        } else {
            scene.validate()?;
        }
        if has_blocking_geometry_pointer(scene, context)? {
            return Ok(());
        }
        if let Some(packed) = prepare(scene, context)? {
            packed.apply(scene, context)?;
        }
        Ok(())
    }
}

fn has_candidate_materials(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(Some(context), index)?;
        if material.bindings.len() == 1 && atlas_alpha_mode(material.alpha_mode) {
            return Ok(true);
        }
    }
    context.check_cancelled()?;
    Ok(false)
}

fn atlas_alpha_mode(mode: AlphaMode) -> bool {
    matches!(
        mode,
        AlphaMode::Mask { .. } | AlphaMode::Blend(BlendMode::Alpha)
    )
}

pub(super) fn supports_decal_role(role: GeometryRoleFlags) -> bool {
    role == GeometryRoleFlags::DECAL_OVERLAY || role.is_default()
}

pub(super) fn is_packed_blend(material: &Material) -> bool {
    material.alpha_mode == AlphaMode::Blend(BlendMode::Alpha)
        && material.metadata.get(PACKED_ATLAS) == Some(&MetadataValue::Bool(true))
}

struct Appearance<'a> {
    material: Material,
    image: ImageId,
    pixels: Pixels<'a>,
    sampler: Option<SamplerId>,
}

impl<'a> Appearance<'a> {
    fn new(scene: &'a Scene, material: &Material) -> Option<Self> {
        if material.metadata.contains_key(PACKED_ATLAS)
            || material
                .transmission
                .is_some_and(|factors| factors.factor > 0.0)
            || material
                .diffuse_transmission
                .is_some_and(|factors| factors.factor > 0.0)
        {
            return None;
        }
        let [binding] = material.bindings.as_slice() else {
            return None;
        };
        if binding.role != TextureRole::BaseColor
            || binding.uv_set != 0
            || binding.transform != TextureTransform::IDENTITY
        {
            return None;
        }
        let texture = &scene[binding.texture];
        let sampler = texture.sampler;
        let supported_address = |mode| {
            matches!(
                mode,
                TextureAddressMode::ClampToEdge
                    | TextureAddressMode::Repeat
                    | TextureAddressMode::MirroredRepeat
            )
        };
        if !texture.metadata.is_empty()
            || sampler.is_some_and(|id| {
                let sampling = &scene[id];
                !sampling.metadata.is_empty()
                    || !supported_address(sampling.address_u)
                    || !supported_address(sampling.address_v)
            })
        {
            return None;
        }
        let image = &scene[texture.image];
        if !image.metadata.is_empty() && !is_pinned(&image.metadata) {
            return None;
        }
        let pixels = Pixels::new(&image.data)?;
        let mut material = material.clone();
        material.name = None;
        material.source_index = None;
        material.bindings[0].texture = TextureId(0);
        Some(Self {
            material,
            image: texture.image,
            pixels,
            sampler,
        })
    }
}

#[derive(Clone, Copy)]
struct Pixels<'a> {
    size: [usize; 2],
    bytes: &'a [u8],
    encoded: bool,
}

impl<'a> Pixels<'a> {
    fn new(image: &'a ImageData) -> Option<Self> {
        let (size, bytes, encoded) = match image {
            ImageData::Pixels {
                width,
                height,
                format: PixelFormat::Rgba8,
                bytes,
            } => ([*width, *height], bytes, false),
            ImageData::Encoded {
                bytes, media_type, ..
            } if media_type
                .as_deref()
                .is_none_or(|mime| mime.eq_ignore_ascii_case("image/png")) =>
            {
                // Preserve PNG rendering semantics by accepting the model's bare RGBA8 layout.
                // The shared reader handles checksums, filters and the compressed stream.
                if bytes.get(24..29) != Some(&[8, 6, 0, 0, 0]) || bytes.get(37..41) != Some(b"IDAT")
                {
                    return None;
                }
                let idat_len = u32::from_be_bytes(bytes[33..37].try_into().ok()?) as usize;
                let end = 45usize.checked_add(idat_len)?;
                if bytes.get(end..)? != b"\0\0\0\0IEND\xae\x42\x60\x82" {
                    return None;
                }
                (crate::png::dimensions(bytes)?, bytes, true)
            }
            _ => return None,
        };
        let size = size.map(|side| side as usize);
        size.into_iter().all(|side| side != 0).then_some(Self {
            size,
            bytes,
            encoded,
        })
    }

    fn decode(self, context: &PassContext<'_>) -> Result<Option<Cow<'a, [u8]>>, PostProcessError> {
        if !self.encoded {
            return Ok(Some(Cow::Borrowed(self.bytes)));
        }
        let pixel_bytes = self.size[0] * self.size[1] * 4;
        // The single IDAT is borrowed. The two frame buffers hold RGBA8 and filtered rows.
        let max_bytes = 2 * pixel_bytes + self.size[1];
        match crate::png::decode_rgba8(self.bytes, max_bytes, || context.check_cancelled()) {
            Ok(pixels) if pixels.len() == pixel_bytes => Ok(Some(Cow::Owned(pixels))),
            Err(error)
                if !matches!(
                    error.kind(),
                    PostProcessErrorKind::Invalid(_) | PostProcessErrorKind::LimitExceeded(_)
                ) =>
            {
                Err(error)
            }
            _ => Ok(None),
        }
    }
}

struct Draw {
    mesh: usize,
    index: usize,
    material: MaterialId,
}

#[derive(Clone, Copy)]
struct Placements {
    eligible: bool,
    only_overlays: bool,
    all_marked: bool,
}

fn placement_uses(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<Option<Placements>>, PostProcessError> {
    let mut uses = filled(scene.meshes.len(), None)?;
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        checkpoint(Some(context), index)?;
        // Rewriting a mesh changes every placement of that mesh.
        let usage = uses[instance.mesh.index()].get_or_insert(Placements {
            eligible: true,
            only_overlays: true,
            all_marked: true,
        });
        usage.eligible &= supports_decal_role(instance.collision_role)
            && instance.skin.is_none()
            && instance.morph_weights.is_none()
            && instance.instance_transforms.is_none();
        usage.only_overlays &= instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY;
        let node = &scene[instance.node];
        usage.all_marked = usage.all_marked
            && (card::marked(&instance.metadata)
                || (node.mesh_instances.len() == 1
                    && (card::marked(&node.metadata) || card::named(node.name.as_deref()))));
    }
    Ok(uses)
}

fn prepare(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Option<PackedAtlas>, PostProcessError> {
    let uses = placement_uses(scene, context)?;
    let protected = protected_materials(scene, context)?;
    let mut appearances = HashMap::new();
    let mut draws = Vec::new();
    for (mesh, (logical_mesh, usage)) in scene.meshes.iter().zip(uses).enumerate() {
        checkpoint(Some(context), mesh)?;
        let Some(usage) =
            usage.filter(|usage| usage.eligible && logical_mesh.morph_targets.is_empty())
        else {
            continue;
        };
        for (index, draw) in logical_mesh.primitives.iter().enumerate() {
            context.check_cancelled()?;
            let Some(material) = draw.material.filter(|id| !protected[id.index()]) else {
                continue;
            };
            let source = &scene[material];
            if !atlas_alpha_mode(source.alpha_mode)
                || (!usage.only_overlays && matches!(source.alpha_mode, AlphaMode::Mask { .. }))
            {
                continue;
            }
            // VISUAL is also used for non-decal blends. Require a positive hint or card shape.
            let require_card_shape = source.alpha_mode == AlphaMode::Blend(BlendMode::Alpha)
                && !usage.all_marked
                && !card::declared(logical_mesh, draw, source);
            if !card::compatible_draw(draw, require_card_shape, context)? {
                continue;
            }
            appearances.try_reserve(1)?;
            let appearance = appearances
                .entry(material)
                .or_insert_with(|| Appearance::new(scene, source));
            if appearance.is_some() {
                draws.try_reserve(1)?;
                draws.push(Draw {
                    mesh,
                    index,
                    material,
                });
            }
        }
    }

    let mut by_appearance = HashMap::new();
    let mut groups: Vec<Vec<Draw>> = Vec::new();
    let defaults = Sampler::default();
    for draw in draws {
        context.check_cancelled()?;
        let appearance = appearances[&draw.material]
            .as_ref()
            .expect("eligible appearance");
        let sampler = appearance.sampler.map_or(&defaults, |id| &scene[id]);
        let key = (
            MaterialKey(&appearance.material),
            sampler.minification,
            sampler.magnification,
            sampler.mipmap,
            sampler.address_u,
            sampler.address_v,
            sampler.address_w,
        );
        by_appearance.try_reserve(1)?;
        let group = *by_appearance.entry(key).or_insert(groups.len());
        if group == groups.len() {
            groups.try_reserve(1)?;
            groups.push(Vec::new());
        }
        groups[group].try_reserve(1)?;
        groups[group].push(draw);
    }
    for group in groups {
        if group.len() > 1
            && let Some(packed) = pack(scene, group, &appearances, context)?
        {
            return Ok(Some(packed));
        }
    }
    context.check_cancelled()?;
    Ok(None)
}

#[derive(Clone, Copy)]
struct Tile<'a> {
    pixels: Pixels<'a>,
    origin: [usize; 2],
}

fn pack(
    scene: &Scene,
    draws: Vec<Draw>,
    appearances: &HashMap<MaterialId, Option<Appearance<'_>>>,
    context: &PassContext<'_>,
) -> Result<Option<PackedAtlas>, PostProcessError> {
    let mut tiles = HashMap::new();
    let mut total_area = 0;
    for draw in &draws {
        context.check_cancelled()?;
        let appearance = appearances[&draw.material]
            .as_ref()
            .expect("eligible appearance");
        tiles.try_reserve(1)?;
        if let std::collections::hash_map::Entry::Vacant(entry) = tiles.entry(appearance.image) {
            if appearance
                .pixels
                .size
                .into_iter()
                .any(|side| side > MAX_SIDE - 2 * PADDING)
            {
                return Ok(None);
            }
            let [width, height] = padded_size(appearance.pixels);
            total_area += width * height;
            if total_area > MAX_SIDE * MAX_SIDE {
                return Ok(None);
            }
            entry.insert(Tile {
                pixels: appearance.pixels,
                origin: [0; 2],
            });
        }
    }
    if tiles.len() < 2 {
        return Ok(None);
    }
    let mut sorted = reserved(tiles.len())?;
    sorted.extend(tiles.iter_mut().map(|(&id, tile)| (id, tile)));
    sorted.sort_unstable_by_key(|(id, tile)| {
        let [width, height] = tile.pixels.size;
        (Reverse(height), Reverse(width), *id)
    });
    let Some(size) = layout(&mut sorted, context)? else {
        return Ok(None);
    };
    let mut atlas = filled(size[0] * size[1] * 4, 0)?;
    let appearance = appearances[&draws[0].material]
        .as_ref()
        .expect("eligible appearance");
    let mut sampler = appearance
        .sampler
        .map_or_else(Sampler::default, |id| scene[id].clone());
    for (_, tile) in sorted {
        context.check_cancelled()?;
        let Some(pixels) = tile.pixels.decode(context)? else {
            return Ok(None);
        };
        blit(
            &mut atlas,
            size[0],
            *tile,
            &pixels,
            [sampler.address_u, sampler.address_v],
            context,
        )?;
    }
    let mut material = appearance.material.clone();
    material.name = Some("Decal atlas".into());
    material
        .metadata
        .insert(PACKED_ATLAS.into(), MetadataValue::Bool(true));
    // glTF offers no per-tile LOD limit. Deeper atlas levels can mix separate cards.
    sampler.mipmap = MipmapFilter::None;
    sampler.address_u = TextureAddressMode::ClampToEdge;
    sampler.address_v = TextureAddressMode::ClampToEdge;
    let bottom_left = scene.space.uv_origin == Some(UvOrigin::BottomLeft);
    let mut edits = reserved(draws.len())?;
    for draw in draws {
        context.check_cancelled()?;
        let appearance = appearances[&draw.material]
            .as_ref()
            .expect("eligible appearance");
        let uv = remap_uvs(
            scene,
            &draw,
            size,
            tiles[&appearance.image],
            bottom_left,
            context,
        )?;
        edits.push((draw, uv));
    }
    let data = if tiles.values().any(|tile| tile.pixels.encoded) {
        ImageData::Encoded {
            bytes: png::encode(size, &atlas, context)?.into(),
            media_type: Some("image/png".into()),
            uri: None,
        }
    } else {
        ImageData::Pixels {
            width: size[0] as u32,
            height: size[1] as u32,
            format: PixelFormat::Rgba8,
            bytes: atlas.into(),
        }
    };
    Ok(Some(PackedAtlas {
        edits,
        data,
        material,
        sampler,
    }))
}

fn padded_size(pixels: Pixels<'_>) -> [usize; 2] {
    pixels.size.map(|side| side + PADDING * 2)
}

fn layout(
    tiles: &mut [(ImageId, &mut Tile<'_>)],
    context: &PassContext<'_>,
) -> Result<Option<[usize; 2]>, PostProcessError> {
    let min_width = tiles
        .iter()
        .map(|(_, tile)| padded_size(tile.pixels)[0])
        .max()
        .unwrap();
    let mut width = min_width.next_power_of_two();
    let mut best = None;
    while width <= MAX_SIDE {
        if let Some(height) = shelves(tiles, width, context)? {
            let height = height.next_power_of_two();
            let score = (width * height, width.max(height), width);
            if best.is_none_or(|(previous, _)| score < previous) {
                best = Some((score, [width, height]));
            }
        }
        width *= 2;
    }
    let Some((_, size)) = best else {
        return Ok(None);
    };
    shelves(tiles, size[0], context)?;
    Ok(Some(size))
}

fn shelves(
    tiles: &mut [(ImageId, &mut Tile<'_>)],
    width: usize,
    context: &PassContext<'_>,
) -> Result<Option<usize>, PostProcessError> {
    let (mut x, mut y, mut shelf_height) = (0, 0, 0);
    for (index, (_, tile)) in tiles.iter_mut().enumerate() {
        checkpoint(Some(context), index)?;
        let [w, h] = padded_size(tile.pixels);
        if x + w > width {
            x = 0;
            y += shelf_height;
            shelf_height = 0;
        }
        shelf_height = shelf_height.max(h);
        if y + shelf_height > MAX_SIDE {
            return Ok(None);
        }
        tile.origin = [x + PADDING, y + PADDING];
        x += w;
    }
    Ok(Some(y + shelf_height))
}

fn blit(
    atlas: &mut [u8],
    stride: usize,
    tile: Tile<'_>,
    pixels: &[u8],
    [u, v]: [TextureAddressMode; 2],
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let [width, height] = tile.pixels.size;
    let [left, top] = tile.origin;
    // Fill each tile's padding from the source sampler, including transparent texels.
    for y in (top - EXTRUSION)..(top + height + EXTRUSION) {
        context.check_cancelled()?;
        let src = address(y as isize - top as isize, height, v) * width * 4;
        let row = &pixels[src..src + width * 4];
        let dst = (y * stride + left) * 4;
        atlas[dst..dst + row.len()].copy_from_slice(row);
        for offset in 0..EXTRUSION {
            let a = address(-1 - offset as isize, width, u) * 4;
            let b = address((width + offset) as isize, width, u) * 4;
            let left = dst - (offset + 1) * 4;
            let right = dst + row.len() + offset * 4;
            atlas[left..left + 4].copy_from_slice(&row[a..a + 4]);
            atlas[right..right + 4].copy_from_slice(&row[b..b + 4]);
        }
    }
    Ok(())
}

fn address(index: isize, extent: usize, mode: TextureAddressMode) -> usize {
    let extent = extent as isize;
    match mode {
        TextureAddressMode::Repeat => index.rem_euclid(extent) as usize,
        TextureAddressMode::MirroredRepeat => {
            let folded = index.rem_euclid(2 * extent);
            folded.min(2 * extent - folded - 1) as usize
        }
        _ => index.clamp(0, extent - 1) as usize,
    }
}

fn remap_uvs(
    scene: &Scene,
    draw: &Draw,
    size: [usize; 2],
    tile: Tile<'_>,
    bottom_left: bool,
    context: &PassContext<'_>,
) -> Result<Vec<[f32; 2]>, PostProcessError> {
    let TexcoordValues::Vec2(source) =
        &scene.meshes[draw.mesh].primitives[draw.index].texcoords[0].values
    else {
        unreachable!("eligible UV0");
    };
    let [left, top] = tile.origin;
    let [width, height] = tile.pixels.size;
    let vertical = if bottom_left {
        size[1] - top - height
    } else {
        top
    };
    let mut uv = reserved(source.len())?;
    for (index, &[u, v]) in source.iter().enumerate() {
        checkpoint(Some(context), index)?;
        // Use texel boundaries. An inset to texel centers would change the sampling slope.
        uv.push([
            ((left as f64 + f64::from(u) * width as f64) / size[0] as f64) as f32,
            ((vertical as f64 + f64::from(v) * height as f64) / size[1] as f64) as f32,
        ]);
    }
    Ok(uv)
}

struct PackedAtlas {
    edits: Vec<(Draw, Vec<[f32; 2]>)>,
    data: ImageData,
    material: Material,
    sampler: Sampler,
}

impl PackedAtlas {
    fn apply(
        self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let Self {
            edits,
            data,
            mut material,
            sampler,
        } = self;
        let mut live = filled(scene.materials.len(), true)?;
        for (draw, _) in &edits {
            context.check_cancelled()?;
            live[draw.material.index()] = false;
        }
        let mut replaced = edits.iter().peekable();
        for (mesh, logical_mesh) in scene.meshes.iter().enumerate() {
            context.check_cancelled()?;
            for (draw, primitive) in logical_mesh.primitives.iter().enumerate() {
                context.check_cancelled()?;
                if replaced
                    .next_if(|(entry, _)| (entry.mesh, entry.index) == (mesh, draw))
                    .is_none()
                    && let Some(id) = primitive.material
                {
                    live[id.index()] = true;
                }
                for &(_, id) in &primitive.material_variants {
                    live[id.index()] = true;
                }
            }
        }
        let compact = AppearanceEdits::prune_replaced(scene, live, context)?;
        let atlas_material = compact.next_material()?;
        for len in [
            scene.images.len(),
            scene.textures.len(),
            scene.samplers.len(),
        ] {
            appearance_id(len)?;
        }
        scene.images.try_reserve(1)?;
        scene.textures.try_reserve(1)?;
        scene.materials.try_reserve(1)?;
        scene.samplers.try_reserve(1)?;
        let mut edits = edits.into_iter().peekable();
        compact.apply(scene, context, |mesh, draw, primitive| {
            if let Some((_, uv)) =
                edits.next_if(|(entry, _)| (entry.mesh, entry.index) == (mesh, draw))
            {
                primitive.texcoords[0].values = TexcoordValues::Vec2(uv);
                primitive.material = Some(atlas_material);
                return true;
            }
            false
        })?;
        let mut texture = Texture::new(scene.add_image(Image::new(data)));
        texture.sampler = Some(scene.add_sampler(sampler));
        material.bindings[0].texture = scene.add_texture(texture);
        let id = scene.add_material(material);
        debug_assert_eq!(id, atlas_material);
        Ok(())
    }
}
