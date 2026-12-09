//! Local-space projection and normalized pattern sampling for surface decals.

pub(crate) mod card;
mod font;
mod pattern;
mod projection;
mod sketch;
#[cfg(test)]
mod tests;

pub(crate) use font::supports_char;
pub(crate) use projection::Projection;
pub(crate) use sketch::validate_pattern_paint;

use std::sync::Arc;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::ResolvedImageSource;
use crate::math::{Vec3D, sub};
use crate::ops::surface_atlas::SurfaceTriangle;
use crate::recipe::{DecalPattern, DecalProjection};

use self::pattern::Pattern;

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
        (density, source): (u32, Option<Arc<ResolvedImageSource>>),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        ledger.charge_work(2)?;
        let projection = Projection::new(projection)?;
        Ok(Self {
            pattern: Pattern::new(
                pattern,
                &projection,
                (projection.raster_size(density), source),
                ledger,
                control,
            )?,
            projection,
        })
    }

    pub(crate) fn has_filtered_alpha(&self) -> bool {
        self.pattern.has_filtered_alpha()
    }

    pub(crate) fn discard(self, ledger: &mut ModelLedger) {
        self.pattern.discard(ledger);
    }

    /// Conservatively checks whether the projector can reach the triangle.
    pub(crate) fn may_target(&self, triangle: &SurfaceTriangle) -> bool {
        self.projection.may_target(triangle)
    }

    /// Estimates the distance between the font's baseline and cap line in atlas pixels.
    /// Returns `None` for blank lettering, other patterns, or an undefined footprint.
    pub(crate) fn glyph_height_pixels(
        &self,
        triangle: &SurfaceTriangle,
        resolution: u32,
    ) -> Option<f64> {
        let cap_height = self.pattern.cap_height_uv()?;
        let [a, b, c] = triangle.uv0.map(|p| p.map(f64::from));
        let [u1, v1] = [b[0] - a[0], b[1] - a[1]];
        let [u2, v2] = [c[0] - a[0], c[1] - a[1]];
        let det = u1 * v2 - u2 * v1;
        let [a, b, c] = triangle.positions;
        let [dv1, dv2] = [b, c].map(|p| self.projection.v_delta(sub(p, a)));
        // Invert the two atlas edges to get the gradient of projector V.
        let gradient = (v2 * dv1 - v1 * dv2).hypot(u1 * dv2 - u2 * dv1) / det.abs();
        let pixels = cap_height * f64::from(resolution) / gradient;
        (pixels.is_finite() && pixels > 0.0).then_some(pixels)
    }

    /// Samples a local-space surface point and geometric normal.
    ///
    /// Colors are straight linear RGBA. A miss or fully transparent pattern
    /// sample leaves the receiving material untouched.
    pub(crate) fn sample(
        &self,
        position: Vec3D,
        normal: Vec3D,
        footprint: Option<(&SurfaceTriangle, u32)>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<[f32; 4]>, ModelError> {
        control.check()?;
        ledger.charge_bake_work(1)?;
        let Some(uv) = self.projection.uv(position, normal) else {
            return Ok(None);
        };
        Ok(self
            .pattern
            .sample(
                uv,
                || {
                    footprint.map_or([[0.0; 2]; 2], |(triangle, resolution)| {
                        self.projection.uv_steps(position, triangle, resolution)
                    })
                },
                ledger,
                control,
            )?
            .filter(|color| color[3] > 0.0))
    }
}
