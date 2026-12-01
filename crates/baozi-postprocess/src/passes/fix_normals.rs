use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{AttributeDomain, MorphDelta, Primitive, Scene, TangentBasis, TopologyKind};

use super::normals::{PositionFrame, attribute_row, dot, max_abs, sub, unit};
use super::position_ids::{PositionIds, PositionInterner, RowIndex};
use super::space::invert_cross_sign;
use super::topology::{
    checked_vertex, checkpoint, collinear, finite_position, replace_faces, validate_topology,
};
use super::vertex_map::{Rows, VertexMap, filled, index32, reserved};
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Corrects winding and authored normals independently on consistently oriented closed shells.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixInfacingNormals;

impl PostProcessPass for FixInfacingNormals {
    fn name(&self) -> &'static str {
        "fix_infacing_normals"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let invert_cross = invert_cross_sign(scene.space);
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            ctx.check_cancelled()?;
            if primitive.topology != TopologyKind::Triangles || primitive.corner_count() == 0 {
                continue;
            }
            let max_rows = primitive.positions.len().max(primitive.face_count());
            let repairs = if u32::try_from(max_rows).is_ok() {
                shell_repairs::<u32>(primitive, invert_cross, ctx)?
            } else {
                shell_repairs::<usize>(primitive, invert_cross, ctx)?
            };
            apply_repairs(primitive, &repairs, ctx)?;
        }
        ctx.check_cancelled()
    }
}

const INVALID_EDGE: i8 = 2;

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
    frame: PositionFrame,
    volume: SignedSum,
    alignment: SignedSum,
}

fn shell_repairs<Id: RowIndex>(
    primitive: &Primitive,
    invert_cross: bool,
    ctx: &PassContext<'_>,
) -> Result<Vec<Repair>, PostProcessError> {
    let (face_shells, mut shells) = closed_shells::<Id>(primitive, ctx)?;
    if shells.is_empty() {
        return Ok(Vec::new());
    }
    let normals = primitive.normals.as_ref();
    if normals.is_some_and(|normals| normals.values.len() != primitive.domain_len(normals.domain)) {
        return Err(PostProcessError::invalid("invalid triangle normal count"));
    }
    for (face, &shell) in face_shells.iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let Some(shell) = shells.get_mut(shell.index()) else {
            continue;
        };
        let area = shell.frame.face_area(primitive, face, invert_cross);
        let point = primitive
            .positions
            .get_f64(primitive.vertex_index(3 * face));
        shell.volume.add(dot(shell.frame.point(point), area));
        if let Some(normals) = normals {
            for corner in 3 * face..3 * face + 3 {
                let vertex = primitive.vertex_index(corner);
                let value = normals.values[attribute_row(normals.domain, corner, vertex)?];
                if let Some(normal) = unit(value.map(f64::from)) {
                    shell.alignment.add(dot(normal, area));
                }
            }
        }
    }
    let mut decisions = reserved(shells.len())?;
    for (index, shell) in shells.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        decisions.push(
            shell
                .volume
                .negative()
                .map_or(Repair::default(), |reverse| Repair {
                    reverse,
                    flip_normals: shell
                        .alignment
                        .negative()
                        .is_some_and(|negative| negative != reverse),
                }),
        );
    }
    let mut repairs = reserved(face_shells.len())?;
    for (face, shell) in face_shells.into_iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        repairs.push(decisions.get(shell.index()).copied().unwrap_or_default());
    }
    Ok(repairs)
}

fn closed_shells<Id: RowIndex>(
    primitive: &Primitive,
    ctx: &PassContext<'_>,
) -> Result<(Vec<Id>, Vec<Shell>), PostProcessError> {
    validate_topology(primitive, Some(ctx))?;
    let mut parents = filled(primitive.face_count(), Id::NONE)?;
    let Some(position_ids) = shell_positions(primitive, &mut parents, ctx)? else {
        return Ok((parents, Vec::new()));
    };
    let mut edges = HashMap::<(Id, Id), (Id, i8)>::new();
    for face in 0..parents.len() {
        checkpoint(Some(ctx), face)?;
        let face_id = parents[face];
        if face_id == Id::NONE {
            continue;
        }
        let [a, b, c] = std::array::from_fn(|local| {
            let corner = 3 * face + local;
            position_ids.at(corner, primitive.vertex_index(corner))
        });

        // Each geometric edge must have two incident faces traversing it oppositely.
        // Match in position space so unindexed and seam-split shells work as well.
        edges.try_reserve(3)?;
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (key, direction) = if from < to {
                ((from, to), 1)
            } else {
                ((to, from), -1)
            };
            match edges.entry(key) {
                Entry::Vacant(edge) => {
                    edge.insert((face_id, direction));
                }
                Entry::Occupied(mut edge) => {
                    let (adjacent, side) = edge.get_mut();
                    *side = if *side == -direction { 0 } else { INVALID_EDGE };
                    let adjacent_root = root(&mut parents, *adjacent);
                    let face_root = root(&mut parents, face_id);
                    parents[face_root.max(adjacent_root).index()] = face_root.min(adjacent_root);
                }
            }
        }
    }
    drop(position_ids);
    let mut closed = filled(parents.len(), true)?;
    for (index, (face, side)) in edges.into_values().enumerate() {
        checkpoint(Some(ctx), index)?;
        if side != 0 {
            closed[root(&mut parents, face).index()] = false;
        }
    }

    let mut bounds = Vec::new();
    for face in 0..parents.len() {
        checkpoint(Some(ctx), face)?;
        let shell = match parents[face] {
            parent if parent == Id::NONE => Id::NONE,
            parent if parent.index() < face => parents[parent.index()],
            _ if !closed[face] => Id::NONE,
            _ => {
                let shell = Id::from_row(bounds.len())?;
                bounds.try_reserve(1)?;
                bounds.push([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]]);
                shell
            }
        };
        parents[face] = shell;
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
    let mut shells = reserved(bounds.len())?;
    for (index, [min, max]) in bounds.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let origin = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let scale = max_abs(sub(max, origin)).max(max_abs(sub(origin, min)));
        shells.push(Shell {
            frame: PositionFrame {
                origin,
                scale: if scale > 0.0 { scale } else { 1.0 },
            },
            volume: SignedSum::default(),
            alignment: SignedSum::default(),
        });
    }
    Ok((parents, shells))
}

fn shell_positions<Id: RowIndex>(
    primitive: &Primitive,
    parents: &mut [Id],
    ctx: &PassContext<'_>,
) -> Result<Option<PositionIds<Id>>, PostProcessError> {
    let mut interner = PositionInterner::new();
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
            ids.assign(start + local, vertex, position, &mut interner)?;
        }
        *parent = Id::from_row(face)?;
    }
    Ok(ids)
}

fn root<Id: RowIndex>(parents: &mut [Id], mut face: Id) -> Id {
    while parents[face.index()] != face {
        let parent = parents[parents[face.index()].index()];
        parents[face.index()] = parent;
        face = parent;
    }
    face
}

#[derive(Clone, Copy)]
enum VertexRepair {
    Unused,
    Keep,
    Flip,
    Shared,
    Split(u32),
}

fn apply_repairs(
    primitive: &mut Primitive,
    repairs: &[Repair],
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    use AttributeDomain::{Corner, Face, Vertex};
    use VertexRepair::{Flip, Keep, Shared, Split, Unused};

    let reverse = repairs.iter().any(|repair| repair.reverse);
    let flip_normals = repairs.iter().any(|repair| repair.flip_normals);
    if !reverse && !flip_normals {
        return Ok(());
    }
    let mut vertices = Vec::new();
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
                if vertices.is_empty() {
                    vertices = reserved(primitive.positions.len())?;
                    vertices.extend(0..primitive.positions.len());
                }
                *repair = Split(index32(vertices.len())?);
                vertices.try_reserve(1)?;
                vertices.push(vertex);
            }
        }
        if !vertices.is_empty() {
            vertex_repairs.try_reserve_exact(vertices.len() - vertex_repairs.len())?;
            vertex_repairs.resize(vertices.len(), Flip);
        }
    }

    ctx.check_cancelled()?;
    if reverse || !vertices.is_empty() {
        let mut corners = reserved(primitive.corner_count())?;
        for (face, repair) in repairs.iter().enumerate() {
            checkpoint(Some(ctx), face)?;
            let start = 3 * face;
            corners.extend(if repair.reverse {
                [start, start + 2, start + 1]
            } else {
                [start, start + 1, start + 2]
            });
        }
        if vertices.is_empty() {
            replace_faces(
                primitive,
                TopologyKind::Triangles,
                None,
                &corners,
                Rows::range(0..repairs.len()),
                Some(ctx),
            )?;
        } else {
            let mut indices = reserved(corners.len())?;
            for (corner, &source) in corners.iter().enumerate() {
                checkpoint(Some(ctx), corner)?;
                let vertex = primitive.vertex_index(source);
                indices.push(match vertex_repairs[vertex] {
                    Split(index) if repairs[corner / 3].flip_normals => index,
                    _ => index32(vertex)?,
                });
            }
            *primitive = VertexMap::Separate {
                vertices: &vertices,
                corners: Rows::Mapped(&corners),
            }
            .remap_with_context(
                primitive,
                Rows::range(0..repairs.len()),
                Some(indices),
                Some(ctx),
            )?;
        }
    }
    if !flip_normals {
        return Ok(());
    }
    let vertex_flip = |vertex| matches!(vertex_repairs.get(vertex), Some(Flip));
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
            if flip_row(normals.domain, row)? {
                negate(normal);
            }
        }
    }
    for target in &mut primitive.morph_deltas {
        match &mut target.normals {
            Some(MorphDelta::Dense(values)) => {
                for (vertex, normal) in values.iter_mut().enumerate() {
                    if vertex_flip(vertex) {
                        negate(normal);
                    }
                }
            }
            Some(MorphDelta::Sparse { indices, values }) => {
                for (&vertex, normal) in indices.iter().zip(values) {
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
            if flip_row(tangents.domain, row)? {
                tangent[3] = -tangent[3];
            }
        }
    }
    Ok(())
}
