//! Local-space projection and normalized pattern sampling for surface decals.

mod font;
mod pattern;
mod projection;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::Vec3D;
use crate::recipe::{DecalPattern, DecalProjection};

use self::{pattern::Pattern, projection::Projection};

/// Validated projector and pattern shared by all texels of one decal.
pub(crate) struct Decal<'a> {
    projection: Projection,
    pattern: Pattern<'a>,
}

impl<'a> Decal<'a> {
    /// Validates the recipe and prepares the pattern's bounded stroke geometry.
    pub(crate) fn new(
        projection: &'a DecalProjection,
        pattern: &'a DecalPattern,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        ledger.charge_work(2)?;
        Ok(Self {
            projection: Projection::new(projection)?,
            pattern: Pattern::new(pattern, ledger, control)?,
        })
    }

    /// Samples a local-space surface point and geometric normal.
    ///
    /// Colors are straight linear RGBA. A miss or fully transparent pattern
    /// sample leaves the receiving material untouched.
    pub(crate) fn sample(
        &self,
        position: Vec3D,
        normal: Vec3D,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<[f32; 4]>, ModelError> {
        control.check()?;
        ledger.charge_work(1)?;
        let Some(uv) = self.projection.uv(position, normal) else {
            return Ok(None);
        };
        Ok(self
            .pattern
            .sample(uv, ledger)?
            .filter(|color| color[3] > 0.0))
    }
}
