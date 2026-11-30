use std::collections::hash_map::Entry;

use super::{Face, Mesh};
use crate::util::topology::checkpoint;
use crate::{PassContext, PostProcessError};

use super::super::qem;

const NO_FACE: usize = usize::MAX;

impl Face {
    pub(super) fn slot(self, vertex: usize) -> usize {
        self.vertices
            .iter()
            .position(|&id| id == vertex)
            .expect("vertex in face")
    }

    fn opposite(self, edge: Edge) -> usize {
        self.vertices
            .into_iter()
            .find(|vertex| !edge.0.contains(vertex))
            .expect("edge in face")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Edge(pub(super) [usize; 2]);

impl Edge {
    pub(super) fn new(a: usize, b: usize) -> Self {
        Self::directed(a, b).0
    }

    fn directed(a: usize, b: usize) -> (Self, usize) {
        if a < b {
            (Self([a, b]), 0)
        } else {
            (Self([b, a]), 1)
        }
    }
}

pub(super) fn face_edges([a, b, c]: [usize; 3]) -> [(Edge, usize); 3] {
    [
        Edge::directed(a, b),
        Edge::directed(b, c),
        Edge::directed(c, a),
    ]
}

#[derive(Clone, Copy)]
pub(super) struct Sides {
    pub(super) faces: [usize; 2],
    pub(super) generation: usize,
}

impl Default for Sides {
    fn default() -> Self {
        Self {
            faces: [NO_FACE; 2],
            generation: 0,
        }
    }
}

impl Sides {
    pub(super) fn iter(self) -> impl Iterator<Item = usize> {
        self.faces.into_iter().filter(|&face| face != NO_FACE)
    }

    pub(super) fn boundary(self) -> bool {
        self.faces.contains(&NO_FACE)
    }
}

impl Mesh<'_> {
    pub(super) fn insert_face_edges(
        &mut self,
        face: usize,
        vertices: [usize; 3],
    ) -> Result<bool, PostProcessError> {
        for (edge, direction) in face_edges(vertices) {
            if self.edges.len() == self.edges.capacity() && !self.edges.contains_key(&edge) {
                self.edges.try_reserve(1)?;
            }
            match self.edges.entry(edge) {
                Entry::Occupied(mut entry) => {
                    let sides = entry.get_mut();
                    let opposite = sides.faces[1 - direction];
                    if sides.faces[direction] != NO_FACE
                        || (opposite != NO_FACE
                            && vertices.contains(
                                &self.faces[opposite]
                                    .expect("face in adjacency")
                                    .opposite(edge),
                            ))
                    {
                        return Ok(false);
                    }
                    sides.faces[direction] = face;
                }
                Entry::Vacant(entry) => {
                    let mut sides = Sides::default();
                    sides.faces[direction] = face;
                    entry.insert(sides);
                }
            }
        }
        Ok(true)
    }

    pub(super) fn remove_face_edges(&mut self, vertices: [usize; 3]) {
        for (edge, direction) in face_edges(vertices) {
            let sides = self.edges.get_mut(&edge).expect("face edge in adjacency");
            sides.faces[direction] = NO_FACE;
            if sides.faces == [NO_FACE; 2] {
                self.edges.remove(&edge);
            }
        }
    }

    pub(super) fn connected_fan(
        &self,
        vertex: usize,
        start: usize,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let total = self.vertices[vertex].incident.len();
        let mut visited = 1;
        // Consistent winding lets each walk follow the same side of successive triangles.
        for side in [1, 2] {
            let mut face = start;
            loop {
                checkpoint(Some(context), visited - 1)?;
                let triangle = self.face(face);
                let next_vertex = triangle.vertices[(triangle.slot(vertex) + side) % 3];
                let sides = self.edges[&Edge::new(vertex, next_vertex)];
                let Some(next) = sides.iter().find(|&other| other != face) else {
                    break;
                };
                if next == start || visited == total {
                    return Ok(next == start && visited == total);
                }
                visited += 1;
                face = next;
            }
        }
        Ok(visited == total)
    }

    pub(super) fn can_collapse(
        &self,
        keep: usize,
        remove: usize,
        edge: Edge,
        sides: Sides,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let keep_degree = self.vertices[keep].incident.len();
        let remove_degree = self.vertices[remove].incident.len();
        let mut opposite = sides.iter().map(|face| self.face(face).opposite(edge));
        let a = opposite.next().expect("edge has an incident face");
        let b = opposite.next();
        if keep_degree == 1 && remove_degree == 1 {
            return Ok(false);
        }
        // A shared edge in both vertex links would produce duplicate triangles (a tetrahedron
        // is the smallest example), even though the shared link vertices would match.
        if b.is_some_and(|b| self.contains_face(keep, a, b) && self.contains_face(remove, a, b)) {
            return Ok(false);
        }
        for (index, &face) in self.vertices[remove].incident.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let triangle = self.face(face);
            if triangle.vertices.contains(&keep) {
                continue;
            }
            // The vertex-link intersection may contain only the vertices opposite this edge.
            if triangle.vertices.into_iter().any(|vertex| {
                vertex != remove
                    && vertex != a
                    && Some(vertex) != b
                    && self.edges.contains_key(&Edge::new(keep, vertex))
            }) {
                return Ok(false);
            }
            let vertices = triangle
                .vertices
                .map(|vertex| if vertex == remove { keep } else { vertex });
            let Some(normal) = qem::triangle_normal(self.points(vertices)) else {
                return Ok(false);
            };
            if qem::dot(triangle.normal, normal) <= 0.0
                || qem::dot(triangle.original_normal, normal) <= 0.0
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn contains_face(&self, a: usize, b: usize, c: usize) -> bool {
        self.edges.get(&Edge::new(a, b)).is_some_and(|sides| {
            sides
                .iter()
                .any(|face| self.face(face).vertices.contains(&c))
        })
    }
}
