use std::collections::HashMap;

use baozi_core::{
    Material, Sampler, SamplerId, Scene, Texture, TextureAddressMode, TextureBinding, TextureId,
    TextureRole, TextureTransform, Vec2,
};
use baozi_import::{DecodeBudget, ImageLoadPolicy, ImportContext, ImportError};

use crate::document::{Document, Object};
use crate::properties::PropertySet;
use crate::scene::reserve_map;
use crate::tree::{FbxNode, push, reserve_one};
use crate::{copy_string, invalid};

use super::{short_name, uv_sets::NamedUvSets};

mod images;

pub(super) struct MaterialTextures<'a, 'tree, 'source> {
    doc: &'a Document<'tree, 'source>,
    pub(super) object: Object<'tree, 'source>,
    textures: &'a mut Textures<'tree>,
    scene: &'a mut Scene,
    pub(super) budget: &'a DecodeBudget,
    uv_sets: NamedUvSets<'tree>,
}

impl<'a, 'tree, 'source> MaterialTextures<'a, 'tree, 'source> {
    pub(super) fn new(
        doc: &'a Document<'tree, 'source>,
        object: Object<'tree, 'source>,
        textures: &'a mut Textures<'tree>,
        scene: &'a mut Scene,
        budget: &'a DecodeBudget,
    ) -> Self {
        Self {
            doc,
            object,
            textures,
            scene,
            budget,
            uv_sets: NamedUvSets::default(),
        }
    }

    pub(super) fn collect<T>(
        &self,
        context: &mut ImportContext<'_>,
        mut resolve: impl FnMut(&'tree str, &mut ImportContext<'_>) -> Result<Option<T>, ImportError>,
    ) -> Result<Vec<(Object<'tree, 'source>, T)>, ImportError> {
        let load = context.image_load_policy() != ImageLoadPolicy::Skip;
        let mut slots = Vec::new();
        for link in self.doc.incoming(self.object.id) {
            context.check_cancelled()?;
            let Some(source) = self
                .doc
                .object(link.source)
                .filter(|source| is_texture(*source))
            else {
                continue;
            };
            let Some(property) = link.property.filter(|property| !property.is_empty()) else {
                context.recover(
                    "fbx.texture_slot",
                    format!(
                        "FBX material {} has an unnamed texture slot",
                        self.object.id
                    ),
                    None,
                )?;
                continue;
            };
            if let Some(slot) = resolve(property, context)?
                && load
            {
                push(&mut slots, (source, slot), context)?;
            }
        }
        Ok(slots)
    }

    pub(super) fn bind(
        &mut self,
        material: &mut Material,
        source: Object<'tree, 'source>,
        role: TextureRole,
        context: &mut ImportContext<'_>,
        configure: impl FnOnce(&mut TextureBinding) -> Result<(), ImportError>,
    ) -> Result<bool, ImportError> {
        let Some(texture) =
            self.textures
                .load(self.doc, source, self.scene, self.budget, context)?
        else {
            return Ok(false);
        };
        let mut binding = TextureBinding::new(role, texture.id);
        binding.transform = texture.transform;
        configure(&mut binding)?;
        if let Some(name) = texture.uv_set {
            self.uv_sets
                .add(name, material.bindings.len(), self.budget, context)?;
        }
        push(&mut material.bindings, binding, context)?;
        Ok(true)
    }

    pub(super) fn into_uv_sets(self) -> NamedUvSets<'tree> {
        self.uv_sets
    }
}

#[derive(Default)]
pub(super) struct Textures<'tree> {
    textures: HashMap<i64, Option<FileTexture<'tree>>>,
    images: images::Images,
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
        let Some(image) = self.images.read(object, video, scene, budget, context)? else {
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
