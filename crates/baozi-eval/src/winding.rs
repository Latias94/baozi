use baozi_core::{CancellationToken, Primitive, TopologyKind};

use crate::{EvalError, checkpoint};

pub(crate) fn reverse_faces<T>(
    source: &Primitive,
    corners: &mut [T],
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    match source.topology {
        TopologyKind::Triangles => {
            let (triangles, remainder) = corners.as_chunks_mut::<3>();
            if !remainder.is_empty() {
                return Err(EvalError::InvalidData("incomplete triangle index list"));
            }
            for (face, triangle) in triangles.iter_mut().enumerate() {
                checkpoint(cancellation, face)?;
                triangle.swap(1, 2);
            }
        }
        TopologyKind::Polygons => {
            let sizes = source
                .polygon_face_sizes
                .as_ref()
                .ok_or(EvalError::InvalidData("missing polygon face sizes"))?;
            let mut remaining = corners;
            for (face, &size) in sizes.iter().enumerate() {
                checkpoint(cancellation, face)?;
                let size = size as usize;
                if size < 3 || size > remaining.len() {
                    return Err(EvalError::InvalidData("invalid polygon face sizes"));
                }
                let (polygon, tail) = remaining.split_at_mut(size);
                polygon[1..].reverse();
                remaining = tail;
            }
            if !remaining.is_empty() {
                return Err(EvalError::InvalidData("invalid polygon face sizes"));
            }
        }
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            return Err(EvalError::Unsupported(
                "triangulate reflected surfaces before packing",
            ));
        }
        _ => {}
    }
    Ok(())
}
