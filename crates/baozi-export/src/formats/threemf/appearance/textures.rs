use baozi_core::{
    ColorInterpretation, ImageData, ImageId, MipmapFilter, Primitive, Sampler, TexcoordChannel,
    TexcoordValues, TexelFilter, TextureAddressMode, TextureBinding, TextureBlendOp,
    TextureChannelSwizzle, TextureId, TextureTransform,
};

use crate::{ExportContext, ExportError, util::infer_image_extension};

use super::super::ResourceIds;
use super::{Appearance, PackedImage, SamplerDef, Table, TextureDef};

impl<'a> Appearance<'a> {
    pub(super) fn plan_texture_binding(
        &mut self,
        primitive: &'a Primitive,
        binding: &TextureBinding,
        label: &str,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<(usize, &'a TexcoordChannel)>, ExportError> {
        let Some(channel) = primitive.texcoord(binding.uv_set) else {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: the base-color texture has no matching UV channel"),
            )?;
            return Ok(None);
        };
        if primitive.texcoords.len() > 1
            || channel.name.is_some()
            || !matches!(channel.values, TexcoordValues::Vec2(_))
        {
            ctx.warn_loss(
                "3mf.uv_channels",
                format!("{label}: 3MF stores only the bound channel as unnamed two-component UVs"),
            )?;
        }
        if self.scene.space.uv_origin.is_none() {
            ctx.warn_loss(
                "3mf.unknown_uv_origin",
                "assumed bottom-left origin for 3MF texture coordinates",
            )?;
        }
        if binding.transform != TextureTransform::IDENTITY {
            ctx.warn_loss(
                "3mf.texture_transform",
                format!("{label}: 3MF baked the texture transform into its UVs"),
            )?;
        }
        if binding.color_interpretation != ColorInterpretation::SrgbColor
            || !matches!(
                binding.swizzle,
                TextureChannelSwizzle::RGB | TextureChannelSwizzle::RGBA
            )
            || binding.strength != 1.0
            || !matches!(
                binding.blend_op,
                TextureBlendOp::Replace | TextureBlendOp::Multiply
            )
        {
            ctx.warn_loss(
                "3mf.texture_binding",
                format!("{label}: 3MF samples one unmodified sRGB texture"),
            )?;
        }
        Ok(self
            .texture(binding.texture, ids, ctx)?
            .map(|texture| (texture, channel)))
    }

    fn texture(
        &mut self,
        id: TextureId,
        ids: &mut ResourceIds,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<usize>, ExportError> {
        if let Some(&index) = self.texture_indices.get(&id) {
            return Ok(index);
        }
        let texture = &self.scene[id];
        let image = self.image(texture.image, ctx)?;
        let Some(image) = image else {
            self.texture_indices.insert(id, None);
            return Ok(None);
        };
        if texture.name.is_some() {
            ctx.warn_loss(
                "3mf.texture_name",
                format!("texture {id}: 3MF has no separate texture name"),
            )?;
        }
        if !texture.metadata.is_empty() {
            ctx.warn_loss(
                "3mf.metadata",
                format!("texture {id}: 3MF omits texture metadata"),
            )?;
        }
        let sampler = if let Some(sampler) = texture.sampler {
            self.used_samplers.insert(sampler);
            sampler_def(&self.scene[sampler], id, ctx)?
        } else {
            SamplerDef {
                u: "wrap",
                v: "wrap",
                filter: "auto",
            }
        };
        let index = self.textures.len();
        self.textures.push(TextureDef {
            image,
            id: ids.take()?,
            group: ids.take()?,
            sampler,
            uv: Table::new(),
        });
        self.texture_indices.insert(id, Some(index));
        Ok(Some(index))
    }

    fn image(
        &mut self,
        id: ImageId,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Option<usize>, ExportError> {
        if let Some(&index) = self.image_indices.get(&id) {
            return Ok(Some(index));
        }
        let image = &self.scene[id];
        let format = match (&image.data, infer_image_extension(image)) {
            (ImageData::Encoded { bytes, uri, .. }, Some("png"))
                if bytes.starts_with(b"\x89PNG\r\n\x1a\n") =>
            {
                Some((bytes.as_ref(), uri, "png", "image/png"))
            }
            (ImageData::Encoded { bytes, uri, .. }, Some("jpg"))
                if bytes.starts_with(b"\xff\xd8") =>
            {
                Some((bytes.as_ref(), uri, "jpg", "image/jpeg"))
            }
            _ => None,
        };
        let Some((bytes, uri, extension, mime)) = format else {
            ctx.warn_loss(
                "3mf.image",
                format!(
                    "image {id}: 3MF requires attached PNG or JPEG bytes matching the image format"
                ),
            )?;
            return Ok(None);
        };
        if image
            .name
            .as_deref()
            .is_some_and(|name| uri.as_deref().and_then(|uri| uri.strip_prefix('/')) != Some(name))
        {
            ctx.warn_loss(
                "3mf.image_name",
                format!(
                    "image {id}: 3MF cannot carry an image name independently of its package path"
                ),
            )?;
        }
        if baozi_core::has_authored_metadata(&image.metadata) {
            ctx.warn_loss(
                "3mf.metadata",
                format!("image {id}: 3MF omits image metadata"),
            )?;
        }
        let index = self.images.len();
        self.images.push(PackedImage {
            target: format!("/3D/Textures/texture-{}.{}", index + 1, extension),
            bytes,
            mime,
        });
        self.image_indices.insert(id, index);
        Ok(Some(index))
    }
}

fn sampler_def(
    sampler: &Sampler,
    id: TextureId,
    ctx: &mut ExportContext<'_>,
) -> Result<SamplerDef, ExportError> {
    fn tiling(mode: TextureAddressMode) -> Option<&'static str> {
        match mode {
            TextureAddressMode::Repeat => Some("wrap"),
            TextureAddressMode::MirroredRepeat => Some("mirror"),
            TextureAddressMode::ClampToEdge => Some("clamp"),
            _ => None,
        }
    }
    let u = tiling(sampler.address_u);
    let v = tiling(sampler.address_v);
    let filter = match (sampler.minification, sampler.magnification, sampler.mipmap) {
        (TexelFilter::Nearest, TexelFilter::Nearest, MipmapFilter::None) => Some("nearest"),
        (TexelFilter::Linear, TexelFilter::Linear, MipmapFilter::None) => Some("linear"),
        (TexelFilter::Linear, TexelFilter::Linear, MipmapFilter::Linear) => Some("auto"),
        _ => None,
    };
    if u.is_none()
        || v.is_none()
        || filter.is_none()
        || sampler.address_w != TextureAddressMode::Repeat
    {
        ctx.warn_loss(
            "3mf.sampler",
            format!("texture {id}: 3MF cannot preserve the authored filter or addressing modes"),
        )?;
    }
    if sampler.name.is_some() || !sampler.metadata.is_empty() {
        ctx.warn_loss(
            "3mf.sampler_metadata",
            format!("texture {id}: 3MF omits the sampler name and metadata"),
        )?;
    }
    Ok(SamplerDef {
        u: u.unwrap_or("clamp"),
        v: v.unwrap_or("clamp"),
        filter: filter.unwrap_or("auto"),
    })
}
