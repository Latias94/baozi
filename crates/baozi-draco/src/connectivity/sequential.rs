use baozi_format_gltf::DracoDecodeRequest;
use baozi_import::ImportError;

use crate::{bitstream::Stream, budget::Budget, invalid, rans};

use super::{Connectivity, corners};

pub(super) fn read<'a>(
    mut stream: Stream<'a>,
    request: DracoDecodeRequest<'_>,
    budget: &mut Budget,
) -> Result<Connectivity<'a>, ImportError> {
    let faces = stream.count()?;
    let points = stream.count()?;
    let corners = corners(faces, request)?;
    if !(1..=i32::MAX as usize).contains(&points) {
        return Err(invalid("invalid sequential source point count"));
    }
    if request.indices.is_some() && points != request.vertex_count {
        return Err(invalid(
            "sequential point count does not match the vertex accessor count",
        ));
    }
    budget.retain(corners as u64 * 4)?;
    budget.work(corners as u64 * 8)?;
    match stream.byte()? {
        0 => {
            // The pinned backend holds the entropy symbols and the converted
            // indices together. Sum them with its table budget conservatively.
            budget.retain(corners as u64 * 12)?;
            rans::symbols(&mut stream, corners, 1, None, false, budget)?;
        }
        1 => raw_indices(&mut stream, corners, points)?,
        _ => return Err(invalid("unknown sequential index encoding")),
    }
    Ok(Connectivity {
        attributes: stream,
        faces,
        max_points: points,
        edge: None,
    })
}

fn raw_indices(stream: &mut Stream<'_>, corners: usize, points: usize) -> Result<(), ImportError> {
    let width = match points {
        0..256 => 1,
        256..65536 => 2,
        65536..2097152 => {
            for _ in 0..corners {
                if stream.count()? >= points {
                    return Err(invalid("sequential index outside the point count"));
                }
            }
            return Ok(());
        }
        _ => 4,
    };
    let bytes = corners
        .checked_mul(width)
        .ok_or_else(|| invalid("raw index size overflow"))?;
    stream.take(bytes)?;
    Ok(())
}
