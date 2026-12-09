use baozi_core::MetadataValue;

use super::super::control::{Work, WorkResult};
use super::super::math::{Point, add_scaled, dot, norm, normalize, scale};
use super::super::predicates::orient2d;
use super::MatingWork;
use super::metadata::coordinates;

type Uv = [f64; 2];

#[derive(Default)]
pub(super) struct Footprint(Vec<Vec<Uv>>);

pub(super) fn read(
    value: &MetadataValue,
    budget: &mut MatingWork,
    work: &mut Work<'_>,
) -> WorkResult<Option<Footprint>> {
    let MetadataValue::Array(polygons) = value else {
        return Ok(None);
    };
    if polygons.is_empty() {
        return Ok(None);
    }
    budget.charge(polygons.len())?;
    let mut footprint = work.vec(polygons.len())?;
    for polygon in polygons {
        work.step()?;
        let MetadataValue::Array(vertices) = polygon else {
            return Ok(None);
        };
        if vertices.len() < 3 {
            return Ok(None);
        }
        budget.charge(vertices.len())?;
        let mut points = work.vec(vertices.len())?;
        for vertex in vertices {
            work.step()?;
            let Some(uv) = coordinates::<2>(vertex).filter(|uv| uv.iter().all(|x| x.is_finite()))
            else {
                return Ok(None);
            };
            points.push(uv);
        }
        footprint.push(points);
    }
    Ok(Some(Footprint(footprint)))
}

impl Footprint {
    pub(super) fn contains(
        &self,
        uv: Uv,
        tangents: [Point; 2],
        band: f64,
        budget: &mut MatingWork,
        work: &mut Work<'_>,
    ) -> WorkResult<bool> {
        for polygon in &self.0 {
            if contains(polygon, uv, tangents, band, budget, work)? {
                return Ok(true);
            }
        }
        Ok(self.0.is_empty())
    }
}

fn contains(
    polygon: &[Uv],
    point: Uv,
    [u, v]: [Point; 2],
    band: f64,
    budget: &mut MatingWork,
    work: &mut Work<'_>,
) -> WorkResult<bool> {
    let mut inside = false;
    let world_delta = |from: Uv, to: Uv| add_scaled(scale(u, to[0] - from[0]), v, to[1] - from[1]);
    for (&start, &end) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
        budget.step(work)?;
        let Ok(side) = orient2d(start, end, point) else {
            return Ok(false);
        };
        if side == 0.0
            && (0..2).all(|i| (start[i].min(end[i])..=start[i].max(end[i])).contains(&point[i]))
        {
            return Ok(true);
        }
        let upward = start[1] <= point[1] && point[1] < end[1];
        let downward = end[1] <= point[1] && point[1] < start[1];
        inside ^= (upward && side > 0.0) || (downward && side < 0.0);

        if band > 0.0 {
            // Test the border in world meters, including under nonuniform reference scaling.
            let edge = world_delta(start, end);
            let relative = world_delta(start, point);
            let residual = normalize(edge).map_or(relative, |direction| {
                add_scaled(
                    relative,
                    direction,
                    -dot(relative, direction).clamp(0.0, norm(edge)),
                )
            });
            if norm(residual) <= band {
                return Ok(true);
            }
        }
    }
    Ok(inside)
}
