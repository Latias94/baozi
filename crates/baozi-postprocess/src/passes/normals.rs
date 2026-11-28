use std::{borrow::Borrow, collections::HashMap};

use baozi_core::{AttributeDomain, Primitive, Scene, TopologyKind, TypedAttribute};

use super::float_scale::{binary_exponent, power_of_two};
use super::ordered;
use super::space::invert_cross_sign;
use super::topology::{checked_vertex, checkpoint, finite_position, validate_topology};
use super::vertex_map::reserved;
use crate::{PassContext, PostProcessError, PostProcessPass};

pub(super) const FALLBACK_NORMAL: [f32; 3] = [0.0, 1.0, 0.0];

/// How generated normals are shared across triangle faces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NormalMode {
    /// Generate one normal per face.
    Flat,
    /// Generate area-weighted corner normals across coincident positions.
    Smooth {
        /// Maximum crease angle across which normals can blend, in radians in `[0, π]`.
        max_angle_radians: f32,
    },
}

/// Generates normals for triangle primitives using the chosen smoothing mode.
#[derive(Debug, Clone, Copy)]
pub struct GenerateNormals {
    /// Method for generating normals.
    pub mode: NormalMode,
    /// Whether to replace authored normals when the primitive has no morph normal data.
    pub overwrite: bool,
}

impl GenerateNormals {
    /// Creates a pass that fills in missing normals using `mode`.
    pub const fn new(mode: NormalMode) -> Self {
        Self {
            mode,
            overwrite: false,
        }
    }

    fn can_generate(&self, primitive: &Primitive) -> bool {
        primitive.topology == TopologyKind::Triangles
            && (self.overwrite || primitive.normals.is_none())
            && primitive.corner_count() != 0
    }

    fn cost(&self, primitive: &Primitive) -> usize {
        if self.can_generate(primitive) {
            ordered::rows(primitive)
        } else {
            0
        }
    }

    fn needs_normals(
        &self,
        primitive: &Primitive,
        ctx: &mut PassContext<'_>,
        report_preserved: bool,
    ) -> Result<bool, PostProcessError> {
        if !self.can_generate(primitive) {
            return Ok(false);
        }
        for (index, target) in primitive.morph_deltas.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            if target.normals.is_some() {
                if report_preserved {
                    ctx.warn(
                        self.name(),
                        "preserved normal data on a primitive with authored morph normals",
                    );
                }
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn shared_groups(
        &self,
        primitives: &[Primitive],
        ctx: &mut PassContext<'_>,
    ) -> Result<Option<GroupOwners>, PostProcessError> {
        if primitives.len() < 2 {
            return Ok(None);
        }
        let mut owners = GroupOwners::new();
        let mut first = None;
        let mut multiple = false;
        let mut has_shared_group = false;
        for (index, primitive) in primitives.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let Some(groups) = primitive.smoothing_groups.as_deref() else {
                continue;
            };
            if !self.needs_normals(primitive, ctx, false)? {
                continue;
            }
            if !multiple && first.is_none() {
                first = Some((index, groups));
                continue;
            }
            multiple = true;
            for (index, groups) in first.take().into_iter().chain([(index, groups)]) {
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
        }
        Ok(has_shared_group.then_some(owners))
    }

    fn generate_mesh(
        &self,
        primitives: &mut [Primitive],
        min_dot: Option<f64>,
        invert_cross: bool,
        ctx: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let owners = self.group_owners(primitives, min_dot, ctx)?;
        // Shared groups keep their mesh-wide contribution and diagnostic order.
        if owners.is_none() {
            let workers =
                ordered::workers(ctx, primitives.iter().map(|primitive| self.cost(primitive)));
            if workers > 1 {
                return ordered::for_each(
                    primitives.iter_mut(),
                    ctx,
                    workers,
                    |_, primitive, ctx, edit: &mut Option<NormalAttribute>| {
                        self.generate(
                            std::iter::once(primitive),
                            min_dot,
                            invert_cross,
                            None,
                            ctx,
                            |_, _, normals| {
                                *edit = Some(normals);
                                Ok(())
                            },
                        )
                    },
                    |primitive, edit| {
                        if let Some(normals) = edit {
                            primitive.normals = Some(normals);
                        }
                    },
                );
            }
        }
        self.generate(
            primitives.iter_mut(),
            min_dot,
            invert_cross,
            owners.as_ref(),
            ctx,
            |_, primitive, normals| {
                primitive.normals = Some(normals);
                Ok(())
            },
        )
    }

    fn group_owners(
        &self,
        primitives: &[Primitive],
        min_dot: Option<f64>,
        ctx: &mut PassContext<'_>,
    ) -> Result<Option<GroupOwners>, PostProcessError> {
        if min_dot.is_some() {
            self.shared_groups(primitives, ctx)
        } else {
            Ok(None)
        }
    }

    fn generate<P: Borrow<Primitive>>(
        &self,
        primitives: impl Iterator<Item = P>,
        min_dot: Option<f64>,
        invert_cross: bool,
        owners: Option<&GroupOwners>,
        ctx: &mut PassContext<'_>,
        mut emit: impl FnMut(usize, P, NormalAttribute) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        let domain = if min_dot.is_some() {
            AttributeDomain::Corner
        } else {
            AttributeDomain::Face
        };
        let mut pending = Vec::new();
        let mut shared_corners = Vec::new();
        for (index, part) in primitives.enumerate() {
            ctx.check_cancelled()?;
            let primitive = part.borrow();
            if !self.needs_normals(primitive, ctx, true)? {
                continue;
            }
            let face_groups = primitive
                .smoothing_groups
                .as_deref()
                .filter(|_| owners.is_some());
            let uses_shared_groups = face_groups.is_some();
            let is_shared =
                |group: &u32| owners.and_then(|owners| owners.get(group)) == Some(&None);
            let frame = PositionFrame::from_triangles(primitive, ctx)?;
            let exponent = face_groups.map_or(0, |_| binary_exponent(frame.scale));
            let shared_frame = PositionFrame {
                scale: power_of_two(exponent),
                ..frame
            };
            let mut output = face_normals(primitive, domain, ctx, |face| {
                let frame = if face_groups
                    .and_then(|groups| groups.get(face))
                    .is_some_and(is_shared)
                {
                    &shared_frame
                } else {
                    &frame
                };
                frame.face_area(primitive, face, invert_cross)
            })?;
            let shared_start = shared_corners.len();
            if let Some(min_dot) = min_dot {
                let groups = checked_smoothing_groups(primitive, output.areas.len())?;
                if uses_shared_groups || output.directions_differ {
                    let mut corners = Vec::new();
                    if !uses_shared_groups {
                        corners.try_reserve_exact(output.normals.values.len())?;
                    }
                    collect_corners(primitive, &output.areas, groups, ctx, |group, rows| {
                        if uses_shared_groups && is_shared(&group) {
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
                    smooth_corners(
                        &mut corners,
                        &mut output,
                        min_dot,
                        ctx,
                        |output, corner| output.areas[corner / 3].0,
                        |output, corner| (output, corner),
                    )?;
                }
            }
            if shared_corners.len() == shared_start {
                self.write_normals(output, ctx, |normals| emit(index, part, normals))?;
            } else {
                pending.try_reserve(1)?;
                pending.push(PendingNormals {
                    index,
                    primitive: part,
                    output,
                    area_exponent: 2 * exponent,
                });
            }
        }

        if let Some(min_dot) = min_dot {
            smooth_corners(
                &mut shared_corners,
                &mut pending,
                min_dot,
                ctx,
                |pending, (index, corner)| {
                    let part = &pending[index];
                    ScaledArea::new(part.output.areas[corner / 3].0, part.area_exponent)
                },
                |pending, (part, corner)| (&mut pending[part].output, corner),
            )?;
        }
        for part in pending {
            self.write_normals(part.output, ctx, |normals| {
                emit(part.index, part.primitive, normals)
            })?;
        }
        Ok(())
    }

    fn write_normals(
        &self,
        output: NormalOutput,
        ctx: &mut PassContext<'_>,
        emit: impl FnOnce(NormalAttribute) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let NormalOutput {
            normals,
            degenerate,
            cancelled_sums,
            ..
        } = output;
        emit(normals)?;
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

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if let NormalMode::Smooth { max_angle_radians } = self.mode
            && !(0.0..=std::f32::consts::PI).contains(&max_angle_radians)
        {
            return Err(PostProcessError::invalid(
                "normal smoothing angle must be in [0, pi]",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        let min_dot = match self.mode {
            NormalMode::Flat => None,
            NormalMode::Smooth { max_angle_radians } => {
                let angle = f64::from(max_angle_radians).min(std::f64::consts::PI);
                Some(angle.cos() - 4.0 * f64::EPSILON)
            }
        };
        let invert_cross = invert_cross_sign(scene.space);
        let workers = ordered::mesh_workers(ctx, &scene.meshes, |primitive| self.cost(primitive));
        if workers > 1 {
            return ordered::for_each(
                scene.meshes.iter_mut(),
                ctx,
                workers,
                |_, mesh, ctx, edits: &mut Vec<(usize, NormalAttribute)>| {
                    let owners = self.group_owners(&mesh.primitives, min_dot, ctx)?;
                    self.generate(
                        mesh.primitives.iter(),
                        min_dot,
                        invert_cross,
                        owners.as_ref(),
                        ctx,
                        |index, _, normals| {
                            edits.try_reserve(1)?;
                            edits.push((index, normals));
                            Ok(())
                        },
                    )
                },
                |mesh, edits| {
                    for (index, normals) in edits {
                        mesh.primitives[index].normals = Some(normals);
                    }
                },
            );
        }
        for mesh in &mut scene.meshes {
            self.generate_mesh(&mut mesh.primitives, min_dot, invert_cross, ctx)?;
        }
        Ok(())
    }
}

type NormalAttribute = TypedAttribute<[f32; 3]>;
type FaceArea = ([f64; 3], Option<[f64; 3]>);
type GroupOwners = HashMap<u32, Option<usize>>;

struct NormalOutput {
    normals: NormalAttribute,
    areas: Vec<FaceArea>,
    directions_differ: bool,
    degenerate: usize,
    cancelled_sums: usize,
}

struct PendingNormals<P> {
    index: usize,
    primitive: P,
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
    let smooth = domain == AttributeDomain::Corner;
    if smooth {
        areas.try_reserve_exact(primitive.face_count())?;
    }
    let mut values = reserved(primitive.domain_len(domain))?;
    let mut degenerate = 0;
    let mut first_direction = None;
    let mut directions_differ = false;
    for face in 0..primitive.face_count() {
        checkpoint(Some(ctx), face)?;
        let area = face_area(face);
        let direction = unit(area);
        let normal = direction.map_or(FALLBACK_NORMAL, to_f32);
        degenerate += usize::from(direction.is_none());
        if smooth {
            values.extend([normal; 3]);
            areas.push((area, direction));
            directions_differ = directions_differ
                || direction.is_some_and(|direction| {
                    *first_direction.get_or_insert(direction) != direction
                });
        } else {
            values.push(normal);
        }
    }
    Ok(NormalOutput {
        normals: TypedAttribute { domain, values },
        areas,
        directions_differ,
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

fn smooth_corners<Corner: Copy + Ord, Area: AreaSum, Output>(
    corners: &mut [SmoothCorner<Corner>],
    output: &mut Output,
    min_dot: f64,
    ctx: &PassContext<'_>,
    area_for: impl Fn(&Output, Corner) -> Area,
    output_at: impl Fn(&mut Output, Corner) -> (&mut NormalOutput, usize),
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
            let normal = unit(sum.vector()).map(to_f32);
            let cancelled = usize::from(normal.is_none());
            let normal = normal.unwrap_or(FALLBACK_NORMAL);
            for (index, row) in rows.iter().enumerate() {
                checkpoint(Some(ctx), index)?;
                let (output, corner) = output_at(output, row.corner);
                output.cancelled_sums += cancelled;
                output.normals.values[corner] = normal;
            }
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

pub(super) fn attribute_row(
    domain: AttributeDomain,
    corner: usize,
    vertex: usize,
) -> Result<usize, PostProcessError> {
    Ok(match domain {
        AttributeDomain::Vertex => vertex,
        AttributeDomain::Corner => corner,
        AttributeDomain::Face => corner / 3,
        _ => return Err(PostProcessError::invalid("unsupported attribute domain")),
    })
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
