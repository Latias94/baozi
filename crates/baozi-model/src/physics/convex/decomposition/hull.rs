use super::{Region, points};
use crate::budget::{ModelBudget, ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::Vec3D;
use crate::physics::convex::{Hull, encloses, precision::stable_in_f32, sort_factor};
use crate::socket::Aabb64;

pub(super) fn build(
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

    // Enclose each extreme in an outward-rounded lattice cell. Taking the hull
    // of all cell corners preserves containment, while its exact f32 vertices
    // eliminate the near-coincident facets created by microscopic cut noise.
    let source_bounds = point_bounds(source.clone(), ledger, control)?;
    let magnitude = source_bounds
        .min
        .into_iter()
        .chain(source_bounds.max)
        .map(f64::abs)
        .fold(0.0, f64::max) as f32;
    let base_step = f64::from(magnitude.next_up()) - f64::from(magnitude);
    if base_step.is_finite() && base_step > 0.0 {
        let candidates = if contains_source {
            points(&[], &hull.vertices)
        } else {
            source.clone()
        };
        for scale in [8.0, 64.0, 512.0] {
            let step = scale * base_step;
            let corners = (0..product(candidates.len(), 8)?).map(|i| {
                let origin = candidates.clone().nth(i / 8).expect("valid lattice cell");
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
            let repaired = match build(corners, ledger, control) {
                Ok(repaired) => repaired,
                Err(error) if error.kind == ModelErrorKind::InvalidRecipe => continue,
                Err(error) => return Err(error),
            };
            let bytes = bytes(&repaired);
            ledger.charge_memory(bytes)?;
            let ok = encloses(
                &repaired.vertices,
                &repaired.faces,
                source.clone(),
                ledger,
                control,
            )? && stable_in_f32(&repaired, ledger, control)?;
            ledger.release_memory(bytes);
            if ok {
                return Ok(repaired);
            }
        }
    }
    if let Some(boxed) = bounds_fallback(source_bounds, source.clone(), ledger, control)? {
        return Ok(boxed);
    }
    hull.verify(source, ledger, control)?;
    Ok(hull)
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
    let hull = match build(corners, ledger, control) {
        Ok(hull) => hull,
        Err(error) if error.kind == ModelErrorKind::InvalidRecipe => return Ok(None),
        Err(error) => return Err(error),
    };
    let bytes = bytes(&hull);
    ledger.charge_memory(bytes)?;
    let ok = encloses(&hull.vertices, &hull.faces, source, ledger, control)?
        && stable_in_f32(&hull, ledger, control)?;
    ledger.release_memory(bytes);
    Ok(ok.then_some(hull))
}

fn point_bounds(
    mut points: impl ExactSizeIterator<Item = Vec3D>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Aabb64, ModelError> {
    ledger.charge_work(points.len())?;
    let mut bounds = Aabb64::from_point(points.next().expect("region has vertices"));
    for point in points {
        control.check()?;
        bounds.expand(point);
    }
    Ok(bounds)
}
