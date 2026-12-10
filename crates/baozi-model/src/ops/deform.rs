//! Spatial deformation of a solid and its named attachment frames.

use super::slice::{check_slice_segments, slice_along_axis_with_control};
use super::{charge_mesh, charge_tags, invalid};
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, normalize, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::socket::{Aabb64, Socket, SocketFrame};
use crate::{ModelError, ModelLedger};
use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

/// A positive Cartesian axis in mesh space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Axis {
    /// The X axis.
    X,
    /// The Y axis.
    Y,
    /// The Z axis.
    Z,
}
impl Axis {
    pub(super) fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

/// A spatial mapping in the mesh's source bounds, measured from its transverse center.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum DeformKind {
    /// Wraps the longitudinal axis into a circular arc.
    Bend {
        /// Longitudinal axis.
        axis: Axis,
        /// Positive rotation axis, perpendicular to the longitudinal axis.
        bend_axis: Axis,
        /// Signed total rotation in degrees, strictly between -360 and 360.
        angle_deg: f64,
    },
    /// Rotates each cross section around the centerline, fixing the middle section.
    Twist {
        /// Longitudinal axis.
        axis: Axis,
        /// Signed end-to-end rotation in degrees.
        angle_deg: f64,
    },
    /// Scales the transverse coordinates in Cartesian order (skipping the longitudinal axis).
    Taper {
        /// Longitudinal axis.
        axis: Axis,
        /// Transverse scales at the minimum longitudinal coordinate.
        scale_start: [f64; 2],
        /// Transverse scales at the maximum longitudinal coordinate.
        scale_end: [f64; 2],
    },
    /// Bends symmetrically around the longitudinal midpoint, keeping the center
    /// cross-section fixed while rotating the ends by `±angle_deg / 2`.
    #[serde(rename = "bend_centered")]
    BendCentered {
        /// Longitudinal axis.
        axis: Axis,
        /// Positive rotation axis, perpendicular to the longitudinal axis.
        bend_axis: Axis,
        /// Signed total rotation in degrees, strictly between -360 and 360.
        angle_deg: f64,
    },
}

struct Mapping {
    kind: DeformKind,
    axis: Axis,
    origin: Vec3D,
    start: f64,
    span: f64,
}

pub(super) struct Sample {
    pub(super) point: Vec3D,
    pub(super) columns: [Vec3D; 3],
}
impl Sample {
    fn tangent(&self, v: Vec3D) -> Vec3D {
        std::array::from_fn(|i| {
            self.columns[0][i] * v[0] + self.columns[1][i] * v[1] + self.columns[2][i] * v[2]
        })
    }

    pub(super) fn normal(&self, normal: [f32; 3]) -> Result<[f32; 3], ModelError> {
        // The cofactor matrix is det(J) J^-T. The mappings have positive
        // determinants at accepted samples, so normalization removes that factor.
        let [a, b, c] = self.columns;
        let [x, y, z] = normal.map(f64::from);
        let direction = add(
            add(mul_scalar(cross(b, c), x), mul_scalar(cross(c, a), y)),
            mul_scalar(cross(a, b), z),
        );
        normalize(direction)
            .map(|n| n.map(|v| v as f32))
            .ok_or_else(|| invalid("deformation produced an invalid transformed corner normal"))
    }

    pub(super) fn socket(&self, socket: &Socket) -> Result<Socket, ModelError> {
        let frame = SocketFrame::new(
            self.point,
            self.tangent(socket.up),
            self.tangent(socket.forward),
        )
        .map_err(|err| err.at_node(&socket.name))?;
        Ok(frame.to_socket(socket.name.clone()))
    }
}
pub(super) const UNIT: [Vec3D; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
impl Mapping {
    fn new(bounds: Aabb64, kind: DeformKind) -> Result<Self, ModelError> {
        let axis = match kind {
            DeformKind::Bend {
                axis,
                bend_axis,
                angle_deg,
            }
            | DeformKind::BendCentered {
                axis,
                bend_axis,
                angle_deg,
            } => {
                if axis == bend_axis || !angle_deg.is_finite() || angle_deg.abs() >= 360. {
                    return Err(invalid(
                        "bend requires distinct axes and an absolute angle below 360 degrees",
                    ));
                }
                axis
            }
            DeformKind::Twist { axis, angle_deg } => {
                if !angle_deg.is_finite() {
                    return Err(invalid("twist requires a finite angle"));
                }
                axis
            }
            DeformKind::Taper {
                axis,
                scale_start,
                scale_end,
            } => {
                if !scale_start
                    .into_iter()
                    .chain(scale_end)
                    .all(|s| s.is_finite() && s > 1e-4)
                {
                    return Err(invalid("taper scales must be finite and greater than 1e-4"));
                }
                axis
            }
        };
        let a = axis.index();
        let span = bounds.max[a] - bounds.min[a];
        if !is_finite(bounds.min)
            || !is_finite(bounds.max)
            || (0..3).any(|i| bounds.min[i] > bounds.max[i])
            || !span.is_finite()
            || span <= 0.0
        {
            return Err(invalid(
                "deform requires ordered finite bounds and positive axial span",
            ));
        }
        let mut origin = std::array::from_fn(|i| bounds.min[i].midpoint(bounds.max[i]));
        if !matches!(kind, DeformKind::BendCentered { .. }) {
            origin[a] = bounds.min[a];
        }
        Ok(Self {
            kind,
            axis,
            origin,
            start: bounds.min[a],
            span,
        })
    }
    fn identity(&self) -> bool {
        match self.kind {
            DeformKind::Bend { angle_deg, .. }
            | DeformKind::BendCentered { angle_deg, .. }
            | DeformKind::Twist { angle_deg, .. } => angle_deg == 0.,
            DeformKind::Taper {
                scale_start,
                scale_end,
                ..
            } => scale_start == [1.; 2] && scale_end == [1.; 2],
        }
    }
    fn check_resolution(&self, extent: f64) -> Result<(), ModelError> {
        let (angle, limit) = match self.kind {
            DeformKind::Bend { angle_deg, .. } | DeformKind::BendCentered { angle_deg, .. } => {
                (angle_deg.abs(), 45.)
            }
            DeformKind::Twist { angle_deg, .. } => (angle_deg.abs(), 30.),
            _ => return Ok(()),
        };
        if angle * (extent / self.span) > limit * (1. + 1e-12) {
            return Err(invalid(format!(
                "angular span exceeds {limit} degrees; use at least {} uniform segments",
                (angle / limit).ceil()
            )));
        }
        Ok(())
    }
    fn sample(&self, point: Vec3D) -> Result<Sample, ModelError> {
        let a = self.axis.index();
        // The domain always starts at the source minimum, regardless of the bend anchor.
        let t = (point[a] - self.start) / self.span;
        if !(0.0..=1.0).contains(&t) || !is_finite(point) {
            return Err(invalid("point lies outside the longitudinal deform domain"));
        }
        let mut columns = UNIT;
        if self.identity() {
            return Ok(Sample { point, columns });
        }
        let r = sub(point, self.origin);
        let mut out = point;
        match self.kind {
            DeformKind::Bend {
                bend_axis,
                angle_deg,
                ..
            }
            | DeformKind::BendCentered {
                bend_axis,
                angle_deg,
                ..
            } => {
                let e = UNIT[a];
                let b = UNIT[bend_axis.index()];
                let q = cross(b, e);
                let u = dot(q, r);
                let theta = angle_deg.to_radians();
                let k = theta / self.span;
                let scale = 1. - k * u;
                if scale <= 1e-4 {
                    return Err(invalid("bend radius collapses the local Jacobian"));
                }
                let s = r[a];
                let angle = theta * (s / self.span);
                let (sin, cos) = angle.sin_cos();
                // Evaluate sin(angle)/k and (1 - cos(angle))/k as s times
                // stable ratios, including the limit at the fixed section.
                let (sinc, rise) = if angle.abs() < 1e-6 {
                    let square = angle * angle;
                    (1. - square / 6., (s * angle) * (0.5 - square / 24.))
                } else {
                    (sin / angle, s * (2. * (angle * 0.5).sin().powi(2) / angle))
                };
                let tangent = add(mul_scalar(e, cos), mul_scalar(q, sin));
                let transverse = add(mul_scalar(e, -sin), mul_scalar(q, cos));
                columns = std::array::from_fn(|i| {
                    add(
                        add(
                            mul_scalar(tangent, scale * e[i]),
                            mul_scalar(transverse, q[i]),
                        ),
                        mul_scalar(b, b[i]),
                    )
                });
                if s != 0. || matches!(self.kind, DeformKind::Bend { .. }) {
                    out = add(
                        self.origin,
                        add(
                            add(
                                mul_scalar(e, scale * s * sinc),
                                mul_scalar(q, rise + u * cos),
                            ),
                            mul_scalar(b, dot(b, r)),
                        ),
                    );
                }
            }
            DeformKind::Twist { angle_deg, .. } => {
                let i = (a + 1) % 3;
                let j = (a + 2) % 3;
                let theta = angle_deg.to_radians();
                let (sin, cos) = ((t - 0.5) * theta).sin_cos();
                let x = r[i] * cos - r[j] * sin;
                let y = r[i] * sin + r[j] * cos;
                out[i] = self.origin[i] + x;
                out[j] = self.origin[j] + y;
                columns[i][i] = cos;
                columns[i][j] = sin;
                columns[j][i] = -sin;
                columns[j][j] = cos;
                columns[a][i] = -y * (theta / self.span);
                columns[a][j] = x * (theta / self.span);
            }
            DeformKind::Taper {
                scale_start,
                scale_end,
                ..
            } => {
                for (i, (start, end)) in (0..3)
                    .filter(|&i| i != a)
                    .zip(scale_start.into_iter().zip(scale_end))
                {
                    let scale = (1. - t) * start + t * end;
                    out[i] = self.origin[i] + scale * r[i];
                    columns[i][i] = scale;
                    columns[a][i] = r[i] * ((end - start) / self.span);
                }
            }
        }
        if !is_finite(out) || !columns.into_iter().all(is_finite) {
            return Err(invalid("deform map or Jacobian overflowed"));
        }
        Ok(Sample {
            point: out,
            columns,
        })
    }
}

/// Deforms a solid, optionally inserting uniform slabs before mapping its vertices.
/// Preserves face-local UVs and the source triangulation of each mapped logical face.
pub fn make_deform(
    source: &PolyMesh,
    deform: DeformKind,
    segments: Option<u32>,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    make_deform_with_control(
        source,
        deform,
        segments,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

pub(crate) fn make_deform_with_control(
    source: &PolyMesh,
    deform: DeformKind,
    segments: Option<u32>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    let map = Mapping::new(
        source
            .aabb()
            .ok_or_else(|| invalid("empty or non-finite mesh"))?,
        deform,
    )?;
    let identity = map.identity();
    let mut mesh = if let Some(n) = segments.filter(|_| !identity) {
        slice_along_axis_with_control(source, map.axis, n, ledger, control)?
    } else {
        if let Some(n) = segments {
            check_slice_segments(n, ledger)?;
        }
        source.validate_surface_mesh_with_control(ledger, control)?;
        clone_mesh(source, ledger, control)?
    };
    control.check()?;
    if identity {
        return Ok(mesh);
    }
    ledger.charge_buffer(mesh.positions.len(), size_of::<Vec3D>())?;
    let mut positions = Vec::with_capacity(mesh.positions.len());
    for &p in &mesh.positions {
        control.check()?;
        positions.push(map.sample(p)?.point);
    }
    if mesh.has_corner_normals() {
        // The source coordinates stay available until all positions and normals
        // have been mapped. Clipping inserts vertices in source coordinates.
        let old_positions = std::mem::take(&mut mesh.positions);
        mesh.map_corner_normals(ledger, control, |vertex, normal| {
            map.sample(old_positions[vertex.0 as usize])?.normal(normal)
        })?;
        mesh.positions = old_positions;
    }
    let a = map.axis.index();
    for i in 0..mesh.faces.len() {
        control.check()?;
        let face = &mesh.faces[i];
        let id = FaceId(i as u32);
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in &face.corners {
            control.check()?;
            let s = mesh.positions[c.vertex.0 as usize][a];
            min = min.min(s);
            max = max.max(s);
        }
        map.check_resolution(max - min)?;
        let n = face.corners.len();
        ledger.charge_work(product(n, n)?)?;
        ledger.charge_buffer(n, 256)?;
        let triangles = mesh.triangulate_face_with_control(id, control)?;
        for &tri in &triangles {
            control.check()?;
            let indices = tri.map(|c| face.corners[c].vertex.0 as usize);
            let [p, q, r] = indices.map(|v| mesh.positions[v]);
            let [x, y, z] = indices.map(|v| positions[v]);
            let pq = sub(q, p);
            let pr = sub(r, p);
            let mut center = add(p, add(mul_scalar(pq, 1. / 3.), mul_scalar(pr, 1. / 3.)));
            center[a] = center[a].clamp(min, max);
            let sample = map.sample(center)?;
            let expected = normalize(cross(sample.tangent(pq), sample.tangent(pr)));
            let actual = normalize(cross(sub(y, x), sub(z, x)));
            if !expected.zip(actual).is_some_and(|(a, b)| dot(a, b) > 0.0) {
                return Err(invalid(format!("deform inverts a triangle of face {i}")));
            }
        }
        retain_surface(&mut mesh, id, triangles)?;
    }
    mesh.positions = positions;
    mesh.validate_surface_mesh_with_control(ledger, control)?;
    Ok(mesh)
}

pub(super) fn clone_mesh(
    source: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    charge_mesh(
        ledger,
        source.positions.len(),
        source.faces.len(),
        source.half_edges().len(),
    )?;
    charge_tags(source, ledger, control)?;
    for edges in [
        source.construction_edges(),
        source.hard_edges(),
        source.boolean_seam_edges(),
        source.triangulation_diagonals(),
    ] {
        ledger.charge_buffer(edges.len(), 64)?;
    }
    for face in &source.faces {
        control.check()?;
        ledger.charge_buffer(face.meta.tags.len(), 4)?;
    }
    source.charge_corner_normal_copy(ledger)?;
    Ok(source.clone())
}

pub(super) fn retain_surface(
    mesh: &mut PolyMesh,
    id: FaceId,
    triangles: Vec<[usize; 3]>,
) -> Result<(), ModelError> {
    let triangles = triangles
        .into_iter()
        .map(|tri| tri.map(|v| v as u32))
        .collect();
    if mesh.requires_control_split(id) {
        mesh.set_face_tessellation(id, triangles)?;
    } else {
        mesh.set_render_tessellation(id, triangles)?;
    }
    let meta = &mut mesh.faces[id.0 as usize].meta;
    meta.uv_basis = None;
    meta.uv_metric_tangents = None;
    Ok(())
}

/// Maps socket origins and pushes their axes through the analytical Jacobian at each
/// origin. Gram–Schmidt preserves the transformed up direction and right-handedness.
pub fn deform_sockets(
    sockets: &[Socket],
    source_bounds: Aabb64,
    deform: DeformKind,
) -> Result<Vec<Socket>, ModelError> {
    deform_sockets_with_control(sockets, source_bounds, deform, CsgControl::default())
}

pub(crate) fn deform_sockets_with_control(
    sockets: &[Socket],
    source_bounds: Aabb64,
    deform: DeformKind,
    control: CsgControl<'_>,
) -> Result<Vec<Socket>, ModelError> {
    control.check()?;
    let map = Mapping::new(source_bounds, deform)?;
    sockets
        .iter()
        .map(|socket| {
            control.check()?;
            let sample = map
                .sample(socket.origin)
                .map_err(|err| err.at_node(&socket.name))?;
            sample.socket(socket)
        })
        .collect()
}
