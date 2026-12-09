//! Tensor-product Bernstein free-form deformation in the source bounding box.

use baozi_core::CancellationToken;

use super::deform::{Sample, UNIT, clone_mesh, retain_surface};
use super::invalid;
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::socket::{Aabb64, Socket};
use crate::{ModelError, ModelLedger};

/// Displaces a closed mesh with a Bernstein lattice over its axis-aligned bounds.
///
/// Each dimension is in `2..=6`. Meter offsets use X-fastest ordering,
/// `ix + dims[0] * (iy + dims[1] * iz)`. With `mirror_x`, paired offsets
/// must agree after reversing the X displacement. The delivered mesh is
/// checked for closed topology, outward winding and self-intersection.
pub fn lattice_deform(
    source: &PolyMesh,
    dims: [u32; 3],
    offsets: &[Vec3D],
    mirror_x: bool,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    let control = CsgControl {
        cancel,
        deadline: None,
    };
    let mapping = Lattice::for_mesh(source, dims, offsets, mirror_x, ledger, control)?;
    mapping.deform_mesh(source, ledger, control)
}

/// Maps socket origins with the same Bernstein lattice and orthonormalizes their
/// axes after applying the Jacobian at each origin. The polynomial extends beyond
/// the source bounds for sockets outside the box.
pub fn lattice_deform_sockets(
    sockets: &[Socket],
    source_bounds: Aabb64,
    dims: [u32; 3],
    offsets: &[Vec3D],
    mirror_x: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Socket>, ModelError> {
    let mapping = Lattice::new(source_bounds, dims, offsets, mirror_x, ledger, control)?;
    ledger.charge_buffer(sockets.len(), size_of::<Socket>())?;
    sockets
        .iter()
        .map(|socket| mapping.deform_socket(socket, ledger, control))
        .collect()
}

pub(crate) struct Lattice<'a> {
    min: Vec3D,
    span: Vec3D,
    dims: [usize; 3],
    offsets: &'a [Vec3D],
    identity: bool,
}

impl<'a> Lattice<'a> {
    pub(crate) fn for_mesh(
        source: &PolyMesh,
        dims: [u32; 3],
        offsets: &'a [Vec3D],
        mirror_x: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        ledger.charge_work(source.positions.len())?;
        let bounds = source
            .aabb()
            .ok_or_else(|| invalid("lattice_deform requires a nonempty mesh with finite bounds"))?;
        Self::new(bounds, dims, offsets, mirror_x, ledger, control)
    }

    fn new(
        bounds: Aabb64,
        dims: [u32; 3],
        offsets: &'a [Vec3D],
        mirror_x: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let dims = validate_offsets(dims, offsets, mirror_x, ledger)?;
        let span = sub(bounds.max, bounds.min);
        if span.into_iter().any(|v| !v.is_finite() || v <= 0.0) {
            return Err(invalid(
                "lattice_deform source bounds require positive finite spans on all axes",
            ));
        }
        Ok(Self {
            min: bounds.min,
            span,
            dims,
            offsets,
            identity: offsets.iter().all(|&v| v == [0.0; 3]),
        })
    }

    pub(crate) fn deform_mesh(
        &self,
        source: &PolyMesh,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        source.validate_surface_mesh_with_control(ledger, control)?;
        let mut mesh = clone_mesh(source, ledger, control)?;
        if self.identity {
            return Ok(mesh);
        }
        ledger.charge_work(product(source.positions.len(), self.sample_work())?)?;
        let mut samples = Vec::new();
        if source.has_corner_normals() {
            ledger.charge_buffer(source.positions.len(), size_of::<Sample>())?;
            samples.reserve_exact(source.positions.len());
        }
        for (i, &point) in source.positions.iter().enumerate() {
            control.check()?;
            let sample = self.sample(point).map_err(|mut error| {
                error.message = format!("vertex {i}: {}", error.message);
                error
            })?;
            mesh.positions[i] = sample.point;
            if source.has_corner_normals() {
                samples.push(sample);
            }
        }
        mesh.map_corner_normals(ledger, control, |vertex, normal| {
            samples[vertex.0 as usize].normal(normal)
        })?;
        for (i, face) in source.faces.iter().enumerate() {
            control.check()?;
            let id = FaceId(i as u32);
            let n = face.corners.len();
            ledger.charge_work(if source.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            ledger.charge_buffer(n, 256)?;
            let triangles = source.triangulate_face_with_control(id, control)?;
            retain_surface(&mut mesh, id, triangles)?;
        }
        mesh.validate_surface_mesh_with_control(ledger, control)?;
        Ok(mesh)
    }

    pub(crate) fn deform_socket(
        &self,
        socket: &Socket,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Socket, ModelError> {
        control.check()?;
        ledger.charge_memory(socket.name.len())?;
        if self.identity {
            if !is_finite(socket.origin) {
                return Err(
                    invalid("lattice_deform socket origin must be finite").at_node(&socket.name)
                );
            }
            return Ok(socket.clone());
        }
        ledger.charge_work(self.sample_work())?;
        self.sample(socket.origin)
            .map_err(|err| err.at_node(&socket.name))?
            .socket(socket)
    }

    fn sample_work(&self) -> usize {
        3 * 6 * 6 + 4 * self.offsets.len()
    }

    fn sample(&self, point: Vec3D) -> Result<Sample, ModelError> {
        let uvw: Vec3D = std::array::from_fn(|i| (point[i] - self.min[i]) / self.span[i]);
        let degree = self.dims.map(|n| n - 1);
        let lower: [[f64; 6]; 3] = std::array::from_fn(|i| bernstein(degree[i] - 1, uvw[i]));
        let weights: [[f64; 6]; 3] =
            std::array::from_fn(|i| bernstein_step(lower[i], degree[i], uvw[i]));
        let mut displacement = [0.0; 3];
        let mut columns = [[0.0; 3]; 3];
        let [nx, ny, nz] = self.dims;
        let strides = [1, nx, nx * ny];
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let index = i + nx * (j + ny * k);
                    let cell = [i, j, k];
                    let [x, y, z] = std::array::from_fn(|axis| weights[axis][cell[axis]]);
                    let offset = self.offsets[index];
                    displacement = add(displacement, mul_scalar(offset, x * y * z));
                    for axis in 0..3 {
                        if cell[axis] < degree[axis] {
                            let weight = lower[axis][cell[axis]]
                                * weights[(axis + 1) % 3][cell[(axis + 1) % 3]]
                                * weights[(axis + 2) % 3][cell[(axis + 2) % 3]];
                            let delta = sub(self.offsets[index + strides[axis]], offset);
                            columns[axis] = add(columns[axis], mul_scalar(delta, weight));
                        }
                    }
                }
            }
        }
        for axis in 0..3 {
            let factor = degree[axis] as f64;
            columns[axis] = add(
                UNIT[axis],
                columns[axis].map(|v| (v / self.span[axis]) * factor),
            );
        }
        let [a, b, c] = columns;
        let det = dot(a, cross(b, c));
        let point = add(point, displacement);
        if !is_finite(point) || !det.is_finite() || det <= 1e-9 {
            return Err(invalid(
                "lattice_deform map is non-finite or its local Jacobian determinant is not greater than 1e-9",
            ));
        }
        Ok(Sample { point, columns })
    }
}

pub(crate) fn validate_offsets(
    dims: [u32; 3],
    offsets: &[Vec3D],
    mirror_x: bool,
    ledger: &mut ModelLedger,
) -> Result<[usize; 3], ModelError> {
    if dims.into_iter().any(|n| !(2..=6).contains(&n)) {
        return Err(invalid("lattice_deform dimensions must each be in 2..=6"));
    }
    let dims = dims.map(|n| n as usize);
    let count = dims.into_iter().product();
    if offsets.len() != count {
        return Err(invalid(format!(
            "lattice_deform requires {count} offsets for the supplied dims; found {}",
            offsets.len()
        )));
    }
    ledger.charge_work(product(3, count)?)?;
    if !offsets.iter().copied().all(is_finite) {
        return Err(invalid("lattice_deform offsets must be finite"));
    }
    if mirror_x {
        for row in offsets.chunks_exact(dims[0]) {
            for (&[x, y, z], &other) in row.iter().zip(row.iter().rev()) {
                if [-x, y, z] != other {
                    return Err(invalid(
                        "lattice_deform mirror_x requires paired offsets [-dx, dy, dz] and zero center-column dx",
                    ));
                }
            }
        }
    }
    Ok(dims)
}

fn bernstein(degree: usize, t: f64) -> [f64; 6] {
    let mut weights = [1., 0., 0., 0., 0., 0.];
    for step in 1..=degree {
        weights = bernstein_step(weights, step, t);
    }
    weights
}

fn bernstein_step(mut weights: [f64; 6], degree: usize, t: f64) -> [f64; 6] {
    for i in (1..=degree).rev() {
        weights[i] = (1.0 - t) * weights[i] + t * weights[i - 1];
    }
    weights[0] *= 1.0 - t;
    weights
}
