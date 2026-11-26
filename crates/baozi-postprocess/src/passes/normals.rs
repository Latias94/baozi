use std::collections::HashMap;

use baozi_core::{AttributeDomain, Primitive, Scene, TopologyKind, TypedAttribute};

use super::space::invert_cross_sign;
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

    fn needs_normals(&self, primitive: &Primitive) -> bool {
        primitive.topology == TopologyKind::Triangles
            && (self.overwrite || primitive.normals.is_none())
            && primitive.corner_count() != 0
    }

    fn shared_groups(
        &self,
        primitives: &[Primitive],
        ctx: &PassContext<'_>,
    ) -> Result<Option<GroupOwners>, PostProcessError> {
        if primitives.len() < 2 {
            return Ok(None);
        }
        let mut tagged = 0;
        for (index, primitive) in primitives.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            if primitive.smoothing_groups.is_some() && self.needs_normals(primitive) {
                tagged += 1;
                if tagged == 2 {
                    break;
                }
            }
        }
        if tagged < 2 {
            return Ok(None);
        }

        let mut owners = GroupOwners::new();
        let mut has_shared_group = false;
        for (index, primitive) in primitives.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let Some(groups) = primitive.smoothing_groups.as_deref() else {
                continue;
            };
            if !self.needs_normals(primitive) {
                continue;
            }
            for (face, &group) in groups.iter().enumerate() {
                checkpoint(Some(ctx), face)?;
                if group == 0 {
                    continue;
                }
                if let Some(owner) = owners.get_mut(&group) {
                    if owner.is_some_and(|owner| owner != index) {
                        *owner = None;
                        has_shared_group = true;
                    }
                } else {
                    owners.try_reserve(1)?;
                    owners.insert(group, Some(index));
                }
            }
        }
        Ok(has_shared_group.then_some(owners))
    }

    fn generate_primitive(
        &self,
        primitive: &mut Primitive,
        min_dot: Option<f64>,
        invert_cross: bool,
        ctx: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let frame = PositionFrame::from_triangles(primitive, ctx)?;
        let domain = if min_dot.is_some() {
            AttributeDomain::Corner
        } else {
            AttributeDomain::Face
        };
        let mut output = face_normals(primitive, domain, ctx, |face| {
            frame.face_area(primitive, face, invert_cross)
        })?;
        if let Some(min_dot) = min_dot {
            let groups = checked_smoothing_groups(primitive, output.areas.len())?;
            if directions_differ(&output.areas, ctx)? {
                let mut corners = Vec::new();
                corners.try_reserve_exact(output.normals.values.len())?;
                collect_corners(primitive, &output.areas, groups, ctx, |_, rows| {
                    corners.extend(rows);
                    Ok(())
                })?;
                smooth_local(&mut corners, &mut output, min_dot, ctx)?;
            }
        }
        self.write_normals(primitive, output, ctx)
    }

    fn generate_shared(
        &self,
        primitives: &mut [Primitive],
        groups: &GroupOwners,
        min_dot: f64,
        invert_cross: bool,
        ctx: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let mut pending = Vec::new();
        let mut shared_corners = Vec::new();
        for (index, primitive) in primitives.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            if !self.needs_normals(primitive) {
                continue;
            }
            let Some(face_groups) = primitive.smoothing_groups.as_deref() else {
                self.generate_primitive(primitive, Some(min_dot), invert_cross, ctx)?;
                continue;
            };
            let frame = PositionFrame::from_triangles(primitive, ctx)?;
            let exponent = binary_exponent(frame.scale);
            let shared_frame = PositionFrame {
                scale: power_of_two(exponent),
                ..frame
            };
            let is_shared = |group: &u32| matches!(groups.get(group), Some(None));
            let mut output = face_normals(primitive, AttributeDomain::Corner, ctx, |face| {
                let frame = if face_groups.get(face).is_some_and(is_shared) {
                    &shared_frame
                } else {
                    &frame
                };
                frame.face_area(primitive, face, invert_cross)
            })?;
            let face_groups = checked_smoothing_groups(primitive, output.areas.len())?;
            let mut corners = Vec::new();
            let shared_start = shared_corners.len();
            collect_corners(primitive, &output.areas, face_groups, ctx, |group, rows| {
                if is_shared(&group) {
                    shared_corners.try_reserve(3)?;
                    shared_corners.extend(rows.map(|row| SmoothCorner {
                        group: row.group,
                        position: row.position,
                        direction: row.direction,
                        corner: (pending.len(), row.corner),
                    }));
                } else {
                    corners.try_reserve(3)?;
                    corners.extend(rows);
                }
                Ok(())
            })?;
            smooth_local(&mut corners, &mut output, min_dot, ctx)?;
            if shared_corners.len() == shared_start {
                self.write_normals(primitive, output, ctx)?;
            } else {
                pending.try_reserve(1)?;
                pending.push(PendingNormals {
                    primitive: index,
                    output,
                    area_exponent: 2 * exponent,
                });
            }
        }

        smooth_corners(
            &mut shared_corners,
            &mut pending,
            min_dot,
            ctx,
            |pending, (index, corner)| {
                let part = &pending[index];
                ScaledArea::new(part.output.areas[corner / 3].0, part.area_exponent)
            },
            |pending, rows, normal| {
                let cancelled = usize::from(normal.is_none());
                let normal = normal.unwrap_or(FALLBACK_NORMAL);
                for (index, row) in rows.iter().enumerate() {
                    checkpoint(Some(ctx), index)?;
                    let (part, corner) = row.corner;
                    let output = &mut pending[part].output;
                    output.cancelled_sums += cancelled;
                    output.normals.values[corner] = normal;
                }
                Ok(())
            },
        )?;
        for part in pending {
            self.write_normals(&mut primitives[part.primitive], part.output, ctx)?;
        }
        Ok(())
    }

    fn write_normals(
        &self,
        primitive: &mut Primitive,
        output: NormalOutput,
        ctx: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let NormalOutput {
            normals,
            degenerate,
            cancelled_sums,
            ..
        } = output;
        primitive.normals = Some(normals);
        if degenerate > 0 || cancelled_sums > 0 {
            ctx.warn(self.name(), format!("used fallback normals for {degenerate} degenerate faces and {cancelled_sums} corners with cancelling contributions"));
        }
        Ok(())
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
        let invert_cross = invert_cross_sign(scene.space);
        for mesh in &mut scene.meshes {
            if let Some(min_dot) = min_dot
                && let Some(groups) = self.shared_groups(&mesh.primitives, ctx)?
            {
                self.generate_shared(&mut mesh.primitives, &groups, min_dot, invert_cross, ctx)?;
                continue;
            }
            for primitive in &mut mesh.primitives {
                ctx.check_cancelled()?;
                if self.needs_normals(primitive) {
                    self.generate_primitive(primitive, min_dot, invert_cross, ctx)?;
                }
            }
        }
        Ok(())
    }
}

type FaceArea = ([f64; 3], Option<[f64; 3]>);
type GroupOwners = HashMap<u32, Option<usize>>;

struct NormalOutput {
    normals: TypedAttribute<[f32; 3]>,
    areas: Vec<FaceArea>,
    degenerate: usize,
    cancelled_sums: usize,
}

struct PendingNormals {
    primitive: usize,
    output: NormalOutput,
    area_exponent: i32,
}

fn face_normals(
    primitive: &Primitive,
    domain: AttributeDomain,
    ctx: &PassContext<'_>,
    face_area: impl Fn(usize) -> [f64; 3],
) -> Result<NormalOutput, PostProcessError> {
    let mut areas = Vec::new();
    let mut values = Vec::new();
    if domain == AttributeDomain::Corner {
        areas.try_reserve_exact(primitive.face_count())?;
    }
    values.try_reserve_exact(primitive.domain_len(domain))?;
    let mut degenerate = 0;
    for face in 0..primitive.face_count() {
        checkpoint(Some(ctx), face)?;
        let area = face_area(face);
        let direction = unit(area);
        let normal = direction.map_or(FALLBACK_NORMAL, to_f32);
        degenerate += usize::from(direction.is_none());
        if domain == AttributeDomain::Corner {
            values.extend([normal; 3]);
            areas.push((area, direction));
        } else {
            values.push(normal);
        }
    }
    Ok(NormalOutput {
        normals: TypedAttribute { domain, values },
        areas,
        degenerate,
        cancelled_sums: 0,
    })
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct SmoothCorner<Corner = usize> {
    group: u32,
    position: [u64; 3],
    direction: [u64; 3],
    corner: Corner,
}

fn checked_smoothing_groups(
    primitive: &Primitive,
    face_count: usize,
) -> Result<Option<&[u32]>, PostProcessError> {
    let groups = primitive.smoothing_groups.as_deref();
    if groups.is_some_and(|groups| groups.len() != face_count) {
        return Err(PostProcessError::invalid(
            "invalid triangle smoothing group count",
        ));
    }
    Ok(groups)
}

fn directions_differ(areas: &[FaceArea], ctx: &PassContext<'_>) -> Result<bool, PostProcessError> {
    let mut first = None;
    for (face, &(_, direction)) in areas.iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        if let Some(direction) = direction
            && *first.get_or_insert(direction) != direction
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn collect_corners(
    primitive: &Primitive,
    areas: &[FaceArea],
    groups: Option<&[u32]>,
    ctx: &PassContext<'_>,
    mut add_face: impl FnMut(u32, [SmoothCorner; 3]) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    for (face, &(_, direction)) in areas.iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let group = groups.map_or(1, |groups| groups[face]);
        if let (Some(direction), 1..) = (direction, group) {
            let direction = vector_key(direction);
            add_face(
                group,
                std::array::from_fn(|local| {
                    let corner = 3 * face + local;
                    SmoothCorner {
                        group,
                        position: vector_key(
                            primitive.positions.get_f64(primitive.vertex_index(corner)),
                        ),
                        direction,
                        corner,
                    }
                }),
            )?;
        }
    }
    Ok(())
}

fn smooth_local(
    corners: &mut [SmoothCorner],
    output: &mut NormalOutput,
    min_dot: f64,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    smooth_corners(
        corners,
        output,
        min_dot,
        ctx,
        |output, corner| output.areas[corner / 3].0,
        |output, rows, normal| {
            if normal.is_none() {
                output.cancelled_sums += rows.len();
            }
            let normal = normal.unwrap_or(FALLBACK_NORMAL);
            for (index, row) in rows.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                output.normals.values[row.corner] = normal;
            }
            Ok(())
        },
    )
}

fn smooth_corners<Corner: Copy + Ord, Area: AreaSum, Output>(
    corners: &mut [SmoothCorner<Corner>],
    output: &mut Output,
    min_dot: f64,
    ctx: &PassContext<'_>,
    area_for: impl Fn(&Output, Corner) -> Area,
    mut write: impl FnMut(
        &mut Output,
        &[SmoothCorner<Corner>],
        Option<[f32; 3]>,
    ) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    corners.sort_unstable();
    let mut directions = Vec::new();
    for bucket in
        corners.chunk_by(|left, right| left.group == right.group && left.position == right.position)
    {
        ctx.check_cancelled()?;
        if bucket[0].direction == bucket[bucket.len() - 1].direction {
            continue;
        }
        directions.clear();
        // Aggregate identical directions before testing the crease. Duplicate triangles
        // contribute their full area and share one angle test per distinct direction.
        for rows in bucket.chunk_by(|left, right| left.direction == right.direction) {
            let mut sum = Area::default();
            for (index, row) in rows.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                sum.add(area_for(output, row.corner));
            }
            directions.try_reserve(1)?;
            directions.push((rows, rows[0].direction.map(f64::from_bits), sum));
        }
        for &(rows, direction, _) in &directions {
            let mut sum = Area::default();
            for (index, &(_, candidate, area)) in directions.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                if dot(direction, candidate) >= min_dot {
                    sum.add(area);
                }
            }
            write(output, rows, unit(sum.vector()).map(to_f32))?;
        }
    }
    Ok(())
}

trait AreaSum: Copy + Default {
    fn add(&mut self, area: Self);
    fn vector(self) -> [f64; 3];
}

impl AreaSum for [f64; 3] {
    fn add(&mut self, area: Self) {
        add_to(self, area);
    }

    fn vector(self) -> [f64; 3] {
        self
    }
}

#[derive(Clone, Copy, Default)]
struct ScaledArea {
    vector: [f64; 3],
    exponent: i32,
}

impl ScaledArea {
    fn new(area: [f64; 3], frame_area_exponent: i32) -> Self {
        let exponent = binary_exponent(max_abs(area));
        let scale = power_of_two(exponent);
        Self {
            vector: area.map(|component| component / scale),
            exponent: exponent + frame_area_exponent,
        }
    }
}

impl AreaSum for ScaledArea {
    fn add(&mut self, mut area: Self) {
        if self.vector == [0.0; 3] {
            *self = area;
        } else if area.vector != [0.0; 3] {
            if self.exponent < area.exponent {
                std::mem::swap(self, &mut area);
            }
            let weight = power_of_two(area.exponent - self.exponent);
            add_to(
                &mut self.vector,
                area.vector.map(|component| component * weight),
            );
        }
    }

    fn vector(self) -> [f64; 3] {
        self.vector
    }
}

fn binary_exponent(value: f64) -> i32 {
    let bits = value.to_bits();
    let exponent = (bits >> 52) as i32;
    if exponent == 0 {
        63 - bits.leading_zeros() as i32 - 1074
    } else {
        exponent - 1023
    }
}

fn power_of_two(exponent: i32) -> f64 {
    match exponent {
        ..=-1075 => 0.0,
        -1074..=-1023 => f64::from_bits(1 << (exponent + 1074)),
        _ => f64::from_bits(((exponent + 1023) as u64) << 52),
    }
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
        invert_cross: bool,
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
        if invert_cross {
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
