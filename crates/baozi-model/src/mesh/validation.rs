use std::cmp::Ordering::Equal;
use std::collections::BTreeSet;
use std::ops::Range;

use baozi_core::CancellationToken;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::Vec3D;
use crate::socket::Aabb64;

use super::{
    FaceId, ManifoldSummary, PolyMesh, VertId, VolumeSum, canonical_edge, check_volume,
    non_manifold, significant_volume, tetrahedron_volume,
};

mod intersection;
mod nesting;
mod predicates;

impl PolyMesh {
    /// Validates the closed triangle surface delivered by [`Self::triangulate_face`].
    /// Checks corner UVs, directed coverage, intersections, and the winding and
    /// volume of each exterior or cavity shell. Bills scratch storage and work
    /// to `ledger` and polls `cancel` during validation.
    pub fn validate_surface_mesh(
        &self,
        ledger: &mut ModelLedger,
        cancel: Option<&CancellationToken>,
    ) -> Result<ManifoldSummary, ModelError> {
        self.validate_surface_mesh_with_control(
            ledger,
            CsgControl {
                cancel,
                ..CsgControl::default()
            },
        )
    }

    pub(crate) fn validate_surface_mesh_with_control(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<ManifoldSummary, ModelError> {
        self.validate_surface_mesh_with_scratch(ledger, control, 0)
            .map(|(summary, _)| summary)
    }

    // Subdivision can prepay the validator's scratch before building its next mesh.
    pub(crate) fn prepay_validation_scratch(
        ledger: &mut ModelLedger,
        vertices: usize,
        triangles: usize,
        max_corners: usize,
        component_count: usize,
    ) -> Result<usize, ModelError> {
        // Refinement preserves the number of connected components. Storage
        // starts at four records and doubles as needed.
        let component_capacity = component_count
            .max(4)
            .checked_next_power_of_two()
            .ok_or_else(overflow)?;
        let bytes = [
            product(vertices, size_of::<usize>())?,
            product(max_corners, 256)?,
            product(component_capacity, size_of::<Component>())?,
            product(
                triangles,
                size_of::<Triangle>()
                    + 3 * size_of::<Incidence>()
                    + size_of::<[usize; 3]>()
                    + 2 * size_of::<usize>()
                    + size_of::<bool>(),
            )?,
        ]
        .into_iter()
        .try_fold(0usize, |total, bytes| {
            total.checked_add(bytes).ok_or_else(overflow)
        })?;
        ledger.charge_memory(bytes)?;
        Ok(bytes)
    }

    pub(crate) fn validate_surface_mesh_with_scratch(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        prepaid_scratch: usize,
    ) -> Result<(ManifoldSummary, usize), ModelError> {
        control.check()?;
        let mut work = ValidationWork {
            ledger,
            control,
            until_poll: 0,
            prepaid_scratch,
        };
        work.charge_buffer(self.positions.len(), size_of::<usize>())?;
        let bounds = self.validate_closed_topology(&mut || work.step(1))?;
        let triangles = self.surface_triangles(&mut work)?;
        let neighbors = triangle_neighbors(&triangles, &mut work)?;
        intersection::check_intersections(&triangles, &self.positions, bounds, &mut work)?;
        let (order, components) = components(&triangles, &neighbors, &self.positions, &mut work)?;
        let volume =
            nesting::check_winding(&components, &order, &triangles, &self.positions, &mut work)?;
        check_volume(volume, extent(bounds))?;
        work.control.check()?;
        Ok((self.manifold_summary(volume), components.len()))
    }

    fn surface_triangles(
        &self,
        work: &mut ValidationWork<'_>,
    ) -> Result<Vec<Triangle>, ModelError> {
        // The closed topology has already established at least three corners per face.
        let count = self.half_edges().len() - 2 * self.faces.len();
        work.charge_buffer(count, size_of::<Triangle>())?;
        // Per-face triangulation and directed-edge scratch, bounded by the largest face.
        let max_corners = self
            .faces
            .iter()
            .map(|face| face.corners.len())
            .max()
            .unwrap_or(0);
        work.charge_buffer(max_corners, 256)?;
        let mut triangles = Vec::with_capacity(count);
        for (index, face) in self.faces.iter().enumerate() {
            let id = FaceId(index as u32);
            let n = face.corners.len();
            // Planar triangulation may have to search across the entire polygon per ear.
            work.step(if self.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            for corner in &face.corners {
                work.step(1)?;
                if !corner.uv0.into_iter().all(f32::is_finite) {
                    return Err(non_manifold(format!(
                        "face {index} has a non-finite corner UV"
                    )));
                }
            }
            let local = self.triangulate_face_with_control(id, work.control)?;
            check_face_coverage(id, n, &local, work)?;
            for indices in local {
                work.step(1)?;
                let corners = indices.map(|corner| face.corners[corner]);
                let area = self.triangle_area_vector(id, corners)?;
                let vertices = corners.map(|corner| corner.vertex);
                let points = vertices.map(|vertex| self.positions[vertex.0 as usize]);
                let mut bounds = Aabb64::from_point(points[0]);
                bounds.expand(points[1]);
                bounds.expand(points[2]);
                let mut axes = [0, 1, 2];
                axes.sort_unstable_by(|&a, &b| area[b].abs().total_cmp(&area[a].abs()));
                let projection = axes
                    .into_iter()
                    .find(|&axis| predicates::orient2(points, axis) != Equal)
                    .ok_or_else(|| {
                        non_manifold(format!("face {index} has a collinear triangle"))
                    })?;
                triangles.push(Triangle {
                    vertices,
                    bounds,
                    face: id,
                    projection,
                });
            }
        }
        Ok(triangles)
    }
}

struct ValidationWork<'a> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'a>,
    until_poll: usize,
    prepaid_scratch: usize,
}

impl ValidationWork<'_> {
    fn charge_buffer(&mut self, count: usize, stride: usize) -> Result<(), ModelError> {
        let bytes = product(count, stride)?;
        let covered = bytes.min(self.prepaid_scratch);
        self.prepaid_scratch -= covered;
        self.ledger.charge_memory(bytes - covered)
    }

    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        if count >= self.until_poll {
            self.control.check()?;
            self.until_poll = 256;
        } else {
            self.until_poll -= count;
        }
        self.ledger.charge_work(count)
    }

    fn charge_sort(&mut self, count: usize) -> Result<(), ModelError> {
        self.step(product(
            count,
            count.checked_ilog2().unwrap_or(0) as usize + 1,
        )?)
    }
}

fn check_face_coverage(
    id: FaceId,
    corners: usize,
    triangles: &[[usize; 3]],
    work: &mut ValidationWork<'_>,
) -> Result<(), ModelError> {
    let invalid = || {
        non_manifold(format!(
            "face {} triangulation has invalid directed boundary or interior edges",
            id.0
        ))
    };
    if triangles.len() != corners - 2 {
        return Err(invalid());
    }
    let mut edges = BTreeSet::new();
    for &[a, b, c] in triangles {
        work.step(1)?;
        if !edges.insert((a, b)) || !edges.insert((b, c)) || !edges.insert((c, a)) {
            return Err(invalid());
        }
    }
    for a in 0..corners {
        work.step(1)?;
        let b = (a + 1) % corners;
        if !edges.remove(&(a, b)) || edges.contains(&(b, a)) {
            return Err(invalid());
        }
    }
    for &(a, b) in &edges {
        work.step(1)?;
        if !edges.contains(&(b, a)) {
            return Err(invalid());
        }
    }
    Ok(())
}

struct Triangle {
    vertices: [VertId; 3],
    bounds: Aabb64,
    face: FaceId,
    projection: usize,
}

impl Triangle {
    fn points(&self, positions: &[Vec3D]) -> [Vec3D; 3] {
        self.vertices.map(|id| positions[id.0 as usize])
    }
}

struct Incidence {
    edge: [VertId; 2],
    triangle: usize,
    side: usize,
    forward: bool,
}

fn triangle_neighbors(
    triangles: &[Triangle],
    work: &mut ValidationWork<'_>,
) -> Result<Vec<[usize; 3]>, ModelError> {
    let count = product(triangles.len(), 3)?;
    work.charge_buffer(count, size_of::<Incidence>())?;
    work.charge_buffer(triangles.len(), size_of::<[usize; 3]>())?;
    work.charge_sort(count)?;
    let mut edges = Vec::with_capacity(count);
    for (triangle, tri) in triangles.iter().enumerate() {
        work.step(1)?;
        for side in 0..3 {
            let a = tri.vertices[side];
            let b = tri.vertices[(side + 1) % 3];
            edges.push(Incidence {
                edge: canonical_edge(a, b),
                triangle,
                side,
                forward: a < b,
            });
        }
    }
    edges.sort_unstable_by_key(|entry| (entry.edge, entry.triangle, entry.side));
    let mut neighbors = vec![[0; 3]; triangles.len()];
    for group in edges.chunk_by(|a, b| a.edge == b.edge) {
        work.step(1)?;
        if let [a, b] = group
            && a.forward != b.forward
        {
            neighbors[a.triangle][a.side] = b.triangle;
            neighbors[b.triangle][b.side] = a.triangle;
        } else {
            let faces = group
                .iter()
                .take(2)
                .map(|entry| triangles[entry.triangle].face.0.to_string())
                .collect::<Vec<_>>()
                .join(" and ");
            return Err(non_manifold(format!(
                "triangle edge {:?} at faces {faces} requires one opposite pair; found {} incidences",
                group[0].edge.map(|id| id.0),
                group.len()
            )));
        }
    }
    Ok(neighbors)
}

struct Component {
    triangles: Range<usize>,
    point: Vec3D,
    bounds: Aabb64,
    volume: f64,
    face: FaceId,
}

fn components(
    triangles: &[Triangle],
    neighbors: &[[usize; 3]],
    positions: &[Vec3D],
    work: &mut ValidationWork<'_>,
) -> Result<(Vec<usize>, Vec<Component>), ModelError> {
    work.charge_buffer(triangles.len(), size_of::<usize>() + size_of::<bool>())?;
    let mut visited = vec![false; triangles.len()];
    let mut order = Vec::with_capacity(triangles.len());
    let mut components = Vec::new();
    for (first, triangle) in triangles.iter().enumerate() {
        work.step(1)?;
        if visited[first] {
            continue;
        }
        let start = order.len();
        visited[first] = true;
        order.push(first);
        let point = triangle.points(positions)[0];
        let mut bounds = triangle.bounds;
        let mut volume = VolumeSum::default();
        let mut cursor = start;
        while cursor < order.len() {
            work.step(1)?;
            let index = order[cursor];
            let tri = &triangles[index];
            bounds = bounds.union(&tri.bounds);
            volume.add(tetrahedron_volume(tri.points(positions), point));
            for &next in &neighbors[index] {
                if !visited[next] {
                    visited[next] = true;
                    order.push(next);
                }
            }
            cursor += 1;
        }
        let face = triangle.face;
        if !significant_volume(volume.total, extent(bounds)) {
            return Err(non_manifold(format!(
                "shell starting at face {} has insignificant or non-finite signed volume {}",
                face.0, volume.total
            )));
        }
        if components.len() == components.capacity() {
            let additional = components.len().max(4);
            work.charge_buffer(additional, size_of::<Component>())?;
            components
                .try_reserve_exact(additional)
                .map_err(|_| overflow())?;
        }
        components.push(Component {
            triangles: start..cursor,
            point,
            bounds,
            volume: volume.total,
            face,
        });
    }
    Ok((order, components))
}

fn extent_axis(bounds: Aabb64) -> usize {
    (1..3).fold(0, |axis, next| {
        if bounds.max[next] - bounds.min[next] > bounds.max[axis] - bounds.min[axis] {
            next
        } else {
            axis
        }
    })
}

fn extent(bounds: Aabb64) -> f64 {
    let axis = extent_axis(bounds);
    bounds.max[axis] - bounds.min[axis]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelBudget;
    use crate::ops::subdivide::{SubdivisionScheme, subdivide_with_control};
    use crate::primitives::make_box;

    #[test]
    fn one_refined_cube_prepays_only_the_component_capacity_it_uses() {
        let control = CsgControl::default();
        let budget = ModelBudget::default();
        let cube = subdivide_with_control(
            &make_box([2.0; 3]).unwrap(),
            1,
            SubdivisionScheme::CatmullClark,
            &[],
            true,
            &mut ModelLedger::new(&budget),
            control,
        )
        .unwrap();
        assert_eq!(cube.faces.len(), 24);
        let mut measured = ModelLedger::new(&budget);
        cube.validate_surface_mesh_with_control(&mut measured, control)
            .unwrap();
        let mut tight = ModelLedger::new(&ModelBudget {
            max_memory_bytes: measured.usage().memory_bytes,
            ..budget
        });
        let prepaid =
            PolyMesh::prepay_validation_scratch(&mut tight, cube.positions.len(), 48, 4, 1)
                .unwrap();
        cube.validate_surface_mesh_with_scratch(&mut tight, control, prepaid)
            .unwrap();
        assert_eq!(tight.usage().memory_bytes, measured.usage().memory_bytes);
    }
}
