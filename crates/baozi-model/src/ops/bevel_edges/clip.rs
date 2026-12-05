use std::collections::BTreeMap;

use crate::budget::overflow;
use crate::material::{FaceMeta, PlanarUvBasis, TagInterner};
use crate::math::{Vec3D, add, cross, length, mul_scalar, sub};
use crate::mesh::{Corner, EdgeId, Face, PolyMesh, VertId};

use super::{Cut, Work, invalid, unit};
use crate::ModelError;

// Track each unselected original segment through the same intersections as
// the faces. This also carries construction-edge exclusions to their new IDs.
struct Segment {
    ends: [VertId; 2],
    construction: bool,
}

pub(super) fn cut_mesh(
    source: &PolyMesh,
    cuts: &[Cut],
    selected: &[bool],
    eps: f64,
    work: &mut Work<'_>,
) -> Result<PolyMesh, ModelError> {
    work.ledger
        .charge_buffer(source.positions.len(), size_of::<Vec3D>())?;
    work.ledger
        .charge_buffer(source.faces.len() + cuts.len(), size_of::<Face>())?;
    work.ledger
        .charge_buffer(source.half_edges().len(), size_of::<Corner>())?;
    work.ledger
        .charge_buffer(source.edges().len(), size_of::<Segment>())?;
    let mut positions = source.positions.clone();
    let mut faces = source.faces.clone();
    let mut tags = source.tags.clone();
    let mut segments: Vec<_> = source
        .edges()
        .iter()
        .enumerate()
        .filter(|(i, _)| !selected[*i])
        .map(|(i, e)| Segment {
            ends: e.vertices,
            construction: source.is_construction_edge(EdgeId(i as u32)),
        })
        .collect();
    for cut in cuts {
        work.ledger
            .charge_buffer(positions.len(), size_of::<f64>())?;
        let mut distances = Vec::with_capacity(positions.len());
        for points in positions.chunks(256) {
            work.step(points.len())?;
            distances.extend(points.iter().map(|&p| {
                let d = cut.distance(p);
                if d.abs() <= eps { 0.0 } else { d }
            }));
        }
        let mut plane = ClipPlane {
            positions: &mut positions,
            distances,
            intersections: BTreeMap::new(),
            boundary: BTreeMap::new(),
        };
        for face in &mut faces {
            work.step(face.corners.len())?;
            if face.corners.iter().all(|c| plane.distance(c.vertex) < 0.0) {
                continue;
            }
            work.ledger
                .charge_buffer(face.corners.len() + 1, size_of::<Corner>())?;
            plane.clip_face(face)?;
        }
        for segment in &mut segments {
            work.step(1)?;
            let [a, b] = segment.ends;
            let [da, db] = [a, b].map(|v| plane.distance(v));
            if da >= 0.0 && db >= 0.0 && (da > 0.0 || db > 0.0) {
                return Err(invalid("bevel consumes an unselected edge"));
            }
            if da > 0.0 || db > 0.0 {
                let id = plane
                    .intersections
                    .get(&key(a, b))
                    .ok_or_else(|| invalid("missing clipped edge"))?;
                if da > 0.0 {
                    segment.ends[0] = *id;
                } else {
                    segment.ends[1] = *id;
                }
            }
            let [p, q] = segment.ends.map(|v| plane.positions[v.0 as usize]);
            if length(sub(p, q)) <= eps {
                return Err(invalid("bevel collapses an unselected edge"));
            }
        }
        // Each cached crossing owns one shared vertex and one map entry.
        work.ledger.charge_buffer(
            plane.intersections.len(),
            size_of::<Vec3D>() + size_of::<([VertId; 2], VertId)>(),
        )?;
        faces.push(plane.cap(cut, &mut tags)?);
    }
    let mut compact = Vec::new();
    let mut ids = vec![None; positions.len()];
    for face in &mut faces {
        work.step(face.corners.len())?;
        for corner in &mut face.corners {
            let i = corner.vertex.0 as usize;
            let id = ids[i].get_or_insert_with(|| {
                compact.push(positions[i]);
                VertId((compact.len() - 1) as u32)
            });
            corner.vertex = *id;
        }
    }
    work.ledger.charge_geometry(
        compact.len(),
        faces.iter().map(|f| f.corners.len() - 2).sum(),
    )?;
    let mut mesh = PolyMesh::new(compact, faces, tags)?;
    for segment in segments.into_iter().filter(|s| s.construction) {
        if let [Some(a), Some(b)] = segment.ends.map(|v| ids[v.0 as usize]) {
            mesh.mark_construction_edge(a, b);
        }
    }
    mesh.validate_surface_mesh(work.ledger, work.cancel)?;
    Ok(mesh)
}

fn key(a: VertId, b: VertId) -> [VertId; 2] {
    [a.min(b), a.max(b)]
}

struct ClipPlane<'a> {
    positions: &'a mut Vec<Vec3D>,
    distances: Vec<f64>,
    intersections: BTreeMap<[VertId; 2], VertId>,
    boundary: BTreeMap<VertId, VertId>,
}

impl ClipPlane<'_> {
    fn distance(&self, v: VertId) -> f64 {
        self.distances[v.0 as usize]
    }

    fn clip_face(&mut self, face: &mut Face) -> Result<(), ModelError> {
        let mut clipped = Vec::with_capacity(face.corners.len() + 1);
        for (&a, &b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
            let da = self.distance(a.vertex);
            let db = self.distance(b.vertex);
            if da <= 0.0 {
                clipped.push(a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let t = da / (da - db);
                let id = match self.intersections.entry(key(a.vertex, b.vertex)) {
                    std::collections::btree_map::Entry::Occupied(hit) => *hit.get(),
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        let p = self.positions[a.vertex.0 as usize];
                        let q = self.positions[b.vertex.0 as usize];
                        let v =
                            VertId(u32::try_from(self.positions.len()).map_err(|_| overflow())?);
                        self.positions.push(add(p, mul_scalar(sub(q, p), t)));
                        self.distances.push(0.0);
                        *slot.insert(v)
                    }
                };
                let uv0 = match face.meta.uv_basis {
                    Some(basis) => basis.project(self.positions[id.0 as usize]),
                    None => std::array::from_fn(|i| {
                        (f64::from(a.uv0[i]) * (1.0 - t) + f64::from(b.uv0[i]) * t) as f32
                    }),
                };
                clipped.push(Corner { vertex: id, uv0 });
            }
        }
        if clipped.len() < 3 || !clipped.iter().any(|c| self.distance(c.vertex) < 0.0) {
            return Err(invalid(
                "bevel consumes an original face or an earlier bevel face",
            ));
        }
        for (a, b) in clipped.iter().zip(clipped.iter().cycle().skip(1)) {
            if self.distance(a.vertex) == 0.0
                && self.distance(b.vertex) == 0.0
                && self.boundary.insert(b.vertex, a.vertex).is_some()
            {
                return Err(invalid("bevel cut has ambiguous cap boundary"));
            }
        }
        face.corners = clipped;
        Ok(())
    }

    fn cap(mut self, cut: &Cut, tags: &mut TagInterner) -> Result<Face, ModelError> {
        let bad = || {
            invalid(format!(
                "{} cut did not produce a positive-area cap",
                cut.tag
            ))
        };
        let (&start, &next) = self.boundary.first_key_value().ok_or_else(bad)?;
        let origin = self.positions[start.0 as usize];
        let u_axis = unit(sub(self.positions[next.0 as usize], origin))?;
        let basis = PlanarUvBasis {
            origin,
            u_axis,
            v_axis: cross(cut.normal, u_axis),
            texels_per_meter: 1.0,
        };
        let mut corners = Vec::with_capacity(self.boundary.len());
        let mut current = start;
        loop {
            corners.push(Corner {
                vertex: current,
                uv0: basis.project(self.positions[current.0 as usize]),
            });
            current = self.boundary.remove(&current).ok_or_else(bad)?;
            if current == start {
                break;
            }
        }
        if !self.boundary.is_empty() || corners.len() < 3 {
            return Err(bad());
        }
        Ok(Face {
            corners,
            meta: FaceMeta {
                material: cut.material,
                tags: vec![tags.intern(cut.tag)],
                uv_basis: Some(basis),
                ..FaceMeta::default()
            },
        })
    }
}
