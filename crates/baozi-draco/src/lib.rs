//! Pure Rust Draco 2.2 triangular mesh decoding for Baozi glTF imports.
//!
//! [`DracoMeshDecoder`] supports sequential and standard/valence Edgebreaker
//! connectivity. It checks the glTF accessor layout and admits bitstream
//! sections against independent working-memory and work allowances before
//! using the pinned Draco codec. Decoded vertices follow Draco point order
//! for indexed meshes and expand to draw order for unindexed meshes.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod attributes;
mod bitstream;
mod budget;
mod connectivity;
mod header;
mod output;
mod rans;

use baozi_core::TopologyKind;
use baozi_format_gltf::{DracoDecodeRequest, DracoDecodedPrimitive, DracoDecoder};
use baozi_import::ImportError;
use draco_core::{DecodeLimits, DecoderBuffer, DracoError, Mesh, MeshDecoder};

/// Draco 2.2 decoder for `KHR_draco_mesh_compression`.
///
/// Only the mesh bitstream profile is accepted. Point clouds and earlier
/// bitstream versions require a caller-supplied [`DracoDecoder`].
#[derive(Clone, Copy, Debug)]
pub struct DracoMeshDecoder {
    max_working_bytes: u64,
    max_work_units: u64,
}

impl Default for DracoMeshDecoder {
    fn default() -> Self {
        Self::with_work_limits(256 << 20, 1 << 30)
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
}

impl DracoDecoder for DracoMeshDecoder {
    fn supports_parallel_decode(&self) -> bool {
        true
    }

    fn decode(
        &self,
        request: DracoDecodeRequest<'_>,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        let mut budget = budget::Budget::new(self.max_working_bytes, self.max_work_units);
        output::admit(request, &mut budget)?;
        budget.work(request.compressed.len() as u64)?;
        let (method, stream) = header::read(request.compressed, &mut budget)?;
        let connectivity = connectivity::read(method, stream, request, &mut budget)?;
        let faces = connectivity.faces;
        let points = connectivity.max_points;
        if request.topology == TopologyKind::TriangleStrip {
            connectivity::strip::admit(faces, output::draw_count(request), &mut budget)?;
        }
        let mut backend = attributes::compat::BackendInput::new(request.compressed);
        let decoded_bytes = attributes::decode::preflight(
            connectivity,
            request.attributes,
            &mut backend,
            &mut budget,
        )?;

        let limits = DecodeLimits::default()
            .with_max_faces(faces as u64)
            .with_max_points(points as u64)
            .with_max_decoded_bytes(decoded_bytes);
        let compressed = backend.into_bytes(&mut budget)?;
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
