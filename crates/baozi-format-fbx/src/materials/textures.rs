use std::collections::HashMap;
use std::sync::Arc;

use baozi_core::{
    Image, ImageData, ImageId, Sampler, SamplerId, Scene, Texture, TextureAddressMode, TextureId,
    TextureTransform, Vec2,
};
use baozi_import::{
    AssetHandle, DecodeBudget, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    try_reserve_exact,
};
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::discovery::{embedded, reference, relative};
use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::tree::{FbxNode, FbxProperty, reserve_one};
use crate::{copy_string, invalid};

use super::short_name;

#[derive(Default)]
pub(super) struct Textures<'tree> {
    textures: HashMap<i64, Option<FileTexture<'tree>>>,
    embedded: HashMap<i64, Option<ImageId>>,
    external: HashMap<(*const u8, usize), ImageId>,
}

#[derive(Clone, Copy)]
pub(super) struct FileTexture<'tree> {
    pub(super) id: TextureId,
    pub(super) transform: TextureTransform,
    pub(super) uv_set: Option<&'tree str>,
}

pub(super) fn is_texture(object: Object<'_, '_>) -> bool {
    matches!(
        object.kind(),
        "Texture" | "LayeredTexture" | "ProceduralTexture"
    )
}

impl<'tree> Textures<'tree> {
    pub(super) fn load<'source>(
        &mut self,
        doc: &Document<'tree, 'source>,
        object: Object<'tree, 'source>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<FileTexture<'tree>>, ImportError> {
        context.check_cancelled()?;
        if let Some(&texture) = self.textures.get(&object.id) {
            return Ok(texture);
        }
        let texture = self.read_texture(doc, object, scene, budget, context)?;
        reserve_map(&mut self.textures, budget, "FBX texture IDs")?;
        self.textures.insert(object.id, texture);
        Ok(texture)
    }

    fn read_texture<'source>(
        &mut self,
        doc: &Document<'tree, 'source>,
        object: Object<'tree, 'source>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<FileTexture<'tree>>, ImportError> {
        let element = object.element;
        let kind = element
            .child("Type")
            .and_then(|node| node.text(0))
            .filter(|kind| !kind.is_empty())
            .unwrap_or_else(|| object.subtype());
        if object.kind() != "Texture"
            || !matches!(kind, "" | "TextureVideoClip" | "FileTexture" | "File")
        {
            context.recover(
                "fbx.texture_type",
                format!(
                    "FBX texture {} uses unsupported texture type {:?} {:?}",
                    object.id,
                    object.kind(),
                    short_name(kind)
                ),
                None,
            )?;
            return Ok(None);
        }
        let mut video = None;
        for link in doc.incoming(object.id) {
            context.check_cancelled()?;
            let Some(source) = doc.object(link.source) else {
                continue;
            };
            if is_texture(source) {
                context.recover(
                    "fbx.texture_type",
                    format!(
                        "FBX texture {} uses an unsupported texture graph",
                        object.id
                    ),
                    None,
                )?;
                return Ok(None);
            }
            if link.property.is_none() && source.kind() == "Video" {
                if video.is_some_and(|other: Object<'_, '_>| other.id != source.id) {
                    context.recover(
                        "fbx.texture_video",
                        format!("FBX texture {} has more than one video source", object.id),
                        None,
                    )?;
                    return Ok(None);
                }
                video = Some(source);
            }
        }
        if let Some(video) = video
            && !matches!(video.subtype(), "" | "Clip")
        {
            context.recover(
                "fbx.texture_video",
                format!(
                    "FBX texture {} uses unsupported video type {:?}",
                    object.id,
                    short_name(video.subtype())
                ),
                None,
            )?;
            return Ok(None);
        }

        let template = doc.template("Texture", Some("FbxFileTexture"));
        let props = PropertySet::new(element, template);
        if props.integer("CurrentMappingType")?.unwrap_or(0) != 0 {
            context.recover(
                "fbx.texture_mapping",
                format!(
                    "FBX texture {} uses a projection other than UV mapping",
                    object.id
                ),
                None,
            )?;
            return Ok(None);
        }
        if props.integer("UVSwap")?.unwrap_or(0) != 0
            || element
                .child("Cropping")
                .is_some_and(|node| (0..4).any(|index| node.number(index).unwrap_or(0.0) != 0.0))
        {
            context.recover(
                "fbx.texture_mapping",
                format!(
                    "FBX texture {} uses unsupported UV swapping or cropping",
                    object.id
                ),
                None,
            )?;
        }
        let transform = texture_transform(object, template, context)?;
        let uv_set = props
            .text("UVSet")?
            .filter(|name| !matches!(*name, "" | "default"));
        let (wrap_u, wrap_v) = (props.integer("WrapModeU")?, props.integer("WrapModeV")?);
        let sampler = if wrap_u.is_some() || wrap_v.is_some() {
            let mut sampler = Sampler::default();
            sampler.address_u = wrap(wrap_u, object.id, context)?;
            sampler.address_v = wrap(wrap_v, object.id, context)?;
            Some(sampler)
        } else {
            None
        };
        let Some(image) = self.load_image(object, video, scene, budget, context)? else {
            return Ok(None);
        };

        let mut texture = Texture::new(image);
        texture.name = object
            .name()
            .map(|name| copy_string(name, context))
            .transpose()?;
        if let Some(sampler) = sampler {
            let id = SamplerId::try_from(scene.samplers.len())
                .map_err(|_| invalid("sampler ID exceeds u32"))?;
            reserve_one(&mut scene.samplers, context)?;
            scene.samplers.push(sampler);
            texture.sampler = Some(id);
        }
        let id = TextureId::try_from(scene.textures.len())
            .map_err(|_| invalid("texture ID exceeds u32"))?;
        reserve_one(&mut scene.textures, context)?;
        scene.textures.push(texture);
        Ok(Some(FileTexture {
            id,
            transform,
            uv_set,
        }))
    }

    fn load_image(
        &mut self,
        texture: Object<'_, '_>,
        video: Option<Object<'_, '_>>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<ImageId>, ImportError> {
        let sources = [video, Some(texture)];
        for source in sources.into_iter().flatten() {
            let Some(content) = embedded(source.element) else {
                continue;
            };
            if let Some(&image) = self.embedded.get(&source.id) {
                return Ok(image);
            }
            let image = match decode_embedded(content, budget, context) {
                Ok(bytes) => Some(add_image(
                    scene,
                    source,
                    bytes,
                    reference(source.element),
                    None,
                    context,
                )?),
                Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => {
                    context.recover(
                        "fbx.texture_content",
                        format!(
                            "FBX image {} has invalid embedded content: {error}",
                            source.id
                        ),
                        None,
                    )?;
                    None
                }
                Err(error) => return Err(error),
            };
            reserve_map(&mut self.embedded, budget, "FBX embedded image IDs")?;
            self.embedded.insert(source.id, image);
            return Ok(image);
        }

        let paths = sources
            .into_iter()
            .flatten()
            .filter_map(|source| Some((source, reference(source.element)?)));
        let Some((source, path)) = paths.clone().find(|(_, path)| relative(path)) else {
            let issue = if paths.into_iter().next().is_some() {
                "uses an absolute or URI authoring path"
            } else {
                "has no image source"
            };
            context.recover(
                "fbx.texture_source",
                format!("FBX texture {} {issue}", texture.id),
                None,
            )?;
            return Ok(None);
        };

        let origin = context.source_path().clone();
        let loaded = context.read_relative_checked(&origin, path, |handle, length| {
            if length == 0 {
                return Err(invalid("empty sidecar image"));
            }
            let counted = matches!(handle, AssetHandle::Bytes(bytes) if self.external.contains_key(&identity(bytes)));
            if !counted {
                budget.check_image_bytes(length)?;
            }
            Ok(())
        });
        let (_, bytes) = match loaded {
            Ok(loaded) => loaded,
            Err(error)
                if matches!(
                    error.kind(),
                    ImportErrorKind::InvalidData { .. }
                        | ImportErrorKind::Asset { .. }
                        | ImportErrorKind::Reference { .. }
                ) =>
            {
                context.recover(
                    "fbx.texture_reference",
                    format!(
                        "FBX texture {} could not load its relative image: {error}",
                        texture.id
                    ),
                    None,
                )?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let key = identity(&bytes);
        if let Some(&image) = self.external.get(&key) {
            return Ok(Some(image));
        }
        budget.count_image_bytes(bytes.len() as u64)?;
        let image = add_image(scene, source, bytes, Some(path), Some(path), context)?;
        reserve_map(&mut self.external, budget, "FBX external image IDs")?;
        self.external.insert(key, image);
        Ok(Some(image))
    }
}

fn identity(bytes: &[u8]) -> (*const u8, usize) {
    (bytes.as_ptr(), bytes.len())
}

fn add_image(
    scene: &mut Scene,
    source: Object<'_, '_>,
    bytes: Arc<[u8]>,
    filename: Option<&str>,
    uri: Option<&str>,
    context: &ImportContext<'_>,
) -> Result<ImageId, ImportError> {
    let media_type = media_type(&bytes, filename)
        .map(|kind| copy_string(kind, context))
        .transpose()?;
    let uri = uri.map(|value| copy_string(value, context)).transpose()?;
    let mut image = Image::new(ImageData::Encoded {
        bytes,
        media_type,
        uri,
    });
    image.name = source
        .name()
        .map(|name| copy_string(name, context))
        .transpose()?;
    let id = ImageId::try_from(scene.images.len()).map_err(|_| invalid("image ID exceeds u32"))?;
    reserve_one(&mut scene.images, context)?;
    scene.images.push(image);
    Ok(id)
}

fn media_type(bytes: &[u8], filename: Option<&str>) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    let extension = filename?.rsplit_once('.')?.1;
    [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("webp", "image/webp"),
        ("gif", "image/gif"),
        ("bmp", "image/bmp"),
        ("tif", "image/tiff"),
        ("tiff", "image/tiff"),
        ("ktx2", "image/ktx2"),
        ("dds", "image/vnd-ms.dds"),
        ("tga", "image/x-tga"),
    ]
    .into_iter()
    .find_map(|(suffix, media)| extension.eq_ignore_ascii_case(suffix).then_some(media))
}

fn decode_embedded(
    content: &FbxNode<'_>,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Arc<[u8]>, ImportError> {
    const CHUNK: usize = 64 * 1024;
    let decoded_len = |encoded: &[u8]| {
        if !encoded.len().is_multiple_of(4) {
            return Err(invalid("invalid Base64 fragment length"));
        }
        let padding = if encoded.ends_with(b"==") {
            2
        } else {
            usize::from(encoded.ends_with(b"="))
        };
        Ok(encoded.len() / 4 * 3 - padding)
    };
    let mut length = 0usize;
    for value in &content.properties {
        context.check_cancelled()?;
        let part = match value {
            FbxProperty::Raw(bytes) => bytes.len(),
            FbxProperty::Text(encoded) => decoded_len(encoded.as_bytes())?,
            _ => {
                return Err(invalid(
                    "embedded image content must be bytes or Base64 text",
                ));
            }
        };
        length = length
            .checked_add(part)
            .ok_or_else(|| invalid("embedded image size overflow"))?;
    }
    if length == 0 {
        return Err(invalid("empty embedded image"));
    }
    ImportLimits::check_bytes(
        "embedded bytes",
        length as u64,
        context.limits().max_file_bytes,
    )?;
    budget.check_image_bytes(length as u64)?;
    let permanent = context.reserve_bytes("FBX image bytes", length as u64)?;
    let temporary = context.reserve_bytes("FBX image decode buffer", length as u64)?;
    let mut bytes = Vec::new();
    try_reserve_exact(&mut bytes, length, "FBX embedded image")?;
    for value in &content.properties {
        match value {
            FbxProperty::Raw(fragment) => {
                for chunk in fragment.chunks(CHUNK) {
                    context.check_cancelled()?;
                    bytes.extend_from_slice(chunk);
                }
            }
            FbxProperty::Text(fragment) => {
                // Each recorded string has its own padding, even in a fragmented image.
                let mut chunks = fragment.as_bytes().chunks(CHUNK).peekable();
                while let Some(chunk) = chunks.next() {
                    context.check_cancelled()?;
                    if chunks.peek().is_some() && chunk.contains(&b'=') {
                        return Err(invalid("Base64 padding precedes the end of a fragment"));
                    }
                    let start = bytes.len();
                    bytes.resize(start + decoded_len(chunk)?, 0);
                    STANDARD
                        .decode_slice(chunk, &mut bytes[start..])
                        .map_err(|error| {
                            invalid(format_args!("invalid Base64 fragment: {error}"))
                        })?;
                }
            }
            _ => {
                return Err(invalid(
                    "embedded image content must be bytes or Base64 text",
                ));
            }
        }
    }
    let bytes: Arc<[u8]> = bytes.into();
    drop(temporary);
    context.check_cancelled()?;
    budget.count_image_bytes(length as u64)?;
    permanent.commit();
    Ok(bytes)
}

fn wrap(
    mode: Option<i64>,
    id: i64,
    context: &mut ImportContext<'_>,
) -> Result<TextureAddressMode, ImportError> {
    match mode.unwrap_or(0) {
        0 => Ok(TextureAddressMode::Repeat),
        1 => Ok(TextureAddressMode::ClampToEdge),
        mode => {
            context.recover(
                "fbx.texture_wrap",
                format!("FBX texture {id} uses unsupported wrap mode {mode}"),
                None,
            )?;
            Ok(TextureAddressMode::Repeat)
        }
    }
}

fn texture_transform(
    object: Object<'_, '_>,
    template: Option<&FbxNode<'_>>,
    context: &mut ImportContext<'_>,
) -> Result<TextureTransform, ImportError> {
    let element = object.element;
    let authored = PropertySet::new(element, None);
    let props = PropertySet::new(element, template);
    let [tx, ty, _] = uv_vector(
        element,
        authored,
        props,
        "Translation",
        "ModelUVTranslation",
        [0.0; 3],
    )?;
    let [sx, sy, _] = uv_vector(
        element,
        authored,
        props,
        "Scaling",
        "ModelUVScaling",
        [1.0; 3],
    )?;
    let [rx, ry, degrees] = props.vec3("Rotation")?.unwrap_or([0.0; 3]);
    if rx.rem_euclid(360.0) != 0.0 || ry.rem_euclid(360.0) != 0.0 {
        context.recover(
            "fbx.texture_transform",
            format!("FBX texture {} rotates out of the UV plane", object.id),
            None,
        )?;
    }
    let [px, py, _] = props.vec3("TextureScalingPivot")?.unwrap_or([0.0; 3]);
    let [qx, qy, _] = props.vec3("TextureRotationPivot")?.unwrap_or([0.0; 3]);

    // FBX places the image in UV space. Sampling uses the inverse of that placement.
    let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
    let (x, y) = (cos / sx, -sin / sy);
    let (u, v) = (sin / sx, cos / sy);
    let x_scale = x.hypot(y);
    let (axis_x, axis_y) = (x / x_scale, y / x_scale);
    let y_scale = -axis_y * u + axis_x * v;
    let offset_x = px + (qx - px - cos * (tx + qx) - sin * (ty + qy)) / sx;
    let offset_y = py + (qy - py + sin * (tx + qx) - cos * (ty + qy)) / sy;
    let mut transform = TextureTransform::IDENTITY;
    transform.offset = Vec2::new(offset_x as f32, offset_y as f32);
    transform.scale = Vec2::new(x_scale as f32, y_scale as f32);
    transform.rotation = axis_y.atan2(axis_x) as f32;
    if !transform.is_valid() || transform.scale.x == 0.0 || transform.scale.y == 0.0 {
        context.recover(
            "fbx.texture_transform",
            format!(
                "FBX texture {} has a singular or unrepresentable UV transform",
                object.id
            ),
            None,
        )?;
        return Ok(TextureTransform::IDENTITY);
    }
    if (axis_x * u + axis_y * v).abs() > 1.0e-10 * u.hypot(v) {
        context.recover(
            "fbx.texture_transform",
            format!(
                "FBX texture {} produces shear in UV sampling coordinates",
                object.id
            ),
            None,
        )?;
    }
    Ok(transform)
}

fn uv_vector(
    element: &FbxNode<'_>,
    authored: PropertySet<'_, '_>,
    props: PropertySet<'_, '_>,
    key: &str,
    fallback: &str,
    default: [f64; 3],
) -> Result<[f64; 3], ImportError> {
    if let Some(value) = authored.vec3(key)? {
        return Ok(value);
    }
    let template = props.vec3(key)?.unwrap_or(default);
    if let Some(node) = element.child(fallback) {
        let x = node.number(0).filter(|v| v.is_finite());
        let y = node.number(1).filter(|v| v.is_finite());
        let [Some(x), Some(y)] = [x, y] else {
            return Err(invalid(format_args!(
                "{fallback} requires two finite numbers"
            )));
        };
        if [x, y] != [default[0], default[1]] {
            return Ok([x, y, default[2]]);
        }
    }
    Ok(template)
}

pub(super) fn uv_set(
    doc: &Document<'_, '_>,
    material: i64,
    name: &str,
    context: &mut ImportContext<'_>,
) -> Result<u32, ImportError> {
    let mut result = None;
    for link in doc.outgoing(material) {
        context.check_cancelled()?;
        if link.property.is_some()
            || !doc
                .object(link.target)
                .is_some_and(|object| object.kind() == "Model")
        {
            continue;
        }
        for link in doc.incoming(link.target) {
            context.check_cancelled()?;
            let Some(geometry) = doc
                .object(link.source)
                .filter(|object| object.kind() == "Geometry" && object.subtype() == "Mesh")
            else {
                continue;
            };
            if link.property.is_some() {
                continue;
            }
            let mut id = None;
            for layer in geometry.element.children_named("LayerElementUV") {
                context.check_cancelled()?;
                if layer.child("Name").and_then(|child| child.text(0)) == Some(name) {
                    id = layer.integer(0);
                    break;
                }
            }
            let Some(id) = id else {
                context.recover(
                    "fbx.texture_uv_set",
                    format!(
                        "FBX material {material} refers to UV set {:?} absent from mesh {}",
                        short_name(name),
                        geometry.id
                    ),
                    None,
                )?;
                return Ok(0);
            };
            let mut index = 0u32;
            for layer in geometry.element.children_named("LayerElementUV") {
                context.check_cancelled()?;
                if layer.integer(0).is_some_and(|other| other < id) {
                    index = index
                        .checked_add(1)
                        .ok_or_else(|| invalid("UV set index exceeds u32"))?;
                }
            }
            if result.is_some_and(|previous| previous != index) {
                context.recover(
                    "fbx.texture_uv_set",
                    format!("FBX material {material} uses UV set {:?} at different indices across meshes", short_name(name)),
                    None,
                )?;
                return Ok(0);
            }
            result = Some(index);
        }
    }
    Ok(result.unwrap_or(0))
}
