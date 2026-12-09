use std::cmp::Reverse;
use std::collections::BTreeMap;

use crate::budget::product;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::TagInterner;
use crate::math::{Vec3D, length};
use crate::mesh::{Corner, CornerNormalEdits, EdgeId, EdgeMarks, Face, FaceId, HalfEdge, PolyMesh};

use super::patch::{AffineUv, Plane, area_vector};
use super::{
    FaceKey, Work, compact_positions, install_logical_groups, is_feature, non_manifold,
    search_cost, triangle_corners,
};

mod straight_seams;

pub(super) fn coplanar_faces(
    mut mesh: PolyMesh,
    keys: &[FaceKey],
    component_count: usize,
    work: &mut Work<'_, '_>,
) -> Result<PolyMesh, ModelError> {
    let (groups, mut loops) = partition(&mesh, keys, work)?;
    if loops.is_empty() {
        mark_internal_diagonals(&mut mesh, &groups, work)?;
        install_logical_groups(&mut mesh, keys, work)?;
        return Ok(mesh);
    }
    match assemble(&mesh, keys, &groups, &mut loops, work)
        .and_then(|out| work.validate_rebuild(&out, component_count).map(|()| out))
    {
        Ok(mut out) => {
            out.tags = mesh.tags;
            out.origins = mesh.origins;
            Ok(out)
        }
        Err(error) if error.kind == ModelErrorKind::NonManifoldInput => {
            // Retriangulation of a nearly coplanar boundary can fail in finite precision.
            work.control.check()?;
            mark_internal_diagonals(&mut mesh, &groups, work)?;
            install_logical_groups(&mut mesh, keys, work)?;
            Ok(mesh)
        }
        Err(error) => Err(error),
    }
}

struct Boundary {
    corners: Vec<Corner>,
    triangles: Option<Vec<[u32; 3]>>,
    normals: Option<Vec<Option<[f32; 3]>>>,
    inherited_diagonal: bool,
}

type Boundaries = BTreeMap<usize, Boundary>;

fn partition(
    mesh: &PolyMesh,
    keys: &[FaceKey],
    work: &mut Work<'_, '_>,
) -> Result<(Vec<usize>, Boundaries), ModelError> {
    let count = mesh.faces.len();
    let mut groups = work.vec(count)?;
    groups.resize(count, usize::MAX);
    let mut planes = work.vec(count)?;
    let mut seeds = work.vec(count)?;
    for face in 0..count {
        work.step(1)?;
        let points = triangle_points(mesh, face);
        let plane =
            Plane::new(points).ok_or_else(|| non_manifold("invalid recovery triangle plane"))?;
        planes.push(plane);
        seeds.push((Reverse(length(area_vector(points)).to_bits()), face));
    }
    // A wide triangle yields better-conditioned UV coefficients than a cut sliver.
    work.step(product(count, search_cost(count))?)?;
    seeds.sort_unstable();
    let mut queue = work.vec(count)?;
    let mut loops = Boundaries::new();
    for (_, seed) in seeds {
        work.step(1)?;
        if groups[seed] != usize::MAX {
            continue;
        }
        groups[seed] = seed;
        let meta = &mesh.faces[seed].meta;
        let Some(uv) = AffineUv::fit(
            triangle_points(mesh, seed),
            triangle_uvs(mesh, seed),
            meta.uv_basis,
        ) else {
            continue;
        };
        let plane = planes[seed];
        queue.clear();
        queue.push(seed);
        let mut next = 0;
        while let Some(&face) = queue.get(next) {
            next += 1;
            for half in half_edges(mesh, face) {
                work.step(1)?;
                let other = twin_face(mesh, half);
                if groups[other] != usize::MAX || keys[other] != keys[seed] || protected(mesh, half)
                {
                    continue;
                }
                let points = triangle_points(mesh, other);
                work.step(meta.tags.len())?;
                work.step(meta.origins.len())?;
                if *meta == mesh.faces[other].meta
                    && plane.contains(points, planes[other].normal)
                    && uv.matches(points, triangle_uvs(mesh, other))
                {
                    groups[other] = seed;
                    queue.push(other);
                }
            }
        }
        if queue.len() > 1
            && let Some(boundary) = mergeable_boundary(mesh, &queue, &groups, seed, work)?
        {
            work.ledger.charge_memory(96)?;
            loops.insert(seed, boundary);
        }
    }
    Ok((groups, loops))
}

fn mergeable_boundary(
    mesh: &PolyMesh,
    faces: &[usize],
    groups: &[usize],
    seed: usize,
    work: &mut Work<'_, '_>,
) -> Result<Option<Boundary>, ModelError> {
    let mut outgoing = BTreeMap::new();
    let mut inherited_diagonal = false;
    let mut has_normals = false;
    for &face in faces {
        work.step(1)?;
        has_normals |= mesh.face_has_corner_normals(FaceId(face as u32));
        for (side, half) in half_edges(mesh, face).iter().enumerate() {
            work.step(search_cost(outgoing.len()))?;
            if groups[twin_face(mesh, half)] == seed {
                // A region can connect around an edge with a feature or UV seam.
                // Retain its triangles to preserve that edge through the alternate path.
                let marks = mesh.edge_marks([half.origin, half.destination]);
                if protected(mesh, half) {
                    return Ok(None);
                }
                inherited_diagonal |= marks.contains(EdgeMarks::TRIANGULATION_DIAGONAL);
                continue;
            }
            work.ledger.charge_memory(64)?;
            let corner = mesh.faces[face].corners[side];
            if outgoing
                .insert(half.origin, (corner, half.destination, face, side))
                .is_some()
            {
                return Ok(None);
            }
        }
    }
    let count = outgoing.len();
    if count < 3 {
        return Ok(None);
    }
    let start = *outgoing.first_key_value().expect("nonempty boundary").0;
    let mut corners = work.vec(count)?;
    let mut normals = has_normals.then(|| work.vec(count)).transpose()?;
    let mut current = start;
    while let Some((corner, next, face, side)) = outgoing.remove(&current) {
        work.step(search_cost(outgoing.len()))?;
        corners.push(corner);
        if let Some(normals) = &mut normals {
            normals.push(mesh.corner_normal(FaceId(face as u32), side));
        }
        current = next;
        if current == start {
            // More than one cycle means the region has a hole.
            if !outgoing.is_empty() {
                return Ok(None);
            }
            let triangles = boundary_triangles(mesh, faces, &corners, work)?;
            // Retriangulation can erase a marked diagonal or an interior
            // barycentric normal sample. Keep the recovered triangles in either case.
            if (inherited_diagonal || has_normals) && triangles.is_none() {
                return Ok(None);
            }
            return Ok(Some(Boundary {
                corners,
                triangles,
                normals,
                inherited_diagonal,
            }));
        }
    }
    Ok(None)
}

fn boundary_triangles(
    mesh: &PolyMesh,
    faces: &[usize],
    corners: &[Corner],
    work: &mut Work<'_, '_>,
) -> Result<Option<Vec<[u32; 3]>>, ModelError> {
    // A disk with interior vertices needs more than n - 2 triangles. When all
    // vertices are on the boundary, keep the validated triangles so clipping
    // points on nearly straight sides cannot become new sliver triangles.
    if faces.len() != corners.len() - 2 {
        return Ok(None);
    }
    let lookup_cost = search_cost(corners.len());
    work.ledger.charge_buffer(corners.len(), 64)?;
    let mut indices = BTreeMap::new();
    for (index, corner) in corners.iter().enumerate() {
        work.step(lookup_cost)?;
        indices.insert(corner.vertex, index as u32);
    }
    let mut triangles = work.vec(faces.len())?;
    for &face in faces {
        work.step(3 * lookup_cost)?;
        let [Some(a), Some(b), Some(c)] =
            triangle_corners(mesh, face).map(|corner| indices.get(&corner.vertex).copied())
        else {
            return Ok(None);
        };
        triangles.push([a, b, c]);
    }
    Ok(Some(triangles))
}

fn mark_internal_diagonals(
    mesh: &mut PolyMesh,
    groups: &[usize],
    work: &mut Work<'_, '_>,
) -> Result<(), ModelError> {
    for index in 0..mesh.edges().len() {
        work.step(1)?;
        let [a, b] = mesh.edge_pair(EdgeId(index as u32))?;
        if groups[a.face.0 as usize] == groups[b.face.0 as usize] && !protected(mesh, a) {
            mesh.mark_edge_categories(a.origin, a.destination, EdgeMarks::TRIANGULATION_DIAGONAL);
        }
    }
    Ok(())
}

fn assemble(
    mesh: &PolyMesh,
    keys: &[FaceKey],
    groups: &[usize],
    loops: &mut Boundaries,
    work: &mut Work<'_, '_>,
) -> Result<PolyMesh, ModelError> {
    let trim = straight_seams::trim(mesh, groups, loops, work)?;
    let mut faces = work.vec(mesh.faces.len())?;
    let mut out_keys = work.vec(mesh.faces.len())?;
    let mut tessellations = work.vec(loops.len())?;
    let mut normals = CornerNormalEdits::default();
    let mut corner_count = 0;
    for (index, source) in mesh.faces.iter().enumerate() {
        work.step(search_cost(loops.len()))?;
        let seed = groups[index];
        let out_id = FaceId(faces.len() as u32);
        let corners = if let Some(boundary) = loops.get_mut(&seed) {
            if index != seed {
                continue;
            }
            if let Some(triangles) = boundary.triangles.take() {
                tessellations.push((out_id, triangles));
            }
            if let Some(values) = boundary.normals.take() {
                for (corner, normal) in values.into_iter().enumerate() {
                    work.step(1)?;
                    normals.push(out_id, corner, normal, work.ledger)?;
                }
            }
            std::mem::take(&mut boundary.corners)
        } else {
            for (corner, normal) in mesh.face_corner_normals(FaceId(index as u32)) {
                work.step(1)?;
                normals.push(out_id, corner, Some(normal), work.ledger)?;
            }
            let mut corners = work.vec(source.corners.len())?;
            corners.extend_from_slice(&source.corners);
            corners
        };
        work.step(corners.len())?;
        corner_count += corners.len();
        faces.push(Face {
            corners,
            meta: work.clone_meta(&source.meta)?,
        });
        out_keys.push(keys[index]);
    }
    let (positions, remap) = compact_positions(&mesh.positions, &mut faces, work)?;
    work.ledger
        .charge_geometry(positions.len(), corner_count - 2 * faces.len())?;
    work.charge_mesh(positions.len(), faces.len(), corner_count)?;
    let mut result =
        PolyMesh::new_with_control(positions, faces, TagInterner::default(), work.control)?;
    normals.apply(&mut result, work.ledger, work.control)?;
    for (index, edge) in mesh.edges().iter().enumerate() {
        work.step(1)?;
        if edge.vertices.into_iter().any(|v| trim.removed(v)) {
            continue;
        }
        let mut marks = mesh.edge_marks(edge.vertices);
        if marks.is_empty() {
            let [first, second] = mesh.edge_pair(EdgeId(index as u32))?;
            let seed = groups[first.face.0 as usize];
            work.step(search_cost(loops.len()))?;
            if seed != groups[second.face.0 as usize]
                || loops.contains_key(&seed)
                || protected(mesh, first)
            {
                continue;
            }
            // Only exposed edges within a retained triangle region need a new
            // diagonal mark. Stored tessellations carry their inherited marks.
            marks = EdgeMarks::TRIANGULATION_DIAGONAL;
        }
        let [Some(a), Some(b)] = edge.vertices.map(|v| remap[v.0 as usize]) else {
            return Err(non_manifold("coalescing removed a marked edge endpoint"));
        };
        result.mark_edge_categories(a, b, marks);
    }
    for [a, b] in trim.joined {
        work.step(1)?;
        let [a, b] = [a, b].map(|v| remap[v.0 as usize].expect("joined seam endpoint"));
        result.mark_edge_categories(a, b, EdgeMarks::BOOLEAN_SEAM | EdgeMarks::HARD);
    }
    for (id, triangles) in tessellations {
        work.step(2 * search_cost(result.half_edges().len()))?;
        work.step(result.faces[id.0 as usize].corners.len() + triangles.len())?;
        result.set_face_tessellation(id, triangles)?;
    }
    install_logical_groups(&mut result, &out_keys, work)?;
    work.control.check()?;
    Ok(result)
}

fn triangle_points(mesh: &PolyMesh, face: usize) -> [Vec3D; 3] {
    triangle_corners(mesh, face).map(|corner| mesh.positions[corner.vertex.0 as usize])
}

fn triangle_uvs(mesh: &PolyMesh, face: usize) -> [[f32; 2]; 3] {
    triangle_corners(mesh, face).map(|corner| corner.uv0)
}

fn half_edges(mesh: &PolyMesh, face: usize) -> &[HalfEdge] {
    &mesh.half_edges()[3 * face..3 * face + 3]
}

fn twin_face(mesh: &PolyMesh, half: &HalfEdge) -> usize {
    mesh.half_edges()[half.twin.expect("validated triangle edge").0 as usize]
        .face
        .0 as usize
}

fn protected(mesh: &PolyMesh, half: &HalfEdge) -> bool {
    let edge = mesh.edges()[half.edge.0 as usize].vertices;
    if is_feature(mesh.edge_marks(edge)) {
        return true;
    }
    // The affine fit tolerates rounding between distinct vertices. At a
    // shared vertex the corners must agree before the edge can be dissolved.
    let [a, b] = [half.face.0 as usize, twin_face(mesh, half)].map(|face| {
        let corners = triangle_corners(mesh, face);
        edge.map(|v| {
            let corner = corners
                .iter()
                .position(|c| c.vertex == v)
                .expect("corner on shared edge");
            (
                corners[corner].uv0,
                mesh.corner_normal(FaceId(face as u32), corner),
            )
        })
    });
    a != b
}

#[cfg(test)]
#[path = "../../../tests/m9_csg_recovery/coalesce.rs"]
mod tests;
