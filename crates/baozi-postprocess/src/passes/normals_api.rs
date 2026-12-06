use baozi_core::{Primitive, SceneSpace, TypedAttribute};

use super::{GenerateNormals, NormalMode};
use crate::passes::space;
use crate::{PassContext, PostProcessError};

impl GenerateNormals {
    /// Sets the smoothing mode.
    #[must_use]
    pub const fn with_mode(mut self, value: NormalMode) -> Self {
        self.mode = value;
        self
    }

    /// Sets whether authored normals are replaced when morph directions allow it.
    #[must_use]
    pub const fn with_overwrite(mut self, value: bool) -> Self {
        self.overwrite = value;
        self
    }

    /// Creates a pass that fills in missing normals using `mode`.
    pub const fn new(mode: NormalMode) -> Self {
        Self {
            mode,
            overwrite: false,
        }
    }

    /// Generates the normals for one primitive using the scene's coordinate convention.
    /// The primitive is borrowed, so callers installing replacement normals also manage its
    /// tangent and bitangent attributes.
    pub fn generate_for_primitive(
        &self,
        primitive: &Primitive,
        space: SceneSpace,
        context: &mut PassContext<'_>,
    ) -> Result<Option<TypedAttribute<[f32; 3]>>, PostProcessError> {
        let mut output = None;
        self.generate(
            std::iter::once((None, primitive)),
            self.min_dot()?,
            space::invert_cross_sign(space),
            None,
            context,
            |_, _, normals| {
                output = Some(normals);
                Ok(())
            },
        )?;
        Ok(output)
    }

    pub(super) fn min_dot(&self) -> Result<Option<f64>, PostProcessError> {
        match self.mode {
            NormalMode::Flat => Ok(None),
            NormalMode::Smooth { max_angle_radians } => {
                if !(0.0..=std::f32::consts::PI).contains(&max_angle_radians) {
                    return Err(PostProcessError::invalid(
                        "normal smoothing angle must be in [0, pi]",
                    ));
                }
                let angle = f64::from(max_angle_radians).min(std::f64::consts::PI);
                Ok(Some(angle.cos() - 4.0 * f64::EPSILON))
            }
        }
    }
}
