use baozi_core::NodeId;

use super::{FrameWalk, Rectangle, extend_bounds, intersect_rectangles, planar_normal};
use crate::budget::{overflow, product};
use crate::error::ModelError;
use crate::math::{Vec3D, dot, mul_scalar, sub};

type Point = [f64; 2];

struct Triangle {
    points: [Point; 3],
    bounds: Rectangle,
}

impl FrameWalk<'_, '_> {
    pub(super) fn planar_overlap(
        &mut self,
        [target, child]: [&[NodeId]; 2],
        point: Vec3D,
        normal: Vec3D,
        axes: [Vec3D; 2],
        gap: f64,
    ) -> Result<Option<Rectangle>, ModelError> {
        let before = self.ledger.usage().memory_bytes;
        let result = (|| {
            let target = self.projected_patch(target, point, normal, axes, 0.0)?;
            if target.is_empty() {
                return Ok(None);
            }
            let child = self.projected_patch(child, point, mul_scalar(normal, -1.0), axes, -gap)?;
            self.ledger
                .charge_work(product(target.len(), child.len())?)?;
            let mut bounds = None;
            for a in &target {
                self.control.check()?;
                for (index, b) in child.iter().enumerate() {
                    if index.is_multiple_of(256) {
                        self.control.check()?;
                    }
                    if intersect_rectangles(a.bounds, b.bounds).is_some() {
                        self.ledger.charge_work(24)?;
                        if let Some(overlap) = triangle_overlap(a.points, b.points) {
                            let bounds = bounds.get_or_insert(overlap);
                            for corner in overlap {
                                extend_bounds(bounds, corner);
                            }
                        }
                    }
                }
            }
            Ok(bounds)
        })();
        self.ledger
            .release_memory(self.ledger.usage().memory_bytes - before);
        result
    }

    fn projected_patch(
        &mut self,
        nodes: &[NodeId],
        point: Vec3D,
        outward: Vec3D,
        axes: [Vec3D; 2],
        height: f64,
    ) -> Result<Vec<Triangle>, ModelError> {
        let mut triangles = Vec::new();
        self.visit(nodes, |triangle, ledger| {
            let triangle = triangle.map(|vertex| sub(vertex, point));
            if planar_normal(triangle, outward, height).is_none() {
                return Ok(());
            }
            let mut points = triangle.map(|vertex| axes.map(|axis| dot(vertex, axis)));
            if side(points[0], points[1], points[2]) < 0.0 {
                points.swap(1, 2);
            }
            let mut bounds = [points[0]; 2];
            for p in points {
                extend_bounds(&mut bounds, p);
            }
            if triangles.len() == triangles.capacity() {
                let additional = triangles.len().max(4);
                ledger.charge_buffer(additional, size_of::<Triangle>())?;
                triangles
                    .try_reserve_exact(additional)
                    .map_err(|_| overflow())?;
            }
            triangles.push(Triangle { points, bounds });
            Ok(())
        })?;
        Ok(triangles)
    }
}

// Clip one projected triangle by the three half-planes of the other. Intersecting
// the triangle pairs preserves gaps and holes in either triangulated cap.
fn triangle_overlap(subject: [Point; 3], clip: [Point; 3]) -> Option<Rectangle> {
    // Each half-plane can emit at most two points per input edge.
    let mut polygon = [[0.0; 2]; 24];
    let mut clipped = [[0.0; 2]; 24];
    polygon[..3].copy_from_slice(&subject);
    let mut len = 3;
    for edge in 0..3 {
        let [a, b] = [clip[edge], clip[(edge + 1) % 3]];
        let mut previous = polygon[len - 1];
        let mut previous_side = side(a, b, previous);
        let mut count = 0;
        for &point in &polygon[..len] {
            let distance = side(a, b, point);
            if (previous_side < 0.0 && distance > 0.0) || (previous_side > 0.0 && distance < 0.0) {
                let t = previous_side / (previous_side - distance);
                clipped[count] =
                    std::array::from_fn(|i| previous[i] + t * (point[i] - previous[i]));
                count += 1;
            }
            if distance >= 0.0 {
                clipped[count] = point;
                count += 1;
            }
            previous = point;
            previous_side = distance;
        }
        if count < 3 {
            return None;
        }
        len = count;
        std::mem::swap(&mut polygon, &mut clipped);
    }
    let area: f64 = polygon[1..len]
        .windows(2)
        .map(|edge| side(polygon[0], edge[0], edge[1]))
        .sum();
    let mut bounds = [polygon[0]; 2];
    for &point in &polygon[1..len] {
        extend_bounds(&mut bounds, point);
    }
    let [min, max] = bounds;
    let box_area = (max[0] - min[0]) * (max[1] - min[1]);
    (box_area > 0.0 && area > 32.0 * f64::EPSILON * box_area).then_some(bounds)
}

fn side(a: Point, b: Point, p: Point) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
