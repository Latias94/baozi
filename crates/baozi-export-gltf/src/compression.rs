use serde_json::Value;

use super::{Builder, GltfCompression, INDEX_BUFFER, VERTEX_BUFFER, invalid};
use baozi_export::{ExportContext, ExportError};

#[cfg(feature = "meshopt")]
use super::{accessor_value, aligned, buffer_view, extension, meshopt};
#[cfg(feature = "meshopt")]
use serde_json::json;

const QUANTIZATION: &str = "KHR_mesh_quantization";
#[cfg(feature = "meshopt")]
const MESHOPT: &str = "EXT_meshopt_compression";
const CHECK_ROWS: usize = 1024;

impl Builder<'_, '_> {
    pub(super) fn direction_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
    ) -> Result<Value, ExportError> {
        if self.compression == GltfCompression::None {
            return self.f32_rows(rows, kind, Some(VERTEX_BUFFER));
        }
        #[cfg(feature = "meshopt")]
        if self.compression == GltfCompression::Meshopt {
            return self.octahedral_rows(rows, kind);
        }
        let mut changed = false;
        let packed = encode_rows(self.ctx, rows, |source| {
            let row = source.map(snorm);
            changed |= source != row.map(decode_snorm);
            Ok(row)
        })?;
        self.quantization_loss(changed, "vertex directions")?;
        self.require(QUANTIZATION);
        let mut accessor = self.rows(
            packed.as_flattened(),
            N,
            kind,
            5122,
            Some(VERTEX_BUFFER),
            i16::to_le_bytes,
        )?;
        accessor["normalized"] = Value::Bool(true);
        Ok(accessor)
    }

    pub(super) fn unorm_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        lossy_semantic: Option<&'static str>,
    ) -> Result<Value, ExportError> {
        if self.compression == GltfCompression::None
            || rows
                .iter()
                .flatten()
                .any(|value| !(0.0..=1.0).contains(value))
        {
            return self.f32_rows(rows, kind, Some(VERTEX_BUFFER));
        }
        let mut changed = false;
        let packed = encode_rows(self.ctx, rows, |source| {
            let row = source.map(|value| (f64::from(value) * f64::from(u16::MAX)).round() as u16);
            changed |= source != row.map(|value| (f64::from(value) / f64::from(u16::MAX)) as f32);
            Ok(row)
        })?;
        if changed {
            let Some(semantic) = lossy_semantic else {
                // UV rounding can change texel selection even at high precision.
                return self.f32_rows(rows, kind, Some(VERTEX_BUFFER));
            };
            self.quantization_loss(true, semantic)?;
        }
        // Unsigned normalized color and UV data are valid in core glTF.
        let mut accessor = self.rows(
            packed.as_flattened(),
            N,
            kind,
            5123,
            Some(VERTEX_BUFFER),
            u16::to_le_bytes,
        )?;
        accessor["normalized"] = Value::Bool(true);
        Ok(accessor)
    }

    pub(super) fn vector_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
    ) -> Result<Value, ExportError> {
        #[cfg(feature = "meshopt")]
        if let Some(accessor) = self.exponential_rows(rows, kind, target)? {
            return Ok(accessor);
        }
        self.f32_rows(rows, kind, target)
    }

    pub(super) fn animation_rotation_rows(
        &mut self,
        rows: &[[f32; 4]],
        cubic: bool,
    ) -> Result<Value, ExportError> {
        #[cfg(feature = "meshopt")]
        if self.compression == GltfCompression::Meshopt && !cubic {
            return self.quaternion_rows(rows);
        }
        let _ = cubic;
        self.f32_rows(rows, "VEC4", None)
    }

    pub(super) fn index_rows(
        &mut self,
        indices: &[u32],
        triangles: bool,
    ) -> Result<Value, ExportError> {
        let max = indices.iter().copied().max().unwrap_or_default();
        let (component, width) = match max {
            0..=254 => (5121, 1),
            255..=65_534 => (5123, 2),
            u32::MAX => {
                return Err(invalid(
                    "glTF reserves the maximum component value for primitive restart",
                ));
            }
            _ => (5125, 4),
        };
        #[cfg(feature = "meshopt")]
        if self.compression == GltfCompression::Meshopt && !indices.is_empty() {
            let check = || self.ctx.check_cancelled();
            let (mode, encoded) = if triangles {
                (
                    "TRIANGLES",
                    Some(meshopt::encode_triangles(indices, check)?),
                )
            } else {
                ("INDICES", meshopt::encode_indices(indices, check)?)
            };
            if let Some(encoded) =
                encoded.filter(|bytes| bytes.len() < indices.len().saturating_mul(width))
            {
                let stride = width.max(2);
                let component = if stride == 2 { 5123 } else { 5125 };
                let layout = EncodedView {
                    count: indices.len(),
                    stride,
                    mode,
                    filter: "NONE",
                };
                let view = self.push_meshopt_view(layout, &encoded, Some(INDEX_BUFFER), None)?;
                return Ok(accessor_value(
                    view,
                    indices.len(),
                    "SCALAR",
                    component,
                    false,
                ));
            }
        }
        let _ = (width, triangles);
        let target = Some(INDEX_BUFFER);
        match component {
            5121 => self.rows(indices, 1, "SCALAR", component, target, |index| {
                (index as u8).to_le_bytes()
            }),
            5123 => self.rows(indices, 1, "SCALAR", component, target, |index| {
                (index as u16).to_le_bytes()
            }),
            _ => self.rows(indices, 1, "SCALAR", component, target, u32::to_le_bytes),
        }
    }

    fn quantization_loss(
        &mut self,
        changed: bool,
        semantic: &'static str,
    ) -> Result<(), ExportError> {
        if changed {
            self.ctx.warn_loss(
                "gltf.quantization",
                format!("quantized {semantic} to normalized 16-bit components"),
            )?;
        }
        Ok(())
    }
}

fn snorm(value: f32) -> i16 {
    (f64::from(value.clamp(-1.0, 1.0)) * f64::from(i16::MAX)).round() as i16
}

fn decode_snorm(value: i16) -> f32 {
    (f64::from(value) / f64::from(i16::MAX)) as f32
}

fn encode_rows<T, const N: usize>(
    ctx: &ExportContext<'_>,
    source: &[[f32; N]],
    mut encode: impl FnMut([f32; N]) -> Result<T, ExportError>,
) -> Result<Vec<T>, ExportError> {
    let mut rows = Vec::new();
    rows.try_reserve_exact(source.len())
        .map_err(super::glb_allocation)?;
    for chunk in source.chunks(CHECK_ROWS) {
        ctx.check_cancelled()?;
        for &row in chunk {
            rows.push(encode(row)?);
        }
    }
    Ok(rows)
}

#[cfg(feature = "meshopt")]
struct EncodedView {
    count: usize,
    stride: usize,
    mode: &'static str,
    filter: &'static str,
}

#[cfg(feature = "meshopt")]
impl EncodedView {
    fn attributes(count: usize, stride: usize, filter: &'static str) -> Self {
        Self {
            count,
            stride,
            mode: "ATTRIBUTES",
            filter,
        }
    }
}

#[cfg(feature = "meshopt")]
impl Builder<'_, '_> {
    pub(super) fn compress_attributes(
        &mut self,
        view: usize,
        count: usize,
        stride: usize,
    ) -> Result<(), ExportError> {
        if self.compression != GltfCompression::Meshopt
            || count == 0
            || !(4..=256).contains(&stride)
            || !stride.is_multiple_of(4)
        {
            return Ok(());
        }
        debug_assert_eq!(view + 1, self.views.len());
        let original = &self.views[view];
        let offset = original["byteOffset"]
            .as_u64()
            .expect("builder view offset") as usize;
        let length = self.bin.len() - offset;
        let encoded =
            meshopt::encode_attributes(&self.bin[offset..], stride, || self.ctx.check_cancelled())?;
        if aligned(encoded.len())? >= length {
            return Ok(());
        }
        let target = original["target"].as_u64().map(|target| target as u32);
        let stride_property = original["byteStride"]
            .as_u64()
            .map(|stride| stride as usize);
        self.views.pop();
        self.bin.truncate(offset);
        self.push_meshopt_view(
            EncodedView::attributes(count, stride, "NONE"),
            &encoded,
            target,
            stride_property,
        )?;
        Ok(())
    }

    fn push_meshopt_view(
        &mut self,
        layout: EncodedView,
        encoded: &[u8],
        target: Option<u32>,
        stride_property: Option<usize>,
    ) -> Result<usize, ExportError> {
        let uncompressed_offset = aligned(self.fallback_len)?;
        let uncompressed = layout
            .count
            .checked_mul(layout.stride)
            .ok_or_else(|| invalid("meshopt decoded buffer view length overflows"))?;
        self.fallback_len = uncompressed_offset
            .checked_add(uncompressed)
            .filter(|&end| u32::try_from(end).is_ok())
            .ok_or_else(|| invalid("meshopt fallback buffer exceeds the 32-bit byte range"))?;
        let offset = self.reserve_bin(encoded.len())?;
        for chunk in encoded.chunks(super::COPY_CHUNK_BYTES) {
            self.ctx.check_cancelled()?;
            self.bin.extend_from_slice(chunk);
        }
        let mut view = buffer_view(
            1,
            uncompressed_offset,
            uncompressed,
            target,
            stride_property,
        );
        extension(
            view.as_object_mut().expect("builder buffer view"),
            MESHOPT,
            json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": encoded.len(),
                "byteStride": layout.stride,
                "count": layout.count,
                "mode": layout.mode,
                "filter": layout.filter,
            }),
        );
        let index = self.views.len();
        self.views.push(view);
        self.require(MESHOPT);
        Ok(index)
    }

    pub(super) fn with_fallback(&self, mut buffers: Vec<Value>) -> Vec<Value> {
        if self.fallback_len != 0 {
            buffers.push(json!({"byteLength": self.fallback_len, "extensions": {
                (MESHOPT): {"fallback": true}
            }}));
        }
        buffers
    }

    fn octahedral_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
    ) -> Result<Value, ExportError> {
        let mut changed = false;
        let packed = encode_rows(self.ctx, rows, |source| {
            let direction = [source[0], source[1], source[2]];
            let mut encoded = meshopt::filter::octahedral(direction, 16)
                .ok_or_else(|| invalid("could not encode octahedral direction"))?;
            changed |= direction
                != meshopt::filter::decoded_octahedral(encoded, i16::MAX).map(decode_snorm);
            if N == 4 {
                encoded[3] = snorm(source[3]);
            }
            Ok(encoded.map(i16::to_le_bytes))
        })?;
        self.quantization_loss(changed, "vertex directions")?;
        self.require(QUANTIZATION);
        self.normalized_meshopt_rows(
            bytemuck::cast_slice(&packed),
            rows.len(),
            kind,
            Some(VERTEX_BUFFER),
            "OCTAHEDRAL",
        )
    }

    fn quaternion_rows(&mut self, rows: &[[f32; 4]]) -> Result<Value, ExportError> {
        let mut changed = false;
        let packed = encode_rows(self.ctx, rows, |source| {
            let encoded = meshopt::filter::quaternion(source, 16)
                .ok_or_else(|| invalid("could not encode animation quaternion"))?;
            let decoded = meshopt::filter::decoded_quaternion(encoded).map(decode_snorm);
            let normalized = baozi_core::Quat::from(decoded)
                .normalize_or_identity()
                .to_array();
            // Preserve the rotation track, including the sign at half-turn interpolation ties.
            changed |= source != normalized;
            Ok(encoded.map(i16::to_le_bytes))
        })?;
        if changed {
            return self.f32_rows(rows, "VEC4", None);
        }
        self.normalized_meshopt_rows(
            bytemuck::cast_slice(&packed),
            rows.len(),
            "VEC4",
            None,
            "QUATERNION",
        )
    }

    fn normalized_meshopt_rows(
        &mut self,
        bytes: &[u8],
        count: usize,
        kind: &str,
        target: Option<u32>,
        filter: &'static str,
    ) -> Result<Value, ExportError> {
        let stride = 8;
        let encoded = meshopt::encode_attributes(bytes, stride, || self.ctx.check_cancelled())?;
        let layout = EncodedView::attributes(count, stride, filter);
        let view =
            self.push_meshopt_view(layout, &encoded, target, (kind == "VEC3").then_some(stride))?;
        Ok(accessor_value(view, count, kind, 5122, true))
    }

    fn exponential_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
    ) -> Result<Option<Value>, ExportError> {
        if self.compression != GltfCompression::Meshopt || rows.len() < 16 {
            return Ok(None);
        }
        let mut packed = Vec::new();
        packed
            .try_reserve_exact(rows.len())
            .map_err(super::glb_allocation)?;
        for chunk in rows.chunks(CHECK_ROWS) {
            self.ctx.check_cancelled()?;
            for &row in chunk {
                let Some(words) = meshopt::filter::exponential(row, 24) else {
                    return Ok(None);
                };
                // Preserve vertex coordinates, animation derivatives, and their bounds exactly.
                if row
                    .into_iter()
                    .zip(words)
                    .any(|(value, word)| value.to_bits() != exponential_value(word).to_bits())
                {
                    return Ok(None);
                }
                packed.push(words.map(i32::to_le_bytes));
            }
        }
        let stride = size_of::<[f32; N]>();
        let bytes = packed.as_flattened().as_flattened();
        let encoded = meshopt::encode_attributes(bytes, stride, || self.ctx.check_cancelled())?;
        if aligned(encoded.len())? >= bytes.len() {
            return Ok(None);
        }
        let layout = EncodedView::attributes(rows.len(), stride, "EXPONENTIAL");
        let view = self.push_meshopt_view(layout, &encoded, target, None)?;
        Ok(Some(accessor_value(view, rows.len(), kind, 5126, false)))
    }
}

#[cfg(feature = "meshopt")]
fn exponential_value(word: i32) -> f32 {
    let exponent = word >> 24;
    let mantissa = (word << 8) >> 8;
    f32::from_bits(((exponent + 127) as u32) << 23) * mantissa as f32
}
