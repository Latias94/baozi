use std::cmp::Ordering::{Equal, Greater, Less};

use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::PolyMesh;

use super::tree::Tree;
use super::{MAX_HULL_SEGMENTS, unembeddable};

pub(super) type Triangle = [usize; 3];

pub(super) fn junction_shell(
    points: &[Vec3D],
    segments: usize,
    tree: &Tree<'_>,
    joint: usize,
    control: CsgControl<'_>,
) -> Result<Vec<Triangle>, ModelError> {
    let port_name = |index| {
        let port = tree.ports(joint).nth(index).expect("port ring index");
        tree.id(port.neighbor(tree))
    };
    let port_error = |index, problem: &str| {
        unembeddable(format!(
            "junction {:?} port toward {:?}: {problem}",
            tree.id(joint),
            port_name(index)
        ))
    };
    let mut fourth = None;
    let first_plane = [points[0], points[1], points[2]];
    for (index, &point) in points.iter().enumerate().skip(segments) {
        control.check()?;
        if PolyMesh::sweep_orientation(first_plane, point) != Equal {
            fourth = Some(index);
            break;
        }
    }
    let fourth = fourth.ok_or_else(|| {
        unembeddable(format!(
            "junction {:?} has a zero-volume hull around ports toward {:?} and {:?}",
            tree.id(joint),
            port_name(0),
            port_name(1)
        ))
    })?;

    // Check support on the actual binary64 positions, including all other ports.
    // Strict separation excludes coplanar faces spanning ports and coincident vertices.
    for (index, ring) in points.chunks_exact(segments).enumerate() {
        let plane = [ring[0], ring[1], ring[2]];
        for (vertex, &point) in points.iter().enumerate() {
            control.check()?;
            let other = vertex / segments;
            let sign = PolyMesh::sweep_orientation(plane, point);
            if other == index {
                if sign != Equal {
                    return Err(port_error(index, "ring vertices do not share a plane"));
                }
            } else if sign != Less {
                return Err(port_error(
                    index,
                    &format!(
                        "not a distinct outward hull disk; vertex {} of port toward {:?} is on or outside its plane",
                        vertex % segments,
                        port_name(other)
                    ),
                ));
            }
        }
    }

    let mut faces = convex_hull(points, [0, 1, 2, fourth], control, |vertex, message| {
        port_error(vertex / segments, message)
    })?;
    for index in 0..points.len() / segments {
        control.check()?;
        if !has_ordered_disk(&faces, index, segments, control)? {
            return Err(port_error(
                index,
                "hull facets do not cover the full ordered ring disk",
            ));
        }
    }
    // Removing the verified disks leaves their original, vertex-disjoint loops.
    faces.retain(|&face| face_port(face, segments).is_none());
    Ok(faces)
}

fn convex_hull(
    points: &[Vec3D],
    seed: [usize; 4],
    control: CsgControl<'_>,
    error: impl Fn(usize, &str) -> ModelError,
) -> Result<Vec<Triangle>, ModelError> {
    let capacity = 2 * points.len() - 4;
    let mut faces = Vec::with_capacity(capacity);
    for opposite in 0..4 {
        let mut face = std::array::from_fn(|i| seed[(opposite + 1 + i) % 4]);
        if orientation(points, face, seed[opposite]) == Greater {
            face.swap(1, 2);
        }
        faces.push(face);
    }

    let mut horizon = Vec::with_capacity(3 * capacity);
    for vertex in 0..points.len() {
        control.check()?;
        if seed.contains(&vertex) {
            continue;
        }
        horizon.clear();
        let mut remaining = 0;
        for index in 0..faces.len() {
            control.check()?;
            let face = faces[index];
            if orientation(points, face, vertex) == Greater {
                let [a, b, c] = face;
                horizon.extend([[a, b], [b, c], [c, a]]);
            } else {
                // Keep existing coplanar triangles. Insertion order is vertex ID.
                faces[remaining] = face;
                remaining += 1;
            }
        }
        if horizon.is_empty() {
            return Err(error(
                vertex,
                "a ring vertex is hidden inside the junction hull",
            ));
        }
        faces.truncate(remaining);
        horizon.sort_unstable_by_key(|&edge| (undirected(edge), edge));
        for edges in horizon.chunk_by(|&a, &b| undirected(a) == undirected(b)) {
            control.check()?;
            match *edges {
                [[a, b]] if faces.len() < capacity => faces.push([a, b, vertex]),
                [[a, b], [c, d]] if a == d && b == c => (),
                _ => {
                    return Err(error(
                        vertex,
                        "junction hull has an invalid directed horizon",
                    ));
                }
            }
        }
    }
    if faces.len() != capacity {
        return Err(error(
            seed[0],
            "junction hull does not contain all ring vertices",
        ));
    }
    Ok(faces)
}

fn orientation(points: &[Vec3D], face: Triangle, vertex: usize) -> std::cmp::Ordering {
    PolyMesh::sweep_orientation(face.map(|i| points[i]), points[vertex])
}

fn undirected([a, b]: [usize; 2]) -> [usize; 2] {
    [a.min(b), a.max(b)]
}

fn face_port(face: Triangle, segments: usize) -> Option<usize> {
    let [a, b, c] = face.map(|i| i / segments);
    (a == b && a == c).then_some(a)
}

fn has_ordered_disk(
    faces: &[Triangle],
    port: usize,
    segments: usize,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let mut count = 0;
    let mut edges = [[false; MAX_HULL_SEGMENTS]; MAX_HULL_SEGMENTS];
    for &face in faces {
        control.check()?;
        if face_port(face, segments) == Some(port) {
            count += 1;
            let [a, b, c] = face.map(|vertex| vertex % segments);
            for (a, b) in [(a, b), (b, c), (c, a)] {
                if std::mem::replace(&mut edges[a][b], true) {
                    return Ok(false);
                }
            }
        }
    }
    if count != segments - 2 {
        return Ok(false);
    }
    for (a, row) in edges[..segments].iter().enumerate() {
        control.check()?;
        for (b, &forward) in row[..segments].iter().enumerate() {
            let reverse = edges[b][a];
            let valid = if b == (a + 1) % segments {
                forward && !reverse
            } else if a == (b + 1) % segments {
                reverse && !forward
            } else {
                forward == reverse
            };
            if !valid {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
