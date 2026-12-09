use std::collections::BTreeSet;

use super::{Region, points};
use crate::budget::{ModelBudget, ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, canonical_float, is_finite, position_key};
use crate::physics::convex::{Hull, encloses, precision::stable_in_f32, sort_factor};
use crate::socket::Aabb64;

pub(super) fn build(
    points: impl ExactSizeIterator<Item = Vec3D> + Clone,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Hull, ModelError> {
    match build_strict(points.clone(), ledger, control) {
        Ok(hull) => Ok(hull),
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => {
            // Near-collinear cut vertices can collapse a normalized f64 horizon plane
            // on some platforms; enclose the region in an outward-rounded f32 lattice.
            let Some(source_bounds) = point_bounds(points.clone(), ledger, control)? else {
                return Err(error);
            };
            if let Some(repaired) =
                repair_lattice(points.clone(), points, source_bounds, ledger, control)?
            {
                return Ok(repaired);
            }
            Err(error)
        }
        Err(error) => Err(error),
    }
}

fn build_strict(
    points: impl ExactSizeIterator<Item = Vec3D> + Clone,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Hull, ModelError> {
    let count = points.len();
    let mut facets = product(count, 12 + 2 * sort_factor(count))?
        .div_ceil(128)
        .max(32);
    // The hull builder accounts for its triangle arena and work steps together.
    // Give it a scratch ledger with a prepaid work quota, leaving the caller's
    // delivered vertex and triangle counters untouched until a hull is emitted.
    loop {
        ledger.charge_work(product(facets, 128)?)?;
        let mut scratch = ModelLedger::new(&ModelBudget {
            max_vertices: count,
            max_triangles: facets,
            max_memory_bytes: ledger.budget().max_memory_bytes - ledger.usage().memory_bytes,
            ..ModelBudget::default()
        });
        match Hull::build(points.clone(), &mut scratch, control) {
            Err(error)
                if error.kind == ModelErrorKind::BudgetExceeded
                    && (error.message.starts_with("work steps:")
                        || error.message.starts_with("triangles:")) =>
            {
                facets = product(facets, 2)?;
            }
            result => return result,
        }
    }
}

pub(super) fn bytes(hull: &Hull) -> usize {
    hull.vertices.capacity() * size_of::<Vec3D>() + hull.faces.capacity() * size_of::<[usize; 3]>()
}

pub(super) fn for_delivery(
    region: Region,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Hull, ModelError> {
    let Region {
        hull,
        surface,
        source: original,
        ..
    } = region;
    let source = points(&surface, &original);
    let contains_source = encloses(&hull.vertices, &hull.faces, source.clone(), ledger, control)?;
    if contains_source && stable_in_f32(&hull, ledger, control)? {
        return Ok(hull);
    }

    if let Some(source_bounds) = point_bounds(source.clone(), ledger, control)? {
        let repaired = if contains_source {
            repair_lattice(
                points(&[], &hull.vertices),
                source.clone(),
                source_bounds,
                ledger,
                control,
            )?
        } else {
            repair_lattice(
                source.clone(),
                source.clone(),
                source_bounds,
                ledger,
                control,
            )?
        };
        if let Some(repaired) = repaired {
            return Ok(repaired);
        }
    }
    hull.verify(source, ledger, control)?;
    Ok(hull)
}

fn repair_lattice(
    candidates: impl ExactSizeIterator<Item = Vec3D>,
    source: impl ExactSizeIterator<Item = Vec3D> + Clone,
    source_bounds: Aabb64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Hull>, ModelError> {
    // Enclose each extreme in an outward-rounded lattice cell. Taking the hull
    // of all cell corners preserves containment, while its exact f32 vertices
    // eliminate the near-coincident facets created by microscopic cut noise.
    let magnitude = source_bounds
        .min
        .into_iter()
        .chain(source_bounds.max)
        .map(f64::abs)
        .fold(0.0, f64::max) as f32;
    let base_step = f64::from(magnitude.next_up()) - f64::from(magnitude);
    if base_step.is_finite() && base_step > 0.0 {
        let unique = dedup_candidates(candidates, ledger, control)?;
        if !unique.is_empty() {
            let unique_bytes = unique.capacity() * size_of::<Vec3D>();
            ledger.charge_memory(unique_bytes)?;
            let repaired = (|| {
                for scale in [8.0, 64.0, 512.0] {
                    let step = scale * base_step;
                    let corners = (0..product(unique.len(), 8)?).map(|i| {
                        let origin = unique[i / 8];
                        std::array::from_fn(|axis| {
                            let value = origin[axis] / step;
                            let bound = if i & (1 << axis) == 0 {
                                value.floor()
                            } else {
                                value.ceil()
                            };
                            bound * step
                        })
                    });
                    let candidate = match build_strict(corners, ledger, control) {
                        Ok(candidate) => candidate,
                        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => continue,
                        Err(error) => return Err(error),
                    };
                    let candidate_bytes = bytes(&candidate);
                    ledger.charge_memory(candidate_bytes)?;
                    let ok = encloses(
                        &candidate.vertices,
                        &candidate.faces,
                        source.clone(),
                        ledger,
                        control,
                    )? && stable_in_f32(&candidate, ledger, control)?;
                    ledger.release_memory(candidate_bytes);
                    if ok {
                        return Ok(Some(candidate));
                    }
                }
                Ok(None)
            })();
            ledger.release_memory(unique_bytes);
            if let Some(repaired) = repaired? {
                return Ok(Some(repaired));
            }
        }
    }
    bounds_fallback(source_bounds, source, ledger, control)
}

fn dedup_candidates(
    candidates: impl ExactSizeIterator<Item = Vec3D>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Vec3D>, ModelError> {
    let count = candidates.len();
    ledger.charge_work(product(count, sort_factor(count))?)?;
    let scratch = product(count, size_of::<[u64; 3]>() + size_of::<Vec3D>() + 32)?;
    ledger.charge_memory(scratch)?;
    let result = (|| {
        let mut seen = BTreeSet::new();
        let mut unique = Vec::new();
        for point in candidates {
            control.check()?;
            if !is_finite(point) {
                return Ok(Vec::new());
            }
            let point = point.map(canonical_float);
            if seen.insert(position_key(point)) {
                unique.push(point);
            }
        }
        Ok(unique)
    })();
    ledger.release_memory(scratch);
    result
}

fn bounds_fallback(
    bounds: Aabb64,
    source: impl ExactSizeIterator<Item = Vec3D> + Clone,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Hull>, ModelError> {
    let min = bounds.min.map(|value| {
        let rounded = value as f32;
        f64::from(if f64::from(rounded) > value {
            rounded.next_down()
        } else {
            rounded
        })
    });
    let max = bounds.max.map(|value| {
        let rounded = value as f32;
        f64::from(if f64::from(rounded) < value {
            rounded.next_up()
        } else {
            rounded
        })
    });
    if !min.into_iter().chain(max).all(f64::is_finite) {
        return Ok(None);
    }
    let corners = (0..8).map(|bits| {
        std::array::from_fn(|axis| {
            if bits & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })
    });
    let hull = match build_strict(corners, ledger, control) {
        Ok(hull) => hull,
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => return Ok(None),
        Err(error) => return Err(error),
    };
    let hull_bytes = bytes(&hull);
    ledger.charge_memory(hull_bytes)?;
    let ok = encloses(&hull.vertices, &hull.faces, source, ledger, control)?
        && stable_in_f32(&hull, ledger, control)?;
    ledger.release_memory(hull_bytes);
    Ok(ok.then_some(hull))
}

fn point_bounds(
    mut points: impl ExactSizeIterator<Item = Vec3D>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Aabb64>, ModelError> {
    ledger.charge_work(points.len())?;
    let Some(first) = points.next() else {
        return Ok(None);
    };
    if !is_finite(first) {
        return Ok(None);
    }
    let mut bounds = Aabb64::from_point(first);
    for point in points {
        control.check()?;
        if !is_finite(point) {
            return Ok(None);
        }
        bounds.expand(point);
    }
    Ok(Some(bounds))
}
