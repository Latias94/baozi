//! Continuous collision checks for the motion from source anchors to bevel vertices.

use std::cmp::Ordering::Equal;

use crate::budget::{overflow, product};
use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::{EdgeId, FaceId, PolyMesh, VertId, canonical_edge};

use super::{Owner, Work, invalid};

#[path = "swept_broad_phase.rs"]
mod broad_phase;
#[path = "swept_cells.rs"]
mod cells;
#[path = "swept_contact.rs"]
mod contact;

use broad_phase::Group;
use cells::{Entry, Simplex, overlaps};

pub(super) fn check(
    source: &PolyMesh,
    mesh: &PolyMesh,
    anchors: &[VertId],
    owners: &[Owner],
    support_of: &[FaceId],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    work.step(0)?;
    if anchors.len() != mesh.positions.len()
        || owners.len() != mesh.faces.len()
        || support_of.len() != source.faces.len()
    {
        return Err(invalid("incomplete bevel sweep provenance"));
    }
    for (&anchor, point) in anchors.iter().zip(&mesh.positions) {
        work.step(1)?;
        if anchor.0 as usize >= source.positions.len() || !point.iter().all(|x| x.is_finite()) {
            return Err(invalid("invalid bevel sweep vertex or anchor"));
        }
    }
    let mut scene = Scene {
        source,
        mesh,
        anchors,
        owners,
        support_of,
        joins: Vec::new(),
        corner_supports: Vec::new(),
        retained_tracks: Vec::new(),
        support_vertices: work.vec(
            source
                .half_edges()
                .len()
                .checked_add(mesh.half_edges().len())
                .ok_or_else(overflow)?,
        )?,
    };
    scene.collect_support_vertices(work)?;
    let mut entries = Vec::new();
    scene.collect_triangles(source, true, &mut entries, work)?;
    scene.collect_triangles(mesh, false, &mut entries, work)?;
    scene.collect_boundaries(&mut entries, work)?;
    broad_phase::check(&scene, &mut entries, work)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    SourceTriangle(FaceId),
    OutputTriangle(FaceId),
    Patch(FaceId),
    Boundary(EdgeId),
}

impl Kind {
    fn moves(self) -> bool {
        matches!(self, Self::Patch(_) | Self::Boundary(_))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sample {
    Start(VertId),
    End(VertId),
}

type SupportPoint = (FaceId, bool, Sample);

struct Scene<'a> {
    source: &'a PolyMesh,
    mesh: &'a PolyMesh,
    anchors: &'a [VertId],
    owners: &'a [Owner],
    support_of: &'a [FaceId],
    joins: Vec<([Group; 2], VertId)>,
    corner_supports: Vec<(VertId, FaceId)>,
    support_vertices: Vec<(Sample, FaceId)>,
    retained_tracks: Vec<SupportPoint>,
}

impl Scene<'_> {
    fn position(&self, sample: Sample) -> Vec3D {
        match sample {
            Sample::Start(id) => self.source.positions[id.0 as usize],
            Sample::End(id) => self.mesh.positions[id.0 as usize],
        }
    }

    fn start(&self, id: VertId) -> Sample {
        Sample::Start(self.anchors[id.0 as usize])
    }

    fn end(&self, id: VertId) -> Sample {
        let start = self.start(id);
        let end = Sample::End(id);
        if self.position(start) == self.position(end) {
            start
        } else {
            end
        }
    }

    fn retained_support(&self, id: FaceId) -> Option<FaceId> {
        match self.owners[id.0 as usize] {
            Owner::Retained(face) => Some(face),
            Owner::Edge(_) | Owner::Corner(_) => None,
        }
    }

    fn patch_source(&self, group: Group) -> Option<[VertId; 2]> {
        match group {
            Group::Edge(id) => Some(self.source.edges()[id as usize].vertices),
            Group::Corner(id) => Some([VertId(id); 2]),
            Group::Static | Group::Boundary => None,
        }
    }

    fn collect_support_vertices(&mut self, work: &mut Work<'_>) -> Result<(), ModelError> {
        for (index, face) in self.source.faces.iter().enumerate() {
            work.step(1)?;
            for corner in &face.corners {
                work.step(1)?;
                let start = Sample::Start(corner.vertex);
                let support = self.support_of[index];
                self.support_vertices.push((start, support));
                work.reserve_one(&mut self.retained_tracks)?;
                self.retained_tracks.push((support, false, start));
            }
        }
        for (index, face) in self.mesh.faces.iter().enumerate() {
            work.step(1)?;
            if let Some(support) = self.retained_support(FaceId(index as u32)) {
                for corner in &face.corners {
                    work.step(1)?;
                    let end = self.end(corner.vertex);
                    self.support_vertices.push((end, support));
                    for (at_end, sample) in [(false, self.start(corner.vertex)), (true, end)] {
                        work.reserve_one(&mut self.retained_tracks)?;
                        self.retained_tracks.push((support, at_end, sample));
                    }
                }
            }
        }
        charge_sort(self.support_vertices.len(), work)?;
        self.support_vertices.sort_unstable();
        work.step(self.support_vertices.len())?;
        self.support_vertices.dedup();
        work.sort(self.retained_tracks.len())?;
        self.retained_tracks.sort_unstable();
        work.step(self.retained_tracks.len())?;
        self.retained_tracks.dedup();
        for (i, face) in self.mesh.faces.iter().enumerate() {
            work.step(1)?;
            let Owner::Corner(origin) = self.owners[i] else {
                continue;
            };
            for corner in &face.corners {
                work.step(1)?;
                let end = self.end(corner.vertex);
                let first = self
                    .support_vertices
                    .partition_point(|&(sample, _)| sample < end);
                for &(sample, support) in &self.support_vertices[first..] {
                    if sample != end {
                        break;
                    }
                    work.step(1)?;
                    work.reserve_one(&mut self.corner_supports)?;
                    self.corner_supports.push((origin, support));
                }
            }
        }
        work.sort(self.corner_supports.len())?;
        self.corner_supports.sort_unstable();
        work.step(self.corner_supports.len())?;
        self.corner_supports.dedup();
        Ok(())
    }

    fn support_track(&self, support: FaceId, end: bool) -> &[SupportPoint] {
        let lo = self
            .retained_tracks
            .partition_point(|&(face, state, _)| (face, state) < (support, end));
        let hi = self.retained_tracks[lo..]
            .partition_point(|&(face, state, _)| (face, state) == (support, end));
        &self.retained_tracks[lo..lo + hi]
    }

    fn on_support(&self, sample: Sample, support: FaceId) -> bool {
        self.support_vertices
            .binary_search(&(sample, support))
            .is_ok()
    }

    fn follows_support(
        &self,
        sweep: &Entry,
        surface: &Entry,
        plane: [Vec3D; 3],
        support: FaceId,
    ) -> bool {
        if let Kind::Patch(patch) = sweep.kind
            && matches!(surface.kind, Kind::SourceTriangle(_))
            && self.source_sector(sweep, surface, self.owners[patch.0 as usize], support)
        {
            // The source triangle owns the old sector of this moving rail.
            // Its retained triangles and moving boundaries are checked separately.
            return true;
        }
        // At least one moving rail or boundary endpoint must actually follow
        // this support. Coplanarity alone is insufficient. Test the remaining
        // samples exactly for a crossing of the support plane. A rail known
        // to be on the plane can round to either side during construction.
        let mut follows = false;
        let mut side = Equal;
        for &sample in &sweep.samples {
            let point = self.position(sample);
            // At an extremal AABB contact only the vertices on that plane
            // can contribute. In particular, the other end of a strip may
            // straddle the extension of the source face past that plane.
            if (0..3).any(|i| {
                sweep.bounds.max[i] == surface.bounds.min[i] && point[i] != sweep.bounds.max[i]
                    || sweep.bounds.min[i] == surface.bounds.max[i]
                        && point[i] != sweep.bounds.min[i]
            }) {
                continue;
            }
            if self.on_support(sample, support) {
                if let Sample::End(id) = sample {
                    follows |= self.on_support(self.start(id), support);
                }
                continue;
            }
            let next = PolyMesh::sweep_orientation(plane, point);
            if next != Equal {
                if side != Equal && side != next {
                    return false;
                }
                side = next;
            }
        }
        follows
    }

    fn source_sector(&self, sweep: &Entry, surface: &Entry, owner: Owner, support: FaceId) -> bool {
        if let Owner::Corner(origin) = owner {
            return surface.samples.contains(&Sample::Start(origin))
                && self
                    .corner_supports
                    .binary_search(&(origin, support))
                    .is_ok();
        }
        sweep.samples[3..].iter().any(|&end| {
            let Sample::End(id) = end else { return false };
            let start = self.start(id);
            sweep.samples[..3].contains(&start)
                && surface.samples.contains(&start)
                && self.on_support(end, support)
        })
    }

    fn collect_triangles(
        &self,
        surface: &PolyMesh,
        is_source: bool,
        entries: &mut Vec<Entry>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut max_corners = 0;
        for face in &surface.faces {
            work.step(1)?;
            max_corners = max_corners.max(face.corners.len());
        }
        // Same bound on triangulation scratch as surface validation. Only
        // one face is triangulated at a time.
        work.ledger.charge_buffer(max_corners, 256)?;
        for (i, face) in surface.faces.iter().enumerate() {
            let id = FaceId(i as u32);
            let n = face.corners.len();
            work.step(if surface.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            let triangles = surface.triangulate_face_with_control(id, work.control)?;
            for triangle in triangles {
                work.step(1)?;
                let mut ids = triangle.map(|corner| face.corners[corner].vertex);
                ids.sort_unstable();
                let kind = if is_source {
                    Kind::SourceTriangle(id)
                } else {
                    Kind::OutputTriangle(id)
                };
                let end = ids.map(|v| {
                    if is_source {
                        Sample::Start(v)
                    } else {
                        self.end(v)
                    }
                });
                if PolyMesh::sweep_projection(end.map(|v| self.position(v))).is_none() {
                    return Err(invalid(format!(
                        "collinear triangle in bevel sweep at {kind:?}"
                    )));
                }
                work.reserve_one(entries)?;
                entries.push(Entry::new(kind, end, end, self));
                if !is_source && self.retained_support(id).is_none() {
                    self.push_motion(Kind::Patch(id), ids, entries, work)?;
                }
            }
        }
        Ok(())
    }

    fn collect_boundaries(
        &mut self,
        entries: &mut Vec<Entry>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        for (i, edge) in self.mesh.edges().iter().enumerate() {
            work.step(1)?;
            let id = EdgeId(i as u32);
            let faces = self.mesh.edge_pair(id)?.map(|half| half.face);
            let [a, b] = faces.map(|face| self.retained_support(face));
            let mut groups = faces.map(|face| Group::of(Kind::Patch(face), self));
            if groups[0] != groups[1]
                && let Some(origin) = self.common_origin(groups)
            {
                groups.sort_unstable();
                work.reserve_one(&mut self.joins)?;
                self.joins.push((groups, origin));
            }
            // A patch already sweeps all of its sides. Internal seams of a
            // retained support do not bound a moving geometric surface.
            if let (Some(a), Some(b)) = (a, b)
                && a != b
            {
                let [u, v] = edge.vertices;
                let source_edge =
                    canonical_edge(self.anchors[u.0 as usize], self.anchors[v.0 as usize]);
                let surviving = if let Some(edge) = self.source.edge_id(source_edge) {
                    let supports = self
                        .source
                        .edge_pair(edge)?
                        .map(|h| self.support_of[h.face.0 as usize]);
                    supports == [a, b] || supports == [b, a]
                } else {
                    false
                };
                self.push_motion(Kind::Boundary(id), [u, v, v], entries, work)?;
                if surviving
                    && let Some(entry) = entries.last_mut()
                    && entry.kind == Kind::Boundary(id)
                {
                    entry.use_endpoint_tracks(self);
                }
            }
        }
        work.sort(self.joins.len())?;
        self.joins.sort_unstable();
        work.step(self.joins.len())?;
        self.joins.dedup();
        Ok(())
    }

    fn push_motion(
        &self,
        kind: Kind,
        ids: [VertId; 3],
        entries: &mut Vec<Entry>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let start = ids.map(|v| self.start(v));
        let end = ids.map(|v| self.end(v));
        let (start, seam_split) = match kind {
            Kind::Patch(face) => self.patch_start(face, start),
            _ => (start, false),
        };
        if start != end {
            work.reserve_one(entries)?;
            let mut entry = Entry::new(kind, start, end, self);
            if seam_split {
                entry.stitched.len = 0;
            }
            entries.push(entry);
        }
        Ok(())
    }

    fn patch_start(&self, face: FaceId, start: [Sample; 3]) -> ([Sample; 3], bool) {
        let origin = match self.owners[face.0 as usize] {
            Owner::Edge(edge) => self.source.edges()[edge.0 as usize].vertices,
            Owner::Corner(v) => [v; 2],
            Owner::Retained(_) => unreachable!("patch owner"),
        };
        let [u, v] = origin.map(Sample::Start);
        if start.iter().any(|&s| s != u && s != v) {
            // A seam split can carry a source seam endpoint as its anchor.
            // Bound those starts by the whole originating edge or corner.
            ([u, v, v], true)
        } else {
            (start, false)
        }
    }

    fn intersects(
        &self,
        a: &Entry,
        b: &Entry,
        join: Option<VertId>,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let (a, b) = if a.kind.moves() { (a, b) } else { (b, a) };
        let common_end = a.shared_end(b);
        if let Some(origin) = join
            && contact::separates(self, a, b, Sample::Start(origin))
        {
            // Both owner surfaces move about the common source vertex. Their
            // join is tested by the moving pair at synchronized times.
            return Ok(false);
        }
        let support = match b.kind {
            Kind::SourceTriangle(face) => Some(self.support_of[face.0 as usize]),
            Kind::OutputTriangle(face) => self.retained_support(face),
            Kind::Patch(_) | Kind::Boundary(_) => None,
        };
        let b_points = b.samples.map(|v| self.position(v));
        let b_plane = [b_points[0], b_points[1], b_points[2]];
        if support.is_some_and(|id| self.follows_support(a, b, b_plane, id)) {
            return Ok(false);
        }
        let a_points = a.samples.map(|v| self.position(v));
        let stitched = b.kind.moves() && common_end >= 2;
        let interior_only = matches!((a.kind, b.kind), (Kind::Patch(_), Kind::Patch(_)))
            && a.hull.is_volume()
            && b.hull.is_volume();
        for &a_mask in a.parts(stitched, common_end) {
            let a_simplex = Simplex::new(a, &a_points, a_mask);
            for &b_mask in b.parts(stitched, common_end) {
                work.step(1)?;
                let b_simplex = Simplex::new(b, &b_points, b_mask);
                if !overlaps(a_simplex.bounds, b_simplex.bounds) {
                    continue;
                }
                let allowed = if interior_only {
                    if a_simplex.len != 4 || b_simplex.len != 4 {
                        continue;
                    }
                    None
                } else {
                    Some([
                        a_simplex.mask(|sample| {
                            b.samples.contains(&sample)
                                || self.source_rail_contact(sample, b.kind, b_plane)
                        }),
                        b_simplex.mask(|sample| a.samples.contains(&sample)),
                    ])
                };
                if PolyMesh::simplex_collision(a_simplex.points(), b_simplex.points(), allowed) {
                    return Ok(!contact::separates_in_time(self, a, b, support, work)?);
                }
            }
        }
        Ok(false)
    }

    fn source_rail_contact(&self, sample: Sample, kind: Kind, plane: [Vec3D; 3]) -> bool {
        let (Sample::End(vertex), Kind::SourceTriangle(face)) = (sample, kind) else {
            return false;
        };
        self.on_support(self.start(vertex), self.support_of[face.0 as usize])
            && PolyMesh::sweep_orientation(plane, self.position(sample)) == Equal
    }

    fn join_origin(&self, mut groups: [Group; 2]) -> Option<VertId> {
        groups.sort_unstable();
        let i = self
            .joins
            .binary_search_by_key(&groups, |&(groups, _)| groups)
            .ok()?;
        Some(self.joins[i].1)
    }

    fn common_origin(&self, groups: [Group; 2]) -> Option<VertId> {
        let [Some(a), Some(b)] = groups.map(|group| self.patch_source(group)) else {
            return None;
        };
        a.into_iter().find(|v| b.contains(v))
    }
}

fn charge_sort(count: usize, work: &mut Work<'_>) -> Result<(), ModelError> {
    work.step(product(
        count,
        1 + count.checked_ilog2().unwrap_or(0) as usize,
    )?)
}
