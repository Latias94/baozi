use baozi_format_gltf::DracoDecodeRequest;
use baozi_import::ImportError;
use draco_core::{
    DecodeLimits, DecoderBuffer, Mesh,
    corner_table::CornerTable,
    geometry_indices::{CornerIndex, INVALID_CORNER_INDEX},
    mesh_attribute_corner_table::cut_seam_edges_and_recompute_vertices,
    mesh_edgebreaker_decoder::MeshEdgebreakerDecoder,
};

use crate::{
    bitstream::Stream,
    budget::{Budget, check},
    codec_error, invalid, rans, reserved,
};

use super::{Connectivity, SEAM_BYTES_PER_CORNER, corners};

pub(crate) struct EdgeLayout {
    base: CornerTable,
    seams: Vec<Vec<u32>>,
}

impl EdgeLayout {
    pub(crate) fn seam_count(&self) -> usize {
        self.seams.len()
    }

    pub(crate) fn rows(&self, seam: Option<usize>) -> Result<usize, ImportError> {
        let corners = if let Some(seam) = seam {
            let mut cuts = reserved(self.base.num_corners(), "Draco seam edges")?;
            cuts.resize(self.base.num_corners(), false);
            for &index in &self.seams[seam] {
                if index == INVALID_CORNER_INDEX.0 {
                    continue;
                }
                *cuts
                    .get_mut(index as usize)
                    .ok_or_else(|| invalid("invalid seam corner"))? = true;
                let opposite = self.base.opposite(CornerIndex(index));
                if opposite != INVALID_CORNER_INDEX {
                    *cuts
                        .get_mut(opposite.0 as usize)
                        .ok_or_else(|| invalid("invalid opposite seam corner"))? = true;
                }
            }
            let (table, _) =
                cut_seam_edges_and_recompute_vertices(&self.base, &cuts).map_err(codec_error)?;
            validate_corner_fans(&table)?;
            return Ok(table
                .vertex_corners
                .iter()
                .filter(|&&corner| corner != INVALID_CORNER_INDEX)
                .count());
        } else {
            &self.base.vertex_corners
        };
        Ok(corners
            .iter()
            .filter(|&&corner| corner != INVALID_CORNER_INDEX)
            .count())
    }
}

pub(super) fn read<'a>(
    mut stream: Stream<'a>,
    request: DracoDecodeRequest<'_>,
    budget: &mut Budget,
) -> Result<Connectivity<'a>, ImportError> {
    let connectivity_bytes = stream.remaining();
    let valence = match stream.byte()? {
        0 => false,
        2 => true,
        _ => return Err(invalid("unknown Edgebreaker traversal for version 2.2")),
    };
    let vertices = stream.count()?;
    let faces = stream.count()?;
    let seams = usize::from(stream.byte()?);
    let symbols = stream.count()?;
    let splits = stream.count()?;
    let corners = corners(faces, request)?;
    check("Draco seam tables", seams as u64, 64)?;
    if vertices == 0
        || vertices > corners
        || (request.indices.is_some() && vertices > request.vertex_count)
        || symbols > faces
        || faces > symbols.saturating_add(symbols / 3)
        || splits > symbols
    {
        return Err(invalid("inconsistent Edgebreaker counts"));
    }
    let temporary_vertices = vertices as u64 + splits as u64;
    check(
        "Draco temporary vertices",
        temporary_vertices,
        i32::MAX as u64,
    )?;

    let corners = corners as u64;
    // Faces, the base and seam corner tables, topology event stacks and point
    // assignment maps. Each seam table can have one vertex per corner.
    budget
        .retain(corners * (72 + SEAM_BYTES_PER_CORNER * seams as u64) + temporary_vertices * 24)?;
    // Count both connectivity passes. A split can relabel a whole fan of
    // existing corners, so charge even the worst case of nested merges.
    budget.work(corners * (28 + 24 * seams as u64 + 2 * splits as u64))?;
    split_events(&mut stream, symbols, splits)?;
    if !valence && stream.block()?.len() < symbols.div_ceil(8) {
        return Err(invalid("truncated standard Edgebreaker symbols"));
    }
    for _ in 0..=seams {
        rans::binary(&mut stream)?;
    }
    if valence {
        let mut remaining = symbols;
        // The current format has six valence contexts (valences 2 through 7).
        for _ in 0..6 {
            let count = stream.count()?;
            remaining = remaining
                .checked_sub(count)
                .ok_or_else(|| invalid("too many valence context symbols"))?;
            rans::symbols(&mut stream, count, 1, Some(4), false, budget)?;
        }
    }

    // Attribute streams use a row per vertex in their seam-specific corner
    // table, which is not in the header. Reuse the now-admitted connectivity
    // algorithm to find those counts before inspecting the attribute tables.
    let mut decoder = MeshEdgebreakerDecoder::new();
    let mut buffer = DecoderBuffer::new(connectivity_bytes)
        .with_limits(DecodeLimits::default().with_max_faces(faces as u64));
    buffer.set_version(2, 2);
    decoder
        .decode_connectivity(&mut buffer, &mut Mesh::new())
        .map_err(codec_error)?;
    if buffer.remaining_size() != stream.remaining().len() {
        return Err(invalid(
            "Edgebreaker connectivity did not consume its declared sections",
        ));
    }
    let base = decoder
        .take_corner_table()
        .ok_or_else(|| invalid("missing Edgebreaker corner table"))?;
    validate_corner_fans(&base)?;
    let seams = decoder.take_attribute_seam_corners();
    let max_points = if seams.is_empty() {
        base.num_vertices()
    } else if request.indices.is_some() {
        request.vertex_count.min(corners as usize)
    } else {
        corners as usize
    };
    if base.num_faces() != faces
        || (request.indices.is_some() && max_points != request.vertex_count)
    {
        return Err(invalid(
            "Edgebreaker dimensions do not match the accessor counts",
        ));
    }
    Ok(Connectivity {
        attributes: stream,
        faces,
        max_points,
        edge: Some(EdgeLayout { base, seams }),
    })
}

fn validate_corner_fans(table: &CornerTable) -> Result<(), ImportError> {
    let corners = table.num_corners();
    let vertices = table.num_vertices();
    if table.opposite_corners.len() != corners {
        return Err(invalid("inconsistent Edgebreaker corner table"));
    }
    for (index, &opposite) in table.opposite_corners.iter().enumerate() {
        let corner = CornerIndex(index as u32);
        let vertex = table.vertex(corner);
        let next = table.vertex_after(corner);
        let prev = table.vertex_before(corner);
        if vertex.0 as usize >= vertices || vertex == next || vertex == prev || next == prev {
            return Err(invalid("invalid Edgebreaker face vertices"));
        }
        if opposite != INVALID_CORNER_INDEX
            && (opposite.0 as usize >= corners
                || table.face(opposite) == table.face(corner)
                || table.opposite(opposite) != corner
                || table.vertex_before(opposite) != next
                || table.vertex_after(opposite) != prev)
        {
            return Err(invalid("invalid Edgebreaker opposite corner"));
        }
    }

    let mut visited = reserved(corners, "Draco corner fan visitation")?;
    visited.resize(corners, false);
    for (vertex, &start) in table.vertex_corners.iter().enumerate() {
        if start == INVALID_CORNER_INDEX {
            continue;
        }
        let closed = table.swing_left(start) != INVALID_CORNER_INDEX;
        let mut corner = start;
        loop {
            let seen = visited
                .get_mut(corner.0 as usize)
                .ok_or_else(|| invalid("Edgebreaker vertex fan references an invalid corner"))?;
            if *seen || table.vertex(corner).0 as usize != vertex {
                return Err(invalid("inconsistent Edgebreaker vertex fan"));
            }
            *seen = true;
            corner = table.swing_right(corner);
            if corner == INVALID_CORNER_INDEX || corner == start {
                if closed != (corner == start) {
                    return Err(invalid("inconsistent Edgebreaker boundary fan"));
                }
                break;
            }
        }
    }
    if visited.contains(&false) {
        return Err(invalid(
            "Edgebreaker vertex fans do not cover the corner table",
        ));
    }
    Ok(())
}

fn split_events(stream: &mut Stream<'_>, symbols: usize, splits: usize) -> Result<(), ImportError> {
    let events = stream.count()?;
    if events > splits || events.saturating_mul(2) > stream.remaining().len() {
        return Err(invalid("invalid Edgebreaker split event count"));
    }
    let mut source = 0usize;
    for _ in 0..events {
        source = source
            .checked_add(stream.count()?)
            .filter(|&id| id < symbols)
            .ok_or_else(|| invalid("invalid Edgebreaker source symbol"))?;
        let delta = stream.count()?;
        if delta == 0 || delta > source {
            return Err(invalid("invalid Edgebreaker split symbol"));
        }
    }
    stream.take(events.div_ceil(8))?;
    Ok(())
}
