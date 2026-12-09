//! Resolve glTF buffer views and image sources without bypassing the import resolver.
//! Buffer sidecars load on demand, while image projection honors `ImageLoadPolicy`
//! and shares repeated encoded data under the import's byte limits.

#[cfg(feature = "meshopt")]
mod meshopt;

use baozi_core::SharedBytes;
use std::borrow::Cow;
#[cfg(not(all(feature = "parallel", not(target_family = "wasm"))))]
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use std::sync::OnceLock as OnceCell;

use baozi_core::{Image, ImageData, MetadataMap, MetadataValue, NormalMapHandedness, Scene};
use baozi_import::util::alloc::{try_reserve, try_reserve_exact, try_reserve_map, try_reserve_set};
use baozi_import::{
    AssetHandle, AssetPath, ByteReservation, DecodeBudget, Diagnostic, DiagnosticSubject,
    ImageLoadPolicy, ImportContext, ImportError, ImportLimits, ImportMode, util::uri,
};

use crate::budget::DECODED_BYTES;
use crate::schema::{Document, item};
use crate::{GltfOptions, GltfStrictPreset, GltfStrictTolerances};

type Bytes = SharedBytes;
type UriData = (Bytes, Option<String>);

pub(crate) trait DecodeContext {
    fn mode(&self) -> ImportMode;
    fn strict_tolerances(&self) -> GltfStrictTolerances;
    fn check_cancelled(&self) -> Result<(), ImportError>;
    fn warn(&mut self, diagnostic: Diagnostic);
    fn reserve_decoded(&self, length: u64) -> Result<ByteReservation, ImportError>;
    fn load_buffer(&mut self, uri: &str, declared_length: usize) -> Result<Bytes, ImportError>;

    fn for_subject(&mut self, subject: DiagnosticSubject) -> SubjectContext<'_, Self>
    where
        Self: Sized,
    {
        SubjectContext {
            inner: self,
            subject,
        }
    }
}

pub(crate) struct SubjectContext<'a, C> {
    inner: &'a mut C,
    subject: DiagnosticSubject,
}

impl<C: DecodeContext> DecodeContext for SubjectContext<'_, C> {
    fn mode(&self) -> ImportMode {
        self.inner.mode()
    }

    fn strict_tolerances(&self) -> GltfStrictTolerances {
        self.inner.strict_tolerances()
    }

    fn check_cancelled(&self) -> Result<(), ImportError> {
        self.inner.check_cancelled()
    }

    fn warn(&mut self, diagnostic: Diagnostic) {
        self.inner.warn(diagnostic.with_subject(self.subject));
    }

    fn reserve_decoded(&self, length: u64) -> Result<ByteReservation, ImportError> {
        self.inner.reserve_decoded(length)
    }

    fn load_buffer(&mut self, uri: &str, declared_length: usize) -> Result<Bytes, ImportError> {
        self.inner.load_buffer(uri, declared_length)
    }
}

impl DecodeContext for ImportContext<'_> {
    fn mode(&self) -> ImportMode {
        self.mode()
    }

    fn strict_tolerances(&self) -> GltfStrictTolerances {
        self.option::<GltfOptions>()
            .and_then(|options| options.strict_tolerances)
            .or_else(|| self.option::<GltfStrictPreset>().copied().map(Into::into))
            .unwrap_or_default()
    }

    fn check_cancelled(&self) -> Result<(), ImportError> {
        self.check_cancelled()
    }

    fn warn(&mut self, diagnostic: Diagnostic) {
        self.warn(diagnostic);
    }

    fn reserve_decoded(&self, length: u64) -> Result<ByteReservation, ImportError> {
        self.reserve_bytes(DECODED_BYTES, length)
    }

    fn load_buffer(&mut self, uri: &str, declared_length: usize) -> Result<Bytes, ImportError> {
        let (bytes, path) = if is_data_uri(uri) {
            (read_data_uri(uri, self, UriKind::Buffer)?.0, None)
        } else {
            let (path, bytes) = read_external_uri(uri, self, UriKind::Buffer, None)?;
            (bytes, Some(path))
        };
        if bytes.len() < declared_length {
            let error = ImportError::invalid_data("external buffer is shorter than declared");
            return Err(match path {
                Some(path) => error.with_asset_path(path),
                None => error,
            });
        }
        Ok(bytes)
    }
}

pub(crate) struct ProjectedImages {
    pub(crate) ids: Vec<Option<u32>>,
    pub(crate) external_paths: Vec<Option<AssetPath>>,
}

pub(crate) struct Resources<'a> {
    pub(crate) buffers: Buffers<'a>,
    budget: DecodeBudget,
}

pub(crate) struct Buffers<'a> {
    doc: &'a Document,
    bin: Option<&'a [u8]>,
    external: Vec<OnceCell<Bytes>>,
    #[cfg(feature = "meshopt")]
    compressed: meshopt::Views,
}

impl<'a> Resources<'a> {
    pub(crate) fn new(
        doc: &'a Document,
        bin: Option<&'a [u8]>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        // Only URI-less buffer zero can use GLB BIN bytes. Chunk padding
        // does not extend the range of that buffer's addressable data.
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
            buffers: Buffers {
                doc,
                bin,
                external,
                #[cfg(feature = "meshopt")]
                compressed: meshopt::Views::new(doc, bin.is_some(), ctx)?,
            },
            budget: DecodeBudget::new(*ctx.limits(), ctx.budget()).with_resource(DECODED_BYTES),
        })
    }

    pub(crate) fn budget(&self) -> &DecodeBudget {
        &self.budget
    }

    pub(crate) fn view(
        &self,
        index: usize,
        ctx: &mut impl DecodeContext,
    ) -> Result<&[u8], ImportError> {
        self.buffers.view(index, ctx)
    }

    pub(crate) fn read_images(
        &self,
        scene: &mut Scene,
        thumbnail: Option<usize>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<ProjectedImages, ImportError> {
        let doc = self.buffers.doc;
        // Repeated embedded sources share both owned bytes and their charge.
        // Meshopt views use their own identity instead of the raw buffer range.
        let mut ranges = HashMap::<ImageView, Bytes>::new();
        let mut inline = HashMap::<&str, UriData>::new();
        let mut external = HashSet::new();
        let policy = ctx.image_load_policy();
        let selected_thumbnail = thumbnail.filter(|&source| {
            let image = &doc.images[source];
            policy != ImageLoadPolicy::Skip
                && (policy == ImageLoadPolicy::ExternalRefOnly
                    || image.buffer_view.is_some()
                    || image.uri.as_deref().is_some_and(is_data_uri))
        });
        let ids = crate::appearance::image_projection(scene, doc.images.len(), selected_thumbnail)?;
        let count = ids.iter().flatten().count();
        try_reserve(&mut scene.images, count, "glTF images")?;
        let mut external_paths = Vec::new();
        try_reserve(&mut external_paths, count, "glTF image paths")?;
        for (index, (image, id)) in doc.images.iter().zip(&ids).enumerate() {
            if id.is_none() {
                continue;
            }
            ctx.check_cancelled()?;
            let subject = DiagnosticSubject::Image { image_index: index };
            let (data, path) = match (&image.uri, image.buffer_view) {
                (None, Some(index)) => {
                    let view = item(&doc.buffer_views, index, "image buffer view")?;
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
                    let key = if self.buffers.compressed.get(index).is_some() {
                        ImageView::Meshopt(index)
                    } else {
                        key
                    };
                    let bytes = if let Some(bytes) = ranges.get(&key) {
                        bytes.clone()
                    } else {
                        self.budget.count_image_bytes(view.byte_length as u64)?;
                        try_reserve_map(&mut ranges, 1, "glTF image views")?;
                        let source = self.view(index, &mut ctx.for_subject(subject))?;
                        let charge = reserve_embedded(ctx, source.len() as u64)?;
                        let bytes = copy_image_view(source)?;
                        ranges.insert(key, bytes.clone());
                        charge.commit();
                        bytes
                    };
                    (
                        ImageData::Encoded {
                            bytes,
                            media_type: image.mime_type.clone(),
                            uri: None,
                        },
                        None,
                    )
                }
                (Some(uri), None) if is_data_uri(uri) => {
                    let (bytes, media_type) = if let Some(entry) = inline.get(uri.as_str()) {
                        entry.clone()
                    } else {
                        try_reserve_map(&mut inline, 1, "glTF image data URIs")?;
                        let entry =
                            read_data_uri(uri, ctx, UriKind::Image(&self.budget, &mut external))?;
                        inline.insert(uri, entry.clone());
                        entry
                    };
                    (
                        ImageData::Encoded {
                            bytes,
                            media_type: image.mime_type.clone().or(media_type),
                            uri: None,
                        },
                        None,
                    )
                }
                (Some(uri), None) => read_image_reference(
                    uri,
                    image.mime_type.clone(),
                    subject,
                    ctx,
                    &self.budget,
                    &mut external,
                )?,
                _ => {
                    return Err(ImportError::invalid_data(
                        "image must declare exactly one URI or buffer view",
                    ));
                }
            };
            let mut decoded = Image::new(data);
            decoded.name = image.name.clone();
            decoded.source_index = crate::provenance::index(index)?;
            decoded.metadata = doc.metadata(image.extras.as_deref(), image.extensions.as_ref())?;
            decoded.normal_handedness = take_normal_handedness(&mut decoded.metadata);
            if let Some(packet) = doc
                .xmp
                .resolve(image.extensions.as_ref(), &mut ctx.for_subject(subject))?
            {
                decoded.metadata.insert(crate::xmp::NAME.into(), packet);
            }
            scene.images.push(decoded);
            external_paths.push(path);
        }
        Ok(ProjectedImages {
            ids,
            external_paths,
        })
    }
}

fn take_normal_handedness(metadata: &mut MetadataMap) -> NormalMapHandedness {
    let Some(MetadataValue::Map(extras)) = metadata.get_mut("extras") else {
        return NormalMapHandedness::Unknown;
    };
    let key = "baoziNormalMapHandedness";
    let convention = match extras.get(key) {
        Some(MetadataValue::String(name)) if name == "opengl" => NormalMapHandedness::OpenGl,
        Some(MetadataValue::String(name)) if name == "directx" => NormalMapHandedness::DirectX,
        _ => return NormalMapHandedness::Unknown,
    };
    extras.remove(key);
    if extras.is_empty() {
        metadata.remove("extras");
    }
    convention
}

impl Buffers<'_> {
    pub(crate) fn document(&self) -> &Document {
        self.doc
    }

    pub(crate) fn view(
        &self,
        index: usize,
        ctx: &mut impl DecodeContext,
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

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(crate) fn resident_view_cost(&self, index: usize) -> Option<u64> {
        #[cfg(feature = "meshopt")]
        if let Some(view) = self.compressed.get(index) {
            return view.resident_cost(self);
        }
        self.is_resident(self.doc.buffer_views.get(index)?.buffer)
            .then_some(0)
    }

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    fn is_resident(&self, index: usize) -> bool {
        self.doc.buffers.get(index).is_some_and(|buffer| {
            if buffer.uri.is_some() {
                self.external[index].get().is_some()
            } else {
                index == 0 && self.bin.is_some()
            }
        })
    }

    fn buffer_slice(
        &self,
        index: usize,
        start: usize,
        length: usize,
        ctx: &mut impl DecodeContext,
    ) -> Result<&[u8], ImportError> {
        let buffer = item(&self.doc.buffers, index, "buffer")?;
        let range = buffer_range(start, length, buffer.byte_length)?;
        let bytes = if let Some(uri) = &buffer.uri {
            let cached = &self.external[index];
            match cached.get() {
                Some(bytes) => bytes.as_ref(),
                None => {
                    let bytes = ctx.load_buffer(uri, buffer.byte_length)?;
                    cached.get_or_init(|| bytes).as_ref()
                }
            }
        } else {
            self.bin.filter(|_| index == 0).ok_or_else(|| {
                ImportError::invalid_data("buffer has neither a URI nor a GLB BIN chunk")
            })?
        };
        bytes
            .get(range)
            .ok_or_else(|| ImportError::invalid_data("buffer view exceeds available bytes"))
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

fn copy_image_view(source: &[u8]) -> Result<Bytes, ImportError> {
    let mut bytes = Vec::new();
    try_reserve_exact(&mut bytes, source.len(), "glTF image buffer view")?;
    bytes.extend_from_slice(source);
    Ok(bytes.into())
}

pub(crate) fn is_data_uri(uri: &str) -> bool {
    uri.get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

enum UriKind<'a> {
    Buffer,
    Image(&'a DecodeBudget, &'a mut HashSet<(*const u8, usize)>),
}

impl UriKind<'_> {
    fn max_bytes(&self, ctx: &ImportContext<'_>) -> u64 {
        match self {
            Self::Buffer => ctx.limits().max_file_bytes,
            Self::Image(..) => ctx.limits().max_image_bytes,
        }
    }
}

fn read_image_reference(
    reference: &str,
    media_type: Option<String>,
    subject: DiagnosticSubject,
    ctx: &mut ImportContext<'_>,
    budget: &DecodeBudget,
    external: &mut HashSet<(*const u8, usize)>,
) -> Result<(ImageData, Option<AssetPath>), ImportError> {
    if ctx.image_load_policy() == ImageLoadPolicy::ExternalRefOnly {
        // Apply reference resolution policy without opening the sidecar.
        // This policy still retains data URIs and buffer-view images.
        let normalized = external_reference(reference, ctx, Some(subject))?;
        let path = ctx.resolve_reference(ctx.source_path(), &normalized)?;
        return Ok((
            ImageData::External {
                uri: path.as_str().to_owned(),
                media_type,
            },
            None,
        ));
    }
    match read_external_uri(
        reference,
        ctx,
        UriKind::Image(budget, external),
        Some(subject),
    ) {
        Ok((path, bytes)) => Ok((
            ImageData::Encoded {
                bytes,
                media_type,
                uri: Some(reference.to_owned()),
            },
            Some(path),
        )),
        Err(error) if ctx.mode() == ImportMode::Lenient && error.is_not_found() => {
            ctx.warn(Diagnostic::warning("missing-image", error.to_string()).with_subject(subject));
            Ok((
                ImageData::External {
                    uri: reference.to_owned(),
                    media_type,
                },
                None,
            ))
        }
        Err(error) => Err(error),
    }
}

fn read_data_uri(
    reference: &str,
    ctx: &mut ImportContext<'_>,
    kind: UriKind<'_>,
) -> Result<UriData, ImportError> {
    let maximum = kind.max_bytes(ctx);
    let data = uri::split_data_uri(reference)?;
    if matches!(kind, UriKind::Image(..)) {
        // Bound the scan of the encoded payload as well as the allocation for
        // decoded bytes. A single encoded byte can occupy three URI characters.
        let unescaped_maximum = if data.is_base64 {
            maximum.div_ceil(3).saturating_mul(4)
        } else {
            maximum
        };
        ImportLimits::check_bytes(
            "glTF encoded image data URI bytes",
            data.payload.len() as u64,
            unescaped_maximum.saturating_mul(3),
        )?;
    }
    let size = uri::data_uri_byte_len(&data)?;
    ImportLimits::check_bytes("glTF resource bytes", size, maximum)?;
    if let UriKind::Image(budget, _) = kind {
        budget.count_image_bytes(size)?;
    }
    let charge = reserve_embedded(ctx, size)?;
    let bytes = uri::decode_data_uri(&data, maximum, ctx.mode())?.into();
    charge.commit();
    let media = data
        .metadata
        .split(';')
        .next()
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    Ok((bytes, media))
}

fn read_external_uri(
    reference: &str,
    ctx: &mut ImportContext<'_>,
    kind: UriKind<'_>,
    subject: Option<DiagnosticSubject>,
) -> Result<(AssetPath, Bytes), ImportError> {
    let maximum = kind.max_bytes(ctx);
    let normalized = external_reference(reference, ctx, subject)?;
    let source = ctx.source_path().clone();
    let (path, bytes) = ctx.read_relative_checked(&source, &normalized, |handle, length| {
        ImportLimits::check_bytes("glTF resource bytes", length, maximum)?;
        if let UriKind::Image(budget, external) = &kind {
            // Credit an existing charge only for the same shared byte slice,
            // since distinct references can resolve to the same allocation.
            let counted = matches!(handle, AssetHandle::Bytes(bytes)
                if external.contains(&(bytes.as_ptr(), bytes.len())));
            if !counted {
                budget.check_image_bytes(length)?;
            }
        }
        Ok(())
    })?;
    if let UriKind::Image(budget, external) = kind {
        let identity = (bytes.as_ptr(), bytes.len());
        if !external.contains(&identity) {
            budget.count_image_bytes(bytes.len() as u64)?;
            try_reserve_set(external, 1, "glTF external image identities")?;
            external.insert(identity);
        }
    }
    Ok((path, bytes))
}

fn reserve_embedded(
    ctx: &ImportContext<'_>,
    length: u64,
) -> Result<baozi_import::ByteReservation, ImportError> {
    ImportLimits::check_bytes("embedded bytes", length, ctx.limits().max_file_bytes)?;
    ctx.reserve_bytes("total bytes", length)
}

pub(crate) fn external_reference<'a>(
    reference: &'a str,
    ctx: &mut ImportContext<'_>,
    subject: Option<DiagnosticSubject>,
) -> Result<Cow<'a, str>, ImportError> {
    let backslashes = reference.contains('\\');
    if backslashes {
        let message = "glTF URI uses backslashes";
        if let Some(subject) = subject.filter(|_| ctx.mode() == ImportMode::Lenient) {
            ctx.check_cancelled()?;
            ctx.warn(Diagnostic::warning("backslash-uri", message).with_subject(subject));
        } else {
            ctx.recover("backslash-uri", message, None)?;
        }
    }
    if ctx.source_path().is_uri() || AssetPath::new(reference).is_ok_and(|path| path.is_uri()) {
        return Ok(if backslashes {
            Cow::Owned(reference.replace('\\', "/"))
        } else {
            Cow::Borrowed(reference)
        });
    }
    uri::normalize_relative_uri(reference)
}
