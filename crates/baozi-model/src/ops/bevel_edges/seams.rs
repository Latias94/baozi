//! Clipping and reconstruction of source seams in a retained support plane.

use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::error::ModelError;
use crate::math::{Vec3D, add, length, mul_scalar, sub};
use crate::mesh::{EdgeId, FaceId, PolyMesh, VertId};

use super::coalesce::Region;
use super::geometry::tolerance;
use super::{Arena, Marks, Work, invalid, key, polygon};

#[path = "seam_graph.rs"]
mod graph;

use graph::{Edge, FaceHint, FaceLoops, Graph, Side, source_face};

pub(super) struct Piece {
    /// Counterclockwise outer boundary followed by clockwise holes.
    pub loops: Vec<Vec<VertId>>,
    /// Source face on the material side for metadata and UV interpolation.
    pub face: FaceId,
}

pub(super) fn partition(
    source: &PolyMesh,
    region: &Region,
    loops: Vec<Vec<VertId>>,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Piece>, ModelError> {
    work.step(0)?;
    if loops.is_empty() {
        return Ok(Vec::new());
    }
    if region.seams.is_empty() {
        let mut pieces = work.vec(1)?;
        pieces.push(Piece {
            loops,
            face: region.seed,
        });
        return Ok(pieces);
    }

    let plane = Projection::new(source, region.seed, work)?;
    let mut clipper = Clipper::new(plane, loops, arena, work)?;
    for &edge in &region.seams {
        work.step(1)?;
        clipper.clip(Seam::new(source, edge, false)?, arena, work)?;
    }

    let pieces = clipper.finish(Some((source, region)), arena, work)?;
    let mut result = work.vec(pieces.len())?;
    for (loops, hint) in pieces {
        work.step(1)?;
        let face = match hint {
            Some(hint) => hint.face,
            None => source_face(source, region, &loops[0], plane, arena, work)?,
        };
        result.push(Piece { loops, face });
    }
    Ok(result)
}

/// Keeps the piecewise-affine UVs of a trimmed authored polygon.
pub(super) fn partition_uvs(
    source: &PolyMesh,
    piece: Piece,
    arena: &mut Arena,
    work: &mut Work<'_>,
) -> Result<Vec<Piece>, ModelError> {
    let face = piece.face;
    let plane = Projection::new(source, face, work)?;
    let mut clipper = Clipper::new(plane, piece.loops, arena, work)?;
    for ends in super::uv::diagonals(source, face, work)? {
        work.step(1)?;
        clipper.clip(
            Seam {
                ends,
                faces: [face; 2],
                marks: Marks {
                    construction: true,
                    hard: false,
                },
                connector: false,
                original: false,
            },
            arena,
            work,
        )?;
    }
    let pieces = clipper.finish(None, arena, work)?;
    let mut result = work.vec(pieces.len())?;
    for (loops, _) in pieces {
        work.step(1)?;
        result.push(Piece { loops, face });
    }
    Ok(result)
}

type Point = [f64; 2];

#[derive(Clone, Copy)]
struct Projection {
    axes: [usize; 2],
    origin: Point,
}

impl Projection {
    fn new(source: &PolyMesh, seed: FaceId, work: &mut Work<'_>) -> Result<Self, ModelError> {
        let normal = source.face_normal_with(seed, &mut || work.step(1))?;
        let (_, u, v) = polygon::projection(normal);
        let axes = [u, v];
        let corner = source.faces[seed.0 as usize].corners[0].vertex;
        let origin = axes.map(|i| source.positions[corner.0 as usize][i]);
        Ok(Self { axes, origin })
    }

    fn project(self, point: Vec3D) -> Point {
        self.axes.map(|i| point[i])
    }

    fn local(self, point: Vec3D) -> Point {
        delta(self.project(point), self.origin)
    }

    fn vertex(self, points: &[Vec3D], id: VertId) -> Point {
        self.project(points[id.0 as usize])
    }
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn wedge(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn orientation(a: Point, b: Point, c: Point) -> Ordering {
    PolyMesh::projected_orientation([a, b, c].map(|[x, y]| [x, y, 0.0]), 2)
}

fn winding_step(a: Point, b: Point, p: Point) -> i32 {
    if a[1] <= p[1] && p[1] < b[1] && orientation(a, b, p) == Greater {
        1
    } else if b[1] <= p[1] && p[1] < a[1] && orientation(a, b, p) == Less {
        -1
    } else {
        0
    }
}

fn on_segment(a: Point, b: Point, p: Point) -> bool {
    (0..2).all(|axis| (a[axis].min(b[axis])..=a[axis].max(b[axis])).contains(&p[axis]))
        && orientation(a, b, p) == Equal
}

fn loop_edges<T: Copy>(vertices: &[T]) -> impl Iterator<Item = [T; 2]> + '_ {
    vertices
        .iter()
        .copied()
        .zip(vertices.iter().copied().cycle().skip(1))
        .map(|(a, b)| [a, b])
}

#[derive(Clone, Copy)]
struct Line {
    ends: [Point; 2],
    unit: Point,
    len: f64,
}

impl Line {
    fn new(ends: [Point; 2]) -> Result<Self, ModelError> {
        let [x, y] = delta(ends[1], ends[0]);
        let len = x.hypot(y);
        if !(len.is_finite() && len > 0.0) {
            return Err(invalid("bevel seam has a collapsed projected segment"));
        }
        Ok(Self {
            ends,
            unit: [x / len, y / len],
            len,
        })
    }

    fn at(self, station: f64) -> Point {
        if station == 0.0 {
            self.ends[0]
        } else if station == self.len {
            self.ends[1]
        } else {
            std::array::from_fn(|i| self.ends[0][i] + station * self.unit[i])
        }
    }

    fn station(self, point: Point) -> f64 {
        let [x, y] = delta(point, self.ends[0]);
        x * self.unit[0] + y * self.unit[1]
    }

    fn distance(self, point: Point) -> f64 {
        wedge(self.unit, delta(point, self.ends[0])).abs()
    }

    fn contact(self, boundary: Self) -> Contact {
        let eps = tolerance(self.len.max(boundary.len)).min(self.len.min(boundary.len) * 1e-8);
        let offset = delta(boundary.ends[0], self.ends[0]);
        let divisor = wedge(self.unit, boundary.unit);
        if boundary.ends.into_iter().all(|p| self.distance(p) <= eps)
            && self.ends.into_iter().all(|p| boundary.distance(p) <= eps)
        {
            let [a, b] = self.ends.map(|p| boundary.station(p));
            let [start, end] = [a.min(b).max(0.0), a.max(b).min(boundary.len)];
            if start > end + eps {
                return Contact::None;
            }
            let stations = [start, end.max(start)].map(|value| value.clamp(0.0, boundary.len));
            return Contact::Overlap(stations.map(|u| [self.station(boundary.at(u)), u]), eps);
        }
        if divisor != 0.0 {
            let s = wedge(offset, boundary.unit) / divisor;
            let u = wedge(offset, self.unit) / divisor;
            if (-eps..=self.len + eps).contains(&s) && (-eps..=boundary.len + eps).contains(&u) {
                return Contact::Point([s, u], eps);
            }
        }
        // An almost parallel hit at a finite endpoint can be better conditioned
        // in distance than in the intersection of the two supporting lines.
        for (s, point) in [0.0, self.len].into_iter().zip(self.ends) {
            let u = boundary.station(point);
            if boundary.distance(point) <= eps && (-eps..=boundary.len + eps).contains(&u) {
                return Contact::Point([s, u], eps);
            }
        }
        for (u, point) in [0.0, boundary.len].into_iter().zip(boundary.ends) {
            let s = self.station(point);
            if self.distance(point) <= eps && (-eps..=self.len + eps).contains(&s) {
                return Contact::Point([s, u], eps);
            }
        }
        Contact::None
    }
}

enum Contact {
    None,
    Point([f64; 2], f64),
    Overlap([[f64; 2]; 2], f64),
}

fn snap_station(station: f64, len: f64, eps: f64) -> f64 {
    if station <= eps {
        0.0
    } else if station >= len - eps {
        len
    } else {
        station
    }
}

struct Seam {
    ends: [VertId; 2],
    faces: [FaceId; 2],
    marks: Marks,
    connector: bool,
    original: bool,
}

impl Seam {
    fn new(source: &PolyMesh, edge: EdgeId, connector: bool) -> Result<Self, ModelError> {
        let [left, right] = source.edge_pair(edge)?;
        let ends = [left.origin, left.destination];
        Ok(Self {
            ends,
            faces: [left.face, right.face],
            marks: Marks {
                construction: connector || source.is_construction_edge(edge),
                hard: source.hard_edges().contains(&key(ends[0], ends[1])),
            },
            connector,
            original: !connector,
        })
    }

    fn anchor(&self, along: f64, len: f64, boundary: [VertId; 2], arena: &Arena) -> VertId {
        let anchors = boundary.map(|id| arena.anchors[id.0 as usize]);
        match self.ends.map(|id| anchors.contains(&id)) {
            [true, false] => self.ends[0],
            [false, true] => self.ends[1],
            _ => self.ends[usize::from(along > 0.5 * len)],
        }
    }

    fn hint(&self, index: usize) -> FaceHint {
        FaceHint {
            face: self.faces[index],
            protected: !self.connector,
        }
    }

    fn check_clearance(
        &self,
        start: Option<VertId>,
        end: VertId,
        points: &[Vec3D],
    ) -> Result<(), ModelError> {
        let Some(start) = start else { return Ok(()) };
        let span_length =
            |[a, b]: [VertId; 2]| length(sub(points[b.0 as usize], points[a.0 as usize]));
        if span_length([start, end]) < span_length(self.ends) * 1e-4 {
            return Err(invalid(
                "bevel leaves insufficient clearance on a protected seam",
            ));
        }
        Ok(())
    }
}

struct Hit {
    id: VertId,
    station: f64,
    required: bool,
}

struct Overlap {
    stations: [f64; 2],
    hint: FaceHint,
    marks: Marks,
}

struct Boundary {
    ends: [VertId; 2],
    line: Line,
    hits: Vec<Hit>,
    overlaps: Vec<Overlap>,
}

impl Boundary {
    fn resolve_hit(
        &mut self,
        seam: &Seam,
        seam_line: Line,
        [s, u]: [f64; 2],
        eps: f64,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<(f64, VertId), ModelError> {
        let s = snap_station(s, seam_line.len, eps);
        let u = snap_station(u, self.line.len, eps);
        if u == 0.0 || u == self.line.len {
            return Ok((s, self.ends[usize::from(u != 0.0)]));
        }
        let [a, b] = self.ends.map(|id| arena.points[id.0 as usize]);
        let point = add(a, mul_scalar(sub(b, a), u / self.line.len));
        for id in self.ends {
            if length(sub(point, arena.points[id.0 as usize])) <= eps {
                return Ok((s, id));
            }
        }
        for hit in &mut self.hits {
            work.step(1)?;
            if length(sub(point, arena.points[hit.id.0 as usize])) <= eps {
                hit.required |= !seam.connector;
                return Ok((s, hit.id));
            }
        }
        let anchor = seam.anchor(s, seam_line.len, self.ends, arena);
        let id = if (s == 0.0 || s == seam_line.len)
            && length(sub(
                point,
                arena.points[seam.ends[usize::from(s != 0.0)].0 as usize],
            )) <= eps
        {
            seam.ends[usize::from(s != 0.0)]
        } else {
            arena.push(point, anchor, work)?
        };
        work.reserve_one(&mut self.hits)?;
        self.hits.push(Hit {
            id,
            station: u,
            required: !seam.connector,
        });
        Ok((s, id))
    }

    fn append_edges(&self, edges: &mut Vec<Edge>, work: &mut Work<'_>) -> Result<(), ModelError> {
        let mut start = (0.0, self.ends[0]);
        let cuts = self.hits.iter().map(|hit| (hit.station, hit.id));
        for end in cuts.chain([(self.line.len, self.ends[1])]) {
            work.step(1)?;
            if end.1 == start.1 || end.0 <= start.0 {
                return Err(invalid(
                    "bevel seam splits collapse a retained boundary segment",
                ));
            }
            let middle = start.0 + 0.5 * (end.0 - start.0);
            let mut hint = None;
            let mut marks = Marks::default();
            for overlap in &self.overlaps {
                work.step(1)?;
                let [a, b] = overlap.stations;
                if a <= middle && middle <= b {
                    hint = FaceHint::preferred(hint, Some(overlap.hint));
                    marks.hard |= overlap.marks.hard;
                    marks.construction |= overlap.marks.construction;
                }
            }
            work.reserve_one(edges)?;
            edges.push(Edge {
                ends: [start.1, end.1],
                sides: [Side::Material(hint), Side::Exterior],
                marks,
                connector: false,
            });
            start = end;
        }
        Ok(())
    }
}

struct Clipper {
    plane: Projection,
    boundary: Vec<Boundary>,
    seams: Vec<Edge>,
}

impl Clipper {
    fn new(
        plane: Projection,
        loops: Vec<Vec<VertId>>,
        arena: &Arena,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let mut boundary = Vec::new();
        for ring in loops {
            work.step(1)?;
            if ring.len() < 3 {
                return Err(invalid(
                    "bevel retained boundary has fewer than three vertices",
                ));
            }
            for ends in loop_edges(&ring) {
                work.step(1)?;
                let line = Line::new(ends.map(|id| plane.local(arena.points[id.0 as usize])))?;
                let mut hits = Vec::new();
                if let Some(splits) = arena.splits.get(&key(ends[0], ends[1])) {
                    hits = work.vec(splits.len())?;
                    for &id in splits {
                        work.step(1)?;
                        let station = line.station(plane.local(arena.points[id.0 as usize]));
                        hits.push(Hit {
                            id,
                            station,
                            required: true,
                        });
                    }
                }
                work.reserve_one(&mut boundary)?;
                boundary.push(Boundary {
                    ends,
                    line,
                    hits,
                    overlaps: Vec::new(),
                });
            }
        }
        Ok(Self {
            plane,
            boundary,
            seams: Vec::new(),
        })
    }

    fn clip(
        &mut self,
        seam: Seam,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let line = Line::new(
            seam.ends
                .map(|id| self.plane.local(arena.points[id.0 as usize])),
        )?;
        let mut hits = work.vec(2)?;
        let mut overlaps = Vec::new();
        for boundary in &mut self.boundary {
            work.step(1)?;
            match line.contact(boundary.line) {
                Contact::None => (),
                Contact::Point(contact, eps) => {
                    work.reserve_one(&mut hits)?;
                    hits.push(boundary.resolve_hit(&seam, line, contact, eps, arena, work)?);
                }
                Contact::Overlap(contacts, eps) => {
                    let [a, b] = contacts;
                    let first = boundary.resolve_hit(&seam, line, a, eps, arena, work)?;
                    let last = boundary.resolve_hit(&seam, line, b, eps, arena, work)?;
                    for hit in [first, last] {
                        work.reserve_one(&mut hits)?;
                        hits.push(hit);
                    }
                    if first.1 != last.1 {
                        work.reserve_one(&mut overlaps)?;
                        overlaps.push([first.0.min(last.0), first.0.max(last.0)]);
                        if !seam.connector {
                            let reversed = first.0 > last.0;
                            work.reserve_one(&mut boundary.overlaps)?;
                            boundary.overlaps.push(Overlap {
                                stations: [a[1], b[1]],
                                hint: seam.hint(usize::from(reversed)),
                                marks: seam.marks,
                            });
                        }
                    }
                }
            }
        }
        // Use the boundary ID at a coincident source endpoint, including exact
        // miter hits shared by two boundary segments.
        work.step(hits.len())?;
        for (s, id) in [0.0, line.len].into_iter().zip(seam.ends) {
            if !hits.iter().any(|&(station, _)| station == s) {
                work.reserve_one(&mut hits)?;
                hits.push((s, id));
            }
        }
        work.sort(hits.len())?;
        hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // Boundary overlaps and interior intervals can form one surviving span.
        let mut retained_start = None;
        for pair in hits.windows(2) {
            work.step(1)?;
            let [(start, a), (end, b)] = [pair[0], pair[1]];
            if a == b {
                continue;
            }
            if start == end {
                return Err(invalid(
                    "bevel seam intersects coincident boundary vertices",
                ));
            }
            let mid = start + 0.5 * (end - start);
            work.step(overlaps.len())?;
            let on_boundary = overlaps.iter().any(|&[a, b]| a <= mid && mid <= b);
            if !on_boundary && !self.contains(line.at(mid), work)? {
                seam.check_clearance(retained_start.take(), a, &arena.points)?;
                continue;
            }
            if seam.original {
                retained_start.get_or_insert(a);
            }
            if !on_boundary {
                work.reserve_one(&mut self.seams)?;
                self.seams.push(Edge {
                    ends: [a, b],
                    sides: [
                        Side::Material(Some(seam.hint(0))),
                        Side::Material(Some(seam.hint(1))),
                    ],
                    marks: seam.marks,
                    connector: seam.connector,
                });
            }
        }
        let &(_, end) = hits.last().expect("seam has endpoint hits");
        seam.check_clearance(retained_start, end, &arena.points)
    }

    fn contains(&self, point: Point, work: &mut Work<'_>) -> Result<bool, ModelError> {
        let mut winding = 0;
        for edge in &self.boundary {
            work.step(1)?;
            let [a, b] = edge.line.ends;
            winding += winding_step(a, b, point);
        }
        Ok(winding > 0)
    }

    fn graph_edges(&mut self, work: &mut Work<'_>) -> Result<Vec<Edge>, ModelError> {
        let mut edges = work.vec(self.boundary.len())?;
        for boundary in &mut self.boundary {
            work.sort(boundary.hits.len())?;
            boundary
                .hits
                .sort_unstable_by(|a, b| a.station.total_cmp(&b.station).then(a.id.cmp(&b.id)));
            boundary.append_edges(&mut edges, work)?;
        }
        for &edge in &self.seams {
            work.step(1)?;
            work.reserve_one(&mut edges)?;
            edges.push(edge);
        }
        Ok(edges)
    }

    fn finish(
        mut self,
        topology: Option<(&PolyMesh, &Region)>,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<Vec<FaceLoops>, ModelError> {
        let mut edges = self.graph_edges(work)?;
        let mut graph = Graph::new(&edges, self.plane, &arena.points, work)?;
        if !graph.simple(work)? {
            edges = self.close_graph(topology, arena, work)?;
            graph = Graph::new(&edges, self.plane, &arena.points, work)?;
        }
        let pieces = graph.pieces(self.plane, &arena.points, work)?;
        for edge in edges {
            work.step(1)?;
            let [a, b] = edge.ends;
            arena.mark(a, b, edge.marks, work)?;
        }
        for boundary in self.boundary {
            work.step(1)?;
            let [a, b] = boundary.ends;
            for hit in boundary.hits {
                work.step(1)?;
                arena.split(a, b, hit.id, work)?;
            }
        }
        Ok(pieces)
    }

    fn close_graph(
        &mut self,
        topology: Option<(&PolyMesh, &Region)>,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<Vec<Edge>, ModelError> {
        // A bridge or a pinched walk needs an additional side to bound a face.
        if let Some((source, region)) = topology {
            self.add_connectors(source, region, arena, work)?;
        }
        let mut edges = self.graph_edges(work)?;
        let mut graph = Graph::new(&edges, self.plane, &arena.points, work)?;
        if !graph.simple(work)? {
            let connectors = graph.boundary_connectors(self.plane, arena, work)?;
            if connectors.is_empty() {
                return Err(invalid(
                    "bevel cannot partition a protected seam into simple faces",
                ));
            }
            for connector in connectors {
                work.step(1)?;
                work.reserve_one(&mut self.seams)?;
                self.seams.push(connector);
            }
            edges = self.graph_edges(work)?;
            graph = Graph::new(&edges, self.plane, &arena.points, work)?;
            if !graph.simple(work)? {
                return Err(invalid(
                    "bevel cannot partition a protected seam into simple faces",
                ));
            }
        }
        let kept = graph.prune_connectors(work)?;
        self.retain_connectors(&edges, &kept, work)?;
        self.graph_edges(work)
    }

    fn add_connectors(
        &mut self,
        source: &PolyMesh,
        region: &Region,
        arena: &mut Arena,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut seams = work.vec(region.seams.len())?;
        work.sort(region.seams.len())?;
        seams.extend_from_slice(&region.seams);
        seams.sort_unstable();
        let half_edges = source.half_edges();
        for &face in &region.faces {
            work.step(1 + half_edges.len().checked_ilog2().unwrap_or(0) as usize)?;
            let start = half_edges.partition_point(|edge| edge.face < face);
            let count = source.faces[face.0 as usize].corners.len();
            for half in &half_edges[start..start + count] {
                work.step(1)?;
                let Some(twin) = half.twin else { continue };
                let other = half_edges[twin.0 as usize].face;
                if face < other
                    && region.faces.binary_search(&other).is_ok()
                    && seams.binary_search(&half.edge).is_err()
                {
                    self.clip(Seam::new(source, half.edge, true)?, arena, work)?;
                }
            }
        }
        Ok(())
    }

    fn retain_connectors(
        &mut self,
        expanded: &[Edge],
        kept: &[bool],
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        let mut active_ends = Vec::new();
        for (edge, &keep) in expanded.iter().zip(kept) {
            work.step(1)?;
            if edge.connector && keep {
                for id in edge.ends {
                    work.reserve_one(&mut active_ends)?;
                    active_ends.push(id);
                }
            }
        }
        work.sort(active_ends.len())?;
        active_ends.sort_unstable();
        let mask = &kept[expanded.len() - self.seams.len()..];
        let mut count = 0;
        for (index, &keep) in mask.iter().enumerate() {
            work.step(1)?;
            if keep {
                self.seams[count] = self.seams[index];
                count += 1;
            }
        }
        self.seams.truncate(count);
        for boundary in &mut self.boundary {
            work.step(1)?;
            work.step(crate::budget::product(
                boundary.hits.len(),
                1 + active_ends.len().checked_ilog2().unwrap_or(0) as usize,
            )?)?;
            boundary
                .hits
                .retain(|hit| hit.required || active_ends.binary_search(&hit.id).is_ok());
        }
        Ok(())
    }
}
