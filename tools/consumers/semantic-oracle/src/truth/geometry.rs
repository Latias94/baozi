use std::{cmp::Ordering, collections::BTreeMap};

use super::{InstanceGroundTruth, OrientedFaceTruth};

impl InstanceGroundTruth {
    /// Computes metric bounds, area and oriented volume from source geometry.
    /// Faces must contain at least three finite, coplanar corners.
    pub fn from_faces(mut faces: Vec<OrientedFaceTruth>) -> Self {
        assert!(!faces.is_empty(), "an instance must contain a surface");
        for face in &mut faces {
            assert!(face.corners.len() >= 3);
            let first = (0..face.corners.len())
                .min_by(|&a, &b| {
                    point_order(face.corners[a].position_m, face.corners[b].position_m)
                })
                .unwrap();
            face.corners.rotate_left(first);
        }
        faces.sort_by(|a, b| {
            a.corners
                .iter()
                .zip(&b.corners)
                .map(|(a, b)| point_order(a.position_m, b.position_m))
                .find(|&order| order != Ordering::Equal)
                .unwrap_or_else(|| a.corners.len().cmp(&b.corners.len()))
        });

        let origin = faces[0].corners[0].position_m;
        let (mut minimum, mut maximum) = (origin, origin);
        let mut double_area = 0.0;
        let mut six_times_volume = 0.0;
        let mut triangle_count = 0;
        let mut edges = BTreeMap::new();
        for face in &faces {
            triangle_count += face.corners.len() - 2;
            let normal = area_vector(face);
            double_area += dot(normal, normal).sqrt();
            six_times_volume += dot(sub(face.corners[0].position_m, origin), normal);
            for (a, b) in ring_edges(&face.corners) {
                for (axis, coordinate) in a.position_m.into_iter().enumerate() {
                    minimum[axis] = minimum[axis].min(coordinate);
                    maximum[axis] = maximum[axis].max(coordinate);
                }
                let a = position_key(a.position_m);
                let b = position_key(b.position_m);
                let (edge, direction) = if a < b { ((a, b), 0) } else { ((b, a), 1) };
                edges.entry(edge).or_insert([0usize; 2])[direction] += 1;
            }
        }
        let closed = edges
            .iter()
            .all(|(&(a, b), &uses)| a != b && uses == [1, 1]);

        Self {
            world_bounds_m: (minimum, maximum),
            triangle_count,
            surface_area_m2: double_area / 2.0,
            signed_volume_m3: closed.then_some(six_times_volume / 6.0),
            oriented_faces: faces,
        }
    }
}

pub(super) fn ring_edges<T>(ring: &[T]) -> impl Iterator<Item = (&T, &T)> {
    ring.iter().zip(ring.iter().cycle().skip(1))
}

pub(super) fn area_vector(face: &OrientedFaceTruth) -> [f64; 3] {
    let anchor = face.corners[0].position_m;
    ring_edges(&face.corners).fold([0.0; 3], |sum, (a, b)| {
        let edge_cross = cross(sub(a.position_m, anchor), sub(b.position_m, anchor));
        std::array::from_fn(|i| sum[i] + edge_cross[i])
    })
}

fn position_key(point: [f64; 3]) -> [u64; 3] {
    // Welding depends only on positions and treats the two representations of zero equally.
    point.map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

fn point_order(a: [f64; 3], b: [f64; 3]) -> Ordering {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| a.total_cmp(&b))
        .find(|&order| order != Ordering::Equal)
        .unwrap_or(Ordering::Equal)
}

pub(super) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn cross([x, y, z]: [f64; 3], [a, b, c]: [f64; 3]) -> [f64; 3] {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
