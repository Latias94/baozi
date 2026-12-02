//! Decode COLLADA translate, rotate, scale, matrix, lookat and skew elements.
//! Each result is one local transform. The scene reader postmultiplies static
//! entries in XML order or preserves them as nested slots for animation.

use baozi_core::{AuthoredTransform, Mat4, Quat, Vec3};
use baozi_import::ImportError;
use baozi_import::util::number::parse_f64;

use crate::{invalid, xml::Element};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Matrix,
    Translate,
    Rotate,
    Scale,
    Lookat,
    Skew,
}

impl Kind {
    pub(crate) fn count(self) -> usize {
        match self {
            Self::Matrix => 16,
            Self::Translate | Self::Scale => 3,
            Self::Rotate => 4,
            Self::Lookat => 9,
            Self::Skew => 7,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Transform {
    pub(crate) kind: Kind,
    pub(crate) values: [f64; 16],
    pub(crate) translation_scale: f64,
}

impl Transform {
    pub(crate) fn read(
        element: Element<'_>,
        translation_scale: f64,
    ) -> Result<Option<Self>, ImportError> {
        let kind = match element.name() {
            "matrix" => Kind::Matrix,
            "translate" => Kind::Translate,
            "rotate" => Kind::Rotate,
            "scale" => Kind::Scale,
            "lookat" => Kind::Lookat,
            "skew" => Kind::Skew,
            _ => return Ok(None),
        };
        let mut values = [0.0; 16];
        let mut tokens = element.text().split_ascii_whitespace();
        for value in &mut values[..kind.count()] {
            *value = tokens
                .next()
                .and_then(|value| parse_f64(value).ok())
                .filter(|value| value.is_finite())
                .ok_or_else(|| {
                    invalid(format_args!(
                        "{} transform requires {} finite values",
                        element.name(),
                        kind.count()
                    ))
                })?;
        }
        if tokens.next().is_some() {
            return Err(invalid(format_args!(
                "too many values in {} transform",
                element.name()
            )));
        }
        Ok(Some(Self {
            kind,
            values,
            translation_scale,
        }))
    }

    pub(crate) fn authored(self) -> Result<AuthoredTransform, ImportError> {
        let values = self.values;
        let triple = |start: usize| [values[start], values[start + 1], values[start + 2]];
        let translation = |value| value * self.translation_scale;
        let transform = match self.kind {
            Kind::Translate => trs(
                Vec3::from(triple(0).map(|value| translation(value) as f32)),
                Quat::IDENTITY,
                Vec3::ONE,
            ),
            Kind::Scale => trs(
                Vec3::ZERO,
                Quat::IDENTITY,
                Vec3::from(triple(0).map(|value| value as f32)),
            ),
            Kind::Rotate => {
                let axis = unit(triple(0))
                    .or_else(|| (values[3] == 0.0).then_some([1.0, 0.0, 0.0]))
                    .ok_or_else(|| invalid("rotation axis has zero length"))?;
                let half = 0.5 * values[3].rem_euclid(720.0).to_radians();
                let (sin, cos) = half.sin_cos();
                let [x, y, z] = axis.map(|value| value * sin);
                trs(
                    Vec3::ZERO,
                    Quat::from_array([x, y, z, cos].map(|value| value as f32)),
                    Vec3::ONE,
                )
            }
            Kind::Matrix => {
                // COLLADA serializes matrix rows. Scale only the translation
                // column before converting to Baozi's column storage.
                let mut values = values;
                for lane in [3, 7, 11] {
                    values[lane] = translation(values[lane]);
                }
                let rows: [[f32; 4]; 4] = std::array::from_fn(|row| {
                    std::array::from_fn(|column| values[4 * row + column] as f32)
                });
                AuthoredTransform::Matrix(Mat4::from(rows).transpose())
            }
            Kind::Lookat => {
                let eye = triple(0);
                let target = triple(3);
                // Build a local-to-parent pose, not a view matrix. Local -Z
                // points at the target and the cross products preserve handedness.
                let backward = unit(std::array::from_fn(|i| eye[i] - target[i]))
                    .ok_or_else(|| invalid("lookat eye and target coincide"))?;
                let right = unit(cross(triple(6), backward))
                    .ok_or_else(|| invalid("lookat up is parallel to the viewing axis"))?;
                let up = cross(backward, right);
                let column = |[x, y, z]: [f64; 3], w| [x, y, z, w].map(|value| value as f32);
                AuthoredTransform::Matrix(Mat4::from([
                    column(right, 0.0),
                    column(up, 0.0),
                    column(backward, 0.0),
                    column(eye.map(translation), 1.0),
                ]))
            }
            Kind::Skew => {
                let rotation_axis =
                    unit(triple(1)).ok_or_else(|| invalid("skew rotation axis has zero length"))?;
                let translation_axis = unit(triple(4))
                    .ok_or_else(|| invalid("skew translation axis has zero length"))?;
                let projection: f64 = rotation_axis
                    .iter()
                    .zip(translation_axis)
                    .map(|(a, b)| a * b)
                    .sum();
                if projection.abs() > 1e-6 || values[0].abs() >= 90.0 {
                    return Err(invalid(
                        "skew requires orthogonal axes and an angle between -90 and 90 degrees",
                    ));
                }
                let amount = values[0].to_radians().tan();
                let mut matrix = Mat4::IDENTITY;
                // Add a rank-one shear. A point's projection onto the rotation
                // axis sets its displacement along the translation axis.
                for (column, direction) in matrix.columns[..3].iter_mut().zip(rotation_axis) {
                    for (coefficient, axis) in column[..3].iter_mut().zip(translation_axis) {
                        *coefficient += (axis * direction * amount) as f32;
                    }
                }
                AuthoredTransform::Matrix(matrix)
            }
        };
        if !transform.is_valid() || !transform.to_matrix().is_finite() {
            return Err(invalid(
                "transformation exceeds the finite affine matrix range",
            ));
        }
        Ok(transform)
    }
}

fn trs(translation: Vec3, rotation: Quat, scale: Vec3) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    }
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    // Rescale before taking the norm so even very large or small finite
    // authored axes can be normalized.
    let scale = v.into_iter().map(f64::abs).fold(0.0, f64::max);
    if scale == 0.0 || !scale.is_finite() {
        return None;
    }
    let v = v.map(|value| value / scale);
    let len = v[0].hypot(v[1]).hypot(v[2]);
    Some(v.map(|value| value / len))
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
