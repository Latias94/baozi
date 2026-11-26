use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{FrontFaceWinding, MorphDelta, Primitive, Scene, TangentBasis, TopologyKind};

use super::normals::{PositionFrame, attribute_row, dot, unit, vector_key};
use super::space::reverse_winding;
use super::topology::checkpoint;
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Corrects winding and authored normals on closed shells with a consistent orientation.
#[derive(Debug, Clone, Copy, Default)]
pub struct FixInfacingNormals;

impl PostProcessPass for FixInfacingNormals {
    fn name(&self) -> &'static str {
        "fix_infacing_normals"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        ctx.check_cancelled()?;
        let clockwise = scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise);
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            ctx.check_cancelled()?;
            if primitive.topology != TopologyKind::Triangles || primitive.corner_count() == 0 {
                continue;
            }
            let frame = PositionFrame::from_triangles(primitive, ctx)?;
            let Some(reverse) = inward(primitive, &frame, clockwise, ctx)? else {
                continue;
            };
            let flip_normals = normals_are_inward(primitive, &frame, clockwise ^ reverse, ctx)?;
            ctx.check_cancelled()?;
            if reverse {
                reverse_winding(primitive, ctx)?;
            }
            // Commit the coupled normal and tangent changes together with the winding change.
            if flip_normals {
                if let Some(normals) = &mut primitive.normals {
                    for normal in &mut normals.values {
                        *normal = normal.map(|value| -value);
                    }
                }
                for delta in &mut primitive.morph_deltas {
                    if let Some(MorphDelta::Dense(values) | MorphDelta::Sparse { values, .. }) =
                        &mut delta.normals
                    {
                        for normal in values {
                            *normal = normal.map(|value| -value);
                        }
                    }
                }
                if let Some(tangents) = &mut primitive.tangents
                    && tangents.basis != TangentBasis::Unknown
                {
                    for tangent in &mut tangents.values {
                        tangent[3] = -tangent[3];
                    }
                }
            }
        }
        ctx.check_cancelled()
    }
}

type Edge = ([u64; 3], [u64; 3]);

fn inward(
    primitive: &Primitive,
    frame: &PositionFrame,
    clockwise: bool,
    ctx: &PassContext<'_>,
) -> Result<Option<bool>, PostProcessError> {
    let mut edges = HashMap::<Edge, (usize, i8)>::new();
    let mut parents = Vec::new();
    let mut volumes = Vec::new();
    parents.try_reserve_exact(primitive.face_count())?;
    volumes.try_reserve_exact(primitive.face_count())?;
    for face in 0..primitive.face_count() {
        checkpoint(Some(ctx), face)?;
        parents.push(face);
        let area = frame.face_area(primitive, face, clockwise);
        if area == [0.0; 3] {
            volumes.push(None);
            continue;
        }
        let positions = std::array::from_fn::<_, 3, _>(|local| {
            primitive
                .positions
                .get_f64(primitive.vertex_index(3 * face + local))
        });
        let [a, b, c] = positions.map(vector_key);
        let volume = dot(frame.point(positions[0]), area);
        volumes.push(Some([volume, volume.abs()]));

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
                    edge.insert((face, direction));
                }
                Entry::Occupied(mut edge) => {
                    let (adjacent, side) = edge.get_mut();
                    if *side != -direction {
                        return Ok(None);
                    }
                    *side = 0;
                    let adjacent_root = root(&mut parents, *adjacent);
                    let face_root = root(&mut parents, face);
                    parents[face_root] = adjacent_root;
                }
            }
        }
    }
    if edges.values().any(|&(_, side)| side != 0) {
        return Ok(None);
    }

    // Sum each shell independently before deciding whether a whole-primitive flip is safe.
    for face in 0..volumes.len() {
        checkpoint(Some(ctx), face)?;
        let shell = root(&mut parents, face);
        if face != shell {
            let [signed, magnitude] = volumes[face].take().expect("connected face has area");
            let total = volumes[shell].as_mut().expect("shell root has area");
            total[0] += signed;
            total[1] += magnitude;
        }
    }
    let mut reverse = None;
    for [signed, magnitude] in volumes.into_iter().flatten() {
        let negative = signed < 0.0;
        if signed.abs() <= 64.0 * f64::EPSILON * magnitude || reverse.is_some_and(|v| v != negative)
        {
            return Ok(None);
        }
        reverse = Some(negative);
    }
    Ok(reverse)
}

fn root(parents: &mut [usize], mut face: usize) -> usize {
    while parents[face] != face {
        parents[face] = parents[parents[face]];
        face = parents[face];
    }
    face
}

fn normals_are_inward(
    primitive: &Primitive,
    frame: &PositionFrame,
    clockwise: bool,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let Some(normals) = &primitive.normals else {
        return Ok(false);
    };
    if normals.values.len() != primitive.domain_len(normals.domain) {
        return Err(PostProcessError::invalid("invalid triangle normal count"));
    }
    let mut alignment = 0.0;
    let mut magnitude = 0.0;
    for face in 0..primitive.face_count() {
        checkpoint(Some(ctx), face)?;
        let outward = frame.face_area(primitive, face, clockwise);
        for corner in 3 * face..3 * face + 3 {
            let vertex = primitive.vertex_index(corner);
            let value = normals.values[attribute_row(normals.domain, corner, vertex)];
            if let Some(normal) = unit(value.map(f64::from)) {
                let projection = dot(normal, outward);
                alignment += projection;
                magnitude += projection.abs();
            }
        }
    }
    Ok(alignment < -64.0 * f64::EPSILON * magnitude)
}
