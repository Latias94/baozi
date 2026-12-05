use std::collections::{BTreeMap, BTreeSet};

use crate::budget::product;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, length, normalize, sub};
use crate::mesh::{VertId, canonical_edge};

struct EdgeUse {
    triangle: usize,
    corner: usize,
}

type CornerNormals = [[f32; 3]; 3];

pub(crate) fn smooth_corner_normals(
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
    groups: &[(u32, u32)],
    smooth_angle_deg: f64,
    hard_edges: &BTreeSet<[VertId; 2]>,
) -> Result<Vec<CornerNormals>, ModelError> {
    let area_vectors = triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| positions[i as usize]);
            cross(sub(b, a), sub(c, a))
        })
        .collect::<Vec<_>>();
    let normals = area_vectors
        .iter()
        .map(|&area| {
            normalize(area).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::NonManifoldInput,
                    "zero or non-finite triangle area in normal reconstruction",
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let threshold = smooth_angle_deg.to_radians().cos();
    let mut sets = (0..product(3, triangles.len())?).collect::<Vec<_>>();
    let mut links = (!hard_edges.is_empty()).then(|| vec![None; sets.len()]);
    let mut breaks = Vec::new();
    let mut edges = BTreeMap::<_, EdgeUse>::new();
    for (triangle, indices) in triangles.iter().enumerate() {
        if groups[triangle].1 == 0 {
            continue;
        }
        for corner in 0..3 {
            let a = indices[corner];
            let b = indices[(corner + 1) % 3];
            if let Some(twin) = edges.remove(&(b, a)) {
                if groups[twin.triangle] != groups[triangle] {
                    continue;
                }
                let junctions = [
                    (
                        3 * triangle + corner,
                        3 * twin.triangle + (twin.corner + 1) % 3,
                    ),
                    (
                        3 * twin.triangle + twin.corner,
                        3 * triangle + (corner + 1) % 3,
                    ),
                ];
                if hard_edges.contains(&canonical_edge(VertId(a), VertId(b))) {
                    breaks.extend(junctions);
                } else if dot(normals[twin.triangle], normals[triangle]) >= threshold - 1e-12 {
                    if let Some(links) = &mut links {
                        for (from, to) in junctions {
                            links[from] = Some(to);
                        }
                    } else {
                        for (from, to) in junctions {
                            unite(&mut sets, from, to);
                        }
                    }
                }
            } else {
                edges.insert((a, b), EdgeUse { triangle, corner });
            }
        }
    }
    if let Some(mut links) = links {
        for (from, to) in breaks {
            split_dart(&mut links, from, to, positions, triangles);
        }
        for (from, to) in links.into_iter().enumerate() {
            if let Some(to) = to {
                unite(&mut sets, from, to);
            }
        }
    }
    let mut sums = vec![[0.0; 3]; sets.len()];
    for corner in 0..sets.len() {
        let root = find(&mut sets, corner);
        sums[root] = add(sums[root], area_vectors[corner / 3]);
    }
    Ok(normals
        .iter()
        .enumerate()
        .map(|(triangle, &normal)| {
            std::array::from_fn(|corner| {
                let root = find(&mut sets, 3 * triangle + corner);
                // A chain of shallow edges can span a fan wide enough for its
                // average to point behind one of the incident faces.
                normalize(sums[root])
                    .map(|smoothed| smoothed.map(|v| v as f32))
                    .filter(|&stored| {
                        let alignment = dot(stored.map(f64::from), normal);
                        alignment.is_finite() && alignment > 0.0
                    })
                    .unwrap_or_else(|| normal.map(|v| v as f32))
            })
        })
        .collect())
}

fn split_dart(
    links: &mut [Option<usize>],
    from: usize,
    to: usize,
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
) {
    // Follow adjacent incident faces around this vertex. When the path reaches
    // the far side of the same hard edge, it is the only break in the umbrella.
    // Cut a second adjacency near the angular midpoint to keep the two sides apart.
    let mut angle = 0.0;
    let mut corner = to;
    while let Some(next) = links[corner] {
        angle += corner_angle(corner, positions, triangles);
        corner = next;
    }
    if corner != from || corner == to {
        return;
    }
    let half = (angle + corner_angle(from, positions, triangles)) * 0.5;
    let mut best = (f64::INFINITY, [u32::MAX; 2], to);
    let mut angle = 0.0;
    let mut corner = to;
    while let Some(next) = links[corner] {
        angle += corner_angle(corner, positions, triangles);
        let indices = triangles[corner / 3];
        let key = [indices[corner % 3], indices[(corner + 1) % 3]];
        let distance = (angle - half).abs();
        if distance < best.0 - 1e-12 || ((distance - best.0).abs() <= 1e-12 && key < best.1) {
            best = (distance, key, corner);
        }
        corner = next;
    }
    links[best.2] = None;
}

fn corner_angle(corner: usize, positions: &[Vec3D], triangles: &[[u32; 3]]) -> f64 {
    let points = triangles[corner / 3].map(|index| positions[index as usize]);
    let origin = points[corner % 3];
    let a = normalize(sub(points[(corner + 1) % 3], origin));
    let b = normalize(sub(points[(corner + 2) % 3], origin));
    a.zip(b)
        .map_or(0.0, |(a, b)| length(cross(a, b)).atan2(dot(a, b)))
}

fn find(sets: &mut [usize], mut index: usize) -> usize {
    while sets[index] != index {
        sets[index] = sets[sets[index]];
        index = sets[index];
    }
    index
}

fn unite(sets: &mut [usize], a: usize, b: usize) {
    let a = find(sets, a);
    let b = find(sets, b);
    sets[a.max(b)] = a.min(b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dart_split_survives_when_the_hard_edge_exceeds_the_angle_limit() {
        let positions = [
            [0., 0., 0.],
            [2., 0., -2.],
            [1., 2., -2.],
            [-1., 2., -1.],
            [-2., 0., -2.],
            [-1., -2., 1.],
            [1., -2., 1.],
        ];
        let fan = [
            [0, 1, 2],
            [0, 2, 3],
            [0, 3, 4],
            [0, 4, 5],
            [0, 5, 6],
            [0, 6, 1],
        ];
        // The 75-degree spoke is the only one above the 45-degree limit.
        let smooth =
            smooth_corner_normals(&positions, &fan, &[(0, 1); 6], 45., &BTreeSet::new()).unwrap();
        assert_eq!(smooth[1][0], smooth[2][0]);
        let hard = BTreeSet::from([[VertId(0), VertId(3)]]);
        let split = smooth_corner_normals(&positions, &fan, &[(0, 1); 6], 45., &hard).unwrap();
        assert!(dot(split[1][0].map(f64::from), split[2][0].map(f64::from)) < 0.95);
    }

    #[test]
    fn rounded_smooth_normal_must_remain_in_the_face_hemisphere() {
        let face_normal = [1., -1., 0.];
        let candidate = [1. + 1e-9, 1., 0.];
        // These triangles share the Z edge. Their area vectors add up to candidate.
        let positions = [
            [0., 0., 0.],
            [0., 0., 1.],
            [-1., -1., 0.],
            [
                face_normal[1] - candidate[1],
                candidate[0] - face_normal[0],
                0.,
            ],
        ];
        let normals = smooth_corner_normals(
            &positions,
            &[[0, 1, 2], [1, 0, 3]],
            &[(0, 1); 2],
            180.,
            &BTreeSet::new(),
        )
        .unwrap();
        let expected = normalize(face_normal)
            .unwrap()
            .map(|component| component as f32);
        assert_eq!(normals[0], [expected; 3]);
        assert_eq!(
            normals[1][0],
            normalize(candidate)
                .unwrap()
                .map(|component| component as f32)
        );
    }
}
