//! Surface topology and double-precision mesh measurements.

use std::collections::{HashMap, HashSet};

use baozi_core::{
    CancellationToken, FrontFaceWinding, Handedness, LogicalMesh, Mat4, Primitive, Scene,
    TopologyKind,
};

use crate::{EvalError, check_cancelled, checkpoint};

mod links;
mod measure;

use measure::{Measurements, Point};

/// Topology and geometric measurements for a mesh or the placements in a scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MeshQualityReport {
    /// Number of authored position rows in surface primitives, including unused rows.
    pub vertex_count: usize,
    /// Face count in triangles. A normalized polygon loop with `n` corners contributes `n - 2`.
    pub triangle_count: usize,
    /// Number of undirected surface edges incident to one nondegenerate face.
    pub boundary_edges: usize,
    /// Number of undirected surface edges incident to more than two nondegenerate faces.
    pub non_manifold_edges: usize,
    /// Number of welded vertices whose incident faces cannot form one disk or half disk.
    pub non_manifold_vertices: usize,
    /// Number of two-face edges whose incident faces traverse them in the same direction.
    pub inconsistent_winding_edges: usize,
    /// Number of collapsed or zero-area triangles. A zero-area polygon contributes `n - 2`.
    pub degenerate_triangles: usize,
    /// Number of repeated triangles, ignoring winding and cyclic order. Repeated polygons
    /// contribute `n - 2` each.
    pub duplicate_triangles: usize,
    /// Whether the surface is nonempty, closed, manifold, and free of degenerate or duplicate faces.
    /// This geometric test does not require consistent winding.
    pub is_watertight: bool,
    /// Surface area in square units of the measured coordinates.
    pub surface_area: f64,
    /// Oriented tetrahedron sum in cubic units of the measured coordinates.
    /// A closed exterior with counterclockwise front faces in right-handed coordinates is positive.
    /// For an open or inconsistently wound surface the sum depends on the reference point,
    /// which is selected separately for each connected component.
    pub signed_volume: f64,
}

/// Analyzes a logical mesh in local coordinates, joining exactly coincident surface positions.
///
/// The position weld spans all primitives, including those divided by material or attribute seams.
/// Lines and points do not contribute. Polygon loops drop adjacent coincident corners, including
/// repeated closing corners. A nonadjacent repeat splits the boundary into separate cycles at
/// the welded vertex. Area uses signed planar area for each planar cycle and a first-corner fan
/// for nonplanar faces. Volume uses the same fan integration and is meaningful for closed,
/// consistently oriented surfaces.
pub fn analyze_mesh_quality(mesh: &LogicalMesh) -> Result<MeshQualityReport, EvalError> {
    analyze(mesh, Mat4::IDENTITY, None)
}

/// Analyzes manufacturable mesh placements in the base pose and unplaced meshes at identity.
///
/// Topology is accumulated per placement. Coincident instances retain separate surfaces.
/// Area and volume use the linear part of each placement in scene units. Known scene winding
/// and handedness set the volume sign convention. Reflections contribute a signed volume.
/// Skinning, morph weights, and animation are independent of this measurement.
pub fn analyze_scene_quality(scene: &Scene) -> Result<MeshQualityReport, EvalError> {
    analyze_scene_quality_with_cancellation(scene, None)
}

/// Computes [`analyze_scene_quality`] and checks the optional token during measurement.
/// Returns [`EvalError::Cancelled`] when cancellation is requested.
pub fn analyze_scene_quality_with_cancellation(
    scene: &Scene,
    cancellation: Option<&CancellationToken>,
) -> Result<MeshQualityReport, EvalError> {
    check_cancelled(cancellation)?;
    scene.validate()?;
    check_cancelled(cancellation)?;
    let worlds = scene.compute_world_transforms();
    let mut report = MeshQualityReport::default();
    let mut watertight = true;
    let mut area = measure::Sum::default();
    let mut volume = measure::Sum::default();
    let reverse = (scene.space.handedness == Some(Handedness::LeftHanded))
        ^ (scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise));
    for (index, placement) in scene.placements_with_unplaced(&worlds).enumerate() {
        checkpoint(cancellation, index)?;
        if placement
            .instance
            .is_some_and(|id| !scene[id].collision_role.is_manufacturable())
        {
            continue;
        }
        let entry = analyze(&scene[placement.mesh], placement.transform, cancellation)?;
        if entry.triangle_count != 0 {
            watertight &= entry.is_watertight;
        }
        add(&mut report.vertex_count, entry.vertex_count)?;
        add(&mut report.triangle_count, entry.triangle_count)?;
        add(&mut report.boundary_edges, entry.boundary_edges)?;
        add(&mut report.non_manifold_edges, entry.non_manifold_edges)?;
        add(
            &mut report.non_manifold_vertices,
            entry.non_manifold_vertices,
        )?;
        add(
            &mut report.inconsistent_winding_edges,
            entry.inconsistent_winding_edges,
        )?;
        add(&mut report.degenerate_triangles, entry.degenerate_triangles)?;
        add(&mut report.duplicate_triangles, entry.duplicate_triangles)?;
        area.add(entry.surface_area)?;
        volume.add(entry.signed_volume)?;
    }
    report.is_watertight = watertight && report.triangle_count != 0;
    report.surface_area = area.total();
    report.signed_volume = if reverse {
        -volume.total()
    } else {
        volume.total()
    };
    check_cancelled(cancellation)?;
    Ok(report)
}

fn analyze(
    mesh: &LogicalMesh,
    transform: Mat4,
    cancellation: Option<&CancellationToken>,
) -> Result<MeshQualityReport, EvalError> {
    check_cancelled(cancellation)?;
    if !transform.is_finite() {
        return Err(EvalError::NonFinite("quality placement transform"));
    }
    let mut analysis = Surface {
        cancellation,
        ..Surface::default()
    };
    let mut vertex_ids = Vec::new();
    let mut face = Vec::new();
    let mut cycles = PolygonCycles::default();
    for primitive in &mesh.primitives {
        check_cancelled(cancellation)?;
        let corners = primitive.corner_count();
        let polygon_sizes = match (primitive.topology, &primitive.polygon_face_sizes) {
            (TopologyKind::Triangles, None) if corners.is_multiple_of(3) => None,
            (TopologyKind::TriangleStrip | TopologyKind::TriangleFan, None)
                if corners == 0 || corners >= 3 =>
            {
                None
            }
            (TopologyKind::Polygons, Some(sizes)) => Some(sizes),
            (
                TopologyKind::Triangles
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons,
                _,
            ) => {
                return Err(EvalError::InvalidData("invalid surface corner count"));
            }
            _ => continue,
        };
        add(&mut analysis.report.vertex_count, primitive.positions.len())?;
        vertex_ids.clear();
        vertex_ids.try_reserve_exact(primitive.positions.len())?;
        vertex_ids.resize(primitive.positions.len(), usize::MAX);
        if let Some(sizes) = polygon_sizes {
            let mut base = 0usize;
            for (index, &size) in sizes.iter().enumerate() {
                checkpoint(cancellation, index)?;
                let end = base
                    .checked_add(size as usize)
                    .filter(|end| *end <= corners);
                let Some(end) = end.filter(|_| size >= 3) else {
                    return Err(EvalError::InvalidData("invalid polygon corner count"));
                };
                face.clear();
                face.try_reserve_exact(size as usize)?;
                for corner in base..end {
                    checkpoint(cancellation, corner)?;
                    face.push(analysis.vertex(primitive, corner, &mut vertex_ids)?);
                }
                cycles.measure(&mut face, transform, &mut analysis)?;
                base = end;
            }
            if base != corners {
                return Err(EvalError::InvalidData(
                    "polygon sizes do not cover all corners",
                ));
            }
        } else {
            for row in 0..primitive.face_count() {
                checkpoint(cancellation, row)?;
                let [a, b, c] = primitive
                    .triangle_corners(row)
                    .expect("surface triangle topology");
                let triangle = [
                    analysis.vertex(primitive, a, &mut vertex_ids)?,
                    analysis.vertex(primitive, b, &mut vertex_ids)?,
                    analysis.vertex(primitive, c, &mut vertex_ids)?,
                ];
                analysis.face(&triangle, transform)?;
            }
        }
    }
    analysis.finish(transform)
}

#[derive(Default)]
struct Surface<'a> {
    cancellation: Option<&'a CancellationToken>,
    welded: HashMap<[u64; 3], usize>,
    points: Vec<Point>,
    edges: HashMap<[usize; 2], [usize; 2]>,
    triangles: HashSet<[usize; 3]>,
    polygons: HashSet<Vec<usize>>,
    links: Vec<[usize; 3]>,
    measures: Measurements,
    report: MeshQualityReport,
}

#[derive(Default)]
struct PolygonCycles {
    path: Vec<usize>,
    indices: HashMap<usize, usize>,
}

impl PolygonCycles {
    fn measure(
        &mut self,
        vertices: &mut Vec<usize>,
        transform: Mat4,
        surface: &mut Surface<'_>,
    ) -> Result<(), EvalError> {
        let authored_triangles = vertices.len() - 2;
        vertices.dedup();
        if vertices.first() == vertices.last() {
            vertices.pop();
        }
        if vertices.len() < 3 {
            return surface.degenerate(authored_triangles);
        }

        self.path.clear();
        self.indices.clear();
        self.path.try_reserve(vertices.len())?;
        self.indices.try_reserve(vertices.len())?;
        let mut polygons = 0;
        let mut collapsed = 0;
        for (index, vertex) in vertices.iter().copied().chain([vertices[0]]).enumerate() {
            checkpoint(surface.cancellation, index)?;
            if let Some(&start) = self.indices.get(&vertex) {
                if self.path.len() - start >= 3 {
                    surface.face(&self.path[start..], transform)?;
                    polygons += 1;
                } else {
                    collapsed += 1;
                }
                for removed in self.path.drain(start + 1..) {
                    self.indices.remove(&removed);
                }
            } else {
                self.indices.insert(vertex, self.path.len());
                self.path.push(vertex);
            }
        }
        if polygons == 0 {
            surface.degenerate(authored_triangles)
        } else {
            surface.degenerate(collapsed)
        }
    }
}

impl Surface<'_> {
    fn vertex(
        &mut self,
        primitive: &Primitive,
        corner: usize,
        vertex_ids: &mut [usize],
    ) -> Result<usize, EvalError> {
        let vertex = primitive
            .try_vertex_index(corner)
            .ok_or(EvalError::InvalidData(
                "surface vertex index is out of bounds",
            ))?;
        let slot = &mut vertex_ids[vertex];
        if *slot != usize::MAX {
            return Ok(*slot);
        }
        let point = primitive.positions.get_f64(vertex);
        if !point.into_iter().all(f64::is_finite) {
            return Err(EvalError::NonFinite("surface position"));
        }
        let key = point.map(|component| {
            if component == 0.0 {
                0
            } else {
                component.to_bits()
            }
        });
        let id = match self.welded.get(&key) {
            Some(&id) => id,
            None => {
                let id = self.points.len();
                self.welded.try_reserve(1)?;
                self.points.try_reserve(1)?;
                self.measures.push_vertex()?;
                self.welded.insert(key, id);
                self.points.push(point);
                id
            }
        };
        *slot = id;
        Ok(id)
    }

    fn face(&mut self, vertices: &[usize], transform: Mat4) -> Result<(), EvalError> {
        let triangle_count = vertices.len() - 2;
        add(&mut self.report.triangle_count, triangle_count)?;
        let mut face = measure::Face::new(self.points[vertices[0]]);
        for (index, pair) in vertices[1..].windows(2).enumerate() {
            checkpoint(self.cancellation, index)?;
            face.triangle(self.points[pair[0]], self.points[pair[1]], transform)?;
        }
        if !self.measures.add_face(face, vertices, self.cancellation)? {
            add(&mut self.report.degenerate_triangles, triangle_count)?;
            return Ok(());
        }
        if let &[a, b, c] = vertices {
            let mut key = [a, b, c];
            key.sort_unstable();
            self.triangles.try_reserve(1)?;
            if !self.triangles.insert(key) {
                add(&mut self.report.duplicate_triangles, 1)?;
            }
        } else {
            self.record_polygon(vertices)?;
        }
        self.links.try_reserve(vertices.len())?;
        let cycle = vertices.iter().copied().cycle();
        let adjacent = cycle.clone().zip(cycle.clone().skip(1)).zip(cycle.skip(2));
        for (index, ((previous, current), next)) in adjacent.take(vertices.len()).enumerate() {
            checkpoint(self.cancellation, index)?;
            if previous == current || current == next || previous == next {
                continue;
            }
            self.links.push([current, previous, next]);
            let direction = usize::from(current > next);
            let mut edge = [current, next];
            edge.sort_unstable();
            self.edges.try_reserve(1)?;
            add(&mut self.edges.entry(edge).or_default()[direction], 1)?;
        }
        Ok(())
    }

    fn record_polygon(&mut self, vertices: &[usize]) -> Result<(), EvalError> {
        let len = vertices.len();
        let start = (0..len).min_by_key(|&i| vertices[i]).expect("polygon");
        let reverse = vertices[(start + len - 1) % len] < vertices[(start + 1) % len];
        let mut key = Vec::new();
        key.try_reserve_exact(len)?;
        key.extend((0..len).map(|i| {
            let offset = if reverse { len - i } else { i };
            vertices[(start + offset) % len]
        }));
        self.polygons.try_reserve(1)?;
        if !self.polygons.insert(key) {
            add(&mut self.report.duplicate_triangles, len - 2)?;
        }
        Ok(())
    }

    fn degenerate(&mut self, count: usize) -> Result<(), EvalError> {
        add(&mut self.report.triangle_count, count)?;
        add(&mut self.report.degenerate_triangles, count)
    }

    fn finish(mut self, transform: Mat4) -> Result<MeshQualityReport, EvalError> {
        check_cancelled(self.cancellation)?;
        self.report.non_manifold_vertices =
            links::non_manifold_vertices(&mut self.links, self.cancellation)?;
        for (index, &[forward, backward]) in self.edges.values().enumerate() {
            checkpoint(self.cancellation, index)?;
            match forward.saturating_add(backward) {
                1 => self.report.boundary_edges += 1,
                2 if forward == 0 || backward == 0 => self.report.inconsistent_winding_edges += 1,
                3.. => self.report.non_manifold_edges += 1,
                _ => {}
            }
        }
        self.report.is_watertight = !self.edges.is_empty()
            && self.report.boundary_edges == 0
            && self.report.non_manifold_edges == 0
            && self.report.non_manifold_vertices == 0
            && self.report.degenerate_triangles == 0
            && self.report.duplicate_triangles == 0;
        (self.report.surface_area, self.report.signed_volume) =
            self.measures
                .finish(&self.points, transform, self.cancellation)?;
        check_cancelled(self.cancellation)?;
        Ok(self.report)
    }
}

fn add(total: &mut usize, next: usize) -> Result<(), EvalError> {
    *total = total
        .checked_add(next)
        .ok_or(EvalError::InvalidData("mesh quality count overflows"))?;
    Ok(())
}
