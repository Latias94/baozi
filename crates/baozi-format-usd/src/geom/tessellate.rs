use std::f64::consts::{FRAC_PI_2, PI, TAU};

use baozi_core::{
    AttributeDomain, Positions, Primitive, TexcoordChannel, TexcoordValues, TopologyKind,
    TypedAttribute,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};
use glam::{DVec2, DVec3};

use crate::{invalid, mesh::owned_name};

const RADIAL_SEGMENTS: usize = 32;
const LATITUDE_SEGMENTS: usize = 16;

#[derive(Clone, Copy)]
pub(super) enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    fn rotate_from_z(self, value: DVec3) -> [f32; 3] {
        let [x, y, z] = value.as_vec3().to_array();
        match self {
            Self::X => [z, x, y],
            Self::Y => [y, z, x],
            Self::Z => [x, y, z],
        }
    }
}

pub(super) enum Surface {
    Cube(f64),
    Sphere(f64),
    Cylinder { height: f64, bottom: f64, top: f64 },
    Capsule { height: f64, bottom: f64, top: f64 },
}

impl Surface {
    pub(super) fn tessellate(
        self,
        axis: Axis,
        reverse_winding: bool,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Primitive, ImportError> {
        let settings = Settings {
            axis,
            reverse_winding,
        };
        let builder = match self {
            Self::Cube(size) => cube(size, settings, budget, ctx)?,
            Self::Sphere(radius) => sphere(radius, settings, budget, ctx)?,
            Self::Cylinder {
                height,
                bottom,
                top,
            } => {
                let normal = DVec2::new(height, bottom - top).normalize();
                let rings = [
                    Ring::new(bottom, -height * 0.5, normal),
                    Ring::new(top, height * 0.5, normal),
                ];
                revolve(&rings, true, settings, budget, ctx)?
            }
            Self::Capsule {
                height: 0.0,
                bottom,
                ..
            } => sphere(bottom, settings, budget, ctx)?,
            Self::Capsule {
                height,
                bottom,
                top,
            } => capsule(height, bottom, top, settings, budget, ctx)?,
        };
        builder.finish(budget)
    }
}

#[derive(Clone, Copy)]
struct Settings {
    axis: Axis,
    reverse_winding: bool,
}

struct Builder {
    settings: Settings,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Builder {
    fn new(
        vertices: usize,
        indices: usize,
        settings: Settings,
        budget: &DecodeBudget,
    ) -> Result<Self, ImportError> {
        budget.count_geometry(vertices, indices)?;
        Ok(Self {
            settings,
            positions: budget.array(vertices, "OpenUSD implicit positions")?,
            normals: budget.array(vertices, "OpenUSD implicit normals")?,
            uvs: budget.array(vertices, "OpenUSD implicit texture coordinates")?,
            indices: budget.array(indices, "OpenUSD implicit indices")?,
        })
    }

    fn base(&self) -> u32 {
        // Only the fixed profile and radial segment counts feed this builder.
        self.positions.len() as u32
    }

    fn vertex(&mut self, position: DVec3, normal: DVec3, uv: [f32; 2]) {
        self.positions
            .push(self.settings.axis.rotate_from_z(position));
        self.normals.push(self.settings.axis.rotate_from_z(normal));
        self.uvs.push(uv);
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        let (b, c) = if self.settings.reverse_winding {
            (c, b)
        } else {
            (b, c)
        };
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.triangle(a, b, c);
        self.triangle(a, c, d);
    }

    fn finish(self, budget: &DecodeBudget) -> Result<Primitive, ImportError> {
        let mut texcoords = budget.array(1, "OpenUSD texture coordinate channels")?;
        let mut channel =
            TexcoordChannel::new(AttributeDomain::Vertex, TexcoordValues::Vec2(self.uvs));
        channel.name = Some(owned_name("st", budget)?);
        texcoords.push(channel);
        let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(self.positions));
        primitive.indices = Some(self.indices);
        primitive.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, self.normals));
        primitive.texcoords = texcoords;
        Ok(primitive)
    }
}

fn cube(
    size: f64,
    settings: Settings,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Builder, ImportError> {
    let mut builder = Builder::new(24, 36, settings, budget)?;
    let half = size * 0.5;
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    for (normal, u, v) in [
        (x, y, z),
        (-x, -y, z),
        (y, z, x),
        (-y, -z, x),
        (z, x, y),
        (-z, -x, y),
    ] {
        ctx.check_cancelled()?;
        let base = builder.base();
        for (corner_u, corner_v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            let position =
                half * (normal + u * (2.0 * corner_u - 1.0) + v * (2.0 * corner_v - 1.0));
            builder.vertex(position, normal, [corner_u as f32, corner_v as f32]);
        }
        builder.quad(base, base + 1, base + 2, base + 3);
    }
    Ok(builder)
}

#[derive(Clone, Copy)]
struct Ring {
    radius: f64,
    z: f64,
    // Components in the radial and axial directions.
    normal: DVec2,
}

impl Ring {
    fn new(radius: f64, z: f64, normal: DVec2) -> Self {
        Self { radius, z, normal }
    }

    fn sphere(radius: f64, center: f64, latitude: f64) -> Self {
        let (sin, cos) = latitude.sin_cos();
        Self::new(radius * cos, center + radius * sin, DVec2::new(cos, sin))
    }

    fn is_pole(self) -> bool {
        self.radius == 0.0
    }

    fn vertices(self) -> usize {
        RADIAL_SEGMENTS + usize::from(!self.is_pole())
    }
}

fn sphere(
    radius: f64,
    settings: Settings,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Builder, ImportError> {
    let rings: [Ring; LATITUDE_SEGMENTS + 1] = std::array::from_fn(|row| match row {
        0 => Ring::new(0.0, -radius, -DVec2::Y),
        LATITUDE_SEGMENTS => Ring::new(0.0, radius, DVec2::Y),
        _ => Ring::sphere(
            radius,
            0.0,
            PI * row as f64 / LATITUDE_SEGMENTS as f64 - FRAC_PI_2,
        ),
    });
    revolve(&rings, false, settings, budget, ctx)
}

fn capsule(
    height: f64,
    bottom: f64,
    top: f64,
    settings: Settings,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Builder, ImportError> {
    let half = height * 0.5;
    let slope = (bottom - top) / height;
    let latitude = slope.atan();
    let normal = DVec2::new(1.0, slope).normalize();
    // OpenUSD GeomUtilCapsuleMeshGenerator fits each sphere to the authored
    // collar. Its center shifts by -slope * radius and its normal at the
    // contact ring is the same as the connecting frustum's normal.
    let bottom_shift = slope * bottom;
    let top_shift = slope * top;
    let bottom_center = -half - bottom_shift;
    let top_center = half - top_shift;
    let bottom_radius = bottom.hypot(bottom_shift);
    let top_radius = top.hypot(top_shift);
    let root = 1.0_f64.hypot(slope);
    // Avoid catastrophic cancellation when |slope| >> 1 makes center and radius nearly equal.
    let bottom_sagitta = if slope <= 0.0 {
        bottom / (root - slope)
    } else {
        bottom * (root + slope)
    };
    let top_sagitta = if slope >= 0.0 {
        top / (root + slope)
    } else {
        top * (root - slope)
    };
    let low = -half - bottom_sagitta;
    let high = half + top_sagitta;
    let limit = f64::from(f32::MAX);
    if !(low.abs() <= limit && high.abs() <= limit && bottom_radius <= limit && top_radius <= limit)
    {
        return Err(invalid("capsule extent exceeds finite f32 coordinates"));
    }

    let bottom_steps = ((FRAC_PI_2 + latitude) * LATITUDE_SEGMENTS as f64 / PI)
        .round()
        .clamp(1.0, (LATITUDE_SEGMENTS - 1) as f64) as usize;
    let top_steps = LATITUDE_SEGMENTS - bottom_steps;
    let rings: [Ring; LATITUDE_SEGMENTS + 2] = std::array::from_fn(|row| {
        if row == 0 {
            Ring::new(0.0, low, -DVec2::Y)
        } else if row == bottom_steps {
            Ring::new(bottom, -half, normal)
        } else if row == bottom_steps + 1 {
            Ring::new(top, half, normal)
        } else if row == LATITUDE_SEGMENTS + 1 {
            Ring::new(0.0, high, DVec2::Y)
        } else if row < bottom_steps {
            let fraction = row as f64 / bottom_steps as f64;
            let angle = -FRAC_PI_2 + (latitude + FRAC_PI_2) * fraction;
            Ring::sphere(bottom_radius, bottom_center, angle)
        } else {
            let fraction = (row - bottom_steps - 1) as f64 / top_steps as f64;
            let angle = latitude + (FRAC_PI_2 - latitude) * fraction;
            Ring::sphere(top_radius, top_center, angle)
        }
    });
    let first = if bottom == 0.0 { bottom_steps } else { 0 };
    let end = if top == 0.0 {
        bottom_steps + 2
    } else {
        rings.len()
    };
    revolve(&rings[first..end], false, settings, budget, ctx)
}

fn revolve(
    rings: &[Ring],
    planar_caps: bool,
    settings: Settings,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Builder, ImportError> {
    ctx.check_cancelled()?;
    let ends = [rings[0], rings[rings.len() - 1]];
    let cap_count = ends
        .iter()
        .filter(|ring| planar_caps && !ring.is_pole())
        .count();
    let vertices =
        rings.iter().map(|ring| ring.vertices()).sum::<usize>() + cap_count * (RADIAL_SEGMENTS + 1);
    let band_triangles = rings
        .windows(2)
        .map(|pair| {
            if pair.iter().any(|ring| ring.is_pole()) {
                1
            } else {
                2
            }
        })
        .sum::<usize>();
    let indices = (band_triangles + cap_count) * RADIAL_SEGMENTS * 3;
    let mut builder = Builder::new(vertices, indices, settings, budget)?;

    let arc: [DVec2; RADIAL_SEGMENTS] = std::array::from_fn(|step| radial(step as f64));
    let mut previous = None;
    for (row, &ring) in rings.iter().enumerate() {
        ctx.check_cancelled()?;
        let v = row as f32 / (rings.len() - 1) as f32;
        let base = builder.base();
        for step in 0..ring.vertices() {
            // Duplicate the U seam and give each triangle at a pole its own
            // midpoint U, including when the pole is the tip of a cone.
            let (direction, longitude) = if ring.is_pole() {
                (radial(step as f64 + 0.5), step as f32 + 0.5)
            } else {
                (arc[step % RADIAL_SEGMENTS], step as f32)
            };
            builder.vertex(
                (direction * ring.radius).extend(ring.z),
                (direction * ring.normal.x).extend(ring.normal.y),
                [longitude / RADIAL_SEGMENTS as f32, v],
            );
        }
        if let Some((lower, lower_pole)) = previous {
            for step in 0..RADIAL_SEGMENTS as u32 {
                let a = lower + step;
                let b = base + step;
                match (lower_pole, ring.is_pole()) {
                    (true, _) => builder.triangle(a, b + 1, b),
                    (false, true) => builder.triangle(a, a + 1, b),
                    (false, false) => builder.quad(a, a + 1, b + 1, b),
                }
            }
        }
        previous = Some((base, ring.is_pole()));
    }
    for (ring, sign) in ends.into_iter().zip([-1.0, 1.0]) {
        if planar_caps && !ring.is_pole() {
            ctx.check_cancelled()?;
            cap(&mut builder, &arc, ring, sign);
        }
    }
    debug_assert_eq!(builder.positions.len(), vertices);
    debug_assert_eq!(builder.indices.len(), indices);
    Ok(builder)
}

fn radial(step: f64) -> DVec2 {
    let (sin, cos) = (step * TAU / RADIAL_SEGMENTS as f64).sin_cos();
    DVec2::new(cos, sin)
}

fn cap(builder: &mut Builder, arc: &[DVec2; RADIAL_SEGMENTS], ring: Ring, sign: f64) {
    let center = builder.base();
    let normal = DVec3::Z * sign;
    builder.vertex(DVec3::Z * ring.z, normal, [0.5, 0.5]);
    for &direction in arc {
        let uv = [
            (0.5 + 0.5 * direction.x) as f32,
            (0.5 + 0.5 * sign * direction.y) as f32,
        ];
        builder.vertex((direction * ring.radius).extend(ring.z), normal, uv);
    }
    let segments = RADIAL_SEGMENTS as u32;
    for step in 0..segments {
        let a = center + 1 + step;
        let b = center + 1 + (step + 1) % segments;
        if sign > 0.0 {
            builder.triangle(center, a, b);
        } else {
            builder.triangle(center, b, a);
        }
    }
}
