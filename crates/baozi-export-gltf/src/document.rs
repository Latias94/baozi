use std::io::Write;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

#[cfg(feature = "meshopt")]
use super::INDEX_BUFFER;
use super::{
    Builder, CHECK_ROWS, COPY_CHUNK_BYTES, GltfBufferLayout, VERTEX_BUFFER, glb_allocation, invalid,
};
use baozi_export::{ExportContext, ExportError};

impl Builder<'_, '_> {
    pub(super) fn view(&mut self, bytes: &[u8], target: Option<u32>) -> Result<usize, ExportError> {
        self.copy_view(bytes, target, None)
    }

    fn copy_view(
        &mut self,
        bytes: &[u8],
        target: Option<u32>,
        stride: Option<usize>,
    ) -> Result<usize, ExportError> {
        self.write_view(bytes.len(), target, stride, |output, ctx| {
            for chunk in bytes.chunks(COPY_CHUNK_BYTES) {
                ctx.check_cancelled()?;
                output.extend_from_slice(chunk);
            }
            Ok(())
        })
    }

    pub(super) fn write_view(
        &mut self,
        len: usize,
        target: Option<u32>,
        stride: Option<usize>,
        encode: impl FnOnce(&mut Vec<u8>, &ExportContext<'_>) -> Result<(), ExportError>,
    ) -> Result<usize, ExportError> {
        let previous_len = self.bin.len();
        let offset = self.reserve_bin(len)?;
        if let Err(error) = encode(&mut self.bin, self.ctx) {
            self.bin.truncate(previous_len);
            return Err(error);
        }
        debug_assert_eq!(offset + len, self.bin.len());
        let index = self.views.len();
        self.views.push(buffer_view(0, offset, len, target, stride));
        Ok(index)
    }

    pub(super) fn reserve_bin(&mut self, len: usize) -> Result<usize, ExportError> {
        self.ctx.check_cancelled()?;
        let offset = aligned(self.bin.len())?;
        let end = offset
            .checked_add(len)
            .filter(|&end| u32::try_from(end).is_ok())
            .ok_or_else(|| invalid("glTF buffer exceeds the 32-bit byte range"))?;
        self.bin
            .try_reserve(end - self.bin.len())
            .map_err(|error| invalid(format!("could not reserve glTF buffer: {error}")))?;
        self.bin.resize(offset, 0);
        Ok(offset)
    }

    pub(super) fn accessor(&mut self, value: Value) -> usize {
        let index = self.accessors.len();
        self.accessors.push(value);
        index
    }

    pub(super) fn f32_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
    ) -> Result<Value, ExportError> {
        if cfg!(target_endian = "little") {
            let width = size_of::<[f32; N]>();
            let stride = vertex_stride(target, width)?;
            let view = self.copy_view(bytemuck::cast_slice(rows.as_flattened()), target, stride)?;
            #[cfg(feature = "meshopt")]
            self.compress_attributes(view, rows.len(), width)?;
            Ok(accessor_value(view, rows.len(), kind, 5126, false))
        } else {
            self.rows(rows.as_flattened(), N, kind, 5126, target, f32::to_le_bytes)
        }
    }

    pub(super) fn rows<T: Copy, const SIZE: usize>(
        &mut self,
        values: &[T],
        lanes: usize,
        kind: &str,
        component: u32,
        target: Option<u32>,
        to_bytes: impl Fn(T) -> [u8; SIZE],
    ) -> Result<Value, ExportError> {
        let width = lanes * SIZE;
        let stride = if target == Some(VERTEX_BUFFER) {
            aligned(width)?
        } else {
            width
        };
        let vertex_stride = vertex_stride(target, stride)?;
        let count = values.len() / lanes;
        let length = count
            .checked_mul(stride)
            .ok_or_else(|| invalid("glTF accessor byte length overflow"))?;
        let view = self.write_view(length, target, vertex_stride, |bin, ctx| {
            for chunk in values.chunks(lanes * CHECK_ROWS) {
                ctx.check_cancelled()?;
                for row in chunk.chunks_exact(lanes) {
                    for &value in row {
                        bin.extend_from_slice(&to_bytes(value));
                    }
                    bin.resize(bin.len() + stride - width, 0);
                }
            }
            Ok(())
        })?;
        #[cfg(feature = "meshopt")]
        if target != Some(INDEX_BUFFER) {
            self.compress_attributes(view, count, stride)?;
        }
        Ok(accessor_value(view, count, kind, component, false))
    }

    pub(super) fn finish(
        mut self,
        glb: bool,
        storage: GltfBufferLayout,
    ) -> Result<Document, ExportError> {
        self.ctx.check_cancelled()?;
        let accessors = std::mem::take(&mut self.accessors);
        self.array("accessors", accessors);
        let views = std::mem::take(&mut self.views);
        self.array("bufferViews", views);
        let used = std::mem::take(&mut self.used);
        self.array(
            "extensionsUsed",
            used.into_iter()
                .map(|name| Value::String(name.into_owned()))
                .collect(),
        );
        let required = std::mem::take(&mut self.required);
        self.array(
            "extensionsRequired",
            required
                .into_iter()
                .map(|name| Value::String(name.into_owned()))
                .collect(),
        );
        let mut bin = std::mem::take(&mut self.bin);
        if !bin.is_empty() {
            let mut buffer = json!({"byteLength": bin.len()});
            if !glb {
                let separate = match storage {
                    GltfBufferLayout::Auto => self.ctx.supports_sidecars(),
                    GltfBufferLayout::Separate => true,
                    GltfBufferLayout::Embedded => false,
                };
                if separate {
                    let stem = self.ctx.sidecar_stem().to_owned();
                    let name = self.ctx.reserve_sidecar_name(&stem, "bin");
                    self.ctx.stage_sidecar(&name, || std::mem::take(&mut bin))?;
                    buffer["uri"] = Value::from(name);
                } else {
                    let mut uri = String::from("data:application/octet-stream;base64,");
                    STANDARD.encode_string(&bin, &mut uri);
                    bin = Vec::new();
                    buffer["uri"] = Value::String(uri);
                }
            }
            let buffers = vec![buffer];
            #[cfg(feature = "meshopt")]
            let buffers = self.with_fallback(buffers);
            self.array("buffers", buffers);
        }
        self.ctx.check_cancelled()?;
        Ok(Document {
            root: self.root,
            bin,
        })
    }
}

pub(super) fn vertex_stride(
    target: Option<u32>,
    stride: usize,
) -> Result<Option<usize>, ExportError> {
    if target != Some(VERTEX_BUFFER) {
        return Ok(None);
    }
    if !(4..=252).contains(&stride) || !stride.is_multiple_of(4) {
        return Err(invalid(
            "glTF vertex byte stride must be a multiple of 4 in 4..=252",
        ));
    }
    Ok(Some(stride))
}

pub(super) fn buffer_view(
    buffer: usize,
    offset: usize,
    len: usize,
    target: Option<u32>,
    stride: Option<usize>,
) -> Value {
    let mut view = json!({"buffer": buffer, "byteOffset": offset, "byteLength": len});
    if let Some(target) = target {
        view["target"] = json!(target);
    }
    if let Some(stride) = stride {
        view["byteStride"] = json!(stride);
    }
    view
}

pub(super) fn accessor_value(
    view: usize,
    count: usize,
    kind: &str,
    component: u32,
    normalized: bool,
) -> Value {
    let mut accessor =
        json!({"bufferView": view, "componentType": component, "count": count, "type": kind});
    if normalized {
        accessor["normalized"] = json!(true);
    }
    accessor
}

pub(super) struct Document {
    root: Map<String, Value>,
    bin: Vec<u8>,
}

impl Document {
    pub(super) fn write(
        &self,
        writer: &mut dyn Write,
        glb: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let json = serde_json::to_vec(&self.root).map_err(json_error)?;
        if glb {
            write_glb(writer, &json, &self.bin, ctx)
        } else {
            write_payload(writer, &json, ctx)
        }
    }

    pub(super) fn into_bytes(
        self,
        glb: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        if glb {
            self.into_glb(ctx)
        } else {
            serde_json::to_vec(&self.root).map_err(json_error)
        }
    }

    fn into_glb(self, ctx: &ExportContext<'_>) -> Result<Vec<u8>, ExportError> {
        ctx.check_cancelled()?;
        let mut output = self.bin;
        let bin_size = aligned(output.len())?;
        let json_start = bin_size
            .checked_add(GLB_HEADER_SIZE)
            .ok_or_else(|| invalid("GLB container exceeds 4 GiB"))?;
        output
            .try_reserve(json_start - output.len())
            .map_err(glb_allocation)?;
        output.resize(json_start, 0);
        serde_json::to_writer(&mut output, &self.root).map_err(json_error)?;
        let layout = GlbLayout::new(output.len() - json_start, bin_size)?;
        output
            .try_reserve(layout.total as usize - output.len())
            .map_err(glb_allocation)?;
        output.resize(json_start + layout.json as usize, b' ');
        layout.write_header(&mut &mut output[bin_size..json_start])?;
        if bin_size != 0 {
            layout.write_bin_header(&mut output)?;
            ctx.check_cancelled()?;
            // The JSON and headers precede BIN on disk. Rotate the original buffer in place.
            output.rotate_left(bin_size);
        }
        Ok(output)
    }
}

const GLB_HEADER_SIZE: usize = 20;
const GLB_BIN_HEADER_SIZE: usize = 8;

pub(super) fn aligned(size: usize) -> Result<usize, ExportError> {
    size.checked_next_multiple_of(4)
        .ok_or_else(|| invalid("glTF chunk size overflow"))
}

struct GlbLayout {
    total: u32,
    json: u32,
    bin: u32,
}

impl GlbLayout {
    fn new(json: usize, bin: usize) -> Result<Self, ExportError> {
        let json = aligned(json)?;
        let bin = aligned(bin)?;
        let overhead = GLB_HEADER_SIZE + if bin == 0 { 0 } else { GLB_BIN_HEADER_SIZE };
        let total = json
            .checked_add(bin)
            .and_then(|length| length.checked_add(overhead))
            .and_then(|length| u32::try_from(length).ok())
            .ok_or_else(|| invalid("GLB container exceeds 4 GiB"))?;
        Ok(Self {
            total,
            json: json as u32,
            bin: bin as u32,
        })
    }

    fn write_header(&self, writer: &mut dyn Write) -> Result<(), ExportError> {
        writer.write_all(b"glTF")?;
        writer.write_all(&2u32.to_le_bytes())?;
        writer.write_all(&self.total.to_le_bytes())?;
        writer.write_all(&self.json.to_le_bytes())?;
        writer.write_all(b"JSON")?;
        Ok(())
    }

    fn write_bin_header(&self, writer: &mut dyn Write) -> Result<(), ExportError> {
        writer.write_all(&self.bin.to_le_bytes())?;
        writer.write_all(b"BIN\0")?;
        Ok(())
    }
}

fn json_error(error: serde_json::Error) -> ExportError {
    invalid(error.to_string())
}

fn write_glb(
    writer: &mut dyn Write,
    json: &[u8],
    bin: &[u8],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    ctx.check_cancelled()?;
    let layout = GlbLayout::new(json.len(), bin.len())?;
    layout.write_header(writer)?;
    write_payload(writer, json, ctx)?;
    writer.write_all(&[b' '; 3][..layout.json as usize - json.len()])?;
    if !bin.is_empty() {
        layout.write_bin_header(writer)?;
        write_payload(writer, bin, ctx)?;
        writer.write_all(&[0; 3][..layout.bin as usize - bin.len()])?;
    }
    Ok(())
}

fn write_payload(
    writer: &mut dyn Write,
    bytes: &[u8],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    for chunk in bytes.chunks(COPY_CHUNK_BYTES) {
        ctx.check_cancelled()?;
        writer.write_all(chunk)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::with_context;

    #[test]
    fn owned_glb_reuses_the_bin_allocation_and_matches_streamed_bytes() {
        with_context(|ctx| {
            for length in 0..8 {
                let root = Map::from_iter([("asset".into(), json!({"version": "2.0"}))]);
                let mut bin = Vec::with_capacity(128);
                bin.extend(0..length);
                let initial = bin.as_ptr();
                let mut streamed = Vec::new();
                write_glb(
                    &mut streamed,
                    &serde_json::to_vec(&root).unwrap(),
                    &bin,
                    ctx,
                )?;
                let owned = Document { root, bin }.into_glb(ctx)?;
                assert_eq!(owned, streamed);
                assert_eq!(owned.as_ptr(), initial);
            }
            Ok(())
        })
        .unwrap();
    }
}
