use std::{borrow::Cow, collections::HashMap, sync::Arc};

use baozi_core::{Image, ImageData, ImageId, Scene};
use baozi_import::{
    AssetHandle, DecodeBudget, ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, IoError, try_reserve_exact, util::uri::normalize_relative_uri,
};

use crate::xml::Element;
use crate::{copy_text, invalid, push, reserve_map};

pub(crate) fn image_reference(image: Element<'_>) -> Option<&str> {
    let init = image.child("init_from")?;
    if init.child("hex").is_some() {
        return None;
    }
    let uri = init.child("ref").unwrap_or(init).text().trim();
    (!uri.is_empty()).then_some(uri)
}

pub(crate) fn normalize_image_reference<'a>(
    uri: &'a str,
    ctx: &ImportContext<'_>,
) -> Result<Cow<'a, str>, ImportError> {
    let scratch = uri
        .contains(['%', '\\'])
        .then(|| ctx.reserve_bytes("COLLADA image URI", (uri.len() as u64).saturating_mul(2)))
        .transpose()?;
    let local = normalize_relative_uri(uri)?;
    if ctx.source_path().is_uri() {
        if uri.contains('\\') {
            return Err(invalid("image URI uses a backslash"));
        }
        return Ok(Cow::Borrowed(uri));
    }
    if let Some(scratch) = scratch {
        scratch.commit();
    }
    Ok(local)
}

#[derive(Default)]
pub(super) struct Images {
    ids: HashMap<usize, Option<ImageId>>,
    external: HashMap<(*const u8, usize), ()>,
}

impl Images {
    pub(super) fn read(
        &mut self,
        element: Element<'_>,
        scene: &mut Scene,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<ImageId>, ImportError> {
        let key = element.index();
        if let Some(&id) = self.ids.get(&key) {
            return Ok(id);
        }
        let id = match self.decode(element, budget, ctx) {
            Ok(data) => {
                let mut image = Image::new(data);
                image.name = element
                    .attr("name")
                    .or_else(|| element.attr("id"))
                    .map(|name| copy_text(name, ctx))
                    .transpose()?;
                let id = ImageId::try_from(scene.images.len())
                    .map_err(|_| invalid("image ID exceeds u32"))?;
                push(&mut scene.images, image, ctx)?;
                Some(id)
            }
            Err(error)
                if ctx.mode() == ImportMode::Lenient
                    && (matches!(error.kind(), ImportErrorKind::InvalidData { .. })
                        || error.is_not_found()
                        || matches!(error.io_error(), Some(IoError::NoBackend))) =>
            {
                ctx.recover("collada.image", error.to_string(), None)?;
                None
            }
            Err(error) => return Err(error),
        };
        reserve_map(&mut self.ids, budget, "COLLADA image IDs")?;
        self.ids.insert(key, id);
        Ok(id)
    }

    fn decode(
        &mut self,
        element: Element<'_>,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<ImageData, ImportError> {
        if let Some(hex) = element
            .child("init_from")
            .and_then(|init| init.child("hex"))
            .or_else(|| element.child("data"))
        {
            let bytes = decode_hex(hex.text(), budget, ctx)?;
            let media_type = media_type(Some(&bytes), hex.attr("format"))
                .map(|media| copy_text(media, ctx))
                .transpose()?;
            return Ok(ImageData::Encoded {
                bytes,
                media_type,
                uri: None,
            });
        }
        let uri =
            image_reference(element).ok_or_else(|| invalid("image has no supported source"))?;
        let reference = normalize_image_reference(uri, ctx)?;
        if ctx.image_load_policy() == ImageLoadPolicy::ExternalRefOnly {
            let path = ctx.resolve_reference(ctx.source_path(), &reference)?;
            return Ok(ImageData::External {
                uri: copy_text(path.as_str(), ctx)?,
                media_type: media_type(None, path.extension())
                    .map(|media| copy_text(media, ctx))
                    .transpose()?,
            });
        }
        let origin = ctx.source_path().clone();
        let (path, bytes) = ctx.read_relative_checked(&origin, &reference, |handle, length| {
            if length == 0 {
                return Err(invalid("image sidecar is empty"));
            }
            if !matches!(handle, AssetHandle::Bytes(bytes) if self.external.contains_key(&identity(bytes))) {
                budget.check_image_bytes(length)?;
            }
            Ok(())
        })?;
        let key = identity(&bytes);
        if !self.external.contains_key(&key) {
            budget.count_image_bytes(bytes.len() as u64)?;
            reserve_map(&mut self.external, budget, "COLLADA external image bytes")?;
            self.external.insert(key, ());
        }
        let media_type = media_type(Some(&bytes), path.extension())
            .map(|media| copy_text(media, ctx))
            .transpose()?;
        Ok(ImageData::Encoded {
            bytes,
            media_type,
            uri: Some(copy_text(uri, ctx)?),
        })
    }
}

fn decode_hex(
    text: &str,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Arc<[u8]>, ImportError> {
    let mut digits = 0;
    for chunk in text.as_bytes().chunks(64 * 1024) {
        ctx.check_cancelled()?;
        for &byte in chunk {
            if byte.is_ascii_hexdigit() {
                digits += 1;
            } else if !byte.is_ascii_whitespace() {
                return Err(invalid(
                    "image hex data contains a non-hexadecimal character",
                ));
            }
        }
    }
    if digits == 0 || digits % 2 != 0 {
        return Err(invalid(
            "image hex data requires at least one complete byte",
        ));
    }
    let length = digits / 2;
    ImportLimits::check_bytes("embedded bytes", length as u64, ctx.limits().max_file_bytes)?;
    budget.check_image_bytes(length as u64)?;
    let reservation = ctx.reserve_bytes("COLLADA encoded image bytes", length as u64)?;
    let _scratch = ctx.reserve_bytes("COLLADA image decoding", length as u64)?;
    let mut bytes = Vec::new();
    try_reserve_exact(&mut bytes, length, "COLLADA image hex payload")?;
    let mut high = None;
    for chunk in text.as_bytes().chunks(64 * 1024) {
        ctx.check_cancelled()?;
        for digit in chunk.iter().filter_map(|&byte| (byte as char).to_digit(16)) {
            if let Some(high) = high.take() {
                bytes.push(high | digit as u8);
            } else {
                high = Some((digit as u8) << 4);
            }
        }
    }
    let bytes = Arc::from(bytes);
    budget.count_image_bytes(length as u64)?;
    reservation.commit();
    Ok(bytes)
}

fn identity(bytes: &[u8]) -> (*const u8, usize) {
    (bytes.as_ptr(), bytes.len())
}

fn media_type(bytes: Option<&[u8]>, format: Option<&str>) -> Option<&'static str> {
    if let Some(bytes) = bytes {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some("image/png");
        }
        if bytes.starts_with(b"\xff\xd8\xff") {
            return Some("image/jpeg");
        }
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            return Some("image/webp");
        }
    }
    let format = format?;
    [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("jpeg", "image/jpeg"),
        ("tga", "image/x-tga"),
        ("webp", "image/webp"),
        ("bmp", "image/bmp"),
        ("gif", "image/gif"),
        ("tif", "image/tiff"),
        ("tiff", "image/tiff"),
    ]
    .into_iter()
    .find_map(|(extension, media)| extension.eq_ignore_ascii_case(format).then_some(media))
}
