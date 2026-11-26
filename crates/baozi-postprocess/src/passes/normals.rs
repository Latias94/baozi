use baozi_core::{
    AttributeDomain, FrontFaceWinding, Primitive, Scene, TopologyKind, TypedAttribute,
};

use super::topology::{checked_vertex, checkpoint, finite_position, validate_topology};
use crate::{PassContext, PostProcessError, PostProcessPass};

pub(super) const FALLBACK_NORMAL: [f32; 3] = [0.0, 1.0, 0.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NormalMode {
    /// Generate one normal per face.
    Flat,
    /// Generate area-weighted corner normals across coincident positions.
    Smooth { max_angle_radians: f32 },
}

#[derive(Debug, Clone, Copy)]
pub struct GenerateNormals {
    pub mode: NormalMode,
    pub overwrite: bool,
}

impl GenerateNormals {
    pub const fn new(mode: NormalMode) -> Self {
        Self {
            mode,
            overwrite: false,
        }
    }
}

impl Default for GenerateNormals {
    fn default() -> Self {
        Self::new(NormalMode::Smooth {
            max_angle_radians: 80.0_f32.to_radians(),
        })
    }
}

impl PostProcessPass for GenerateNormals {
    fn name(&self) -> &'static str {
        "generate_normals"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let min_dot = match self.mode {
            NormalMode::Flat => None,
            NormalMode::Smooth { max_angle_radians } => {
                if !(0.0..=std::f32::consts::PI).contains(&max_angle_radians) {
                    return Err(PostProcessError::invalid(
                        "normal smoothing angle must be in [0, pi]",
                    ));
                }
                let angle = f64::from(max_angle_radians).min(std::f64::consts::PI);
                Some(angle.cos() - 4.0 * f64::EPSILON)
            }
        };
        let clockwise = scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise);
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            ctx.check_cancelled()?;
            if primitive.topology != TopologyKind::Triangles
                || (!self.overwrite && primitive.normals.is_some())
                || primitive.corner_count() == 0
            {
                continue;
            }
            let frame = PositionFrame::from_triangles(primitive, ctx)?;
            let mut areas = Vec::new();
            let mut values = Vec::new();
            let domain = if min_dot.is_some() {
                areas.try_reserve_exact(primitive.face_count())?;
                AttributeDomain::Corner
            } else {
                AttributeDomain::Face
            };
            values.try_reserve_exact(primitive.domain_len(domain))?;
            let mut degenerate = 0;
            for face in 0..primitive.face_count() {
                checkpoint(Some(ctx), face)?;
                let area = frame.face_area(primitive, face, clockwise);
                let direction = unit(area);
                let normal = direction.map_or(FALLBACK_NORMAL, to_f32);
                degenerate += usize::from(direction.is_none());
                if min_dot.is_some() {
                    values.extend([normal; 3]);
                    areas.push((area, direction));
                } else {
                    values.push(normal);
                }
            }
            let cancelled_sums = if let Some(min_dot) = min_dot {
                smooth(primitive, &areas, &mut values, min_dot, ctx)?
            } else {
                0
            };
            ctx.check_cancelled()?;
            primitive.normals = Some(TypedAttribute { domain, values });
            if degenerate > 0 || cancelled_sums > 0 {
                ctx.warn(self.name(), format!("used fallback normals for {degenerate} degenerate faces and {cancelled_sums} corners with cancelling contributions"));
            }
        }
        Ok(())
    }
}

type FaceArea = ([f64; 3], Option<[f64; 3]>);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct SmoothCorner {
    group: u32,
    position: [u64; 3],
    direction: [u64; 3],
    corner: usize,
}

fn smooth(
    primitive: &Primitive,
    areas: &[FaceArea],
    values: &mut [[f32; 3]],
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<usize, PostProcessError> {
    let groups = primitive.smoothing_groups.as_deref();
    if groups.is_some_and(|groups| groups.len() != areas.len()) {
        return Err(PostProcessError::invalid(
            "invalid triangle smoothing group count",
        ));
    }
    let mut corners = Vec::new();
    corners.try_reserve_exact(values.len())?;
    for (face, &(_, direction)) in areas.iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let group = groups.map_or(1, |groups| groups[face]);
        if let (Some(direction), 1..) = (direction, group) {
            for corner in 3 * face..3 * face + 3 {
                corners.push(SmoothCorner {
                    group,
                    position: vector_key(
                        primitive.positions.get_f64(primitive.vertex_index(corner)),
                    ),
                    direction: vector_key(direction),
                    corner,
                });
            }
        }
    }
    corners.sort_unstable();
    let mut directions = Vec::new();
    let mut cancelled_sums = 0;
    for bucket in corners.chunk_by(|a, b| a.group == b.group && a.position == b.position) {
        ctx.check_cancelled()?;
        if bucket[0].direction == bucket[bucket.len() - 1].direction {
            continue;
        }
        directions.clear();
        // Aggregate identical directions before testing the crease. Duplicate triangles
        // contribute their full area and share one angle test per distinct direction.
        for rows in bucket.chunk_by(|a, b| a.direction == b.direction) {
            let mut sum = [0.0; 3];
            for (index, row) in rows.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                add_to(&mut sum, areas[row.corner / 3].0);
            }
            directions.try_reserve(1)?;
            directions.push((rows, rows[0].direction.map(f64::from_bits), sum));
        }
        for &(rows, direction, _) in &directions {
            let mut sum = [0.0; 3];
            for (index, &(_, candidate, area)) in directions.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                if dot(direction, candidate) >= min_dot {
                    add_to(&mut sum, area);
                }
            }
            let normal = unit(sum).map_or_else(
                || {
                    cancelled_sums += rows.len();
                    FALLBACK_NORMAL
                },
                to_f32,
            );
            for (index, row) in rows.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                values[row.corner] = normal;
            }
        }
    }
    Ok(cancelled_sums)
}

/// Conditions coordinates before subtraction, area/volume products, and MikkTSpace narrowing.
pub(super) struct PositionFrame {
    pub(super) origin: [f64; 3],
    pub(super) scale: f64,
}

impl PositionFrame {
    /// Checks referenced indices and positions, then measures the referenced extent.
    pub(super) fn from_triangles(
        primitive: &Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        validate_topology(primitive, Some(ctx))?;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for corner in 0..primitive.corner_count() {
            checkpoint(Some(ctx), corner)?;
            let vertex = checked_vertex(primitive, corner)?;
            for (axis, value) in finite_position(primitive, vertex)?.into_iter().enumerate() {
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        let origin = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let scale = max_abs(sub(max, origin)).max(max_abs(sub(origin, min)));
        Ok(Self {
            origin,
            scale: if scale > 0.0 { scale } else { 1.0 },
        })
    }

    pub(super) fn point(&self, position: [f64; 3]) -> [f64; 3] {
        sub(position, self.origin).map(|value| value / self.scale)
    }

    pub(super) fn face_area(
        &self,
        primitive: &Primitive,
        face: usize,
        clockwise: bool,
    ) -> [f64; 3] {
        let [a, b, c] = std::array::from_fn(|local| {
            primitive
                .positions
                .get_f64(primitive.vertex_index(3 * face + local))
        });
        let edge = |end: [f64; 3]| {
            std::array::from_fn(|axis| {
                let delta = end[axis] - a[axis];
                if delta.is_finite() {
                    delta / self.scale
                } else {
                    end[axis] / self.scale - a[axis] / self.scale
                }
            })
        };
        let [ab, ac] = [edge(b), edge(c)];
        if clockwise {
            cross(ac, ab)
        } else {
            cross(ab, ac)
        }
    }
}

pub(super) fn attribute_row(domain: AttributeDomain, corner: usize, vertex: usize) -> usize {
    match domain {
        AttributeDomain::Vertex => vertex,
        AttributeDomain::Corner => corner,
        AttributeDomain::Face => corner / 3,
    }
}

pub(super) fn vector_key(vector: [f64; 3]) -> [u64; 3] {
    vector.map(|value| if value == 0.0 { 0 } else { value.to_bits() })
}

pub(super) fn max_abs(vector: [f64; 3]) -> f64 {
    vector.into_iter().map(f64::abs).fold(0.0, f64::max)
}

pub(super) fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

pub(super) fn dot([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> f64 {
    ax * bx + ay * by + az * bz
}

pub(super) fn sub([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ax - bx, ay - by, az - bz]
}

pub(super) fn unit(vector: [f64; 3]) -> Option<[f64; 3]> {
    let scale = max_abs(vector);
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    let scaled = vector.map(|value| value / scale);
    let length = dot(scaled, scaled).sqrt();
    length
        .is_finite()
        .then(|| scaled.map(|value| value / length))
}

pub(super) fn to_f32(vector: [f64; 3]) -> [f32; 3] {
    vector.map(|value| value as f32)
}

fn add_to(sum: &mut [f64; 3], vector: [f64; 3]) {
    for (total, component) in sum.iter_mut().zip(vector) {
        *total += component;
    }
}
