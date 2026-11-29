use std::collections::HashMap;

use baozi_core::{Positions, Primitive};

use super::bounds::{self, Plane};
use super::math::{Normal, Vector, add, dot, length, max_abs, sub, triangle_normal, unit};
use super::{MeshletConfig, MeshletMesh, finish_meshlet, read_triangle};
use crate::EvalError;

const NO_LINK: usize = usize::MAX;
// Bound work per vertex even where thousands of triangles fan out from one point.
const LOOKAHEAD: usize = 16;

pub(super) fn build(
    primitive: &Primitive,
    config: MeshletConfig,
    face_count: usize,
) -> Result<MeshletMesh, EvalError> {
    let mut mesh = MeshletMesh::default();
    let mut partition = Partition::new(primitive, face_count)?;
    mesh.triangles.try_reserve_exact(face_count)?;
    let mut planes = Vec::new();

    while partition.seed < face_count {
        let vertex_start = mesh.vertices.len();
        let triangle_start = mesh.triangles.len();
        let mut cluster = Cluster {
            planes,
            ..Cluster::default()
        };
        let mut next_face = Some(partition.seed);
        while let Some(face) = next_face {
            partition.emit(face, vertex_start, &mut mesh, &mut cluster)?;
            let count = mesh.triangles.len() - triangle_start;
            if count == config.max_triangles || partition.seed == face_count {
                break;
            }
            let vertices = &mesh.vertices[vertex_start..];
            let search = Search {
                remaining_vertices: config.max_vertices - vertices.len(),
                center: cluster.center_sum.map(|component| component / count as f64),
                axis: unit(cluster.normal_sum),
                extent: cluster.extent,
                cone_weight: f64::from(config.cone_weight),
            };
            next_face = partition.best_candidate(vertices, &search);
        }
        let vertices = &mesh.vertices[vertex_start..];
        let bounds = bounds::compute(
            &primitive.positions,
            vertices,
            &cluster.planes,
            cluster.normal_sum,
            mesh.triangles.len() - triangle_start,
        )?;
        for vertex in vertices {
            partition.vertices.get_mut(vertex).unwrap().local = None;
        }
        finish_meshlet(&mut mesh, vertex_start, triangle_start, bounds)?;
        planes = cluster.planes;
        planes.clear();
    }
    Ok(mesh)
}

struct Partition<'a> {
    positions: &'a Positions,
    faces: Vec<Face>,
    vertices: HashMap<u32, Vertex>,
    seed: usize,
}

struct Face {
    indices: [u32; 3],
    center: Vector,
    normal: Option<Normal>,
    extent: f64,
    next: [usize; 3],
    emitted: bool,
}

struct Vertex {
    first: usize,
    local: Option<u8>,
}

#[derive(Default)]
struct Cluster {
    center_sum: Vector,
    normal_sum: Vector,
    extent: f64,
    planes: Vec<Plane>,
}

struct Search {
    remaining_vertices: usize,
    center: Vector,
    axis: Option<Vector>,
    extent: f64,
    cone_weight: f64,
}

// Lexicographic order favors vertex reuse, then score, distance and source face order.
type Candidate = (usize, f64, f64, usize);

impl<'a> Partition<'a> {
    fn new(primitive: &'a Primitive, face_count: usize) -> Result<Self, EvalError> {
        face_count.checked_mul(3).ok_or(EvalError::Allocation)?;
        let mut faces = Vec::new();
        faces.try_reserve_exact(face_count)?;
        for face in 0..face_count {
            faces.push(Face::read(
                &primitive.positions,
                read_triangle(primitive, face)?,
            )?);
        }

        let mut vertices = HashMap::<u32, Vertex>::new();
        vertices.try_reserve(primitive.positions.len().min(primitive.corner_count()))?;
        // Prepend in reverse face order so each vertex's links visit source faces in order.
        for (face_index, face) in faces.iter_mut().enumerate().rev() {
            for (corner, &index) in face.indices.iter().enumerate() {
                if face.indices[..corner].contains(&index) {
                    continue;
                }
                let vertex = vertices.entry(index).or_insert(Vertex {
                    first: NO_LINK,
                    local: None,
                });
                face.next[corner] = std::mem::replace(&mut vertex.first, 3 * face_index + corner);
            }
        }
        Ok(Self {
            positions: &primitive.positions,
            faces,
            vertices,
            seed: 0,
        })
    }

    fn emit(
        &mut self,
        face: usize,
        vertex_start: usize,
        mesh: &mut MeshletMesh,
        cluster: &mut Cluster,
    ) -> Result<(), EvalError> {
        let source = &mut self.faces[face];
        mesh.vertices.try_reserve(3)?;
        let local = source.indices.map(|index| {
            *self
                .vertices
                .get_mut(&index)
                .unwrap()
                .local
                .get_or_insert_with(|| {
                    let local = (mesh.vertices.len() - vertex_start) as u8;
                    mesh.vertices.push(index);
                    local
                })
        });
        mesh.triangles.push(local);
        source.emitted = true;
        cluster.center_sum = add(cluster.center_sum, source.center);
        if let Some(normal) = source.normal {
            cluster.normal_sum = add(cluster.normal_sum, normal.direction);
            cluster.planes.try_reserve(1)?;
            let point = self.positions.get_f64(source.indices[0] as usize);
            cluster.planes.push(Plane { point, normal });
        }
        cluster.extent = cluster.extent.max(source.extent);
        while self.faces.get(self.seed).is_some_and(|face| face.emitted) {
            self.seed += 1;
        }
        Ok(())
    }

    fn best_candidate(&mut self, vertices: &[u32], search: &Search) -> Option<usize> {
        let mut best = None;
        for vertex in vertices {
            let first = &mut self.vertices.get_mut(vertex).unwrap().first;
            while *first != NO_LINK && self.faces[*first / 3].emitted {
                *first = self.faces[*first / 3].next[*first % 3];
            }
            let mut link = *first;
            for _ in 0..LOOKAHEAD {
                if link == NO_LINK {
                    break;
                }
                self.consider(link / 3, search, &mut best);
                link = self.faces[link / 3].next[link % 3];
            }
        }
        if best.is_none() {
            // Also fill meshlets for disconnected or entirely unindexed triangle streams.
            let end = self.seed.saturating_add(LOOKAHEAD).min(self.faces.len());
            for face in self.seed..end {
                self.consider(face, search, &mut best);
            }
        }
        best.map(|(_, _, _, face)| face)
    }

    fn consider(&self, index: usize, search: &Search, best: &mut Option<Candidate>) {
        let face = &self.faces[index];
        if face.emitted {
            return;
        }
        let extra = face
            .indices
            .iter()
            .enumerate()
            .filter(|&(corner, vertex)| {
                !face.indices[..corner].contains(vertex) && self.vertices[vertex].local.is_none()
            })
            .count();
        if extra > search.remaining_vertices || best.is_some_and(|(count, ..)| extra > count) {
            return;
        }

        let distance = length(sub(search.center, face.center));
        let proximity = if distance > 0.0 {
            distance / (distance + search.extent)
        } else {
            0.0
        };
        let score = match search.axis.zip(face.normal) {
            Some((axis, normal)) => {
                let misalignment = (1.0 - dot(axis, normal.direction).clamp(-1.0, 1.0)) * 0.5;
                (1.0 - search.cone_weight) * proximity + search.cone_weight * misalignment
            }
            None => proximity,
        };
        let candidate = (extra, score, distance, index);
        if best.is_none_or(|previous| candidate < previous) {
            *best = Some(candidate);
        }
    }
}

impl Face {
    fn read(positions: &Positions, indices: [u32; 3]) -> Result<Self, EvalError> {
        let [a, b, c] = indices.map(|index| positions.get_f64(index as usize));
        for point in [a, b, c] {
            if !point.into_iter().all(f64::is_finite) {
                return Err(EvalError::NonFinite("meshlet source position"));
            }
            // Beyond this range, no finite f32 center and radius could cover the point.
            if max_abs(point) > 2.0 * f64::from(f32::MAX) {
                return Err(EvalError::NonFinite("meshlet bounding sphere"));
            }
        }
        let edge_a = sub(b, a);
        let edge_b = sub(c, a);
        Ok(Self {
            indices,
            center: add(add(a, b), c).map(|component| component / 3.0),
            normal: triangle_normal(edge_a, edge_b),
            extent: max_abs(edge_a).max(max_abs(edge_b)),
            next: [NO_LINK; 3],
            emitted: false,
        })
    }
}
