//! Deterministic orthographic projection of static scene appearance into a packed atlas.

mod bake;
mod budget;
mod clone_budget;
mod config;
mod geometry;
mod material;
mod normal;
mod raster;
mod sampling;
mod shelf;
mod staging;
mod uv;

pub use config::{MultiviewViewInput, ProjectMultiviewConfig, ProjectedViewImage, ProjectionView};

use baozi_core::{Image, Scene};

use crate::{PassContext, PostProcessError, PostProcessPass};

type ImageDecoder = dyn for<'a> Fn(&Image, usize, &PassContext<'a>) -> Result<ProjectedViewImage, PostProcessError>
    + Send
    + Sync;

/// Bakes static scene appearance from registered orthographic views.
///
/// Geometry uses the default preview's authored rest placement, including instance transforms
/// and ancestor visibility. Alpha masks use the original material's coverage, and blended
/// materials retain their appearance and are excluded from the opaque depth buffers.
/// Emissive surfaces still occlude when their appearance is preserved.
/// Surface primitives must be triangulated before this pass.
/// Visible placements with skins, active morphs, or animated geometry or materials require
/// a baked pose.
///
/// Inputs for a view share the same framing. Optional maps use normalized image coordinates
/// when their dimensions differ from the albedo image. Unobserved normal texels use the
/// neutral tangent-space normal. A projected normal map needs the primitive's tangent basis.
/// A primitive with another tangent-space binding, including one on a material variant, cannot
/// receive a projected normal map.
///
/// Original UV channels and material-variant overrides are retained. A draw with variants keeps
/// its vertex-color multiplier for all variants, including the projected base material.
/// On failure or cancellation, no edits are committed to the scene.
#[non_exhaustive]
pub struct ProjectMultiviewPass {
    config: ProjectMultiviewConfig,
    image_decoder: Option<Box<ImageDecoder>>,
}

impl ProjectMultiviewPass {
    /// Creates an orthographic projection pass with the supplied configuration.
    pub fn new(config: ProjectMultiviewConfig) -> Self {
        Self {
            config,
            image_decoder: None,
        }
    }

    /// Returns the projection configuration.
    pub fn config(&self) -> &ProjectMultiviewConfig {
        &self.config
    }

    /// Installs a decoder for original material images other than PNG and 8-bit pixel data.
    /// The callback receives the remaining working-memory budget and the pass context.
    #[must_use]
    pub fn with_image_decoder(
        mut self,
        decoder: impl for<'a> Fn(
            &Image,
            usize,
            &PassContext<'a>,
        ) -> Result<ProjectedViewImage, PostProcessError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.image_decoder = Some(Box::new(decoder));
        self
    }
}

impl PostProcessPass for ProjectMultiviewPass {
    fn name(&self) -> &'static str {
        "project_multiview"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        self.config.validate()
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        bake::run(scene, &self.config, self.image_decoder.as_deref(), context)
    }
}
