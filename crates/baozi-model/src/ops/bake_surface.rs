//! Local-metric edge wear and ambient occlusion for covered atlas texels.

mod ao;
mod bvh;
mod wear;

#[cfg(test)]
mod tests;

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, is_finite};
use crate::mesh::PolyMesh;
use crate::ops::surface_atlas::SurfaceTriangle;
use crate::recipe::{CavityAoSpec, EdgeWearSpec};

use self::{ao::AmbientOcclusion, wear::EdgeWear};

/// Prepared geometry for a single source mesh, in its local metric space.
pub(crate) struct SurfaceBaker {
    wear: Option<EdgeWear>,
    ao: Option<AmbientOcclusion>,
}

impl SurfaceBaker {
    /// Validates the wear and cavity parameters and indexes the requested source geometry.
    ///
    /// Pass the mesh before UV chart splits so wear follows its original logical
    /// edges. Triangle IDs are the indices of `triangles` in raster order.
    pub(crate) fn new(
        mesh: &PolyMesh,
        triangles: &[SurfaceTriangle],
        wear: Option<&EdgeWearSpec>,
        ao: Option<&CavityAoSpec>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        if let Some(wear) = wear {
            EdgeWear::validate(wear)?;
        }
        if let Some(ao) = ao {
            AmbientOcclusion::validate(ao)?;
        }

        let mut work = Work::new(ledger, control);
        let wear = match wear {
            Some(spec) => EdgeWear::new(mesh, spec, &mut work)?,
            None => None,
        };
        let ao = ao
            .map(|spec| AmbientOcclusion::new(triangles, spec, &mut work))
            .transpose()?;
        control.check()?;
        Ok(Self { wear, ao })
    }

    /// Returns `[wear blend weight, AO visibility]`, both in `0..=1`.
    ///
    /// Use the covered triangle's local position and geometric normal. The
    /// neutral values are zero wear and full visibility.
    pub(crate) fn sample(
        &self,
        triangle: usize,
        position: Vec3D,
        normal: Vec3D,
        pixel: [usize; 2],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<[f32; 2], ModelError> {
        control.check()?;
        if !is_finite(position) {
            return Err(invalid("surface bake sample position must be finite"));
        }
        let mut work = Work::new(ledger, control);
        let wear = match &self.wear {
            Some(wear) => wear.sample(position, &mut work)?,
            None => 0.0,
        };
        let visibility = match &self.ao {
            Some(ao) => ao.sample(triangle, position, normal, pixel, &mut work)?,
            None => 1.0,
        };
        Ok([wear, visibility])
    }
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn in_unit_interval(value: f32) -> bool {
    (0.0..=1.0).contains(&value)
}

/// Bills bake work before each step and buffers before their reservation.
struct Work<'a, 'c> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'c>,
    until_poll: usize,
}

impl<'a, 'c> Work<'a, 'c> {
    fn new(ledger: &'a mut ModelLedger, control: CsgControl<'c>) -> Self {
        Self {
            ledger,
            control,
            until_poll: 256,
        }
    }

    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        if count >= self.until_poll {
            self.control.check()?;
            self.until_poll = 256;
        }
        self.until_poll = self.until_poll.saturating_sub(count);
        self.ledger.charge_bake_work(count)
    }

    fn vec<T>(&mut self, capacity: usize) -> Result<Vec<T>, ModelError> {
        let mut buffer = Vec::new();
        self.reserve(&mut buffer, capacity)?;
        Ok(buffer)
    }

    fn reserve<T>(&mut self, buffer: &mut Vec<T>, additional: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_buffer(additional, size_of::<T>())?;
        buffer.try_reserve_exact(additional).map_err(|_| overflow())
    }

    fn empty_slots<T>(&mut self, count: usize) -> Result<Vec<Option<T>>, ModelError> {
        self.step(count)?;
        let mut slots = self.vec(count)?;
        slots.resize_with(count, || None);
        Ok(slots)
    }
}
