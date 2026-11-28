#[cfg(feature = "meshopt")]
mod meshopt;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use baozi_core::{Image, ImageData, Scene};
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportMode, try_reserve,
    util::uri,
};
use base64::Engine;
use base64::engine::general_purpose;

use crate::budget::DecodeBudget;
use crate::schema::{Document, item, metadata};

type Bytes = Arc<[u8]>;
type UriData = (Bytes, Option<String>);

pub(crate) struct Resources<'a> {
    doc: &'a Document,
    bin: Option<&'a [u8]>,
    external: Vec<OnceCell<Bytes>>,
    budget: DecodeBudget,
    #[cfg(feature = "meshopt")]
    compressed: meshopt::Views,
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
        Ok(Self {
            doc,
            bin,
            external,
            budget: DecodeBudget::new(*ctx.limits()),
            #[cfg(feature = "meshopt")]
            compressed: meshopt::Views::new(doc, bin.is_some(), ctx)?,
        })
    }

    pub(crate) fn budget(&self) -> &DecodeBudget {
        &self.budget
    }

    pub(crate) fn view(
        &self,
        index: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<&[u8], ImportError> {
        let view = item(&self.doc.buffer_views, index, "buffer view")?;
        #[cfg(feature = "meshopt")]
        if let Some(view) = self.compressed.get(index) {
            return view.read(self, ctx);
        }
        self.buffer_slice(
            view.buffer,
            view.byte_offset.unwrap_or(0),
            view.byte_length,
            ctx,
        )
    }

    pub(crate) fn has_view_backing(&self, index: usize) -> bool {
        #[cfg(feature = "meshopt")]
        if self.compressed.get(index).is_some() {
            return true;
        }
        let Some(view) = self.doc.buffer_views.get(index) else {
            return false;
        };
        self.doc.buffers.get(view.buffer).is_some_and(|buffer| {
            (buffer.uri.is_some() || (view.buffer == 0 && self.bin.is_some()))
                && buffer_range(
                    view.byte_offset.unwrap_or(0),
                    view.byte_length,
                    buffer.byte_length,
                )
                .is_ok()
        })
    }

    fn buffer_slice(
        &self,
        index: usize,
        start: usize,
        length: usize,
        ctx: &mut ImportContext<'_>,
    ) -> Result<&[u8], ImportError> {
        let buffer = item(&self.doc.buffers, index, "buffer")?;
        let range = buffer_range(start, length, buffer.byte_length)?;
        let bytes = if let Some(uri) = &buffer.uri {
            let cached = &self.external[index];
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
            self.bin.filter(|_| index == 0).ok_or_else(|| {
                ImportError::invalid_data("buffer has neither a URI nor a GLB BIN chunk")
            })?
        };
        bytes
            .get(range)
            .ok_or_else(|| ImportError::invalid_data("buffer view exceeds available bytes"))
    }

    pub(crate) fn read_images(
        &self,
        scene: &mut Scene,
        thumbnail: Option<usize>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let mut ranges = HashMap::<ImageView, Bytes>::new();
        let mut inline = HashMap::<&str, UriData>::new();
        let mut budget = ImageBudget::default();
        let embedded = thumbnail.filter(|&source| {
            let image = &self.doc.images[source];
            image.buffer_view.is_some() || image.uri.as_deref().is_some_and(is_data_uri)
        });
        let selected = crate::appearance::image_projection(scene, self.doc.images.len(), embedded)?;
        #[cfg(feature = "vrm")]
        if let Some(source) = thumbnail.filter(|&source| selected[source]) {
            let id = selected[..source].iter().filter(|&&keep| keep).count();
            crate::vrm::project_thumbnail_image(scene, source, id, &self.budget)?;
        }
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
                    let key = ImageView::Raw(
                        view.buffer,
                        view.byte_offset.unwrap_or_default(),
                        view.byte_length,
                    );
                    #[cfg(feature = "meshopt")]
                    let key = if self.compressed.get(index).is_some() {
                        ImageView::Meshopt(index)
                    } else {
                        key
                    };
                    let bytes = if let Some(bytes) = ranges.get(&key) {
                        bytes.clone()
                    } else {
                        budget.charge(view.byte_length as u64, ctx)?;
                        let source = self.view(index, ctx)?;
                        ctx.charge_embedded_bytes(source.len() as u64)?;
                        let bytes = copy_image_view(source)?;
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
                            read_uri(uri, ctx, UriKind::Image(&mut budget)).inspect(|entry| {
                                inline.insert(uri, entry.clone());
                            })
                        }
                    } else {
                        read_uri(uri, ctx, UriKind::Image(&mut budget))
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
            let mut decoded = Image::new(data);
            decoded.name = image.name.clone();
            decoded.metadata = metadata(image.extras.as_deref(), image.extensions.as_ref())?;
            scene.images.push(decoded);
        }
        Ok(())
    }
}

pub(crate) fn buffer_range(
    start: usize,
    length: usize,
    buffer_length: usize,
) -> Result<Range<usize>, ImportError> {
    start
        .checked_add(length)
        .filter(|&end| end <= buffer_length)
        .map(|end| start..end)
        .ok_or_else(|| ImportError::invalid_data("buffer view exceeds declared buffer length"))
}

#[derive(PartialEq, Eq, Hash)]
enum ImageView {
    Raw(usize, usize, usize),
    #[cfg(feature = "meshopt")]
    Meshopt(usize),
}

#[derive(Default)]
struct ImageBudget {
    bytes: u64,
    external: HashSet<(*const u8, usize)>,
}

impl ImageBudget {
    fn charge(&mut self, length: u64, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
        let bytes = self
            .bytes
            .checked_add(length)
            .ok_or_else(|| ImportError::invalid_data("image byte count overflow"))?;
        ctx.limits().check_image_bytes(bytes)?;
        self.bytes = bytes;
        Ok(())
    }

    fn charge_external(
        &mut self,
        bytes: &Bytes,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let identity = (bytes.as_ptr(), bytes.len());
        if !self.external.contains(&identity) {
            self.charge(bytes.len() as u64, ctx)?;
            self.external
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "glTF external image identities",
                    additional: 1,
                })?;
            self.external.insert(identity);
        }
        Ok(())
    }
}

fn copy_image_view(source: &[u8]) -> Result<Bytes, ImportError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(source.len())
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "glTF image buffer view",
            additional: source.len(),
        })?;
    bytes.extend_from_slice(source);
    Ok(bytes.into())
}

fn missing_external(error: &ImportError) -> bool {
    matches!(error.io_error(), Some(baozi_import::IoError::Io(source)) if source.kind() == std::io::ErrorKind::NotFound)
}

fn is_data_uri(uri: &str) -> bool {
    uri.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

enum UriKind<'a> {
    Buffer,
    Image(&'a mut ImageBudget),
}

fn read_uri(
    reference: &str,
    ctx: &mut ImportContext<'_>,
    kind: UriKind<'_>,
) -> Result<UriData, ImportError> {
    let maximum = match kind {
        UriKind::Buffer => ctx.limits().max_file_bytes,
        UriKind::Image(_) => ctx.limits().max_image_bytes,
    };
    if is_data_uri(reference) {
        let data = uri::split_data_uri(reference)?;
        if matches!(kind, UriKind::Image(_)) {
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
        let size = data_uri_byte_len(&data)?;
        check_size(size, maximum)?;
        if let UriKind::Image(budget) = kind {
            budget.charge(size, ctx)?;
        }
        ctx.charge_embedded_bytes(size)?;
        let payload = uri::percent_decode(data.payload)?;
        let bytes: Bytes = if data.is_base64 {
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
            payload.as_ref().into()
        };
        debug_assert_eq!(bytes.len() as u64, size);
        let media = data
            .metadata
            .split(';')
            .next()
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        Ok((bytes, media))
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
        let (_, bytes) = ctx.read_relative(&source, &normalized)?;
        check_size(bytes.len() as u64, maximum)?;
        if let UriKind::Image(budget) = kind {
            budget.charge_external(&bytes, ctx)?;
        }
        Ok((bytes, None))
    }
}

fn data_uri_byte_len(data: &uri::DataUri<'_>) -> Result<u64, ImportError> {
    let mut payload = data.payload;
    if data.is_base64 {
        for _ in 0..2 {
            payload = payload
                .strip_suffix('=')
                .or_else(|| payload.strip_suffix("%3D"))
                .or_else(|| payload.strip_suffix("%3d"))
                .unwrap_or(payload);
        }
    }
    let mut escapes = 0;
    for tail in payload.split('%').skip(1) {
        let digits = tail.as_bytes().get(..2);
        if !digits.is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit)) {
            return Err(ImportError::invalid_data("invalid percent escape in URI"));
        }
        escapes += 1;
    }
    let unescaped = (payload.len() - 2 * escapes) as u64;
    Ok(if data.is_base64 {
        unescaped - unescaped.div_ceil(4)
    } else {
        unescaped
    })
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
