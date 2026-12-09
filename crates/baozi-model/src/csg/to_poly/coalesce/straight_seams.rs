use std::cmp::Ordering;

use crate::error::ModelError;
use crate::math::sub;
use crate::mesh::{Corner, EdgeId, EdgeMarks, PolyMesh, VertId};

use super::{Boundaries, Work, search_cost};

#[derive(Clone, Copy, Default)]
struct Station {
    degree: u8,
    seam_degree: u8,
    matching_corners: u8,
}

#[derive(Default)]
pub(super) struct Trim {
    stations: Vec<Station>,
    pub(super) joined: Vec<[VertId; 2]>,
}

impl Trim {
    pub(super) fn removed(&self, id: VertId) -> bool {
        self.stations
            .get(id.0 as usize)
            .is_some_and(|s| s.matching_corners == 2)
    }
}

pub(super) fn trim(
    mesh: &PolyMesh,
    groups: &[usize],
    loops: &mut Boundaries,
    work: &mut Work<'_, '_>,
) -> Result<Trim, ModelError> {
    if mesh.boolean_seam_edges().is_empty() {
        return Ok(Trim::default());
    }

    let mut stations = work.vec(mesh.positions.len())?;
    stations.resize(mesh.positions.len(), Station::default());
    for (index, edge) in mesh.edges().iter().enumerate() {
        work.step(search_cost(loops.len()))?;
        let [a, b] = mesh
            .edge_pair(EdgeId(index as u32))?
            .map(|half| groups[half.face.0 as usize]);
        if a == b && loops.contains_key(&a) {
            continue;
        }
        let seam = mesh.edge_marks(edge.vertices) == EdgeMarks::BOOLEAN_SEAM | EdgeMarks::HARD;
        for v in edge.vertices {
            let s = &mut stations[v.0 as usize];
            s.degree = s.degree.saturating_add(1);
            s.seam_degree = s.seam_degree.saturating_add(u8::from(seam));
        }
    }

    // A split point on a straight cut rail has two boundary edges and is
    // dispensable only if both coalesced polygons can omit the corner.
    for boundary in loops.values() {
        work.step(1)?;
        if boundary.inherited_diagonal || boundary.normals.is_some() || boundary.corners.len() <= 3
        {
            continue;
        }
        let corners = &boundary.corners;
        let count = corners.len();
        for (i, corner) in corners.iter().enumerate() {
            work.step(1)?;
            let s = &mut stations[corner.vertex.0 as usize];
            if s.degree == 2
                && s.seam_degree == 2
                && straight_corner(
                    mesh,
                    [
                        corners[(i + count - 1) % count],
                        *corner,
                        corners[(i + 1) % count],
                    ],
                )
            {
                s.matching_corners = s.matching_corners.saturating_add(1);
            }
        }
    }

    work.step(stations.len())?;
    let removed = stations.iter().filter(|s| s.matching_corners == 2).count();
    if removed == 0 {
        return Ok(Trim::default());
    }
    let mut trim = Trim {
        stations,
        joined: work.vec(crate::budget::product(2, removed)?)?,
    };
    for boundary in loops.values_mut() {
        work.step(boundary.corners.len())?;
        let corners = &mut boundary.corners;
        let Some(start) = corners
            .iter()
            .position(|corner| !trim.removed(corner.vertex))
        else {
            return Err(super::non_manifold(
                "straight seam trimming removed a whole loop",
            ));
        };
        let mut last = corners[start].vertex;
        let mut skipped = false;
        let cycle = corners[start + 1..].iter().chain(&corners[..=start]);
        for corner in cycle {
            work.step(1)?;
            if trim.removed(corner.vertex) {
                skipped = true;
            } else {
                if skipped {
                    trim.joined.push([last, corner.vertex]);
                    boundary.triangles = None;
                }
                last = corner.vertex;
                skipped = false;
            }
        }
        corners.retain(|corner| !trim.removed(corner.vertex));
    }
    Ok(trim)
}

fn straight_corner(mesh: &PolyMesh, corners: [Corner; 3]) -> bool {
    let points = corners.map(|corner| mesh.positions[corner.vertex.0 as usize]);
    if (0..3).any(|axis| PolyMesh::projected_orientation(points, axis) != Ordering::Equal) {
        return false;
    }
    let d = sub(points[2], points[0]);
    let axis = (0..3)
        .max_by(|&i, &j| d[i].abs().total_cmp(&d[j].abs()))
        .unwrap();
    let t = (points[1][axis] - points[0][axis]) / d[axis];
    (0.0 < t && t < 1.0)
        && (0..2).all(|i| {
            let [a, b, c] = corners.map(|corner| f64::from(corner.uv0[i]));
            let scale = a.abs().max(b.abs()).max(c.abs());
            (a + t * (c - a) - b).abs() <= 2.0 * f64::from(f32::EPSILON) * scale
        })
}
