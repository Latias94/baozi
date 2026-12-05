use std::collections::BTreeMap;

use super::{
    CornerTruth, FaceMaterialTruth, InstanceGroundTruth, OracleCheck, OracleError,
    OrientedFaceTruth,
    geometry::{area_vector, dot, ring_edges},
};

pub(super) fn instances(
    expected: &[InstanceGroundTruth],
    actual: &[InstanceGroundTruth],
) -> Result<(), OracleError> {
    if expected.len() != actual.len() {
        return Err(mismatch(
            OracleCheck::InstanceCount,
            expected.len(),
            actual.len(),
        ));
    }
    let mut candidates = Vec::with_capacity(expected.len());
    let mut assigned = vec![None; actual.len()];
    let mut visited = vec![false; actual.len()];
    for (index, expected) in expected.iter().enumerate() {
        let matches: Vec<_> = actual
            .iter()
            .enumerate()
            .filter_map(|(index, actual)| instance(expected, actual).is_ok().then_some(index))
            .collect();
        if matches.is_empty() {
            let nearest = actual
                .iter()
                .min_by(|a, b| {
                    bounds_distance(expected, a).total_cmp(&bounds_distance(expected, b))
                })
                .unwrap();
            let mut error = instance(expected, nearest).unwrap_err();
            error.detail = format!("instance {index}, {}", error.detail);
            return Err(error);
        }
        candidates.push(matches);
        visited.fill(false);
        if !assign_instance(index, &candidates, &mut assigned, &mut visited) {
            return Err(OracleError::new(
                OracleCheck::InstanceCount,
                format!(
                    "instance {index} has no one-to-one assignment among compatible placements"
                ),
            ));
        }
    }
    Ok(())
}

fn assign_instance(
    expected: usize,
    candidates: &[Vec<usize>],
    assigned: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for &actual in &candidates[expected] {
        if std::mem::replace(&mut visited[actual], true) {
            continue;
        }
        // An already assigned candidate can be reused if its previous placement can move.
        if assigned[actual]
            .is_none_or(|other| assign_instance(other, candidates, assigned, visited))
        {
            assigned[actual] = Some(expected);
            return true;
        }
    }
    false
}

fn bounds_distance(expected: &InstanceGroundTruth, actual: &InstanceGroundTruth) -> f64 {
    let (min, max) = expected.world_bounds_m;
    let (other_min, other_max) = actual.world_bounds_m;
    min.into_iter()
        .chain(max)
        .zip(other_min.into_iter().chain(other_max))
        .map(|(a, b)| (a - b).abs())
        .sum()
}

fn instance(
    expected: &InstanceGroundTruth,
    actual: &InstanceGroundTruth,
) -> Result<(), OracleError> {
    let (min, max) = expected.world_bounds_m;
    let (other_min, other_max) = actual.world_bounds_m;
    if !point_close(min, other_min) || !point_close(max, other_max) {
        return Err(mismatch(
            OracleCheck::Bounds,
            (min, max),
            (other_min, other_max),
        ));
    }
    if expected.triangle_count != actual.triangle_count {
        return Err(mismatch(
            OracleCheck::TriangleCount,
            expected.triangle_count,
            actual.triangle_count,
        ));
    }
    if !measure_close(expected.surface_area_m2, actual.surface_area_m2) {
        return Err(mismatch(
            OracleCheck::Area,
            expected.surface_area_m2,
            actual.surface_area_m2,
        ));
    }
    let volumes = (expected.signed_volume_m3, actual.signed_volume_m3);
    match volumes {
        (None, None) => {}
        (Some(a), Some(b))
            if (a == 0.0 && b == 0.0)
                || (a.is_sign_negative() == b.is_sign_negative() && measure_close(a, b)) => {}
        (a, b) => return Err(mismatch(OracleCheck::Volume, a, b)),
    }
    faces(&expected.oriented_faces, &actual.oriented_faces)
}

fn faces(expected: &[OrientedFaceTruth], actual: &[OrientedFaceTruth]) -> Result<(), OracleError> {
    let mut expected: Vec<_> = expected.iter().collect();
    let mut actual: Vec<_> = actual.iter().collect();
    expected.retain(|face| {
        if let Some(matching) = actual.iter().position(|other| same_ring(face, other)) {
            actual.swap_remove(matching);
            false
        } else {
            true
        }
    });

    // Match a remaining polygon by its boundary and the corner payload of every triangle.
    // This accepts different diagonals while retaining orientation and UV seams.
    consume_triangulations(&mut expected, &mut actual);
    consume_triangulations(&mut actual, &mut expected);
    if !expected.is_empty() || !actual.is_empty() {
        return Err(OracleError::new(
            OracleCheck::Faces,
            format!(
                "{} expected and {} actual faces unmatched; first expected {:?}; first actual {:?}",
                expected.len(),
                actual.len(),
                expected.first(),
                actual.first(),
            ),
        ));
    }
    Ok(())
}

fn same_ring(a: &OrientedFaceTruth, b: &OrientedFaceTruth) -> bool {
    a.corners.len() == b.corners.len()
        && materials_close(a.material.as_ref(), b.material.as_ref())
        && (0..b.corners.len()).any(|shift| {
            a.corners
                .iter()
                .zip(b.corners.iter().cycle().skip(shift))
                .all(|(a, b)| corner_close(a, b))
        })
}

fn consume_triangulations(
    polygons: &mut Vec<&OrientedFaceTruth>,
    triangles: &mut Vec<&OrientedFaceTruth>,
) {
    polygons.retain(|polygon| {
        if polygon.corners.len() <= 3 {
            return true;
        }
        let normal = area_vector(polygon);
        let members: Vec<_> = triangles
            .iter()
            .enumerate()
            .filter_map(|(index, triangle)| {
                if triangle.corners.len() != 3
                    || !materials_close(polygon.material.as_ref(), triangle.material.as_ref())
                    // Exact edge cancellation below still checks orientation when narrowing
                    // coordinates to f32 has collapsed a face or a triangle to zero area.
                    || dot(normal, area_vector(triangle)) < 0.0
                {
                    return None;
                }
                let indices: Vec<_> = triangle
                    .corners
                    .iter()
                    .map(|corner| {
                        polygon
                            .corners
                            .iter()
                            .position(|candidate| corner_close(corner, candidate))
                    })
                    .collect::<Option<_>>()?;
                Some((index, indices))
            })
            .collect();
        if members.len() != polygon.corners.len() - 2 {
            return true;
        }

        let boundary: Vec<_> = (0..polygon.corners.len()).collect();
        let mut edges = BTreeMap::new();
        for ring in members.iter().map(|(_, indices)| indices.as_slice()) {
            for (&a, &b) in ring_edges(ring) {
                *edges.entry((a, b)).or_insert(0u8) += 1;
            }
        }
        for (&a, &b) in ring_edges(&boundary) {
            if edges.remove(&(a, b)) != Some(1) || edges.contains_key(&(b, a)) {
                return true;
            }
        }
        if !edges
            .iter()
            .all(|(&(a, b), &count)| a != b && count == 1 && edges.get(&(b, a)) == Some(&1))
        {
            return true;
        }

        for (index, _) in members.into_iter().rev() {
            triangles.swap_remove(index);
        }
        false
    });
}

fn corner_close(a: &CornerTruth, b: &CornerTruth) -> bool {
    point_close(a.position_m, b.position_m)
        && optional_attributes_close(a.uv0, b.uv0)
        && optional_attributes_close(a.uv1, b.uv1)
        && optional_attributes_close(a.color_rgba, b.color_rgba)
        && optional_attributes_close(a.normal, b.normal)
}

fn materials_close(a: Option<&FaceMaterialTruth>, b: Option<&FaceMaterialTruth>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            attributes_close(a.base_color, b.base_color)
                && attributes_close(a.metallic_roughness, b.metallic_roughness)
                && a.alpha_mode == b.alpha_mode
                && a.texture_slots.len() == b.texture_slots.len()
                && a.texture_slots.iter().all(|slot| {
                    a.texture_slots
                        .iter()
                        .filter(|entry| *entry == slot)
                        .count()
                        == b.texture_slots
                            .iter()
                            .filter(|entry| *entry == slot)
                            .count()
                })
        }
        (None, None) => true,
        _ => false,
    }
}

fn optional_attributes_close<const N: usize>(a: Option<[f64; N]>, b: Option<[f64; N]>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => attributes_close(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn attributes_close<const N: usize>(a: [f64; N], b: [f64; N]) -> bool {
    a.into_iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-6)
}

pub(super) fn point_close(a: [f64; 3], b: [f64; 3]) -> bool {
    // Allow f32 transform noise without swallowing a one-unit error at the f32 precision cliff.
    a.into_iter()
        .zip(b)
        .all(|(a, b)| (a - b).abs() <= 1e-6 + 8e-7 * a.abs().min(b.abs()).min(50.0))
}

fn measure_close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-14 + 6e-6 * a.abs().min(b.abs())
}

pub(super) fn mismatch(
    check: OracleCheck,
    expected: impl std::fmt::Debug,
    actual: impl std::fmt::Debug,
) -> OracleError {
    OracleError::new(check, format!("expected {expected:?}, got {actual:?}"))
}
