use std::f64::consts::{FRAC_PI_2, TAU};

use baozi_core::{
    AttributeDomain, Primitive, TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;

const CHECK_INTERVAL: u32 = 256;
const UP: [f32; 3] = [0.0, 0.0, 1.0];
const DOWN: [f32; 3] = [0.0, 0.0, -1.0];
const QUAD_UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    Box {
        half_extents: [f32; 3],
    },
    Sphere {
        radius: f32,
    },
    Cylinder {
        radius: f32,
        half_length: f32,
    },
    Capsule {
        radius: f32,
        half_length: f32,
    },
    #[cfg(any(feature = "mjcf", test))]
    Ellipsoid {
        radii: [f32; 3],
    },
    #[cfg(any(feature = "mjcf", test))]
    Plane {
        half_extents: [f32; 2],
    },
}

impl Shape {
    pub(crate) fn counts(self, segments: u32) -> Result<(usize, usize), ImportError> {
        let rings = match self {
            Self::Box { half_extents } => {
                positive(half_extents, "box half extents")?;
                return Ok((8, 36));
            }
            #[cfg(any(feature = "mjcf", test))]
            Self::Plane { half_extents } => {
                positive(half_extents, "plane half extents")?;
                return Ok((4, 6));
            }
            Self::Sphere { radius } => {
                positive([radius], "sphere radius")?;
                rounded_rings(segments, 0.0)
            }
            Self::Cylinder {
                radius,
                half_length,
            } => {
                positive([radius, half_length], "cylinder radius and half length")?;
                2
            }
            Self::Capsule {
                radius,
                half_length,
            } => {
                positive([radius], "capsule radius")?;
                if !half_length.is_finite() || half_length < 0.0 {
                    return Err(invalid(
                        "capsule half length must be finite and nonnegative",
                    ));
                }
                if f64::from(radius) + f64::from(half_length) > f64::from(f32::MAX) {
                    return Err(invalid("capsule extent exceeds finite f32 coordinates"));
                }
                rounded_rings(segments, half_length)
            }
            #[cfg(any(feature = "mjcf", test))]
            Self::Ellipsoid { radii } => {
                positive(radii, "ellipsoid radii")?;
                rounded_rings(segments, 0.0)
            }
        };
        if segments < 3 {
            return Err(invalid("round primitives require at least three segments"));
        }
        // Two poles or cap centers, one full ring per row, and two triangles
        // per segment per ring after the two fans are included.
        let ring_vertices = (segments as usize)
            .checked_mul(rings as usize)
            .ok_or_else(|| invalid("primitive ring vertex count overflows usize"))?;
        let vertices = ring_vertices
            .checked_add(2)
            .ok_or_else(|| invalid("primitive vertex count overflows usize"))?;
        u32::try_from(vertices - 1)
            .map_err(|_| invalid("primitive vertex count exceeds the u32 index range"))?;
        let indices = ring_vertices
            .checked_mul(6)
            .ok_or_else(|| invalid("primitive index count overflows usize"))?;
        Ok((vertices, indices))
    }

    pub(crate) fn build(
        self,
        segments: u32,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Primitive, ImportError> {
        ctx.check_cancelled()?;
        // The parent admits counts cumulatively before allocating any geometry.
        let (vertices, indices) = self.counts(segments)?;
        let normal_domain = match self {
            Self::Box { .. } | Self::Cylinder { .. } => AttributeDomain::Corner,
            _ => AttributeDomain::Vertex,
        };
        let mut mesh = MeshBuilder::new(vertices, indices, normal_domain, budget)?;
        match self {
            Self::Box { half_extents } => box_mesh(&mut mesh, half_extents),
            Self::Sphere { radius } => rounded(&mut mesh, [radius; 3], 0.0, segments, ctx)?,
            Self::Cylinder {
                radius,
                half_length,
            } => cylinder(&mut mesh, radius, half_length, segments, ctx)?,
            Self::Capsule {
                radius,
                half_length,
            } => rounded(&mut mesh, [radius; 3], half_length, segments, ctx)?,
            #[cfg(any(feature = "mjcf", test))]
            Self::Ellipsoid { radii } => rounded(&mut mesh, radii, 0.0, segments, ctx)?,
            #[cfg(any(feature = "mjcf", test))]
            Self::Plane { half_extents } => plane(&mut mesh, half_extents),
        }
        debug_assert_eq!(mesh.positions.len(), vertices);
        debug_assert_eq!(mesh.indices.len(), indices);
        debug_assert_eq!(mesh.texcoords.len(), indices);
        debug_assert_eq!(mesh.normals.values.len(), mesh.normal_count());
        ctx.check_cancelled()?;
        mesh.finish(budget)
    }
}

fn positive<const N: usize>(values: [f32; N], name: &str) -> Result<(), ImportError> {
    if values
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
    {
        Ok(())
    } else {
        Err(invalid(format_args!("{name} must be finite and positive")))
    }
}

fn rounded_rings(segments: u32, half_length: f32) -> u32 {
    // Each hemisphere includes an equator. A sphere shares that ring.
    (2 * segments.div_ceil(4)).saturating_sub(u32::from(half_length == 0.0))
}

struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    normals: TypedAttribute<[f32; 3]>,
    texcoords: Vec<[f32; 2]>,
}

impl MeshBuilder {
    fn new(
        vertices: usize,
        corners: usize,
        normal_domain: AttributeDomain,
        budget: &DecodeBudget,
    ) -> Result<Self, ImportError> {
        let normal_count = if normal_domain == AttributeDomain::Vertex {
            vertices
        } else {
            corners
        };
        let positions = budget.array(vertices, "robotics primitive positions")?;
        let indices = budget.array(corners, "robotics primitive indices")?;
        let normals = budget.array(normal_count, "robotics primitive normals")?;
        let texcoords = budget.array(corners, "robotics primitive texture coordinates")?;
        Ok(Self {
            positions,
            indices,
            normals: TypedAttribute::new(normal_domain, normals),
            texcoords,
        })
    }

    fn normal_count(&self) -> usize {
        if self.normals.domain == AttributeDomain::Vertex {
            self.positions.len()
        } else {
            self.indices.len()
        }
    }

    fn faces<const N: usize>(&mut self, indices: [u32; N], uvs: [[f32; 2]; N]) {
        self.indices.extend_from_slice(&indices);
        self.texcoords.extend_from_slice(&uvs);
    }

    fn convex_faces<const N: usize>(
        &mut self,
        indices: [u32; N],
        uvs: [[f32; 2]; N],
    ) -> Result<(), ImportError> {
        for &triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| self.positions[index as usize].map(f64::from));
            let [ux, uy, uz] = std::array::from_fn(|i| b[i] - a[i]);
            let [vx, vy, vz] = std::array::from_fn(|i| c[i] - a[i]);
            let area = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
            let signed_volume = area.into_iter().zip(a).map(|(n, p)| n * p).sum::<f64>();
            // An outward face and the origin enclose positive signed volume.
            // Rounding can collapse the face or fold it inward.
            if signed_volume <= 0.0 {
                return Err(invalid(
                    "primitive dimensions and resolution collapse or fold a triangle in f32",
                ));
            }
        }
        self.faces(indices, uvs);
        Ok(())
    }

    fn finish(self, budget: &DecodeBudget) -> Result<Primitive, ImportError> {
        let mut primitive = Primitive::new(TopologyKind::Triangles, self.positions.into());
        primitive.indices = Some(self.indices);
        primitive.normals = Some(self.normals);
        primitive.texcoords = budget.array(1, "robotics primitive texture coordinate channel")?;
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(self.texcoords),
        ));
        Ok(primitive)
    }
}

fn quad<T: Copy>([a, b, c, d]: [T; 4]) -> [T; 6] {
    [a, b, c, a, c, d]
}

fn box_mesh(mesh: &mut MeshBuilder, [x, y, z]: [f32; 3]) {
    mesh.positions.extend_from_slice(&[
        [-x, -y, -z],
        [x, -y, -z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
    ]);
    for (indices, normal) in [
        ([0, 3, 2, 1], DOWN),
        ([4, 5, 6, 7], UP),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([1, 2, 6, 5], [1.0, 0.0, 0.0]),
        ([2, 3, 7, 6], [0.0, 1.0, 0.0]),
        ([3, 0, 4, 7], [-1.0, 0.0, 0.0]),
    ] {
        mesh.faces(quad(indices), quad(QUAD_UVS));
        mesh.normals.values.extend_from_slice(&[normal; 6]);
    }
}

#[cfg(any(feature = "mjcf", test))]
fn plane(mesh: &mut MeshBuilder, [x, y]: [f32; 2]) {
    mesh.positions
        .extend_from_slice(&[[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]]);
    mesh.normals.values.extend_from_slice(&[UP; 4]);
    mesh.faces(quad([0, 1, 2, 3]), quad(QUAD_UVS));
}

fn radial(step: u32, segments: u32) -> [f64; 2] {
    let (sin, cos) = (TAU * f64::from(step) / f64::from(segments)).sin_cos();
    [cos, sin]
}

fn cylinder(
    mesh: &mut MeshBuilder,
    radius: f32,
    half_length: f32,
    segments: u32,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    mesh.positions
        .extend_from_slice(&[[0.0, 0.0, -half_length], [0.0, 0.0, half_length]]);
    for step in 0..segments {
        if step.is_multiple_of(CHECK_INTERVAL) {
            ctx.check_cancelled()?;
        }
        let [x, y] = radial(step, segments).map(|value| (value * f64::from(radius)) as f32);
        mesh.positions
            .extend_from_slice(&[[x, y, -half_length], [x, y, half_length]]);
    }

    let mut direction = [1.0, 0.0];
    for step in 0..segments {
        if step.is_multiple_of(CHECK_INTERVAL) {
            ctx.check_cancelled()?;
        }
        let next = (step + 1) % segments;
        let next_direction = radial(next, segments);
        let a = 2 + 2 * step;
        let b = 2 + 2 * next;
        let u0 = step as f32 / segments as f32;
        let u1 = (step + 1) as f32 / segments as f32;
        mesh.convex_faces(
            quad([a, b, b + 1, a + 1]),
            quad([[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]]),
        )?;
        let [x, y] = direction;
        let [nx, ny] = next_direction;
        let na = [x as f32, y as f32, 0.0];
        let nb = [nx as f32, ny as f32, 0.0];
        mesh.normals
            .values
            .extend_from_slice(&quad([na, nb, nb, na]));

        let cap_uv = |x, y| [(0.5 + 0.5 * x) as f32, (0.5 + 0.5 * y) as f32];
        mesh.convex_faces([0, b, a], [[0.5, 0.5], cap_uv(nx, -ny), cap_uv(x, -y)])?;
        mesh.convex_faces(
            [1, a + 1, b + 1],
            [[0.5, 0.5], cap_uv(x, y), cap_uv(nx, ny)],
        )?;
        mesh.normals.values.extend_from_slice(&[DOWN; 3]);
        mesh.normals.values.extend_from_slice(&[UP; 3]);
        direction = next_direction;
    }
    Ok(())
}

fn rounded(
    mesh: &mut MeshBuilder,
    radii: [f32; 3],
    half_length: f32,
    segments: u32,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let rings = rounded_rings(segments, half_length);
    let steps = segments.div_ceil(4);
    let half = f64::from(half_length);
    let [rx, ry, rz] = radii.map(f64::from);
    let extent = (rz + half) as f32;
    mesh.positions.push([0.0, 0.0, -extent]);
    mesh.normals.values.push(DOWN);
    for row in 0..rings {
        let (offset, latitude_step) = if row < steps {
            (-half, f64::from(row + 1) - f64::from(steps))
        } else {
            (half, f64::from(row - steps + u32::from(half_length == 0.0)))
        };
        let (axial, radial_scale) = (FRAC_PI_2 * latitude_step / f64::from(steps)).sin_cos();
        let z = (offset + axial * rz) as f32;
        for step in 0..segments {
            if step.is_multiple_of(CHECK_INTERVAL) {
                ctx.check_cancelled()?;
            }
            let [x, y] = radial(step, segments).map(|value| value * radial_scale);
            mesh.positions.push([(x * rx) as f32, (y * ry) as f32, z]);

            let gradient = [x / rx, y / ry, axial / rz];
            let length = gradient
                .into_iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            mesh.normals
                .values
                .push(gradient.map(|value| (value / length) as f32));
        }
    }
    let top = mesh.positions.len() as u32;
    mesh.positions.push([0.0, 0.0, extent]);
    mesh.normals.values.push(UP);
    rounded_faces(mesh, segments, rings, top, ctx)
}

fn rounded_faces(
    mesh: &mut MeshBuilder,
    segments: u32,
    rings: u32,
    top: u32,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let v_scale = 1.0 / (rings + 1) as f32;
    for step in 0..segments {
        ctx.check_cancelled()?;
        let u0 = step as f32 / segments as f32;
        let u1 = (step + 1) as f32 / segments as f32;
        let pole_u = (u0 + u1) * 0.5;
        let mut a = 1 + step;
        let mut b = 1 + (step + 1) % segments;
        let mut v0 = v_scale;
        mesh.convex_faces([0, b, a], [[pole_u, 0.0], [u1, v0], [u0, v0]])?;
        for row in 1..rings {
            if row.is_multiple_of(CHECK_INTERVAL) {
                ctx.check_cancelled()?;
            }
            let v1 = (row + 1) as f32 * v_scale;
            mesh.convex_faces(
                quad([a, b, b + segments, a + segments]),
                quad([[u0, v0], [u1, v0], [u1, v1], [u0, v1]]),
            )?;
            a += segments;
            b += segments;
            v0 = v1;
        }
        mesh.convex_faces([a, b, top], [[u0, v0], [u1, v0], [pole_u, 1.0]])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
