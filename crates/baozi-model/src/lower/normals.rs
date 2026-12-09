use std::collections::{BTreeMap, BTreeSet};

use crate::NormalWeighting;
use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, cross, dot, length, normalize, sub};
use crate::mesh::{VertId, canonical_edge};

mod face_weights;
mod polygon;

use face_weights::FaceWeights;
pub(crate) use polygon::{corner_shading, polygon_shading};

struct EdgeUse {
    triangle: usize,
    corner: usize,
}

type CornerNormals = [[f32; 3]; 3];

#[cfg(test)]
pub(crate) fn smooth_corner_normals(
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
    groups: &[(u32, u32)],
    smooth_angle_deg: f64,
    hard_edges: &BTreeSet<[VertId; 2]>,
    control: CsgControl<'_>,
) -> Result<Vec<CornerNormals>, ModelError> {
    reconstruct_normals(
        positions,
        triangles,
        (groups, smooth_angle_deg, hard_edges),
        None,
        || control.check(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn smooth_corner_normals_weighted(
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
    groups: &[(u32, u32)],
    smooth_angle_deg: f64,
    hard_edges: &BTreeSet<[VertId; 2]>,
    logical_face_keys: &[(u32, u32)],
    weighting: NormalWeighting,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<CornerNormals>, ModelError> {
    control.check()?;
    let weights = if weighting == NormalWeighting::FaceWeighted {
        Some(FaceWeights::prepay(
            logical_face_keys,
            triangles.len(),
            ledger,
        )?)
    } else {
        None
    };
    reconstruct_normals(
        positions,
        triangles,
        (groups, smooth_angle_deg, hard_edges),
        weights,
        || control.check(),
    )
}

type Smoothing<'a> = (&'a [(u32, u32)], f64, &'a BTreeSet<[VertId; 2]>);

fn reconstruct_normals(
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
    (groups, smooth_angle_deg, hard_edges): Smoothing<'_>,
    weights: Option<FaceWeights<'_>>,
    mut check: impl FnMut() -> Result<(), ModelError>,
) -> Result<Vec<CornerNormals>, ModelError> {
    check()?;
    let mut area_vectors = Vec::with_capacity(triangles.len());
    let mut normals = Vec::with_capacity(triangles.len());
    for (index, triangle) in triangles.iter().enumerate() {
        checkpoint(&mut check, index)?;
        let [a, b, c] = triangle.map(|i| positions[i as usize]);
        let area = cross(sub(b, a), sub(c, a));
        area_vectors.push(area);
        normals.push(normalize(area).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::NonManifoldInput,
                "zero or non-finite triangle area in normal reconstruction",
            )
        })?);
    }
    let threshold = smooth_angle_deg.to_radians().cos();
    let mut sets = (0..product(3, triangles.len())?).collect::<Vec<_>>();
    let mut links = vec![None; sets.len()];
    let mut breaks = Vec::new();
    let mut edges = BTreeMap::<_, EdgeUse>::new();
    for (triangle, indices) in triangles.iter().enumerate() {
        checkpoint(&mut check, triangle)?;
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
                if hard_edges.contains(&canonical_edge(VertId(a), VertId(b)))
                    || dot(normals[twin.triangle], normals[triangle]) < threshold - 1e-12
                {
                    breaks.extend(junctions);
                } else {
                    for (from, to) in junctions {
                        links[from] = Some(to);
                    }
                }
            } else {
                edges.insert((a, b), EdgeUse { triangle, corner });
            }
        }
    }
    for (index, (from, to)) in breaks.into_iter().enumerate() {
        checkpoint(&mut check, index)?;
        split_dart(&mut links, from, to, positions, triangles, &mut check)?;
    }
    for (from, to) in links.into_iter().enumerate() {
        checkpoint(&mut check, from)?;
        if let Some(to) = to {
            unite(&mut sets, from, to);
        }
    }
    let mut sums = vec![[0.0; 3]; sets.len()];
    if let Some(weights) = weights {
        weights.accumulate(&mut sets, &area_vectors, &normals, &mut sums, &mut check)?;
    } else {
        for corner in 0..sets.len() {
            checkpoint(&mut check, corner)?;
            let root = find(&mut sets, corner);
            sums[root] = add(sums[root], area_vectors[corner / 3]);
        }
    }
    let mut output = Vec::with_capacity(triangles.len());
    for (triangle, normal) in normals.into_iter().enumerate() {
        checkpoint(&mut check, triangle)?;
        output.push(std::array::from_fn(|corner| {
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
        }));
    }
    check()?;
    Ok(output)
}

fn split_dart(
    links: &mut [Option<usize>],
    from: usize,
    to: usize,
    positions: &[Vec3D],
    triangles: &[[u32; 3]],
    check: &mut impl FnMut() -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    // Follow adjacent incident faces around this vertex. When the path reaches
    // the far side of the same hard edge, it is the only break in the umbrella.
    // Cut a second adjacency near the angular midpoint to keep the two sides apart.
    let mut angle = 0.0;
    let mut corner = to;
    let mut steps = 0;
    while let Some(next) = links[corner] {
        checkpoint(check, steps)?;
        steps += 1;
        angle += corner_angle(corner, positions, triangles);
        corner = next;
    }
    if corner != from || corner == to {
        return Ok(());
    }
    let half = (angle + corner_angle(from, positions, triangles)) * 0.5;
    let mut best = (f64::INFINITY, [u32::MAX; 2], to);
    let mut angle = 0.0;
    let mut corner = to;
    while let Some(next) = links[corner] {
        checkpoint(check, steps)?;
        steps += 1;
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
    Ok(())
}

fn checkpoint(
    check: &mut impl FnMut() -> Result<(), ModelError>,
    index: usize,
) -> Result<(), ModelError> {
    if index.is_multiple_of(256) {
        check()?;
    }
    Ok(())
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
    use baozi_core::CancellationToken;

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
        let smooth = smooth_corner_normals(
            &positions,
            &fan,
            &[(0, 1); 6],
            45.,
            &BTreeSet::new(),
            CsgControl::default(),
        )
        .unwrap();
        assert!(dot(smooth[1][0].map(f64::from), smooth[2][0].map(f64::from)) < 0.95);
        let hard = BTreeSet::from([[VertId(0), VertId(3)]]);
        let split = smooth_corner_normals(
            &positions,
            &fan,
            &[(0, 1); 6],
            45.,
            &hard,
            CsgControl::default(),
        )
        .unwrap();
        assert_eq!(smooth, split);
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
            CsgControl::default(),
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

    #[test]
    fn normal_reconstruction_checks_cancellation_after_work_has_started() {
        let cube = crate::primitives::make_box([2.; 3]).unwrap();
        let mut ledger = crate::ModelLedger::new(&crate::ModelBudget::default());
        let refined = crate::ops::subdivide::subdivide_with_control(
            &cube,
            4,
            crate::ops::subdivide::SubdivisionScheme::CatmullClark,
            &[],
            true,
            &mut ledger,
            CsgControl::default(),
        )
        .unwrap();
        let triangles = (0..refined.faces.len())
            .flat_map(|face| {
                refined
                    .triangulated_corners(crate::mesh::FaceId(face as u32))
                    .unwrap()
            })
            .map(|tri| tri.map(|corner| corner.vertex.0))
            .collect::<Vec<_>>();
        let groups = vec![(0, 1); triangles.len()];
        let token = CancellationToken::new();
        let control = CsgControl {
            cancel: Some(&token),
            ..CsgControl::default()
        };
        let mut polls = 0;
        let error = reconstruct_normals(
            &refined.positions,
            &triangles,
            (&groups, 45., &BTreeSet::new()),
            None,
            || {
                polls += 1;
                if polls == 16 {
                    token.cancel();
                }
                control.check()
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
        assert_eq!(polls, 16);
    }
}
