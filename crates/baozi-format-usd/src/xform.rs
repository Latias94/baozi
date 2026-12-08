use std::collections::HashMap;
use std::mem::size_of;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform64, EulerOrder, Mat4, NodeId, Vec3,
};
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{DecodeBudget, ImportContext, ImportError};
use glam::{DMat4, DQuat, DVec3};

use crate::{
    invalid,
    layer::{Prim, Row, Value, push},
};

pub(crate) struct Transform {
    pub(crate) reset: bool,
    pub(crate) steps: Vec<Step>,
}

pub(crate) struct Step {
    pub(crate) value: AuthoredTransform64,
    pub(crate) motion: Option<Motion>,
}

pub(crate) struct Motion {
    pub(crate) times: Vec<f64>,
    values: MotionValues,
}

enum MotionValues {
    Translate(Vec<[f32; 3]>),
    Scale(Vec<[f32; 3]>),
    Euler(EulerOrder, Vec<[f32; 3]>),
    Orient(Vec<[f32; 4]>),
}

impl Motion {
    pub(crate) fn channel(
        self,
        node: NodeId,
        first: f64,
        rate: f64,
    ) -> Result<AnimationChannel, ImportError> {
        let Self { mut times, values } = self;
        times
            .iter_mut()
            .for_each(|time| *time = (*time - first) / rate);
        if times.iter().any(|time| !time.is_finite())
            || times.windows(2).any(|window| window[0] >= window[1])
        {
            return Err(invalid(
                "time codes lose ordering when converted to seconds",
            ));
        }
        let (target, values, interp) = match values {
            MotionValues::Translate(values) => (
                AnimationTarget::NodeTranslation(node),
                AnimationValues::Vec3(values),
                AnimationInterpolation::Linear,
            ),
            MotionValues::Scale(values) => (
                AnimationTarget::NodeScale(node),
                AnimationValues::Vec3(values),
                AnimationInterpolation::Linear,
            ),
            MotionValues::Euler(order, values) => (
                AnimationTarget::NodeEulerRotation { node, order },
                AnimationValues::Vec3(values),
                AnimationInterpolation::Linear,
            ),
            MotionValues::Orient(values) => (
                AnimationTarget::NodeRotation(node),
                AnimationValues::Quat(values),
                AnimationInterpolation::Slerp,
            ),
        };
        Ok(AnimationChannel::new(target, interp, times, values))
    }
}

#[derive(Clone, Copy)]
enum Op {
    Transform,
    Translate,
    Scale,
    AxisTranslate(usize),
    AxisScale(usize),
    AxisRotate(usize),
    Euler([usize; 3], EulerOrder),
    Orient,
}

impl Op {
    fn parse(name: &str, invert: bool) -> Option<Self> {
        Some(match name.strip_prefix("xformOp:")?.split(':').next()? {
            "transform" => Self::Transform,
            "translate" => Self::Translate,
            "scale" => Self::Scale,
            "translateX" => Self::AxisTranslate(0),
            "translateY" => Self::AxisTranslate(1),
            "translateZ" => Self::AxisTranslate(2),
            "scaleX" => Self::AxisScale(0),
            "scaleY" => Self::AxisScale(1),
            "scaleZ" => Self::AxisScale(2),
            "rotateX" => Self::AxisRotate(0),
            "rotateY" => Self::AxisRotate(1),
            "rotateZ" => Self::AxisRotate(2),
            "rotateXYZ" => Self::euler([2, 1, 0], EulerOrder::Zyx, invert),
            "rotateXZY" => Self::euler([1, 2, 0], EulerOrder::Yzx, invert),
            "rotateYXZ" => Self::euler([2, 0, 1], EulerOrder::Zxy, invert),
            "rotateYZX" => Self::euler([0, 2, 1], EulerOrder::Xzy, invert),
            "rotateZXY" => Self::euler([1, 0, 2], EulerOrder::Yxz, invert),
            "rotateZYX" => Self::euler([0, 1, 2], EulerOrder::Xyz, invert),
            "orient" => Self::Orient,
            _ => return None,
        })
    }

    fn euler(axes: [usize; 3], order: EulerOrder, invert: bool) -> Self {
        if invert {
            let reverse = match order {
                EulerOrder::Xyz => EulerOrder::Zyx,
                EulerOrder::Xzy => EulerOrder::Yzx,
                EulerOrder::Yxz => EulerOrder::Zxy,
                EulerOrder::Yzx => EulerOrder::Xzy,
                EulerOrder::Zxy => EulerOrder::Yxz,
                _ => EulerOrder::Xyz,
            };
            Self::Euler([axes[2], axes[1], axes[0]], reverse)
        } else {
            Self::Euler(axes, order)
        }
    }

    fn vector(self, value: &Value<'_>, invert: bool) -> Result<[f64; 3], ImportError> {
        let only = |axis: usize, fallback: f64| -> Result<[f64; 3], ImportError> {
            let mut result = [fallback; 3];
            result[axis] = scalar(value)?;
            Ok(result)
        };
        let mut row = match self {
            Self::AxisTranslate(axis) | Self::AxisRotate(axis) => only(axis, 0.0)?,
            Self::AxisScale(axis) => only(axis, 1.0)?,
            _ => tuple(value)?,
        };
        if invert {
            row = match self {
                Self::Scale | Self::AxisScale(_) => row.map(f64::recip),
                _ => row.map(|value| -value),
            };
        }
        if matches!(self, Self::Euler(..) | Self::AxisRotate(_)) {
            row = row.map(f64::to_radians);
        }
        if row.into_iter().all(f64::is_finite) {
            Ok(row)
        } else {
            Err(invalid(
                "inverse transform has a singular or non-finite component",
            ))
        }
    }

    fn matrix(self, value: &Value<'_>, invert: bool) -> Result<DMat4, ImportError> {
        Ok(match self {
            Self::Transform => {
                let matrix = matrix(value)?;
                if invert { matrix.inverse() } else { matrix }
            }
            Self::Orient => DMat4::from_quat(orientation(value, invert)?),
            Self::Translate | Self::AxisTranslate(_) => {
                DMat4::from_translation(self.vector(value, invert)?.into())
            }
            Self::Scale | Self::AxisScale(_) => {
                DMat4::from_scale(self.vector(value, invert)?.into())
            }
            Self::AxisRotate(axis) => {
                DMat4::from_quat(axis_quat(axis, self.vector(value, invert)?[axis]))
            }
            Self::Euler(axes, _) => {
                let radians = self.vector(value, invert)?;
                let [a, b, c] = axes.map(|axis| axis_quat(axis, radians[axis]));
                DMat4::from_quat(a * b * c)
            }
        })
    }

    fn animated(
        self,
        entries: &[(Value<'_>, Value<'_>)],
        base: &Value<'_>,
        invert: bool,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Step, ImportError> {
        let mut times = budget.array(entries.len(), "OpenUSD frame times")?;
        let mut translation = [0.0; 3];
        let mut rotation = DQuat::IDENTITY;
        let mut scale = [1.0; 3];
        let values = if matches!(self, Self::Orient) {
            rotation = orientation(base, invert)?;
            let mut values = budget.array(entries.len(), "OpenUSD rotation samples")?;
            for (time, value) in entries {
                checkpoint(times.len(), ctx)?;
                times.push(scalar(time)?);
                values.push(
                    orientation(value, invert)?
                        .to_array()
                        .map(|value| value as f32),
                );
            }
            MotionValues::Orient(values)
        } else {
            let mut values = budget.array(entries.len(), "OpenUSD transform samples")?;
            let default = self.vector(base, invert)?;
            for (time, value) in entries {
                checkpoint(times.len(), ctx)?;
                times.push(scalar(time)?);
                values.push(vec3(self.vector(value, invert)?)?.to_array());
            }
            match self {
                Self::Translate | Self::AxisTranslate(_) => {
                    translation = default;
                    MotionValues::Translate(values)
                }
                Self::Scale | Self::AxisScale(_) => {
                    scale = default;
                    MotionValues::Scale(values)
                }
                Self::Euler(axes, order) => {
                    let [a, b, c] = axes.map(|axis| axis_quat(axis, default[axis]));
                    rotation = a * b * c;
                    MotionValues::Euler(order, values)
                }
                Self::AxisRotate(axis) => {
                    rotation = axis_quat(axis, default[axis]);
                    MotionValues::Euler(EulerOrder::Xyz, values)
                }
                _ => return Err(invalid("unsupported animated transform operation")),
            }
        };
        if times.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid(
                "transform time samples must be strictly increasing",
            ));
        }
        let value = AuthoredTransform64::Trs {
            translation,
            rotation: rotation.to_array(),
            scale,
        };
        if !value.is_valid() || !value.to_f32().is_valid() {
            return Err(invalid("animated transform is not a finite Scene TRS"));
        }
        Ok(Step {
            value,
            motion: Some(Motion { times, values }),
        })
    }
}

pub(crate) fn read(
    prim: &Prim<'_>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Transform, ImportError> {
    read_ops(prim, false, budget, ctx)
}

pub(crate) fn read_ops(
    prim: &Prim<'_>,
    joint_local: bool,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Transform, ImportError> {
    let mut transform = Transform {
        reset: false,
        steps: Vec::new(),
    };
    let Some(order) = prim.value("xformOpOrder") else {
        return Ok(transform);
    };
    let (reset, active) = active_ops(order, ctx)?;
    let local = |row: &Row<'_, '_>| {
        row.text()
            .is_some_and(|name| name.ends_with(":baoziJointLocal"))
    };
    let use_local = joint_local
        && (reset || prim.value("baozi:kinematicParent").is_some())
        && active_ops(order, ctx)?.1.any(|row| local(&row));
    transform.reset = reset && !use_local;
    let count = prim
        .properties
        .iter()
        .filter(|p| p.name.starts_with("xformOp:"))
        .count();
    budget.charge_arrays(&[(count, size_of::<(&str, &Value<'_>)>() * 2)])?;
    let mut values = HashMap::new();
    try_reserve_map(&mut values, count, "OpenUSD transform properties")?;
    for (index, property) in prim.properties.iter().enumerate() {
        checkpoint(index, ctx)?;
        if property.name.starts_with("xformOp:")
            && let Some(value) = &property.value
            && values.insert(property.name.as_ref(), value).is_some()
        {
            return Err(invalid("duplicate transform property"));
        }
    }
    let mut matrix = DMat4::IDENTITY;
    let mut steps = Vec::new();
    let mut sample_name = String::new();
    for (index, name) in active.enumerate() {
        checkpoint(index, ctx)?;
        if use_local && !local(&name) {
            continue;
        }
        let name = name
            .text()
            .ok_or_else(|| invalid("xformOpOrder entries must be tokens"))?;
        let inverse = name.strip_prefix("!invert!");
        let invert = inverse.is_some();
        let name = inverse.unwrap_or(name);
        let Some(op) = Op::parse(name, invert) else {
            ctx.recover(
                "usd.xform_op",
                format!("unsupported transform operation {name:?}"),
                None,
            )?;
            continue;
        };
        sample_name.clear();
        sample_name.push_str(name);
        sample_name.push_str(".timeSamples");
        let samples = match values.get(sample_name.as_str()) {
            Some(Value::Dictionary(samples)) => samples.as_slice(),
            Some(_) => return Err(invalid("xform time samples must be a dictionary")),
            None => &[],
        };
        let base = values
            .get(name)
            .copied()
            .or_else(|| samples.first().map(|entry| &entry.1));
        let Some(base) = base else {
            ctx.recover(
                "usd.xform_op",
                format!("transform operation {name:?} has no value"),
                None,
            )?;
            continue;
        };
        if !samples.is_empty() {
            if matches!(op, Op::Transform) || invert && matches!(op, Op::Scale | Op::AxisScale(_)) {
                ctx.recover(
                    "usd.xform_animation",
                    format!("operation {name:?} has interpolation that the scene cannot represent"),
                    None,
                )?;
            } else {
                if matrix != DMat4::IDENTITY {
                    push(&mut steps, static_step(matrix)?, budget)?;
                    matrix = DMat4::IDENTITY;
                }
                push(
                    &mut steps,
                    op.animated(samples, base, invert, budget, ctx)?,
                    budget,
                )?;
                continue;
            }
        }
        matrix *= op.matrix(base, invert)?;
    }
    if matrix != DMat4::IDENTITY || steps.is_empty() {
        push(&mut steps, static_step(matrix)?, budget)?;
    }
    transform.steps = steps;
    Ok(transform)
}

pub(crate) fn active_ops<'a, 'data>(
    order: &'a Value<'data>,
    ctx: &ImportContext<'_>,
) -> Result<(bool, impl Iterator<Item = Row<'a, 'data>> + use<'a, 'data>), ImportError> {
    let order = order
        .rows()
        .ok_or_else(|| invalid("xformOpOrder must be an array"))?;
    let mut start = 0;
    for (scanned, row) in (0..order.len()).rev().enumerate() {
        checkpoint(scanned, ctx)?;
        if order.at(row).text() == Some("!resetXformStack!") {
            start = row + 1;
            break;
        }
    }
    Ok((
        start != 0,
        (start..order.len()).map(move |row| order.at(row)),
    ))
}

fn static_step(matrix: DMat4) -> Result<Step, ImportError> {
    let value = to_scene_transform(matrix)?;
    Ok(Step {
        value,
        motion: None,
    })
}

pub(crate) fn to_scene_matrix(value: DMat4) -> Result<Mat4, ImportError> {
    Ok(to_scene_transform(value)?.to_f32().to_matrix())
}

pub(crate) fn to_scene_transform(value: DMat4) -> Result<AuthoredTransform64, ImportError> {
    let result = AuthoredTransform64::Matrix(value.to_cols_array_2d());
    if result.is_valid() && result.to_f32().is_valid() {
        Ok(result)
    } else {
        Err(invalid("transform is not a finite affine Scene matrix"))
    }
}

pub(crate) fn matrix<'a, 'data: 'a>(
    value: impl Into<Row<'a, 'data>>,
) -> Result<DMat4, ImportError> {
    let value = value.into();
    // USD row-vector matrices become column-vector matrices by transposition.
    if let Row::Mat4d(values) = value {
        if !values.iter().copied().all(f64::is_finite) {
            return Err(invalid("expected a finite numeric value"));
        }
        return Ok(DMat4::from_cols_array(values));
    }
    let rows = value
        .components()
        .ok_or_else(|| invalid("expected a matrix tuple"))?;
    if rows.len() != 4 {
        return Err(invalid("expected four matrix rows"));
    }
    Ok(DMat4::from_cols_array_2d(&[
        tuple(rows.at(0))?,
        tuple(rows.at(1))?,
        tuple(rows.at(2))?,
        tuple(rows.at(3))?,
    ]))
}

pub(crate) fn scalar<'a, 'data: 'a>(value: impl Into<Row<'a, 'data>>) -> Result<f64, ImportError> {
    value
        .into()
        .number()
        .filter(|value| value.is_finite())
        .ok_or_else(|| invalid("expected a finite numeric value"))
}

pub(crate) fn tuple<'a, 'data: 'a, const N: usize>(
    value: impl Into<Row<'a, 'data>>,
) -> Result<[f64; N], ImportError> {
    let entries = value
        .into()
        .components()
        .filter(|entries| entries.len() == N)
        .ok_or_else(|| invalid(format_args!("expected a tuple with {N} numeric components")))?;
    let mut out = [0.0; N];
    for (component, value) in out.iter_mut().zip(entries.iter()) {
        *component = scalar(value)?;
    }
    Ok(out)
}

pub(crate) fn orientation<'a, 'data: 'a>(
    value: impl Into<Row<'a, 'data>>,
    invert: bool,
) -> Result<DQuat, ImportError> {
    let [w, x, y, z] = tuple(value)?;
    let peak = [w, x, y, z].into_iter().map(f64::abs).fold(0.0, f64::max);
    if peak == 0.0 {
        return Err(invalid("zero quaternion in transform"));
    }
    let sign = if invert { -1.0 } else { 1.0 };
    Ok(DQuat::from_xyzw(sign * x / peak, sign * y / peak, sign * z / peak, w / peak).normalize())
}

fn axis_quat(axis: usize, radians: f64) -> DQuat {
    DQuat::from_axis_angle([DVec3::X, DVec3::Y, DVec3::Z][axis], radians)
}

pub(crate) fn vec3(value: [f64; 3]) -> Result<Vec3, ImportError> {
    let result = Vec3::from(value.map(|value| value as f32));
    if result.is_finite() {
        Ok(result)
    } else {
        Err(invalid("vector exceeds the finite scene range"))
    }
}

pub(crate) fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(1024) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
