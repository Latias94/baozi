use std::collections::HashMap;

use baozi_core::{Positions, Primitive};

use super::super::{topology::finite_position, vertex_map::reserved};
use super::features::{CoincidentPositions, EdgeRows, Features};
use super::qem::{self, Frame, Point, Quadric};
use super::{ReductionMode, SimplifyMesh};
use crate::util::topology::{checked_vertex, checkpoint};
use crate::{PassContext, PostProcessError};

mod connectivity;
mod queue;

use connectivity::{Edge, Sides, face_edges};
use queue::Candidate;

const BOUNDARY_WEIGHT: f64 = 10.0;

pub(super) enum Unsupported {
    NonManifold,
    Degenerate,
}

pub(in crate::passes) struct Mesh<'a> {
    positions: &'a Positions,
    vertices: Vec<Vertex>,
    faces: Vec<Option<Face>>,
    corners: Option<Vec<[usize; 3]>>,
    edges: HashMap<Edge, Sides>,
    unlocked_quadrics: Option<Vec<Quadric>>,
    remaining: usize,
    geometric_error: Option<f64>,
    generation: usize,
    bounds: [Point; 2],
    extrema: [usize; 6],
}

#[derive(Default)]
struct Vertex {
    incident: Vec<usize>,
    point: Point,
    quadric: Quadric,
    radius: f64,
    touched: usize,
    border: bool,
    feature: bool,
    extrema: u8,
}

#[derive(Clone, Copy)]
pub(super) struct Face {
    pub(super) vertices: [usize; 3],
    normal: Point,
    original_normal: Point,
}

impl<'a> Mesh<'a> {
    pub(super) fn new(
        source: &'a Primitive,
        coincident: Option<&CoincidentPositions>,
        options: &SimplifyMesh,
        mode: ReductionMode,
        context: &PassContext<'_>,
    ) -> Result<Result<Self, Unsupported>, PostProcessError> {
        let face_count = source.face_count();
        let features = Features::new(source, options.preserve_seams, context)?;
        let mixed_borders = matches!(
            mode,
            ReductionMode::Chain {
                mixed_borders: true
            }
        );
        let measure_error =
            matches!(mode, ReductionMode::Chain { .. }) || options.max_error.is_some();
        let mut mesh = Self {
            positions: &source.positions,
            vertices: reserved(source.positions.len())?,
            faces: reserved(face_count)?,
            corners: features
                .has_corner_streams()
                .then(|| reserved(face_count))
                .transpose()?,
            edges: HashMap::new(),
            unlocked_quadrics: mixed_borders
                .then(|| reserved(source.positions.len()))
                .transpose()?,
            remaining: face_count,
            geometric_error: measure_error.then_some(0.0),
            generation: 0,
            bounds: [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
            extrema: [0; 6],
        };
        mesh.edges.try_reserve(source.corner_count() / 2)?;
        for vertex in 0..source.positions.len() {
            checkpoint(Some(context), vertex)?;
            let point = finite_position(source, vertex)?;
            mesh.vertices.push(Vertex {
                feature: coincident.is_some_and(|positions| positions.contains(point)),
                ..Vertex::default()
            });
            if let Some(quadrics) = &mut mesh.unlocked_quadrics {
                quadrics.push(Quadric::default());
            }
        }
        for face in 0..face_count {
            checkpoint(Some(context), face)?;
            let corners = [3 * face, 3 * face + 1, 3 * face + 2];
            let vertices = [
                checked_vertex(source, corners[0])?,
                checked_vertex(source, corners[1])?,
                checked_vertex(source, corners[2])?,
            ];
            let Some(normal) = qem::triangle_normal(mesh.points(vertices)) else {
                return Ok(Err(Unsupported::Degenerate));
            };
            if !mesh.insert_face_edges(face, vertices)? {
                return Ok(Err(Unsupported::NonManifold));
            }
            for vertex in vertices {
                mesh.vertices[vertex].incident.try_reserve(1)?;
                mesh.vertices[vertex].incident.push(face);
            }
            mesh.faces.push(Some(Face {
                vertices,
                normal,
                original_normal: normal,
            }));
            if let Some(rows) = &mut mesh.corners {
                rows.push(corners);
            }
        }
        for (index, vertex) in mesh.vertices.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if let Some(&start) = vertex.incident.first() {
                if !mesh.connected_fan(index, start, context)? {
                    return Ok(Err(Unsupported::NonManifold));
                }
                let point = mesh.positions.get_f64(index);
                for (axis, value) in point.into_iter().enumerate() {
                    mesh.bounds[0][axis] = mesh.bounds[0][axis].min(value);
                    mesh.bounds[1][axis] = mesh.bounds[1][axis].max(value);
                }
            }
        }
        mesh.configure_features(&features, context)?;
        mesh.build_quadrics(options.lock_borders, context)?;
        Ok(Ok(mesh))
    }

    pub(in crate::passes) fn face_count(&self) -> usize {
        self.remaining
    }

    pub(in crate::passes) fn geometric_error(&self) -> f64 {
        self.geometric_error.unwrap_or(0.0)
    }

    pub(super) fn bounds(&self) -> [Point; 2] {
        self.bounds
    }

    pub(super) fn faces(&self) -> &[Option<Face>] {
        &self.faces
    }

    pub(super) fn corner_sources(&self) -> Option<&[[usize; 3]]> {
        self.corners.as_deref()
    }

    fn face(&self, face: usize) -> Face {
        self.faces[face].expect("incident face is active")
    }

    fn points(&self, vertices: [usize; 3]) -> [Point; 3] {
        vertices.map(|vertex| self.positions.get_f64(vertex))
    }

    fn configure_features(
        &mut self,
        features: &Features<'_>,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        for (index, (&edge, &sides)) in self.edges.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let mut feature = features.separates_joints(edge.0, context)?;
            if !feature && features.has_face_features() && !sides.boundary() {
                let [left, right] = sides.faces;
                let rows = EdgeRows {
                    faces: sides.faces,
                    corners: edge.0.map(|vertex| {
                        [
                            3 * left + self.face(left).slot(vertex),
                            3 * right + self.face(right).slot(vertex),
                        ]
                    }),
                };
                feature = features.separates_faces(&rows, context)?;
            }
            for vertex in edge.0 {
                self.vertices[vertex].border |= sides.boundary();
                self.vertices[vertex].feature |= feature;
            }
        }
        Ok(())
    }

    fn build_quadrics(
        &mut self,
        lock_borders: bool,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let [min, max] = self.bounds;
        let frame = Frame::new(min, max);
        for (index, vertex) in self.vertices.iter_mut().enumerate() {
            checkpoint(Some(context), index)?;
            if vertex.incident.is_empty() {
                continue;
            }
            let point = self.positions.get_f64(index);
            vertex.point = frame.point(point);
            for (axis, value) in point.into_iter().enumerate() {
                for (lane, extremum) in [(axis, min[axis]), (axis + 3, max[axis])] {
                    if value == extremum {
                        vertex.extrema |= 1 << lane;
                        self.extrema[lane] += 1;
                    }
                }
            }
        }
        // Floating-point sums follow the source face order independently of hash iteration.
        // When the lock can change, retain both sums so each setting uses its own quadric.
        for index in 0..self.faces.len() {
            checkpoint(Some(context), index)?;
            let face = self.face(index);
            let [first, ..] = face.vertices;
            let quadric = Quadric::plane(face.normal, self.vertices[first].point, 1.0);
            for vertex in face.vertices {
                self.vertices[vertex].quadric.add(quadric);
                if let Some(quadrics) = &mut self.unlocked_quadrics {
                    quadrics[vertex].add(quadric);
                }
            }
            if !lock_borders || self.unlocked_quadrics.is_some() {
                for (edge, _) in face_edges(face.vertices) {
                    let [a, b] = edge.0;
                    if self.edges[&edge].boundary()
                        && let Some(normal) = qem::boundary_normal(
                            self.positions.get_f64(a),
                            self.positions.get_f64(b),
                            face.normal,
                        )
                    {
                        let quadric =
                            Quadric::plane(normal, self.vertices[a].point, BOUNDARY_WEIGHT);
                        if let Some(quadrics) = &mut self.unlocked_quadrics {
                            quadrics[a].add(quadric);
                            quadrics[b].add(quadric);
                        } else {
                            self.vertices[a].quadric.add(quadric);
                            self.vertices[b].quadric.add(quadric);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn collapse(
        &mut self,
        candidate: Candidate,
        sides: Sides,
        generation: usize,
        touched: &mut Vec<usize>,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let Candidate {
            keep,
            remove,
            radius,
            ..
        } = candidate;
        let old_faces = std::mem::take(&mut self.vertices[remove].incident);
        self.vertices[keep]
            .incident
            .try_reserve(old_faces.len() - sides.iter().count())?;
        let receiving_corner = self.corners.as_ref().map(|rows| {
            let face = sides.iter().next().expect("edge has an incident face");
            rows[face][self.face(face).slot(keep)]
        });
        // Unlink the complete removed vertex star before reusing any of its edges.
        for (index, &face) in old_faces.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let vertices = self.face(face).vertices;
            self.remove_face_edges(vertices);
            for vertex in vertices {
                if vertex != remove && self.vertices[vertex].touched != generation {
                    self.vertices[vertex].touched = generation;
                    touched.try_reserve(1)?;
                    touched.push(vertex);
                }
            }
        }
        for (index, face) in old_faces.into_iter().enumerate() {
            checkpoint(Some(context), index)?;
            let mut triangle = self.face(face);
            if triangle.vertices.contains(&keep) {
                for vertex in triangle
                    .vertices
                    .into_iter()
                    .filter(|&vertex| vertex != remove)
                {
                    let faces = &mut self.vertices[vertex].incident;
                    let slot = faces
                        .iter()
                        .position(|&other| other == face)
                        .expect("incident face");
                    faces.swap_remove(slot);
                }
                self.faces[face] = None;
                self.remaining -= 1;
            } else {
                let slot = triangle.slot(remove);
                triangle.vertices[slot] = keep;
                triangle.normal = qem::triangle_normal(self.points(triangle.vertices))
                    .expect("checked collapse normal");
                if !self.insert_face_edges(face, triangle.vertices)? {
                    return Err(PostProcessError::invalid(
                        "invalid simplify edge collapse connectivity",
                    ));
                }
                self.faces[face] = Some(triangle);
                self.vertices[keep].incident.push(face);
                if let (Some(corners), Some(receiving_corner)) =
                    (&mut self.corners, receiving_corner)
                {
                    corners[face][slot] = receiving_corner;
                }
            }
        }
        let mask = self.vertices[remove].extrema;
        for (lane, count) in self.extrema.iter_mut().enumerate() {
            *count -= usize::from(mask & (1 << lane) != 0);
        }
        let quadric = self.vertices[remove].quadric;
        self.vertices[keep].quadric.add(quadric);
        if let Some(quadrics) = &mut self.unlocked_quadrics {
            let quadric = quadrics[remove];
            quadrics[keep].add(quadric);
        }
        self.vertices[keep].radius = radius;
        if let Some(error) = &mut self.geometric_error {
            *error = error.max(radius);
        }
        Ok(())
    }
}
