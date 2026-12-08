use super::arithmetic::require;
use super::{Dim, Ty, TypeError, Typed, Val, math};

const ANGLE: Ty = Ty::Number(Dim::ANGLE);
const FLOAT: Ty = Ty::Number(Dim::FLOAT);

#[derive(Clone, Copy)]
pub(super) enum Rotation {
    Rpy,
    AxisAngle,
    Quat,
}

impl Rotation {
    pub(super) fn named(name: &str) -> Option<Self> {
        match name {
            "rpy" => Some(Self::Rpy),
            "axis_angle" => Some(Self::AxisAngle),
            "quat" => Some(Self::Quat),
            _ => None,
        }
    }

    pub(super) fn signature<'a>(
        self,
        name: &str,
        args: impl ExactSizeIterator<Item = &'a Ty>,
    ) -> Result<Ty, TypeError> {
        self.check_signature(name, args).map_err(|error| {
            let arguments = match self {
                Self::Rpy => "angle, angle, angle",
                Self::AxisAngle => "[float; 3], angle",
                Self::Quat => "float, float, float, float",
            };
            error.with_signature(format_args!("{name}({arguments}) -> [angle; 3]"))
        })
    }

    fn check_signature<'a>(
        self,
        name: &str,
        args: impl ExactSizeIterator<Item = &'a Ty>,
    ) -> Result<Ty, TypeError> {
        let axis_types = [Ty::Array(Box::new(FLOAT), Some(3)), ANGLE];
        let expected: &[Ty] = match self {
            Self::Rpy => &[ANGLE; 3],
            Self::AxisAngle => &axis_types,
            Self::Quat => &[FLOAT; 4],
        };
        if expected.len() != args.len() {
            return Err(TypeError::new(
                "bzi.invalid_arity",
                format!(
                    "`{name}` expects {} arguments, found {}",
                    expected.len(),
                    args.len()
                ),
            ));
        }
        for (expected, actual) in expected.iter().zip(args) {
            require(expected, actual)?;
        }
        Ok(Ty::Array(Box::new(ANGLE), Some(3)))
    }

    pub(super) fn eval(self, name: &str, args: Vec<Typed>) -> Result<Typed, TypeError> {
        let ty = self.signature(name, args.iter().map(|arg| &arg.ty))?;
        let angles = match (self, args.as_slice()) {
            (Self::Rpy, [roll, pitch, yaw]) => [
                roll.value.number()?,
                pitch.value.number()?,
                yaw.value.number()?,
            ],
            (Self::AxisAngle, [axis, angle]) => {
                let Val::Array(axis) = &axis.value else {
                    return Err(TypeError::invalid_value());
                };
                let [x, y, z] = axis.as_slice() else {
                    return Err(TypeError::invalid_value());
                };
                let [x, y, z] = normalized([x.number()?, y.number()?, z.number()?], "axis")?;
                let half = angle.value.number()? * 0.5;
                let sin = math::sin_deg(half)?;
                euler_xyz([x * sin, y * sin, z * sin, math::cos_deg(half)?])?
            }
            (Self::Quat, [x, y, z, w]) => euler_xyz(normalized(
                [
                    x.value.number()?,
                    y.value.number()?,
                    z.value.number()?,
                    w.value.number()?,
                ],
                "quaternion",
            )?)?,
            _ => return Err(TypeError::invalid_value()),
        };
        Ok(Typed {
            ty,
            value: Val::Array(angles.into_iter().map(Val::Number).collect()),
        })
    }
}

fn normalized<const N: usize>(values: [f64; N], kind: &str) -> Result<[f64; N], TypeError> {
    // Scale first so both very large and subnormal components can be normalized.
    let max = values
        .iter()
        .fold(0.0_f64, |max, value| max.max(value.abs()));
    if max == 0.0 {
        return Err(TypeError::new(
            "bzi.math_domain_error",
            format!("{kind} must be nonzero"),
        ));
    }
    let scaled = values.map(|value| value / max);
    let norm = math::sqrt(scaled.iter().map(|value| value * value).sum())?;
    Ok(scaled.map(|value| value / norm))
}

fn euler_xyz([x, y, z, w]: [f64; 4]) -> Result<[f64; 3], TypeError> {
    // R = Rz(yaw) Ry(pitch) Rx(roll). Homogeneous entries also work when
    // finite-precision normalization leaves the quaternion slightly off unit length.
    let (xx, yy, zz, ww) = (x * x, y * y, z * z, w * w);
    let r00 = (ww - zz) + (xx - yy);
    let r10 = 2.0 * (x * y + w * z);
    let neg_r20 = 2.0 * (w * y - x * z);
    let horizontal = math::hypot(r00, r10)?;
    if horizontal <= 4.0 * f64::EPSILON {
        // At either pitch pole, choose zero roll and put the remaining rotation in yaw.
        let r01 = 2.0 * (x * y - w * z);
        let r11 = (ww - xx) + (yy - zz);
        return Ok([0.0, 90.0_f64.copysign(neg_r20), math::atan2_deg(-r01, r11)?]);
    }
    let r21 = 2.0 * (y * z + w * x);
    let r22 = (ww - xx) + (zz - yy);
    Ok([
        math::atan2_deg(r21, r22)?,
        math::atan2_deg(neg_r20, horizontal)?,
        math::atan2_deg(r10, r00)?,
    ])
}
