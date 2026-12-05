use std::collections::{HashMap, hash_map::Entry};
use std::ops::Range;

use baozi_core::{AttributeDomain, MorphDelta, Primitive, Scene, TangentBasis, TopologyKind};

use super::normals::{PositionFrame, attribute_row, dot, max_abs, sub, unit};
use super::position_ids::{PositionIds, PositionInterner, RowIndex};
use super::space::invert_cross_sign;
use super::topology::{checked_vertex, checkpoint, collinear, finite_position, validate_topology};
use super::vertex_map::{Rows, VertexMap, filled, index32, reserved};
use crate::{PassContext, PostProcessError, PostProcessPass};

mod nesting;

/// Corrects winding and authored normals on orientable closed shells, preserving
/// the winding of nested cavities and ambiguous nested solids.
/// Triangle primitives within each logical mesh can contribute faces to the same shell.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixInfacingNormals;

impl PostProcessPass for FixInfacingNormals {
    fn name(&self) -> &'static str {
        "fix_infacing_normals"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let invert_cross = invert_cross_sign(scene.space);
        for mesh in &mut scene.meshes {
            ctx.check_cancelled()?;
            repair_mesh(&mut mesh.primitives, invert_cross, ctx)?;
        }
        ctx.check_cancelled()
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
    ctx: &PassContext<'_>,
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
        }
    }
    if face_count == 0 {
        return Ok(());
    }
    let repairs = if u32::try_from(face_count.max(position_count)).is_ok() {
        shell_repairs::<u32>(primitives, face_count, invert_cross, ctx)?
    } else {
        shell_repairs::<usize>(primitives, face_count, invert_cross, ctx)?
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum EdgeStatus {
    Unmatched,
    Matched,
    Invalid,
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
    bounds: nesting::Bounds,
    frame: PositionFrame,
    volume: SignedSum,
    keep_area: f64,
    flip_area: f64,
    has_edits: bool,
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
    ctx: &PassContext<'_>,
) -> Result<Vec<Repair>, PostProcessError> {
    let ClosedShells {
        face_shells,
        face_reversed,
        mut shells,
    } = closed_shells::<Id>(primitives, face_count, ctx)?;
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
                shell.has_edits = true;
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
                let negative = alignment.negative();
                if negative == Some(true) {
                    shell.has_edits = true;
                }
                normal_alignment[global_face] = negative;
            }
        }
    }
    let decisions = nesting::decisions(&shells, primitives, &face_shells, ctx)?;
    let mut repairs = reserved(face_shells.len())?;
    for (face, shell) in face_shells.into_iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        repairs.push(match decisions.get(shell.index()) {
            Some(&Some(reverse)) => Repair {
                reverse: reverse ^ face_reversed[face],
                flip_normals: normal_alignment[face].is_some_and(|negative| negative != reverse),
            },
            _ => Repair::default(),
        });
    }
    Ok(repairs)
}

fn closed_shells<Id: RowIndex>(
    primitives: &[Primitive],
    face_count: usize,
    ctx: &PassContext<'_>,
) -> Result<ClosedShells<Id>, PostProcessError> {
    let mut parents = filled(face_count, Id::NONE)?;
    let mut face_reversed = filled(face_count, false)?;
    let mut interner = PositionInterner::new();
    let mut edges = HashMap::<(Id, Id), (Id, bool, EdgeStatus)>::new();
    for (primitive, range) in triangle_parts(primitives) {
        let Some(position_ids) = shell_positions(
            primitive,
            range.start,
            &mut parents[range.clone()],
            &mut interner,
            ctx,
        )?
        else {
            continue;
        };
        for (face, global_face) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let face_id = parents[global_face];
            if face_id == Id::NONE {
                continue;
            }
            let [a, b, c] = std::array::from_fn(|local| {
                let corner = 3 * face + local;
                position_ids.at(corner, primitive.vertex_index(corner))
            });

            // Position IDs join material boundaries as well as unindexed or seam-split edges.
            edges.try_reserve(3)?;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let forward = from < to;
                let key = (from.min(to), from.max(to));
                match edges.entry(key) {
                    Entry::Vacant(edge) => {
                        edge.insert((face_id, forward, EdgeStatus::Unmatched));
                    }
                    Entry::Occupied(mut edge) => {
                        let (adjacent, adjacent_forward, status) = edge.get_mut();
                        let (adjacent_root, adjacent_reverse) =
                            root_with_winding(&mut parents, &mut face_reversed, *adjacent);
                        let (face_root, face_reverse) =
                            root_with_winding(&mut parents, &mut face_reversed, face_id);
                        let reverse =
                            adjacent_reverse ^ face_reverse ^ (*adjacent_forward == forward);
                        let consistent = adjacent_root != face_root || !reverse;
                        if adjacent_root != face_root {
                            let child = face_root.max(adjacent_root).index();
                            parents[child] = face_root.min(adjacent_root);
                            face_reversed[child] = reverse;
                        }
                        *status = if *status == EdgeStatus::Unmatched && consistent {
                            EdgeStatus::Matched
                        } else {
                            EdgeStatus::Invalid
                        };
                    }
                }
            }
        }
    }
    drop(interner);
    if edges.is_empty() {
        return Ok(ClosedShells {
            face_shells: parents,
            face_reversed,
            shells: Vec::new(),
        });
    }
    let mut closed = filled(parents.len(), true)?;
    for (index, (face, _, status)) in edges.into_values().enumerate() {
        checkpoint(Some(ctx), index)?;
        if status != EdgeStatus::Matched {
            let (root, _) = root_with_winding(&mut parents, &mut face_reversed, face);
            closed[root.index()] = false;
        }
    }

    let mut bounds = Vec::new();
    for (primitive, range) in triangle_parts(primitives) {
        for (face, global_face) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let shell = match parents[global_face] {
                parent if parent == Id::NONE => Id::NONE,
                parent if parent.index() < global_face => {
                    face_reversed[global_face] ^= face_reversed[parent.index()];
                    parents[parent.index()]
                }
                _ if !closed[global_face] => Id::NONE,
                _ => {
                    let shell = Id::from_id(bounds.len())?;
                    bounds.try_reserve(1)?;
                    bounds.push([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]);
                    shell
                }
            };
            parents[global_face] = shell;
            if let Some([min, max]) = bounds.get_mut(shell.index()) {
                for corner in 3 * face..3 * face + 3 {
                    let point = primitive.positions.get_f64(primitive.vertex_index(corner));
                    for (axis, value) in point.into_iter().enumerate() {
                        min[axis] = min[axis].min(value);
                        max[axis] = max[axis].max(value);
                    }
                }
            }
        }
    }
    let mut shells = reserved(bounds.len())?;
    for (index, [min, max]) in bounds.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let origin = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let scale = max_abs(sub(max, origin)).max(max_abs(sub(origin, min)));
        shells.push(Shell {
            bounds: nesting::Bounds { min, max },
            frame: PositionFrame {
                origin,
                scale: if scale > 0.0 { scale } else { 1.0 },
            },
            volume: SignedSum::default(),
            keep_area: 0.0,
            flip_area: 0.0,
            has_edits: false,
        });
    }
    Ok(ClosedShells {
        face_shells: parents,
        face_reversed,
        shells,
    })
}

fn shell_positions<Id: RowIndex>(
    primitive: &Primitive,
    offset: usize,
    parents: &mut [Id],
    interner: &mut PositionInterner<Id>,
    ctx: &PassContext<'_>,
) -> Result<Option<PositionIds<Id>>, PostProcessError> {
    let mut ids = None;
    for (face, parent) in parents.iter_mut().enumerate() {
        checkpoint(Some(ctx), face)?;
        let start = 3 * face;
        let mut vertices = [0; 3];
        let mut positions = [[0.0; 3]; 3];
        for (local, (vertex, position)) in vertices.iter_mut().zip(&mut positions).enumerate() {
            *vertex = checked_vertex(primitive, start + local)?;
            *position = finite_position(primitive, *vertex)?;
        }
        let [a, b, c] = positions;
        if collinear(a, b, c) {
            continue;
        }
        let ids = match &mut ids {
            Some(ids) => ids,
            slot @ None => slot.insert(PositionIds::unassigned(primitive)?),
        };
        for (local, (vertex, position)) in vertices.into_iter().zip(positions).enumerate() {
            ids.assign(start + local, vertex, position, interner)?;
        }
        *parent = Id::from_id(offset + face)?;
    }
    Ok(ids)
}

fn root_with_winding<Id: RowIndex>(
    parents: &mut [Id],
    reversals: &mut [bool],
    mut face: Id,
) -> (Id, bool) {
    let mut reversed = false;
    while parents[face.index()] != face {
        let index = face.index();
        let parent = parents[index].index();
        parents[index] = parents[parent];
        reversals[index] ^= reversals[parent];
        reversed ^= reversals[index];
        face = parents[index];
    }
    (face, reversed)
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
