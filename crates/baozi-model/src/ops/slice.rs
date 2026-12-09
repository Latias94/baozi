//! Uniform longitudinal subdivision of a polygon mesh.

use super::{Axis, charge_mesh, charge_tags, invalid, planar_face};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{
    Corner, CornerNormalEdits, EdgeMarks, Face, FaceId, PolyMesh, VertId, canonical_edge,
};
use crate::{ModelError, ModelLedger};
use baozi_core::CancellationToken;
use std::collections::BTreeMap;
use std::ops::Range;

/// Splits a mesh into uniform axis-aligned slabs. Planar faces must be convex.
/// Cut non-planar faces and marked internal diagonals use their stored triangles.
/// Cut edges share geometry across faces and interpolate UVs independently within
/// each face's source triangulation.
pub fn slice_along_axis(
    source: &PolyMesh,
    axis: Axis,
    segments: u32,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    slice_along_axis_with_control(
        source,
        axis,
        segments,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

pub(super) fn check_slice_segments(segments: u32, ledger: &ModelLedger) -> Result<(), ModelError> {
    if segments < 2 {
        return Err(invalid("slicing requires at least 2 segments"));
    }
    ledger.check_segments(segments)
}

pub(crate) fn slice_along_axis_with_control(
    source: &PolyMesh,
    axis: Axis,
    segments: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    check_slice_segments(segments, ledger)?;
    let slabs = Slabs::new(source, axis, segments, ledger, control)?;
    source.ensure_adjacency_with(&mut || control.check())?;
    let plan = SlicePlan::new(source, &slabs, ledger, control)?;
    source.validate_surface_mesh_with_control(ledger, control)?;
    let mut positions = Vec::with_capacity(plan.vertices);
    positions.extend_from_slice(&source.positions);
    let mut cuts = Cuts {
        source,
        slabs: &slabs,
        positions,
        intersections: BTreeMap::new(),
        control,
    };
    let mut output = SliceOutput {
        faces: Vec::with_capacity(plan.face_count),
        normals: CornerNormalEdits::default(),
    };
    let mut tessellations = Vec::new();
    let base = if source.has_partial_corner_normals(ledger, control)? {
        Some(crate::lower::corner_shading(
            source,
            crate::CompileOptions::default().normal_shading(),
            ledger,
            control,
        )?)
    } else {
        None
    };
    for (i, (face, plan)) in source.faces.iter().zip(plan.faces).enumerate() {
        let old = FaceId(i as u32);
        let normal = |corner| {
            let custom = source.corner_normal(old, corner);
            let value = custom.or_else(|| base.as_ref().map(|rows| rows[i][corner]));
            (custom, value)
        };
        if plan.slabs.len() == 1 {
            control.check()?;
            let id = FaceId(output.faces.len() as u32);
            if let Some(triangles) = plan.triangles {
                tessellations.push((id, triangles, source.requires_control_split(old)));
            }
            for (corner, value) in source.face_corner_normals(old) {
                control.check()?;
                output.normals.push(id, corner, Some(value), ledger)?;
            }
            output.faces.push(face.clone());
        } else if let Some(triangles) = plan.triangles {
            for triangle in triangles {
                let polygon = triangle.map(|i| face.corners[i]);
                let range = slabs.range(&source.positions, &polygon, control)?;
                cuts.clip(
                    &polygon,
                    face,
                    range,
                    |i| normal(triangle[i]),
                    &mut output,
                    ledger,
                )?;
            }
        } else {
            cuts.clip(&face.corners, face, plan.slabs, normal, &mut output, ledger)?;
        }
    }
    control.check()?;
    let mut mesh = PolyMesh::new_with_control(
        std::mem::take(&mut cuts.positions),
        output.faces,
        source.tags.clone(),
        control,
    )?;
    mesh.origins = source.origins.clone();
    output.normals.apply(&mut mesh, ledger, control)?;
    for (id, triangles, split) in tessellations {
        control.check()?;
        ledger.charge_work(product(triangles.len(), 3)?)?;
        let n = mesh.faces[id.0 as usize].corners.len();
        for &triangle in &triangles {
            control.check()?;
            for side in diagonals(triangle, n) {
                let [a, b] = side.map(|i| mesh.faces[id.0 as usize].corners[i].vertex);
                let marks = source.edge_marks([a, b]);
                if !marks.is_empty() {
                    ledger.charge_buffer(marks.count(), 64)?;
                    mesh.mark_edge_categories(a, b, marks);
                }
            }
        }
        let local = triangles.into_iter().map(|t| t.map(|i| i as u32)).collect();
        if split {
            mesh.set_face_tessellation(id, local)?;
        } else {
            mesh.set_render_tessellation(id, local)?;
        }
    }
    for edge in source.edges() {
        control.check()?;
        let marks = source.edge_marks(edge.vertices);
        if !marks.is_empty() {
            cuts.for_each_segment(edge.vertices, |a, b| mesh.mark_edge_categories(a, b, marks))?;
        }
    }
    for edge in plan.diagonals {
        let marks = source.edge_marks(edge) | EdgeMarks::CONSTRUCTION;
        cuts.for_each_segment(edge, |a, b| mesh.mark_edge_categories(a, b, marks))?;
    }
    mesh.validate_surface_mesh_with_control(ledger, control)?;
    Ok(mesh)
}

struct Slabs {
    axis: usize,
    planes: Vec<f64>,
}

impl Slabs {
    fn new(
        source: &PolyMesh,
        axis: Axis,
        segments: u32,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let axis = axis.index();
        let bounds = source
            .aabb()
            .ok_or_else(|| invalid("slicing requires finite bounds"))?;
        let min = bounds.min[axis];
        let max = bounds.max[axis];
        let span = max - min;
        if !span.is_finite() || span <= 0.0 {
            return Err(invalid("slice axis needs positive finite span"));
        }
        let count = (segments as usize).checked_add(1).ok_or_else(overflow)?;
        ledger.charge_work(count)?;
        ledger.charge_buffer(count, size_of::<f64>())?;
        let mut planes = Vec::with_capacity(count);
        planes.push(min);
        for i in 1..segments {
            control.check()?;
            let h = span.mul_add(f64::from(i) / f64::from(segments), min);
            if h <= planes[planes.len() - 1] || h >= max {
                return Err(invalid(
                    "slice planes are indistinguishable at this coordinate scale",
                ));
            }
            planes.push(h);
        }
        planes.push(max);
        Ok(Self { axis, planes })
    }

    fn coord(&self, positions: &[Vec3D], vertex: VertId) -> f64 {
        positions[vertex.0 as usize][self.axis]
    }

    fn range(
        &self,
        positions: &[Vec3D],
        polygon: &[Corner],
        control: CsgControl<'_>,
    ) -> Result<Range<usize>, ModelError> {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for corner in polygon {
            control.check()?;
            let x = self.coord(positions, corner.vertex);
            low = low.min(x);
            high = high.max(x);
        }
        // Coplanar faces belong to the upper slab, except at the last cap.
        let first = (self.planes.partition_point(|&h| h <= low) - 1).min(self.planes.len() - 2);
        let end = self.planes.partition_point(|&h| h < high).max(first + 1);
        Ok(first..end)
    }

    fn crossings(&self, positions: &[Vec3D], edge: [VertId; 2]) -> usize {
        let [x, y] = edge.map(|v| self.coord(positions, v));
        let first = self.planes.partition_point(|&h| h <= x.min(y));
        let end = self.planes.partition_point(|&h| h < x.max(y));
        end.saturating_sub(first)
    }
}

struct FacePlan {
    slabs: Range<usize>,
    // Retain explicit tessellation on uncut faces. On cut faces, triangles keep
    // the source geometry, piecewise UVs or marked diagonals.
    triangles: Option<Vec<[usize; 3]>>,
}

struct SlicePlan {
    faces: Vec<FacePlan>,
    diagonals: Vec<[VertId; 2]>,
    vertices: usize,
    face_count: usize,
}

impl SlicePlan {
    fn new(
        source: &PolyMesh,
        slabs: &Slabs,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        ledger.charge_buffer(source.faces.len(), size_of::<FacePlan>())?;
        ledger.charge_work(product(source.half_edges().len(), 8)?)?;
        charge_tags(source, ledger, control)?;
        let edge_work = 1 + slabs.planes.len().ilog2() as usize;
        ledger.charge_work(product(source.edges().len(), edge_work)?)?;
        let mut plan = Self {
            faces: Vec::with_capacity(source.faces.len()),
            diagonals: Vec::new(),
            vertices: source.positions.len(),
            face_count: 0,
        };
        for edge in source.edges() {
            control.check()?;
            let crossings = slabs.crossings(&source.positions, edge.vertices);
            plan.count_crossings(crossings)?;
            let marks = source.edge_marks(edge.vertices).count();
            ledger.charge_buffer(crossings.checked_add(1).ok_or_else(overflow)?, marks * 64)?;
        }
        for (i, face) in source.faces.iter().enumerate() {
            control.check()?;
            let id = FaceId(i as u32);
            let n = face.corners.len();
            let tessellated = source.has_tessellation(id);
            let planar = check_face_shape(source, id, face, tessellated, control)?;
            let range = slabs.range(&source.positions, &face.corners, control)?;
            let split_triangles = range.len() > 1
                && n > 3
                && (!planar
                    || !affine_uvs(source, face, control)?
                    || (tessellated && has_marked_diagonal(source, id, face, ledger, control)?));
            let triangles = if split_triangles || (range.len() == 1 && tessellated) {
                ledger.charge_buffer(n, 256)?;
                ledger.charge_work(if tessellated { n } else { product(n, n)? })?;
                let triangles = source.triangulate_face_with_control(id, control)?;
                Some(triangles)
            } else {
                None
            };
            if split_triangles {
                ledger.charge_buffer(n - 3, 2 * size_of::<[VertId; 2]>())?;
                ledger.charge_work(product(n, edge_work)?)?;
                for &triangle in triangles
                    .as_deref()
                    .expect("source triangles for a split face")
                {
                    control.check()?;
                    let polygon = triangle.map(|i| face.corners[i]);
                    let range = slabs.range(&source.positions, &polygon, control)?;
                    plan.count_pieces(face, 3, range.len(), ledger)?;
                    for side in diagonals(triangle, n) {
                        let edge = side.map(|i| face.corners[i].vertex);
                        let crossings = slabs.crossings(&source.positions, edge);
                        plan.count_crossings(crossings)?;
                        let marks = source.edge_marks(edge) | EdgeMarks::CONSTRUCTION;
                        ledger.charge_buffer(
                            crossings.checked_add(1).ok_or_else(overflow)?,
                            (marks.count() - 1) * 64,
                        )?;
                        plan.diagonals.push(edge);
                    }
                }
            } else {
                plan.count_pieces(face, n, range.len(), ledger)?;
            }
            plan.faces.push(FacePlan {
                slabs: range,
                triangles,
            });
        }
        let cut_vertices = plan.vertices - source.positions.len();
        let added_edges = cut_vertices
            .checked_add(plan.face_count - source.faces.len())
            .ok_or_else(overflow)?;
        let corners = source
            .half_edges()
            .len()
            .checked_add(product(2, added_edges)?)
            .ok_or_else(overflow)?;
        charge_mesh(ledger, plan.vertices, plan.face_count, corners)?;
        ledger.charge_buffer(cut_vertices, 96)?;
        Ok(plan)
    }

    fn count_crossings(&mut self, crossings: usize) -> Result<(), ModelError> {
        self.vertices = self.vertices.checked_add(crossings).ok_or_else(overflow)?;
        Ok(())
    }

    fn count_pieces(
        &mut self,
        face: &Face,
        corners: usize,
        pieces: usize,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        self.face_count = self.face_count.checked_add(pieces).ok_or_else(overflow)?;
        ledger.charge_work(product(pieces, corners)?)?;
        ledger.charge_buffer(
            product(pieces, face.meta.tags.len() + face.meta.origins.len())?,
            size_of::<crate::material::TagId>(),
        )
    }
}

fn diagonals([a, b, c]: [usize; 3], n: usize) -> impl Iterator<Item = [usize; 2]> {
    // Every internal edge is used in both directions. Visit the ascending use once.
    [[a, b], [b, c], [c, a]]
        .into_iter()
        .filter(move |&[a, b]| a < b && b != a + 1 && (a, b) != (0, n - 1))
}

fn has_marked_diagonal(
    source: &PolyMesh,
    id: FaceId,
    face: &Face,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let triangles = source
        .tessellated_face_with(id, &mut || {
            control.check()?;
            ledger.charge_work(1)
        })?
        .expect("explicit tessellation");
    ledger.charge_work(product(triangles.len(), 3)?)?;
    for &tri in triangles {
        control.check()?;
        for side in diagonals(tri.map(|i| i as usize), face.corners.len()) {
            if !source
                .edge_marks(side.map(|i| face.corners[i].vertex))
                .is_empty()
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn check_face_shape(
    source: &PolyMesh,
    id: FaceId,
    face: &Face,
    tessellated: bool,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let Some((normal, _)) = planar_face(source, id, control)? else {
        return if tessellated {
            Ok(false)
        } else {
            Err(invalid(format!("face {} must be planar", id.0)))
        };
    };
    let n = face.corners.len();
    for j in 0..n {
        control.check()?;
        let [p, q, r] = [j, (j + 1) % n, (j + 2) % n]
            .map(|k| source.positions[face.corners[k].vertex.0 as usize]);
        if dot(normal, cross(sub(q, p), sub(r, q))) < 0.0 {
            return Err(invalid("slicing requires convex faces"));
        }
    }
    Ok(true)
}

// Test actual corner UVs even when the face carries a projection basis. Choose a
// well-spread anchor triangle so narrow or collinear boundary turns do not decide
// whether the entire polygon shares one interpolation function.
fn affine_uvs(source: &PolyMesh, face: &Face, control: CsgControl<'_>) -> Result<bool, ModelError> {
    let first = face.corners[0];
    let origin = source.positions[first.vertex.0 as usize];
    let offset = |c: Corner| sub(source.positions[c.vertex.0 as usize], origin);
    let mut second = first;
    let mut span = 0.0;
    for &corner in &face.corners[1..] {
        control.check()?;
        let distance = length(offset(corner));
        if distance > span {
            second = corner;
            span = distance;
        }
    }
    let scaled = |corner| offset(corner).map(|component| component / span);
    let u = scaled(second);
    let mut third = first;
    let mut area: Vec3D = [0.0; 3];
    for &corner in &face.corners[1..] {
        control.check()?;
        let candidate = cross(u, scaled(corner));
        if length(candidate) > length(area) {
            third = corner;
            area = candidate;
        }
    }
    let mut axis = 0;
    for next in 1..3 {
        if area[next].abs() > area[axis].abs() {
            axis = next;
        }
    }
    if area[axis] == 0.0 {
        return Ok(false);
    }
    let v = scaled(third);
    for &corner in &face.corners[1..] {
        control.check()?;
        let p = scaled(corner);
        let s = cross(p, v)[axis] / area[axis];
        let t = cross(u, p)[axis] / area[axis];
        for channel in 0..2 {
            let base = f64::from(first.uv0[channel]);
            let along_u = s * (f64::from(second.uv0[channel]) - base);
            let along_v = t * (f64::from(third.uv0[channel]) - base);
            let expected = base + along_u + along_v;
            let actual = f64::from(corner.uv0[channel]);
            let rounding = 64.0 * f64::EPSILON * (base.abs() + along_u.abs() + along_v.abs());
            if expected as f32 != corner.uv0[channel] && (expected - actual).abs() > rounding {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

struct Cuts<'a> {
    source: &'a PolyMesh,
    slabs: &'a Slabs,
    positions: Vec<Vec3D>,
    intersections: BTreeMap<([VertId; 2], usize), VertId>,
    control: CsgControl<'a>,
}

struct SliceOutput {
    faces: Vec<Face>,
    normals: CornerNormalEdits,
}

type ShadingSample = (Option<[f32; 3]>, Option<[f32; 3]>);

impl Cuts<'_> {
    fn for_each_segment(
        &self,
        [a, b]: [VertId; 2],
        mut visit: impl FnMut(VertId, VertId),
    ) -> Result<(), ModelError> {
        self.control.check()?;
        let edge = canonical_edge(a, b);
        let [mut prev, mut end] = edge;
        if self.slabs.coord(&self.source.positions, prev)
            > self.slabs.coord(&self.source.positions, end)
        {
            std::mem::swap(&mut prev, &mut end);
        }
        for (_, &vertex) in self
            .intersections
            .range((edge, 0)..=(edge, self.slabs.planes.len()))
        {
            self.control.check()?;
            visit(prev, vertex);
            prev = vertex;
        }
        visit(prev, end);
        Ok(())
    }

    fn clip(
        &mut self,
        polygon: &[Corner],
        face: &Face,
        range: Range<usize>,
        normal: impl Fn(usize) -> ShadingSample,
        output: &mut SliceOutput,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        let n = polygon.len();
        for slab in range {
            self.control.check()?;
            let (lo, hi) = (self.slabs.planes[slab], self.slabs.planes[slab + 1]);
            let mut corners = Vec::new();
            let id = FaceId(output.faces.len() as u32);
            for j in 0..n {
                self.control.check()?;
                let k = (j + 1) % n;
                let (p, q) = (polygon[j], polygon[k]);
                let x = self.slabs.coord(&self.source.positions, p.vertex);
                let y = self.slabs.coord(&self.source.positions, q.vertex);
                if (lo..=hi).contains(&x) {
                    output
                        .normals
                        .push(id, corners.len(), normal(j).0, ledger)?;
                    corners.push(p);
                }
                let planes = if x < y {
                    [slab, slab + 1]
                } else {
                    [slab + 1, slab]
                };
                for plane in planes {
                    let h = self.slabs.planes[plane];
                    if x.min(y) < h && h < x.max(y) {
                        let (corner, t) = self.corner(plane, p, q)?;
                        let normal = interpolate_normal(normal(j), normal(k), t)?;
                        output.normals.push(id, corners.len(), normal, ledger)?;
                        corners.push(corner);
                    }
                }
            }
            output.faces.push(Face {
                corners,
                meta: face.meta.clone(),
            });
        }
        Ok(())
    }

    fn corner(&mut self, plane: usize, p: Corner, q: Corner) -> Result<(Corner, f64), ModelError> {
        let edge = canonical_edge(p.vertex, q.vertex);
        let [mut a, mut b] = edge.map(|v| self.source.positions[v.0 as usize]);
        let [mut uv, mut end_uv] = if p.vertex == edge[0] {
            [p.uv0, q.uv0]
        } else {
            [q.uv0, p.uv0]
        };
        let axis = self.slabs.axis;
        let h = self.slabs.planes[plane];
        // Interpolate from the nearer end so a cut one ULP away from it does not
        // round to the endpoint in the other coordinates. Ties use vertex order.
        let swap = (h - a[axis]).abs() > (h - b[axis]).abs();
        if swap {
            std::mem::swap(&mut a, &mut b);
            std::mem::swap(&mut uv, &mut end_uv);
        }
        let t = (h - a[axis]) / (b[axis] - a[axis]);
        let id = match self.intersections.entry((edge, plane)) {
            std::collections::btree_map::Entry::Occupied(e) => *e.get(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let id = VertId(self.positions.len().try_into().map_err(|_| overflow())?);
                let mut point: Vec3D = std::array::from_fn(|i| (b[i] - a[i]).mul_add(t, a[i]));
                point[axis] = h;
                self.positions.push(point);
                e.insert(id);
                id
            }
        };
        let corner = Corner {
            vertex: id,
            uv0: std::array::from_fn(|i| {
                ((1.0 - t) * f64::from(uv[i]) + t * f64::from(end_uv[i])) as f32
            }),
        };
        let along_pq = if p.vertex == edge[usize::from(swap)] {
            t
        } else {
            1.0 - t
        };
        Ok((corner, along_pq))
    }
}

fn interpolate_normal(
    a: ShadingSample,
    b: ShadingSample,
    t: f64,
) -> Result<Option<[f32; 3]>, ModelError> {
    if a.0.is_none() && b.0.is_none() {
        return Ok(None);
    }
    let a = a.1.expect("source shading sample").map(f64::from);
    let b = b.1.expect("source shading sample").map(f64::from);
    normalize(add(mul_scalar(a, 1.0 - t), mul_scalar(b, t)))
        .map(|n| Some(n.map(|v| v as f32)))
        .ok_or_else(|| invalid("slicing interpolated opposing corner normals"))
}
