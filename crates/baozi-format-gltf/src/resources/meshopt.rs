use std::collections::HashMap;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
use std::sync::{Mutex, PoisonError};

use baozi_import::{ImportContext, ImportError, ImportErrorKind};
use serde::Deserialize;

use crate::{
    budget::decoded_array,
    integer,
    meshopt::{self as codec, Filter, Mode},
    schema::{Document, extension, item},
};

use super::{Buffers, DecodeContext, OnceCell, buffer_range};

const NAME: &str = "EXT_meshopt_compression";

#[derive(Deserialize)]
struct Fallback {
    #[serde(default)]
    fallback: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compression {
    #[serde(deserialize_with = "integer::deserialize")]
    buffer: usize,
    #[serde(default, deserialize_with = "integer::optional")]
    byte_offset: Option<usize>,
    #[serde(deserialize_with = "integer::deserialize")]
    byte_length: usize,
    #[serde(deserialize_with = "integer::deserialize")]
    byte_stride: usize,
    #[serde(deserialize_with = "integer::deserialize")]
    count: usize,
    mode: Mode,
    filter: Option<Filter>,
}

#[derive(Default)]
pub(super) struct Views(HashMap<usize, CompressedView>);

impl Views {
    pub(super) fn new(
        doc: &Document,
        has_bin: bool,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut tagged = Vec::new();
        baozi_import::util::alloc::try_reserve(
            &mut tagged,
            doc.buffers.len(),
            "glTF meshopt buffer roles",
        )?;
        for buffer in &doc.buffers {
            ctx.check_cancelled()?;
            let fallback: Option<Fallback> = extension(buffer.extensions.as_ref(), NAME)?;
            tagged.push(fallback.is_some_and(|value| value.fallback));
        }
        let required = doc
            .extensions_required
            .iter()
            .flatten()
            .any(|name| name == NAME);
        let mut result = Self::default();
        for (index, view) in doc.buffer_views.iter().enumerate() {
            ctx.check_cancelled()?;
            let Some(compression) = extension::<Compression>(view.extensions.as_ref(), NAME)?
            else {
                if tagged.get(view.buffer) == Some(&true) {
                    return Err(invalid(
                        "an uncompressed bufferView references a fallback buffer",
                    ));
                }
                continue;
            };
            let fallback = item(&doc.buffers, view.buffer, "meshopt fallback buffer")?;
            buffer_range(
                view.byte_offset.unwrap_or(0),
                view.byte_length,
                fallback.byte_length,
            )?;
            if !required && fallback.uri.is_none() && !(view.buffer == 0 && has_bin) {
                return Err(invalid("a placeholder buffer requires extensionsRequired"));
            }
            let source = item(
                &doc.buffers,
                compression.buffer,
                "meshopt compressed buffer",
            )?;
            if tagged[compression.buffer] || compression.byte_length == 0 {
                return Err(invalid("compressed data is empty or in a fallback buffer"));
            }
            if source.uri.is_none() && !(compression.buffer == 0 && has_bin) {
                return Err(invalid(
                    "compressed buffer has neither a URI nor a GLB BIN chunk",
                ));
            }
            buffer_range(
                compression.byte_offset.unwrap_or(0),
                compression.byte_length,
                source.byte_length,
            )?;
            let filter = compression.filter.unwrap_or(Filter::None);
            codec::validate_layout(
                compression.count,
                compression.byte_stride,
                compression.mode,
                filter,
            )?;
            if compression.count.checked_mul(compression.byte_stride) != Some(view.byte_length)
                || view
                    .byte_stride
                    .is_some_and(|stride| stride != compression.byte_stride)
            {
                return Err(invalid("compressed layout disagrees with its bufferView"));
            }
            result
                .0
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "glTF meshopt views",
                    additional: 1,
                })?;
            result.0.insert(
                index,
                CompressedView {
                    compression,
                    length: view.byte_length,
                    decoded: OnceCell::new(),
                    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
                    decode_lock: Mutex::new(()),
                },
            );
        }
        Ok(result)
    }

    pub(super) fn get(&self, index: usize) -> Option<&CompressedView> {
        self.0.get(&index)
    }
}

impl Buffers<'_> {
    pub(crate) fn is_quaternion_filtered(&self, index: usize) -> bool {
        self.compressed
            .get(index)
            .is_some_and(|view| view.compression.filter == Some(Filter::Quaternion))
    }
}

pub(super) struct CompressedView {
    compression: Compression,
    length: usize,
    decoded: OnceCell<Vec<u8>>,
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    decode_lock: Mutex<()>,
}

impl CompressedView {
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub(super) fn resident_cost(&self, buffers: &Buffers<'_>) -> Option<u64> {
        if self.decoded.get().is_some() {
            Some(0)
        } else {
            buffers
                .is_resident(self.compression.buffer)
                .then_some(self.length as u64)
        }
    }

    pub(super) fn read(
        &self,
        buffers: &Buffers<'_>,
        ctx: &mut impl DecodeContext,
    ) -> Result<&[u8], ImportError> {
        if let Some(decoded) = self.decoded.get() {
            return Ok(decoded);
        }
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        let _decode_lock = self
            .decode_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
        if let Some(decoded) = self.decoded.get() {
            return Ok(decoded);
        }
        let compression = &self.compression;
        let charge = ctx.reserve_decoded(self.length as u64)?;
        ctx.check_cancelled()?;
        let source = buffers.buffer_slice(
            compression.buffer,
            compression.byte_offset.unwrap_or(0),
            compression.byte_length,
            ctx,
        )?;
        let filter = compression.filter.unwrap_or(Filter::None);
        codec::check_stream(
            source,
            compression.count,
            compression.byte_stride,
            compression.mode,
            filter,
        )?;
        let mut decoded = decoded_array(self.length, "glTF meshopt buffer view")?;
        decoded.resize(self.length, 0);
        codec::decode_with_cancel(
            source,
            &mut decoded,
            compression.count,
            compression.byte_stride,
            compression.mode,
            filter,
            || ctx.check_cancelled(),
        )?;
        ctx.check_cancelled()?;
        let decoded = self.decoded.get_or_init(|| decoded);
        charge.commit();
        Ok(decoded)
    }
}

fn invalid(message: &str) -> ImportError {
    ImportError::invalid_data(format!("{NAME}: {message}"))
}
