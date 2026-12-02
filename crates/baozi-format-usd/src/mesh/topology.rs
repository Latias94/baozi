//! Validate USD polygon topology and expose corners in right-handed winding.
//! Keep all authored face and corner ordinals for primvar lookups. Subset
//! projection applies `holeIndices` when selecting faces for emission.

use std::borrow::Cow;
use std::ops::Range;

use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::layer::{Array, Prim, Value};

use super::{array, checkpoint, index, invalid, recover, tuple, value};

pub(super) struct Topology<'a> {
    pub(super) points: Cow<'a, [[f32; 3]]>,
    pub(super) indices: Vec<u32>,
    face_ends: Vec<usize>,
    reverse_winding: bool,
}

impl<'a> Topology<'a> {
    pub(super) fn read(
        prim: &'a Prim<'_>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let points = array(value(prim, "points", context)?)
            .ok_or_else(|| invalid(prim, "points is not an array", context))?;
        let counts = array(value(prim, "faceVertexCounts", context)?)
            .ok_or_else(|| invalid(prim, "faceVertexCounts is not an array", context))?;
        let indices = array(value(prim, "faceVertexIndices", context)?)
            .ok_or_else(|| invalid(prim, "faceVertexIndices is not an array", context))?;
        ImportLimits::check_count(
            "OpenUSD faces",
            counts.len(),
            context.limits().max_indices / 3,
        )?;
        ImportLimits::check_count("vertices", points.len(), u32::MAX as usize)?;
        budget.count_geometry(points.len(), indices.len())?;

        // Face counts must partition the entire authored corner stream,
        // including holes, before any face-varying data can use its ordinals.
        let mut end = 0usize;
        let mut face_ends = budget.array(counts.len(), "OpenUSD face offsets")?;
        for (face, count) in counts.iter().enumerate() {
            checkpoint(face, context)?;
            let count = count
                .integer()
                .and_then(|count| u32::try_from(count).ok())
                .filter(|&count| count >= 3)
                .ok_or_else(|| {
                    invalid(prim, format_args!("invalid size for face {face}"), context)
                })?;
            end = end
                .checked_add(count as usize)
                .filter(|&end| end <= indices.len())
                .ok_or_else(|| {
                    invalid(prim, "faceVertexCounts exceeds the corner stream", context)
                })?;
            face_ends.push(end);
        }
        if end != indices.len() {
            return Err(invalid(
                prim,
                "faceVertexCounts does not cover the corner stream",
                context,
            ));
        }

        let point_error = |point| {
            invalid(
                prim,
                format_args!("point {point} needs three finite float components"),
                context,
            )
        };
        let point_values = if let Array::Vec3f(points) = points {
            for (point, components) in points.iter().enumerate() {
                checkpoint(point, context)?;
                if !components.iter().all(|value| value.is_finite()) {
                    return Err(point_error(point));
                }
            }
            Cow::Borrowed(points)
        } else {
            let mut decoded = budget.array(points.len(), "OpenUSD points")?;
            for (point, value) in points.iter().enumerate() {
                checkpoint(point, context)?;
                decoded.push(tuple(value).ok_or_else(|| point_error(point))?);
            }
            Cow::Owned(decoded)
        };
        let mut point_indices = budget.array(indices.len(), "OpenUSD corner point indices")?;
        for (corner, value) in indices.iter().enumerate() {
            checkpoint(corner, context)?;
            let point = index(value, point_values.len()).ok_or_else(|| {
                invalid(
                    prim,
                    format_args!("point index at corner {corner} is out of bounds"),
                    context,
                )
            })?;
            point_indices.push(point as u32);
        }

        let scheme = value(prim, "subdivisionScheme", context)?;
        if !face_ends.is_empty() && !matches!(scheme, Some(Value::Text(name)) if name == "none") {
            let scheme = scheme.map_or("catmullClark", |scheme| match scheme {
                Value::Text(name) => name,
                _ => "invalid token",
            });
            recover(
                prim,
                "usd.subdivision",
                format_args!("subdivisionScheme {scheme} requires a control cage approximation"),
                context,
            )?;
        }
        let reverse_winding = match value(prim, "orientation", context)? {
            Some(Value::Text(name)) if name == "leftHanded" => true,
            None => false,
            Some(Value::Text(name)) if name == "rightHanded" => false,
            _ => {
                recover(
                    prim,
                    "usd.orientation",
                    "unsupported orientation; using rightHanded",
                    context,
                )?;
                false
            }
        };
        Ok(Self {
            points: point_values,
            indices: point_indices,
            face_ends,
            reverse_winding,
        })
    }

    pub(super) fn face_count(&self) -> usize {
        self.face_ends.len()
    }

    pub(super) fn face(&self, face: usize) -> Range<usize> {
        let start = if face == 0 {
            0
        } else {
            self.face_ends[face - 1]
        };
        start..self.face_ends[face]
    }

    pub(super) fn corners(&self, face: usize) -> impl Iterator<Item = usize> {
        // Reverse leftHanded faces without moving their first corner. Point
        // indices and face-varying attributes use this same permutation.
        let range = self.face(face);
        (0..range.len()).map(move |offset| {
            if self.reverse_winding && offset != 0 {
                range.end - offset
            } else {
                range.start + offset
            }
        })
    }
}
