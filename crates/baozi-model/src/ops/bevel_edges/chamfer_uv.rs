//! UV frames of the original sequential convex chamfer cuts.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::ModelError;
use crate::material::PlanarUvBasis;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{EdgeId, PolyMesh, VertId};

use super::geometry::{Geometry, Layout, unit};
use super::{Arena, MAP_ENTRY_BYTES, Work, invalid, polygon};

#[derive(Clone, Copy)]
struct Plane {
    origin: Vec3D,
    normal: Vec3D,
    offset: f64,
}

type CutFrame = (usize, PlanarUvBasis);

pub(super) struct Frames {
    strips: Vec<Option<CutFrame>>,
    corners: Vec<Option<PlanarUvBasis>>,
}

impl Frames {
    pub(super) fn build(
        geometry: &Geometry<'_>,
        layout: &Layout,
        arena: &Arena,
        components: usize,
        work: &mut Work<'_>,
    ) -> Result<Option<Self>, ModelError> {
        if geometry.samples != 1 || components != 1 || !convex(geometry, work)? {
            return Ok(None);
        }
        let source = geometry.source;
        work.step(source.positions.len())?;
        let bounds = source.aabb().expect("validated nonempty mesh");
        let eps = length(sub(bounds.max, bounds.min)) * 64.0 * f64::EPSILON;
        let mut history = History::new(source, eps, work)?;
        let mut strips = work.vec(geometry.rails.len())?;
        strips.resize(geometry.rails.len(), None);
        let mut corners = work.vec(source.positions.len())?;
        corners.resize(source.positions.len(), None);
        let mut incident = Vec::new();
        for (i, rail) in geometry.rails.iter().enumerate() {
            work.step(1)?;
            let Some(rail) = rail else { continue };
            let [first, second] = rail.halves.map(|h| source.half_edges()[h.0 as usize]);
            let [a, b] = [first, second].map(|h| geometry.supports.normals[h.face.0 as usize]);
            let sum = add(a, b);
            let plane = Plane {
                origin: source.positions[first.origin.0 as usize],
                normal: unit(sum)?,
                offset: -geometry.width * (length(cross(a, b)) / length(sum)),
            };
            history.incident(
                [first.origin, first.destination],
                &strips,
                &mut incident,
                work,
            )?;
            let Some(frame) = history.cut(plane, &incident, work)? else {
                return Ok(None);
            };
            strips[i] = Some(frame);
        }
        for patch in &layout.patches {
            work.step(1)?;
            let [ring] = patch.faces.as_slice() else {
                continue;
            };
            let Some(normal) = normalize(area_vector(ring, &arena.points, work)?) else {
                continue;
            };
            let origin = source.positions[patch.vertex.0 as usize];
            let offset = dot(normal, sub(arena.points[ring[0].0 as usize], origin));
            let mut coplanar = true;
            for &id in &ring[1..] {
                work.step(1)?;
                coplanar &= (dot(normal, sub(arena.points[id.0 as usize], origin)) - offset).abs()
                    <= eps.min(geometry.width * 1e-8);
            }
            if !coplanar {
                continue;
            }
            history.incident([patch.vertex], &strips, &mut incident, work)?;
            let Some((_, basis)) = history.cut(
                Plane {
                    origin,
                    normal,
                    offset,
                },
                &incident,
                work,
            )?
            else {
                break;
            };
            corners[patch.vertex.0 as usize] = Some(basis);
        }
        Ok(Some(Self { strips, corners }))
    }

    pub(super) fn edge(&self, id: EdgeId) -> Option<PlanarUvBasis> {
        self.strips[id.0 as usize].map(|(_, basis)| basis)
    }

    pub(super) fn corner(&self, id: VertId) -> Option<PlanarUvBasis> {
        self.corners[id.0 as usize]
    }
}

fn convex(geometry: &Geometry<'_>, work: &mut Work<'_>) -> Result<bool, ModelError> {
    let source = geometry.source;
    for i in 0..source.edges().len() {
        work.step(1)?;
        let [a, b] = source.edge_pair(EdgeId(i as u32))?;
        let [a_face, b_face] = [a, b].map(|h| geometry.supports.support_of[h.face.0 as usize]);
        if a_face == b_face {
            continue;
        }
        let [n, m] = [a_face, b_face].map(|face| geometry.supports.normals[face.0 as usize]);
        let direction = sub(
            source.positions[a.destination.0 as usize],
            source.positions[a.origin.0 as usize],
        );
        if dot(cross(n, m), direction) < -64.0 * f64::EPSILON * length(direction) {
            return Ok(false);
        }
    }
    Ok(true)
}

struct History<'a> {
    source: &'a PolyMesh,
    eps: f64,
    points: Vec<Vec3D>,
    faces: Vec<Option<Vec<usize>>>,
}

impl<'a> History<'a> {
    fn new(source: &'a PolyMesh, eps: f64, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let mut points = work.vec(source.positions.len())?;
        let mut faces = work.vec(source.faces.len())?;
        work.step(source.positions.len())?;
        points.extend_from_slice(&source.positions);
        work.step(source.faces.len())?;
        faces.resize_with(source.faces.len(), || None);
        Ok(Self {
            source,
            eps,
            points,
            faces,
        })
    }

    fn incident(
        &self,
        vertices: impl IntoIterator<Item = VertId>,
        strips: &[Option<CutFrame>],
        faces: &mut Vec<usize>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        // A local cut visits its source fan and the earlier strips in that fan.
        // Keep the original face and cut insertion order for intersection IDs.
        faces.clear();
        let edges = self.source.half_edges();
        for v in vertices {
            let start = self.source.vertex_outgoing()[v.0 as usize].expect("validated fan");
            let mut current = start;
            loop {
                work.step(1)?;
                let h = edges[current.0 as usize];
                work.reserve_one(faces)?;
                faces.push(h.face.0 as usize);
                if let Some((index, _)) = strips[h.edge.0 as usize] {
                    work.reserve_one(faces)?;
                    faces.push(index);
                }
                current = edges[h.twin.expect("validated twin").0 as usize].next;
                if current == start {
                    break;
                }
            }
        }
        work.sort(faces.len())?;
        faces.sort_unstable();
        work.step(faces.len())?;
        faces.dedup();
        Ok(())
    }

    fn cut(
        &mut self,
        plane: Plane,
        faces: &[usize],
        work: &mut Work<'_>,
    ) -> Result<Option<CutFrame>, ModelError> {
        let mut cut = Cut {
            eps: self.eps,
            plane,
            first_new: self.points.len(),
            points: &mut self.points,
            intersections: BTreeMap::new(),
            boundary: BTreeMap::new(),
        };
        for &index in faces {
            work.step(1)?;
            let polygon = match self.faces[index].take() {
                Some(ring) => ring,
                None => {
                    let corners = &self.source.faces[index].corners;
                    let mut ring = work.vec(corners.len())?;
                    for corner in corners {
                        work.step(1)?;
                        ring.push(corner.vertex.0 as usize);
                    }
                    ring
                }
            };
            let Some(clipped) = cut.clip(polygon, work)? else {
                return Ok(None);
            };
            self.faces[index] = Some(clipped);
        }
        let Some((ring, frame)) = cut.frame(work)? else {
            return Ok(None);
        };
        let index = self.faces.len();
        work.reserve_one(&mut self.faces)?;
        self.faces.push(Some(ring));
        Ok(Some((index, frame)))
    }
}

struct Cut<'a> {
    eps: f64,
    plane: Plane,
    first_new: usize,
    points: &'a mut Vec<Vec3D>,
    intersections: BTreeMap<[usize; 2], usize>,
    boundary: BTreeMap<usize, usize>,
}

impl Cut<'_> {
    fn distance(&self, i: usize) -> f64 {
        if i >= self.first_new {
            return 0.0;
        }
        let d = dot(self.plane.normal, sub(self.points[i], self.plane.origin)) - self.plane.offset;
        if d.abs() <= self.eps { 0.0 } else { d }
    }

    fn clip(
        &mut self,
        polygon: Vec<usize>,
        work: &mut Work<'_>,
    ) -> Result<Option<Vec<usize>>, ModelError> {
        work.step(polygon.len())?;
        if polygon.iter().all(|&i| self.distance(i) < 0.0) {
            return Ok(Some(polygon));
        }
        let mut clipped = work.vec(polygon.len() + 1)?;
        let mut has_interior = false;
        for [&a, &b] in polygon::edges(&polygon) {
            work.step(1)?;
            let [da, db] = [self.distance(a), self.distance(b)];
            has_interior |= da < 0.0;
            if da <= 0.0 {
                work.reserve_one(&mut clipped)?;
                clipped.push(a);
            }
            if da < 0.0 && db > 0.0 || da > 0.0 && db < 0.0 {
                let id = match self.intersections.entry([a.min(b), a.max(b)]) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        let [p, q] = [self.points[a], self.points[b]];
                        let point = add(p, mul_scalar(sub(q, p), da / (da - db)));
                        let id = self.points.len();
                        work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                        work.reserve_one(self.points)?;
                        self.points.push(point);
                        *entry.insert(id)
                    }
                };
                work.reserve_one(&mut clipped)?;
                clipped.push(id);
            }
        }
        if clipped.len() < 3 || !has_interior {
            return Ok(None);
        }
        for [&a, &b] in polygon::edges(&clipped) {
            work.step(1)?;
            if self.distance(a) == 0.0 && self.distance(b) == 0.0 {
                work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                if self.boundary.insert(b, a).is_some() {
                    return Ok(None);
                }
            }
        }
        Ok(Some(clipped))
    }

    fn frame(
        mut self,
        work: &mut Work<'_>,
    ) -> Result<Option<(Vec<usize>, PlanarUvBasis)>, ModelError> {
        let Some((&start, &next)) = self.boundary.first_key_value() else {
            return Ok(None);
        };
        let origin = self.points[start];
        let Ok(u_axis) = unit(sub(self.points[next], origin)) else {
            return Ok(None);
        };
        let mut ring = work.vec(self.boundary.len())?;
        let mut index = start;
        loop {
            work.step(1)?;
            ring.push(index);
            let Some(next) = self.boundary.remove(&index) else {
                return Ok(None);
            };
            index = next;
            if index == start {
                break;
            }
        }
        if !self.boundary.is_empty() || ring.len() < 3 {
            return Ok(None);
        }
        Ok(Some((
            ring,
            PlanarUvBasis {
                origin,
                u_axis,
                v_axis: cross(self.plane.normal, u_axis),
                texels_per_meter: 1.0,
            },
        )))
    }
}

pub(super) fn planar_uv(
    ids: &[VertId],
    points: &[Vec3D],
    work: &mut Work<'_>,
) -> Result<PlanarUvBasis, ModelError> {
    if ids.len() < 3 {
        return Err(invalid("bevel polygon has fewer than three vertices"));
    }
    let origin = points[ids[0].0 as usize];
    let normal = unit(area_vector(ids, points, work)?)?;
    let edge = sub(points[ids[1].0 as usize], origin);
    let u_axis = unit(sub(edge, mul_scalar(normal, dot(normal, edge))))?;
    let v_axis = unit(cross(normal, u_axis))?;
    Ok(PlanarUvBasis {
        origin,
        u_axis,
        v_axis,
        texels_per_meter: 1.0,
    })
}

fn area_vector(ids: &[VertId], points: &[Vec3D], work: &mut Work<'_>) -> Result<Vec3D, ModelError> {
    let origin = points[ids[0].0 as usize];
    let mut area = [0.0; 3];
    for [&a, &b] in polygon::edges(ids) {
        work.step(1)?;
        let [p, q] = [a, b].map(|id| sub(points[id.0 as usize], origin));
        area = add(area, cross(p, q));
    }
    Ok(area)
}
