use std::{borrow::Borrow, collections::HashMap};

use baozi_core::{AttributeDomain, Primitive, Scene, TopologyKind, TypedAttribute};

use super::float_scale::{binary_exponent, power_of_two};
use super::ordered;
use super::space::invert_cross_sign;
use super::topology::{
    checked_vertex, checkpoint, finite_position, has_connected_triangles, validate_topology,
};
use super::vertex_map::reserved;
use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

pub(super) const FALLBACK_NORMAL: [f32; 3] = [0.0, 1.0, 0.0];

#[path = "normals_api.rs"]
mod api;
#[path = "normals_buckets.rs"]
mod buckets;

/// How generated normals are shared across triangle faces.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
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
/// Replacing normals clears the primitive's tangents and bitangents so they can be regenerated.
/// Primitives with morph normals or tangent morphs that depend on the authored frame are preserved
/// with a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct GenerateNormals {
    /// Method for generating normals.
    pub mode: NormalMode,
    /// Whether to replace authored normals when morph directions allow it.
    pub overwrite: bool,
}

/// Direct outcomes from a normal generation pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerateNormalsStats {
    /// Primitives where a new normal stream was installed.
    pub primitives_updated: usize,
    /// Primitives preserved because of unsupported topology or authored morph directions.
    pub primitives_skipped: usize,
    /// Primitives that retained existing normals or had no triangle faces to process.
    pub primitives_unchanged: usize,
}

impl GenerateNormalsStats {
    fn add(&mut self, other: Self) {
        self.primitives_updated += other.primitives_updated;
        self.primitives_skipped += other.primitives_skipped;
        self.primitives_unchanged += other.primitives_unchanged;
    }
}

impl GenerateNormals {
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

    fn morph_protection(
        &self,
        primitive: &Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<Option<&'static str>, PostProcessError> {
        for (index, target) in primitive.morph_deltas.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let message = if target.normals.is_some() {
                "preserved normal data on a primitive with authored morph normals"
            } else if primitive.normals.is_some() && target.tangents.is_some() {
                "preserved the tangent frame on a primitive with authored morph tangents"
            } else {
                continue;
            };
            return Ok(Some(message));
        }
        Ok(None)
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
            if !self.can_generate(primitive) || self.morph_protection(primitive, ctx)?.is_some() {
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
        mesh: usize,
        primitives: &mut [Primitive],
        min_dot: Option<f64>,
        invert_cross: bool,
        ctx: &mut PassContext<'_>,
    ) -> Result<GenerateNormalsStats, PostProcessError> {
        let owners = self.group_owners(primitives, min_dot, ctx)?;
        // Shared groups keep their mesh-wide contribution and diagnostic order.
        if owners.is_none() {
            let workers =
                ordered::workers(ctx, primitives.iter().map(|primitive| self.cost(primitive)));
            if workers > 1 {
                let mut stats = GenerateNormalsStats::default();
                ordered::for_each(
                    primitives.iter_mut(),
                    ctx,
                    workers,
                    |index, primitive, ctx, (edit, stats): &mut (Option<NormalAttribute>, GenerateNormalsStats)| {
                        *stats = self.generate(
                            std::iter::once((Some(primitive_subject(mesh, index)), primitive)),
                            min_dot,
                            invert_cross,
                            None,
                            ctx,
                            |_, _, normals| {
                                *edit = Some(normals);
                                Ok(())
                            },
                        )?;
                        Ok(())
                    },
                    |primitive, (edit, outcome)| {
                        stats.add(outcome);
                        if let Some(normals) = edit {
                            apply_normals(primitive, normals);
                        }
                    },
                )?;
                return Ok(stats);
            }
        }
        self.generate(
            with_primitive_subjects(mesh, primitives.iter_mut()),
            min_dot,
            invert_cross,
            owners.as_ref(),
            ctx,
            |_, primitive, normals| {
                apply_normals(primitive, normals);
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
        primitives: impl Iterator<Item = (Option<PostProcessDiagnosticSubject>, P)>,
        min_dot: Option<f64>,
        invert_cross: bool,
        owners: Option<&GroupOwners>,
        ctx: &mut PassContext<'_>,
        mut emit: impl FnMut(usize, P, NormalAttribute) -> Result<(), PostProcessError>,
    ) -> Result<GenerateNormalsStats, PostProcessError> {
        let domain = if min_dot.is_some() {
            AttributeDomain::Corner
        } else {
            AttributeDomain::Face
        };
        let mut pending = Vec::new();
        let mut stats = GenerateNormalsStats::default();
        for (index, (subject, part)) in primitives.enumerate() {
            ctx.check_cancelled()?;
            let primitive = part.borrow();
            if has_connected_triangles(primitive) {
                ctx.record_warning(
                    self.name(),
                    "generate_normals.unsupported_topology",
                    subject,
                    "normal generation requires triangle lists for triangle strips and fans",
                );
                stats.primitives_skipped += 1;
                continue;
            }
            if !self.can_generate(primitive) {
                stats.primitives_unchanged += 1;
                continue;
            }
            if let Some(message) = self.morph_protection(primitive, ctx)? {
                ctx.record_warning(self.name(), self.name(), subject, message);
                stats.primitives_skipped += 1;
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
            let mut has_shared = false;
            if let Some(min_dot) = min_dot {
                let groups = checked_smoothing_groups(primitive, output.areas.len())?;
                let mut has_local = !uses_shared_groups;
                if let Some(groups) = face_groups {
                    for (face, (&group, &area)) in groups.iter().zip(&output.areas).enumerate() {
                        checkpoint(Some(ctx), face)?;
                        if group != 0 && buckets::has_direction(area) {
                            if is_shared(&group) {
                                has_shared = true;
                            } else {
                                has_local = true;
                            }
                            if has_shared && has_local {
                                break;
                            }
                        }
                    }
                }
                if has_local && output.directions_differ {
                    buckets::local(
                        primitive,
                        &mut output,
                        groups,
                        |group| !uses_shared_groups || !is_shared(&group),
                        min_dot,
                        ctx,
                    )?;
                }
            }
            if has_shared {
                pending.try_reserve(1)?;
                pending.push(PendingNormals {
                    index,
                    subject,
                    primitive: part,
                    output,
                    area_exponent: 2 * exponent,
                });
            } else {
                self.write_normals(part, output, subject, ctx, &mut stats, |part, normals| {
                    emit(index, part, normals)
                })?;
            }
        }

        if let (Some(min_dot), Some(owners)) = (min_dot, owners)
            && !pending.is_empty()
        {
            buckets::shared(&mut pending, owners, min_dot, ctx)?;
        }
        for part in pending {
            self.write_normals(
                part.primitive,
                part.output,
                part.subject,
                ctx,
                &mut stats,
                |primitive, normals| emit(part.index, primitive, normals),
            )?;
        }
        Ok(stats)
    }

    fn write_normals<P: Borrow<Primitive>>(
        &self,
        primitive: P,
        output: NormalOutput,
        subject: Option<PostProcessDiagnosticSubject>,
        ctx: &mut PassContext<'_>,
        stats: &mut GenerateNormalsStats,
        emit: impl FnOnce(P, NormalAttribute) -> Result<(), PostProcessError>,
    ) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let NormalOutput {
            normals,
            degenerate,
            cancelled_sums,
            ..
        } = output;
        let source = primitive.borrow();
        if source.tangents.is_none()
            && source.bitangents.is_none()
            && source.normals.as_ref() == Some(&normals)
        {
            stats.primitives_unchanged += 1;
        } else {
            emit(primitive, normals)?;
            stats.primitives_updated += 1;
        }
        if degenerate > 0 || cancelled_sums > 0 {
            ctx.record_warning(self.name(), self.name(), subject, format!("used fallback normals for {degenerate} degenerate faces and {cancelled_sums} corners with cancelling contributions"));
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
        self.min_dot().map(|_| ())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

impl GenerateNormals {
    /// Generates normals and returns the outcomes independently of diagnostic retention.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<GenerateNormalsStats, PostProcessError> {
        ctx.check_cancelled()?;
        let min_dot = self.min_dot()?;
        let invert_cross = invert_cross_sign(scene.space);
        let workers = ordered::mesh_workers(ctx, &scene.meshes, |primitive| self.cost(primitive));
        let mut stats = GenerateNormalsStats::default();
        if workers > 1 {
            ordered::for_each(
                scene.meshes.iter_mut(),
                ctx,
                workers,
                |index, mesh, ctx, edit: &mut MeshEdit| {
                    let owners = self.group_owners(&mesh.primitives, min_dot, ctx)?;
                    edit.stats = self.generate(
                        with_primitive_subjects(index, mesh.primitives.iter()),
                        min_dot,
                        invert_cross,
                        owners.as_ref(),
                        ctx,
                        |index, _, normals| {
                            edit.replacements.try_reserve(1)?;
                            edit.replacements.push((index, normals));
                            Ok(())
                        },
                    )?;
                    Ok(())
                },
                |mesh, edit| {
                    stats.add(edit.stats);
                    for (index, normals) in edit.replacements {
                        apply_normals(&mut mesh.primitives[index], normals);
                    }
                },
            )?;
        } else {
            for (index, mesh) in scene.meshes.iter_mut().enumerate() {
                stats.add(self.generate_mesh(
                    index,
                    &mut mesh.primitives,
                    min_dot,
                    invert_cross,
                    ctx,
                )?);
            }
        }
        ctx.check_cancelled()?;
        Ok(stats)
    }
}

fn primitive_subject(mesh: usize, primitive: usize) -> PostProcessDiagnosticSubject {
    PostProcessDiagnosticSubject::Primitive { mesh, primitive }
}

fn with_primitive_subjects<P>(
    mesh: usize,
    primitives: impl Iterator<Item = P>,
) -> impl Iterator<Item = (Option<PostProcessDiagnosticSubject>, P)> {
    primitives
        .enumerate()
        .map(move |(index, primitive)| (Some(primitive_subject(mesh, index)), primitive))
}

#[derive(Default)]
struct MeshEdit {
    replacements: Vec<(usize, NormalAttribute)>,
    stats: GenerateNormalsStats,
}

type NormalAttribute = TypedAttribute<[f32; 3]>;
type GroupOwners = HashMap<u32, Option<usize>>;

fn apply_normals(primitive: &mut Primitive, normals: NormalAttribute) {
    if primitive.normals.replace(normals).is_some() {
        primitive.tangents = None;
        primitive.bitangents = None;
    }
}

struct NormalOutput {
    normals: NormalAttribute,
    areas: Vec<[f64; 3]>,
    directions_differ: bool,
    degenerate: usize,
    cancelled_sums: usize,
}

struct PendingNormals<P> {
    index: usize,
    subject: Option<PostProcessDiagnosticSubject>,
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
            areas.push(area);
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
