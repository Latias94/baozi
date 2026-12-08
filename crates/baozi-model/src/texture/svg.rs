//! Bounded SVG geometry and paint rasterization for generated textures.

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::texture::baked::BakedPixels;

mod geometry;
mod gradient;
mod outline;
mod paint;
mod scan;
mod scene;
mod syntax;
mod xml;

#[cfg(test)]
mod tests;

/// Rasterizes the supported SVG subset into top-left, straight-alpha sRGB pixels.
pub(crate) fn rasterize(
    text: &str,
    width: u32,
    height: u32,
    background: Option<[f32; 4]>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<BakedPixels, ModelError> {
    control.check()?;
    ledger.check_texture_dimensions(width, height)?;
    if width == 0 || height == 0 {
        return Err(invalid("raster dimensions must be nonzero"));
    }
    let background = background.unwrap_or_default();
    if !background
        .iter()
        .all(|channel| (0.0..=1.0).contains(channel))
    {
        return Err(invalid(
            "background RGBA channels must be finite and in [0, 1]",
        ));
    }
    let background = paint::premultiply(background);

    let mut resources = Resources::new(ledger, control);
    let document = xml::Document::parse(text, &mut resources)?;
    let grid = scan::Grid::new(width, height)?;
    let scene = scene::Scene::build(&document, grid, &mut resources)?;
    let mut pixels = BakedPixels::rectangular(width, height, [0; 4], resources.ledger, control)?;
    if let Err(error) = scan::render(&scene, grid, background, &mut pixels.data, &mut resources) {
        pixels.discard(resources.ledger);
        return Err(error);
    }
    Ok(pixels)
}

fn invalid(message: impl std::fmt::Display) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, format!("SVG {message}"))
}

fn limit(message: impl std::fmt::Display) -> ModelError {
    ModelError::new(ModelErrorKind::BudgetExceeded, format!("SVG {message}"))
}

fn sort_factor(count: usize) -> usize {
    (usize::BITS - count.leading_zeros()) as usize
}

/// Tracks temporary SVG allocations independently of the returned pixel buffer.
struct Resources<'ledger, 'control> {
    ledger: &'ledger mut ModelLedger,
    control: CsgControl<'control>,
    memory: usize,
    texture: usize,
}

impl<'ledger, 'control> Resources<'ledger, 'control> {
    fn new(ledger: &'ledger mut ModelLedger, control: CsgControl<'control>) -> Self {
        Self {
            ledger,
            control,
            memory: 0,
            texture: 0,
        }
    }

    fn push<T>(&mut self, values: &mut Vec<T>, value: T) -> Result<(), ModelError> {
        if values.len() == values.capacity() {
            let additional = values.capacity().max(4);
            self.reserve(values, additional)?;
        }
        values.push(value);
        Ok(())
    }

    fn reserve<T>(&mut self, values: &mut Vec<T>, additional: usize) -> Result<(), ModelError> {
        let spare = values.capacity() - values.len();
        let bytes = product(additional.saturating_sub(spare), size_of::<T>())?;
        let memory = self.memory.checked_add(bytes).ok_or_else(overflow)?;
        self.ledger.charge_memory(bytes)?;
        self.memory = memory;
        values.try_reserve_exact(additional).map_err(limit)
    }

    fn texture_buffer<T: Clone>(&mut self, count: usize, value: T) -> Result<Vec<T>, ModelError> {
        self.bake(count)?;
        let bytes = product(count, size_of::<T>())?;
        let texture = self.texture.checked_add(bytes).ok_or_else(overflow)?;
        self.ledger.charge_texture_scratch(bytes)?;
        self.texture = texture;
        let mut values = Vec::new();
        values.try_reserve_exact(count).map_err(limit)?;
        for chunk in (0..count).step_by(4096) {
            self.control.check()?;
            values.resize(chunk + (count - chunk).min(4096), value.clone());
        }
        Ok(values)
    }

    fn bake(&mut self, units: usize) -> Result<(), ModelError> {
        self.ledger.charge_bake_work(units)
    }
}

impl Drop for Resources<'_, '_> {
    fn drop(&mut self) {
        self.ledger.release_texture_bytes(self.texture);
        self.ledger.release_memory(self.memory);
    }
}
