//! Visible bone seeding and screened heat diffusion on shared geometric vertices.

use std::cmp::Ordering::{Equal, Greater, Less};

use super::invalid;
use super::transfer::{
    Triangle, TriangleBvh, WeightWork, interpolate_segment, point_bounds, segment_parameter,
};
use super::weights::{BoneSegment, DISTANCE_EPSILON, TopWeights, WeightRow};
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, dot, is_finite, sub};
use crate::mesh::PolyMesh;
use crate::socket::Aabb64;

type HeatTriangle = Triangle<[u32; 3]>;

pub(crate) struct HeatWeights {
    pub(super) segments: Vec<BoneSegment>,
    pub(super) joint_count: usize,
    pub(super) max_influences: usize,
    pub(super) diffusion: f64,
    pub(super) max_iterations: u32,
}

impl HeatWeights {
    pub(crate) fn rows(
        &self,
        positions: &[Vec3D],
        triangles: impl ExactSizeIterator<Item = [u32; 3]>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<WeightRow>, ModelError> {
        let initial = ledger.usage().memory_bytes;
        let result = self.diffuse(positions, triangles, &mut WeightWork::new(ledger, control));
        let retained = result
            .as_ref()
            .map_or(0, |rows| rows.len() * size_of::<WeightRow>());
        ledger.release_memory(ledger.usage().memory_bytes - initial - retained);
        result
    }

    fn diffuse(
        &self,
        positions: &[Vec3D],
        triangles: impl ExactSizeIterator<Item = [u32; 3]>,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<Vec<WeightRow>, ModelError> {
        let (graph, triangles) = Graph::from_triangles(positions, triangles, work)?;
        let seed_bytes = work.ledger.usage().memory_bytes;
        let tree = TriangleBvh::build(triangles, work)?;
        check_embedding(&tree, work)?;
        let seeds = self.seeds(positions, &tree, work)?;
        let bytes = std::mem::size_of_val(tree.triangles()) + work.ledger.usage().memory_bytes
            - seed_bytes
            - seeds.len() * size_of::<Option<u32>>();
        drop(tree);
        work.ledger.release_memory(bytes);
        graph.check_seeds(&seeds, work)?;

        let system = System::new(&graph, &seeds, self.diffusion);
        let mut cg = ConjugateGradient::new(&system, work)?;
        let mut top = work.filled(positions.len(), TopWeights::default())?;
        let mut active = work.filled(self.joint_count, false)?;
        for seed in &seeds {
            work.step(1)?;
            if let Some(joint) = seed {
                active[*joint as usize] = true;
            }
        }
        for (joint, seeded) in active.into_iter().enumerate() {
            work.step(1)?;
            if !seeded {
                continue;
            }
            let joint = joint as u32;
            cg.solve(&system, joint, self.max_iterations, work)?;
            for (index, (top, row)) in top.iter_mut().zip(&cg.rows).enumerate() {
                work.step(1)?;
                if row.value < -1e-9 || !row.value.is_finite() {
                    return Err(invalid(format!(
                        "bone_heat produced invalid weight {} for vertex {index}, joint {joint}",
                        row.value
                    )));
                }
                top.insert(joint, row.value.max(0.0), self.max_influences);
            }
        }
        let mut rows = work.buffer(positions.len())?;
        for top in top {
            work.step(1)?;
            rows.push(top.finish("bone_heat")?);
        }
        Ok(rows)
    }

    fn seeds(
        &self,
        positions: &[Vec3D],
        tree: &TriangleBvh<[u32; 3]>,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<Vec<Option<u32>>, ModelError> {
        let mut seeds = work.buffer(positions.len())?;
        for (vertex, &point) in positions.iter().enumerate() {
            work.step(1)?;
            let mut best = (f64::INFINITY, u32::MAX);
            for &(joint, segment) in &self.segments {
                work.step(1)?;
                let delta = sub(segment[1], segment[0]);
                let q = if dot(delta, delta) <= DISTANCE_EPSILON * DISTANCE_EPSILON {
                    segment[0]
                } else {
                    interpolate_segment(segment, segment_parameter(point, segment))
                };
                let distance = sub(point, q);
                let candidate = (dot(distance, distance), joint);
                if !candidate.0.is_finite() {
                    return Err(invalid(
                        "bone_heat encountered a non-finite bind-space bone distance",
                    ));
                }
                if candidate < best
                    && inside(tree, q, work)?
                    && visible(tree, vertex as u32, [point, q], work)?
                {
                    best = candidate;
                }
            }
            seeds.push((best.1 != u32::MAX).then_some(best.1));
        }
        Ok(seeds)
    }
}

#[derive(Clone, Copy)]
struct Incidence {
    from: u32,
    to: u32,
    corner: usize,
}

impl Incidence {
    fn edge(self) -> [u32; 2] {
        [self.from.min(self.to), self.from.max(self.to)]
    }
}

struct Graph {
    offsets: Vec<usize>,
    neighbors: Vec<u32>,
}

impl Graph {
    fn from_triangles(
        positions: &[Vec3D],
        indices: impl ExactSizeIterator<Item = [u32; 3]>,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<(Self, Vec<HeatTriangle>), ModelError> {
        if indices.len() == 0 {
            return Err(non_manifold("bone_heat requires a nonempty closed surface"));
        }
        let initial = work.ledger.usage().memory_bytes;
        let corners = product(indices.len(), 3)?;
        let vertices = positions.len();
        let mut triangles = work.buffer(indices.len())?;
        let mut incidences = work.buffer(corners)?;
        let mut first = work.filled(vertices, usize::MAX)?;
        let mut offsets = work.filled(vertices + 1, 0_usize)?;
        for (index, ids) in indices.enumerate() {
            work.step(4)?;
            if ids.iter().any(|&id| id as usize >= vertices) {
                return Err(non_manifold(format!(
                    "bone_heat triangle {index} has an invalid vertex ID"
                )));
            }
            let points = ids.map(|id| positions[id as usize]);
            if !points.into_iter().all(is_finite) || PolyMesh::sweep_projection(points).is_none() {
                return Err(non_manifold(format!(
                    "bone_heat triangle {index} has non-finite positions or zero area"
                )));
            }
            triangles.push(Triangle::new(index, points, ids));
            for i in 0..3 {
                let from = ids[i];
                let to = ids[(i + 1) % 3];
                let corner = incidences.len();
                incidences.push(Incidence { from, to, corner });
                first[from as usize] = corner;
                offsets[from as usize + 1] += 1;
            }
        }
        work.step(product(corners, corners.ilog2() as usize + 1)?)?;
        incidences.sort_unstable_by_key(|incidence| (incidence.edge(), incidence.corner));
        for vertex in 0..vertices {
            work.step(1)?;
            offsets[vertex + 1] += offsets[vertex];
        }
        let mut next = work.filled(corners, 0_usize)?;
        let mut cursor = work.buffer(vertices)?;
        for chunk in offsets[..vertices].chunks(256) {
            work.step(chunk.len())?;
            cursor.extend_from_slice(chunk);
        }
        let mut neighbors = work.filled(corners, 0_u32)?;
        let (pairs, remainder) = incidences.as_chunks::<2>();
        let mut previous = None;
        for &[a, b] in pairs {
            work.step(1)?;
            let edge = a.edge();
            if a.from != b.to || a.to != b.from || previous == Some(edge) {
                return Err(non_manifold(format!(
                    "bone_heat edge {}–{} requires two opposite incident triangles on a closed manifold",
                    edge[0], edge[1]
                )));
            }
            previous = Some(edge);
            for (side, twin) in [(a, b), (b, a)] {
                next[side.corner] = twin.corner / 3 * 3 + (twin.corner + 1) % 3;
                let place = &mut cursor[side.from as usize];
                neighbors[*place] = side.to;
                *place += 1;
            }
        }
        if !remainder.is_empty() {
            return Err(non_manifold(
                "bone_heat requires a closed manifold with two triangles at each edge",
            ));
        }
        for (vertex, &start) in first.iter().enumerate() {
            work.step(1)?;
            if start == usize::MAX {
                return Err(non_manifold(format!(
                    "bone_heat vertex {vertex} has no incident triangles"
                )));
            }
            let degree = offsets[vertex + 1] - offsets[vertex];
            let mut current = start;
            for step in 1..=degree {
                work.step(1)?;
                current = next[current];
                if (current == start) != (step == degree) {
                    return Err(non_manifold(format!(
                        "bone_heat vertex {vertex} has disconnected face fans"
                    )));
                }
            }
        }
        drop((cursor, next, first, incidences));
        let retained = triangles.len() * size_of::<HeatTriangle>()
            + (vertices + 1) * size_of::<usize>()
            + corners * size_of::<u32>();
        work.ledger
            .release_memory(work.ledger.usage().memory_bytes - initial - retained);
        Ok((Self { offsets, neighbors }, triangles))
    }

    fn row(&self, vertex: usize) -> &[u32] {
        &self.neighbors[self.offsets[vertex]..self.offsets[vertex + 1]]
    }

    fn check_seeds(
        &self,
        seeds: &[Option<u32>],
        work: &mut WeightWork<'_, '_>,
    ) -> Result<(), ModelError> {
        let count = seeds.len();
        let mut component = work.filled(count, usize::MAX)?;
        let mut queue = work.buffer(count)?;
        let mut ordinal = 0;
        for start in 0..count {
            work.step(1)?;
            if component[start] != usize::MAX {
                continue;
            }
            component[start] = ordinal;
            queue.push(start);
            let mut cursor = 0;
            let mut seeded = false;
            while let Some(&vertex) = queue.get(cursor) {
                work.step(1)?;
                seeded |= seeds[vertex].is_some();
                for &neighbor in self.row(vertex) {
                    work.step(1)?;
                    let neighbor = neighbor as usize;
                    if component[neighbor] == usize::MAX {
                        component[neighbor] = ordinal;
                        queue.push(neighbor);
                    }
                }
                cursor += 1;
            }
            if !seeded {
                return Err(invalid(format!(
                    "bone_heat component {ordinal} (starting at vertex {start}) is unseeded; use rigid or bone_proximity or place an eligible bone inside the component"
                )));
            }
            queue.clear();
            ordinal += 1;
        }
        work.ledger.release_memory(count * 2 * size_of::<usize>());
        Ok(())
    }
}

fn non_manifold(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}

fn bounds_overlap(a: Aabb64, b: Aabb64) -> bool {
    (0..3).all(|i| a.min[i] <= b.max[i] && b.min[i] <= a.max[i])
}

fn check_embedding(
    tree: &TriangleBvh<[u32; 3]>,
    work: &mut WeightWork<'_, '_>,
) -> Result<(), ModelError> {
    for a in tree.triangles() {
        let mut hit = None;
        tree.visit(
            &mut hit,
            work,
            |_, b| bounds_overlap(a.bounds, b),
            |hit, b| {
                if a.index >= b.index {
                    return false;
                }
                let mask = |left: &HeatTriangle, right: &HeatTriangle| {
                    left.data.iter().enumerate().fold(0, |mask, (i, vertex)| {
                        mask | (u8::from(right.data.contains(vertex)) << i)
                    })
                };
                let shared = [mask(a, b), mask(b, a)];
                if shared[0] == 0b111
                    || PolyMesh::simplex_collision(&a.points, &b.points, Some(shared))
                {
                    *hit = Some(b.index);
                    true
                } else {
                    false
                }
            },
        )?;
        if let Some(b) = hit {
            return Err(non_manifold(format!(
                "bone_heat triangles {} and {b} intersect outside their shared topology",
                a.index
            )));
        }
    }
    Ok(())
}

fn inside(
    tree: &TriangleBvh<[u32; 3]>,
    point: Vec3D,
    work: &mut WeightWork<'_, '_>,
) -> Result<bool, ModelError> {
    work.step(1)?;
    let bounds = tree.bounds();
    if !(0..3).all(|i| point[i] > bounds.min[i] && point[i] < bounds.max[i]) {
        return Ok(false);
    }
    let mut odd = false;
    let boundary = tree.visit(
        &mut odd,
        work,
        |_, bounds| {
            bounds.max[0] >= point[0]
                && (1..3).all(|i| (bounds.min[i]..=bounds.max[i]).contains(&point[i]))
        },
        |odd, triangle| {
            let points = triangle.points;
            let projection = PolyMesh::projected_orientation(points, 0);
            if projection == Equal {
                // The +X ray is parallel to this plane. It may still start on the surface.
                let side = PolyMesh::sweep_orientation(points, point);
                return side == Equal
                    && projected_contains(
                        points,
                        point,
                        PolyMesh::sweep_projection(points).expect("validated triangle"),
                    );
            }
            let winding = if projection == Greater {
                points
            } else {
                [points[0], points[2], points[1]]
            };
            let [a, b, c] = winding;
            let edges = [[a, b], [b, c], [c, a]];
            let signs = edges.map(|[a, b]| PolyMesh::projected_orientation([a, b, point], 0));
            if signs.contains(&Less) {
                return false;
            }
            let side = PolyMesh::sweep_orientation(winding, point);
            if side == Equal {
                return true;
            }
            // A half-open projection assigns shared edges and vertices by the same
            // infinitesimal (+Y, then +Z) perturbation for every triangle.
            if side == Less
                && edges.into_iter().zip(signs).all(|([a, b], sign)| {
                    sign == Greater || b[2] < a[2] || (b[2] == a[2] && b[1] > a[1])
                })
            {
                *odd = !*odd;
            }
            false
        },
    )?;
    Ok(!boundary && odd)
}

fn projected_contains([a, b, c]: [Vec3D; 3], point: Vec3D, axis: usize) -> bool {
    let signs =
        [[a, b], [b, c], [c, a]].map(|[a, b]| PolyMesh::projected_orientation([a, b, point], axis));
    !signs.contains(&Less) || !signs.contains(&Greater)
}

fn visible(
    tree: &TriangleBvh<[u32; 3]>,
    vertex: u32,
    segment: [Vec3D; 2],
    work: &mut WeightWork<'_, '_>,
) -> Result<bool, ModelError> {
    let bounds = point_bounds(segment);
    let blocked = tree.visit(
        &mut (),
        work,
        |_, other| bounds_overlap(bounds, other),
        |_, triangle| {
            !triangle.data.contains(&vertex)
                && PolyMesh::simplex_collision(&segment, &triangle.points, Some([0, 0]))
        },
    )?;
    Ok(!blocked)
}

struct System<'a> {
    graph: &'a Graph,
    seeds: &'a [Option<u32>],
    edge: f64,
    confidence: f64,
}

impl<'a> System<'a> {
    fn new(graph: &'a Graph, seeds: &'a [Option<u32>], diffusion: f64) -> Self {
        // Scale both sides together so a finite stiffness cannot overflow the diagonal.
        let scale = diffusion.max(1.0);
        Self {
            graph,
            seeds,
            edge: diffusion / scale,
            confidence: 1.0 / scale,
        }
    }

    fn h(&self, vertex: usize) -> f64 {
        if self.seeds[vertex].is_some() {
            self.confidence
        } else {
            0.0
        }
    }

    fn rhs(&self, vertex: usize, joint: u32) -> f64 {
        if self.seeds[vertex] == Some(joint) {
            self.confidence
        } else {
            0.0
        }
    }

    fn residual_measure(&self, residual: f64, diagonal: f64) -> f64 {
        // Check the true residual relative to the seed strength. Also check
        // each Jacobi-scaled row so a tiny stiffness cannot hide an unsolved
        // unseeded vertex whose equation contains only Laplacian terms.
        residual.abs() / self.confidence.min(diagonal)
    }

    fn apply(
        &self,
        vertex: usize,
        value: impl Fn(usize) -> f64,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<f64, ModelError> {
        work.step(1)?;
        let own = value(vertex);
        let mut laplacian = 0.0;
        for &neighbor in self.graph.row(vertex) {
            work.step(1)?;
            laplacian += own - value(neighbor as usize);
        }
        Ok(self.edge * laplacian + self.h(vertex) * own)
    }
}

#[derive(Clone, Copy, Default)]
struct Iteration {
    value: f64,
    residual: f64,
    direction: f64,
    applied: f64,
    diagonal: f64,
}

struct ConjugateGradient {
    rows: Vec<Iteration>,
}

impl ConjugateGradient {
    fn new(system: &System<'_>, work: &mut WeightWork<'_, '_>) -> Result<Self, ModelError> {
        let mut rows = work.buffer(system.seeds.len())?;
        for vertex in 0..system.seeds.len() {
            work.step(1)?;
            rows.push(Iteration {
                diagonal: system.edge * system.graph.row(vertex).len() as f64 + system.h(vertex),
                ..Iteration::default()
            });
        }
        Ok(Self { rows })
    }

    fn solve(
        &mut self,
        system: &System<'_>,
        joint: u32,
        max_iterations: u32,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<(), ModelError> {
        let tolerance = 1e-12;
        let mut rho = 0.0;
        for (vertex, row) in self.rows.iter_mut().enumerate() {
            work.step(1)?;
            row.value = 0.0;
            row.residual = system.rhs(vertex, joint);
            row.direction = row.residual / row.diagonal;
            rho += row.residual * row.direction;
        }
        for _ in 0..max_iterations {
            let mut denominator = 0.0;
            for vertex in 0..self.rows.len() {
                let applied = system.apply(vertex, |i| self.rows[i].direction, work)?;
                work.step(1)?;
                denominator += self.rows[vertex].direction * applied;
                self.rows[vertex].applied = applied;
            }
            if !denominator.is_finite() || denominator <= 0.0 || !rho.is_finite() || rho <= 0.0 {
                break;
            }
            let alpha = rho / denominator;
            let mut next_rho = 0.0;
            let mut largest = 0.0_f64;
            for row in &mut self.rows {
                work.step(2)?;
                row.value += alpha * row.direction;
                row.residual -= alpha * row.applied;
                next_rho += row.residual * (row.residual / row.diagonal);
                largest = largest.max(system.residual_measure(row.residual, row.diagonal));
            }
            if largest <= tolerance {
                if self.true_residual(system, joint, work)? <= tolerance {
                    return Ok(());
                }
                // Restart with the measured residual when recurrence drift is significant.
                rho = 0.0;
                for row in &mut self.rows {
                    work.step(2)?;
                    row.direction = row.residual / row.diagonal;
                    rho += row.residual * row.direction;
                }
            } else {
                let beta = next_rho / rho;
                for row in &mut self.rows {
                    work.step(1)?;
                    row.direction = row.residual / row.diagonal + beta * row.direction;
                }
                rho = next_rho;
            }
        }
        let residual = self.true_residual(system, joint, work)?;
        if residual <= tolerance {
            Ok(())
        } else {
            Err(invalid(format!(
                "bone_heat failed to converge for joint {joint} within max_iterations {max_iterations} (relative infinity residual {residual})"
            )))
        }
    }

    fn true_residual(
        &mut self,
        system: &System<'_>,
        joint: u32,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<f64, ModelError> {
        let mut largest = 0.0_f64;
        for vertex in 0..self.rows.len() {
            let applied = system.apply(vertex, |i| self.rows[i].value, work)?;
            let residual = system.rhs(vertex, joint) - applied;
            if !residual.is_finite() {
                return Ok(f64::INFINITY);
            }
            largest = largest.max(system.residual_measure(residual, self.rows[vertex].diagonal));
            self.rows[vertex].residual = residual;
        }
        Ok(largest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelBudget;
    use crate::mesh::FaceId;
    use crate::primitives::{extrude_profile, make_box_between};
    use crate::profile::Profile2D;

    fn triangles(mesh: &PolyMesh) -> Vec<[u32; 3]> {
        (0..mesh.faces.len())
            .flat_map(|i| mesh.triangulated_corners(FaceId(i as u32)).unwrap())
            .map(|triangle| triangle.map(|corner| corner.vertex.0))
            .collect()
    }

    fn heat(segments: Vec<BoneSegment>) -> HeatWeights {
        HeatWeights {
            joint_count: segments.len(),
            segments,
            max_influences: 4,
            diffusion: 1.0,
            max_iterations: 200,
        }
    }

    #[test]
    fn three_vertex_heat_equation_matches_the_analytic_solution() {
        let graph = Graph {
            offsets: vec![0, 1, 3, 4],
            neighbors: vec![1, 0, 2, 1],
        };
        let system = System::new(&graph, &[Some(0), None, Some(1)], 1.0);
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mut work = WeightWork::new(&mut ledger, CsgControl::default());
        let mut cg = ConjugateGradient::new(&system, &mut work).unwrap();
        for (joint, expected) in [[0.75, 0.5, 0.25], [0.25, 0.5, 0.75]]
            .into_iter()
            .enumerate()
        {
            cg.solve(&system, joint as u32, 16, &mut work).unwrap();
            for (row, expected) in cg.rows.iter().zip(expected) {
                assert!(
                    (row.value - expected).abs() <= 1e-9,
                    "{} vs {expected}",
                    row.value
                );
            }
        }
    }

    #[test]
    fn tiny_diffusion_still_solves_an_unseeded_vertex() {
        let graph = Graph {
            offsets: vec![0, 1, 3, 4],
            neighbors: vec![1, 0, 2, 1],
        };
        let system = System::new(&graph, &[Some(0), None, Some(1)], 1e-30);
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mut work = WeightWork::new(&mut ledger, CsgControl::default());
        let mut cg = ConjugateGradient::new(&system, &mut work).unwrap();
        cg.solve(&system, 0, 16, &mut work).unwrap();
        assert!((cg.rows[1].value - 0.5).abs() <= 1e-9);
    }

    #[test]
    fn a_five_millimeter_gap_blocks_direct_seeds_from_the_nearer_leg() {
        let profile = Profile2D::from_loops(
            vec![
                [-0.105, 0.0],
                [-0.005, 0.0],
                [-0.005, 1.8],
                [0.0, 1.8],
                [0.0, 0.0],
                [0.1, 0.0],
                [0.1, 2.0],
                [-0.105, 2.0],
            ],
            vec![],
        )
        .unwrap();
        let mesh = extrude_profile(&profile, 0.1, None, None).unwrap();
        let [left, right] = [-0.10, 0.005].map(|x| [[x, 0.0, 0.025], [x, 0.0, 1.95]]);
        let heat = heat(vec![(0, left), (1, right)]);
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mut work = WeightWork::new(&mut ledger, CsgControl::default());
        let (_, triangles) =
            Graph::from_triangles(&mesh.positions, triangles(&mesh).into_iter(), &mut work)
                .unwrap();
        let tree = TriangleBvh::build(triangles, &mut work).unwrap();
        let seeds = heat.seeds(&mesh.positions, &tree, &mut work).unwrap();
        let mut nearer_other = 0;
        for (vertex, &point) in mesh.positions.iter().enumerate() {
            if point[0] < 0.0 && point[2] < 1.8 {
                assert_eq!(seeds[vertex], Some(0), "left vertex {point:?}");
                let q = interpolate_segment(right, segment_parameter(point, right));
                let p = interpolate_segment(left, segment_parameter(point, left));
                if dot(sub(point, q), sub(point, q)) < dot(sub(point, p), sub(point, p)) {
                    nearer_other += 1;
                    assert!(inside(&tree, q, &mut work).unwrap());
                    assert!(!visible(&tree, vertex as u32, [point, q], &mut work).unwrap());
                }
            }
        }
        assert!(
            nearer_other > 0,
            "the fixture must exercise the visibility gate"
        );
    }

    #[test]
    fn nonincident_grazing_and_coplanar_contacts_block_visibility() {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mut work = WeightWork::new(&mut ledger, CsgControl::default());
        let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let tree =
            TriangleBvh::build(vec![Triangle::new(0, points, [0, 1, 2])], &mut work).unwrap();
        for segment in [
            [[0.5, 0.5, -1.0], [0.5, 0.5, 1.0]],
            [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0]],
            [[-1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        ] {
            assert!(!visible(&tree, 3, segment, &mut work).unwrap());
            assert!(visible(&tree, 0, segment, &mut work).unwrap());
        }
        assert!(visible(&tree, 3, [[-1.0, 1.1, 0.0], [2.0, 1.1, 0.0]], &mut work).unwrap());
    }

    #[test]
    fn each_shell_needs_its_own_seed_and_topology_must_be_closed_and_embedded() {
        let left = make_box_between([-1.0; 3], [1.0; 3]).unwrap();
        let halo = Profile2D::from_loops(
            vec![[-0.6, 2.0], [0.6, 2.0], [0.6, 3.2], [-0.6, 3.2]],
            vec![vec![[-0.4, 2.2], [-0.4, 3.0], [0.4, 3.0], [0.4, 2.2]]],
        )
        .unwrap();
        let halo = extrude_profile(&halo, 0.2, None, None).unwrap();
        let mut both = left.positions.clone();
        both.extend_from_slice(&halo.positions);
        let facets = triangles(&left);
        let mut shells = facets.clone();
        shells.extend(triangles(&halo).into_iter().map(|tri| tri.map(|id| id + 8)));
        let heat = heat(vec![(0, [[0.0; 3]; 2])]);
        let solve = |points: &[Vec3D], indices: &[[u32; 3]], budget: ModelBudget| {
            heat.rows(
                points,
                indices.iter().copied(),
                &mut ModelLedger::new(&budget),
                CsgControl::default(),
            )
            .unwrap_err()
        };
        let error = solve(&both, &shells, ModelBudget::default());
        assert!(
            error.message.contains("component 1") && error.message.contains("unseeded"),
            "{error}"
        );
        assert!(error.message.contains("rigid or bone_proximity"));

        let error = solve(&left.positions, &facets[1..], ModelBudget::default());
        assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
        let mut degenerate = facets.clone();
        degenerate[0][1] = degenerate[0][0];
        let error = solve(&left.positions, &degenerate, ModelBudget::default());
        assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
        assert!(error.message.contains("zero area"), "{error}");
        for point in &mut both[8..] {
            point[2] -= 1.5;
        }
        let error = solve(&both, &shells, ModelBudget::default());
        assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
        assert!(error.message.contains("intersect"), "{error}");

        let tight = ModelBudget::default().with_max_memory_bytes(512);
        let error = solve(&left.positions, &facets, tight);
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    }
}
