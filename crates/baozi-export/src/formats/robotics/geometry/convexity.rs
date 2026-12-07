use std::collections::{HashMap, hash_map::Entry};

use crate::{ExportContext, ExportError};

type Point = [f64; 3];
type Vertex = [u32; 3];

struct Face {
    points: [Point; 3],
    normal: Point,
}

/// Tests the exact triangles handed to MuJoCo, including STL triangulation and rounding.
pub(super) fn is_nonconvex(bytes: &[u8], ctx: &ExportContext<'_>) -> Result<bool, ExportError> {
    let mut faces = Vec::new();
    let mut edges = HashMap::new();
    let mut components = Vec::new();
    let mut closed = true;
    let mut volume = 0.0;
    let mut turns = [false; 2];
    // Binary STL has an 84-byte preamble and 50-byte facets, with positions after the normal.
    for record in bytes[84..].as_chunks::<50>().0 {
        ctx.check_cancelled()?;
        let positions = record[12..48].as_chunks::<4>().0;
        let points = std::array::from_fn(|i| {
            std::array::from_fn(|j| f64::from(f32::from_le_bytes(positions[3 * i + j])))
        });
        let [a, b, c] = points;
        let area_vector = cross(sub(b, a), sub(c, a));
        let area = dot(area_vector, area_vector).sqrt();
        if area == 0.0 {
            continue;
        }
        let normal = area_vector.map(|v| v / area);
        let face = faces.len();
        let anchor = faces.first().map_or(a, |first: &Face| first.points[0]);
        volume += dot(sub(a, anchor), area_vector);
        faces.push(Face { points, normal });
        components.push(face);
        let keys = points.map(vertex_key);
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let forward = keys[i] < keys[j];
            let key = if forward {
                [keys[i], keys[j]]
            } else {
                [keys[j], keys[i]]
            };
            match edges.entry(key) {
                Entry::Vacant(edge) => {
                    edge.insert(Some((face, forward)));
                }
                Entry::Occupied(mut edge) => {
                    let Some((other, direction)) = edge.get_mut().take() else {
                        closed = false;
                        continue;
                    };
                    if forward == direction {
                        closed = false;
                    }
                    let other_root = root(&mut components, other);
                    let face_root = root(&mut components, face);
                    components[face_root] = other_root;
                    let direction = sub(points[j], points[i]);
                    let turn = dot(cross(normal, faces[other].normal), direction);
                    if turn.abs() > 1e-6 * dot(direction, direction).sqrt() {
                        turns[usize::from(turn > 0.0)] = true;
                    }
                }
            }
        }
    }
    if closed && volume != 0.0 && edges.values().all(Option::is_none) {
        let first = root(&mut components, 0);
        if (1..faces.len()).all(|face| root(&mut components, face) == first) {
            // Exterior winding has positive volume. Reversing all faces flips the turn signs.
            return Ok(turns[usize::from(volume < 0.0)]);
        }
    }

    // Open, disconnected, or inconsistently wound meshes have no reliable exterior winding.
    // A face crossing the convex hull's interior has vertices strictly on both sides.
    for face in &faces {
        ctx.check_cancelled()?;
        let mut sides = [false; 2];
        for chunk in faces.chunks(1024) {
            ctx.check_cancelled()?;
            for point in chunk.iter().flat_map(|face| face.points) {
                let offset = sub(point, face.points[0]);
                let height = dot(offset, face.normal);
                if height.abs() > 1e-6 * dot(offset, offset).sqrt() {
                    sides[usize::from(height > 0.0)] = true;
                    if sides == [true; 2] {
                        return Ok(true);
                    }
                }
            }
        }
    }
    Ok(false)
}

fn root(parents: &mut [usize], mut node: usize) -> usize {
    while node != parents[node] {
        parents[node] = parents[parents[node]];
        node = parents[node];
    }
    node
}

fn vertex_key(point: Point) -> Vertex {
    point.map(|value| {
        if value == 0.0 {
            0
        } else {
            (value as f32).to_bits()
        }
    })
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot([ax, ay, az]: Point, [bx, by, bz]: Point) -> f64 {
    ax * bx + ay * by + az * bz
}

fn cross([ax, ay, az]: Point, [bx, by, bz]: Point) -> Point {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}
