use super::super::{motion_swept, quad_triangles};
use super::layout::Layout;
use super::{
    FaceId, ModelError, Operation, PolyMesh, SourceFace, UNSELECTED, VertId, Work, invalid,
};
use crate::material::{FaceMeta, PlanarUvBasis, TagId, UvScaleMode};
use crate::math::{Vec3D, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{Corner, EdgeMarks, Face};

pub(super) fn build(
    source: &PolyMesh,
    prepared: &[SourceFace],
    operation: Operation,
    mut layout: Layout,
    work: &mut Work<'_>,
) -> Result<PolyMesh, ModelError> {
    let walls = layout.vertices.len() - source.positions.len();
    let face_count = source.faces.len() + walls;
    let triangle_count = source.half_edges().len() - 2 * source.faces.len() + 2 * walls;
    let mut tracks = work.vec(triangle_count)?;
    let mut wall_tris = work.vec(walls)?;
    let names = match operation {
        Operation::Inset { .. } => ["inset_cap", "inset_wall"],
        Operation::Extrude { .. } => ["extrude_cap", "extrude_wall"],
    };
    work.ledger
        .charge_memory(256 + 2 * (names[0].len() + names[1].len()))?;
    let mut tags = source.tags.clone();
    let [cap_tag, wall_tag] = names.map(|name| tags.intern(name));
    let mut faces = Vec::with_capacity(face_count);
    for (i, (face, data)) in source.faces.iter().zip(prepared).enumerate() {
        work.step(1)?;
        let tag = (layout.labels[i] != UNSELECTED).then_some(cap_tag);
        let mut cap = Face {
            meta: metadata(&face.meta, tag, work)?,
            corners: face.corners.clone(),
        };
        let vertices = &layout.corners[data.edges.clone()];
        for (corner, &vertex) in cap.corners.iter_mut().zip(vertices) {
            work.step(1)?;
            corner.vertex = vertex;
        }
        faces.push(cap);
    }
    for first in 0..layout.successor.len() {
        work.step(1)?;
        let mut arc = 0.0;
        let mut current = first;
        // The first remaining source half-edge fixes the U seam for this loop.
        while let Some(next) = layout.successor[current].take() {
            work.step(1)?;
            let h = source.half_edges()[current];
            let vertices = [
                h.origin,
                h.destination,
                layout.corners[h.next.0 as usize],
                layout.corners[current],
            ];
            let meta = &source.faces[h.face.0 as usize].meta;
            work.ledger
                .charge_buffer(meta.origins.len(), size_of::<TagId>())?;
            let mut meta = metadata(meta, Some(wall_tag), work)?;
            let geometry = wall(
                vertices.map(|v| layout.vertices[v.0 as usize].end),
                arc,
                meta.uv_scale_mode,
            )?;
            meta.uv_basis = geometry.basis;
            meta.uv_metric_tangents = None;
            let corners = vertices
                .into_iter()
                .zip(geometry.uvs)
                .map(|(vertex, uv0)| Corner { vertex, uv0 });
            faces.push(Face {
                corners: corners.collect(),
                meta,
            });
            wall_tris.push(geometry.triangles);
            arc = geometry.end_arc;
            current = next;
        }
    }
    let positions = layout.vertices.iter().map(|v| v.end).collect();
    let mut out = PolyMesh::new_with_control(positions, faces, tags, work.control)?;
    out.origins = source.origins.clone();
    let track = |vertex: VertId| layout.vertices[vertex.0 as usize];
    work.ledger
        .charge_buffer(triangle_count, size_of::<[u32; 3]>())?;
    for (i, data) in prepared.iter().enumerate() {
        let face = FaceId(i as u32);
        let cap = layout.labels[i] != UNSELECTED;
        for tri in &data.triangles {
            work.step(1)?;
            let vertices = tri.map(|j| out.faces[i].corners[j].vertex);
            let old = tri.map(|j| source.faces[i].corners[j].vertex);
            let motion = vertices.map(track);
            if cap {
                let [before, after] = [motion.map(|v| v.start), motion.map(|v| v.end)]
                    .map(|[a, b, c]| normalize(cross(sub(b, a), sub(c, a))));
                if before.zip(after).is_none_or(|(a, b)| dot(a, b) <= 0.0) {
                    return Err(invalid("cap triangle collapses or reverses"));
                }
            }
            for j in 0..3 {
                let k = (j + 1) % 3;
                let marks = source.edge_marks([old[j], old[k]]);
                mark(&mut out, [vertices[j], vertices[k]], marks, work)?;
            }
            tracks.push(motion);
        }
        if cap || source.has_tessellation(face) {
            let local = data.triangles.iter().map(|t| t.map(|j| j as u32));
            out.set_face_tessellation(face, local.collect())?;
        }
    }
    for (i, local) in wall_tris.into_iter().enumerate() {
        work.step(1)?;
        let index = source.faces.len() + i;
        let [a, b, c, d] = std::array::from_fn(|j| out.faces[index].corners[j].vertex);
        let rim = source.edge_marks([a, b]) | EdgeMarks::HARD;
        mark(&mut out, [a, b], rim, work)?;
        mark(&mut out, [d, c], rim, work)?;
        let diagonal = if local[0] == [0, 1, 2] {
            [a, c]
        } else {
            [b, d]
        };
        mark(&mut out, diagonal, EdgeMarks::TRIANGULATION_DIAGONAL, work)?;
        out.set_face_tessellation(FaceId(index as u32), local.into())?;
        tracks.extend(local.map(|t| t.map(|j| track([a, b, c, d][j as usize]))));
    }
    motion_swept::check(&tracks, work.ledger, work.control)?;
    Ok(out)
}

fn metadata(
    meta: &FaceMeta,
    tag: Option<TagId>,
    work: &mut Work<'_>,
) -> Result<FaceMeta, ModelError> {
    let capacity = meta.tags.len() + usize::from(tag.is_some());
    work.ledger
        .charge_buffer(capacity, 3 * size_of::<TagId>())?;
    work.step(meta.tags.len())?;
    let mut meta = meta.clone();
    if let Some(tag) = tag.filter(|id| !meta.tags.contains(id)) {
        meta.tags.push(tag);
    }
    Ok(meta)
}

fn mark(
    out: &mut PolyMesh,
    [a, b]: [VertId; 2],
    marks: EdgeMarks,
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if !marks.is_empty() {
        let existing = out.edge_marks([a, b]);
        let added = (existing | marks).count() - existing.count();
        if added != 0 {
            work.ledger.charge_buffer(added, 64)?;
            out.mark_edge_categories(a, b, marks);
        }
    }
    Ok(())
}

struct WallGeometry {
    uvs: [[f32; 2]; 4],
    triangles: [[u32; 3]; 2],
    end_arc: f64,
    basis: Option<PlanarUvBasis>,
}

fn wall(points: [Vec3D; 4], arc: f64, mode: UvScaleMode) -> Result<WallGeometry, ModelError> {
    let [a, b, c, d] = points;
    let base = sub(b, a);
    let u = normalize(base).ok_or_else(|| invalid("collapsed wall base"))?;
    let along = dot(sub(c, d), u);
    if !along.is_finite() || along <= 0.0 {
        return Err(invalid("face operation collapses or reverses a rim edge"));
    }
    let [da, db] = [sub(d, a), sub(c, b)];
    let [ramp_a, ramp_b] = [cross(u, da), cross(u, db)];
    let normal = normalize(ramp_a).ok_or_else(|| invalid("collapsed wall ramp"))?;
    let triangles =
        quad_triangles(points, normal).ok_or_else(|| invalid("folded or collapsed face wall"))?;
    let end_arc = arc + length(base);
    let basis = (mode == UvScaleMode::WorldTexelDensity
        && dot(normal, db).abs() <= length(db) * 1e-10)
        .then(|| PlanarUvBasis {
            origin: sub(a, mul_scalar(u, arc)),
            u_axis: u,
            v_axis: cross(normal, u),
            texels_per_meter: 1.0,
        });
    let uvs = if let Some(basis) = basis {
        points.map(|p| basis.project(p))
    } else {
        let [ua, ub, uc, ud] =
            [arc, end_arc, end_arc + dot(u, db), arc + dot(u, da)].map(|x| x as f32);
        [
            [ua, 0.0],
            [ub, 0.0],
            [uc, length(ramp_b) as f32],
            [ud, length(ramp_a) as f32],
        ]
    };
    let [[ua, va], [ub, vb], [uc, vc], [ud, vd]] = uvs;
    if !uvs.into_iter().flatten().all(f32::is_finite)
        || ua >= ub
        || ud >= uc
        || vc <= vb
        || vd <= va
    {
        return Err(invalid("wall UV distance cannot be represented"));
    }
    Ok(WallGeometry {
        uvs,
        triangles,
        end_arc,
        basis,
    })
}
