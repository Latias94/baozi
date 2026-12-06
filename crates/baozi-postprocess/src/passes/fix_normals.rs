use std::ops::Range;

use baozi_core::{
    AttributeDomain, MeshId, MorphDelta, Primitive, Scene, TangentBasis, TopologyKind,
};

use super::normals::{PositionFrame, attribute_row, dot, unit};
use super::position_ids::RowIndex;
use super::space::invert_cross_sign;
use super::topology::{checkpoint, has_connected_triangles, validate_topology};
use super::vertex_map::{Rows, VertexMap, filled, index32, reserved};
use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

mod nesting;
mod shells;

const PASS: &str = "fix_infacing_normals";

/// Outcomes of a closed-shell orientation repair pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FixInfacingNormalsStats {
    /// Shells with a winding or authored normal correction.
    pub shells_fixed: usize,
    /// Eligible shells that needed no correction.
    pub shells_unchanged: usize,
    /// Components left unchanged because of topology, volume, or ambiguous nesting.
    /// Each unsupported non-empty triangle strip or fan counts as one skipped component.
    pub shells_skipped_geometry: usize,
    /// Shells left unchanged because nesting analysis ran out of work budget.
    pub shells_skipped_budget: usize,
    /// Faces whose corner winding was reversed.
    pub faces_flipped: usize,
    /// Work units consumed by nesting analysis across all logical meshes.
    pub nesting_work_used: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SkipReason {
    OpenShell,
    NonOrientable,
    NonManifold,
    ZeroVolume,
    AmbiguousNesting,
    BudgetExhausted,
}

impl SkipReason {
    fn report(
        self,
        mesh: MeshId,
        face: usize,
        ctx: &mut PassContext<'_>,
        stats: &mut FixInfacingNormalsStats,
    ) {
        let (code, message) = match self {
            Self::OpenShell => ("fix_normals.skipped_open_shell", "has open boundary edges"),
            Self::NonOrientable => (
                "fix_normals.skipped_non_orientable",
                "has no consistent winding",
            ),
            Self::NonManifold => (
                "fix_normals.skipped_non_manifold",
                "has non-manifold edges or vertex junctions",
            ),
            Self::ZeroVolume => (
                "fix_normals.skipped_zero_volume",
                "has no significant signed volume",
            ),
            Self::AmbiguousNesting => (
                "fix_normals.skipped_ambiguous_nesting",
                "has ambiguous shell nesting",
            ),
            Self::BudgetExhausted => (
                "fix_normals.budget_exhausted",
                "could not be classified within the nesting work budget",
            ),
        };
        if self == Self::BudgetExhausted {
            stats.shells_skipped_budget += 1;
        } else {
            stats.shells_skipped_geometry += 1;
        }
        ctx.warn_with_subject(
            PASS,
            code,
            PostProcessDiagnosticSubject::Mesh(mesh),
            format!("shell starting at mesh triangle {face} {message}"),
        );
    }
}

/// Corrects winding and authored normals on orientable closed shells, preserving
/// the winding of nested cavities and ambiguous nested solids.
/// Triangle primitives within each logical mesh can contribute faces to the same shell.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixInfacingNormals;

impl PostProcessPass for FixInfacingNormals {
    fn name(&self) -> &'static str {
        PASS
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

impl FixInfacingNormals {
    /// Repairs eligible shells and returns counts independent of diagnostic retention.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<FixInfacingNormalsStats, PostProcessError> {
        ctx.check_cancelled()?;
        let invert_cross = invert_cross_sign(scene.space);
        let mut stats = FixInfacingNormalsStats::default();
        for (index, mesh) in scene.meshes.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            repair_mesh(
                &mut mesh.primitives,
                invert_cross,
                MeshId(index32(index)?),
                ctx,
                &mut stats,
            )?;
        }
        ctx.check_cancelled()?;
        Ok(stats)
    }
}

fn has_triangles(primitive: &Primitive) -> bool {
    primitive.topology == TopologyKind::Triangles && primitive.corner_count() != 0
}

// Shell detection uses mesh-wide face IDs. Each range follows the primitive's own face order.
fn triangle_parts(primitives: &[Primitive]) -> impl Iterator<Item = (&Primitive, Range<usize>)> {
    primitives
        .iter()
        .filter(|primitive| has_triangles(primitive))
        .scan(0, |offset, primitive| {
            let start = *offset;
            *offset += primitive.face_count();
            Some((primitive, start..*offset))
        })
}

fn repair_mesh(
    primitives: &mut [Primitive],
    invert_cross: bool,
    mesh: MeshId,
    ctx: &mut PassContext<'_>,
    stats: &mut FixInfacingNormalsStats,
) -> Result<(), PostProcessError> {
    let mut face_count = 0usize;
    let mut position_count = 0usize;
    for (index, primitive) in primitives.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if has_triangles(primitive) {
            validate_topology(primitive, Some(ctx))?;
            face_count = face_count
                .checked_add(primitive.face_count())
                .ok_or_else(|| PostProcessError::invalid("mesh face count overflow"))?;
            position_count = position_count
                .saturating_add(primitive.positions.len().min(primitive.corner_count()));
        } else if has_connected_triangles(primitive) {
            stats.shells_skipped_geometry += 1;
            ctx.warn_with_subject(
                PASS,
                "fix_normals.unsupported_topology",
                PostProcessDiagnosticSubject::Primitive {
                    mesh: mesh.index(),
                    primitive: index,
                },
                "orientation repair requires triangle lists for triangle strips and fans",
            );
        }
    }
    if face_count == 0 {
        return Ok(());
    }
    let repairs = if u32::try_from(face_count.max(position_count)).is_ok() {
        shell_repairs::<u32>(primitives, face_count, invert_cross, mesh, ctx, stats)?
    } else {
        shell_repairs::<usize>(primitives, face_count, invert_cross, mesh, ctx, stats)?
    };
    if repairs.is_empty() {
        return Ok(());
    }
    // Prepare all parts before committing so an error cannot leave half a shell flipped.
    let mut edits = Vec::new();
    let mut remaining = repairs.as_slice();
    for (index, primitive) in primitives.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if has_triangles(primitive) {
            let (part, rest) = remaining.split_at(primitive.face_count());
            if let Some(repaired) = prepare_repair(primitive, part, ctx)? {
                edits.try_reserve(1)?;
                edits.push((index, repaired));
            }
            remaining = rest;
        }
    }
    ctx.check_cancelled()?;
    for (index, primitive) in edits {
        primitives[index] = primitive;
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Repair {
    reverse: bool,
    flip_normals: bool,
}

#[derive(Default)]
struct SignedSum {
    signed: f64,
    magnitude: f64,
}

impl SignedSum {
    fn add(&mut self, value: f64) {
        self.signed += value;
        self.magnitude += value.abs();
    }

    fn negative(&self) -> Option<bool> {
        (self.signed.abs() > 64.0 * f64::EPSILON * self.magnitude).then_some(self.signed < 0.0)
    }
}

struct Shell {
    first_face: usize,
    bounds: nesting::Bounds,
    frame: PositionFrame,
    volume: SignedSum,
    keep_area: f64,
    flip_area: f64,
    repaired: bool,
}

struct ClosedShells<Id> {
    face_shells: Vec<Id>,
    face_reversed: Vec<bool>,
    shells: Vec<Shell>,
}

fn shell_repairs<Id: RowIndex>(
    primitives: &[Primitive],
    face_count: usize,
    invert_cross: bool,
    mesh: MeshId,
    ctx: &mut PassContext<'_>,
    stats: &mut FixInfacingNormalsStats,
) -> Result<Vec<Repair>, PostProcessError> {
    use nesting::Decision;

    let ClosedShells {
        face_shells,
        face_reversed,
        mut shells,
    } = shells::closed_shells::<Id>(primitives, face_count, mesh, ctx, stats)?;
    if shells.is_empty() {
        return Ok(Vec::new());
    }
    let mut normal_alignment = filled(face_count, None)?;
    for (primitive, range) in triangle_parts(primitives) {
        let normals = primitive.normals.as_ref();
        let invalid_normals = normals
            .is_some_and(|normals| normals.values.len() != primitive.domain_len(normals.domain));
        for (face, global_face) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let Some(shell) = shells.get_mut(face_shells[global_face].index()) else {
                continue;
            };
            if invalid_normals {
                return Err(PostProcessError::invalid("invalid triangle normal count"));
            }
            let reversed = face_reversed[global_face];
            let area = shell
                .frame
                .face_area(primitive, face, invert_cross ^ reversed);
            let mag = area[0].hypot(area[1]).hypot(area[2]);
            if reversed {
                shell.flip_area += mag;
            } else {
                shell.keep_area += mag;
            }
            let point = primitive
                .positions
                .get_f64(primitive.vertex_index(3 * face));
            shell.volume.add(dot(shell.frame.point(point), area));
            if let Some(normals) = normals {
                let mut alignment = SignedSum::default();
                for corner in 3 * face..3 * face + 3 {
                    let vertex = primitive.vertex_index(corner);
                    let value = normals.values[attribute_row(normals.domain, corner, vertex)?];
                    if let Some(normal) = unit(value.map(f64::from)) {
                        alignment.add(dot(normal, area));
                    }
                }
                normal_alignment[global_face] = alignment.negative();
            }
        }
    }
    let (decisions, nesting_work) = nesting::decisions(&shells, primitives, &face_shells, ctx)?;
    stats.nesting_work_used = stats.nesting_work_used.saturating_add(nesting_work);
    let mut repairs = reserved(face_shells.len())?;
    for (face, shell) in face_shells.into_iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let mut repair = Repair::default();
        if let Some(&Decision::Orient(reverse)) = decisions.get(shell.index()) {
            repair.reverse = reverse ^ face_reversed[face];
            repair.flip_normals =
                normal_alignment[face].is_some_and(|negative| negative != reverse);
            shells[shell.index()].repaired |= repair.reverse || repair.flip_normals;
            stats.faces_flipped += usize::from(repair.reverse);
        }
        repairs.push(repair);
    }
    for (shell, decision) in shells.into_iter().zip(decisions) {
        match decision {
            Decision::Skip(reason) => reason.report(mesh, shell.first_face, ctx, stats),
            Decision::Orient(_) if shell.repaired => stats.shells_fixed += 1,
            Decision::Orient(_) => stats.shells_unchanged += 1,
        }
    }
    Ok(repairs)
}

#[derive(Clone, Copy)]
enum VertexRepair {
    Unused,
    Keep,
    Flip,
    Shared,
    Split(u32),
}

fn prepare_repair(
    primitive: &Primitive,
    repairs: &[Repair],
    ctx: &PassContext<'_>,
) -> Result<Option<Primitive>, PostProcessError> {
    use AttributeDomain::Vertex;
    use VertexRepair::{Flip, Keep, Shared, Split, Unused};

    let reverse = repairs.iter().any(|repair| repair.reverse);
    let flip_normals =
        primitive.normals.is_some() && repairs.iter().any(|repair| repair.flip_normals);
    if !reverse && !flip_normals {
        return Ok(None);
    }
    let mut vertices = reserved(primitive.positions.len())?;
    for vertex in 0..primitive.positions.len() {
        checkpoint(Some(ctx), vertex)?;
        vertices.push(vertex);
    }
    let mut vertex_repairs = Vec::new();
    if flip_normals
        && (primitive
            .normals
            .as_ref()
            .is_some_and(|normals| normals.domain == Vertex)
            || primitive.tangents.as_ref().is_some_and(|tangents| {
                tangents.domain == Vertex && tangents.basis != TangentBasis::Unknown
            }))
    {
        vertex_repairs = filled(primitive.positions.len(), Unused)?;
        for (face, repair) in repairs.iter().enumerate() {
            checkpoint(Some(ctx), face)?;
            for corner in 3 * face..3 * face + 3 {
                let state = &mut vertex_repairs[primitive.vertex_index(corner)];
                *state = match (*state, repair.flip_normals) {
                    (Unused, false) => Keep,
                    (Unused, true) => Flip,
                    (Flip, false) | (Keep, true) => Shared,
                    (state, _) => state,
                };
            }
        }
        for (vertex, repair) in vertex_repairs.iter_mut().enumerate() {
            checkpoint(Some(ctx), vertex)?;
            if matches!(repair, Shared) {
                *repair = Split(index32(vertices.len())?);
                vertices.try_reserve(1)?;
                vertices.push(vertex);
            }
        }
        vertex_repairs.try_reserve_exact(vertices.len() - vertex_repairs.len())?;
        vertex_repairs.resize(vertices.len(), Flip);
    }

    let mut reversed_corners = Vec::new();
    let corners = if reverse {
        reversed_corners.try_reserve_exact(primitive.corner_count())?;
        for (face, repair) in repairs.iter().enumerate() {
            checkpoint(Some(ctx), face)?;
            let start = 3 * face;
            reversed_corners.extend(if repair.reverse {
                [start, start + 2, start + 1]
            } else {
                [start, start + 1, start + 2]
            });
        }
        Rows::Mapped(&reversed_corners)
    } else {
        Rows::range(0..primitive.corner_count())
    };
    let split_vertices = vertices.len() != primitive.positions.len();
    let indices = if reverse || split_vertices || primitive.indices.is_some() {
        let mut indices = reserved(corners.len())?;
        for (corner, source) in corners.iter().enumerate() {
            checkpoint(Some(ctx), corner)?;
            let vertex = primitive.vertex_index(source);
            indices.push(match vertex_repairs.get(vertex) {
                Some(&Split(index)) if repairs[corner / 3].flip_normals => index,
                _ => index32(vertex)?,
            });
        }
        Some(indices)
    } else {
        None
    };
    let mut repaired = VertexMap::Separate {
        vertices: &vertices,
        corners,
    }
    .remap_with_context(primitive, Rows::range(0..repairs.len()), indices, Some(ctx))?;
    if flip_normals {
        flip_directions(&mut repaired, repairs, &vertex_repairs, ctx)?;
    }
    Ok(Some(repaired))
}

fn flip_directions(
    primitive: &mut Primitive,
    repairs: &[Repair],
    vertex_repairs: &[VertexRepair],
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    use AttributeDomain::{Corner, Face, Vertex};

    let vertex_flip = |vertex| matches!(vertex_repairs.get(vertex), Some(VertexRepair::Flip));
    let flip_row = |domain, row: usize| {
        Ok(match domain {
            Vertex => vertex_flip(row),
            Corner => repairs
                .get(row / 3)
                .is_some_and(|repair| repair.flip_normals),
            Face => repairs.get(row).is_some_and(|repair| repair.flip_normals),
            _ => return Err(PostProcessError::invalid("unsupported attribute domain")),
        })
    };
    let negate = |normal: &mut [f32; 3]| *normal = normal.map(|value| -value);
    if let Some(normals) = &mut primitive.normals {
        for (row, normal) in normals.values.iter_mut().enumerate() {
            checkpoint(Some(ctx), row)?;
            if flip_row(normals.domain, row)? {
                negate(normal);
            }
        }
    }
    for (index, target) in primitive.morph_deltas.iter_mut().enumerate() {
        checkpoint(Some(ctx), index)?;
        match &mut target.normals {
            Some(MorphDelta::Dense(values)) => {
                for (vertex, normal) in values.iter_mut().enumerate() {
                    checkpoint(Some(ctx), vertex)?;
                    if vertex_flip(vertex) {
                        negate(normal);
                    }
                }
            }
            Some(MorphDelta::Sparse { indices, values }) => {
                for (row, (&vertex, normal)) in indices.iter().zip(values).enumerate() {
                    checkpoint(Some(ctx), row)?;
                    if vertex_flip(vertex as usize) {
                        negate(normal);
                    }
                }
            }
            None => {}
            Some(_) => {
                return Err(PostProcessError::invalid(
                    "unsupported morph delta encoding",
                ));
            }
        }
    }
    if let Some(tangents) = &mut primitive.tangents
        && tangents.basis != TangentBasis::Unknown
    {
        for (row, tangent) in tangents.values.iter_mut().enumerate() {
            checkpoint(Some(ctx), row)?;
            if flip_row(tangents.domain, row)? {
                tangent[3] = -tangent[3];
            }
        }
    }
    Ok(())
}
