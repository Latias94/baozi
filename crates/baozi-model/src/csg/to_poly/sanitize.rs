use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use crate::budget::product;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, dot, length, normalize, sub};
use crate::mesh::{
    Corner, CornerNormalEdits, EdgeMarks, Face, FaceId, PolyMesh, VertId, canonical_edge,
};
use crate::socket::Aabb64;

use super::super::provenance::charge_interner;
use super::patch::{AffineUv, Plane, area_vector};
use super::{FaceKey, Work, compact_positions, is_feature, search_cost, triangle_corners};

type Edge = [VertId; 2];
type Candidates = BTreeSet<(u64, Edge)>;

pub(super) fn sanitize_micro_edges(
    mesh: &PolyMesh,
    keys: &[FaceKey],
    component_count: usize,
    work: &mut Work<'_, '_>,
) -> Result<Option<(PolyMesh, Vec<FaceKey>)>, ModelError> {
    let mut bounds = Aabb64::from_point(mesh.positions[0]);
    for &position in &mesh.positions {
        work.step(1)?;
        bounds.expand(position);
    }
    let threshold = 1e-5_f64.min(1e-4 * length(sub(bounds.max, bounds.min)));
    let mut candidates = Candidates::new();
    for edge in mesh.edges() {
        schedule(mesh, edge.vertices, threshold, &mut candidates, work)?;
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    let mut local = LocalMesh::new(mesh, keys, &candidates, work)?;
    let mut collapses = 0;
    while !candidates.is_empty() {
        work.step(search_cost(candidates.len()))?;
        let (_, edge) = candidates.pop_first().expect("checked candidate queue");
        if local.collapse(edge, threshold, &mut candidates, work)? {
            collapses += 1;
        }
    }
    if collapses == 0 {
        return Ok(None);
    }
    let (candidate, keys) = local.rebuild(mesh.faces.len() - 2 * collapses, work)?;
    Ok(accept_candidate(candidate, component_count, work)?.map(|mesh| (mesh, keys)))
}

fn accept_candidate(
    candidate: PolyMesh,
    component_count: usize,
    work: &mut Work<'_, '_>,
) -> Result<Option<PolyMesh>, ModelError> {
    match work.validate_rebuild(&candidate, component_count) {
        Ok(()) => Ok(Some(candidate)),
        Err(error) if error.kind == ModelErrorKind::NonManifoldInput => {
            work.control.check()?;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn schedule(
    mesh: &PolyMesh,
    edge: Edge,
    threshold: f64,
    candidates: &mut Candidates,
    work: &mut Work<'_, '_>,
) -> Result<(), ModelError> {
    work.step(1)?;
    let [a, b] = edge.map(|v| mesh.positions[v.0 as usize]);
    let len = length(sub(b, a));
    if len < threshold {
        work.step(search_cost(candidates.len()))?;
        let item = (len.to_bits(), edge);
        if !candidates.contains(&item) {
            work.ledger.charge_memory(64)?;
            candidates.insert(item);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Triangle {
    corners: [Corner; 3],
    marks: [EdgeMarks; 3],
}

impl Triangle {
    fn vertices(self) -> [VertId; 3] {
        self.corners.map(|corner| corner.vertex)
    }

    fn side(self, i: usize) -> Edge {
        canonical_edge(self.corners[i].vertex, self.corners[(i + 1) % 3].vertex)
    }

    fn points(self, mesh: &PolyMesh) -> [Vec3D; 3] {
        self.vertices().map(|v| mesh.positions[v.0 as usize])
    }

    fn uvs(self) -> [[f32; 2]; 3] {
        self.corners.map(|corner| corner.uv0)
    }
}

struct LocalMesh<'a> {
    source: &'a PolyMesh,
    keys: &'a [FaceKey],
    triangles: Vec<Option<Triangle>>,
    fans: Vec<BTreeSet<usize>>,
    short_neighbors: Vec<BTreeSet<VertId>>,
}

impl<'a> LocalMesh<'a> {
    fn new(
        source: &'a PolyMesh,
        keys: &'a [FaceKey],
        candidates: &Candidates,
        work: &mut Work<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut fans = work.vec(source.positions.len())?;
        fans.resize_with(source.positions.len(), BTreeSet::new);
        let mut triangles = work.vec(source.faces.len())?;
        work.ledger
            .charge_buffer(product(source.faces.len(), 3)?, 64)?;
        for face in 0..source.faces.len() {
            work.step(3)?;
            let corners = triangle_corners(source, face);
            let marks = std::array::from_fn(|i| {
                source.edge_marks([corners[i].vertex, corners[(i + 1) % 3].vertex])
            });
            triangles.push(Some(Triangle { corners, marks }));
            for corner in corners {
                fans[corner.vertex.0 as usize].insert(face);
            }
        }
        let mut short_neighbors = work.vec(source.positions.len())?;
        short_neighbors.resize_with(source.positions.len(), BTreeSet::new);
        let mut local = Self {
            source,
            keys,
            triangles,
            fans,
            short_neighbors,
        };
        for &(_, [a, b]) in candidates {
            local.index_short_edge(a, b, work)?;
        }
        Ok(local)
    }

    fn index_short_edge(
        &mut self,
        a: VertId,
        b: VertId,
        work: &mut Work<'_, '_>,
    ) -> Result<(), ModelError> {
        for (from, to) in [(a, b), (b, a)] {
            let neighbors = &mut self.short_neighbors[from.0 as usize];
            work.step(search_cost(neighbors.len()))?;
            if !neighbors.contains(&to) {
                work.ledger.charge_memory(64)?;
                neighbors.insert(to);
            }
        }
        Ok(())
    }

    fn collapse(
        &mut self,
        [a, b]: Edge,
        threshold: f64,
        candidates: &mut Candidates,
        work: &mut Work<'_, '_>,
    ) -> Result<bool, ModelError> {
        let neighbors = &self.short_neighbors[a.0 as usize];
        work.step(search_cost(neighbors.len()))?;
        if !neighbors.contains(&b) {
            return Ok(false);
        }
        let a_fan = &self.fans[a.0 as usize];
        let b_fan = &self.fans[b.0 as usize];
        work.step(product(
            a_fan.len().min(b_fan.len()),
            search_cost(a_fan.len().max(b_fan.len())),
        )?)?;
        let mut incident = a_fan.intersection(b_fan);
        let (Some(&first), Some(&second), None) =
            (incident.next(), incident.next(), incident.next())
        else {
            // The endpoints may have lost this edge in an earlier collapse.
            return Ok(false);
        };
        let [first_opposite, second_opposite] = [first, second].map(|face| {
            self.triangle(face)
                .vertices()
                .into_iter()
                .find(|&v| v != a && v != b)
                .expect("opposite corner")
        });
        let a_link = self.link(a, work)?;
        let b_link = self.link(b, work)?;
        if !a_link.can_join(&b_link, [first_opposite, second_opposite], work)? {
            return Ok(false);
        }
        let (keep, moved, moved_link) = if b_link.pinned {
            (b, a, &a_link)
        } else {
            (a, b, &b_link)
        };
        if self.source.has_corner_normals() {
            // Collapsing a vertex removes its source barycentric sample. Keep
            // the cut intact where the moved fan carries projected normals.
            for &face in &self.fans[moved.0 as usize] {
                work.step(1)?;
                if self.source.face_has_corner_normals(FaceId(face as u32)) {
                    return Ok(false);
                }
            }
        }
        let Some(uv0) = self.homogeneous_uv([a, b], keep, work)? else {
            return Ok(false);
        };
        let kept_point = self.source.positions[keep.0 as usize];
        if !self.geometrically_safe(keep, moved, kept_point, work)? {
            return Ok(false);
        }
        self.move_vertex(keep, moved, uv0, work)?;
        for vertex in std::mem::take(&mut self.short_neighbors[moved.0 as usize]) {
            let neighbors = &mut self.short_neighbors[vertex.0 as usize];
            work.step(search_cost(neighbors.len()))?;
            neighbors.remove(&moved);
        }
        for &vertex in &moved_link.vertices {
            work.step(1)?;
            if vertex != keep
                && length(sub(self.source.positions[vertex.0 as usize], kept_point)) < threshold
            {
                self.index_short_edge(keep, vertex, work)?;
            }
        }
        // Only endpoints whose incident face sets changed can gain a legal candidate.
        for &vertex in a_link.vertices.union(&b_link.vertices) {
            work.step(1)?;
            for &other in &self.short_neighbors[vertex.0 as usize] {
                schedule(
                    self.source,
                    canonical_edge(vertex, other),
                    threshold,
                    candidates,
                    work,
                )?;
            }
        }
        Ok(true)
    }

    fn triangle(&self, face: usize) -> Triangle {
        self.triangles[face].expect("active face in vertex fan")
    }

    fn link(&self, vertex: VertId, work: &mut Work<'_, '_>) -> Result<Link, ModelError> {
        let fan = &self.fans[vertex.0 as usize];
        work.ledger.charge_buffer(fan.len(), 3 * 64)?;
        let mut link = Link::default();
        for &face in fan {
            work.step(3 * search_cost(fan.len()))?;
            let triangle = self.triangle(face);
            for i in 0..3 {
                let edge = triangle.side(i);
                if edge.contains(&vertex) {
                    let marks = triangle.marks[i];
                    link.pinned |=
                        is_feature(marks) || marks.contains(EdgeMarks::TRIANGULATION_DIAGONAL);
                } else {
                    link.vertices.extend(edge);
                    link.edges.insert(edge);
                }
            }
        }
        Ok(link)
    }

    fn homogeneous_uv(
        &self,
        [a, b]: Edge,
        keep: VertId,
        work: &mut Work<'_, '_>,
    ) -> Result<Option<[f32; 2]>, ModelError> {
        let faces = || {
            self.fans[a.0 as usize]
                .union(&self.fans[b.0 as usize])
                .copied()
        };
        let mut seed = None;
        for face in faces() {
            work.step(1)?;
            let area = length(area_vector(self.triangle(face).points(self.source)));
            if seed.is_none_or(|(_, largest)| area > largest) {
                seed = Some((face, area));
            }
        }
        let (seed, _) = seed.expect("edge has two incident faces");
        let meta = &self.source.faces[seed].meta;
        let tri = self.triangle(seed);
        let Some(plane) = Plane::new(tri.points(self.source)) else {
            return Ok(None);
        };
        let Some(uv) = AffineUv::fit(tri.points(self.source), tri.uvs(), meta.uv_basis) else {
            return Ok(None);
        };
        let mut vertex_uvs = BTreeMap::new();
        for face in faces() {
            work.step(1)?;
            let tri = self.triangle(face);
            let points = tri.points(self.source);
            let Some(other) = Plane::new(points) else {
                return Ok(None);
            };
            if self.keys[face] != self.keys[seed] || !plane.contains(points, other.normal) {
                return Ok(None);
            }
            work.step(meta.tags.len())?;
            work.step(meta.origins.len())?;
            if *meta != self.source.faces[face].meta || !uv.matches(points, tri.uvs()) {
                return Ok(None);
            }
            // The affine fit allows rounding, so check for corner UV seams separately.
            for corner in tri.corners {
                work.step(search_cost(vertex_uvs.len()))?;
                match vertex_uvs.entry(corner.vertex) {
                    Entry::Occupied(entry) if *entry.get() != corner.uv0 => return Ok(None),
                    Entry::Occupied(_) => {}
                    Entry::Vacant(entry) => {
                        work.ledger.charge_memory(64)?;
                        entry.insert(corner.uv0);
                    }
                }
            }
        }
        let kept_uv = vertex_uvs[&keep];
        let projected = uv
            .project(self.source.positions[keep.0 as usize])
            .map(|value| value as f32);
        Ok((projected == kept_uv && projected.into_iter().all(f32::is_finite)).then_some(kept_uv))
    }

    fn geometrically_safe(
        &self,
        keep: VertId,
        moved: VertId,
        kept_point: Vec3D,
        work: &mut Work<'_, '_>,
    ) -> Result<bool, ModelError> {
        for &face in &self.fans[moved.0 as usize] {
            work.step(1)?;
            let triangle = self.triangle(face);
            let vertices = triangle.vertices();
            if vertices.contains(&keep) {
                continue;
            }
            let mut points = triangle.points(self.source);
            let Some(old) = Plane::new(points) else {
                return Ok(false);
            };
            if dot(old.normal, sub(kept_point, old.origin)).abs() > 1e-7 {
                return Ok(false);
            }
            let corner = vertices
                .iter()
                .position(|&v| v == moved)
                .expect("incident vertex");
            points[corner] = kept_point;
            let area_vector = area_vector(points);
            let area = 0.5 * length(area_vector);
            if !area.is_finite()
                || area <= 1e-12
                || normalize(area_vector).is_none_or(|normal| dot(normal, old.normal) <= 0.999999)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn move_vertex(
        &mut self,
        keep: VertId,
        moved: VertId,
        uv0: [f32; 2],
        work: &mut Work<'_, '_>,
    ) -> Result<(), ModelError> {
        let fan = std::mem::take(&mut self.fans[moved.0 as usize]);
        for face in fan {
            work.step(1)?;
            let mut triangle = self.triangle(face);
            let vertices = triangle.vertices();
            if vertices.contains(&keep) {
                for vertex in vertices.into_iter().filter(|&v| v != moved) {
                    let fan = &mut self.fans[vertex.0 as usize];
                    work.step(search_cost(fan.len()))?;
                    fan.remove(&face);
                }
                self.triangles[face] = None;
            } else {
                let corner = vertices
                    .iter()
                    .position(|&v| v == moved)
                    .expect("incident vertex");
                let fan = &mut self.fans[keep.0 as usize];
                work.step(search_cost(fan.len()))?;
                work.ledger.charge_memory(64)?;
                fan.insert(face);
                triangle.corners[corner] = Corner { vertex: keep, uv0 };
                self.triangles[face] = Some(triangle);
            }
        }
        Ok(())
    }

    fn rebuild(
        &self,
        count: usize,
        work: &mut Work<'_, '_>,
    ) -> Result<(PolyMesh, Vec<FaceKey>), ModelError> {
        work.charge_mesh(self.source.positions.len(), count, product(count, 3)?)?;
        charge_interner(work.ledger, &self.source.tags, work.control)?;
        charge_interner(work.ledger, &self.source.origins, work.control)?;
        let mut faces = Vec::with_capacity(count);
        let mut normals = CornerNormalEdits::default();
        let mut keys = work.vec(count)?;
        for (id, triangle) in self.triangles.iter().enumerate() {
            work.step(1)?;
            let Some(triangle) = triangle else { continue };
            for (corner, normal) in self.source.face_corner_normals(FaceId(id as u32)) {
                normals.push(
                    FaceId(faces.len() as u32),
                    corner,
                    Some(normal),
                    work.ledger,
                )?;
            }
            faces.push(Face {
                corners: triangle.corners.to_vec(),
                meta: work.clone_meta(&self.source.faces[id].meta)?,
            });
            keys.push(self.keys[id]);
        }
        let (positions, _) = compact_positions(&self.source.positions, &mut faces, work)?;
        work.ledger.charge_geometry(positions.len(), count)?;
        let mut candidate =
            PolyMesh::new_with_control(positions, faces, self.source.tags.clone(), work.control)?;
        candidate.origins = self.source.origins.clone();
        normals.apply(&mut candidate, work.ledger, work.control)?;
        for (id, triangle) in self.triangles.iter().flatten().enumerate() {
            work.step(3)?;
            let corners = triangle_corners(&candidate, id);
            for (i, marks) in triangle.marks.into_iter().enumerate() {
                if !marks.is_empty() {
                    candidate.mark_edge_categories(
                        corners[i].vertex,
                        corners[(i + 1) % 3].vertex,
                        marks,
                    );
                }
            }
        }
        Ok((candidate, keys))
    }
}

#[derive(Default)]
struct Link {
    vertices: BTreeSet<VertId>,
    edges: BTreeSet<Edge>,
    pinned: bool,
}

impl Link {
    fn can_join(
        &self,
        other: &Self,
        [a, b]: Edge,
        work: &mut Work<'_, '_>,
    ) -> Result<bool, ModelError> {
        if self.pinned && other.pinned || a == b {
            return Ok(false);
        }
        work.step(self.vertices.len())?;
        work.step(other.vertices.len())?;
        let count = self.vertices.intersection(&other.vertices).take(3).count();
        // The edge link is exactly its two opposite vertices. Shared link edges
        // would create a duplicate opposite face even when the vertex count is two.
        Ok(count == 2
            && !(self.edges.contains(&canonical_edge(a, b))
                && other.edges.contains(&canonical_edge(a, b))))
    }
}

#[cfg(test)]
#[path = "../../../tests/m9_csg_recovery/sanitize.rs"]
mod tests;
