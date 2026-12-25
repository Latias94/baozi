use baozi_core::{
    AuthoredTransform, AuthoredTransform64, Axis, Camera, CameraProjection, Light, LightKind,
    LocalAxes, Mat4,
};

use super::{Basis, SpaceMap, signed_axis};
use crate::{PassContext, PostProcessError};

impl SpaceMap {
    pub(super) fn transform_f64(
        &self,
        transform: AuthoredTransform64,
    ) -> Result<AuthoredTransform64, PostProcessError> {
        let converted = match transform {
            AuthoredTransform64::Trs {
                translation,
                rotation: [x, y, z, w],
                scale,
            } => {
                let [x, y, z] = self.basis.direction64([x, y, z]);
                let sign = if self.basis.reflected { -1.0 } else { 1.0 };
                AuthoredTransform64::Trs {
                    translation: self.point(translation),
                    rotation: [sign * x, sign * y, sign * z, w],
                    scale: self.basis.lanes.map(|lane| scale[lane]),
                }
            }
            AuthoredTransform64::Matrix(columns) => {
                AuthoredTransform64::Matrix(std::array::from_fn(|lane| {
                    if lane == 3 {
                        let [x, y, z, w] = columns[3];
                        let [x, y, z] = self.point([x, y, z]);
                        [x, y, z, w]
                    } else {
                        let [x, y, z, w] = columns[self.basis.lanes[lane]];
                        let sign = f64::from(self.basis.signs[lane]);
                        let [x, y, z] = self.basis.direction64([x, y, z]).map(|v| v * sign);
                        [x, y, z, w * sign / self.units]
                    }
                }))
            }
            _ => return Err(PostProcessError::invalid("unsupported local transform")),
        };
        if !converted.is_valid() || !converted.to_f32().is_valid() {
            return Err(PostProcessError::invalid(
                "invalid converted double-precision local transform",
            ));
        }
        Ok(converted)
    }

    pub(super) fn transform(
        &self,
        transform: AuthoredTransform,
    ) -> Result<AuthoredTransform, PostProcessError> {
        Ok(match transform {
            AuthoredTransform::Trs {
                translation,
                rotation,
                scale,
            } => AuthoredTransform::Trs {
                translation: self.point32(translation.into())?.into(),
                rotation: self.basis.quaternion(rotation.into()).into(),
                scale: self.basis.scale(scale.into()).into(),
            },
            AuthoredTransform::Matrix(matrix) => AuthoredTransform::Matrix(self.matrix(matrix)?),
            _ => return Err(PostProcessError::invalid("unsupported local transform")),
        })
    }

    pub(super) fn matrix(&self, matrix: Mat4) -> Result<Mat4, PostProcessError> {
        // Conjugate by diag(units * basis, 1). For affine matrices the unit ratio
        // cancels in the linear block and only affects translation.
        let input = matrix.columns;
        let [x, y, z, w] = input[3];
        let [tx, ty, tz] = self.point32([x, y, z])?;
        Ok(Mat4::from_cols_array_2d(std::array::from_fn(|col| {
            if col == 3 {
                return [tx, ty, tz, w];
            }
            let sign = f32::from(self.basis.signs[col]);
            let [x, y, z, w] = input[self.basis.lanes[col]];
            let [x, y, z] = self.basis.direction([x, y, z]).map(|v| v * sign);
            [x, y, z, (f64::from(w * sign) / self.units) as f32]
        })))
    }

    pub(super) fn convert_optics(
        &self,
        cameras: &mut [Camera],
        lights: &mut [Light],
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let length = |value: f32| (f64::from(value) * self.units) as f32;
        for camera in cameras {
            ctx.check_cancelled()?;
            let source = camera.projection;
            match &mut camera.projection {
                CameraProjection::Perspective { znear, zfar, .. } => {
                    *znear = length(*znear);
                    *zfar = zfar.map(length);
                }
                CameraProjection::Orthographic {
                    xmag,
                    ymag,
                    znear,
                    zfar,
                } => {
                    for extent in [xmag, ymag, znear, zfar] {
                        *extent = length(*extent);
                    }
                }
                _ => return Err(PostProcessError::invalid("unsupported camera projection")),
            }
            if !camera.is_valid() {
                camera.projection = source;
                return Err(PostProcessError::invalid(
                    "invalid camera after unit conversion",
                ));
            }
            camera.local_axes = self.basis.local_axes(camera.local_axes);
        }
        for light in lights {
            ctx.check_cancelled()?;
            let (kind, attenuation) = (light.kind, light.attenuation);
            match &mut light.kind {
                LightKind::Point { range } | LightKind::Spot { range, .. } => {
                    *range = range.map(length)
                }
                LightKind::Area { width, height } => {
                    *width = length(*width);
                    *height = length(*height);
                }
                LightKind::Directional | LightKind::Ambient => {}
                _ => return Err(PostProcessError::invalid("unsupported light kind")),
            }
            if let Some(coefficients) = &mut light.attenuation {
                coefficients.linear = (f64::from(coefficients.linear) / self.units) as f32;
                coefficients.quadratic =
                    (f64::from(coefficients.quadratic) / self.units / self.units) as f32;
            }
            if !light.is_valid() {
                (light.kind, light.attenuation) = (kind, attenuation);
                return Err(PostProcessError::invalid(
                    "invalid light after unit conversion",
                ));
            }
            light.local_axes = self.basis.local_axes(light.local_axes);
        }
        Ok(())
    }
}

impl Basis {
    pub(super) fn axis(self, axis: Axis) -> Axis {
        let source = axis.components();
        signed_axis(std::array::from_fn(|i| {
            source[self.lanes[i]] * self.signs[i]
        }))
    }

    fn local_axes(self, axes: LocalAxes) -> LocalAxes {
        LocalAxes {
            right: self.axis(axes.right),
            up: self.axis(axes.up),
            forward: self.axis(axes.forward),
        }
    }
}
