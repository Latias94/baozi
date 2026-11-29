use std::collections::HashMap;

use baozi_core::{
    ImageId, MipmapFilter, Sampler, SamplerId, Scene, TexelFilter, Texture, TextureAddressMode,
    TextureId,
};
use baozi_import::{
    DecodeBudget, ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind, ImportMode,
};

use crate::xml::{Document, Element};
use crate::{fragment, invalid, push, reserve_map};

use super::{Parameters, images::Images};

#[derive(Default)]
pub(super) struct Textures {
    images: Images,
    ids: HashMap<(ImageId, Option<usize>), TextureId>,
}

impl Textures {
    pub(super) fn read(
        &mut self,
        doc: &Document<'_>,
        params: &Parameters<'_>,
        element: Element<'_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<TextureId>, ImportError> {
        let result = self.read_texture(doc, params, element, scene, budget, ctx);
        match result {
            Err(error)
                if ctx.mode() == ImportMode::Lenient
                    && matches!(error.kind(), ImportErrorKind::InvalidData { .. }) =>
            {
                ctx.recover("collada.texture", error.to_string(), None)?;
                Ok(None)
            }
            result => result,
        }
    }

    fn read_texture(
        &mut self,
        doc: &Document<'_>,
        params: &Parameters<'_>,
        element: Element<'_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<TextureId>, ImportError> {
        ctx.check_cancelled()?;
        if ctx.image_load_policy() == ImageLoadPolicy::Skip {
            return Ok(None);
        }
        let sid = element
            .attr("texture")
            .map(local_name)
            .filter(|sid| !sid.is_empty())
            .ok_or_else(|| invalid("texture is missing its sampler reference"))?;
        let (image, sampler) = texture_source(doc, params, sid)?;
        let Some(image) = self.images.read(image, scene, budget, ctx)? else {
            return Ok(None);
        };
        let key = (image, sampler.map(Element::index));
        if let Some(&id) = self.ids.get(&key) {
            return Ok(Some(id));
        }
        let mut texture = Texture::new(image);
        if let Some(element) = sampler {
            let sampler = read_sampler(element)?;
            let id = SamplerId::try_from(scene.samplers.len())
                .map_err(|_| invalid("sampler ID exceeds u32"))?;
            push(&mut scene.samplers, sampler, ctx)?;
            texture.sampler = Some(id);
        }
        let id = TextureId::try_from(scene.textures.len())
            .map_err(|_| invalid("texture ID exceeds u32"))?;
        push(&mut scene.textures, texture, ctx)?;
        reserve_map(&mut self.ids, budget, "COLLADA texture IDs")?;
        self.ids.insert(key, id);
        Ok(Some(id))
    }
}

fn texture_source<'a>(
    doc: &'a Document<'_>,
    params: &Parameters<'a>,
    sid: &str,
) -> Result<(Element<'a>, Option<Element<'a>>), ImportError> {
    let sampler = params
        .get(sid)
        .and_then(|parameter| parameter.child("sampler2D"));
    let image_id = if let Some(sampler) = sampler {
        if let Some(instance) = sampler.child("instance_image") {
            fragment(
                instance
                    .attr("url")
                    .ok_or_else(|| invalid("instance_image is missing its URL"))?,
            )?
        } else {
            let source = sampler
                .child("source")
                .ok_or_else(|| invalid("sampler2D is missing its source"))?;
            let surface = params
                .get(local_name(source.text()))
                .and_then(|parameter| parameter.child("surface"))
                .ok_or_else(|| invalid("sampler2D source does not reference a surface"))?;
            let init = surface
                .child("init_from")
                .ok_or_else(|| invalid("surface is missing init_from"))?;
            local_name(init.child("ref").unwrap_or(init).text())
        }
    } else {
        // Some 1.4 exporters reference the image ID directly.
        sid
    };
    let image = params
        .images
        .get(image_id)
        .copied()
        .or_else(|| doc.get(image_id).filter(|image| image.name() == "image"))
        .ok_or_else(|| invalid("texture source does not reference an image"))?;
    Ok((image, sampler))
}

fn local_name(value: &str) -> &str {
    let value = value.trim();
    value.strip_prefix('#').unwrap_or(value)
}

fn read_sampler(element: Element<'_>) -> Result<Sampler, ImportError> {
    use MipmapFilter as Mip;
    use TexelFilter::{Linear, Nearest};

    let mut sampler = Sampler::default();
    for (slot, tag) in [
        (&mut sampler.address_u, "wrap_s"),
        (&mut sampler.address_v, "wrap_t"),
    ] {
        if let Some(wrap) = element.child(tag) {
            *slot = match wrap.text().trim() {
                "WRAP" => TextureAddressMode::Repeat,
                "MIRROR" => TextureAddressMode::MirroredRepeat,
                "CLAMP" => TextureAddressMode::ClampToEdge,
                "BORDER" => TextureAddressMode::ClampToBorder,
                "NONE" => TextureAddressMode::Decal,
                _ => return Err(invalid(format_args!("unsupported sampler2D {tag}"))),
            };
        }
    }
    if let Some(filter) = element.child("minfilter") {
        (sampler.minification, sampler.mipmap) = match filter.text().trim() {
            "NEAREST" => (Nearest, Mip::None),
            "LINEAR" | "NONE" => (Linear, Mip::None),
            "NEAREST_MIPMAP_NEAREST" => (Nearest, Mip::Nearest),
            "LINEAR_MIPMAP_NEAREST" => (Linear, Mip::Nearest),
            "NEAREST_MIPMAP_LINEAR" => (Nearest, Mip::Linear),
            "LINEAR_MIPMAP_LINEAR" => (Linear, Mip::Linear),
            _ => return Err(invalid("unsupported sampler2D minfilter")),
        };
    }
    if let Some(filter) = element.child("magfilter") {
        sampler.magnification = match filter.text().trim() {
            "NEAREST" => Nearest,
            "LINEAR" | "NONE" => Linear,
            _ => return Err(invalid("unsupported sampler2D magfilter")),
        };
    }
    if let Some(filter) = element.child("mipfilter") {
        sampler.mipmap = match filter.text().trim() {
            "NEAREST" => Mip::Nearest,
            "LINEAR" => Mip::Linear,
            "NONE" => Mip::None,
            _ => return Err(invalid("unsupported sampler2D mipfilter")),
        };
    }
    Ok(sampler)
}
