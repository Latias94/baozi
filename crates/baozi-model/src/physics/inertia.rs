//! Exact tetrahedral moments for closed polygon and triangle surfaces.

use std::collections::BTreeMap;

use baozi_core::{LogicalMesh, RigidBodyPhysics, TopologyKind};

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, TagInterner};
use crate::math::{
    Mat4D, Vec3D, add, cross, det3, dot, invert_affine, is_finite, mul_scalar, position_key, sub,
    transform_point, transform_vec,
};
use crate::mesh::{Corner, Face, PolyMesh, SolidShell, VertId, VolumeSum};

/// Volume, center of mass and inertia about that center at unit density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MassProperties {
    /// Positive solid volume in cubic meters.
    pub volume: f64,
    /// Center of mass in the integration frame, in meters.
    pub center_of_mass: Vec3D,
    /// Inertia at unit density in `[ixx, iyy, izz, ixy, ixz, iyz]` order.
    pub inertia_tensor: [f64; 6],
}

/// Integrates a closed polygon solid in the frame specified by `transform`.
/// Disconnected exterior and cavity shells must have their respective outward and inward winding.
pub fn from_poly_mesh(
    mesh: &PolyMesh,
    transform: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MassProperties, ModelError> {
    control.check()?;
    invert_affine(transform)?;
    let &anchor = mesh
        .positions
        .first()
        .ok_or_else(|| invalid("empty solid"))?;
    let orientation = if det3(transform) < 0.0 { -1.0 } else { 1.0 };
    ledger.charge_buffer(mesh.positions.len(), size_of::<usize>())?;
    let mut seen = vec![usize::MAX; mesh.positions.len()];
    let mut parts = Vec::new();
    mesh.checked_shells(ledger, control, 0, |shell, ledger| {
        ledger.charge_work(product(shell.triangles().len(), 2)?)?;
        if parts.len() == parts.capacity() {
            let additional = parts.len().max(4);
            ledger.charge_buffer(additional, size_of::<MassProperties>())?;
            parts
                .try_reserve_exact(additional)
                .map_err(|_| overflow())?;
        }
        let (reference, centroid) =
            shell_origin(&shell, &mesh.positions, &mut seen, parts.len(), control)?;
        let mut moments = Moments::default();
        for triangle in shell.triangles() {
            control.check()?;
            let points = triangle.map(|id| {
                let displacement = sub(mesh.positions[id.0 as usize], reference);
                transform_vec(transform, sub(displacement, centroid))
            });
            moments.integrate(points, orientation);
        }
        let offset = transform_vec(transform, add(sub(reference, anchor), centroid));
        parts.push(moments.finish(offset)?);
        Ok(())
    })
    .map_err(solid_error)?;
    ledger.charge_work(product(parts.len(), 2)?)?;
    combine_in_frame(&parts, transform_point(transform, anchor), control)
}

/// Integrates a closed core mesh in the given frame, welding identical positions across
/// primitives and attribute seams. Triangle lists, strips, fans and polygon faces are supported.
pub fn from_mesh(
    mesh: &LogicalMesh,
    transform: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MassProperties, ModelError> {
    control.check()?;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    let mut weld = BTreeMap::new();
    for primitive in &mesh.primitives {
        control.check()?;
        let corners = primitive.corner_count();
        let face_count = primitive.face_count();
        let (stored_corners, triangles) = match primitive.topology {
            TopologyKind::Triangles if corners.is_multiple_of(3) => (corners, face_count),
            TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                (product(face_count, 3)?, face_count)
            }
            TopologyKind::Polygons => (
                corners,
                corners
                    .checked_sub(product(face_count, 2)?)
                    .ok_or_else(|| invalid("invalid solid mesh polygon sizes"))?,
            ),
            _ => {
                return Err(invalid(
                    "solid mesh requires polygonal or triangle topology",
                ));
            }
        };
        ledger.charge_geometry(primitive.positions.len(), triangles)?;
        let vertex_bound = positions
            .len()
            .checked_add(primitive.positions.len())
            .ok_or_else(overflow)?;
        let weld_cost = vertex_bound.checked_ilog2().unwrap_or(0) as usize + 1;
        ledger.charge_work(product(stored_corners, weld_cost)?)?;
        ledger.charge_buffer(primitive.positions.len(), 96)?;
        ledger.charge_buffer(stored_corners, 160)?;
        ledger.charge_buffer(face_count, size_of::<Face>())?;
        let mut append = |indices: &mut dyn Iterator<Item = usize>| -> Result<(), ModelError> {
            let mut corners = Vec::with_capacity(indices.size_hint().0);
            for index in indices {
                control.check()?;
                let vertex = primitive
                    .try_vertex_index(index)
                    .ok_or_else(|| invalid("solid mesh has an out-of-bounds vertex index"))?;
                let point = primitive.positions.get_f64(vertex);
                if !is_finite(point) {
                    return Err(invalid("solid mesh has a non-finite vertex"));
                }
                let vertex = match weld.entry(position_key(point)) {
                    std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let vertex =
                            VertId(u32::try_from(positions.len()).map_err(|_| overflow())?);
                        positions.push(point);
                        *entry.insert(vertex)
                    }
                };
                corners.push(Corner {
                    vertex,
                    uv0: [0.0; 2],
                });
            }
            faces.push(Face {
                corners,
                meta: FaceMeta::default(),
            });
            Ok(())
        };
        if primitive.topology == TopologyKind::Polygons {
            let sizes = primitive
                .polygon_face_sizes
                .as_deref()
                .ok_or_else(|| invalid("solid mesh is missing polygon sizes"))?;
            let mut start = 0usize;
            for &size in sizes {
                control.check()?;
                let end = start.checked_add(size as usize).ok_or_else(overflow)?;
                if size < 3 || end > corners {
                    return Err(invalid("invalid solid mesh polygon sizes"));
                }
                append(&mut (start..end))?;
                start = end;
            }
            if start != corners {
                return Err(invalid("solid mesh polygon sizes do not cover its corners"));
            }
        } else {
            for face in 0..face_count {
                control.check()?;
                let indices = primitive
                    .triangle_corners(face)
                    .ok_or_else(|| invalid("invalid solid mesh triangle"))?;
                append(&mut indices.into_iter())?;
            }
        }
    }
    let mesh = PolyMesh::new_with_control(positions, faces, TagInterner::default(), control)
        .map_err(solid_error)?;
    from_poly_mesh(&mesh, transform, ledger, control)
}

/// Combines solid parts expressed in a common link frame by the parallel-axis theorem.
pub fn combine(
    parts: &[MassProperties],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<MassProperties, ModelError> {
    ledger.charge_work(product(parts.len(), 2)?)?;
    combine_in_frame(parts, [0.0; 3], control)
}

fn shell_origin(
    shell: &SolidShell<'_>,
    positions: &[Vec3D],
    seen: &mut [usize],
    index: usize,
    control: CsgControl<'_>,
) -> Result<(Vec3D, Vec3D), ModelError> {
    let first = shell.triangles().next().expect("nonempty checked shell")[0];
    let reference = positions[first.0 as usize];
    let mut offsets: [VolumeSum; 3] = Default::default();
    let mut count = 0;
    for triangle in shell.triangles() {
        control.check()?;
        for vertex in triangle {
            let vertex = vertex.0 as usize;
            if seen[vertex] != index {
                seen[vertex] = index;
                count += 1;
                let delta = sub(positions[vertex], reference);
                for (sum, offset) in offsets.iter_mut().zip(delta) {
                    sum.add(offset);
                }
            }
        }
    }
    // Keep the centroid as an offset so adding it to a large coordinate
    // cannot round away its fractional position before integration.
    Ok((reference, offsets.map(|sum| sum.total / f64::from(count))))
}

#[derive(Default)]
struct Moments {
    volume: VolumeSum,
    first: [VolumeSum; 3],
    second: [VolumeSum; 6],
}

impl Moments {
    fn integrate(&mut self, [a, b, c]: [Vec3D; 3], orientation: f64) {
        let volume = orientation * dot(a, cross(b, c)) / 6.0;
        self.volume.add(volume);
        let sum = add(add(a, b), c);
        for (first, coordinate) in self.first.iter_mut().zip(sum) {
            first.add(volume * coordinate / 4.0);
        }
        // Integrating barycentric products gives V/10 for a squared weight and
        // V/20 for distinct weights. The fourth vertex is the local origin.
        for (second, (i, j)) in
            self.second
                .iter_mut()
                .zip([(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)])
        {
            second.add(volume / 20.0 * (sum[i] * sum[j] + a[i] * a[j] + b[i] * b[j] + c[i] * c[j]));
        }
    }

    fn finish(self, offset: Vec3D) -> Result<MassProperties, ModelError> {
        let volume = self.volume.total;
        if !volume.is_finite() || volume == 0.0 {
            return Err(invalid("solid shell has zero or non-finite signed volume"));
        }
        let center = self.first.map(|moment| moment.total / volume);
        let [xx, yy, zz, xy, xz, yz] = self.second.map(|moment| moment.total);
        let about_origin = [yy + zz, xx + zz, xx + yy, -xy, -xz, -yz];
        let shift = parallel_axis(volume, center);
        Ok(MassProperties {
            volume,
            center_of_mass: add(offset, center),
            inertia_tensor: std::array::from_fn(|i| about_origin[i] - shift[i]),
        })
    }
}

fn combine_in_frame(
    parts: &[MassProperties],
    offset: Vec3D,
    control: CsgControl<'_>,
) -> Result<MassProperties, ModelError> {
    control.check()?;
    let anchor = parts
        .first()
        .ok_or_else(|| invalid("link has no closed solid geometry"))?
        .center_of_mass;
    let mut volume = VolumeSum::default();
    let mut first: [VolumeSum; 3] = Default::default();
    for part in parts {
        control.check()?;
        volume.add(part.volume);
        let delta = sub(part.center_of_mass, anchor);
        for (sum, d) in first.iter_mut().zip(delta) {
            sum.add(part.volume * d);
        }
    }
    let volume = volume.total;
    if !(volume.is_finite() && volume > 0.0) {
        return Err(invalid(
            "link has non-positive or non-finite net solid volume",
        ));
    }
    let center = first.map(|sum| sum.total / volume);
    let mut inertia: [VolumeSum; 6] = Default::default();
    for part in parts {
        control.check()?;
        let delta = sub(sub(part.center_of_mass, anchor), center);
        let shift = parallel_axis(part.volume, delta);
        for (i, sum) in inertia.iter_mut().enumerate() {
            sum.add(part.inertia_tensor[i] + shift[i]);
        }
    }
    let center_of_mass = add(offset, add(anchor, center));
    let inertia_tensor = inertia.map(|sum| sum.total);
    if !is_finite(center_of_mass) || !RigidBodyPhysics::inertia_is_positive_definite(inertia_tensor)
    {
        return Err(invalid(
            "solid has a non-finite center of mass or a degenerate inertia tensor",
        ));
    }
    Ok(MassProperties {
        volume,
        center_of_mass,
        inertia_tensor,
    })
}

fn parallel_axis(mass: f64, [x, y, z]: Vec3D) -> [f64; 6] {
    let diagonal = mul_scalar([y * y + z * z, x * x + z * z, x * x + y * y], mass);
    [
        diagonal[0],
        diagonal[1],
        diagonal[2],
        -mass * x * y,
        -mass * x * z,
        -mass * y * z,
    ]
}

pub(crate) fn solid_error(mut error: ModelError) -> ModelError {
    if error.kind == ModelErrorKind::NonManifoldInput {
        error.kind = ModelErrorKind::InvalidRecipe;
        error.message = format!("expected a closed solid: {}", error.message);
    }
    error
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
