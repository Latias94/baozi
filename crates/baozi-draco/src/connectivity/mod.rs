//! Sequential index and Edgebreaker corner-table decoding for Draco meshes.
//!
//! Both methods check face counts against the draw accessors and enforce Draco's
//! signed index range. Edgebreaker also bounds seam tables and validates valence
//! contexts before decoding connectivity.

mod edgebreaker;
mod sequential;
pub(crate) mod strip;

use baozi_core::TopologyKind;
use baozi_format_gltf::DracoDecodeRequest;
use baozi_import::ImportError;

use crate::{bitstream::Stream, budget::Budget, header::Method, invalid};

pub(crate) use edgebreaker::EdgeLayout;

pub(crate) const SEAM_BYTES_PER_CORNER: u64 = 48;

pub(crate) struct Connectivity<'a> {
    pub(crate) attributes: Stream<'a>,
    pub(crate) faces: usize,
    pub(crate) max_points: usize,
    pub(crate) edge: Option<EdgeLayout>,
}

pub(crate) fn read<'a>(
    method: Method,
    stream: Stream<'a>,
    request: DracoDecodeRequest<'_>,
    budget: &mut Budget,
) -> Result<Connectivity<'a>, ImportError> {
    match method {
        Method::Sequential => sequential::read(stream, request, budget),
        Method::Edgebreaker => edgebreaker::read(stream, request, budget),
    }
}

fn corners(faces: usize, request: DracoDecodeRequest<'_>) -> Result<usize, ImportError> {
    let corners = faces
        .checked_mul(3)
        .filter(|&n| n <= i32::MAX as usize)
        .ok_or_else(|| invalid("triangle count exceeds Draco's corner-index range"))?;
    let draw_count = request
        .indices
        .map_or(request.vertex_count, |indices| indices.count);
    // Strips can share corners or include degenerate bridges between runs.
    let count_matches = match request.topology {
        TopologyKind::Triangles => draw_count == corners,
        TopologyKind::TriangleStrip => {
            (faces.saturating_add(2)..=faces.saturating_mul(6)).contains(&draw_count)
        }
        _ => false,
    };
    if faces == 0 || !count_matches {
        return Err(invalid(
            "triangle count does not match the accessor draw count",
        ));
    }
    Ok(corners)
}
