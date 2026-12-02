//! Resolves front-face winding from effective skin and rigid placement reflections.
//!
//! The first skinned corner in face order determines the face's reflection.
//! A face with only rigid corners falls back to the instance reflection.

use std::ops::Range;

use baozi_core::{CancellationToken, Primitive, TopologyKind};

use crate::{EvalError, checkpoint};

pub(crate) fn collect_face_reflections(
    source: &Primitive,
    skin_reflections: &[Option<bool>],
    rigid_reflected: bool,
    cancellation: Option<&CancellationToken>,
    out: &mut Vec<bool>,
) -> Result<(), EvalError> {
    if !matches!(
        source.topology,
        TopologyKind::Triangles
            | TopologyKind::Polygons
            | TopologyKind::TriangleStrip
            | TopologyKind::TriangleFan
    ) {
        return Ok(());
    }
    out.try_reserve_exact(source.face_count())?;
    if matches!(
        source.topology,
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan
    ) {
        for face in 0..source.face_count() {
            checkpoint(cancellation, face)?;
            // Use the expanded face order, including the alternating winding of strips.
            let corners = source.triangle_corners(face).expect("strip or fan face");
            out.push(
                face_skin_reflection(source, corners, skin_reflections, cancellation)?
                    .unwrap_or(rigid_reflected),
            );
        }
    } else {
        visit_contiguous_faces(source, cancellation, |_, corners| {
            out.push(
                face_skin_reflection(source, corners, skin_reflections, cancellation)?
                    .unwrap_or(rigid_reflected),
            );
            Ok(())
        })?;
    }
    Ok(())
}

fn face_skin_reflection(
    source: &Primitive,
    corners: impl IntoIterator<Item = usize>,
    skin_reflections: &[Option<bool>],
    cancellation: Option<&CancellationToken>,
) -> Result<Option<bool>, EvalError> {
    for (index, corner) in corners.into_iter().enumerate() {
        if index != 0 {
            checkpoint(cancellation, index)?;
        }
        let vertex = source
            .try_vertex_index(corner)
            .ok_or(EvalError::InvalidData("invalid corner index"))?;
        if let Some(reflected) = skin_reflections[vertex] {
            return Ok(Some(reflected));
        }
    }
    Ok(None)
}

pub(crate) fn reverse_faces<T>(
    source: &Primitive,
    corners: &mut [T],
    is_reflected: impl Fn(usize) -> bool,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    if matches!(
        source.topology,
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan
    ) {
        // Shared corners in strips and fans need expansion before per-face reversal.
        return Err(EvalError::Unsupported(
            "triangulate reflected surfaces before packing",
        ));
    }
    visit_contiguous_faces(source, cancellation, |face, range| {
        if is_reflected(face) {
            // Keep the first corner as the anchor for any later fan triangulation.
            corners[range.start + 1..range.end].reverse();
        }
        Ok(())
    })
}

fn visit_contiguous_faces(
    source: &Primitive,
    cancellation: Option<&CancellationToken>,
    mut visit: impl FnMut(usize, Range<usize>) -> Result<(), EvalError>,
) -> Result<(), EvalError> {
    let corner_count = source.corner_count();
    match source.topology {
        TopologyKind::Triangles => {
            if !corner_count.is_multiple_of(3) {
                return Err(EvalError::InvalidData("incomplete triangle index list"));
            }
            for (face, start) in (0..corner_count).step_by(3).enumerate() {
                checkpoint(cancellation, face)?;
                visit(face, start..start + 3)?;
            }
        }
        TopologyKind::Polygons => {
            let sizes = source
                .polygon_face_sizes
                .as_ref()
                .ok_or(EvalError::InvalidData("missing polygon face sizes"))?;
            let mut start = 0;
            for (face, &size) in sizes.iter().enumerate() {
                checkpoint(cancellation, face)?;
                let size = size as usize;
                if size < 3 || size > corner_count - start {
                    return Err(EvalError::InvalidData("invalid polygon face sizes"));
                }
                let end = start + size;
                visit(face, start..end)?;
                start = end;
            }
            if start != corner_count {
                return Err(EvalError::InvalidData("invalid polygon face sizes"));
            }
        }
        _ => {}
    }
    Ok(())
}
