use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::budget::overflow;
use crate::material::{FaceMeta, PlanarUvBasis, TagId, TagInterner};
use crate::math::{Vec3D, add, cross, length, mul_scalar, sub};
use crate::mesh::{Corner, EdgeId, Face, FaceId, PolyMesh, VertId};

use super::super::charge_mesh;
use super::{Cut, Work, charge_source_tags, charge_tag_name, invalid, unit};
use crate::ModelError;

// Include tree nodes and spare slots in the estimated storage per map entry.
pub(super) const MAP_ENTRY_BYTES: usize = 256;

// Track each unselected original segment through the same intersections as
// the faces. This also carries construction-edge exclusions to their new IDs.
struct Segment {
    ends: [VertId; 2],
    original_length: f64,
    construction: bool,
}

pub(super) fn cut_mesh(
    source: &PolyMesh,
    cuts: &[Cut],
    selected: &[bool],
    eps: f64,
    work: &mut Work<'_>,
) -> Result<PolyMesh, ModelError> {
    let face_capacity = source
        .faces
        .len()
        .checked_add(cuts.len())
        .ok_or_else(overflow)?;
    work.ledger
        .charge_buffer(source.positions.len(), size_of::<Vec3D>())?;
    work.ledger
        .charge_buffer(face_capacity, size_of::<Face>())?;
    work.ledger
        .charge_buffer(source.half_edges().len(), size_of::<Corner>())?;
    work.ledger
        .charge_buffer(source.edges().len(), size_of::<Segment>())?;
    charge_source_tags(source, work.ledger, work.control)?;
    let mut positions = source.positions.clone();
    let mut faces = Vec::with_capacity(face_capacity);
    for face in &source.faces {
        work.step(face.corners.len())?;
        faces.push(face.clone());
    }
    let mut tags = source.tags.clone();
    let mut segments = Vec::with_capacity(source.edges().len());
    for (index, edge) in source.edges().iter().enumerate() {
        work.step(1)?;
        if !selected[index] {
            let [a, b] = edge.vertices.map(|v| positions[v.0 as usize]);
            segments.push(Segment {
                ends: edge.vertices,
                original_length: length(sub(a, b)),
                construction: source.is_construction_edge(EdgeId(index as u32)),
            });
        }
    }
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
            plane.clip_face(face, work)?;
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
            let remaining = length(sub(p, q));
            if remaining <= eps {
                return Err(invalid("bevel collapses an unselected edge"));
            }
            if remaining < segment.original_length * 1e-4 {
                return Err(invalid(
                    "bevel leaves insufficient clearance on an unselected edge",
                ));
            }
        }
        faces.push(plane.cap(cut, &mut tags, work)?);
    }
    finish_mesh(source, positions, faces, tags, &segments, work)
}

fn finish_mesh(
    source: &PolyMesh,
    positions: Vec<Vec3D>,
    mut faces: Vec<Face>,
    tags: TagInterner,
    segments: &[Segment],
    work: &mut Work<'_>,
) -> Result<PolyMesh, ModelError> {
    work.ledger
        .charge_buffer(positions.len(), size_of::<Option<VertId>>())?;
    let mut ids = vec![None; positions.len()];
    let mut vertex_count = 0;
    let mut corner_count = 0;
    for face in &mut faces {
        work.step(face.corners.len())?;
        corner_count += face.corners.len();
        for corner in &mut face.corners {
            let i = corner.vertex.0 as usize;
            let id = ids[i].get_or_insert_with(|| {
                let id = VertId(vertex_count as u32);
                vertex_count += 1;
                id
            });
            corner.vertex = *id;
        }
    }
    // Reserve the final positions and topology together using the exact output counts.
    charge_mesh(work.ledger, vertex_count, faces.len(), corner_count)?;
    let mut compact = vec![[0.0; 3]; vertex_count];
    for (points, ids) in positions.chunks(256).zip(ids.chunks(256)) {
        work.step(points.len())?;
        for (&point, &id) in points.iter().zip(ids) {
            if let Some(id) = id {
                compact[id.0 as usize] = point;
            }
        }
    }
    let mut mesh = PolyMesh::new(compact, faces, tags)?;
    for segment in segments {
        work.step(1)?;
        if segment.construction
            && let [Some(a), Some(b)] = segment.ends.map(|v| ids[v.0 as usize])
        {
            work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
            mesh.mark_construction_edge(a, b);
        }
    }
    restore_tessellations(source, &mut mesh, &ids, work)?;
    mesh.validate_surface_mesh_with_control(work.ledger, work.control)?;
    Ok(mesh)
}

fn restore_tessellations(
    source: &PolyMesh,
    mesh: &mut PolyMesh,
    ids: &[Option<VertId>],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    for (index, original) in source.faces.iter().enumerate() {
        let id = FaceId(index as u32);
        let corners = &mesh.faces[index].corners;
        work.step(original.corners.len())?;
        if source.has_tessellation(id)
            && corners.len() == original.corners.len()
            && original
                .corners
                .iter()
                .zip(corners)
                .all(|(a, b)| ids[a.vertex.0 as usize] == Some(b.vertex))
        {
            work.ledger.charge_buffer(
                corners.len() - 2,
                size_of::<[usize; 3]>() + size_of::<[u32; 3]>(),
            )?;
            let local_tris = source
                .triangulate_face_with_control(id, work.control)?
                .into_iter()
                .map(|triangle| triangle.map(|corner| corner as u32))
                .collect();
            mesh.set_face_tessellation(id, local_tris)?;
        }
    }
    Ok(())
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
        // Vertices added while clipping this plane lie on it.
        self.distances.get(v.0 as usize).copied().unwrap_or(0.0)
    }

    fn clip_face(&mut self, face: &mut Face, work: &mut Work<'_>) -> Result<(), ModelError> {
        let capacity = face.corners.len().checked_add(1).ok_or_else(overflow)?;
        work.ledger.charge_buffer(capacity, size_of::<Corner>())?;
        let mut clipped = Vec::with_capacity(capacity);
        for (&a, &b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
            work.step(1)?;
            let da = self.distance(a.vertex);
            let db = self.distance(b.vertex);
            if da <= 0.0 {
                work.reserve_one(&mut clipped)?;
                clipped.push(a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                let t = da / (da - db);
                let id = match self.intersections.entry(key(a.vertex, b.vertex)) {
                    Entry::Occupied(hit) => *hit.get(),
                    Entry::Vacant(slot) => {
                        let p = self.positions[a.vertex.0 as usize];
                        let q = self.positions[b.vertex.0 as usize];
                        let v =
                            VertId(u32::try_from(self.positions.len()).map_err(|_| overflow())?);
                        work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                        work.reserve_one(self.positions)?;
                        self.positions.push(add(p, mul_scalar(sub(q, p), t)));
                        *slot.insert(v)
                    }
                };
                let uv0 = match face.meta.uv_basis {
                    Some(basis) => basis.project(self.positions[id.0 as usize]),
                    None => std::array::from_fn(|i| {
                        (f64::from(a.uv0[i]) * (1.0 - t) + f64::from(b.uv0[i]) * t) as f32
                    }),
                };
                work.reserve_one(&mut clipped)?;
                clipped.push(Corner { vertex: id, uv0 });
            }
        }
        if clipped.len() < 3 || !clipped.iter().any(|c| self.distance(c.vertex) < 0.0) {
            return Err(invalid(
                "bevel consumes an original face or an earlier bevel face",
            ));
        }
        for (a, b) in clipped.iter().zip(clipped.iter().cycle().skip(1)) {
            work.step(1)?;
            if self.distance(a.vertex) == 0.0 && self.distance(b.vertex) == 0.0 {
                match self.boundary.entry(b.vertex) {
                    Entry::Occupied(_) => {
                        return Err(invalid("bevel cut has ambiguous cap boundary"));
                    }
                    Entry::Vacant(slot) => {
                        work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                        slot.insert(a.vertex);
                    }
                }
            }
        }
        face.corners = clipped;
        Ok(())
    }

    fn cap(
        mut self,
        cut: &Cut,
        tags: &mut TagInterner,
        work: &mut Work<'_>,
    ) -> Result<Face, ModelError> {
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
        work.ledger
            .charge_buffer(self.boundary.len(), size_of::<Corner>())?;
        let mut corners = Vec::with_capacity(self.boundary.len());
        let mut current = start;
        loop {
            work.step(1)?;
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
        if tags.get(cut.tag).is_none() {
            charge_tag_name(cut.tag, work.ledger)?;
        }
        work.ledger.charge_memory(size_of::<TagId>())?;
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
