//! Uniform longitudinal subdivision of planar convex logical faces.

use super::{Axis, charge_mesh, charge_tags, invalid, plane, poll};
use crate::budget::{overflow, product};
use crate::math::{Vec3D, cross, dot, sub};
use crate::mesh::{Corner, EdgeId, Face, FaceId, PolyMesh, VertId};
use crate::{ModelError, ModelLedger};
use baozi_core::CancellationToken;
use std::collections::BTreeMap;

/// Splits convex planar faces into uniform axis-aligned slabs. Cut edges share geometry
/// across faces and interpolate UVs independently within each logical face.
pub fn slice_along_axis(
    source: &PolyMesh,
    axis: Axis,
    segments: u32,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    poll(cancel)?;
    if segments < 2 {
        return Err(invalid("slicing requires at least 2 segments"));
    }
    ledger.check_segments(segments)?;
    let a = axis.index();
    let bounds = source
        .aabb()
        .ok_or_else(|| invalid("slicing requires finite bounds"))?;
    let min = bounds.min[a];
    let span = bounds.max[a] - min;
    if !span.is_finite() || span <= f64::EPSILON {
        return Err(invalid("slice axis needs positive finite span"));
    }
    source.ensure_adjacency()?;
    ledger.charge_work(source.half_edges().len())?;
    for (i, face) in source.faces.iter().enumerate() {
        let (normal, _) = plane(source, FaceId(i as u32), cancel)?;
        let n = face.corners.len();
        for j in 0..n {
            poll(cancel)?;
            let [p, q, r] = [j, (j + 1) % n, (j + 2) % n]
                .map(|k| source.positions[face.corners[k].vertex.0 as usize]);
            if dot(normal, cross(sub(q, p), sub(r, q))) < 0.0 {
                return Err(invalid("slicing requires convex faces"));
            }
        }
    }
    source.validate_surface_mesh(ledger, cancel)?;
    charge_tags(source, ledger)?;
    ledger.charge_buffer(source.positions.len(), size_of::<f64>())?;
    let mut coords = Vec::with_capacity(source.positions.len());
    for p in &source.positions {
        poll(cancel)?;
        let x = ((p[a] - min) / span) * f64::from(segments);
        // Classify near-plane vertices once, identically for every incident face.
        coords.push(if (x - x.round()).abs() <= 1e-10 * f64::from(segments) {
            x.round()
        } else {
            x
        });
    }
    // Count strictly interior cuts once per edge. Each new vertex splits a pair
    // of half-edges, each face split introduces a new pair across the slab.
    let mut new_vertices = 0usize;
    for edge in source.edges() {
        poll(cancel)?;
        let [x, y] = edge.vertices.map(|v| coords[v.0 as usize]);
        let count = (x.max(y).ceil() as usize).saturating_sub(x.min(y).floor() as usize + 1);
        new_vertices = new_vertices.checked_add(count).ok_or_else(overflow)?;
    }
    let mut splits = 0usize;
    for face in &source.faces {
        poll(cancel)?;
        let (first, last) = slab_range(face, &coords, segments);
        let count = (last - first) as usize;
        splits = splits.checked_add(count).ok_or_else(overflow)?;
        ledger.charge_work(product(count + 1, face.corners.len())?)?;
        ledger.charge_buffer(
            product(count + 1, face.meta.tags.len())?,
            size_of::<crate::material::TagId>(),
        )?;
    }
    let vertices = source
        .positions
        .len()
        .checked_add(new_vertices)
        .ok_or_else(overflow)?;
    let face_count = source
        .faces
        .len()
        .checked_add(splits)
        .ok_or_else(overflow)?;
    let added_edges = new_vertices.checked_add(splits).ok_or_else(overflow)?;
    let corners = source
        .half_edges()
        .len()
        .checked_add(product(2, added_edges)?)
        .ok_or_else(overflow)?;
    charge_mesh(ledger, vertices, face_count, corners)?;
    ledger.charge_buffer(new_vertices, 96)?;
    let mut positions = Vec::with_capacity(vertices);
    positions.extend_from_slice(&source.positions);
    let mut cut = Cuts {
        source,
        positions,
        intersections: BTreeMap::new(),
        axis: a,
        min,
        span,
        segments,
    };
    let mut faces = Vec::with_capacity(face_count);
    let mut base = 0;
    for face in &source.faces {
        let n = face.corners.len();
        let (first, last) = slab_range(face, &coords, segments);
        for slab in first..=last {
            poll(cancel)?;
            let lo = f64::from(slab);
            let hi = lo + 1.0;
            let mut corners = Vec::new();
            for j in 0..n {
                poll(cancel)?;
                let p = face.corners[j];
                let q = face.corners[(j + 1) % n];
                let x = coords[p.vertex.0 as usize];
                let y = coords[q.vertex.0 as usize];
                if (lo..=hi).contains(&x) {
                    corners.push(p);
                }
                let planes = if x < y {
                    [slab, slab + 1]
                } else {
                    [slab + 1, slab]
                };
                for plane in planes {
                    let h = f64::from(plane);
                    if x.min(y) < h && h < x.max(y) {
                        corners.push(cut.corner(
                            source.half_edges()[base + j].edge,
                            plane,
                            p,
                            q,
                        )?);
                    }
                }
            }
            faces.push(Face {
                corners,
                meta: face.meta.clone(),
            });
        }
        base += n;
    }
    let mut mesh = PolyMesh::new(cut.positions, faces, source.tags.clone())?;
    for (i, edge) in source.edges().iter().enumerate() {
        poll(cancel)?;
        let id = EdgeId(i as u32);
        if source.is_construction_edge(id) {
            let [mut prev, mut end] = edge.vertices;
            if coords[prev.0 as usize] > coords[end.0 as usize] {
                std::mem::swap(&mut prev, &mut end);
            }
            for (_, &v) in cut.intersections.range((id, 0)..=(id, segments)) {
                mesh.mark_construction_edge(prev, v);
                prev = v;
            }
            mesh.mark_construction_edge(prev, end);
        }
    }
    mesh.validate_surface_mesh(ledger, cancel)?;
    Ok(mesh)
}

// Coplanar faces belong to the upper slab, except at the last cap.
fn slab_range(face: &Face, coords: &[f64], segments: u32) -> (u32, u32) {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for c in &face.corners {
        let x = coords[c.vertex.0 as usize];
        low = low.min(x);
        high = high.max(x);
    }
    let first = (low.floor() as u32).min(segments - 1);
    (first, (high.ceil() as u32).saturating_sub(1).max(first))
}

struct Cuts<'a> {
    source: &'a PolyMesh,
    positions: Vec<Vec3D>,
    intersections: BTreeMap<(EdgeId, u32), VertId>,
    axis: usize,
    min: f64,
    span: f64,
    segments: u32,
}
impl Cuts<'_> {
    fn corner(
        &mut self,
        edge: EdgeId,
        plane: u32,
        p: Corner,
        q: Corner,
    ) -> Result<Corner, ModelError> {
        let [start, end] = self.source.edges()[edge.0 as usize].vertices;
        let [a, b] = [start, end].map(|v| self.source.positions[v.0 as usize]);
        let h = self
            .span
            .mul_add(f64::from(plane) / f64::from(self.segments), self.min);
        let t = (h - a[self.axis]) / (b[self.axis] - a[self.axis]);
        let id = match self.intersections.entry((edge, plane)) {
            std::collections::btree_map::Entry::Occupied(e) => *e.get(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let id = VertId(self.positions.len().try_into().map_err(|_| overflow())?);
                let mut point: Vec3D = std::array::from_fn(|i| (b[i] - a[i]).mul_add(t, a[i]));
                point[self.axis] = h;
                self.positions.push(point);
                e.insert(id);
                id
            }
        };
        let (uv, end_uv) = if p.vertex == start {
            (p.uv0, q.uv0)
        } else {
            (q.uv0, p.uv0)
        };
        Ok(Corner {
            vertex: id,
            uv0: std::array::from_fn(|i| {
                ((1.0 - t) * f64::from(uv[i]) + t * f64::from(end_uv[i])) as f32
            }),
        })
    }
}
