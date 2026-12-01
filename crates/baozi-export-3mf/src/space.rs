use baozi_core::{AuthoredTransform, Axis, FrontFaceWinding, Handedness, Mat4, Scene, UvOrigin};

use baozi_export::{ExportContext, ExportError};

pub(super) struct Space {
    pub(super) unit: &'static str,
    pub(super) reverse_winding: bool,
    pub(super) flip_v: bool,
    scale: f64,
    lanes: [(usize, i8); 3],
}

impl Space {
    pub(super) fn plan(scene: &Scene, ctx: &mut ExportContext<'_>) -> Result<Self, ExportError> {
        let source = scene.space;
        let mut missing = Vec::new();
        if !scene.meshes.is_empty() {
            for (absent, name) in [
                (source.handedness.is_none(), "handedness"),
                (source.up_axis.is_none(), "up axis"),
                (source.front_axis.is_none(), "front axis"),
                (source.unit_scale_to_meters.is_none(), "unit scale"),
                (source.front_face_winding.is_none(), "front-face winding"),
            ] {
                if absent {
                    missing.push(name);
                }
            }
        }
        if !missing.is_empty() {
            ctx.warn_loss(
                "3mf.unknown_space",
                format!(
                    "assumed 3MF conventions for unspecified {}",
                    missing.join(", ")
                ),
            )?;
        }
        let (unit, scale) = match source.unit_scale_to_meters.unwrap_or(1.0) {
            1e-6 => ("micron", 1.0),
            1e-3 => ("millimeter", 1.0),
            1e-2 => ("centimeter", 1.0),
            0.0254 => ("inch", 1.0),
            0.3048 => ("foot", 1.0),
            1.0 => ("meter", 1.0),
            scale => {
                ctx.warn_loss("3mf.units", format!("3MF cannot declare {scale} meters per scene unit, so lengths were rescaled to meters"))?;
                ("meter", scale)
            }
        };
        let mut up = source.up_axis.unwrap_or(Axis::PosZ);
        let mut front = source.front_axis.unwrap_or(Axis::NegY);
        if !up.is_orthogonal_to(front) {
            // Honor the known axis when the other axis would coincide with its 3MF default.
            if source.up_axis.is_some() {
                front = if up == front { Axis::NegZ } else { Axis::PosZ };
            } else {
                up = if up == front { Axis::PosY } else { Axis::NegY };
            }
        }
        let side = if source.handedness == Some(Handedness::LeftHanded) {
            -1.0
        } else {
            1.0
        };
        let right = (up.as_vec3().cross(front.as_vec3()) * side)
            .to_array()
            .map(|v| v as i8);
        let lanes = [right, front.components().map(|v| -v), up.components()].map(|axis| {
            axis.into_iter()
                .enumerate()
                .find(|&(_, sign)| sign != 0)
                .expect("signed scene axis")
        });
        Ok(Self {
            unit,
            // The signed basis already reflects geometry when handedness changes.
            reverse_winding: source.front_face_winding == Some(FrontFaceWinding::Clockwise),
            flip_v: source.uv_origin == Some(UvOrigin::TopLeft),
            scale,
            lanes,
        })
    }

    pub(super) fn position(&self, source: [f64; 3]) -> Result<[f64; 3], ExportError> {
        let target = self
            .lanes
            .map(|(lane, sign)| source[lane] * f64::from(sign) * self.scale);
        if !target.iter().all(|value| value.is_finite()) {
            return Err(ExportError::invalid_data(
                "3MF position overflows in output units",
            ));
        }
        Ok(target)
    }

    pub(super) fn transform(&self, source: AuthoredTransform) -> Result<Option<Mat4>, ExportError> {
        if source == AuthoredTransform::IDENTITY {
            return Ok(None);
        }
        let matrix = source.to_matrix().to_cols_array_2d();
        let [x, y, z, _] = matrix[3];
        let translation = self.position([x, y, z].map(f64::from))?;
        let mut target = Mat4::IDENTITY.to_cols_array_2d();
        for (col, (source_col, col_sign)) in self.lanes.into_iter().enumerate() {
            for (row, (source_row, row_sign)) in self.lanes.into_iter().enumerate() {
                target[col][row] = matrix[source_col][source_row] * f32::from(col_sign * row_sign);
            }
            target[3][col] = translation[col] as f32;
        }
        let target = Mat4::from_cols_array_2d(target);
        if !target.is_finite() {
            return Err(ExportError::invalid_data(
                "3MF placement overflows in output units",
            ));
        }
        Ok(Some(target))
    }
}
