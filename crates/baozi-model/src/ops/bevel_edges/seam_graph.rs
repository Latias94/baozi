//! Face walks in the planar embedding of the retained boundary and clipped seams.

use std::cmp::{
    Ordering::{self, Equal, Greater, Less},
    Reverse,
};
use std::ops::Range;

use crate::budget::product;
use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::{FaceId, PolyMesh, VertId};

use super::{
    Arena, Line, Marks, Point, Projection, Region, Work, delta, invalid, loop_edges, on_segment,
    orientation, winding_step,
};

#[derive(Clone, Copy)]
pub(super) struct FaceHint {
    pub face: FaceId,
    pub logical: FaceId,
    pub protected: bool,
}

impl FaceHint {
    pub(super) fn preferred(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        a.into_iter()
            .chain(b)
            .max_by_key(|hint| (hint.protected, Reverse(hint.face)))
    }

    pub(super) fn conflicts(a: Option<Self>, b: Option<Self>) -> bool {
        a.zip(b)
            .is_some_and(|(a, b)| a.protected && b.protected && a.logical != b.logical)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Side {
    Exterior,
    Material(Option<FaceHint>),
}

#[derive(Clone, Copy)]
pub(super) struct Edge {
    pub ends: [VertId; 2],
    pub sides: [Side; 2],
    pub marks: Marks,
    pub connector: bool,
}

#[derive(Clone, Copy)]
struct Link {
    vertex: usize,
    next: usize,
    visited: bool,
}

struct Vertex {
    outgoing: Range<usize>,
    degree: usize,
    seen: usize,
}

struct Cycle {
    vertices: Vec<VertId>,
    hint: Option<FaceHint>,
}

pub(super) type FaceLoops = (Vec<Vec<VertId>>, Option<FaceHint>);

pub(super) fn source_face(
    source: &PolyMesh,
    region: &Region,
    outer: &[VertId],
    plane: Projection,
    arena: &Arena,
    work: &mut Work<'_>,
) -> Result<FaceId, ModelError> {
    let mut nearest = (f64::INFINITY, region.seed);
    for ends in loop_edges(outer) {
        work.step(1)?;
        let [start, end] = ends.map(|id| plane.vertex(&arena.points, id));
        let [dx, dy] = delta(end, start);
        let point = [start[0] + 0.5 * dx, start[1] + 0.5 * dy];
        for &face in &region.faces {
            work.step(1)?;
            let corners = &source.faces[face.0 as usize].corners;
            let mut winding = 0;
            let mut on_boundary = false;
            for [a, b] in corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .map(|(a, b)| [a, b])
            {
                work.step(1)?;
                let ends = [a, b].map(|corner| plane.vertex(&source.positions, corner.vertex));
                let [a, b] = ends;
                if on_segment(a, b, point) {
                    // Original boundary with material on the same side.
                    let [x, y] = delta(b, a);
                    if orientation(start, end, a) == Equal && x * dx + y * dy > 0.0 {
                        return Ok(face);
                    }
                    on_boundary = true;
                }
                winding += winding_step(a, b, point);
                let closest = Line::new(ends)?.closest(point);
                let [x, y] = delta(closest, point);
                let distance = x.hypot(y);
                if distance < nearest.0 {
                    nearest = (distance, face);
                }
            }
            if !on_boundary && winding > 0 {
                return Ok(face);
            }
        }
    }
    Ok(nearest.1)
}

pub(super) struct Graph<'a> {
    edges: &'a [Edge],
    /// Directed arc `2 * i` follows edge i, and `2 * i + 1` is its twin.
    links: Vec<Link>,
    /// Directed arc indices sorted by origin, then by angle in CCW order.
    order: Vec<usize>,
    vertices: Vec<Vertex>,
    kept: Vec<bool>,
}

impl<'a> Graph<'a> {
    pub(super) fn new(
        edges: &'a [Edge],
        plane: Projection,
        points: &[Vec3D],
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let count = product(edges.len(), 2)?;
        let mut order = work.vec(count)?;
        let mut links = work.vec(count)?;
        let mut kept = work.vec(edges.len())?;
        let mut vertices = Vec::new();
        work.step(count)?;
        order.extend(0..count);
        links.resize(
            count,
            Link {
                vertex: 0,
                next: 0,
                visited: false,
            },
        );
        kept.resize(edges.len(), true);

        let origin = |arc| origin(edges, arc);
        let point = |arc| plane.vertex(points, origin(arc));
        work.sort(count)?;
        order.sort_unstable_by(|&a, &b| {
            origin(a)
                .cmp(&origin(b))
                .then_with(|| ray_order(point(a), point(a ^ 1), point(b ^ 1)))
                .then(a.cmp(&b))
        });
        let mut start = 0;
        for outgoing in order.chunk_by(|&a, &b| origin(a) == origin(b)) {
            work.step(1)?;
            let id = vertices.len();
            for &arc in outgoing {
                work.step(1)?;
                if point(arc) == point(arc ^ 1) {
                    return Err(invalid("bevel graph contains a zero-length segment"));
                }
                links[arc].vertex = id;
            }
            for pair in outgoing.windows(2) {
                work.step(1)?;
                if ray_order(point(pair[0]), point(pair[0] ^ 1), point(pair[1] ^ 1)) == Equal {
                    return Err(invalid("bevel graph has overlapping segments"));
                }
            }
            let end = start + outgoing.len();
            work.reserve_one(&mut vertices)?;
            vertices.push(Vertex {
                outgoing: start..end,
                degree: outgoing.len(),
                seen: usize::MAX,
            });
            start = end;
        }
        Ok(Self {
            edges,
            links,
            order,
            vertices,
            kept,
        })
    }

    pub(super) fn simple(&mut self, work: &mut Work<'_>) -> Result<bool, ModelError> {
        Ok(self.walk(false, work)?.is_some())
    }

    pub(super) fn boundary_connectors(
        &self,
        plane: Projection,
        arena: &Arena,
        work: &mut Work<'_>,
    ) -> Result<Vec<Edge>, ModelError> {
        let point = |id| plane.vertex(&arena.points, id);
        let mut connectors = Vec::new();
        for vertex in &self.vertices {
            work.step(1)?;
            let outgoing = &self.order[vertex.outgoing.clone()];
            work.step(outgoing.len())?;
            if outgoing
                .iter()
                .any(|&arc| matches!(side(self.edges, arc ^ 1), Side::Exterior))
            {
                continue;
            }
            let arc = outgoing[0];
            let from = origin(self.edges, arc);
            if arena.anchors[from.0 as usize] != from {
                continue;
            }
            let mut nearest: Option<(f64, VertId)> = None;
            // Concave offsets can move a boundary beyond an original seam tip.
            // Join it back to its own boundary corner through the added material.
            for boundary in self.edges {
                work.step(1)?;
                let to = boundary.ends[0];
                if !matches!(boundary.sides[1], Side::Exterior)
                    || arena.anchors[to.0 as usize] != from
                {
                    continue;
                }
                let [x, y] = delta(point(to), point(from));
                let distance = x.hypot(y);
                if distance == 0.0 || nearest.is_some_and(|(d, id)| (d, id) <= (distance, to)) {
                    continue;
                }
                let ends = [to, from];
                if self.visible(ends, &connectors, point, work)? {
                    nearest = Some((distance, to));
                }
            }
            if let Some((_, to)) = nearest {
                let sides = if vertex.degree == 1 {
                    [side(self.edges, arc), side(self.edges, arc ^ 1)]
                } else {
                    [Side::Material(None); 2]
                };
                work.reserve_one(&mut connectors)?;
                connectors.push(Edge {
                    ends: [to, from],
                    sides,
                    marks: Marks {
                        construction: true,
                        hard: false,
                    },
                    connector: true,
                });
            }
        }
        Ok(connectors)
    }

    fn visible(
        &self,
        ends: [VertId; 2],
        connectors: &[Edge],
        point: impl Fn(VertId) -> Point,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let [a, b] = ends.map(&point);
        let mid = std::array::from_fn(|i| a[i] + 0.5 * (b[i] - a[i]));
        let mut winding = 0;
        for edge in self.edges.iter().chain(connectors) {
            work.step(1)?;
            let [c, d] = edge.ends.map(&point);
            if blocked(ends, [a, b], edge.ends, [c, d]) {
                return Ok(false);
            }
            if matches!(edge.sides[1], Side::Exterior) {
                winding += winding_step(c, d, mid);
            }
        }
        Ok(winding > 0)
    }

    pub(super) fn prune_connectors(mut self, work: &mut Work<'_>) -> Result<Vec<bool>, ModelError> {
        let mut removed = Vec::new();
        for (index, edge) in self.edges.iter().enumerate() {
            work.step(1)?;
            if !edge.connector || !self.kept[index] {
                continue;
            }
            removed.clear();
            self.remove(index, &mut removed, work)?;
            let mut cursor = 0;
            while let Some(&edge) = removed.get(cursor) {
                work.step(1)?;
                for arc in [2 * edge, 2 * edge + 1] {
                    let vertex = &self.vertices[self.links[arc].vertex];
                    if vertex.degree == 1 {
                        work.step(vertex.outgoing.len())?;
                        let remaining = self.order[vertex.outgoing.clone()]
                            .iter()
                            .copied()
                            .map(|arc| arc / 2)
                            .find(|&edge| self.kept[edge]);
                        if let Some(edge) = remaining.filter(|&edge| self.edges[edge].connector) {
                            self.remove(edge, &mut removed, work)?;
                        }
                    }
                }
                cursor += 1;
            }
            if !self.simple(work)? {
                for &edge in &removed {
                    work.step(1)?;
                    self.kept[edge] = true;
                    for arc in [2 * edge, 2 * edge + 1] {
                        self.vertices[self.links[arc].vertex].degree += 1;
                    }
                }
            }
        }
        Ok(self.kept)
    }

    fn remove(
        &mut self,
        edge: usize,
        removed: &mut Vec<usize>,
        work: &mut Work<'_>,
    ) -> Result<(), ModelError> {
        work.reserve_one(removed)?;
        removed.push(edge);
        self.kept[edge] = false;
        for arc in [2 * edge, 2 * edge + 1] {
            self.vertices[self.links[arc].vertex].degree -= 1;
        }
        Ok(())
    }

    fn link(&mut self, work: &mut Work<'_>) -> Result<(), ModelError> {
        for link in &mut self.links {
            work.step(1)?;
            link.visited = false;
        }
        for vertex in &mut self.vertices {
            work.step(1)?;
            vertex.seen = usize::MAX;
            let mut first = None;
            let mut previous = 0;
            for &arc in &self.order[vertex.outgoing.clone()] {
                work.step(1)?;
                if self.kept[arc / 2] {
                    if first.is_some() {
                        // The clockwise predecessor of the twin keeps the face on the left.
                        self.links[arc ^ 1].next = previous;
                    } else {
                        first = Some(arc);
                    }
                    previous = arc;
                }
            }
            if let Some(first) = first {
                self.links[first ^ 1].next = previous;
            }
        }
        Ok(())
    }

    fn walk(
        &mut self,
        collect: bool,
        work: &mut Work<'_>,
    ) -> Result<Option<Vec<Cycle>>, ModelError> {
        self.link(work)?;
        let mut cycles = Vec::new();
        for start in 0..self.links.len() {
            work.step(1)?;
            if self.links[start].visited || !self.kept[start / 2] {
                continue;
            }
            let material = matches!(side(self.edges, start), Side::Material(_));
            let mut cycle = Cycle {
                vertices: Vec::new(),
                hint: None,
            };
            let mut current = start;
            let mut count = 0;
            loop {
                work.step(1)?;
                let link = &mut self.links[current];
                let side = side(self.edges, current);
                if link.visited || material != matches!(side, Side::Material(_)) {
                    return Ok(None);
                }
                link.visited = true;
                let vertex = &mut self.vertices[link.vertex];
                if material && vertex.seen == start {
                    return Ok(None);
                }
                vertex.seen = start;
                if let Side::Material(hint) = side {
                    if FaceHint::conflicts(cycle.hint, hint) {
                        return Ok(None);
                    }
                    cycle.hint = FaceHint::preferred(cycle.hint, hint);
                    if collect {
                        work.reserve_one(&mut cycle.vertices)?;
                        cycle.vertices.push(origin(self.edges, current));
                    }
                }
                count += 1;
                current = link.next;
                if current == start {
                    break;
                }
            }
            if material {
                if count < 3 {
                    return Ok(None);
                }
                if collect {
                    work.reserve_one(&mut cycles)?;
                    cycles.push(cycle);
                }
            }
        }
        Ok(Some(cycles))
    }

    pub(super) fn pieces(
        mut self,
        plane: Projection,
        points: &[Vec3D],
        work: &mut Work<'_>,
    ) -> Result<Vec<FaceLoops>, ModelError> {
        let cycles = self
            .walk(true, work)?
            .ok_or_else(|| invalid("bevel seam graph does not bound simple faces"))?;
        let mut pieces = Vec::new();
        let mut holes = Vec::new();
        for cycle in cycles {
            work.step(1)?;
            match winding(&cycle.vertices, plane, points, work)? {
                Greater => {
                    work.reserve_one(&mut pieces)?;
                    let mut loops = work.vec(1)?;
                    loops.push(cycle.vertices);
                    pieces.push((loops, cycle.hint));
                }
                Less => {
                    work.reserve_one(&mut holes)?;
                    holes.push(cycle);
                }
                Equal => return Err(invalid("bevel seam graph has a zero-area cycle")),
            }
        }
        if pieces.is_empty() {
            return Err(invalid("bevel seam graph has no retained outer boundary"));
        }
        for hole in holes {
            work.step(1)?;
            let sample = plane.vertex(points, hole.vertices[0]);
            let mut container: Option<usize> = None;
            for (index, (rings, _)) in pieces.iter().enumerate() {
                work.step(1)?;
                if contains(&rings[0], sample, plane, points, work)? {
                    if let Some(previous) = container {
                        let next = plane.vertex(points, rings[0][0]);
                        if !contains(&pieces[previous].0[0], next, plane, points, work)? {
                            continue;
                        }
                    }
                    container = Some(index);
                }
            }
            let index = container
                .ok_or_else(|| invalid("bevel seam hole has no enclosing retained face"))?;
            let (rings, hint) = &mut pieces[index];
            if FaceHint::conflicts(*hint, hole.hint) {
                return Err(invalid(
                    "bevel has incompatible retained sources across a hole",
                ));
            }
            *hint = FaceHint::preferred(*hint, hole.hint);
            work.reserve_one(rings)?;
            rings.push(hole.vertices);
        }
        Ok(pieces)
    }
}

fn origin(edges: &[Edge], arc: usize) -> VertId {
    edges[arc / 2].ends[arc % 2]
}

fn side(edges: &[Edge], arc: usize) -> Side {
    edges[arc / 2].sides[arc % 2]
}

fn ray_order(origin: Point, a: Point, b: Point) -> Ordering {
    let lower = |p: Point| p[1] < origin[1] || (p[1] == origin[1] && p[0] < origin[0]);
    lower(a)
        .cmp(&lower(b))
        .then_with(|| orientation(origin, a, b).reverse())
}

fn blocked(
    [a, b]: [VertId; 2],
    [p, q]: [Point; 2],
    [c, d]: [VertId; 2],
    [r, s]: [Point; 2],
) -> bool {
    let shared = if a == c {
        Some((p, q, s))
    } else if a == d {
        Some((p, q, r))
    } else if b == c {
        Some((q, p, s))
    } else if b == d {
        Some((q, p, r))
    } else {
        None
    };
    if let Some((origin, first, second)) = shared {
        return on_segment(origin, first, second) || on_segment(origin, second, first);
    }
    let opposite = |a, b| matches!((a, b), (Less, Greater) | (Greater, Less));
    on_segment(p, q, r)
        || on_segment(p, q, s)
        || on_segment(r, s, p)
        || on_segment(r, s, q)
        || opposite(orientation(p, q, r), orientation(p, q, s))
            && opposite(orientation(r, s, p), orientation(r, s, q))
}

fn winding(
    ring: &[VertId],
    plane: Projection,
    points: &[Vec3D],
    work: &mut Work<'_>,
) -> Result<Ordering, ModelError> {
    // The turn at the lexicographically smallest vertex of a simple ring
    // determines its winding without summing nearly cancelling signed areas.
    let point = |index| plane.vertex(points, ring[index]);
    let mut first = 0;
    for index in 1..ring.len() {
        work.step(1)?;
        let [x, y] = point(index);
        let [u, v] = point(first);
        if x < u || (x == u && y < v) {
            first = index;
        }
    }
    Ok(orientation(
        point((first + ring.len() - 1) % ring.len()),
        point(first),
        point((first + 1) % ring.len()),
    ))
}

fn contains(
    ring: &[VertId],
    sample: Point,
    plane: Projection,
    points: &[Vec3D],
    work: &mut Work<'_>,
) -> Result<bool, ModelError> {
    let mut winding = 0;
    for ends in loop_edges(ring) {
        work.step(1)?;
        let [a, b] = ends.map(|id| plane.vertex(points, id));
        if on_segment(a, b, sample) {
            return Ok(false);
        }
        winding += winding_step(a, b, sample);
    }
    Ok(winding > 0)
}
