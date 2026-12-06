use std::collections::{HashMap, hash_map::Entry};

use super::super::normals::{PositionFrame, max_abs, sub};
use super::super::position_ids::{PositionIds, PositionInterner};
use super::super::topology::{checked_vertex, collinear, finite_position};
use super::{
    ClosedShells, FixInfacingNormalsStats, MeshId, PassContext, PostProcessError, Primitive,
    RowIndex, Shell, SkipReason, checkpoint, filled, nesting::Bounds, triangle_parts,
};

#[derive(Clone, Copy)]
enum EdgeStatus {
    Boundary,
    Paired,
    OrientationConflict,
    NonManifold,
}

struct Edge<Id> {
    face: Id,
    corners: [usize; 2],
    forward: bool,
    status: EdgeStatus,
}

pub(super) fn closed_shells<Id: RowIndex>(
    primitives: &[Primitive],
    face_count: usize,
    mesh: MeshId,
    ctx: &mut PassContext<'_>,
    stats: &mut FixInfacingNormalsStats,
) -> Result<ClosedShells<Id>, PostProcessError> {
    let mut parents = filled(face_count, Id::NONE)?;
    let mut face_reversed = filled(face_count, false)?;
    let mut defects = filled(face_count, None)?;
    let corner_count = face_count
        .checked_mul(3)
        .ok_or_else(|| PostProcessError::invalid("mesh corner count overflow"))?;
    let mut fans = filled(corner_count, 0)?;
    for (corner, parent) in fans.iter_mut().enumerate() {
        checkpoint(Some(ctx), corner)?;
        *parent = corner;
    }
    let mut interner = PositionInterner::new();
    let mut edges = HashMap::<(bool, Id, Id), Edge<Id>>::new();
    for (primitive, range) in triangle_parts(primitives) {
        let mut ids = PositionIds::unassigned(primitive)?;
        for (face, global_face) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let face_id = Id::from_id(global_face)?;
            parents[global_face] = face_id;
            let mut points = [[0.0; 3]; 3];
            let mut position_ids = [Id::NONE; 3];
            for local in 0..3 {
                let corner = 3 * face + local;
                let vertex = checked_vertex(primitive, corner)?;
                let point = finite_position(primitive, vertex)?;
                ids.assign(corner, vertex, point, &mut interner)?;
                points[local] = point;
                position_ids[local] = ids.at(corner, vertex);
            }
            let [a, b, c] = points;
            let degenerate = collinear(a, b, c);
            if degenerate {
                defects[global_face] = Some(SkipReason::ZeroVolume);
            }
            edges.try_reserve(3)?;
            for local in 0..3 {
                let next = (local + 1) % 3;
                let (from, to) = (position_ids[local], position_ids[next]);
                if from == to {
                    continue;
                }
                let forward = from < to;
                let first = 3 * global_face;
                let corners = if forward {
                    [first + local, first + next]
                } else {
                    [first + next, first + local]
                };
                // Degenerate triangles form separate components and cannot veto good shells.
                let key = (degenerate, from.min(to), from.max(to));
                match edges.entry(key) {
                    Entry::Vacant(edge) => {
                        edge.insert(Edge {
                            face: face_id,
                            corners,
                            forward,
                            status: EdgeStatus::Boundary,
                        });
                    }
                    Entry::Occupied(mut edge) => {
                        let edge = edge.get_mut();
                        let conflict = join_faces(
                            &mut parents,
                            &mut face_reversed,
                            edge.face,
                            face_id,
                            edge.forward == forward,
                        );
                        edge.status = match edge.status {
                            EdgeStatus::Boundary => {
                                if !degenerate {
                                    for (a, b) in edge.corners.into_iter().zip(corners) {
                                        let a = fan_root(&mut fans, a);
                                        let b = fan_root(&mut fans, b);
                                        fans[a.max(b)] = a.min(b);
                                    }
                                }
                                if conflict {
                                    EdgeStatus::OrientationConflict
                                } else {
                                    EdgeStatus::Paired
                                }
                            }
                            _ => EdgeStatus::NonManifold,
                        };
                    }
                }
            }
        }
    }
    drop(interner);

    let mut vertex_fans = HashMap::new();
    for (index, ((degenerate, a, b), edge)) in edges.into_iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        if degenerate {
            continue;
        }
        let (root, _) = root_with_winding(&mut parents, &mut face_reversed, edge.face);
        let defect = &mut defects[root.index()];
        let edge_defect = match edge.status {
            EdgeStatus::Boundary => Some(SkipReason::OpenShell),
            EdgeStatus::Paired => None,
            EdgeStatus::OrientationConflict => Some(SkipReason::NonOrientable),
            EdgeStatus::NonManifold => Some(SkipReason::NonManifold),
        };
        *defect = (*defect).max(edge_defect);
        // Each vertex in an edge-connected manifold component has a single fan.
        // Separate shells that meet only at a point are checked during nesting.
        vertex_fans.try_reserve(2)?;
        for (vertex, corner) in [a, b].into_iter().zip(edge.corners) {
            let fan = fan_root(&mut fans, corner);
            if *vertex_fans.entry((root, vertex)).or_insert(fan) != fan {
                *defect = Some(SkipReason::NonManifold);
            }
        }
    }
    drop(vertex_fans);
    drop(fans);

    let mut shells = Vec::<Shell>::new();
    for (primitive, range) in triangle_parts(primitives) {
        for (face, global_face) in range.enumerate() {
            checkpoint(Some(ctx), face)?;
            let parent = parents[global_face].index();
            let shell = if parent < global_face {
                face_reversed[global_face] ^= face_reversed[parent];
                parents[parent]
            } else if let Some(reason) = defects[global_face] {
                reason.report(mesh, global_face, ctx, stats);
                Id::NONE
            } else {
                let id = Id::from_id(shells.len())?;
                shells.try_reserve(1)?;
                shells.push(Shell {
                    first_face: global_face,
                    bounds: Bounds::empty(),
                    frame: PositionFrame {
                        origin: [0.; 3],
                        scale: 1.,
                    },
                    volume: Default::default(),
                    keep_area: 0.,
                    flip_area: 0.,
                    repaired: false,
                });
                id
            };
            parents[global_face] = shell;
            if let Some(shell) = shells.get_mut(shell.index()) {
                for corner in 3 * face..3 * face + 3 {
                    let point = primitive.positions.get_f64(primitive.vertex_index(corner));
                    for (axis, value) in point.into_iter().enumerate() {
                        shell.bounds.min[axis] = shell.bounds.min[axis].min(value);
                        shell.bounds.max[axis] = shell.bounds.max[axis].max(value);
                    }
                }
            }
        }
    }
    for (index, shell) in shells.iter_mut().enumerate() {
        checkpoint(Some(ctx), index)?;
        let Bounds { min, max } = shell.bounds;
        let origin = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let scale = max_abs(sub(max, origin)).max(max_abs(sub(origin, min)));
        shell.frame = PositionFrame {
            origin,
            scale: if scale > 0.0 { scale } else { 1.0 },
        };
    }
    Ok(ClosedShells {
        face_shells: parents,
        face_reversed,
        shells,
    })
}

fn fan_root(parents: &mut [usize], mut corner: usize) -> usize {
    while parents[corner] != corner {
        parents[corner] = parents[parents[corner]];
        corner = parents[corner];
    }
    corner
}

fn join_faces<Id: RowIndex>(
    parents: &mut [Id],
    reversed: &mut [bool],
    a: Id,
    b: Id,
    same_direction: bool,
) -> bool {
    let (a, reverse_a) = root_with_winding(parents, reversed, a);
    let (b, reverse_b) = root_with_winding(parents, reversed, b);
    let flip = reverse_a ^ reverse_b ^ same_direction;
    if a == b {
        return flip;
    }
    let child = a.max(b).index();
    parents[child] = a.min(b);
    reversed[child] = flip;
    false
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
