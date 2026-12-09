//! Face-varying shading normal projection.

use serde::{Deserialize, Serialize};

use super::deform::clone_mesh;
use super::invalid;
use crate::csg::CsgControl;
use crate::lower::{corner_shading, polygon_shading};
use crate::math::{Vec3D, add, cross, dot, is_finite, length, mul_scalar, normalize, sub};
use crate::mesh::PolyMesh;
use crate::selector::FaceSelector;
use crate::{ModelError, ModelLedger, NormalWeighting};

/// Source of the projected normals in a normal-transfer operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum NormalTransferMode {
    /// Projects onto the outward normal field of a sphere or ellipsoid.
    Sphere {
        /// Center in the source mesh's coordinate frame, in meters.
        center: [f64; 3],
        /// Positive axis radii in meters. Omission uses a unit sphere.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        radii: Option<[f64; 3]>,
    },
    /// Samples the shading normals of the nearest triangle on another mesh.
    FromSurface {
        /// Proxy definition in the same coordinate frame as the source.
        proxy: String,
    },
}

impl NormalTransferMode {
    pub(crate) fn validate(&self, blend: f64) -> Result<(), ModelError> {
        if !(0.0..=1.0).contains(&blend) {
            return Err(invalid("transfer_normals blend must be in 0..=1"));
        }
        if let Self::Sphere { center, radii } = self {
            if !is_finite(*center) {
                return Err(invalid("transfer_normals sphere center must be finite"));
            }
            if radii.is_some_and(|r| r.into_iter().any(|r| !r.is_finite() || r <= 0.0)) {
                return Err(invalid(
                    "transfer_normals ellipsoid radii must be finite and positive",
                ));
            }
        }
        Ok(())
    }
}

/// Transfers shading normals to the selected corners without moving the surface.
/// `proxy` supplies the evaluated mesh for [`NormalTransferMode::FromSurface`].
/// The default compile smoothing settings are used when deriving shading normals.
pub fn transfer_normals(
    source: &PolyMesh,
    mode: &NormalTransferMode,
    proxy: Option<&PolyMesh>,
    blend: f64,
    face_selector: Option<&FaceSelector>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    transfer_with_origin(
        source,
        mode,
        proxy,
        (blend, face_selector, None),
        crate::CompileOptions::default().normal_shading(),
        ledger,
        control,
    )
}

pub(crate) fn transfer_with_origin(
    source: &PolyMesh,
    mode: &NormalTransferMode,
    proxy: Option<&PolyMesh>,
    (blend, selector, origin): (f64, Option<&FaceSelector>, Option<&str>),
    shading: (f64, NormalWeighting),
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    mode.validate(blend)?;
    source.ensure_adjacency_with(&mut || control.check())?;
    let faces = selector
        .unwrap_or(&FaceSelector::All)
        .select_with_origin(source, origin, ledger, control)?;
    let projection = match mode {
        NormalTransferMode::Sphere { center, radii } => Projection::Sphere {
            center: *center,
            radii: radii.unwrap_or([1.0; 3]),
        },
        NormalTransferMode::FromSurface { .. } => {
            let mesh = proxy
                .ok_or_else(|| invalid("transfer_normals requires the evaluated proxy mesh"))?;
            let shading = polygon_shading(mesh, shading, ledger, control)?;
            if shading.is_empty() {
                return Err(invalid("transfer_normals proxy has no triangles"));
            }
            ledger.charge_buffer(shading.len(), size_of::<ProxyTriangle>())?;
            let mut triangles = Vec::with_capacity(shading.len());
            for triangle in shading {
                control.check()?;
                triangles.push(ProxyTriangle {
                    points: triangle.vertices.map(|i| mesh.positions[i as usize]),
                    normals: triangle.normals,
                });
            }
            Projection::Surface(triangles)
        }
    };
    let base = if blend > 0.0 && blend < 1.0 {
        Some(corner_shading(source, shading, ledger, control)?)
    } else {
        None
    };
    let mut mesh = clone_mesh(source, ledger, control)?;
    if faces.is_empty() {
        return Ok(mesh);
    }
    ledger.charge_buffer(source.positions.len(), size_of::<Option<Vec3D>>())?;
    let mut projected = vec![None; source.positions.len()];
    for id in faces {
        let face = &source.faces[id.0 as usize];
        for (corner, point) in face.corners.iter().enumerate() {
            control.check()?;
            ledger.charge_work(1)?;
            let vertex = point.vertex.0 as usize;
            let normal = if let Some(normal) = projected[vertex] {
                normal
            } else {
                let normal = projection
                    .at(source.positions[vertex], ledger, control)
                    .map_err(|mut error| {
                        error.message =
                            format!("face {}, corner {corner}: {}", id.0, error.message);
                        error
                    })?;
                projected[vertex] = Some(normal);
                normal
            };
            if blend == 0.0 {
                continue;
            }
            let normal = if let Some(base) = &base {
                let old =
                    normalize(base[id.0 as usize][corner].map(f64::from)).ok_or_else(|| {
                        invalid("transfer_normals source corner has no shading normal")
                    })?;
                let direction = add(mul_scalar(old, 1.0 - blend), mul_scalar(normal, blend));
                // The stored source direction can differ by f32 rounding.
                if length(direction) <= f64::from(f32::EPSILON) {
                    return Err(invalid(format!(
                        "transfer_normals blend cancels opposing normals on face {}, corner {corner}",
                        id.0
                    )));
                }
                normalize(direction)
                    .ok_or_else(|| invalid("transfer_normals produced an invalid blended normal"))?
            } else {
                normal
            };
            mesh.insert_corner_normal(id, corner, normal.map(|v| v as f32), ledger)?;
        }
    }
    Ok(mesh)
}

enum Projection {
    Sphere { center: Vec3D, radii: Vec3D },
    Surface(Vec<ProxyTriangle>),
}

struct ProxyTriangle {
    points: [Vec3D; 3],
    normals: [[f32; 3]; 3],
}

impl Projection {
    fn at(
        &self,
        point: Vec3D,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec3D, ModelError> {
        match self {
            Self::Sphere { center, radii } => {
                let delta = sub(point, *center);
                if length(delta) <= 1e-12 {
                    return Err(invalid(
                        "transfer_normals source point coincides with the sphere center",
                    ));
                }
                ellipsoid_normal(delta, *radii)
                    .ok_or_else(|| invalid("transfer_normals ellipsoid projection is non-finite"))
            }
            Self::Surface(triangles) => {
                ledger.charge_work(triangles.len())?;
                let mut best = None;
                for (i, triangle) in triangles.iter().enumerate() {
                    if i.is_multiple_of(256) {
                        control.check()?;
                    }
                    let (distance, weights) = closest_point(triangle.points, point);
                    // Triangles are visited in stable FaceId and local triangulation order.
                    if distance.is_finite()
                        && best.as_ref().is_none_or(|&(old, _, _)| distance < old)
                    {
                        best = Some((distance, weights, triangle));
                    }
                }
                let (_, weights, triangle) = best.ok_or_else(|| {
                    invalid("transfer_normals could not locate a finite point on the proxy")
                })?;
                let normal = triangle
                    .normals
                    .into_iter()
                    .zip(weights)
                    .fold([0.0; 3], |sum, (n, w)| {
                        add(sum, mul_scalar(n.map(f64::from), w))
                    });
                normalize(normal).ok_or_else(|| {
                    invalid("transfer_normals proxy corner normals cancel at the nearest point")
                })
            }
        }
    }
}

fn ellipsoid_normal(delta: Vec3D, radii: Vec3D) -> Option<Vec3D> {
    if !is_finite(delta) {
        return None;
    }
    let gradient = std::array::from_fn(|i| delta[i] / radii[i] / radii[i]);
    if is_finite(gradient) && gradient.into_iter().any(f64::is_normal) {
        return normalize(gradient);
    }
    // Compute relative magnitudes for extreme radii where the gradient itself
    // would overflow or underflow. Its normalized direction is still finite.
    let logs: Vec3D = std::array::from_fn(|i| delta[i].abs().ln() - 2.0 * radii[i].ln());
    let top = logs.into_iter().fold(f64::NEG_INFINITY, f64::max);
    normalize(std::array::from_fn(|i| {
        (logs[i] - top).exp().copysign(delta[i])
    }))
}

fn closest_point(points: [Vec3D; 3], point: Vec3D) -> (f64, [f64; 3]) {
    let [a, b, c] = points;
    let u = sub(b, a);
    let v = sub(c, a);
    let extent = u.into_iter().chain(v).map(f64::abs).fold(0.0, f64::max);
    let [u, v, p] = [u, v, sub(point, a)].map(|v| v.map(|lane| lane / extent));
    let area = cross(u, v);
    let axis = (0..3)
        .max_by(|&i, &j| area[i].abs().total_cmp(&area[j].abs()))
        .unwrap();
    if let Some(normal) = normalize(area) {
        let signed = dot(p, normal);
        let projected = sub(p, mul_scalar(normal, signed));
        let s = cross(projected, v)[axis] / area[axis];
        let t = cross(u, projected)[axis] / area[axis];
        if s >= 0.0 && t >= 0.0 && s + t <= 1.0 {
            return (signed.abs() * extent, [1.0 - s - t, s, t]);
        }
    }
    let mut best = (f64::INFINITY, [0.0; 3]);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let offset = sub(point, points[i]);
        let edge = sub(points[j], points[i]);
        let t =
            normalize(edge).map_or(0.0, |dir| (dot(offset, dir) / length(edge)).clamp(0.0, 1.0));
        let distance = length(sub(offset, mul_scalar(edge, t)));
        if distance < best.0 {
            let mut weights = [0.0; 3];
            weights[i] = 1.0 - t;
            weights[j] = t;
            best = (distance, weights);
        }
    }
    best
}
