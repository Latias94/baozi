use baozi_import::ImportError;
use draco_core::{Mesh, geometry_attribute::GeometryAttributeType, geometry_indices::PointIndex};

use crate::{attributes::decode::MAX_ATTRIBUTES, budget::Budget, invalid, reserved};

const NONE: usize = usize::MAX;

/// The optional fan check adds two linear sweeps after the in-place sort.
pub(crate) fn admit(faces: usize, count: usize, budget: &mut Budget) -> Result<(), ImportError> {
    let corners = (faces as u64) * 3;
    let log = u64::from(u64::BITS - corners.leading_zeros());
    let opposite_bytes = corners * size_of::<usize>() as u64;
    let topology_bytes = opposite_bytes + corners * (size_of::<Edge>() + size_of::<Fan>()) as u64;
    let draw_bytes = opposite_bytes
        + faces as u64 * (size_of::<bool>() + size_of::<usize>()) as u64
        + count as u64 * size_of::<PointIndex>() as u64;
    budget.scratch(topology_bytes.max(draw_bytes))?;
    let three_face_work = if faces >= 3 {
        corners * 12 + MAX_ATTRIBUTES as u64
    } else {
        0
    };
    budget.work(corners * (16 + 8 * log) + count as u64 + three_face_work)
}

/// Strip ordering follows the reference Draco stripifier: start at the first
/// unused face, test its three oriented corners, and keep the longest strip.
/// Bridges duplicate endpoint indices so winding is preserved without restart.
pub(crate) fn draw_order(mesh: &Mesh, count: usize) -> Result<Vec<PointIndex>, ImportError> {
    let points = mesh.faces().as_flattened();
    let opposites = opposite_corners(mesh)?;
    let mut visited = reserved(mesh.num_faces(), "Draco strip face flags")?;
    visited.resize(mesh.num_faces(), false);
    let mut trial = reserved(mesh.num_faces(), "Draco trial strip")?;
    let mut result = reserved(count, "Draco strip indices")?;
    for face in 0..mesh.num_faces() {
        if visited[face] {
            continue;
        }
        let mut best = (0, 0);
        for corner in face * 3..face * 3 + 3 {
            let candidate = trial_strip(corner, &opposites, &mut visited, &mut trial);
            if candidate.1 > best.1 {
                best = candidate;
            }
        }
        let (mut corner, len) = best;
        let bridge = result.last().copied();
        let bridge_width = bridge.map_or(0, |_| 2 + result.len() % 2);
        if result.len() + bridge_width + len + 2 > count {
            return Err(invalid("Draco strip exceeds the accessor draw count"));
        }
        if let Some(last) = bridge {
            result.push(last);
            result.push(points[corner]);
            if bridge_width == 3 {
                result.push(points[corner]);
            }
        }
        result.extend_from_slice(&[
            points[corner],
            points[next(corner)],
            points[previous(corner)],
        ]);
        visited[corner / 3] = true;
        for step in 1..len {
            corner = opposites[corner];
            result.push(points[corner]);
            visited[corner / 3] = true;
            corner = if step % 2 == 1 {
                previous(corner)
            } else {
                next(corner)
            };
        }
    }
    if result.len() != count {
        return Err(invalid(
            "Draco strip does not match the accessor draw count",
        ));
    }
    Ok(result)
}

fn trial_strip(
    corner: usize,
    opposites: &[usize],
    visited: &mut [bool],
    trial: &mut Vec<usize>,
) -> (usize, usize) {
    let mut current = corner;
    let mut start = corner;
    while current != NONE && !visited[current / 3] {
        record(current, visited, trial);
        let edge = match trial.len() {
            1 => current,
            len if len % 2 == 1 => next(current),
            _ => previous(current),
        };
        current = opposites[edge];
    }

    let forward = trial.len();
    current = opposites[previous(corner)];
    if current != NONE {
        current = next(current);
    }
    while current != NONE && !visited[current / 3] {
        record(current, visited, trial);
        let edge = match trial.len() - forward {
            1 => current,
            len if len % 2 == 1 => next(current),
            _ => {
                start = current;
                previous(current)
            }
        };
        current = opposites[edge];
    }
    let len = trial.len() - (trial.len() - forward) % 2;
    for face in trial.drain(..) {
        visited[face] = false;
    }
    (start, len)
}

fn record(corner: usize, visited: &mut [bool], trial: &mut Vec<usize>) {
    let face = corner / 3;
    visited[face] = true;
    trial.push(face);
}

fn next(corner: usize) -> usize {
    corner / 3 * 3 + (corner + 1) % 3
}

fn previous(corner: usize) -> usize {
    corner / 3 * 3 + (corner + 2) % 3
}

struct Edge {
    endpoints: [u32; 2],
    ascending: bool,
    corner: usize,
}

fn opposite_corners(mesh: &Mesh) -> Result<Vec<usize>, ImportError> {
    let points = mesh.faces().as_flattened();
    let mut edges: Vec<Edge> = reserved(points.len(), "Draco strip half edges")?;
    for (face_id, &[a, b, c]) in mesh.faces().iter().enumerate() {
        if a == b || b == c || c == a {
            continue;
        }
        for corner in face_id * 3..face_id * 3 + 3 {
            let a = points[next(corner)].0;
            let b = points[previous(corner)].0;
            edges.push(Edge {
                endpoints: [a.min(b), a.max(b)],
                ascending: a < b,
                corner,
            });
        }
    }
    edges.sort_unstable_by_key(|edge| (edge.endpoints, edge.corner));
    let mut opposites = reserved(points.len(), "Draco strip opposite corners")?;
    opposites.resize(points.len(), NONE);
    let mut has_three_face_edges = false;
    for group in edges.chunk_by(|a, b| a.endpoints == b.endpoints) {
        match group {
            [first, second] => {
                link(first, second, points, &mut opposites);
            }
            [first, second, third] => {
                has_three_face_edges = true;
                if !link(first, second, points, &mut opposites)
                    && !link(first, third, points, &mut opposites)
                {
                    link(second, third, points, &mut opposites);
                }
            }
            [_, _, _, _, ..] => return Err(invalid("strip edge has more than three faces")),
            _ => {}
        }
    }
    if has_three_face_edges {
        if !mesh
            .named_attribute(GeometryAttributeType::Position)
            .is_some_and(|position| position.is_mapping_identity())
        {
            return Err(invalid(
                "three-face strip edges require identity POSITION mapping",
            ));
        }
        cut_folded_edges(&edges, &mut opposites)?;
    }
    Ok(opposites)
}

fn link(first: &Edge, second: &Edge, points: &[PointIndex], opposites: &mut [usize]) -> bool {
    if first.ascending == second.ascending || points[first.corner] == points[second.corner] {
        return false;
    }
    opposites[first.corner] = second.corner;
    opposites[second.corner] = first.corner;
    true
}

#[derive(Clone)]
struct Fan {
    root: usize,
    cut: bool,
}

/// A matched edge can fold onto its third incident face only within the
/// same fan. Cuts that touch disjoint fans cannot hide one another's folds.
fn cut_folded_edges(edges: &[Edge], opposites: &mut [usize]) -> Result<(), ImportError> {
    let mut fans = corner_fans(opposites)?;
    for group in edges.chunk_by(|a, b| a.endpoints == b.endpoints) {
        if group.len() != 3 {
            continue;
        }
        let Some(linked) = group.iter().find(|edge| opposites[edge.corner] != NONE) else {
            continue;
        };
        let Some(open) = group.iter().find(|edge| opposites[edge.corner] == NONE) else {
            continue;
        };
        let roots = |corner| [fans[next(corner)].root, fans[previous(corner)].root];
        let linked_roots = roots(linked.corner);
        let mut open_roots = roots(open.corner);
        if linked.ascending != open.ascending {
            open_roots.swap(0, 1);
        }
        if linked_roots[0] != open_roots[0] && linked_roots[1] != open_roots[1] {
            continue;
        }
        for root in linked_roots {
            if std::mem::replace(&mut fans[root].cut, true) {
                return Err(invalid("interacting folded strip edges share a vertex fan"));
            }
        }
        let opposite = opposites[linked.corner];
        opposites[linked.corner] = NONE;
        opposites[opposite] = NONE;
    }
    Ok(())
}

fn corner_fans(opposites: &[usize]) -> Result<Vec<Fan>, ImportError> {
    let mut fans = reserved(opposites.len(), "Draco strip vertex fans")?;
    fans.resize(
        opposites.len(),
        Fan {
            root: NONE,
            cut: false,
        },
    );
    for start in 0..fans.len() {
        if fans[start].root != NONE {
            continue;
        }
        fans[start].root = start;
        for step in [next as fn(usize) -> usize, previous] {
            let mut corner = start;
            loop {
                let opposite = opposites[step(corner)];
                if opposite == NONE {
                    break;
                }
                corner = step(opposite);
                if fans[corner].root != NONE {
                    break;
                }
                fans[corner].root = start;
            }
        }
    }
    Ok(fans)
}
