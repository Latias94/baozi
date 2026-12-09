//! Bind-space triangle queries and barycentric skin-weight transfer.

use std::ops::Range;

use baozi_core::{MeshId, MeshInstanceId, Scene, SkinId, TopologyKind};

use super::invalid;
use super::weights::{TopWeights, WeightRow};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::visit_polygon_triangles;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, sub};
use crate::socket::Aabb64;

pub(super) struct WeightWork<'a, 'control> {
    pub(super) ledger: &'a mut ModelLedger,
    pub(super) control: CsgControl<'control>,
    until_poll: usize,
}

impl<'a, 'control> WeightWork<'a, 'control> {
    pub(super) fn new(ledger: &'a mut ModelLedger, control: CsgControl<'control>) -> Self {
        Self {
            ledger,
            control,
            until_poll: 0,
        }
    }

    pub(super) fn step(&mut self, count: usize) -> Result<(), ModelError> {
        if count >= self.until_poll {
            self.control.check()?;
            self.until_poll = 256;
        }
        self.until_poll = self.until_poll.saturating_sub(count);
        self.ledger.charge_work(count)
    }

    pub(super) fn buffer<T>(&mut self, count: usize) -> Result<Vec<T>, ModelError> {
        self.control.check()?;
        self.ledger.charge_buffer(count, size_of::<T>())?;
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(count).map_err(|_| overflow())?;
        Ok(buffer)
    }

    pub(super) fn filled<T: Copy>(&mut self, count: usize, value: T) -> Result<Vec<T>, ModelError> {
        self.ledger.charge_work(count)?;
        let mut buffer = self.buffer(count)?;
        while buffer.len() < count {
            self.control.check()?;
            buffer.resize((buffer.len() + 256).min(count), value);
        }
        Ok(buffer)
    }
}

pub(super) struct Triangle<T> {
    pub(super) index: usize,
    pub(super) points: [Vec3D; 3],
    pub(super) data: T,
    pub(super) bounds: Aabb64,
}

impl<T> Triangle<T> {
    pub(super) fn new(index: usize, points: [Vec3D; 3], data: T) -> Self {
        Self {
            index,
            points,
            data,
            bounds: point_bounds(points),
        }
    }
}

pub(super) fn point_bounds<const N: usize>(points: [Vec3D; N]) -> Aabb64 {
    let mut bounds = Aabb64::from_point(points[0]);
    for point in points.into_iter().skip(1) {
        bounds.expand(point);
    }
    bounds
}

struct Node {
    bounds: Aabb64,
    contents: Contents,
}

enum Contents {
    Leaf(Range<usize>),
    Split([usize; 2]),
}

/// A median-split BVH with stable indices, inclusive bounds and no query allocation.
pub(super) struct TriangleBvh<T> {
    triangles: Vec<Triangle<T>>,
    nodes: Vec<Node>,
}

impl<T> TriangleBvh<T> {
    pub(super) fn build(
        mut triangles: Vec<Triangle<T>>,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<Self, ModelError> {
        let leaves = triangles
            .len()
            .div_ceil(4)
            .checked_next_power_of_two()
            .ok_or_else(overflow)?;
        let mut nodes = work.buffer(product(2, leaves)? - 1)?;
        build_node(&mut triangles, 0, &mut nodes, work)?;
        Ok(Self { triangles, nodes })
    }

    pub(super) fn bounds(&self) -> Aabb64 {
        self.nodes.last().expect("nonempty BVH").bounds
    }

    pub(super) fn triangles(&self) -> &[Triangle<T>] {
        &self.triangles
    }

    pub(super) fn visit<'b, Q>(
        &'b self,
        state: &mut Q,
        work: &mut WeightWork<'_, '_>,
        overlaps: impl Fn(&Q, Aabb64) -> bool,
        visit: impl Fn(&mut Q, &'b Triangle<T>) -> bool,
    ) -> Result<bool, ModelError> {
        self.visit_node(self.nodes.len() - 1, state, work, &overlaps, &visit)
    }

    fn visit_node<'b, Q>(
        &'b self,
        index: usize,
        state: &mut Q,
        work: &mut WeightWork<'_, '_>,
        overlaps: &impl Fn(&Q, Aabb64) -> bool,
        visit: &impl Fn(&mut Q, &'b Triangle<T>) -> bool,
    ) -> Result<bool, ModelError> {
        work.step(1)?;
        let node = &self.nodes[index];
        if !overlaps(state, node.bounds) {
            return Ok(false);
        }
        match &node.contents {
            Contents::Leaf(range) => {
                for triangle in &self.triangles[range.clone()] {
                    work.step(1)?;
                    if overlaps(state, triangle.bounds) && visit(state, triangle) {
                        return Ok(true);
                    }
                }
            }
            Contents::Split(children) => {
                for &child in children {
                    if self.visit_node(child, state, work, overlaps, visit)? {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

fn build_node<T>(
    triangles: &mut [Triangle<T>],
    start: usize,
    nodes: &mut Vec<Node>,
    work: &mut WeightWork<'_, '_>,
) -> Result<usize, ModelError> {
    let mut bounds = triangles[0].bounds;
    let mut centers = Aabb64::from_point(center(bounds));
    for triangle in triangles.iter() {
        work.step(1)?;
        bounds = bounds.union(&triangle.bounds);
        centers.expand(center(triangle.bounds));
    }
    let contents = if triangles.len() <= 4 {
        Contents::Leaf(start..start + triangles.len())
    } else {
        let span = sub(centers.max, centers.min);
        let axis = (1..3).fold(0, |a, b| if span[b] > span[a] { b } else { a });
        let mid = triangles.len() / 2;
        work.step(triangles.len())?;
        triangles.select_nth_unstable_by(mid, |a, b| {
            center(a.bounds)[axis]
                .total_cmp(&center(b.bounds)[axis])
                .then_with(|| a.index.cmp(&b.index))
        });
        let (left, right) = triangles.split_at_mut(mid);
        Contents::Split([
            build_node(left, start, nodes, work)?,
            build_node(right, start + mid, nodes, work)?,
        ])
    };
    let index = nodes.len();
    nodes.push(Node { bounds, contents });
    Ok(index)
}

fn center(bounds: Aabb64) -> Vec3D {
    std::array::from_fn(|i| bounds.min[i].midpoint(bounds.max[i]))
}

#[derive(Clone, Copy)]
struct SourceVertices {
    mesh: MeshId,
    primitive: usize,
    vertices: [usize; 3],
}

pub(crate) struct TransferCollector<'a> {
    regions: &'a [String],
    matched: Vec<bool>,
    triangles: Vec<Triangle<SourceVertices>>,
}

impl<'a> TransferCollector<'a> {
    pub(crate) fn new(regions: &'a [String], ledger: &mut ModelLedger) -> Result<Self, ModelError> {
        ledger.charge_work(regions.len())?;
        ledger.charge_buffer(regions.len(), size_of::<bool>())?;
        Ok(Self {
            regions,
            matched: vec![false; regions.len()],
            triangles: Vec::new(),
        })
    }

    pub(crate) fn add_mesh(
        &mut self,
        scene: &Scene,
        id: MeshInstanceId,
        region_matches: impl Fn(usize, usize, &str, &mut ModelLedger) -> Result<bool, ModelError>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let mesh = scene[id].mesh;
        for (index, primitive) in scene[mesh].primitives.iter().enumerate() {
            control.check()?;
            ledger.charge_work(1)?;
            if primitive.influences.is_none() {
                continue;
            }
            let capacity = self.triangles.capacity();
            let mut visit = |face, corners: [usize; 3], ledger: &mut ModelLedger| {
                ledger.charge_work(1)?;
                let mut selected = self.regions.is_empty();
                for (name, matched) in self.regions.iter().zip(&mut self.matched) {
                    control.check()?;
                    ledger.charge_work(1)?;
                    if region_matches(index, face, name, ledger)? {
                        selected = true;
                        *matched = true;
                    }
                }
                if selected {
                    let vertices = corners.map(|corner| primitive.vertex_index(corner));
                    let points = vertices.map(|v| primitive.positions.get_f64(v));
                    if !points.into_iter().all(is_finite) {
                        return Err(invalid("transfer source has non-finite bind positions"));
                    }
                    if self.triangles.len() == self.triangles.capacity() {
                        let grow = self.triangles.len().max(4);
                        ledger.charge_buffer(grow, size_of::<Triangle<SourceVertices>>())?;
                        self.triangles
                            .try_reserve_exact(grow)
                            .map_err(|_| overflow())?;
                    }
                    self.triangles.push(Triangle::new(
                        self.triangles.len(),
                        points,
                        SourceVertices {
                            mesh,
                            primitive: index,
                            vertices,
                        },
                    ));
                }
                Ok(())
            };
            if primitive.topology == TopologyKind::Polygons {
                let bytes = ledger.usage().memory_bytes;
                visit_polygon_triangles(primitive, false, ledger, control, &mut visit)?;
                ledger.release_memory(
                    ledger.usage().memory_bytes
                        - bytes
                        - (self.triangles.capacity() - capacity)
                            * size_of::<Triangle<SourceVertices>>(),
                );
            } else {
                for face in 0..primitive.face_count() {
                    control.check()?;
                    ledger.charge_work(1)?;
                    let Some(corners) = primitive.triangle_corners(face) else {
                        break;
                    };
                    visit(face, corners, ledger)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn finish(
        self,
        source: &str,
        (id, meters_per_bind_unit): (SkinId, f64),
        max_influences: usize,
        max_distance: Option<f64>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<TransferWeights, ModelError> {
        for (region, matched) in self.regions.iter().zip(self.matched) {
            control.check()?;
            ledger.charge_work(1)?;
            if !matched {
                return Err(invalid(format!(
                    "transfer source {source:?} has no skinned triangles in source region {region:?} for the shared skin"
                )));
            }
        }
        ledger.release_memory(self.regions.len() * size_of::<bool>());
        if self.triangles.is_empty() {
            return Err(invalid(format!(
                "transfer source {source:?} has no skinned triangles"
            )));
        }
        let bvh = TriangleBvh::build(self.triangles, &mut WeightWork::new(ledger, control))?;
        Ok(TransferWeights {
            bvh,
            id,
            meters_per_bind_unit,
            max_influences,
            max_distance,
        })
    }
}

pub(crate) struct TransferWeights {
    bvh: TriangleBvh<SourceVertices>,
    id: SkinId,
    meters_per_bind_unit: f64,
    max_influences: usize,
    max_distance: Option<f64>,
}

impl TransferWeights {
    pub(crate) fn rows(
        &self,
        positions: &[Vec3D],
        scene: &Scene,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<WeightRow>, ModelError> {
        let mut work = WeightWork::new(ledger, control);
        let joints = scene[self.id].joints.len();
        let mut sums = work.filled(joints, 0.0_f64)?;
        let mut active = work.buffer(joints)?;
        let mut rows = work.buffer(positions.len())?;
        for (index, &point) in positions.iter().enumerate() {
            work.step(1)?;
            let (triangle, coordinates, distance) = self.nearest(point, &mut work)?;
            let distance = distance * self.meters_per_bind_unit;
            if let Some(limit) = self.max_distance
                && distance > limit
            {
                return Err(invalid(format!(
                    "transfer vertex {index} is {distance} m from the source surface, exceeding max_distance {limit} m"
                )));
            }
            let source = &scene[triangle.mesh].primitives[triangle.primitive];
            let influences = source
                .influences
                .as_ref()
                .ok_or_else(|| invalid("transfer source is missing skin weights"))?;
            for (vertex, factor) in triangle.vertices.into_iter().zip(coordinates) {
                if factor == 0.0 {
                    continue;
                }
                let (indices, weights) = influences
                    .row(vertex)
                    .ok_or_else(|| invalid("transfer source is missing a vertex weight row"))?;
                for (&joint, &weight) in indices.iter().zip(weights) {
                    work.step(1)?;
                    let sum = &mut sums[joint as usize];
                    let contribution = f64::from(weight) * factor;
                    if contribution > 0.0 {
                        if *sum == 0.0 {
                            active.push(joint);
                        }
                        *sum += contribution;
                    }
                }
            }
            let mut strongest = TopWeights::default();
            for joint in active.drain(..) {
                work.step(1)?;
                strongest.insert(
                    joint,
                    std::mem::take(&mut sums[joint as usize]),
                    self.max_influences,
                );
            }
            rows.push(strongest.finish("transfer")?);
        }
        work.ledger
            .release_memory(joints * (size_of::<u32>() + size_of::<f64>()));
        Ok(rows)
    }

    fn nearest(
        &self,
        point: Vec3D,
        work: &mut WeightWork<'_, '_>,
    ) -> Result<(SourceVertices, Vec3D, f64), ModelError> {
        if !is_finite(point) {
            return Err(invalid("transfer target has a non-finite bind position"));
        }
        let mut best = (f64::INFINITY, usize::MAX, None);
        self.bvh.visit(
            &mut best,
            work,
            |best, bounds| {
                let delta: Vec3D = std::array::from_fn(|i| {
                    point[i] - point[i].clamp(bounds.min[i], bounds.max[i])
                });
                // Keep equally near bounds and allow rounding slack on the lower bound.
                norm(delta) <= best.0 * (1.0 + 16.0 * f64::EPSILON)
            },
            |best, triangle| {
                let (distance, barycentric) = closest(point, triangle.points);
                if distance.is_finite() && (distance, triangle.index) < (best.0, best.1) {
                    *best = (distance, triangle.index, Some((triangle.data, barycentric)));
                }
                false
            },
        )?;
        let (triangle, barycentric) = best
            .2
            .ok_or_else(|| invalid("transfer projection distance is not finite"))?;
        Ok((triangle, barycentric, best.0))
    }
}

fn norm([x, y, z]: Vec3D) -> f64 {
    x.hypot(y).hypot(z)
}

fn closest(point: Vec3D, [a, b, c]: [Vec3D; 3]) -> (f64, Vec3D) {
    let edge = sub(b, a);
    let other = sub(c, a);
    let offset = sub(point, a);
    let normal = cross(edge, other);
    let area_squared = dot(normal, normal);
    if area_squared > 0.0 {
        // Oriented areas of the orthogonal projection give the barycentric coordinates.
        let u = dot(cross(sub(b, point), sub(c, point)), normal) / area_squared;
        let v = dot(cross(offset, other), normal) / area_squared;
        let w = dot(cross(edge, offset), normal) / area_squared;
        if u >= 0.0 && v >= 0.0 && w >= 0.0 {
            let total = u + v + w;
            return (
                dot(offset, normal).abs() / area_squared.sqrt(),
                [u / total, v / total, w / total],
            );
        }
    }
    // Outside the projected face (or on a degenerate source face), minimize on its edges.
    let mut best = (f64::INFINITY, [0.0; 3]);
    let points = [a, b, c];
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        let t = segment_parameter(point, [points[i], points[j]]);
        let q = interpolate_segment([points[i], points[j]], t);
        let distance = norm(sub(point, q));
        if distance < best.0 {
            best = (distance, [0.0; 3]);
            best.1[i] = 1.0 - t;
            best.1[j] = t;
        }
    }
    best
}

pub(super) fn segment_parameter(point: Vec3D, [start, end]: [Vec3D; 2]) -> f64 {
    let delta = sub(end, start);
    let scale = delta.into_iter().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 {
        return 0.0;
    }
    let direction = delta.map(|v| v / scale);
    (dot(sub(point, start), direction) / dot(direction, direction) / scale).clamp(0.0, 1.0)
}

pub(super) fn interpolate_segment([start, end]: [Vec3D; 2], t: f64) -> Vec3D {
    if t <= 0.5 {
        add(start, mul_scalar(sub(end, start), t))
    } else {
        add(end, mul_scalar(sub(start, end), 1.0 - t))
    }
}
