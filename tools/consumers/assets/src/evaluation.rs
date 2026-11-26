use baozi::scene::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Mat4, MeshInstanceId, MorphDelta,
    MorphMode, Primitive, Scene, Vec3,
};

use crate::Result;

#[derive(Debug)]
pub struct EvaluatedDraw {
    pub instance: MeshInstanceId,
    pub primitive: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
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
    for (i, instance) in scene.mesh_instances.iter().enumerate() {
        let instance_world = worlds[instance.node.index()];
        let palette = instance.skin.map(|skin| {
            scene[skin]
                .joints
                .iter()
                .zip(&scene[skin].inverse_bind_matrices)
                .map(|(node, bind)| worlds[node.index()] * *bind)
                .collect::<Vec<_>>()
        });
        let mesh = &scene[instance.mesh];
        draws.try_reserve(mesh.primitives.len())?;
        for (index, primitive) in mesh.primitives.iter().enumerate() {
            let (positions, normals) = deform(
                primitive,
                &weights[i],
                &mesh.morph_targets,
                instance_world,
                palette.as_deref(),
            )?;
            draws.push(EvaluatedDraw {
                instance: MeshInstanceId(u32::try_from(i)?),
                primitive: index,
                positions,
                normals,
            });
        }
    }
    Ok(EvaluatedScene { worlds, draws })
}

type DrawFields = (Vec<[f32; 3]>, Option<Vec<[f32; 3]>>);

fn deform(
    p: &Primitive,
    weights: &[f32],
    morphs: &[baozi::scene::MorphTargetInfo],
    world: Mat4,
    palette: Option<&[Mat4]>,
) -> Result<DrawFields> {
    if p.normals
        .as_ref()
        .is_some_and(|n| n.domain != AttributeDomain::Vertex)
    {
        return Err("draw normals must use the vertex domain".into());
    }
    let mut positions = p.positions.to_f32_vec();
    let mut normals = p.normals.as_ref().map(|normals| normals.values.clone());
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
    }
    let normal_matrix = world.inverse();
    for (vertex, position) in positions.iter_mut().enumerate() {
        let transform = palette
            .zip(p.influences.as_ref())
            .and_then(|(palette, rows)| {
                let (joints, weights) = rows.row(vertex)?;
                blend_palette(palette, joints, weights)
            });
        *position = transform
            .unwrap_or(world)
            .transform_point3((*position).into())
            .into();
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
        }
    }
    Ok((positions, normals))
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

fn apply_delta(
    fields: &mut [[f32; 3]],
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
        let field: &mut [f32; 3] = &mut fields[index];
        for lane in 0..3 {
            field[lane] += weight * (delta[lane] - origin[lane]);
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
