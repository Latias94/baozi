use std::collections::{BTreeMap, btree_map::Entry};

use super::{SourceMaterial, invalid, search_cost, triangle};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{PolyMesh, VolumeSum};

pub(super) fn dominant(
    source: &PolyMesh,
    materials: &[SourceMaterial],
    hull: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<SourceMaterial>, ModelError> {
    let hull_faces = hull.faces.len();
    ledger.charge_buffer(hull_faces, size_of::<Plane>())?;
    let mut planes = Vec::with_capacity(hull_faces);
    for face in &hull.faces {
        control.check()?;
        let [a, b, c] = triangle(hull, face);
        let normal = normalize(cross(sub(b, a), sub(c, a))).ok_or_else(|| {
            invalid("cannot project source material onto a degenerate convex hull")
        })?;
        planes.push(Plane { point: a, normal });
    }
    let bounds = hull.aabb().expect("validated convex hull");
    let tolerance = 1e-12 * length(sub(bounds.max, bounds.min));
    let capacity = hull_faces.checked_add(3).ok_or_else(overflow)?;
    ledger.charge_buffer(capacity, 2 * size_of::<Vec3D>())?;
    let mut clipped = Vec::with_capacity(capacity);
    let mut scratch = Vec::with_capacity(capacity);
    let mut areas = BTreeMap::<SourceMaterial, VolumeSum>::new();
    for (face, &material) in source.faces.iter().zip(materials) {
        control.check()?;
        clipped.clear();
        clipped.extend(triangle(source, face));
        // Clip original, attributed triangles to the hull. Generated split caps
        // carry no vote, and a triangle crossing a split contributes only its share.
        for plane in &planes {
            control.check()?;
            if clipped.len() < 3 {
                break;
            }
            ledger.charge_work(clipped.len())?;
            plane.clip(&clipped, &mut scratch, tolerance);
            std::mem::swap(&mut clipped, &mut scratch);
        }
        let area = polygon_area(&clipped);
        if area > 0.0 {
            ledger.charge_work(search_cost(areas.len()))?;
            match areas.entry(material) {
                Entry::Occupied(mut entry) => entry.get_mut().add(area),
                Entry::Vacant(entry) => {
                    ledger.charge_memory(size_of::<(SourceMaterial, VolumeSum)>() + 32)?;
                    entry.insert(VolumeSum::default()).add(area);
                }
            }
        }
    }
    Ok(areas
        .into_iter()
        .max_by(|(key_a, a), (key_b, b)| a.total.total_cmp(&b.total).then_with(|| key_b.cmp(key_a)))
        .map(|(material, _)| material))
}

struct Plane {
    point: Vec3D,
    normal: Vec3D,
}

impl Plane {
    fn clip(&self, points: &[Vec3D], output: &mut Vec<Vec3D>, tolerance: f64) {
        let distance = |p| dot(self.normal, sub(p, self.point)) - tolerance;
        output.clear();
        let mut a = *points.last().expect("nonempty polygon");
        let mut da = distance(a);
        for &b in points {
            let db = distance(b);
            if (da <= 0.0) != (db <= 0.0) {
                output.push(add(a, mul_scalar(sub(b, a), da / (da - db))));
            }
            if db <= 0.0 {
                output.push(b);
            }
            (a, da) = (b, db);
        }
    }
}

fn polygon_area(points: &[Vec3D]) -> f64 {
    let Some((&first, rest)) = points.split_first() else {
        return 0.0;
    };
    rest.windows(2)
        .map(|pair| length(cross(sub(pair[0], first), sub(pair[1], first))) * 0.5)
        .sum()
}
