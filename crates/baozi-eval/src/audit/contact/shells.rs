use std::ops::Range;

use super::control::{Stop, Work, WorkResult, sort};
use super::math::{Bounds, norm, sub};
use super::predicates::{ExactVolume, orient3d};
use super::tri_tri::Triangle;

pub(super) struct Component {
    pub(super) bounds: Bounds,
    pub(super) triangles: Range<usize>,
    pub(super) closed: bool,
    pub(super) winding: f64,
}

#[derive(Clone, Copy)]
struct Corner {
    vertex_key: [u64; 3],
    slot: usize,
}

#[derive(Clone, Copy)]
struct Edge {
    first: usize,
    second: usize,
    slot: usize,
}

pub(super) fn certify(
    triangles: &mut [Triangle],
    work: &mut Work<'_>,
) -> WorkResult<Vec<Component>> {
    if triangles.is_empty() {
        return Ok(Vec::new());
    }
    let scratch_base = work.bytes;
    let mut topology = topology(triangles, false, work)?;
    work.bytes = scratch_base + topology.storage();
    if topology.ambiguous_weld && topology.components.iter().any(|shell| !shell.closed) {
        // Touching indexed shells can have distinct vertices at the same point.
        // Recover them if the authored topology independently closes every shell.
        let indexed = self::topology(triangles, true, work)?;
        if indexed.components.iter().all(|shell| shell.closed) {
            topology = indexed;
        }
    }
    for (triangle, component) in triangles.iter_mut().zip(topology.memberships) {
        work.step()?;
        triangle.component = component;
    }
    let mut components = topology.components;
    work.bytes = scratch_base + components.capacity() * size_of::<Component>();
    sort(
        triangles,
        |triangle| (triangle.component, triangle.attribution),
        work,
    )?;
    let mut start = 0;
    for component in &mut components {
        let end = start + component.triangles.len();
        component.triangles = start..end;
        if component.closed {
            component.winding = signed_volume(&triangles[start..end], work)?;
            component.closed = component.winding != 0.0;
        }
        start = end;
    }
    Ok(components)
}

struct Topology {
    components: Vec<Component>,
    memberships: Vec<usize>,
    ambiguous_weld: bool,
}

impl Topology {
    fn storage(&self) -> usize {
        self.components.capacity() * size_of::<Component>()
            + self.memberships.capacity() * size_of::<usize>()
    }
}

fn topology(triangles: &[Triangle], indexed: bool, work: &mut Work<'_>) -> WorkResult<Topology> {
    let slots = triangles.len().checked_mul(3).ok_or(Stop::Budget)?;
    let mut corners = work.vec(slots)?;
    for (index, triangle) in triangles.iter().enumerate() {
        work.step()?;
        for (local, position) in triangle.points.into_iter().enumerate() {
            let vertex_key = if indexed {
                [triangle.source_vertices[local] as u64, 0, 0]
            } else {
                position.map(|value| if value == 0.0 { 0 } else { value.to_bits() })
            };
            corners.push(Corner {
                vertex_key,
                slot: 3 * index + local,
            });
        }
    }
    sort(
        &mut corners,
        |corner| (corner.vertex_key, corner.slot),
        work,
    )?;
    let mut welded = filled(slots, 0, work)?;
    let mut vertex = 0;
    let mut last = None;
    for corner in &corners {
        work.step()?;
        if last != Some(corner.vertex_key) {
            last = Some(corner.vertex_key);
            vertex += 1;
        }
        welded[corner.slot] = vertex - 1;
    }
    let mut edges = work.vec(slots)?;
    let mut umbrellas = Sets::new(slots, work)?;
    let mut shells = Sets::new(triangles.len(), work)?;
    let mut bad_faces = filled(triangles.len(), false, work)?;
    for slot in 0..slots {
        work.step()?;
        edges.push(Edge {
            first: welded[slot],
            second: welded[next(slot)],
            slot,
        });
    }
    let edge_key = |edge: &Edge| (edge.first.min(edge.second), edge.first.max(edge.second));
    sort(&mut edges, |edge| (edge_key(edge), edge.slot), work)?;
    let mut ambiguous_weld = false;
    let mut start = 0;
    while start < edges.len() {
        work.step()?;
        let key = edge_key(&edges[start]);
        let mut end = start + 1;
        while end < edges.len() && edge_key(&edges[end]) == key {
            work.step()?;
            end += 1;
        }
        let group = &edges[start..end];
        ambiguous_weld |= group.len() > 2;
        let face = group[0].slot / 3;
        for edge in &group[1..] {
            work.step()?;
            shells.join(face, edge.slot / 3);
        }
        if let [first, second] = group
            && first.first == second.second
        {
            umbrellas.join(first.slot, next(second.slot));
            umbrellas.join(second.slot, next(first.slot));
        } else {
            for edge in group {
                work.step()?;
                bad_faces[edge.slot / 3] = true;
            }
        }
        start = end;
    }
    start = 0;
    while start < corners.len() {
        work.step()?;
        let mut end = start + 1;
        while end < corners.len() && corners[start].vertex_key == corners[end].vertex_key {
            work.step()?;
            end += 1;
        }
        let group = &corners[start..end];
        let root = umbrellas.root(group[0].slot);
        let mut single = true;
        for corner in &group[1..] {
            work.step()?;
            single &= umbrellas.root(corner.slot) == root;
        }
        if !single {
            ambiguous_weld = true;
            for corner in group {
                work.step()?;
                bad_faces[corner.slot / 3] = true;
            }
        }
        start = end;
    }
    let mut count = 0;
    for index in 0..triangles.len() {
        work.step()?;
        count += usize::from(shells.root(index) == index);
    }
    let mut components: Vec<Component> = work.vec(count)?;
    let mut indices = filled(triangles.len(), usize::MAX, work)?;
    for (index, triangle) in triangles.iter().enumerate() {
        work.step()?;
        let root = shells.root(index);
        if indices[root] == usize::MAX {
            indices[root] = components.len();
            components.push(Component {
                bounds: triangle.bounds,
                triangles: 0..0,
                closed: true,
                winding: 0.0,
            });
        }
        indices[index] = indices[root];
        let component = &mut components[indices[index]];
        component.bounds = component.bounds.union(triangle.bounds);
        component.triangles.end += 1;
        component.closed &= !bad_faces[index];
    }
    Ok(Topology {
        components,
        memberships: indices,
        ambiguous_weld,
    })
}

fn next(slot: usize) -> usize {
    (slot / 3) * 3 + (slot + 1) % 3
}

fn filled<T: Copy>(count: usize, value: T, work: &mut Work<'_>) -> WorkResult<Vec<T>> {
    let mut items = work.vec(count)?;
    for _ in 0..count {
        work.step()?;
        items.push(value);
    }
    Ok(items)
}

struct Sets(Vec<(usize, u8)>);

impl Sets {
    fn new(count: usize, work: &mut Work<'_>) -> WorkResult<Self> {
        let mut items = work.vec(count)?;
        for index in 0..count {
            work.step()?;
            items.push((index, 0));
        }
        Ok(Self(items))
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.0[index].0 != index {
            let parent = self.0[index].0;
            self.0[index].0 = self.0[parent].0;
            index = parent;
        }
        index
    }

    fn join(&mut self, left: usize, right: usize) {
        let (mut left, mut right) = (self.root(left), self.root(right));
        if left == right {
            return;
        }
        if self.0[left].1 < self.0[right].1 {
            std::mem::swap(&mut left, &mut right);
        }
        self.0[right].0 = left;
        if self.0[left].1 == self.0[right].1 {
            self.0[left].1 += 1;
        }
    }
}

fn signed_volume(triangles: &[Triangle], work: &mut Work<'_>) -> WorkResult<f64> {
    let origin = triangles[0].points[0];
    let mut total = 0.0;
    let mut tail = 0.0;
    let mut magnitude = 0.0;
    for triangle in triangles {
        work.step()?;
        let [first, second, third] = triangle.points;
        let Ok(term) = orient3d(first, second, third, origin) else {
            return Ok(0.0);
        };
        let correct = term - tail;
        let next = total + correct;
        tail = (next - total) - correct;
        total = next;
        magnitude +=
            norm(sub(first, origin)) * norm(sub(second, origin)) * norm(sub(third, origin));
    }
    if total.abs() > 32.0 * f64::EPSILON * magnitude {
        return Ok(total.signum());
    }
    let mut exact = ExactVolume::new();
    for triangle in triangles {
        work.step()?;
        if exact.add(triangle.points, origin).is_err() {
            return Ok(0.0);
        }
    }
    Ok(exact.sign())
}
