use std::cell::OnceCell;
use std::collections::HashMap;
use std::sync::Arc;

use baozi_core::{Image, ImageData, Scene};
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportMode, try_reserve,
    util::uri,
};
use base64::Engine;
use base64::engine::general_purpose;

use crate::schema::{Document, item, metadata};

type Bytes = Arc<[u8]>;
type UriData = (Bytes, Option<String>);

pub(crate) struct Resources<'a> {
    doc: &'a Document,
    bin: Option<&'a [u8]>,
    external: Vec<OnceCell<Bytes>>,
}

impl<'a> Resources<'a> {
    pub(crate) fn new(
        doc: &'a Document,
        bin: Option<&'a [u8]>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        if let Some((bin, buffer)) = bin.zip(doc.buffers.first().filter(|row| row.uri.is_none())) {
            if bin.len() < buffer.byte_length {
                return Err(ImportError::invalid_data(
                    "GLB BIN chunk is shorter than the declared buffer length",
                ));
            }
            if bin.len() - buffer.byte_length > 3 {
                let message = "GLB BIN chunk has more than three padding bytes";
                if ctx.mode() == ImportMode::Strict {
                    return Err(ImportError::invalid_data(message));
                }
                ctx.warn(Diagnostic::warning("gltf-bin-padding", message));
            }
        }
        let mut external = Vec::new();
        try_reserve(&mut external, doc.buffers.len(), "glTF buffers")?;
        external.resize_with(doc.buffers.len(), OnceCell::new);
        Ok(Self { doc, bin, external })
    }

    pub(crate) fn view(
        &self,
        index: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<&[u8], ImportError> {
        let view = item(&self.doc.buffer_views, index, "buffer view")?;
        let buffer = item(&self.doc.buffers, view.buffer, "buffer")?;
        let start = view.byte_offset.unwrap_or(0);
        let end = start
            .checked_add(view.byte_length)
            .filter(|&end| end <= buffer.byte_length)
            .ok_or_else(|| {
                ImportError::invalid_data("buffer view exceeds declared buffer length")
            })?;
        let bytes = if let Some(uri) = &buffer.uri {
            let cached = &self.external[view.buffer];
            if cached.get().is_none() {
                let (bytes, _) = read_uri(uri, ctx, UriKind::Buffer)?;
                if bytes.len() < buffer.byte_length {
                    return Err(ImportError::invalid_data(
                        "external buffer is shorter than declared",
                    ));
                }
                let _ = cached.set(bytes);
            }
            cached
                .get()
                .expect("external buffer was initialized")
                .as_ref()
        } else {
            self.bin.filter(|_| view.buffer == 0).ok_or_else(|| {
                ImportError::invalid_data("buffer has neither a URI nor a GLB BIN chunk")
            })?
        };
        bytes
            .get(start..end)
            .ok_or_else(|| ImportError::invalid_data("buffer view exceeds available bytes"))
    }

    pub(crate) fn read_images(
        &self,
        scene: &mut Scene,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let mut ranges = HashMap::<(usize, usize, usize), Bytes>::new();
        let mut inline = HashMap::<&str, UriData>::new();
        let mut copied_view_bytes = 0u64;
        let selected = crate::appearance::image_projection(scene, self.doc.images.len())?;
        try_reserve(
            &mut scene.images,
            selected.iter().filter(|&&keep| keep).count(),
            "glTF images",
        )?;
        for (image, keep) in self.doc.images.iter().zip(selected) {
            if !keep {
                continue;
            }
            ctx.check_cancelled()?;
            let data = match (&image.uri, image.buffer_view) {
                (None, Some(index)) => {
                    let view = item(&self.doc.buffer_views, index, "image buffer view")?;
                    ctx.limits().check_image_bytes(view.byte_length as u64)?;
                    if view.byte_stride.is_some() {
                        return Err(ImportError::invalid_data(
                            "image buffer view may not have a stride",
                        ));
                    }
                    if image.mime_type.is_none() && ctx.mode() == ImportMode::Strict {
                        return Err(ImportError::invalid_data(
                            "buffer view image is missing its MIME type",
                        ));
                    }
                    let key = (
                        view.buffer,
                        view.byte_offset.unwrap_or_default(),
                        view.byte_length,
                    );
                    let bytes = if let Some(bytes) = ranges.get(&key) {
                        bytes.clone()
                    } else {
                        let source = self.view(index, ctx)?;
                        let bytes = copy_image_view(
                            source,
                            &mut copied_view_bytes,
                            ctx.limits().max_total_bytes,
                        )?;
                        ranges.insert(key, bytes.clone());
                        bytes
                    };
                    ImageData::Encoded {
                        bytes,
                        media_type: image.mime_type.clone(),
                        uri: None,
                    }
                }
                (Some(uri), None) => {
                    let read = if is_data_uri(uri) {
                        if let Some(entry) = inline.get(uri.as_str()) {
                            Ok(entry.clone())
                        } else {
                            read_uri(uri, ctx, UriKind::Image).inspect(|entry| {
                                inline.insert(uri, entry.clone());
                            })
                        }
                    } else {
                        read_uri(uri, ctx, UriKind::Image)
                    };
                    match read {
                        Ok((bytes, media_type)) => ImageData::Encoded {
                            bytes,
                            media_type: image.mime_type.clone().or(media_type),
                            uri: (!is_data_uri(uri)).then(|| uri.clone()),
                        },
                        Err(error)
                            if ctx.mode() == ImportMode::Lenient && missing_external(&error) =>
                        {
                            ctx.warn(Diagnostic::warning("missing-image", error.to_string()));
                            ImageData::External {
                                uri: uri.clone(),
                                media_type: image.mime_type.clone(),
                            }
                        }
                        Err(error) => return Err(error),
                    }
                }
                _ => {
                    return Err(ImportError::invalid_data(
                        "image must declare exactly one URI or buffer view",
                    ));
                }
            };
            scene.images.push(Image {
                name: image.name.clone(),
                data,
                metadata: metadata(image.extras.as_deref(), image.extensions.as_ref())?,
            });
        }
        Ok(())
    }
}

fn copy_image_view(source: &[u8], copied: &mut u64, maximum: u64) -> Result<Bytes, ImportError> {
    let actual = copied
        .checked_add(source.len() as u64)
        .ok_or_else(|| ImportError::invalid_data("image buffer view byte count overflow"))?;
    if actual > maximum {
        return Err(ImportErrorKind::LimitExceeded {
            resource: "glTF image buffer view bytes",
            maximum,
            actual,
        }
        .into());
    }
    *copied = actual;
    Ok(source.into())
}

fn missing_external(error: &ImportError) -> bool {
    matches!(error.io_error(), Some(baozi_import::IoError::Io(source)) if source.kind() == std::io::ErrorKind::NotFound)
}

fn is_data_uri(uri: &str) -> bool {
    uri.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

enum UriKind {
    Buffer,
    Image,
}

fn read_uri(
    reference: &str,
    ctx: &mut ImportContext<'_>,
    kind: UriKind,
) -> Result<UriData, ImportError> {
    let maximum = match kind {
        UriKind::Buffer => ctx.limits().max_file_bytes,
        UriKind::Image => ctx.limits().max_image_bytes,
    };
    let (bytes, media_type): UriData = if is_data_uri(reference) {
        let data = uri::split_data_uri(reference)?;
        if matches!(kind, UriKind::Image) {
            let unescaped_maximum = if data.is_base64 {
                maximum.div_ceil(3).saturating_mul(4)
            } else {
                maximum
            };
            let encoded_maximum = unescaped_maximum.saturating_mul(3);
            if data.payload.len() as u64 > encoded_maximum {
                return Err(ImportErrorKind::LimitExceeded {
                    resource: "glTF encoded image data URI bytes",
                    maximum: encoded_maximum,
                    actual: data.payload.len() as u64,
                }
                .into());
            }
        }
        let payload = uri::percent_decode(data.payload)?;
        let bytes = if data.is_base64 {
            let trimmed = payload
                .strip_suffix(b"==")
                .or_else(|| payload.strip_suffix(b"="))
                .unwrap_or(&payload);
            let size = (trimmed.len() as u64).saturating_mul(3) / 4;
            check_size(size, maximum)?;
            ctx.charge_embedded_bytes(size)?;
            let decoded = general_purpose::STANDARD
                .decode(&payload)
                .or_else(|error| {
                    if ctx.mode() == ImportMode::Lenient {
                        general_purpose::STANDARD_NO_PAD.decode(&payload)
                    } else {
                        Err(error)
                    }
                })
                .map_err(|error| {
                    ImportError::invalid_data(format!("invalid base64 data URI: {error}"))
                })?;
            decoded.into()
        } else {
            check_size(payload.len() as u64, maximum)?;
            ctx.charge_embedded_bytes(payload.len() as u64)?;
            payload.as_ref().into()
        };
        let media = data
            .metadata
            .split(';')
            .next()
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        (bytes, media)
    } else {
        if reference.contains('\\') {
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data("glTF URI uses backslashes"));
            }
            ctx.warn(Diagnostic::warning(
                "backslash-uri",
                "normalized backslashes in glTF URI",
            ));
        }
        let path = AssetPath::new(reference);
        let normalized = if path.is_ok_and(|path| path.is_uri()) {
            std::borrow::Cow::Borrowed(reference)
        } else {
            uri::normalize_relative_uri(reference)?
        };
        let source = ctx.source_path().clone();
        (ctx.read_relative(&source, &normalized)?.1, None)
    };
    check_size(bytes.len() as u64, maximum)?;
    Ok((bytes, media_type))
}

fn check_size(length: u64, maximum: u64) -> Result<(), ImportError> {
    if length <= maximum {
        Ok(())
    } else {
        Err(ImportErrorKind::LimitExceeded {
            resource: "glTF resource bytes",
            maximum,
            actual: length,
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::{Engine, ImportErrorKind, copy_image_view, general_purpose};

    #[test]
    fn distinct_image_copies_have_an_aggregate_limit() {
        let pixel = general_purpose::STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGMwqXgIAAJxAY7F4bg7AAAAAElFTkSuQmCC")
            .unwrap();
        let second_offset = pixel.len().next_multiple_of(4);
        let mut bin = pixel.clone();
        bin.resize(second_offset, 0);
        bin.extend_from_slice(&pixel);
        let first = &bin[..pixel.len()];
        let second = &bin[second_offset..];
        let total = (first.len() + second.len()) as u64;
        let maximum = total - 1;
        let mut copied = 0;
        assert_eq!(
            copy_image_view(first, &mut copied, maximum)
                .unwrap()
                .as_ref(),
            first
        );
        let error = copy_image_view(second, &mut copied, maximum).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "glTF image buffer view bytes",
                maximum: limit,
                actual,
            } if (*limit, *actual) == (maximum, total)
        ));
        assert_eq!(copied, first.len() as u64);
        assert_eq!(
            copy_image_view(second, &mut copied, total)
                .unwrap()
                .as_ref(),
            second
        );
    }
}
