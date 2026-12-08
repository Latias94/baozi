//! Rebuild logical faces, keep finite seams, and transfer source attributes.

use std::collections::BTreeSet;

use crate::ModelError;
use crate::budget::{overflow, product};
use crate::material::{FaceMeta, MaterialSlotId, OriginSet, TagId, TagInterner};
use crate::math::{Vec3D, cross, dot, length, sub};
use crate::mesh::{Corner, EdgeId, Face, FaceId, HalfEdgeId, PolyMesh, VertId};

use super::super::{charge_mesh_with_prepaid_triangles, planar_face, quad_triangles};
use super::boundary_splits::{
    expand_corners, expanded, order_splits, push_unique, restore_marks, ring_has_splits,
};
use super::chamfer_uv::{Frames, planar_uv};
use super::geometry::{Geometry, Layout, Rail, Vertex, tolerance, unit};
use super::pinches::Pinches;
use super::seams::{self, Piece};
use super::uv::{Sampler, UvMap, order_chamfer};
use super::{
    Arena, MAP_ENTRY_BYTES, Marks, Owner, PrepaidGeometry, Work, charge_tag_interner,
    charge_tag_name, invalid, key, polygon,
};

pub(super) type BuiltMesh = (PolyMesh, Vec<VertId>, Vec<Owner>, usize);

struct Retained {
    piece: Piece,
    support: FaceId,
}

struct Output {
    faces: Vec<Face>,
    owners: Vec<Owner>,
    untouched: Vec<Option<FaceId>>,
    tags: TagInterner,
    bevel_face: TagId,
    bevel_sg: u32,
    frames: Option<Frames>,
}

pub(super) fn build(
    geometry: &Geometry<'_>,
    layout: &Layout,
    mut arena: Arena,
    components: usize,
    prepaid_geometry: PrepaidGeometry,
    work: &mut Work<'_>,
) -> Result<BuiltMesh, ModelError> {
    let mut retained = retained(geometry, layout, &mut arena, work)?;
    order_splits(&mut arena, work)?;
    let source = geometry.source;
    charge_tag_interner(&source.tags, work.ledger, work.control)?;
    charge_tag_interner(&source.origins, work.ledger, work.control)?;
    let mut tags = source.tags.clone();
    if tags.get("bevel_face").is_none() {
        charge_tag_name("bevel_face", work.ledger)?;
    }
    let mut output = Output {
        faces: work.vec(source.faces.len())?,
        owners: work.vec(source.faces.len())?,
        untouched: work.vec(source.faces.len())?,
        bevel_face: tags.intern("bevel_face"),
        tags,
        frames: Frames::build(geometry, layout, &arena, components, work)?,
        bevel_sg: if geometry.samples == 1 {
            0
        } else {
            smooth_group(source, work)?
        },
    };
    for record in &mut retained {
        work.step(1)?;
        output.add_retained(geometry, record, &mut arena, work)?;
    }
    let tag = output.tag("bevel", work)?;
    for rail in &geometry.rails {
        work.step(1)?;
        if let Some(rail) = rail {
            output.add_strip(geometry, layout, &arena, rail, tag, work)?;
        }
    }
    if !layout.patches.is_empty() {
        let tag = output.tag("bevel_corner", work)?;
        for patch in &layout.patches {
            work.step(1)?;
            for face in &patch.faces {
                work.step(1)?;
                let ids = expanded(face, &arena, work)?;
                output.add_generated(
                    &ids,
                    &arena,
                    Owner::Corner(patch.vertex),
                    output.meta(patch.material, tag, work)?,
                    work,
                )?;
            }
        }
    }
    output.finish(source, arena, components, prepaid_geometry, work)
}

fn retained(
    geometry: &Geometry<'_>,
    layout: &Layout,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Retained>, ModelError> {
    let source = geometry.source;
    let middle = common_edges(geometry, layout, arena, work)?;
    let mut retained = work.vec(geometry.supports.regions.len())?;
    for region in &geometry.supports.regions {
        work.step(1)?;
        let mut loops = work.vec(region.loops.len())?;
        for ring in &region.loops {
            work.step(1)?;
            let mut ids = work.vec(ring.len())?;
            for &half in ring {
                work.step(1)?;
                let path = path(source, layout, half);
                for &id in path {
                    work.step(1)?;
                    push_unique(&mut ids, id, work)?;
                }
                if let Some([start, end]) = middle[half.0 as usize] {
                    push_unique(&mut ids, start, work)?;
                    push_unique(&mut ids, end, work)?;
                }
            }
            if ids.len() > 1 && ids.first() == ids.last() {
                ids.pop();
            }
            loops.push(ids);
        }
        let normal = geometry.supports.normals[region.seed.0 as usize];
        let pinched = if region.faces.len() != 1 || !verbatim(source, region.seed, &loops, work)? {
            let pinches = Pinches::new(source, region, arena, work)?;
            polygon::validate_region(&arena.points, &loops, normal, Some(&pinches), work)?
        } else {
            false
        };
        for piece in seams::partition(source, region, loops, pinched, arena, work)? {
            work.step(1)?;
            let n = source.faces[piece.face.0 as usize].corners.len();
            if n >= 4
                && piece.uv.is_none()
                && !verbatim(source, piece.face, &piece.loops, work)?
                && UvMap::fit(source, piece.face, normal, work)?.is_none()
            {
                for piece in seams::partition_uvs(source, piece, arena, work)? {
                    work.step(1)?;
                    work.reserve_one(&mut retained)?;
                    retained.push(Retained {
                        piece,
                        support: region.seed,
                    });
                }
            } else {
                work.reserve_one(&mut retained)?;
                retained.push(Retained {
                    piece,
                    support: region.seed,
                });
            }
        }
    }
    // Seam partitioning can return a 1:1 survivor after faces with higher
    // source IDs. Keep source arena order without reordering equal-ID pieces.
    work.sort(retained.len())?;
    work.ledger
        .charge_buffer(retained.len(), size_of::<Retained>())?;
    retained.sort_by_key(|record| record.piece.face);
    Ok(retained)
}

fn path<'a>(source: &'a PolyMesh, layout: &'a Layout, half: HalfEdgeId) -> &'a [VertId] {
    layout.paths[half.0 as usize]
        .as_deref()
        .unwrap_or_else(|| std::slice::from_ref(&source.half_edges()[half.0 as usize].origin))
}

fn common_edges(
    geometry: &Geometry<'_>,
    layout: &Layout,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Option<[VertId; 2]>>, ModelError> {
    let source = geometry.source;
    let count = source.half_edges().len();
    let mut next = work.vec(count)?;
    next.resize(count, None);
    for region in &geometry.supports.regions {
        work.step(1)?;
        for ring in &region.loops {
            work.step(1)?;
            for [&a, &b] in polygon::edges(ring) {
                work.step(1)?;
                next[a.0 as usize] = Some(b);
            }
        }
    }
    let mut middle = work.vec(count)?;
    middle.resize(count, None);
    for i in 0..source.edges().len() {
        work.step(1)?;
        if geometry.rails[i].is_some() {
            continue;
        }
        let id = EdgeId(i as u32);
        let &[a, b] = source.edge_half_edges(id).expect("validated edge") else {
            unreachable!("validated edge pair");
        };
        let (Some(a_next), Some(b_next)) = (next[a.0 as usize], next[b.0 as usize]) else {
            continue;
        };
        let source_a = source.half_edges()[a.0 as usize];
        let [p, q] =
            [source_a.origin, source_a.destination].map(|id| source.positions[id.0 as usize]);
        let d = sub(q, p);
        let original_length = length(d);
        let direction = unit(d)?;
        let ends = |h, n| {
            [
                *path(source, layout, h).last().expect("corner path"),
                path(source, layout, n)[0],
            ]
        };
        let [a0, a1] = ends(a, a_next);
        let [b1, b0] = ends(b, b_next);
        for point in [a0, b0, a1, b1] {
            work.step(1)?;
            let delta = sub(arena.points[point.0 as usize], p);
            let tol = tolerance(original_length).max(1e-7 * geometry.width);
            if length(cross(delta, direction)) > tol {
                return Err(invalid(
                    "bevel moves an unselected edge off its supporting line",
                ));
            }
        }
        let at = |id: VertId| dot(sub(arena.points[id.0 as usize], p), direction);
        let start = if at(a0) >= at(b0) { a0 } else { b0 };
        let end = if at(a1) <= at(b1) { a1 } else { b1 };
        let remaining = at(end) - at(start);
        if remaining <= tolerance(original_length) || remaining < 1e-4 * original_length {
            let vertex = if at(start) >= original_length - at(end) {
                source_a.origin
            } else {
                source_a.destination
            };
            return Err(Vertex::new(geometry, vertex, work)?
                .clearance_error("bevel leaves insufficient clearance"));
        }
        middle[a.0 as usize] = Some([start, end]);
        middle[b.0 as usize] = Some([end, start]);
        let marks = geometry.marks(id);
        for [a, b] in [[a0, start], [b0, start], [start, end], [end, a1], [end, b1]] {
            work.step(1)?;
            arena.mark(a, b, marks, work)?;
        }
    }
    Ok(middle)
}

fn verbatim(
    source: &PolyMesh,
    face: FaceId,
    loops: &[Vec<VertId>],
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let corners = &source.faces[face.0 as usize].corners;
    let [ring] = loops else {
        return Ok(false);
    };
    if corners.len() != ring.len() {
        return Ok(false);
    }
    let mut start = None;
    for (i, &id) in ring.iter().enumerate() {
        work.step(1)?;
        if id == corners[0].vertex {
            start = Some(i);
            break;
        }
    }
    let Some(start) = start else {
        return Ok(false);
    };
    let cycle = ring[start..].iter().chain(&ring[..start]);
    for (corner, &id) in corners.iter().zip(cycle) {
        work.step(1)?;
        if corner.vertex != id {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Output {
    fn tag(&mut self, name: &str, work: &mut Work<'_>) -> Result<TagId, ModelError> {
        if self.tags.get(name).is_none() {
            charge_tag_name(name, work.ledger)?;
        }
        Ok(self.tags.intern(name))
    }

    fn meta(
        &self,
        material: MaterialSlotId,
        tag: TagId,
        work: &mut Work<'_>,
    ) -> Result<FaceMeta, ModelError> {
        let mut tags = work.vec(2)?;
        tags.extend([tag, self.bevel_face]);
        Ok(FaceMeta {
            material,
            smoothing_group: self.bevel_sg,
            tags,
            origins: OriginSet::Assigned(Vec::new()),
            ..FaceMeta::default()
        })
    }

    fn push(
        &mut self,
        face: Face,
        owner: Owner,
        untouched: Option<FaceId>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        work.reserve_one(&mut self.faces)?;
        work.reserve_one(&mut self.owners)?;
        work.reserve_one(&mut self.untouched)?;
        self.faces.push(face);
        self.owners.push(owner);
        self.untouched.push(untouched);
        Ok(())
    }

    fn add_retained(
        &mut self,
        geometry: &Geometry<'_>,
        record: &mut Retained,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let source = geometry.source;
        let owner = Owner::Retained(record.support);
        let id = record.piece.face;
        let original = &source.faces[id.0 as usize];
        for ring in &mut record.piece.loops {
            work.step(1)?;
            if ring_has_splits(ring, arena, work)? {
                *ring = expanded(ring, arena, work)?;
            }
        }
        let loops = &record.piece.loops;
        if verbatim(source, id, loops, work)? {
            work.ledger
                .charge_buffer(original.corners.len(), size_of::<Corner>())?;
            work.ledger.charge_buffer(
                original.meta.tags.len() + original.meta.origins.len(),
                size_of::<TagId>(),
            )?;
            work.step(original.corners.len())?;
            return self.push(original.clone(), owner, Some(id), work);
        }
        let Some((source_normal, source_origin)) = planar_face(source, id, work.control)? else {
            return Err(invalid(format!(
                "bevel touches non-planar source face {}",
                id.0
            )));
        };
        for ring in loops {
            work.step(1)?;
            for &corner in ring {
                work.step(1)?;
                let dp = sub(arena.points[corner.0 as usize], source_origin);
                if dot(source_normal, dp).abs() > (1e-7 * geometry.width).max(1e-10 * length(dp)) {
                    return Err(invalid(
                        "bevel moves a retained vertex off its source plane",
                    ));
                }
            }
        }
        let normal = geometry.supports.normals[record.support.0 as usize];
        polygon::validate(&arena.points, loops, normal, work)?;
        let uv = Sampler::new(source, id, normal, record.piece.uv, work)?;
        if loops.len() == 1 {
            return self.retain_face(owner, &loops[0], &arena.points, &uv, work);
        }
        let mut ids = Vec::new();
        let mut holes = work.vec(loops.len() - 1)?;
        let mut boundary = BTreeSet::new();
        for (i, ring) in loops.iter().enumerate() {
            work.step(1)?;
            if i != 0 {
                holes.push(ids.len());
            }
            for [&a, &b] in polygon::edges(ring) {
                work.step(1)?;
                work.reserve_one(&mut ids)?;
                ids.push(a);
                work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
                boundary.insert(key(a, b));
            }
        }
        for triangle in polygon::triangles(&arena.points, &ids, &holes, normal, work)? {
            work.step(1)?;
            let vertices = triangle.map(|i| ids[i]);
            for [&a, &b] in polygon::edges(&vertices) {
                work.step(1)?;
                if !boundary.contains(&key(a, b)) {
                    arena.mark(a, b, Marks::CONSTRUCTION, work)?;
                }
            }
            self.retain_face(owner, &vertices, &arena.points, &uv, work)?;
        }
        Ok(())
    }

    fn retain_face(
        &mut self,
        owner: Owner,
        ids: &[VertId],
        points: &[Vec3D],
        uv: &Sampler<'_>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut corners = work.vec(ids.len())?;
        for &vertex in ids {
            work.step(1)?;
            corners.push(Corner {
                vertex,
                uv0: uv.sample(points[vertex.0 as usize], vertex, work)?,
            });
        }
        let meta = uv.meta();
        work.ledger
            .charge_buffer(meta.tags.len() + meta.origins.len(), size_of::<TagId>())?;
        self.push(
            Face {
                corners,
                meta: meta.clone(),
            },
            owner,
            None,
            work,
        )
    }

    fn add_strip(
        &mut self,
        geometry: &Geometry<'_>,
        layout: &Layout,
        arena: &Arena,
        rail: &Rail,
        tag: TagId,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let [u, v] = rail.halves.map(|half| {
            layout.ends[half.0 as usize]
                .as_deref()
                .expect("resolved selected endpoint")
        });
        let k = geometry.samples;
        let first = geometry.source.half_edges()[rail.halves[0].0 as usize];
        let edge = first.edge;
        let origin = geometry.source.positions[first.origin.0 as usize];
        let eps = tolerance(rail.length.max(geometry.width));
        for j in 0..=k {
            work.step(1)?;
            let (a, b) = if j == k {
                (u[u.len() - 1], v[0])
            } else {
                (u[j], v[v.len() - j - 1])
            };
            let d = sub(arena.points[b.0 as usize], arena.points[a.0 as usize]);
            let remaining = dot(d, rail.axis);
            if !remaining.is_finite() || remaining <= eps {
                return Err(invalid(format!(
                    "bevel reverses or collapses the rails of edge {}",
                    edge.0
                )));
            }
        }
        for j in 0..k {
            work.step(1)?;
            let meta = self.meta(rail.material, tag, work)?;
            if k == 1 {
                let mut ids = work.vec(u.len() + v.len())?;
                ids.push(u[u.len() - 1]);
                for &id in v {
                    work.step(1)?;
                    ids.push(id);
                }
                for &id in &u[..u.len() - 1] {
                    work.step(1)?;
                    ids.push(id);
                }
                if self
                    .frames
                    .as_ref()
                    .and_then(|frames| frames.edge(edge))
                    .is_none()
                {
                    order_chamfer(geometry, rail, &mut ids, &arena.points, work)?;
                }
                self.add_generated(
                    &expanded(&ids, arena, work)?,
                    arena,
                    Owner::Edge(edge),
                    meta,
                    work,
                )?;
            } else {
                let ids = [u[j + 1], v[k - j - 1], v[k - j], u[j]];
                let mut corners = work.vec(4)?;
                let arc = rail.radius * rail.angle.abs() / k as f64;
                for (id, layer) in ids.into_iter().zip([j + 1, j + 1, j, j]) {
                    work.step(1)?;
                    let s = dot(sub(arena.points[id.0 as usize], origin), rail.axis);
                    corners.push(Corner {
                        vertex: id,
                        uv0: [s as f32, (layer as f64 * arc) as f32],
                    });
                }
                let corners = expand_corners(corners, arena, work)?;
                self.push(Face { corners, meta }, Owner::Edge(edge), None, work)?;
            }
        }
        Ok(())
    }

    fn add_generated(
        &mut self,
        ids: &[VertId],
        arena: &Arena,
        owner: Owner,
        mut meta: FaceMeta,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let historical = self.frames.as_ref().and_then(|frames| match owner {
            Owner::Edge(edge) => frames.edge(edge),
            Owner::Corner(vertex) => frames.corner(vertex),
            Owner::Retained(_) => None,
        });
        let projection = match historical {
            Some(frame) => frame,
            None => planar_uv(ids, &arena.points, work)?,
        };
        if self.bevel_sg == 0 {
            meta.uv_basis = Some(projection);
        }
        let mut corners = work.vec(ids.len())?;
        for &vertex in ids {
            work.step(1)?;
            corners.push(Corner {
                vertex,
                uv0: projection.project(arena.points[vertex.0 as usize]),
            });
        }
        self.push(Face { corners, meta }, owner, None, work)
    }

    fn finish(
        mut self,
        source: &PolyMesh,
        arena: Arena,
        components: usize,
        prepaid_geometry: PrepaidGeometry,
        work: &mut Work<'_>,
    ) -> Result<BuiltMesh, ModelError> {
        let mut remap = work.vec(arena.points.len())?;
        remap.resize(arena.points.len(), None);
        let mut corner_count = 0usize;
        let mut max_corners = 0;
        for face in &self.faces {
            work.step(1)?;
            corner_count = corner_count
                .checked_add(face.corners.len())
                .ok_or_else(overflow)?;
            max_corners = max_corners.max(face.corners.len());
            for corner in &face.corners {
                work.step(1)?;
                remap[corner.vertex.0 as usize] = Some(VertId(0));
            }
        }
        let mut vertex_count = 0usize;
        for id in &mut remap {
            work.step(1)?;
            if let Some(id) = id {
                *id = VertId(vertex_count as u32);
                vertex_count += 1;
            }
        }
        u32::try_from(vertex_count).map_err(|_| overflow())?;
        charge_mesh_with_prepaid_triangles(
            work.ledger,
            vertex_count
                .checked_sub(prepaid_geometry.vertices)
                .ok_or_else(overflow)?,
            self.faces.len(),
            corner_count,
            prepaid_geometry.triangles,
        )?;
        let triangles = corner_count - product(2, self.faces.len())?;
        let prepaid = PolyMesh::prepay_validation_scratch(
            work.ledger,
            vertex_count,
            triangles,
            max_corners,
            components,
        )?;
        let mut points = Vec::with_capacity(vertex_count);
        let mut anchors = work.vec(vertex_count)?;
        for (id, (point, anchor)) in remap.iter().zip(arena.points.iter().zip(&arena.anchors)) {
            work.step(1)?;
            if id.is_some() {
                points.push(*point);
                anchors.push(*anchor);
            }
        }
        for face in &mut self.faces {
            work.step(1)?;
            for corner in &mut face.corners {
                work.step(1)?;
                corner.vertex = remap[corner.vertex.0 as usize].expect("kept vertex");
            }
        }
        let mut mesh = PolyMesh::new_with_control(points, self.faces, self.tags, work.control)?;
        mesh.origins = source.origins.clone();
        for (index, (&owner, &untouched)) in self.owners.iter().zip(&self.untouched).enumerate() {
            work.step(1)?;
            tessellate(
                &mut mesh,
                source,
                FaceId(index as u32),
                owner,
                untouched,
                work,
            )?;
        }
        restore_marks(&mut mesh, &arena, &remap, work)?;
        Ok((mesh, anchors, self.owners, prepaid))
    }
}

fn tessellate(
    mesh: &mut PolyMesh,
    source: &PolyMesh,
    id: FaceId,
    owner: Owner,
    untouched: Option<FaceId>,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if let Some(before) = untouched {
        if let Some(triangles) = source.tessellated_face_with(before, &mut || work.step(1))? {
            let mut copy = work.vec(triangles.len())?;
            let n = source.faces[before.0 as usize].corners.len() as u32;
            for &[a, b, c] in triangles {
                work.step(1)?;
                copy.push([a, b, c]);
                for [start, end] in [[a, b], [b, c], [c, a]] {
                    if start >= end || end == start + 1 || (start, end) == (0, n - 1) {
                        continue;
                    }
                    let vertices = |mesh: &PolyMesh, face: FaceId| {
                        [start, end].map(|i| mesh.faces[face.0 as usize].corners[i as usize].vertex)
                    };
                    let marks = source.edge_marks(vertices(source, before));
                    if !marks.is_empty() {
                        work.ledger.charge_buffer(marks.count(), MAP_ENTRY_BYTES)?;
                        let [p, q] = vertices(mesh, id);
                        mesh.mark_edge_categories(p, q, marks);
                    }
                }
            }
            mesh.set_face_tessellation(id, copy)?;
        }
        return Ok(());
    }
    let face = &mesh.faces[id.0 as usize];
    let n = face.corners.len();
    if n < 4 || planar_face(mesh, id, work.control)?.is_some() {
        return Ok(());
    }
    if matches!(owner, Owner::Retained(_)) {
        return Err(invalid(
            "bevel moves a retained face out of its support plane",
        ));
    }
    let normal = mesh.face_normal_with(id, &mut || work.step(1))?;
    let mut triangles = work.vec(n - 2)?;
    if n == 4 {
        let pts = std::array::from_fn(|i| mesh.positions[face.corners[i].vertex.0 as usize]);
        let pair = quad_triangles(pts, normal).ok_or_else(|| {
            invalid(format!(
                "bevel face {} has no consistently wound quad diagonal",
                id.0
            ))
        })?;
        triangles.extend(pair);
    } else {
        let mut ids = work.vec(n)?;
        for corner in &face.corners {
            work.step(1)?;
            ids.push(corner.vertex);
        }
        for tri in polygon::triangles(&mesh.positions, &ids, &[], normal, work)? {
            work.step(1)?;
            let [a, b, c] = tri.map(|i| mesh.positions[ids[i].0 as usize]);
            if dot(cross(sub(b, a), sub(c, a)), normal) <= 0.0 {
                return Err(invalid("non-planar bevel polygon has an inverted triangle"));
            }
            triangles.push(tri.map(|i| i as u32));
        }
    }
    mesh.set_face_tessellation(id, triangles)
}

fn smooth_group(source: &PolyMesh, work: &mut Work<'_>) -> Result<u32, ModelError> {
    let mut largest = 0;
    for face in &source.faces {
        work.step(1)?;
        largest = largest.max(face.meta.smoothing_group);
    }
    if let Some(next) = largest.checked_add(1) {
        return Ok(next);
    }
    let mut used = BTreeSet::new();
    for face in &source.faces {
        work.step(1)?;
        let group = face.meta.smoothing_group;
        if !used.contains(&group) {
            work.ledger.charge_memory(MAP_ENTRY_BYTES)?;
            used.insert(group);
        }
    }
    let mut free = 1;
    for group in used {
        work.step(1)?;
        if group > free {
            break;
        }
        if group == free {
            free = free.checked_add(1).ok_or_else(overflow)?;
        }
    }
    Ok(free)
}
