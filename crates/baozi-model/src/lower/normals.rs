use std::collections::BTreeMap;

use crate::budget::product;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, normalize, sub};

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
    let mut edges = BTreeMap::<_, EdgeUse>::new();
    for (triangle, indices) in triangles.iter().enumerate() {
        if groups[triangle].1 == 0 {
            continue;
        }
        for corner in 0..3 {
            let a = indices[corner];
            let b = indices[(corner + 1) % 3];
            if let Some(twin) = edges.remove(&(b, a)) {
                if groups[twin.triangle] == groups[triangle]
                    && dot(normals[twin.triangle], normals[triangle]) >= threshold - 1e-12
                {
                    unite(
                        &mut sets,
                        3 * triangle + corner,
                        3 * twin.triangle + (twin.corner + 1) % 3,
                    );
                    unite(
                        &mut sets,
                        3 * triangle + (corner + 1) % 3,
                        3 * twin.triangle + twin.corner,
                    );
                }
            } else {
                edges.insert((a, b), EdgeUse { triangle, corner });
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
        let normals =
            smooth_corner_normals(&positions, &[[0, 1, 2], [1, 0, 3]], &[(0, 1); 2], 180.).unwrap();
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
