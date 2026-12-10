use baozi_core::{SharedBytes, ortho_camera::OrthoView};

use crate::{PostProcessError, PostProcessErrorKind};

/// One of the six canonical orthographic projection directions.
pub type ProjectionView = OrthoView;

/// Validated top-row-first, straight-alpha RGBA8 source pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProjectedViewImage {
    width: u32,
    height: u32,
    pixels: SharedBytes,
}

impl ProjectedViewImage {
    /// Creates an image after checking nonzero dimensions and the exact RGBA8 byte length.
    pub fn from_rgba8(
        width: u32,
        height: u32,
        pixels: SharedBytes,
    ) -> Result<Self, PostProcessError> {
        let expected = usize::try_from(width)
            .ok()
            .zip(usize::try_from(height).ok())
            .and_then(|(width, height)| width.checked_mul(height))
            .and_then(|count| count.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(pixels.len()) {
            return Err(PostProcessError::invalid(
                "projected view image must contain exactly width * height * 4 RGBA8 bytes",
            ));
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Returns the image width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Returns the image height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Borrows the top-row-first straight-alpha RGBA8 pixels.
    pub fn pixels(&self) -> &SharedBytes {
        &self.pixels
    }
}

/// Registered albedo pixels and optional per-view camera-space normals and roughness.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MultiviewViewInput {
    view: ProjectionView,
    albedo: ProjectedViewImage,
    normal: Option<ProjectedViewImage>,
    roughness: Option<ProjectedViewImage>,
}

impl MultiviewViewInput {
    /// Registers albedo pixels for one canonical view.
    pub fn new(view: ProjectionView, albedo: ProjectedViewImage) -> Self {
        Self {
            view,
            albedo,
            normal: None,
            roughness: None,
        }
    }

    /// Adds camera-space normal-map pixels for the same view.
    #[must_use]
    pub fn with_normal(mut self, normal: ProjectedViewImage) -> Self {
        self.normal = Some(normal);
        self
    }

    /// Adds roughness pixels for the same view.
    #[must_use]
    pub fn with_roughness(mut self, roughness: ProjectedViewImage) -> Self {
        self.roughness = Some(roughness);
        self
    }

    /// Returns the canonical view direction.
    pub const fn view(&self) -> ProjectionView {
        self.view
    }

    /// Returns the required albedo image.
    pub fn albedo(&self) -> &ProjectedViewImage {
        &self.albedo
    }

    /// Returns the optional camera-space normal image.
    pub fn normal(&self) -> Option<&ProjectedViewImage> {
        self.normal.as_ref()
    }

    /// Returns the optional roughness image.
    pub fn roughness(&self) -> Option<&ProjectedViewImage> {
        self.roughness.as_ref()
    }
}

/// Budgets and texture parameters for deterministic multiview projection.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProjectMultiviewConfig {
    views: Vec<MultiviewViewInput>,
    resolution: u32,
    dilation_px: u32,
    blend_exponent: f32,
    preserve_emissive: bool,
    background_chroma_key: Option<u8>,
    max_peak_bytes: usize,
    max_raster_pixels: u64,
}

impl ProjectMultiviewConfig {
    /// Creates a configuration with finite default memory and raster budgets.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends one registered view.
    #[must_use]
    pub fn with_view(mut self, input: MultiviewViewInput) -> Self {
        self.views.push(input);
        self
    }

    /// Appends registered views in iterator order.
    #[must_use]
    pub fn with_views(mut self, inputs: impl IntoIterator<Item = MultiviewViewInput>) -> Self {
        self.views.extend(inputs);
        self
    }

    /// Sets the square atlas size in the inclusive range `128..=4096`.
    #[must_use]
    pub const fn with_resolution(mut self, resolution: u32) -> Self {
        self.resolution = resolution;
        self
    }

    /// Sets the island-safe dilation radius in pixels.
    #[must_use]
    pub const fn with_dilation_px(mut self, dilation_px: u32) -> Self {
        self.dilation_px = dilation_px;
        self
    }

    /// Sets the finite positive facing-weight exponent.
    #[must_use]
    pub fn with_blend_exponent(mut self, exponent: f32) -> Self {
        self.blend_exponent = exponent;
        self
    }

    /// Controls whether emissive material appearance is retained.
    #[must_use]
    pub const fn with_preserve_emissive(mut self, preserve: bool) -> Self {
        self.preserve_emissive = preserve;
        self
    }

    /// Enables an opt-in RGB tolerance against the top-left border color.
    #[must_use]
    pub const fn with_background_chroma_key(mut self, tolerance: Option<u8>) -> Self {
        self.background_chroma_key = tolerance;
        self
    }

    /// Sets the peak scratch-plus-output byte ceiling.
    #[must_use]
    pub const fn with_max_peak_bytes(mut self, bytes: usize) -> Self {
        self.max_peak_bytes = bytes;
        self
    }

    /// Sets the total raster work ceiling, including view and atlas rasterization and dilation.
    #[must_use]
    pub const fn with_max_raster_pixels(mut self, pixels: u64) -> Self {
        self.max_raster_pixels = pixels;
        self
    }

    /// Returns the registered views in caller-provided order.
    pub fn views(&self) -> &[MultiviewViewInput] {
        &self.views
    }

    /// Returns the square atlas size.
    pub const fn resolution(&self) -> u32 {
        self.resolution
    }

    /// Returns the island-safe dilation radius.
    pub const fn dilation_px(&self) -> u32 {
        self.dilation_px
    }

    /// Returns the facing-weight exponent.
    pub const fn blend_exponent(&self) -> f32 {
        self.blend_exponent
    }

    /// Returns whether emissive appearance is preserved.
    pub const fn preserve_emissive(&self) -> bool {
        self.preserve_emissive
    }

    /// Returns the optional border chroma-key tolerance.
    pub const fn background_chroma_key(&self) -> Option<u8> {
        self.background_chroma_key
    }

    /// Returns the peak working-memory byte ceiling.
    pub const fn max_peak_bytes(&self) -> usize {
        self.max_peak_bytes
    }

    /// Returns the aggregate raster-pixel ceiling.
    pub const fn max_raster_pixels(&self) -> u64 {
        self.max_raster_pixels
    }

    pub(super) fn validate(&self) -> Result<(), PostProcessError> {
        if !(1..=6).contains(&self.views.len()) {
            return Err(PostProcessError::invalid(
                "multiview projection requires between one and six unique views",
            ));
        }
        let mut seen = [false; 6];
        for input in &self.views {
            let index = view_index(input.view)?;
            if std::mem::replace(&mut seen[index], true) {
                return Err(PostProcessError::invalid(format!(
                    "duplicate multiview projection direction: {:?}",
                    input.view
                )));
            }
        }
        if !(128..=4096).contains(&self.resolution) {
            return Err(PostProcessError::invalid(
                "multiview projection resolution must be in 128..=4096",
            ));
        }
        if !self.blend_exponent.is_finite() || self.blend_exponent <= 0.0 {
            return Err(PostProcessError::invalid(
                "multiview blend exponent must be finite and positive",
            ));
        }
        if self.max_peak_bytes == 0 || self.max_raster_pixels == 0 {
            return Err(PostProcessErrorKind::LimitExceeded(
                "multiview projection budgets must be nonzero".into(),
            )
            .into());
        }
        let mut bytes = 0;
        for image in self.views.iter().flat_map(MultiviewViewInput::images) {
            bytes = super::budget::add(bytes, image.pixels.len())?;
        }
        if bytes > self.max_peak_bytes {
            return Err(super::budget::exhausted("input image memory"));
        }
        Ok(())
    }
}

impl MultiviewViewInput {
    pub(super) fn images(&self) -> impl Iterator<Item = &ProjectedViewImage> {
        std::iter::once(&self.albedo)
            .chain(self.normal.as_ref())
            .chain(self.roughness.as_ref())
    }
}

impl Default for ProjectMultiviewConfig {
    fn default() -> Self {
        Self {
            views: Vec::new(),
            resolution: 1024,
            dilation_px: 8,
            blend_exponent: 4.0,
            preserve_emissive: true,
            background_chroma_key: None,
            max_peak_bytes: 256 * 1024 * 1024,
            max_raster_pixels: 256_000_000,
        }
    }
}

pub(super) fn view_index(view: ProjectionView) -> Result<usize, PostProcessError> {
    Ok(match view {
        ProjectionView::Front => 0,
        ProjectionView::Back => 1,
        ProjectionView::Left => 2,
        ProjectionView::Right => 3,
        ProjectionView::Top => 4,
        ProjectionView::Bottom => 5,
        _ => return Err(PostProcessError::invalid("unsupported orthographic view")),
    })
}
