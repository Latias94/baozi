use std::collections::BTreeSet;

use baozi_core::Vec3;

use super::{Frame, Hull, Plane, TOLERANCE, encloses, invalid, sort_factor};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, normalize, position_key, sub};
use crate::mesh::PolyMesh;

pub(super) fn stable_in_f32(
    hull: &Hull,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let count = hull.vertices.len();
    ledger.charge_work(product(count, sort_factor(count))?)?;
    let scratch = product(count, 64)?;
    ledger.charge_memory(scratch)?;
    let stable = (|| {
        let mut rounded = BTreeSet::new();
        for &point in &hull.vertices {
            control.check()?;
            let point = narrow(point);
            if !is_finite(point) || !rounded.insert(position_key(point)) {
                return Ok(false);
            }
        }
        ledger.charge_work(hull.faces.len())?;
        for &face in &hull.faces {
            control.check()?;
            let positions = face.map(|i| hull.vertices[i]);
            let quantized = positions.map(narrow);
            let [a, b, c] = quantized.map(|point| Vec3::from(point.map(|x| x as f32)));
            let area = (b - a).cross(c - a).length();
            if !area.is_finite()
                || area == 0.0
                || PolyMesh::sweep_projection(quantized).is_none()
                || !normal(positions)
                    .zip(normal(quantized))
                    .is_some_and(|(original, quantized)| dot(original, quantized) > 0.0)
            {
                return Ok(false);
            }
        }
        Ok(true)
    })();
    ledger.release_memory(scratch);
    stable
}

pub(super) fn outer_f32_hull(
    hull: &Hull,
    source: &[Vec3D],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Hull>, ModelError> {
    let frame = Frame::new(&hull.vertices, ledger, control)?;
    let mut mean = [0.0; 3];
    let mut magnitude = 0.0_f64;
    ledger.charge_work(hull.vertices.len())?;
    for &point in &hull.vertices {
        control.check()?;
        mean = add(mean, frame.local(point));
        magnitude = point.into_iter().map(f64::abs).fold(magnitude, f64::max);
    }
    let center = mul_scalar(mean, (hull.vertices.len() as f64).recip());
    let mut radius = f64::INFINITY;
    ledger.charge_work(hull.faces.len())?;
    for face in &hull.faces {
        control.check()?;
        let Ok(plane) = Plane::new(face.map(|i| frame.local(hull.vertices[i]))) else {
            return Ok(None);
        };
        radius = radius.min(-plane.distance(center));
    }
    let magnitude = magnitude as f32;
    let ulp = f64::from(magnitude.next_up()) - f64::from(magnitude);
    // Leave room for rounding by growing the inradius around an interior point.
    // Rebuilding from rounded positions welds coincident vertices, preserves the
    // vertex cap and yields convex faces in the coordinates STL actually writes.
    let growth = if radius > 0.0 {
        (4.0 * (ulp / frame.span) / radius).max(TOLERANCE)
    } else {
        f64::INFINITY
    };
    let center = frame.source(center);
    for growth in [0.0, growth, 8.0 * growth] {
        if !growth.is_finite() {
            continue;
        }
        let positions = hull
            .vertices
            .iter()
            .map(|&point| narrow(add(point, mul_scalar(sub(point, center), growth))));
        let before = ledger.usage().memory_bytes;
        let candidate = Hull::build(positions, ledger, control);
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(error) if error.kind == ModelErrorKind::InvalidRecipe => {
                ledger.release_memory(ledger.usage().memory_bytes - before);
                continue;
            }
            Err(error) => return Err(error),
        };
        if stable_in_f32(&candidate, ledger, control)?
            && encloses(
                &candidate.vertices,
                &candidate.faces,
                source.iter().copied(),
                ledger,
                control,
            )?
        {
            return Ok(Some(candidate));
        }
        ledger.release_memory(ledger.usage().memory_bytes - before);
    }
    Ok(None)
}

pub(super) fn narrow(point: Vec3D) -> Vec3D {
    point.map(|value| f64::from(value as f32))
}

fn normal([a, b, c]: [Vec3D; 3]) -> Option<Vec3D> {
    normalize(cross(sub(b, a), sub(c, a)))
}

pub(super) fn unrepresentable() -> ModelError {
    invalid("convex hull cannot enclose the source with nondegenerate single-precision triangles")
}
