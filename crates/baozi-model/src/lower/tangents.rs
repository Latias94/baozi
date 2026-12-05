use std::cmp::Ordering;

use baozi_core::{
    AttributeDomain, Primitive, TangentAttribute, TangentBasis, TexcoordValues, TopologyKind,
};

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, canonical_float, cross, dot, is_finite, mul_scalar, normalize, sub};

const UNASSIGNED: usize = usize::MAX;

#[derive(Clone, Copy)]
struct Corner {
    position: Vec3D,
    normal: Vec3D,
    uv: [f32; 2],
    weighted_tangent: Vec3D,
}

impl Corner {
    fn compare_chart(&self, other: &Self) -> Ordering {
        let position_key = |position: Vec3D| position.map(|lane| canonical_float(lane).to_bits());
        let float_key = |lane: f32| if lane == 0.0 { 0 } else { lane.to_bits() };
        position_key(self.position)
            .cmp(&position_key(other.position))
            .then_with(|| {
                self.normal
                    .map(|lane| float_key(lane as f32))
                    .cmp(&other.normal.map(|lane| float_key(lane as f32)))
            })
            .then_with(|| self.uv.map(float_key).cmp(&other.uv.map(float_key)))
    }
}

#[derive(Clone, Copy)]
enum FaceOrientation {
    Excluded,
    DegenerateUv(Option<f32>),
    Signed(f32),
}

#[derive(Clone, Copy)]
struct HalfEdge {
    start: usize,
    end: usize,
    reversed: bool,
}

impl HalfEdge {
    fn ordered(self) -> [usize; 2] {
        if self.reversed {
            [self.end, self.start]
        } else {
            [self.start, self.end]
        }
    }

    fn compare(self, other: Self, corners: &[Corner]) -> Ordering {
        let [start, end] = self.ordered();
        let [other_start, other_end] = other.ordered();
        corners[start]
            .compare_chart(&corners[other_start])
            .then_with(|| corners[end].compare_chart(&corners[other_end]))
    }
}

pub(super) fn generate(
    primitive: &mut Primitive,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let count = primitive.corner_count();
    if primitive.topology != TopologyKind::Triangles || !count.is_multiple_of(3) {
        return Err(invalid("normal mapping requires triangle primitives"));
    }
    if count == 0 {
        return Ok(());
    }
    let normals = primitive
        .normals
        .as_ref()
        .ok_or_else(|| invalid("normal mapping requires normals"))?;
    let uvs = primitive
        .texcoords
        .first()
        .ok_or_else(|| invalid("normal mapping requires UV set 0"))?;
    if normals.values.len() != primitive.domain_len(normals.domain)
        || uvs.values.len() != primitive.domain_len(uvs.domain)
    {
        return Err(invalid(
            "normal or UV count does not match the primitive domain",
        ));
    }
    ledger.charge_buffer(
        count,
        size_of::<Corner>()
            + size_of::<HalfEdge>()
            + size_of::<[usize; 2]>()
            + size_of::<usize>()
            + size_of::<Vec3D>()
            + size_of::<[f32; 4]>(),
    )?;
    ledger.charge_buffer(count / 3, size_of::<FaceOrientation>())?;
    ledger.charge_work(product(count, 8 + count.ilog2() as usize)?)?;

    let mut corners = buffer(count)?;
    let mut orientations = buffer(count / 3)?;
    let mut edges = buffer(count)?;
    for start in (0..count).step_by(3) {
        checkpoint(control, start)?;
        let mut positions = [[0.0; 3]; 3];
        let mut face_normals = [[0.0; 3]; 3];
        let mut texcoords = [[0.0; 2]; 3];
        for local in 0..3 {
            let corner = start + local;
            let vertex = primitive
                .try_vertex_index(corner)
                .ok_or_else(|| invalid("normal mapping encountered an invalid vertex index"))?;
            positions[local] = primitive.positions.get_f64(vertex);
            face_normals[local] =
                normals.values[row(normals.domain, corner, vertex)?].map(f64::from);
            let uv_index = row(uvs.domain, corner, vertex)?;
            texcoords[local] = match &uvs.values {
                TexcoordValues::Vec2(values) => values[uv_index],
                TexcoordValues::Vec3(values) => {
                    let [u_coord, v_coord, _] = values[uv_index];
                    [u_coord, v_coord]
                }
                _ => {
                    return Err(invalid(
                        "normal mapping requires two or three component UVs",
                    ));
                }
            };
            if !is_finite(positions[local])
                || !is_finite(face_normals[local])
                || !texcoords[local].into_iter().all(f32::is_finite)
            {
                return Err(invalid(
                    "normal mapping requires finite positions, normals, and UVs",
                ));
            }
        }
        let (face, orientation) = face_corners(positions, face_normals, texcoords);
        corners.extend_from_slice(&face);
        orientations.push(orientation);
        if !matches!(orientation, FaceOrientation::Excluded) {
            for local in 0..3 {
                let next = (local + 1) % 3;
                edges.push(HalfEdge {
                    start: start + local,
                    end: start + next,
                    reversed: face[local].compare_chart(&face[next]).is_gt(),
                });
            }
        }
    }

    let neighbors = connect_corners(&mut edges, &corners, control)?;
    let groups = group_corners(&neighbors, &mut orientations, control)?;
    let mut sums = buffer(count)?;
    sums.resize(count, [0.0; 3]);
    for (index, corner) in corners.iter().enumerate() {
        checkpoint(control, index)?;
        if let Some(sum) = sums.get_mut(groups[index]) {
            *sum = add(*sum, corner.weighted_tangent);
        }
    }
    let mut values = buffer(count)?;
    for (index, corner) in corners.into_iter().enumerate() {
        checkpoint(control, index)?;
        let root = groups[index];
        let (sum, sign) = if root == UNASSIGNED {
            ([0.0; 3], 1.0)
        } else {
            let FaceOrientation::Signed(sign) = orientations[root / 3] else {
                unreachable!("a group starts at a corner with a signed UV frame");
            };
            (sums[root], sign)
        };
        let tangent = normalize(project(sum, corner.normal))
            .filter(|&tangent| dot(tangent, corner.normal).abs() <= 1e-4)
            .unwrap_or_else(|| fallback(corner.normal));
        let [tangent_x, tangent_y, tangent_z] = tangent.map(|lane| canonical_float(lane) as f32);
        values.push([tangent_x, tangent_y, tangent_z, sign]);
    }
    control.check()?;
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        values,
        TangentBasis::SignInW,
    ));
    primitive.bitangents = None;
    Ok(())
}

fn face_corners(
    positions: [Vec3D; 3],
    normals: [Vec3D; 3],
    uv: [[f32; 2]; 3],
) -> ([Corner; 3], FaceOrientation) {
    let relative = conditioned_triangle(positions);
    let area = normalize(cross(relative[1], relative[2]));
    let [
        [u_origin, v_origin],
        [u_first, v_first],
        [u_second, v_second],
    ] = uv;
    let du_first = u_first - u_origin;
    let du_second = u_second - u_origin;
    // Baozi uses image-up bitangents, opposite increasing V in glTF space.
    let dv_first = v_origin - v_first;
    let dv_second = v_origin - v_second;
    let determinant = du_first * dv_second - du_second * dv_first;
    let orientation = if area.is_none() || !determinant.is_finite() {
        FaceOrientation::Excluded
    } else if determinant.abs() <= f32::MIN_POSITIVE {
        FaceOrientation::DegenerateUv(None)
    } else {
        FaceOrientation::Signed(determinant.signum())
    };
    let direction = if let FaceOrientation::Signed(sign) = orientation {
        let numerator = sub(
            mul_scalar(relative[1], f64::from(dv_second)),
            mul_scalar(relative[2], f64::from(dv_first)),
        );
        normalize(mul_scalar(numerator, f64::from(sign)))
    } else {
        None
    };
    let corners = std::array::from_fn(|local| {
        let normal = normalize(normals[local])
            .or(area)
            .unwrap_or([0.0, 1.0, 0.0]);
        let weighted_tangent = direction
            .and_then(|direction| normalize(project(direction, normal)))
            .map_or([0.0; 3], |tangent| {
                let [next, previous] = [(local + 1) % 3, (local + 2) % 3].map(|adjacent| {
                    let edge = sub(relative[adjacent], relative[local]);
                    normalize(project(edge, normal)).unwrap_or([0.0; 3])
                });
                mul_scalar(tangent, dot(next, previous).clamp(-1.0, 1.0).acos())
            });
        Corner {
            position: positions[local],
            normal,
            uv: uv[local],
            weighted_tangent,
        }
    });
    (corners, orientation)
}

fn conditioned_triangle([origin, first, second]: [Vec3D; 3]) -> [Vec3D; 3] {
    let mut edges = [sub(first, origin), sub(second, origin)];
    let mut extent = edges
        .into_iter()
        .flatten()
        .map(f64::abs)
        .fold(0.0, f64::max);
    if !extent.is_finite() {
        let half = |point| mul_scalar(point, 0.5);
        edges = [
            sub(half(first), half(origin)),
            sub(half(second), half(origin)),
        ];
        extent = edges
            .into_iter()
            .flatten()
            .map(f64::abs)
            .fold(0.0, f64::max);
    }
    if extent == 0.0 {
        [[0.0; 3]; 3]
    } else {
        let [first, second] = edges.map(|edge| edge.map(|value| value / extent));
        [[0.0; 3], first, second]
    }
}

fn connect_corners(
    edges: &mut [HalfEdge],
    corners: &[Corner],
    control: CsgControl<'_>,
) -> Result<Vec<[usize; 2]>, ModelError> {
    control.check()?;
    edges.sort_unstable_by(|left, right| {
        left.compare(*right, corners)
            .then_with(|| left.reversed.cmp(&right.reversed))
            .then_with(|| left.start.cmp(&right.start))
    });
    control.check()?;
    let mut neighbors = buffer(corners.len())?;
    neighbors.resize(corners.len(), [UNASSIGNED; 2]);
    for (index, chart) in edges
        .chunk_by(|left, right| left.compare(*right, corners).is_eq())
        .enumerate()
    {
        checkpoint(control, index)?;
        let split = chart.partition_point(|edge| !edge.reversed);
        for (pair, (forward, reverse)) in chart[..split].iter().zip(&chart[split..]).enumerate() {
            checkpoint(control, pair)?;
            neighbors[forward.start][1] = reverse.end;
            neighbors[reverse.end][0] = forward.start;
            neighbors[forward.end][0] = reverse.start;
            neighbors[reverse.start][1] = forward.end;
        }
    }
    Ok(neighbors)
}

fn group_corners(
    neighbors: &[[usize; 2]],
    orientations: &mut [FaceOrientation],
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    let mut groups = buffer(neighbors.len())?;
    groups.resize(neighbors.len(), UNASSIGNED);
    let mut visited = 0;
    for (root, adjacent) in neighbors.iter().enumerate() {
        checkpoint(control, root)?;
        let FaceOrientation::Signed(sign) = orientations[root / 3] else {
            continue;
        };
        if groups[root] != UNASSIGNED {
            continue;
        }
        groups[root] = root;
        // Walk the corner fan in both directions. A collapsed UV face adopts
        // the sign of the first group to reach it without contributing a derivative.
        for mut corner in *adjacent {
            let mut previous = root;
            while corner != UNASSIGNED && groups[corner] == UNASSIGNED {
                checkpoint(control, visited)?;
                visited += 1;
                let neighbor_sign = match &mut orientations[corner / 3] {
                    FaceOrientation::Signed(sign) => *sign,
                    FaceOrientation::DegenerateUv(inherited) => *inherited.get_or_insert(sign),
                    FaceOrientation::Excluded => break,
                };
                if neighbor_sign != sign {
                    break;
                }
                groups[corner] = root;
                let [incoming, outgoing] = neighbors[corner];
                let next = if incoming == previous {
                    outgoing
                } else {
                    incoming
                };
                previous = corner;
                corner = next;
            }
        }
    }
    Ok(groups)
}

fn row(domain: AttributeDomain, corner: usize, vertex: usize) -> Result<usize, ModelError> {
    match domain {
        AttributeDomain::Vertex => Ok(vertex),
        AttributeDomain::Corner => Ok(corner),
        AttributeDomain::Face => Ok(corner / 3),
        _ => Err(invalid("unsupported normal or UV domain")),
    }
}

fn project(vector: Vec3D, normal: Vec3D) -> Vec3D {
    sub(vector, mul_scalar(normal, dot(normal, vector)))
}

fn fallback(normal: Vec3D) -> Vec3D {
    let axis = (0..3)
        .min_by(|&left, &right| normal[left].abs().total_cmp(&normal[right].abs()))
        .unwrap();
    let mut reference = [0.0; 3];
    reference[axis] = 1.0;
    normalize(cross(normal, reference)).expect("unit normal and nonparallel axis")
}

fn checkpoint(control: CsgControl<'_>, index: usize) -> Result<(), ModelError> {
    if index.is_multiple_of(256) {
        control.check()?;
    }
    Ok(())
}

fn buffer<T>(count: usize) -> Result<Vec<T>, ModelError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(count)
        .map_err(|error| ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()))?;
    Ok(buffer)
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

#[cfg(test)]
mod tests {
    use baozi_core::{Positions, TexcoordChannel, TypedAttribute};

    use super::*;
    use crate::ModelBudget;

    fn triangle_mesh<const VERTICES: usize, const CORNERS: usize>(
        positions: [[f64; 3]; VERTICES],
        indices: [u32; CORNERS],
        uvs: [[f32; 2]; CORNERS],
    ) -> Primitive {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F64(positions.to_vec()));
        primitive.indices = Some(indices.to_vec());
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Corner,
            vec![[0.0, 0.0, 1.0]; CORNERS],
        ));
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(uvs.to_vec()),
        ));
        primitive
    }

    fn tangent_values(primitive: &mut Primitive) -> &[[f32; 4]] {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        generate(primitive, &mut ledger, CsgControl::default()).unwrap();
        let tangents = primitive.tangents.as_ref().unwrap();
        assert_eq!(tangents.domain, AttributeDomain::Corner);
        assert_eq!(tangents.basis, TangentBasis::SignInW);
        &tangents.values
    }

    #[test]
    fn mirrored_uv_islands_preserve_directional_normal_lighting() {
        let mut primitive = triangle_mesh(
            [
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [-1., 0., 0.],
                [2., 0., 0.],
                [3., 0., 0.],
                [2., 1., 0.],
            ],
            [0, 1, 2, 0, 2, 3, 4, 5, 6],
            [
                [0., 0.],
                [1., 0.],
                [0., 1.],
                [0., 0.],
                [0., 1.],
                [1., 0.],
                [0., 0.],
                [0., 0.],
                [0., 0.],
            ],
        );
        let tangents = tangent_values(&mut primitive);
        assert_eq!(tangents[..3], [[1., 0., 0., -1.]; 3]);
        assert_eq!(tangents[3..6], [[-1., 0., 0., 1.]; 3]);
        assert_eq!(tangents[6..], [[0., 1., 0., 1.]; 3]);
        let normal = [0., 0., 1.];
        let shade = |[tangent_x, tangent_y, tangent_z, sign]: [f32; 4], light: Vec3D| {
            let tangent = [tangent_x, tangent_y, tangent_z].map(f64::from);
            let bitangent = mul_scalar(cross(normal, tangent), f64::from(sign));
            let mapped = add(
                add(mul_scalar(tangent, 0.6), mul_scalar(bitangent, 0.3)),
                mul_scalar(normal, 0.7),
            );
            dot(mapped, light)
        };
        let right = shade(tangents[0], [0.6, -0.3, 0.7]);
        let left = shade(tangents[3], [-0.6, -0.3, 0.7]);
        assert_eq!(left, right);
        let mut wrong_handedness = tangents[3];
        wrong_handedness[3] = -1.0;
        assert!(left - shade(wrong_handedness, [-0.6, -0.3, 0.7]) > 0.1);
    }

    #[test]
    fn shared_chart_averages_corner_directions_without_crossing_a_normal_seam() {
        let mut primitive = triangle_mesh(
            [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
            [0, 1, 2, 1, 3, 2],
            [[0., 0.], [1., 0.], [0., 1.], [1., 0.], [1., 2.], [0., 1.]],
        );
        let tangents = tangent_values(&mut primitive);
        assert_eq!(tangents[1], tangents[3]);
        assert_eq!(tangents[2], tangents[5]);
        for (actual, expected) in tangents[1]
            .into_iter()
            .zip([0.973_249, -0.229_752_93, 0., -1.])
        {
            assert!((actual - expected).abs() < 1e-6);
        }
        primitive.normals.as_mut().unwrap().values[3] = [0.0, 0.6, 0.8];
        let tangents = tangent_values(&mut primitive);
        assert_eq!(tangents[1], [1., 0., 0., -1.]);
        assert_eq!(tangents[2], [1., 0., 0., -1.]);
        assert!((tangents[3][1] * 0.6 + tangents[3][2] * 0.8).abs() < 1e-6);
        assert!(tangents[5][1] < -0.4);
    }

    #[test]
    fn collapsed_uv_face_inherits_only_at_shared_corners() {
        let mut primitive = triangle_mesh(
            [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
            [0, 1, 2, 2, 1, 3],
            [
                [0., 0.],
                [-1., 0.],
                [0., 1.],
                [0., 1.],
                [-1., 0.],
                [-0.5, 0.5],
            ],
        );
        let tangents = tangent_values(&mut primitive);
        assert_eq!(tangents[..5], [[-1., 0., 0., 1.]; 5]);
        assert_eq!(tangents[5], [0., 1., 0., 1.]);
    }
}
