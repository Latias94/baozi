//! Renderer frame seam; clip sampling and skinning belong to the asset evaluator.

use crate::device::Planning;
use crate::{Error, Result, vec_with_capacity};
use baozi_asset_consumer::{DrawBuffer, EvaluatedAsset, EvaluatedDraw, EvaluationMatrix};

/// F64 world frames in the source draw's complete vertex order, including unused vertices.
/// Orientation is +1/-1 for the complete deformation's linear determinant, per vertex.
/// Tangent W is the resulting world-frame handedness, not the original source sign.
#[derive(Clone, Copy)]
pub struct DrawFrames<'a> {
    pub instance: usize,
    pub draw: usize,
    pub normals: &'a [[f64; 3]],
    pub tangents: Option<&'a [[f64; 4]]>,
    pub orientations: &'a [i8],
}

/// Borrow the evaluator's world normals and associated frame fields for draws with normals.
pub fn evaluated_frames(evaluation: &EvaluatedAsset) -> Result<Vec<DrawFrames<'_>>> {
    let mut frames = vec_with_capacity(evaluation.draws.len())?;
    for draw in &evaluation.draws {
        match (&draw.world_normals, &draw.world_orientations) {
            (Some(normals), Some(orientations)) => frames.push(DrawFrames {
                instance: draw.instance,
                draw: draw.draw,
                normals,
                tangents: draw.world_tangents.as_deref(),
                orientations,
            }),
            (None, _) => {}
            _ => return Err(Error::InvalidAsset("evaluated normal/orientation presence")),
        }
    }
    Ok(frames)
}

pub(crate) struct FrameTable<'a> {
    pub(crate) normals: Option<&'a [[f64; 3]]>,
    pub(crate) tangents: Option<&'a [[f64; 4]]>,
    pub(crate) orientations: &'a [i8],
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn determinant(m: EvaluationMatrix) -> f64 {
    dot(
        [m[0][0], m[0][1], m[0][2]],
        cross([m[1][0], m[1][1], m[1][2]], [m[2][0], m[2][1], m[2][2]]),
    )
}

/// Checks the seam without manufacturing bind-pose normals for any active deformation.
pub(crate) fn frames_for_draw<'a>(
    source: &DrawBuffer,
    evaluated: &'a EvaluatedDraw,
    supplied: Option<DrawFrames<'a>>,
    lit: bool,
    planning: &mut Planning<'_>,
) -> Result<FrameTable<'a>> {
    let instance = evaluated.instance;
    let draw = evaluated.draw;
    let table = match supplied {
        Some(frame) => {
            planning.charge(1)?;
            FrameTable {
                normals: Some(frame.normals),
                tangents: frame.tangents,
                orientations: frame.orientations,
            }
        }
        None if lit => return Err(Error::ExplicitFramesRequired { instance, draw }),
        None => {
            let normals = evaluated.world_normals.as_deref();
            FrameTable {
                normals,
                tangents: normals.and(evaluated.world_tangents.as_deref()),
                orientations: evaluated
                    .world_orientations
                    .as_deref()
                    .ok_or(Error::ExplicitFramesRequired { instance, draw })?,
            }
        }
    };
    let count = source.vertices.len();
    if table.orientations.len() != count
        || table.normals.is_some_and(|n| n.len() != count)
        || table.tangents.is_some_and(|t| t.len() != count)
    {
        return Err(Error::InvalidAsset(
            "frame table does not cover every source vertex",
        ));
    }
    for (vertex, &orientation) in table.orientations.iter().enumerate() {
        planning.charge(16)?;
        let failure = || Error::InvalidFrame {
            instance,
            draw,
            vertex,
            reason: "singular, nonfinite or degenerate world frame",
        };
        if ![-1, 1].contains(&orientation) || (lit && source.vertices[vertex].normal.is_none()) {
            return Err(failure());
        }
        if let Some(normals) = table.normals {
            let n = normals[vertex];
            if n.iter().any(|v| !v.is_finite()) || (dot(n, n) - 1.0).abs() > 1e-6 {
                return Err(failure());
            }
            if let Some(tangents) = table.tangents {
                let t = tangents[vertex];
                if ![-1.0, 1.0].contains(&t[3]) {
                    return Err(failure());
                }
                let raw = [t[0], t[1], t[2]];
                if raw.iter().any(|v| !v.is_finite())
                    || (dot(raw, raw) - 1.0).abs() > 1e-6
                    || dot(n, raw).abs() > 1e-6
                {
                    return Err(failure());
                }
            }
        }
    }
    Ok(table)
}
