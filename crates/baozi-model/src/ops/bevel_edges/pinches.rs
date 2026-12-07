use std::cmp::Ordering::Equal;

use crate::ModelError;
use crate::math::Vec3D;
use crate::mesh::{PolyMesh, VertId};

use super::coalesce::Region;
use super::{Arena, Work, polygon};

pub(super) struct Pinches<'a> {
    anchors: &'a [VertId],
    vertices: Vec<VertId>,
}

impl<'a> Pinches<'a> {
    pub(super) fn new(
        source: &PolyMesh,
        region: &Region,
        arena: &'a Arena,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let mut vertices = Vec::new();
        if region.loops.len() > 1 {
            let mut boundary = Vec::new();
            for ring in &region.loops {
                work.step(1)?;
                for half in ring {
                    work.step(1)?;
                    work.reserve_one(&mut boundary)?;
                    boundary.push(source.half_edges()[half.0 as usize].origin);
                }
            }
            work.sort(boundary.len())?;
            boundary.sort_unstable();
            for occurrences in boundary.chunk_by(|a, b| a == b) {
                work.step(occurrences.len())?;
                if occurrences.len() > 1 {
                    work.reserve_one(&mut vertices)?;
                    vertices.push(occurrences[0]);
                }
            }
        }
        Ok(Self {
            anchors: &arena.anchors,
            vertices,
        })
    }

    pub(super) fn has_source_contact(&self, id: VertId) -> bool {
        self.vertices
            .binary_search(&self.anchors[id.0 as usize])
            .is_ok()
    }
}

// Source fan walks have already separated the two sectors. A valid pinch
// preserves their cyclic order: neither loop's rays alternate with the other's.
pub(super) fn crosses_at(
    point: Vec3D,
    rays: [[Vec3D; 2]; 2],
    (axis, u, v): (usize, usize, usize),
) -> bool {
    let lower = |p: Vec3D| p[v] < point[v] || p[v] == point[v] && p[u] < point[u];
    let mut rays = [
        (0, rays[0][0]),
        (0, rays[0][1]),
        (1, rays[1][0]),
        (1, rays[1][1]),
    ];
    rays.sort_unstable_by(|&(_, a), &(_, b)| {
        lower(a).cmp(&lower(b)).then_with(|| {
            let side = PolyMesh::projected_orientation([point, a, b], axis);
            if u == (axis + 1) % 3 {
                side.reverse()
            } else {
                side
            }
        })
    });
    for [&(_, a), &(_, b)] in polygon::edges(&rays) {
        if lower(a) == lower(b) && PolyMesh::projected_orientation([point, a, b], axis) == Equal {
            return true;
        }
    }
    rays[0].0 != rays[1].0 && rays[1].0 != rays[2].0 && rays[2].0 != rays[3].0
}
