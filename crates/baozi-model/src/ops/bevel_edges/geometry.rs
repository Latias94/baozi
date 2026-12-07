use crate::ModelError;
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, sub};
use crate::mesh::{EdgeId, FaceId, HalfEdge, HalfEdgeId, PolyMesh, VertId};

use super::coalesce::Supports;
use super::{Arena, Marks, Work, convex_k1, corner, invalid};

pub(super) struct Geometry<'a> {
    pub source: &'a PolyMesh,
    pub supports: Supports,
    pub rails: Vec<Option<Rail>>,
    pub width: f64,
    pub samples: usize,
}

pub(super) struct Rail {
    pub halves: [HalfEdgeId; 2],
    pub axis: Vec3D,
    pub length: f64,
    pub radius: f64,
    pub angle: f64,
    pub material: MaterialSlotId,
    offsets: Vec<Vec3D>,
}

pub(super) struct Layout {
    pub paths: Vec<Option<Vec<VertId>>>,
    pub ends: Vec<Option<Vec<VertId>>>,
    pub patches: Vec<Patch>,
}

pub(super) struct Patch {
    pub vertex: VertId,
    pub material: MaterialSlotId,
    pub faces: Vec<Vec<VertId>>,
}

#[derive(Clone, Copy)]
pub(super) struct Side {
    pub half: HalfEdgeId,
    pub edge: EdgeId,
    pub face: FaceId,
    pub ray: Vec3D,
    pub length: f64,
}

pub(super) struct Vertex<'a, 'b> {
    pub geometry: &'a Geometry<'b>,
    pub id: VertId,
    pub origin: Vec3D,
    pub sides: Vec<Side>,
    pub degree: usize,
    pub eps: f64,
    pub hard_miter: bool,
    shortest_adjacent_edge: f64,
}

impl<'a> Geometry<'a> {
    pub(super) fn new(
        source: &'a PolyMesh,
        supports: Supports,
        selected: &[EdgeId],
        width: f64,
        samples: usize,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let mut rails = work.vec(source.edges().len())?;
        rails.resize_with(source.edges().len(), || None);
        for &edge in selected {
            work.step(1)?;
            let &[first, second] = source.edge_half_edges(edge).expect("validated edge") else {
                unreachable!("validated edge pair");
            };
            let [a, b] = [first, second].map(|id| source.half_edges()[id.0 as usize]);
            let signed = source.signed_dihedral_from_normals(
                &a,
                supports.normals[a.face.0 as usize],
                supports.normals[b.face.0 as usize],
            )?;
            if !(signed.abs() > 1.0 && signed.abs() < 179.0) {
                return Err(invalid(format!(
                    "selected edge {} requires an absolute angle strictly between 1 and 179 degrees (found {signed})",
                    edge.0,
                )));
            }
            let [n_a, n_b] =
                [a, b].map(|h| supports.normals[supports.support_of[h.face.0 as usize].0 as usize]);
            let direction = sub(
                source.positions[a.destination.0 as usize],
                source.positions[a.origin.0 as usize],
            );
            let len = length(direction);
            let axis = unit(direction)?;
            let angle = dot(cross(n_a, n_b), axis).atan2(dot(n_a, n_b));
            let in_a = unit(cross(n_a, axis))?;
            let in_b = unit(cross(axis, n_b))?;
            let radius = width / (angle.abs() * 0.5).tan();
            if !radius.is_finite() || radius <= 0.0 {
                return Err(invalid("bevel fillet radius is not representable"));
            }
            let mut offsets = work.vec(samples + 1)?;
            let start = mul_scalar(in_a, width);
            offsets.push(start);
            let tangent = cross(axis, n_a);
            for layer in 1..samples {
                work.step(1)?;
                let theta = angle * (layer as f64 / samples as f64);
                let half_sine = (theta * 0.5).sin();
                let delta = add(
                    mul_scalar(tangent, theta.sin()),
                    mul_scalar(n_a, -2.0 * half_sine * half_sine),
                );
                offsets.push(add(start, mul_scalar(delta, angle.signum() * radius)));
            }
            offsets.push(mul_scalar(in_b, width));
            let material = source.faces[a.face.0 as usize]
                .meta
                .material
                .min(source.faces[b.face.0 as usize].meta.material);
            rails[edge.0 as usize] = Some(Rail {
                halves: [first, second],
                axis,
                length: len,
                radius,
                angle,
                material,
                offsets,
            });
        }
        Ok(Self {
            source,
            supports,
            rails,
            width,
            samples,
        })
    }

    pub(super) fn resolve_vertices(
        &self,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<Layout, ModelError> {
        let n = self.source.half_edges().len();
        let mut paths = work.vec(n)?;
        paths.resize_with(n, || None);
        let mut ends = work.vec(n)?;
        ends.resize_with(n, || None);
        let mut layout = Layout {
            paths,
            ends,
            patches: Vec::new(),
        };
        let mut affected = work.vec(self.source.positions.len())?;
        affected.resize(self.source.positions.len(), false);
        for rail in &self.rails {
            work.step(1)?;
            if let Some(rail) = rail {
                let half = self.source.half_edges()[rail.halves[0].0 as usize];
                affected[half.origin.0 as usize] = true;
                affected[half.destination.0 as usize] = true;
            }
        }
        for (index, selected) in affected.into_iter().enumerate() {
            work.step(1)?;
            if selected {
                let vertex = Vertex::new(self, VertId(index as u32), work)?;
                if self.samples != 1 || !convex_k1::resolve(&vertex, arena, &mut layout, work)? {
                    corner::resolve(&vertex, arena, &mut layout, work)?;
                }
            }
        }
        Ok(layout)
    }

    pub(super) fn marks(&self, edge: EdgeId) -> Marks {
        self.source
            .edge_marks(self.source.edges()[edge.0 as usize].vertices)
    }

    fn is_sharp(&self, edge: HalfEdge, twin: HalfEdge, distinct_supports: bool) -> bool {
        let [a, b] =
            [edge, twin].map(|h| self.source.faces[h.face.0 as usize].meta.smoothing_group);
        a != b || (distinct_supports && a == 0) || self.marks(edge.edge).contains(Marks::HARD)
    }
}

impl<'a, 'b> Vertex<'a, 'b> {
    pub(super) fn new(
        geometry: &'a Geometry<'b>,
        id: VertId,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let source = geometry.source;
        let origin = source.positions[id.0 as usize];
        let mut sides = Vec::new();
        let first = source.vertex_outgoing()[id.0 as usize].expect("validated vertex fan");
        let mut next = first;
        let mut degree = 0;
        let mut scale = geometry.width;
        let mut hard_miter = false;
        let mut shortest_adjacent_edge = f64::INFINITY;
        loop {
            work.step(1)?;
            let h = source.half_edges()[next.0 as usize];
            let t = source.half_edges()[h.twin.expect("validated twin").0 as usize];
            let face = geometry.supports.support_of[h.face.0 as usize];
            let selected = geometry.rails[h.edge.0 as usize].is_some();
            let distinct_supports = face != geometry.supports.support_of[t.face.0 as usize];
            let delta = sub(source.positions[h.destination.0 as usize], origin);
            let len = length(delta);
            shortest_adjacent_edge = shortest_adjacent_edge.min(len);
            // Coplanar cross-edges can carry a crease even when they contribute no fan ray.
            hard_miter |= !selected && geometry.is_sharp(h, t, distinct_supports);
            if selected || distinct_supports {
                scale = scale.max(len);
                degree += usize::from(selected);
                work.reserve_one(&mut sides)?;
                sides.push(Side {
                    half: next,
                    edge: h.edge,
                    face,
                    ray: unit(delta)?,
                    length: len,
                });
            }
            next = t.next;
            if next == first {
                break;
            }
        }
        if sides.len() < 2 {
            return Err(invalid("bevel vertex has no two-sided support fan"));
        }
        Ok(Self {
            geometry,
            id,
            origin,
            sides,
            degree,
            eps: tolerance(scale),
            hard_miter,
            shortest_adjacent_edge,
        })
    }

    pub(super) fn clearance_error(&self, message: &str) -> ModelError {
        invalid(format!(
            "{message} at vertex {:?}; shortest adjacent edge is {} m",
            self.origin, self.shortest_adjacent_edge,
        ))
    }

    pub(super) fn normal(&self, i: usize) -> Vec3D {
        self.geometry.supports.normals[self.sides[i].face.0 as usize]
    }

    pub(super) fn rail(&self, i: usize) -> Option<&Rail> {
        self.geometry.rails[self.sides[i].edge.0 as usize].as_ref()
    }

    pub(super) fn offset(&self, i: usize, layer: usize) -> Vec3D {
        let rail = self.rail(i).expect("selected fan edge");
        let layer = if self.sides[i].half == rail.halves[0] {
            layer
        } else {
            self.geometry.samples - layer
        };
        rail.offsets[layer]
    }

    pub(super) fn inward(&self, i: usize) -> Result<[Vec3D; 2], ModelError> {
        let prev = self.prev(i);
        let n = self.normal(i);
        Ok([
            unit(cross(self.sides[prev].ray, n))?,
            unit(cross(n, self.sides[i].ray))?,
        ])
    }

    pub(super) fn prev(&self, i: usize) -> usize {
        (i + self.sides.len() - 1) % self.sides.len()
    }

    pub(super) fn next(&self, i: usize) -> usize {
        (i + 1) % self.sides.len()
    }

    pub(super) fn verify_rail(&self, i: usize, j: usize, point: Vec3D) -> Result<f64, ModelError> {
        let delta = sub(point, self.origin);
        let ray = self.sides[i].ray;
        let station = dot(delta, ray);
        let offset = self.offset(i, j);
        // Measure the transverse error on the scale of the requested offset.
        let tol = (self.geometry.width * 1e-7).max(tolerance(length(offset)));
        if !station.is_finite() || length(sub(sub(delta, mul_scalar(ray, station)), offset)) > tol {
            return Err(invalid("bevel setback cannot be resolved at this vertex"));
        }
        if j == 0 || j == self.geometry.samples {
            let normal = self.normal(if j == 0 { i } else { self.next(i) });
            let inward = unit(offset)?;
            let setback = dot(delta, inward);
            if dot(delta, normal).abs() > tol
                || (setback - self.geometry.width).abs() > tol
                || setback <= 0.0
            {
                return Err(invalid(
                    "bevel width cannot be resolved on its support plane",
                ));
            }
        }
        Ok(station)
    }

    pub(super) fn material(&self, work: &mut Work<'_>) -> Result<MaterialSlotId, ModelError> {
        let mut result = MaterialSlotId(u32::MAX);
        let source = self.geometry.source;
        let first = source.vertex_outgoing()[self.id.0 as usize].expect("validated corner");
        let mut current = first;
        loop {
            work.step(1)?;
            let edge = source.half_edges()[current.0 as usize];
            result = result.min(source.faces[edge.face.0 as usize].meta.material);
            current = source.half_edges()[edge.twin.expect("validated twin").0 as usize].next;
            if current == first {
                return Ok(result);
            }
        }
    }
}

pub(super) struct Weld {
    first: usize,
}

impl Weld {
    pub(super) fn new(arena: &Arena) -> Self {
        Self {
            first: arena.points.len(),
        }
    }

    pub(super) fn point(
        &self,
        vertex: &Vertex<'_, '_>,
        delta: Vec3D,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<VertId, ModelError> {
        let point = add(vertex.origin, delta);
        let eps = vertex.eps.min(vertex.geometry.width * 1e-8);
        if length(delta) <= eps && length(sub(point, vertex.origin)) <= eps {
            return Ok(vertex.id);
        }
        for (i, &existing) in arena.points.iter().enumerate().skip(self.first) {
            work.step(1)?;
            if length(sub(point, existing)) <= eps {
                return Ok(VertId(i as u32));
            }
        }
        arena.push(point, vertex.id, work)
    }
}

pub(super) fn tolerance(scale: f64) -> f64 {
    scale * (64.0 * f64::EPSILON)
}

pub(super) fn unit(vector: Vec3D) -> Result<Vec3D, ModelError> {
    let norm = length(vector);
    if !norm.is_finite() || norm <= 0.0 {
        return Err(invalid("degenerate bevel direction"));
    }
    Ok(mul_scalar(vector, 1.0 / norm))
}

pub(super) fn intersect_planes(
    normals: [Vec3D; 3],
    distances: [f64; 3],
    min_det: f64,
) -> Option<Vec3D> {
    let [a, b, c] = normals;
    let [x, y, z] = distances;
    let bc = cross(b, c);
    let det = dot(a, bc);
    (det.abs() > min_det).then(|| {
        mul_scalar(
            add(
                add(mul_scalar(bc, x), mul_scalar(cross(c, a), y)),
                mul_scalar(cross(a, b), z),
            ),
            1.0 / det,
        )
    })
}

/// Closest stations on two unit-direction rails with the same local origin.
pub(super) fn closest_rails(a: Vec3D, u: Vec3D, b: Vec3D, v: Vec3D) -> Option<[f64; 2]> {
    let axis = cross(u, v);
    let divisor = dot(axis, axis);
    if divisor <= 1e-18 {
        return None;
    }
    let offset = sub(b, a);
    Some([
        dot(cross(offset, v), axis) / divisor,
        dot(cross(offset, u), axis) / divisor,
    ])
}

#[cfg(test)]
mod tests {
    use crate::csg::CsgControl;
    use crate::lower::smooth_corner_normals;
    use crate::primitives::make_box;
    use crate::selector::{AdjacentFaceMatch, EdgeSelector, SelectorAssertion};
    use crate::{ModelBudget, ModelLedger};

    use super::*;
    use crate::ops::make_bevel_edges;

    #[test]
    fn collinear_miters_split_normals_at_coplanar_source_creases() {
        let mut source = make_box([4.0; 3]).unwrap();
        for i in 0..4 {
            let [_, y, z] = source.positions[2 * i];
            source.positions.push([1.0, y, z]);
        }
        for i in 2..6 {
            let mut right = source.faces[i].clone();
            for (left, right) in source.faces[i].corners.iter_mut().zip(&mut right.corners) {
                let id = left.vertex.0;
                let midpoint = VertId(8 + id / 2);
                if id.is_multiple_of(2) {
                    right.vertex = midpoint;
                } else {
                    left.vertex = midpoint;
                }
            }
            source.faces.push(right);
        }
        for face in &mut source.faces {
            face.meta.smoothing_group = 1;
            let basis = face.meta.uv_basis.unwrap();
            for corner in &mut face.corners {
                corner.uv0 = basis.project(source.positions[corner.vertex.0 as usize]);
            }
        }
        source.rebuild_adjacency().unwrap();
        let selector = EdgeSelector::And(vec![
            EdgeSelector::FaceTag {
                tag: "cap_top".into(),
                match_mode: AdjacentFaceMatch::Any,
            },
            EdgeSelector::DihedralAngleGt(1.0),
        ]);

        let mut groups = source.clone();
        groups.faces[1].meta.smoothing_group = 2;
        for face in &mut groups.faces[6..] {
            face.meta.smoothing_group = 2;
        }
        let mut hard = source.clone();
        for [a, b] in [[8, 9], [9, 11], [11, 10], [10, 8]] {
            hard.mark_hard_edge(VertId(a), VertId(b));
        }

        for (source, sharp) in [(&source, false), (&groups, true), (&hard, true)] {
            let out = make_bevel_edges(
                source,
                &selector,
                0.25,
                3,
                &SelectorAssertion::ExactCount(6),
                &mut ModelLedger::new(&ModelBudget::default()),
                None,
            )
            .unwrap();
            let bevel = out.tags.get("bevel").unwrap();
            let mut triangles = Vec::new();
            let mut groups = Vec::new();
            let mut strips = Vec::new();
            for (i, face) in out.faces.iter().enumerate() {
                for tri in out.triangulate_face(FaceId(i as u32)).unwrap() {
                    triangles.push(tri.map(|i| face.corners[i].vertex.0));
                    groups.push((0, face.meta.smoothing_group));
                    strips.push(face.meta.tags.contains(&bevel));
                }
            }
            let normals = smooth_corner_normals(
                &out.positions,
                &triangles,
                &groups,
                180.0,
                out.hard_edges(),
                CsgControl::default(),
            )
            .unwrap();
            let mut miters = 0;
            let mut distinct_normals = false;
            for edge in out.edges() {
                if !edge
                    .vertices
                    .iter()
                    .all(|v| out.positions[v.0 as usize][0] == 1.0)
                {
                    continue;
                }
                let incidences: Vec<_> = triangles
                    .iter()
                    .zip(&normals)
                    .zip(&strips)
                    .filter_map(|((triangle, normals), &strip)| {
                        let [a, b] = edge
                            .vertices
                            .map(|v| triangle.iter().position(|&id| id == v.0));
                        strip.then_some([normals[a?], normals[b?]])
                    })
                    .collect();
                if let [a, b] = incidences.as_slice() {
                    miters += 1;
                    assert_eq!(out.hard_edges().contains(&edge.vertices), sharp);
                    distinct_normals |= a
                        .iter()
                        .zip(b)
                        .any(|(&a, &b)| length(sub(a.map(f64::from), b.map(f64::from))) > 1e-3);
                }
            }
            assert_eq!(miters, 6);
            assert_eq!(distinct_normals, sharp);
        }
    }
}
