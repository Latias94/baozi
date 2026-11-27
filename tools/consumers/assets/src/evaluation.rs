use baozi::scene::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Mat4, MeshInstanceId, MorphDelta,
    MorphMode, Primitive, Scene, TangentBasis, Vec3,
};

use crate::Result;

#[derive(Debug)]
pub struct EvaluatedDraw {
    pub instance: MeshInstanceId,
    pub primitive: usize,
    /// Whether the complete placement reflects a draw with no skin deformation.
    pub reflected_placement: bool,
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    /// World-space tangent directions and signs. Zero rows have no usable tangent frame.
    pub tangents: Option<Vec<[f32; 4]>>,
}

#[derive(Debug)]
pub struct EvaluatedScene {
    pub worlds: Vec<Mat4>,
    pub draws: Vec<EvaluatedDraw>,
}

/// Evaluates a base pose or one animation clip and returns world-space draw fields.
pub fn evaluate(scene: &Scene, clip: Option<usize>, time: f64) -> Result<EvaluatedScene> {
    scene.validate()?;
    if !time.is_finite() {
        return Err("animation time must be finite".into());
    }
    let mut locals: Vec<_> = scene.nodes.iter().map(|node| node.transform).collect();
    let mut weights: Vec<_> = scene
        .mesh_instances
        .iter()
        .map(|instance| {
            instance
                .morph_weights
                .clone()
                .unwrap_or_else(|| scene[instance.mesh].default_morph_weights.clone())
        })
        .collect();
    if let Some(clip) = clip {
        let clip = scene
            .animations
            .get(clip)
            .ok_or("animation clip is out of range")?;
        for channel in &clip.channels {
            apply_channel(channel, time, &mut locals, &mut weights)?;
        }
    }
    let mut worlds = vec![Mat4::IDENTITY; scene.nodes.len()];
    let mut pending = scene.roots.clone();
    while let Some(id) = pending.pop() {
        let node = &scene[id];
        let local = locals[id.index()].to_matrix();
        let world = node
            .parent
            .map_or(local, |parent| worlds[parent.index()] * local);
        if !world.is_finite() {
            return Err("world transform overflow".into());
        }
        worlds[id.index()] = world;
        pending.extend_from_slice(&node.children);
    }
    let mut draws = Vec::new();
    let identity_instance = [AuthoredTransform::default()];
    for (i, instance) in scene.mesh_instances.iter().enumerate() {
        let node_world = worlds[instance.node.index()];
        let locals = instance
            .instance_transforms
            .as_deref()
            .unwrap_or(&identity_instance);
        if locals.is_empty() {
            continue;
        }
        let palette = instance.skin.map(|skin| {
            scene[skin]
                .joints
                .iter()
                .zip(&scene[skin].inverse_bind_matrices)
                .map(|(node, bind)| worlds[node.index()] * *bind)
                .collect::<Vec<_>>()
        });
        let inverse_skin_node = if palette.is_some() && instance.instance_transforms.is_some() {
            Some(
                node_world
                    .inverse()
                    .ok_or("skinned instance node transform is not invertible")?,
            )
        } else {
            None
        };
        let mesh = &scene[instance.mesh];
        let count = locals
            .len()
            .checked_mul(mesh.primitives.len())
            .ok_or("too many instanced draws")?;
        draws.try_reserve(count)?;
        let id = MeshInstanceId(u32::try_from(i)?);
        for local in locals {
            let instance_world = node_world * local.to_matrix();
            let reflected = linear_orientation(instance_world) < 0.0;
            let skin_placement = inverse_skin_node.map(|inverse| instance_world * inverse);
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                let (positions, normals, tangents) = deform(
                    primitive,
                    &weights[i],
                    &mesh.morph_targets,
                    instance_world,
                    palette.as_deref(),
                    skin_placement,
                )?;
                draws.push(EvaluatedDraw {
                    instance: id,
                    primitive: index,
                    reflected_placement: reflected
                        && (palette.is_none() || primitive.influences.is_none()),
                    positions,
                    normals,
                    tangents,
                });
            }
        }
    }
    Ok(EvaluatedScene { worlds, draws })
}

type DrawFields = (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>, Option<Vec<[f32; 4]>>);

fn deform(
    p: &Primitive,
    weights: &[f32],
    morphs: &[baozi::scene::MorphTargetInfo],
    world: Mat4,
    palette: Option<&[Mat4]>,
    skin_placement: Option<Mat4>,
) -> Result<DrawFields> {
    if p.normals
        .as_ref()
        .is_some_and(|n| n.domain != AttributeDomain::Vertex)
    {
        return Err("draw normals must use the vertex domain".into());
    }
    let mut positions = p.positions.to_f32_vec();
    let mut normals = p.normals.as_ref().map(|normals| normals.values.clone());
    let base_tangents = p.tangents.as_ref().filter(|tangents| {
        normals.is_some()
            && tangents.domain == AttributeDomain::Vertex
            && tangents.basis != TangentBasis::Unknown
    });
    let mut tangents = base_tangents.map(|base| base.values.clone());
    // Always measure an absolute target relative to the original base value.
    for ((target, &weight), info) in p.morph_deltas.iter().zip(weights).zip(morphs) {
        if weight == 0.0 {
            continue;
        }
        if let Some(delta) = &target.positions {
            apply_delta(&mut positions, delta, weight, info.mode, |index| {
                p.positions.get_f32(index)
            });
        }
        if let (Some(normals), Some(base), Some(delta)) =
            (&mut normals, &p.normals, &target.normals)
        {
            apply_delta(normals, delta, weight, info.mode, |index| {
                base.values[index]
            });
        }
        if let (Some(tangents), Some(base), Some(delta)) =
            (&mut tangents, base_tangents, &target.tangents)
        {
            apply_delta(tangents, delta, weight, info.mode, |index| {
                let [direction @ .., _] = base.values[index];
                direction
            });
        }
    }
    let normal_matrix = world.inverse();
    let world_orientation = tangents.as_ref().map_or(1.0, |_| linear_orientation(world));
    for (vertex, position) in positions.iter_mut().enumerate() {
        let transform = palette
            .zip(p.influences.as_ref())
            .and_then(|(palette, rows)| {
                let (joints, weights) = rows.row(vertex)?;
                blend_palette(palette, joints, weights)
            })
            .map(|matrix| skin_placement.map_or(matrix, |placement| placement * matrix));
        let linear = transform.unwrap_or(world);
        *position = linear.transform_point3((*position).into()).into();
        if !position.iter().all(|value| value.is_finite()) {
            return Err("evaluated position overflow".into());
        }
        if let Some(out) = &mut normals {
            let n = out[vertex];
            let inverse = transform.map_or(normal_matrix, Mat4::inverse);
            out[vertex] = if let Some(inverse) = inverse {
                let direction: [f32; 3] = std::array::from_fn(|lane| {
                    inverse.columns[lane][..3]
                        .iter()
                        .zip(n)
                        .map(|(&a, b)| a * b)
                        .sum()
                });
                Vec3::from(direction).normalize_or_zero().into()
            } else {
                [0.0; 3]
            };
            if let Some(tangents) = &mut tangents {
                let orientation = transform.map_or(world_orientation, linear_orientation);
                tangents[vertex] =
                    world_tangent(tangents[vertex], out[vertex].into(), linear, orientation);
            }
        }
    }
    Ok((positions, normals, tangents))
}

fn linear_orientation(matrix: Mat4) -> f32 {
    let [[xx, xy, xz, _], [yx, yy, yz, _], [zx, zy, zz, _], _] =
        matrix.columns.map(|column| column.map(f64::from));
    let determinant =
        xx * (yy * zz - yz * zy) - xy * (yx * zz - yz * zx) + xz * (yx * zy - yy * zx);
    if determinant < 0.0 { -1.0 } else { 1.0 }
}

fn world_tangent(
    [direction @ .., sign]: [f32; 4],
    normal: Vec3,
    linear: Mat4,
    orientation: f32,
) -> [f32; 4] {
    if normal == Vec3::ZERO {
        return [0.0; 4];
    }
    let direction = linear
        .transform_vector3(Vec3::from(direction).normalize_or_zero())
        .normalize_or_zero();
    let tangent = direction - normal * direction.dot(normal);
    if tangent.dot(tangent) <= 1e-12 {
        return [0.0; 4];
    }
    let tangent = tangent.normalize_or_zero();
    [tangent.x, tangent.y, tangent.z, sign * orientation]
}

fn blend_palette(palette: &[Mat4], joints: &[u32], weights: &[f32]) -> Option<Mat4> {
    if !weights.iter().any(|&weight| weight > 0.0) {
        return None;
    }
    let mut columns = [[0.0f64; 4]; 4];
    for (&joint, &weight) in joints.iter().zip(weights) {
        for (column, transform) in columns.iter_mut().zip(palette[joint as usize].columns) {
            for (value, next) in column.iter_mut().zip(transform) {
                *value += f64::from(next) * f64::from(weight);
            }
        }
    }
    Some(Mat4::from(
        columns.map(|column| column.map(|value| value as f32)),
    ))
}

fn apply_delta<const N: usize>(
    fields: &mut [[f32; N]],
    delta: &MorphDelta,
    weight: f32,
    mode: MorphMode,
    base: impl Fn(usize) -> [f32; 3],
) {
    let mut apply = |index, delta: [f32; 3]| {
        let origin: [f32; 3] = if mode == MorphMode::Absolute {
            base(index)
        } else {
            [0.0; 3]
        };
        let field: &mut [f32; N] = &mut fields[index];
        for (lane, value) in field[..3].iter_mut().enumerate() {
            *value += weight * (delta[lane] - origin[lane]);
        }
    };
    match delta {
        MorphDelta::Dense(values) => values
            .iter()
            .copied()
            .enumerate()
            .for_each(|(i, value)| apply(i, value)),
        MorphDelta::Sparse { indices, values } => indices
            .iter()
            .zip(values)
            .for_each(|(&i, &value)| apply(i as usize, value)),
    }
}

#[derive(Clone, Copy)]
struct Segment {
    start: usize,
    end: usize,
    fraction: f64,
    seconds: f64,
    interpolation: AnimationInterpolation,
}

impl Segment {
    fn at(channel: &AnimationChannel, time: f64) -> Option<Self> {
        let keys = &channel.timestamps;
        let first = keys[0];
        let last = keys[keys.len() - 1];
        let time = if time < first || time > last {
            match channel.extrapolation {
                AnimationExtrapolation::SourceDefault => return None,
                AnimationExtrapolation::Clamp => time.clamp(first, last),
                AnimationExtrapolation::Linear => time,
                AnimationExtrapolation::Repeat if first < last => {
                    first + (time - first).rem_euclid(last - first)
                }
                AnimationExtrapolation::Repeat => first,
            }
        } else {
            time
        };
        let start = keys.partition_point(|key| *key <= time).saturating_sub(1);
        let (start, end) = if time > last && keys.len() > 1 {
            (keys.len() - 2, keys.len() - 1)
        } else {
            (start, (start + 1).min(keys.len() - 1))
        };
        let seconds = keys[end] - keys[start];
        let fraction = if seconds > 0.0 {
            (time - keys[start]) / seconds
        } else {
            0.0
        };
        Some(Self {
            start,
            end,
            fraction,
            seconds,
            interpolation: channel.interpolation,
        })
    }

    fn scalar(self, read: impl Fn(usize) -> f32) -> f32 {
        let a = self.start;
        let b = self.end;
        let t = self.fraction;
        let sample = |i| f64::from(read(i));
        match self.interpolation {
            AnimationInterpolation::Step => read(a),
            AnimationInterpolation::CubicSpline => {
                let t2 = t * t;
                let t3 = t2 * t;
                ((2.0 * t3 - 3.0 * t2 + 1.0) * sample(3 * a + 1)
                    + (t3 - 2.0 * t2 + t) * self.seconds * sample(3 * a + 2)
                    + (-2.0 * t3 + 3.0 * t2) * sample(3 * b + 1)
                    + (t3 - t2) * self.seconds * sample(3 * b)) as f32
            }
            AnimationInterpolation::Bezier => {
                let u = 1.0 - t;
                (u * u * u * sample(3 * a + 1)
                    + 3.0 * u * u * t * sample(3 * a + 2)
                    + 3.0 * u * t * t * sample(3 * b)
                    + t * t * t * sample(3 * b + 1)) as f32
            }
            _ => (sample(a) + t * (sample(b) - sample(a))) as f32,
        }
    }
}

fn apply_channel(
    channel: &AnimationChannel,
    time: f64,
    locals: &mut [AuthoredTransform],
    weights: &mut [Vec<f32>],
) -> Result<()> {
    let Some(segment) = Segment::at(channel, time) else {
        return Ok(());
    };
    let node = match channel.target {
        AnimationTarget::MeshInstanceMorphWeights(id) => {
            let AnimationValues::MorphWeights {
                target_count,
                values,
            } = &channel.values
            else {
                return Err("invalid morph channel".into());
            };
            for lane in 0..*target_count {
                weights[id.index()][lane] =
                    segment.scalar(|index| values[index * target_count + lane]);
            }
            return Ok(());
        }
        AnimationTarget::SparseMorphWeight {
            instance,
            target_index,
        } => {
            let AnimationValues::Scalar(values) = &channel.values else {
                return Err("invalid sparse morph channel".into());
            };
            weights[instance.index()][target_index as usize] =
                segment.scalar(|index| values[index]);
            return Ok(());
        }
        AnimationTarget::NodeTranslation(id)
        | AnimationTarget::NodeScale(id)
        | AnimationTarget::NodeRotation(id) => id,
        _ => return Err("unsupported animation target in asset evaluator".into()),
    };
    let AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    } = &mut locals[node.index()]
    else {
        return Err("TRS animation targets a matrix".into());
    };
    match (&channel.target, &channel.values) {
        (AnimationTarget::NodeTranslation(_), AnimationValues::Vec3(v)) => {
            *translation = Vec3::from(std::array::from_fn(|lane| {
                segment.scalar(|index| v[index][lane])
            }));
        }
        (AnimationTarget::NodeScale(_), AnimationValues::Vec3(v)) => {
            *scale = Vec3::from(std::array::from_fn(|lane| {
                segment.scalar(|index| v[index][lane])
            }));
        }
        (AnimationTarget::NodeRotation(_), AnimationValues::Quat(v)) => {
            let value = if matches!(
                segment.interpolation,
                AnimationInterpolation::Linear | AnimationInterpolation::Slerp
            ) {
                slerp(v[segment.start], v[segment.end], segment.fraction)?
            } else {
                normalized(std::array::from_fn(|lane| {
                    segment.scalar(|index| v[index][lane])
                }))?
            };
            *rotation = value.into();
        }
        _ => return Err("invalid TRS channel".into()),
    }
    Ok(())
}

fn normalized(q: [f32; 4]) -> Result<[f32; 4]> {
    let q = q.map(f64::from);
    let len = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if len == 0.0 || !len.is_finite() {
        return Err("invalid sampled rotation".into());
    }
    Ok(q.map(|value| (value / len) as f32))
}

fn slerp(a: [f32; 4], mut b: [f32; 4], t: f64) -> Result<[f32; 4]> {
    let a = normalized(a)?;
    b = normalized(b)?;
    let mut cos: f64 = a
        .into_iter()
        .zip(b)
        .map(|(a, b)| f64::from(a) * f64::from(b))
        .sum();
    if cos < 0.0 {
        b = b.map(|value| -value);
        cos = -cos;
    }
    let (x, y) = if cos > 0.9995 {
        (1.0 - t, t)
    } else {
        let angle = cos.clamp(0.0, 1.0).acos();
        (
            ((1.0 - t) * angle).sin() / angle.sin(),
            (t * angle).sin() / angle.sin(),
        )
    };
    normalized(std::array::from_fn(|lane| {
        (x * f64::from(a[lane]) + y * f64::from(b[lane])) as f32
    }))
}
