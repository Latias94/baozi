//! Pure Rust Draco 2.2 triangular mesh decoding for Baozi glTF imports.
//!
//! [`DracoMeshDecoder`] supports sequential and standard/valence Edgebreaker
//! connectivity. It checks the glTF accessor layout and admits bitstream
//! sections against independent working-memory and work allowances before
//! using the pinned Draco codec. Decoded vertices follow Draco point order
//! for indexed meshes and expand to draw order for unindexed meshes.
//! The prediction transform `PREDICTION_TRANSFORM_DELTA` (0) is outside this profile.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod attributes;
mod bitstream;
mod budget;
mod connectivity;
mod header;
mod output;
mod rans;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};

use baozi_core::TopologyKind;
use baozi_format_gltf::{DracoDecodeRequest, DracoDecodedPrimitive, DracoDecoder};
use baozi_import::{ByteReservation, ImportError, ImportLimits};
use draco_core::{DecodeLimits, DecoderBuffer, DracoError, Mesh, MeshDecoder};

const DEFAULT_WORKING_BYTES: u64 = 256 << 20;
const DEFAULT_WORK_UNITS: u64 = 1 << 30;
const MAX_IMPORT_WORK_UNITS: u64 = 8 * DEFAULT_WORK_UNITS;
const WORK_UNITS_PER_IMPORT_BYTE: u64 = 32;

/// Draco 2.2 decoder for `KHR_draco_mesh_compression`.
///
/// Only the mesh bitstream profile is accepted. Point clouds and earlier
/// bitstream versions require a caller-supplied [`DracoDecoder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DracoMeshDecoder {
    max_working_bytes: u64,
    max_work_units: u64,
}

impl Default for DracoMeshDecoder {
    fn default() -> Self {
        Self::with_work_limits(DEFAULT_WORKING_BYTES, DEFAULT_WORK_UNITS)
    }
}

impl DracoMeshDecoder {
    /// Sets per-primitive allowances for working bytes and traversal work.
    ///
    /// The default allows 256 MiB of accounted storage and 2³⁰ work units.
    /// Storage includes the returned arrays. Work units conservatively
    /// account for decoder loops and do not measure elapsed time. The
    /// request's independent accessor payload limit still applies.
    #[must_use]
    pub const fn with_work_limits(max_working_bytes: u64, max_work_units: u64) -> Self {
        Self {
            max_working_bytes,
            max_work_units,
        }
    }

    /// Creates a decoder for one import operation using the application's limits.
    ///
    /// Working memory is capped by the smaller of the import's total byte budget
    /// and the default working allowance. The decoder also shares a finite work
    /// allowance across the operation, scaled by the total byte budget and capped
    /// at eight default per-primitive allowances. Do not reuse this decoder across
    /// imports. Use [`Self::default`] or [`Self::with_work_limits`] for reusable
    /// per-primitive allowances.
    pub fn for_import(limits: ImportLimits) -> impl DracoDecoder {
        let working = limits.max_total_bytes.min(DEFAULT_WORKING_BYTES);
        let work = limits
            .max_total_bytes
            .saturating_mul(WORK_UNITS_PER_IMPORT_BYTE)
            .min(MAX_IMPORT_WORK_UNITS);
        ImportDecoder {
            decoder: Self::with_work_limits(working, DEFAULT_WORK_UNITS),
            remaining_work: AtomicU64::new(work),
        }
    }

    fn run(
        request: DracoDecodeRequest<'_>,
        budget: &mut budget::Budget,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        output::admit(request, budget)?;
        budget.work(request.compressed.len() as u64)?;
        let (method, stream) = header::read(request.compressed, budget)?;
        let connectivity = connectivity::read(method, stream, request, budget)?;
        let faces = connectivity.faces;
        let points = connectivity.max_points;
        if request.topology == TopologyKind::TriangleStrip {
            connectivity::strip::admit(faces, output::draw_count(request), budget)?;
        }
        let mut backend = attributes::compat::BackendInput::new(request.compressed);
        let decoded_bytes =
            attributes::decode::preflight(connectivity, request.attributes, &mut backend, budget)?;

        let limits = DecodeLimits::default()
            .with_max_faces(faces as u64)
            .with_max_points(points as u64)
            .with_max_decoded_bytes(decoded_bytes);
        let compressed = backend.into_bytes(budget)?;
        let mut buffer = DecoderBuffer::new(&compressed).with_limits(limits);
        let mut mesh = Mesh::new();
        MeshDecoder::new()
            .decode(&mut buffer, &mut mesh)
            .map_err(codec_error)?;
        if mesh.num_faces() != faces || mesh.num_points() > points || buffer.remaining_size() > 3 {
            return Err(invalid("decoded mesh disagrees with the admitted sections"));
        }
        output::project(&mesh, request)
    }
}

impl DracoDecoder for DracoMeshDecoder {
    fn supports_parallel_decode(&self) -> bool {
        true
    }

    fn working_memory_limit(&self) -> u64 {
        self.max_working_bytes
    }

    fn decode(
        &self,
        request: DracoDecodeRequest<'_>,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        Self::run(
            request,
            &mut budget::Budget::new(self.max_working_bytes, self.max_work_units, None),
        )
    }

    fn decode_with_budget(
        &self,
        request: DracoDecodeRequest<'_>,
        temporary: ByteReservation,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        Self::run(
            request,
            &mut budget::Budget::new(self.max_working_bytes, self.max_work_units, Some(temporary)),
        )
    }
}

struct ImportDecoder {
    decoder: DracoMeshDecoder,
    remaining_work: AtomicU64,
}

impl ImportDecoder {
    fn run(
        &self,
        request: DracoDecodeRequest<'_>,
        temporary: Option<ByteReservation>,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        let per_call = self.decoder.max_work_units;
        let mut remaining = self.remaining_work.load(Ordering::Relaxed);
        let reserved = loop {
            let reserved = remaining.min(per_call);
            match self.remaining_work.compare_exchange_weak(
                remaining,
                remaining - reserved,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break reserved,
                Err(available) => remaining = available,
            }
        };
        let mut budget = budget::Budget::new(self.decoder.max_working_bytes, reserved, temporary);
        let result = DracoMeshDecoder::run(request, &mut budget);
        self.remaining_work
            .fetch_add(reserved - budget.work_used(), Ordering::Relaxed);
        result
    }
}

impl DracoDecoder for ImportDecoder {
    fn supports_parallel_decode(&self) -> bool {
        true
    }

    fn working_memory_limit(&self) -> u64 {
        self.decoder.working_memory_limit()
    }

    fn parallel_work_capacity(&self) -> usize {
        let whole_calls = self
            .remaining_work
            .load(Ordering::Relaxed)
            .checked_div(self.decoder.max_work_units)
            .unwrap_or(0);
        usize::try_from(whole_calls).unwrap_or(usize::MAX)
    }

    fn decode(
        &self,
        request: DracoDecodeRequest<'_>,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        self.run(request, None)
    }

    fn decode_with_budget(
        &self,
        request: DracoDecodeRequest<'_>,
        temporary: ByteReservation,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        self.run(request, Some(temporary))
    }
}

fn invalid(message: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("Draco: {message}"))
}

fn codec_error(error: DracoError) -> ImportError {
    invalid(error)
}

fn reserved<T>(len: usize, resource: &'static str) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| ImportError::allocation(resource, len))?;
    Ok(values)
}
