//! Deterministic model-space UV charting and square atlas packing.

use crate::budget::overflow;
use crate::csg::CsgControl;
use crate::mesh::PolyMesh;
use crate::recipe::surface::MAX_BAKE_RESOLUTION;
use crate::{ModelError, ModelErrorKind, ModelLedger};

mod charts;
mod contact;
mod gap;
mod packing;
mod predicates;
mod sort;
mod surface;
#[cfg(test)]
mod tests;
mod validation;

pub(crate) use predicates::orient_robust;
pub(crate) use sort::{sort_chunks, sort_chunks_polling};

type UvTriangle = [[f32; 2]; 3];
const UNASSIGNED: usize = usize::MAX;

/// Projects the mesh's delivered triangles into deterministic, padded UV0 islands.
///
/// Each chart uses an orthonormal projection in mesh-local meters, and the atlas
/// applies one uniform scale to the charts. An isolated triangle may stretch
/// by the rounding allowance if it would otherwise collapse in the atlas.
/// UVs include `gutter_px` of padding on each side of each island at `resolution`.
/// At supported bake resolutions, island spacing also accounts for bilinear mip 2.
/// The angle limit in `0..=180` degrees applies to both the seed and neighboring
/// normals. Material boundaries are always chart seams. The resolution must
/// exceed twice the gutter width.
///
/// The returned island IDs are compact in first-appearance order, indexed by face
/// index and then by [`PolyMesh::triangulate_face`] order. Faces that need two UVs at
/// one corner are split on their delivered diagonals, preserving the order and
/// vertex IDs of the delivered triangles. Errors leave the mesh untouched.
pub fn auto_uv(
    mesh: &mut PolyMesh,
    angle_threshold_deg: f64,
    resolution: u32,
    gutter_px: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    auto_uv_weighted(
        mesh,
        angle_threshold_deg,
        resolution,
        gutter_px,
        None,
        ledger,
        control,
    )
}

/// Packs with optional linear density multipliers indexed by input polygon face.
/// Positive finite priorities are clamped to `1..=4`. Different priorities split
/// charts, then each chart scales by its priority.
/// Retries with uniform density if weighted packing cannot fit or preserve area.
pub(crate) fn auto_uv_weighted(
    mesh: &mut PolyMesh,
    angle_threshold_deg: f64,
    resolution: u32,
    gutter_px: u32,
    priorities: Option<&[f64]>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    control.check()?;
    let atlas = Atlas::new(resolution, gutter_px)?;
    if !(0.0..=180.0).contains(&angle_threshold_deg) {
        return Err(invalid(
            "auto_uv angle_threshold_deg must be within 0..=180",
        ));
    }
    let mut work = Work {
        ledger,
        control,
        until_poll: 0,
    };
    let priorities = varying_priorities(priorities, mesh.faces.len(), &mut work)?;
    let surface = surface::Surface::read(mesh, &mut work)?;
    if surface.triangles.is_empty() {
        return Err(invalid("auto_uv requires at least one delivered triangle"));
    }
    let mut uvs = work.filled(surface.triangles.len(), [[0.0; 2]; 3])?;
    let mut validator = validation::Validator::new(uvs.len(), &mut work)?;
    let mut packer = packing::Packer::new(atlas);
    let mut pack = |priorities, work: &mut Work<'_>| -> Result<charts::Charts, ModelError> {
        let mut charts =
            charts::Charts::grow(mesh, &surface, angle_threshold_deg, priorities, work)?;
        loop {
            let layout = packer.pack(&charts.bounds, work)?;
            for (index, (uv, &chart)) in uvs.iter_mut().zip(&charts.islands).enumerate() {
                work.step(1)?;
                *uv = layout.place(chart, charts.bounds[chart], charts.projected[index]);
            }
            let split = match validator.check(&uvs, &charts.islands, &surface, atlas, true, work)? {
                Ok(()) => return Ok(charts),
                Err(validation::Invalid::Degenerate) => {
                    // Repair all winding losses seen in this packing pass before repacking.
                    let mut changed = false;
                    for &triangle in &validator.degenerate {
                        changed |= charts.preserve_area(triangle, mesh, &surface, work)?;
                    }
                    changed
                }
                Err(validation::Invalid::Overlap(first, second)) => {
                    charts.split(first.max(second), mesh, &surface, work)?
                }
                Err(validation::Invalid::Atlas) => false,
            };
            if !split {
                return Err(ModelError::new(
                    ModelErrorKind::PrecisionCollapse,
                    "auto_uv could not preserve triangle area, injectivity, or atlas padding at f32 precision",
                ));
            }
        }
    };
    let mut charts = match pack(priorities, &mut work) {
        Err(error)
            if priorities.is_some()
                && matches!(
                    error.kind,
                    ModelErrorKind::InvalidRecipe | ModelErrorKind::PrecisionCollapse
                ) =>
        {
            pack(None, &mut work)?
        }
        result => result?,
    };
    charts.compact_ids(&mut work)?;
    mesh.install_uv_atlas(
        &surface.offsets,
        |i| (surface.triangles[i].local, uvs[i]),
        work.ledger,
        control,
    )?;
    Ok(charts.islands)
}

fn varying_priorities<'a>(
    priorities: Option<&'a [f64]>,
    faces: usize,
    work: &mut Work<'_>,
) -> Result<Option<&'a [f64]>, ModelError> {
    let Some(priorities) = priorities else {
        return Ok(None);
    };
    if priorities.len() != faces {
        return Err(invalid("auto_uv requires one priority per input face"));
    }
    let Some(&first) = priorities.first() else {
        return Ok(None);
    };
    let mut varying = false;
    for &priority in priorities {
        work.step(1)?;
        if !priority.is_finite() || priority <= 0.0 {
            return Err(invalid("auto_uv priorities must be finite and positive"));
        }
        varying |= clamped_priority(priority) != clamped_priority(first);
    }
    Ok(varying.then_some(priorities))
}

fn clamped_priority(priority: f64) -> f64 {
    priority.clamp(1.0, 4.0)
}

/// Returns compact, delivered-triangle island IDs if UV0 is a usable padded atlas.
/// A chart may have either orientation, provided all its triangles agree. Adjacent
/// triangles with matching endpoint UVs form one island. Require material seams
/// on input imported from outside the compiler. The outside boundary must have
/// at least `gutter_px` pixels of clearance. Different islands must leave room
/// for both gutters and mip sampling at supported bake resolutions.
pub(crate) fn existing_islands(
    mesh: &PolyMesh,
    resolution: u32,
    gutter_px: u32,
    require_material_seams: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Vec<usize>>, ModelError> {
    control.check()?;
    let atlas = Atlas::new(resolution, gutter_px)?;
    let mut work = Work {
        ledger,
        control,
        until_poll: 0,
    };
    let surface = surface::Surface::read(mesh, &mut work)?;
    if surface.triangles.is_empty() {
        return Ok(None);
    }
    let mut uvs = work.vec(surface.triangles.len())?;
    for triangle in &surface.triangles {
        work.step(1)?;
        uvs.push(triangle.corners(mesh).map(|corner| corner.uv0));
    }
    let Some(islands) = surface.uv_islands(require_material_seams, &mut work)? else {
        return Ok(None);
    };
    let mut validator = validation::Validator::new(uvs.len(), &mut work)?;
    let valid = validator
        .check(&uvs, &islands, &surface, atlas, false, &mut work)?
        .is_ok();
    control.check()?;
    Ok(valid.then_some(islands))
}

/// Padding radius for atlas dilation and bilinear mip 2 sampling at bake resolutions.
/// Mip 2 reaches one four-pixel texel away. Base texel centers add 1.5 pixels
/// along each axis, with a possible partial block on a non-power-of-two axis.
pub(crate) fn dilation_px(resolution: u32, gutter_px: u32) -> u32 {
    if !(64..=MAX_BAKE_RESOLUTION).contains(&resolution) {
        return gutter_px;
    }
    let mip_reach = (std::f64::consts::SQRT_2 * (5.5 + f64::from(resolution % 4))).ceil() as u32;
    gutter_px.max(mip_reach)
}

#[derive(Clone, Copy)]
struct Atlas {
    resolution: u32,
    gutter: u32,
    spacing: u32,
}

impl Atlas {
    fn new(resolution: u32, gutter: u32) -> Result<Self, ModelError> {
        if gutter
            .checked_mul(2)
            .is_none_or(|padding| padding >= resolution)
        {
            return Err(invalid(
                "auto_uv resolution must leave room for content and the requested gutter_px",
            ));
        }
        Ok(Self {
            resolution,
            gutter,
            spacing: gutter + dilation_px(resolution, gutter),
        })
    }

    fn content(self) -> u32 {
        self.resolution - 2 * self.gutter
    }

    /// The trailing spacer is virtual, so box separation does not add an outer margin.
    fn packing_side(self) -> u32 {
        self.content() + self.spacing
    }
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

struct Work<'a> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'a>,
    until_poll: usize,
}

impl Work<'_> {
    fn step(&mut self, steps: usize) -> Result<(), ModelError> {
        if steps >= self.until_poll {
            self.control.check()?;
            self.until_poll = 256;
        }
        self.until_poll = self.until_poll.saturating_sub(steps);
        self.ledger.charge_work(steps)
    }

    fn sort<T: Copy>(
        &mut self,
        values: &mut [T],
        scratch: &mut Vec<T>,
        compare: impl Fn(&T, &T) -> std::cmp::Ordering,
    ) -> Result<(), ModelError> {
        sort_chunks(values, scratch, compare, self.ledger, self.control)
    }

    fn vec<T>(&mut self, capacity: usize) -> Result<Vec<T>, ModelError> {
        self.ledger.charge_buffer(capacity, size_of::<T>())?;
        let mut result = Vec::new();
        result.try_reserve_exact(capacity).map_err(|_| overflow())?;
        Ok(result)
    }

    fn filled<T: Copy>(&mut self, len: usize, value: T) -> Result<Vec<T>, ModelError> {
        let mut result = self.vec(len)?;
        while result.len() < len {
            let count = (len - result.len()).min(256);
            self.step(count)?;
            result.resize(result.len() + count, value);
        }
        Ok(result)
    }

    fn push<T>(&mut self, values: &mut Vec<T>, value: T) -> Result<(), ModelError> {
        if values.len() == values.capacity() {
            let additional = values.len().max(4);
            self.ledger.charge_buffer(additional, size_of::<T>())?;
            values
                .try_reserve_exact(additional)
                .map_err(|_| overflow())?;
        }
        values.push(value);
        Ok(())
    }
}
