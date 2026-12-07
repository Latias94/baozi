//! Coplanar geometry for the bevel fan, with source seams for retained-face rebuilding.

use std::ops::Range;

use super::super::planar_face;
use super::{Work, invalid};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, UvScaleMode};
use crate::math::{Vec3D, cross, dot, length, normalize, sub};
use crate::mesh::{Corner, EdgeId, FaceId, HalfEdgeId, PolyMesh};

const UNASSIGNED: FaceId = FaceId(u32::MAX);
const NORMAL_EPS: f64 = 1e-9;
const PLANE_EPS: f64 = 64.0 * f64::EPSILON;
const UV_EPS: f64 = 1e-5;

pub(super) struct Supports {
    /// Face-indexed geometric representatives for the bevel fan.
    pub support_of: Vec<FaceId>,
    /// Complete geometric domains, ordered by their first source face.
    pub regions: Vec<Region>,
    /// Source normals, with zero for an untouched tessellation lacking a net normal.
    /// Index by the representative for a geometric support normal.
    pub normals: Vec<Vec3D>,
}

pub(super) struct Region {
    /// Representative of the geometric support plane.
    pub seed: FaceId,
    /// Members in source arena order, including untouched singleton faces.
    pub faces: Vec<FaceId>,
    /// Oriented source half-edges, with the outer loop first and any holes following.
    /// Split cycles at a pinched fan may share the original source vertex between loops.
    pub loops: Vec<Vec<HalfEdgeId>>,
    /// Internal logical boundaries to clip against the finite retained domain. Both source
    /// incidences remain available through `PolyMesh::edge_half_edges`.
    pub seams: Vec<EdgeId>,
}

/// Arranges an already validated source surface. A virtual support crosses coplanar seams
/// for fan geometry. A separate logical partition keeps each seam between retained cells,
/// even when the geometric faces on either side can also be reached around the seam.
pub(super) fn build(
    source: &PolyMesh,
    selected: &[bool],
    work: &mut Work<'_>,
) -> Result<Supports, ModelError> {
    work.step(0)?;
    if selected.len() != source.edges().len() {
        return Err(invalid("bevel selection does not match the source edges"));
    }
    let (mut arrangement, seeds) = Arrangement::new(source, selected, work)?;
    let count = source.faces.len();
    let mut support_of = filled(count, UNASSIGNED, work)?;
    let mut queue = Vec::new();
    for kind in [Seed::Selected, Seed::Incident] {
        work.step(1)?;
        for (index, &seed) in seeds.iter().enumerate() {
            work.step(1)?;
            if seed == kind && support_of[index] == UNASSIGNED {
                let id = FaceId(index as u32);
                if kind != Seed::Incident || arrangement.is_planar(id, work)? {
                    arrangement.flood(id, &mut support_of, &mut queue, work)?;
                }
            }
        }
    }

    let mut logical_of = filled(count, UNASSIGNED, work)?;
    let mut regions = arrangement.regions(&mut support_of, &mut logical_of, work)?;
    if regions.len() < count {
        let mut partition = Partition::new(&arrangement, &support_of, &mut logical_of, work)?;
        let mut boundaries = Boundaries::new(&arrangement, &support_of, work)?;
        for region in &mut regions {
            work.step(1)?;
            if region.faces.len() > 1 {
                partition.split(&arrangement, region, &mut queue, work)?;
                boundaries.trace(partition.logical_of, region, work)?;
            }
        }
    }
    Ok(Supports {
        support_of,
        regions,
        normals: arrangement.normals,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seed {
    Untouched,
    Incident,
    Selected,
}

#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3D,
    origin: Vec3D,
}

struct Arrangement<'a> {
    source: &'a PolyMesh,
    selected: &'a [bool],
    starts: Vec<usize>,
    normals: Vec<Vec3D>,
    planar: Vec<Option<bool>>,
}

impl<'a> Arrangement<'a> {
    fn new(
        source: &'a PolyMesh,
        selected: &'a [bool],
        work: &mut Work<'_>,
    ) -> Result<(Self, Vec<Seed>), ModelError> {
        let mut incident = filled(source.positions.len(), false, work)?;
        for (edge, &is_selected) in source.edges().iter().zip(selected) {
            work.step(1)?;
            if is_selected {
                let [a, b] = edge.vertices;
                incident[a.0 as usize] = true;
                incident[b.0 as usize] = true;
            }
        }

        let count = source.faces.len();
        let mut starts = work.vec(count)?;
        let mut normals = work.vec(count)?;
        let mut seeds = work.vec(count)?;
        let mut start = 0;
        for (index, face) in source.faces.iter().enumerate() {
            work.step(1)?;
            let id = FaceId(index as u32);
            let normal = match source.face_normal_with(id, &mut || work.step(1)) {
                Ok(normal) => normal,
                // A folded tessellated face can have zero net Newell area. It can still
                // survive verbatim when the bevel does not need a plane at that face.
                Err(err)
                    if err.kind == ModelErrorKind::NonManifoldInput
                        && source.has_tessellation(id) =>
                {
                    [0.0; 3]
                }
                Err(err) => return Err(err),
            };
            let end = start + face.corners.len();
            let mut seed = Seed::Untouched;
            for edge in &source.half_edges()[start..end] {
                work.step(1)?;
                if selected[edge.edge.0 as usize] {
                    seed = Seed::Selected;
                    break;
                }
                if incident[edge.origin.0 as usize] {
                    seed = Seed::Incident;
                }
            }
            starts.push(start);
            normals.push(normal);
            seeds.push(seed);
            start = end;
        }
        Ok((
            Self {
                source,
                selected,
                starts,
                normals,
                planar: filled(count, None, work)?,
            },
            seeds,
        ))
    }

    fn edge_range(&self, face: FaceId) -> Range<usize> {
        let index = face.0 as usize;
        let start = self.starts[index];
        start..start + self.source.faces[index].corners.len()
    }

    fn twin(&self, edge: usize) -> Result<HalfEdgeId, ModelError> {
        self.source.half_edges()[edge]
            .twin
            .ok_or_else(|| invalid("bevel supports require paired source half-edges"))
    }

    fn plane(&self, face: FaceId) -> Plane {
        let index = face.0 as usize;
        let corner = self.source.faces[index].corners[0];
        Plane {
            normal: self.normals[index],
            origin: self.source.positions[corner.vertex.0 as usize],
        }
    }

    fn is_planar(&mut self, face: FaceId, work: &mut Work<'_>) -> Result<bool, ModelError> {
        let index = face.0 as usize;
        if let Some(result) = self.planar[index] {
            return Ok(result);
        }
        let result = if self.normals[index] == [0.0; 3] {
            false
        } else {
            let count = self.source.faces[index].corners.len();
            // The shared check polls during both the normal and the distance passes.
            work.step(count)?;
            work.step(count)?;
            planar_face(self.source, face, work.control)?.is_some()
        };
        self.planar[index] = Some(result);
        Ok(result)
    }

    fn fits(&self, face: FaceId, plane: Plane, work: &mut Work<'_>) -> Result<bool, ModelError> {
        let index = face.0 as usize;
        if length(sub(self.normals[index], plane.normal)) > NORMAL_EPS {
            return Ok(false);
        }
        for corner in &self.source.faces[index].corners {
            work.step(1)?;
            let point = self.source.positions[corner.vertex.0 as usize];
            let delta = sub(point, plane.origin);
            // Bound distance by roundoff in the seed-local displacement.
            let scale = length(delta);
            let distance = dot(plane.normal, delta).abs();
            if !scale.is_finite() || !distance.is_finite() || distance > PLANE_EPS * scale {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn flood(
        &mut self,
        seed: FaceId,
        support_of: &mut [FaceId],
        queue: &mut Vec<FaceId>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        if !self.is_planar(seed, work)? {
            return Err(invalid(format!(
                "bevel requires planar support face {}",
                seed.0
            )));
        }
        support_of[seed.0 as usize] = seed;
        let plane = self.plane(seed);
        if !self.fits(seed, plane, work)? {
            return Ok(());
        }
        queue.clear();
        work.reserve_one(queue)?;
        queue.push(seed);
        let mut first = seed;
        let mut next = 0;
        while let Some(&face) = queue.get(next) {
            work.step(1)?;
            next += 1;
            for index in self.edge_range(face) {
                work.step(1)?;
                let edges = self.source.half_edges();
                if self.selected[edges[index].edge.0 as usize] {
                    continue;
                }
                let neighbor = edges[self.twin(index)?.0 as usize].face;
                let slot = &mut support_of[neighbor.0 as usize];
                if *slot == UNASSIGNED
                    && self.fits(neighbor, plane, work)?
                    && self.is_planar(neighbor, work)?
                {
                    *slot = seed;
                    first = first.min(neighbor);
                    work.reserve_one(queue)?;
                    queue.push(neighbor);
                }
            }
        }
        if first != seed {
            // The minimum face can represent the plane only when its own plane fits
            // the whole region. This does not change the anchor used during the flood.
            let representative = self.plane(first);
            for &face in &*queue {
                work.step(1)?;
                if !self.fits(face, representative, work)? {
                    return Ok(());
                }
            }
            for &face in &*queue {
                work.step(1)?;
                support_of[face.0 as usize] = first;
            }
        }
        Ok(())
    }

    fn regions(
        &self,
        support_of: &mut [FaceId],
        logical_of: &mut [FaceId],
        work: &mut Work<'_>,
    ) -> Result<Vec<Region>, ModelError> {
        let mut indices = filled(support_of.len(), usize::MAX, work)?;
        let mut regions = Vec::<Region>::new();
        for (index, seed) in support_of.iter_mut().enumerate() {
            work.step(1)?;
            let face = FaceId(index as u32);
            if *seed == UNASSIGNED {
                *seed = face;
            }
            let slot = &mut indices[seed.0 as usize];
            if *slot == usize::MAX {
                *slot = regions.len();
                work.reserve_one(&mut regions)?;
                regions.push(Region {
                    seed: *seed,
                    faces: work.vec(1)?,
                    loops: Vec::new(),
                    seams: Vec::new(),
                });
            }
            let faces = &mut regions[*slot].faces;
            work.reserve_one(faces)?;
            faces.push(face);
        }
        for region in &mut regions {
            work.step(1)?;
            if let [face] = *region.faces {
                logical_of[face.0 as usize] = face;
                let range = self.edge_range(face);
                let mut boundary = work.vec(range.len())?;
                for index in range {
                    work.step(1)?;
                    boundary.push(HalfEdgeId(index as u32));
                }
                region.loops = work.vec(1)?;
                region.loops.push(boundary);
            }
        }
        Ok(regions)
    }
}

struct Partition<'a> {
    barrier: Vec<bool>,
    tried: Vec<FaceId>,
    logical_of: &'a mut [FaceId],
}

impl<'a> Partition<'a> {
    fn new(
        arrangement: &Arrangement<'_>,
        support_of: &[FaceId],
        logical_of: &'a mut [FaceId],
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let source = arrangement.source;
        let mut barrier = work.vec(source.edges().len())?;
        for (index, edge) in source.edges().iter().enumerate() {
            work.step(1)?;
            let id = EdgeId(index as u32);
            let Some([first, second]) = source.edge_half_edges(id) else {
                return Err(invalid("bevel supports require two source edge incidences"));
            };
            let [a, b] = [first, second].map(|id| source.half_edges()[id.0 as usize].face);
            barrier.push(
                support_of[a.0 as usize] != support_of[b.0 as usize]
                    || arrangement.selected[index]
                    || source.is_construction_edge(id)
                    || source.hard_edges().contains(&edge.vertices)
                    || !same_appearance(arrangement, [*first, *second], [a, b], work)?,
            );
        }
        Ok(Self {
            barrier,
            tried: filled(logical_of.len(), UNASSIGNED, work)?,
            logical_of,
        })
    }

    fn split(
        &mut self,
        arrangement: &Arrangement<'_>,
        region: &Region,
        queue: &mut Vec<FaceId>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let source = arrangement.source;
        let edges = source.half_edges();
        let normal = arrangement.normals[region.seed.0 as usize];
        for &seed in &region.faces {
            work.step(1)?;
            if self.logical_of[seed.0 as usize] != UNASSIGNED {
                continue;
            }
            self.logical_of[seed.0 as usize] = seed;
            let Some(uv) = UvMap::fit(source, seed, normal, work)? else {
                continue;
            };
            queue.clear();
            work.reserve_one(queue)?;
            queue.push(seed);
            let mut next = 0;
            while let Some(&face) = queue.get(next) {
                work.step(1)?;
                next += 1;
                for index in arrangement.edge_range(face) {
                    work.step(1)?;
                    if self.barrier[edges[index].edge.0 as usize] {
                        continue;
                    }
                    let neighbor = edges[arrangement.twin(index)?.0 as usize].face;
                    let i = neighbor.0 as usize;
                    if self.logical_of[i] != UNASSIGNED || self.tried[i] == seed {
                        continue;
                    }
                    // Both rejection tests remain true as this cell grows.
                    self.tried[i] = seed;
                    if !uv.matches(source, &source.faces[i].corners, work)?
                        || self.would_orphan_seam(arrangement, neighbor, seed, work)?
                    {
                        continue;
                    }
                    self.logical_of[i] = seed;
                    work.reserve_one(queue)?;
                    queue.push(neighbor);
                }
            }
        }
        Ok(())
    }

    fn would_orphan_seam(
        &self,
        arrangement: &Arrangement<'_>,
        face: FaceId,
        seed: FaceId,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let edges = arrangement.source.half_edges();
        for index in arrangement.edge_range(face) {
            work.step(1)?;
            if self.barrier[edges[index].edge.0 as usize] {
                let other = edges[arrangement.twin(index)?.0 as usize].face;
                if self.logical_of[other.0 as usize] == seed {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

fn same_appearance(
    arrangement: &Arrangement<'_>,
    halves: [HalfEdgeId; 2],
    faces: [FaceId; 2],
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let source = arrangement.source;
    let [a, b] = faces.map(|id| &source.faces[id.0 as usize]);
    let (a_meta, b_meta) = (&a.meta, &b.meta);
    if a_meta.material != b_meta.material
        || a_meta.smoothing_group != b_meta.smoothing_group
        || a_meta.uv_scale_mode != b_meta.uv_scale_mode
        || a_meta.uv_basis != b_meta.uv_basis
        || a_meta.tags.len() != b_meta.tags.len()
    {
        return Ok(false);
    }
    for (a, b) in a_meta.tags.iter().zip(&b_meta.tags) {
        work.step(1)?;
        if a != b {
            return Ok(false);
        }
    }
    if uses_world_basis(a_meta) {
        return Ok(true);
    }
    let ends = |half: HalfEdgeId, face: FaceId| {
        let index = half.0 as usize;
        let first = arrangement.starts[face.0 as usize];
        let next = source.half_edges()[index].next.0 as usize;
        let corners = &source.faces[face.0 as usize].corners;
        [corners[index - first].uv0, corners[next - first].uv0]
    };
    let ([a0, a1], [b0, b1]) = (ends(halves[0], faces[0]), ends(halves[1], faces[1]));
    Ok(close_uv(a0.map(f64::from), b1) && close_uv(a1.map(f64::from), b0))
}

fn uses_world_basis(meta: &FaceMeta) -> bool {
    meta.uv_scale_mode == UvScaleMode::WorldTexelDensity && meta.uv_basis.is_some()
}

fn close_uv(expected: [f64; 2], actual: [f32; 2]) -> bool {
    (expected[0] - f64::from(actual[0])).abs() <= UV_EPS
        && (expected[1] - f64::from(actual[1])).abs() <= UV_EPS
}

pub(super) enum UvMap {
    WorldBasis,
    Affine {
        origin: Vec3D,
        along: Vec3D,
        across: Vec3D,
        base: f64,
        tip: [f64; 2],
        samples: [[f64; 2]; 3],
    },
}

impl UvMap {
    pub(super) fn fit(
        source: &PolyMesh,
        seed: FaceId,
        normal: Vec3D,
        work: &mut Work<'_>,
    ) -> Result<Option<Self>, ModelError> {
        let face = &source.faces[seed.0 as usize];
        if uses_world_basis(&face.meta) {
            return Ok(Some(Self::WorldBasis));
        }
        let first = face.corners[0];
        let origin = source.positions[first.vertex.0 as usize];
        let delta = |corner: Corner| sub(source.positions[corner.vertex.0 as usize], origin);
        let (mut second, mut span) = (first, 0.0);
        for &corner in &face.corners[1..] {
            work.step(1)?;
            let distance = length(delta(corner));
            if distance > span {
                (second, span) = (corner, distance);
            }
        }
        let Some(along) = normalize(delta(second)) else {
            return Ok(None);
        };
        let across = cross(normal, along);
        let (mut third, mut height) = (first, 0.0_f64);
        for &corner in &face.corners[1..] {
            work.step(1)?;
            let side = dot(delta(corner), across);
            if side.abs() > height.abs() {
                (third, height) = (corner, side);
            }
        }
        if height == 0.0 {
            return Ok(None);
        }
        let uv = Self::Affine {
            origin,
            along,
            across,
            base: dot(delta(second), along),
            tip: [dot(delta(third), along), height],
            samples: [first, second, third].map(|corner| corner.uv0.map(f64::from)),
        };
        Ok(uv.matches(source, &face.corners, work)?.then_some(uv))
    }

    fn matches(
        &self,
        source: &PolyMesh,
        corners: &[Corner],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let Self::Affine {
            origin,
            along,
            across,
            base,
            tip,
            samples,
        } = *self
        else {
            return Ok(true);
        };
        for corner in corners {
            work.step(1)?;
            let delta = sub(source.positions[corner.vertex.0 as usize], origin);
            let b = dot(delta, across) / tip[1];
            let a = (dot(delta, along) - b * tip[0]) / base;
            let expected = std::array::from_fn(|i| {
                samples[0][i]
                    + a * (samples[1][i] - samples[0][i])
                    + b * (samples[2][i] - samples[0][i])
            });
            if !close_uv(expected, corner.uv0) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

struct Boundaries<'a, 'b> {
    arrangement: &'a Arrangement<'b>,
    support_of: &'a [FaceId],
    visited: Vec<bool>,
    offsets: Vec<usize>,
    chain: Vec<HalfEdgeId>,
}

impl<'a, 'b> Boundaries<'a, 'b> {
    fn new(
        arrangement: &'a Arrangement<'b>,
        support_of: &'a [FaceId],
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let source = arrangement.source;
        Ok(Self {
            arrangement,
            support_of,
            visited: filled(source.half_edges().len(), false, work)?,
            offsets: filled(source.positions.len(), usize::MAX, work)?,
            chain: Vec::new(),
        })
    }

    fn trace(
        &mut self,
        logical_of: &[FaceId],
        region: &mut Region,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let arrangement = self.arrangement;
        let edges = arrangement.source.half_edges();
        for &face in &region.faces {
            work.step(1)?;
            for index in arrangement.edge_range(face) {
                work.step(1)?;
                let twin = arrangement.twin(index)?.0 as usize;
                let other = edges[twin].face;
                if self.support_of[other.0 as usize] != region.seed {
                    if !self.visited[index] {
                        self.trace_loop(region.seed, index, &mut region.loops, work)?;
                    }
                } else if index < twin
                    && logical_of[face.0 as usize] != logical_of[other.0 as usize]
                {
                    work.reserve_one(&mut region.seams)?;
                    region.seams.push(edges[index].edge);
                }
            }
        }
        outer_first(
            arrangement.source,
            arrangement.plane(region.seed).normal,
            &mut region.loops,
            work,
        )
    }

    fn trace_loop(
        &mut self,
        seed: FaceId,
        start: usize,
        loops: &mut Vec<Vec<HalfEdgeId>>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let arrangement = self.arrangement;
        let edges = arrangement.source.half_edges();
        let mut current = start;
        loop {
            work.step(1)?;
            let vertex = edges[current].origin.0 as usize;
            let offset = self.offsets[vertex];
            if offset != usize::MAX {
                // Distinct geometric sectors may meet at a source vertex. Close the
                // completed cycle at that occurrence before continuing the fan walk.
                let closed = &self.chain[offset..];
                if closed.len() < 3 {
                    return Err(invalid("bevel support boundary has fewer than three edges"));
                }
                let mut boundary = work.vec(closed.len())?;
                for &half in closed {
                    work.step(1)?;
                    self.offsets[edges[half.0 as usize].origin.0 as usize] = usize::MAX;
                    boundary.push(half);
                }
                self.chain.truncate(offset);
                work.reserve_one(loops)?;
                loops.push(boundary);
            }
            if self.visited[current] {
                return if current == start && self.chain.is_empty() {
                    Ok(())
                } else {
                    Err(invalid("bevel support boundary does not close"))
                };
            }
            self.visited[current] = true;
            self.offsets[vertex] = self.chain.len();
            work.reserve_one(&mut self.chain)?;
            self.chain.push(HalfEdgeId(current as u32));

            // Advance around this vertex through the same support sector.
            current = edges[current].next.0 as usize;
            loop {
                work.step(1)?;
                let twin = arrangement.twin(current)?.0 as usize;
                if self.support_of[edges[twin].face.0 as usize] != seed {
                    break;
                }
                current = edges[twin].next.0 as usize;
            }
        }
    }
}

fn outer_first(
    source: &PolyMesh,
    normal: Vec3D,
    loops: &mut [Vec<HalfEdgeId>],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    let fail = || invalid("bevel support does not have a single oriented outer boundary");
    if loops.len() == 1 {
        return Ok(());
    }
    let edges = source.half_edges();
    let mut outer = None;
    for (index, boundary) in loops.iter().enumerate() {
        work.step(1)?;
        let origin = source.positions[edges[boundary[0].0 as usize].origin.0 as usize];
        let mut area = 0.0;
        for &id in boundary {
            work.step(1)?;
            let edge = &edges[id.0 as usize];
            let [a, b] = [edge.origin, edge.destination]
                .map(|v| sub(source.positions[v.0 as usize], origin));
            area += dot(normal, cross(a, b));
        }
        if !area.is_finite() || area == 0.0 || (area > 0.0 && outer.replace(index).is_some()) {
            return Err(fail());
        }
    }
    loops.swap(0, outer.ok_or_else(fail)?);
    Ok(())
}

fn filled<T: Copy>(count: usize, value: T, work: &mut Work<'_>) -> Result<Vec<T>, ModelError> {
    let mut buffer = work.vec(count)?;
    for _ in 0..count {
        work.step(1)?;
        buffer.push(value);
    }
    Ok(buffer)
}
