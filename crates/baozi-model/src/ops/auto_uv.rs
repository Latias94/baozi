//! Deterministic model-space UV charting and square atlas packing.

use crate::budget::overflow;
use crate::csg::CsgControl;
use crate::mesh::PolyMesh;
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
/// applies one uniform scale to all charts. UVs are attached to the local geometry
/// and include `gutter_px` of padding on each side of each island at `resolution`.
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
    let surface = surface::Surface::read(mesh, &mut work)?;
    if surface.triangles.is_empty() {
        return Err(invalid("auto_uv requires at least one delivered triangle"));
    }
    let mut charts = charts::Charts::grow(mesh, &surface, angle_threshold_deg, &mut work)?;
    let mut uvs = work.filled(surface.triangles.len(), [[0.0; 2]; 3])?;
    let mut validator = validation::Validator::new(uvs.len(), &mut work)?;
    let mut packer = packing::Packer::new(atlas);
    loop {
        let layout = packer.pack(&charts.bounds, &mut work)?;
        for (i, (uv, &chart)) in uvs.iter_mut().zip(&charts.islands).enumerate() {
            work.step(1)?;
            *uv = layout.place(chart, charts.bounds[chart], charts.projected[i]);
        }
        let split =
            match validator.check(&uvs, &charts.islands, &surface, atlas, true, &mut work)? {
                Ok(()) => break,
                Err(validation::Invalid::Degenerate(triangle)) => {
                    charts.split(triangle, mesh, &surface, &mut work)?
                }
                Err(validation::Invalid::Overlap(a, b)) => {
                    charts.split(a.max(b), mesh, &surface, &mut work)?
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
    charts.compact_ids(&mut work)?;
    mesh.install_uv_atlas(
        &surface.offsets,
        |i| (surface.triangles[i].local, uvs[i]),
        work.ledger,
        control,
    )?;
    Ok(charts.islands)
}

/// Returns compact, delivered-triangle island IDs if UV0 is a usable padded atlas.
/// A chart may have either orientation, provided all its triangles agree. Adjacent
/// triangles sharing a material and matching endpoint UVs form one island. The
/// outside boundary must have at least `gutter_px` pixels of clearance. Different
/// islands must leave room for both gutters and the requested minimum sampling clearance.
pub(crate) fn existing_islands(
    mesh: &PolyMesh,
    resolution: u32,
    gutter_px: u32,
    minimum_gap_px: u32,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Vec<usize>>, ModelError> {
    control.check()?;
    let mut atlas = Atlas::new(resolution, gutter_px)?;
    atlas.spacing = atlas.spacing.max(minimum_gap_px);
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
    let Some(islands) = surface.uv_islands(&mut work)? else {
        return Ok(None);
    };
    let mut validator = validation::Validator::new(uvs.len(), &mut work)?;
    let valid = validator
        .check(&uvs, &islands, &surface, atlas, false, &mut work)?
        .is_ok();
    control.check()?;
    Ok(valid.then_some(islands))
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
            spacing: 2 * gutter,
        })
    }

    fn content(self) -> u32 {
        self.resolution - 2 * self.gutter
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
