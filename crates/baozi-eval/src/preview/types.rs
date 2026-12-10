use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::{error, fmt};

use baozi_core::ImageId;

use crate::{EvalError, audit::ContactAuditReport};

/// Surface coloring used by the diagnostic renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PreviewMode {
    /// Neutral clay lit by warm key, cool fill, and rim lighting.
    #[default]
    Clay,
    /// World-space surface normals encoded as RGB.
    Normals,
    /// Bright triangle edges on a dark, depth-tested fill.
    Wireframe,
    /// Distinct colors for meshlet partitions, modulated by clay lighting.
    Meshlets,
    /// Base color factors and optional pre-decoded base-color/diffuse textures with light directional shading.
    Albedo,
    /// Materials under the selected lighting style, with optional decoded textures.
    Shaded,
    /// Physical contact and clearance evidence from the scene contact audit.
    Contact,
    /// Flat colors identifying individual visible mesh occurrences, with an optional legend.
    PartId,
    /// Clay lighting with high-contrast silhouettes and depth breaks.
    EdgeHighlight,
    /// Linear grayscale depth, scaled per panel to its framing bounds.
    /// Visible surfaces range from 40 (far) to 255 (near or zero span), against an opaque black background.
    /// This mode omits display guides and shading effects.
    Depth,
}

impl PreviewMode {
    pub(super) fn samples_vertex_normals(self) -> bool {
        matches!(
            self,
            Self::Clay | Self::Normals | Self::Albedo | Self::Meshlets | Self::EdgeHighlight
        )
    }

    pub(super) fn supports_ssao(self) -> bool {
        matches!(
            self,
            Self::Clay | Self::Albedo | Self::Shaded | Self::Contact | Self::EdgeHighlight
        )
    }
}

/// Lighting style used by [`PreviewMode::Shaded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ShadingStyle {
    /// Metallic-roughness lighting with the preview's studio lights or environment.
    #[default]
    Pbr,
    /// Three bands of cel shading with warm shadows and a grazing rim light.
    Toon,
    /// A neutral ceramic studio finish in camera space that replaces lit base color.
    Matcap,
}

/// A validated, tightly packed RGBA8 texture with the top row first.
///
/// RGB bytes are interpreted according to the material binding, typically as sRGB.
/// Alpha bytes are always linear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewTexture {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba: Vec<u8>,
}

impl PreviewTexture {
    /// Takes ownership of RGBA8 pixels. Both dimensions must be nonzero and the
    /// buffer must contain exactly four bytes per pixel.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, PreviewError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if width == 0 || height == 0 || expected != Some(rgba.len()) {
            return Err(PreviewError::InvalidTexture);
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Caller-provided image data for albedo and shaded previews, keyed by scene image ID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewTextures {
    /// Decoded RGBA8 images, borrowed by the renderer without copying the pixels.
    pub images: BTreeMap<ImageId, PreviewTexture>,
    /// Images explicitly marked unavailable. This takes precedence over `images`.
    pub unsupported_images: BTreeSet<ImageId>,
}

/// Direction from which an orthographic panel views the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PreviewView {
    /// Looks toward the asset from its declared front axis.
    Front,
    /// Looks toward the asset from its rear.
    Back,
    /// Looks toward the asset from its left.
    Left,
    /// Looks toward the asset from its right.
    Right,
    /// Looks down along the declared up axis.
    Top,
    /// Looks up from beneath the asset.
    Bottom,
    /// Looks from above the front-right corner.
    Iso,
    /// Looks from above the back-right corner.
    IsoBack,
    /// Looks toward the scene at the given angles in its declared axes.
    Orbit {
        /// Rotation from front toward right in thousandths of a degree, within ±180,000.
        azimuth_millideg: i32,
        /// Angle above the horizontal plane in thousandths of a degree, within ±90,000.
        elevation_millideg: i32,
    },
}

impl PreviewView {
    /// Creates an orbit view from degrees, rounded to the nearest thousandth of a degree.
    ///
    /// Azimuth must be finite and within ±180°, and elevation must be finite and within ±90°.
    pub fn orbit_deg(azimuth_deg: f64, elevation_deg: f64) -> Result<Self, PreviewError> {
        if !(-180.0..=180.0).contains(&azimuth_deg) || !(-90.0..=90.0).contains(&elevation_deg) {
            return Err(Self::orbit_error());
        }
        Ok(Self::Orbit {
            azimuth_millideg: (azimuth_deg * 1000.0).round() as i32,
            elevation_millideg: (elevation_deg * 1000.0).round() as i32,
        })
    }

    pub(super) fn validate(self) -> Result<(), PreviewError> {
        if let Self::Orbit {
            azimuth_millideg,
            elevation_millideg,
        } = self
            && (!(-180_000..=180_000).contains(&azimuth_millideg)
                || !(-90_000..=90_000).contains(&elevation_millideg))
        {
            return Err(Self::orbit_error());
        }
        Ok(())
    }

    fn orbit_error() -> PreviewError {
        PreviewError::InvalidConfig(
            "orbit requires azimuth within ±180° and elevation within ±90°".into(),
        )
    }

    /// Returns the uppercase name of the view. An orbit's panel label also includes its angles.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Front => "FRONT",
            Self::Back => "BACK",
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
            Self::Top => "TOP",
            Self::Bottom => "BOTTOM",
            Self::Iso => "ISO",
            Self::IsoBack => "ISO-BACK",
            Self::Orbit { .. } => "ORBIT",
        }
    }
}

/// Arrangement of the orthographic panels in a preview image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum PreviewLayout {
    /// Front and right across the top, top and isometric across the bottom.
    #[default]
    Quad,
    /// Engineering views in reading order: front, right, top, and isometric.
    OrthoQuad,
    /// One view occupying the whole image.
    Single(PreviewView),
}

/// Limits checked before allocating image buffers or expanding placements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreviewBudget {
    /// Maximum output width in pixels.
    pub max_width: u32,
    /// Maximum output height in pixels.
    pub max_height: u32,
    /// Maximum estimated bytes for rendering, including owned pose and contact work in wide modes.
    /// Defaults to 128 MiB.
    pub max_memory_bytes: usize,
    /// Maximum candidate triangle count across all placements, including section cut expansion.
    pub max_triangles: usize,
    /// Maximum vertex count across all placements, including points, lines, and section cut expansion.
    pub max_vertices: usize,
    /// Maximum number of visible placements, including unplaced mesh fallbacks.
    pub max_instances: usize,
}

impl PreviewBudget {
    /// Sets the maximum output width in pixels.
    #[must_use]
    pub const fn with_max_width(mut self, value: u32) -> Self {
        self.max_width = value;
        self
    }

    /// Sets the maximum output height in pixels.
    #[must_use]
    pub const fn with_max_height(mut self, value: u32) -> Self {
        self.max_height = value;
        self
    }

    /// Sets the working memory limit in bytes.
    #[must_use]
    pub const fn with_max_memory_bytes(mut self, value: usize) -> Self {
        self.max_memory_bytes = value;
        self
    }

    /// Sets the maximum candidate triangle count.
    #[must_use]
    pub const fn with_max_triangles(mut self, value: usize) -> Self {
        self.max_triangles = value;
        self
    }

    /// Sets the maximum expanded vertex count.
    #[must_use]
    pub const fn with_max_vertices(mut self, value: usize) -> Self {
        self.max_vertices = value;
        self
    }

    /// Sets the maximum visible placement count.
    #[must_use]
    pub const fn with_max_instances(mut self, value: usize) -> Self {
        self.max_instances = value;
        self
    }
}

impl Default for PreviewBudget {
    fn default() -> Self {
        Self {
            max_width: 2048,
            max_height: 2048,
            max_memory_bytes: 128 * 1024 * 1024,
            max_triangles: 2_000_000,
            max_vertices: 2_000_000,
            max_instances: 10_000,
        }
    }
}

/// Output dimensions, visual options, and resource limits for a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreviewConfig {
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Arrangement of the orthographic views.
    pub layout: PreviewLayout,
    /// Surface coloring used in every panel.
    pub mode: PreviewMode,
    /// Lighting style for lit surfaces in [`PreviewMode::Shaded`]. Defaults to [`ShadingStyle::Pbr`].
    pub shading_style: ShadingStyle,
    /// Draws a depth-tested grid when the world ground plane is near the geometry.
    pub show_grid: bool,
    /// Draws the view label, projected world axes and PartId legend when the panel has room.
    pub show_overlay: bool,
    /// Draws metric X × Y × Z dimensions of the framed geometry and a scale bar when there is room.
    pub show_dimensions: bool,
    /// Draws metric rulers, scene X × Y × Z dimensions, and contact audit callouts.
    pub show_vlm_hud: bool,
    /// Enables depth-buffer ambient occlusion in Clay, Albedo, Shaded and Contact. Off by default.
    pub ssao: bool,
    /// Tints visible backfaces without changing which surfaces are counted.
    pub highlight_backfaces: bool,
    /// Uses procedural studio environment lighting with [`ShadingStyle::Pbr`]. Off by default.
    pub studio_ibl: bool,
    /// Limits checked before allocating render buffers.
    pub budget: PreviewBudget,
}

impl PreviewConfig {
    pub(super) const fn displays_dimensions(&self) -> bool {
        self.show_dimensions || self.show_vlm_hud
    }

    pub(super) fn uses_wide_pose(&self) -> bool {
        self.displays_dimensions()
            || matches!(
                self.mode,
                PreviewMode::Shaded | PreviewMode::Contact | PreviewMode::PartId
            )
    }

    /// Creates a 512×512 single-view preview with the default visual options and budget.
    #[must_use]
    pub fn single(view: PreviewView) -> Self {
        Self::default()
            .with_layout(PreviewLayout::Single(view))
            .with_width(512)
            .with_height(512)
    }

    /// Sets the output width in pixels.
    #[must_use]
    pub const fn with_width(mut self, value: u32) -> Self {
        self.width = value;
        self
    }

    /// Sets the output height in pixels.
    #[must_use]
    pub const fn with_height(mut self, value: u32) -> Self {
        self.height = value;
        self
    }

    /// Sets the arrangement of orthographic views.
    #[must_use]
    pub const fn with_layout(mut self, value: PreviewLayout) -> Self {
        self.layout = value;
        self
    }

    /// Sets the coloring of surface fragments.
    #[must_use]
    pub const fn with_mode(mut self, value: PreviewMode) -> Self {
        self.mode = value;
        self
    }

    /// Sets the lighting style for lit surfaces in [`PreviewMode::Shaded`].
    #[must_use]
    pub const fn with_shading_style(mut self, value: ShadingStyle) -> Self {
        self.shading_style = value;
        self
    }

    /// Sets the resource limits.
    #[must_use]
    pub const fn with_budget(mut self, value: PreviewBudget) -> Self {
        self.budget = value;
        self
    }

    /// Sets whether to draw the ground grid.
    #[must_use]
    pub const fn with_show_grid(mut self, value: bool) -> Self {
        self.show_grid = value;
        self
    }

    /// Sets whether to draw view labels and the orientation triads.
    #[must_use]
    pub const fn with_show_overlay(mut self, value: bool) -> Self {
        self.show_overlay = value;
        self
    }

    /// Sets whether to draw the metric dimensions and scale bar, independently of other overlays.
    #[must_use]
    pub const fn with_show_dimensions(mut self, value: bool) -> Self {
        self.show_dimensions = value;
        self
    }

    /// Sets whether to draw the metric and contact diagnostic HUD.
    #[must_use]
    pub const fn with_show_vlm_hud(mut self, value: bool) -> Self {
        self.show_vlm_hud = value;
        self
    }

    /// Sets whether supported preview modes darken occluded surfaces using the depth buffer.
    #[must_use]
    pub const fn with_ssao(mut self, value: bool) -> Self {
        self.ssao = value;
        self
    }

    /// Sets whether to tint visible backfaces.
    #[must_use]
    pub const fn with_highlight_backfaces(mut self, value: bool) -> Self {
        self.highlight_backfaces = value;
        self
    }

    /// Sets whether [`ShadingStyle::Pbr`] uses the scene-aligned studio environment.
    #[must_use]
    pub const fn with_studio_ibl(mut self, value: bool) -> Self {
        self.studio_ibl = value;
        self
    }
}

impl Default for PreviewConfig {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 1024,
            layout: PreviewLayout::Quad,
            mode: PreviewMode::Clay,
            shading_style: ShadingStyle::default(),
            show_grid: true,
            show_overlay: true,
            show_dimensions: false,
            show_vlm_hud: false,
            ssao: false,
            highlight_backfaces: true,
            studio_ibl: false,
            budget: PreviewBudget::default(),
        }
    }
}

/// A preview could not be produced.
#[derive(Debug)]
#[non_exhaustive]
pub enum PreviewError {
    /// Scene data or a sampled pose could not be evaluated.
    Eval(EvalError),
    /// The requested dimensions, view, or inspection options are invalid.
    InvalidConfig(String),
    /// Texture dimensions or RGBA8 byte count are invalid.
    InvalidTexture,
    /// Rendering would exceed a resource limit.
    BudgetExceeded {
        /// Name of the dimension, placement, geometry, or memory resource.
        resource: &'static str,
        /// Required amount, saturated at `usize::MAX` on arithmetic overflow.
        requested: usize,
        /// Configured limit for the resource.
        limit: usize,
    },
    /// An operation observed a cancellation request.
    Cancelled,
}

impl From<EvalError> for PreviewError {
    fn from(error: EvalError) -> Self {
        match error {
            EvalError::Cancelled => Self::Cancelled,
            other => Self::Eval(other),
        }
    }
}

impl fmt::Display for PreviewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Eval(error) => error.fmt(formatter),
            Self::InvalidConfig(message) => write!(formatter, "invalid preview config: {message}"),
            Self::InvalidTexture => {
                formatter.write_str("invalid RGBA8 preview texture dimensions or byte count")
            }
            Self::BudgetExceeded {
                resource,
                requested,
                limit,
            } => {
                write!(
                    formatter,
                    "preview {resource} budget exceeded: requested {requested}, limit {limit}"
                )
            }
            Self::Cancelled => formatter.write_str("preview rendering cancelled"),
        }
    }
}

impl error::Error for PreviewError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Eval(error) => Some(error),
            _ => None,
        }
    }
}

/// Opaque pixels in tightly packed, top-to-bottom RGBA8 row order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PreviewImage {
    /// Number of pixels per row.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
    /// Row-major red, green, blue, and alpha bytes with no row padding.
    pub rgba: Vec<u8>,
}

/// Viewport and depth-tested surface coverage for one panel.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PanelReport {
    /// Viewing direction.
    pub view: PreviewView,
    /// Uppercase label for the viewing direction, with angles in degrees for orbit views.
    pub label: Cow<'static, str>,
    /// Left edge in output pixels.
    pub x: u32,
    /// Top edge in output pixels.
    pub y: u32,
    /// Viewport width excluding dividers.
    pub width: u32,
    /// Viewport height excluding dividers.
    pub height: u32,
    /// Number of pixels with a visible surface fragment, before drawing guides.
    pub covered_pixels: usize,
    /// Number of covered pixels whose visible face points away from the camera.
    pub backfacing_pixels: usize,
}

/// Geometry and pixel counts before adding visual guides or labels.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct CoverageReport {
    /// Whether there are zero primitives across visible placements and the unplaced fallback.
    pub is_empty_scene: bool,
    /// Nondegenerate triangles submitted across placements, counted once for all views.
    pub rendered_triangles: usize,
    /// Triangles that sampled at least one decoded image in an albedo or shaded panel.
    /// Each triangle is counted once across all panels, including samples discarded by alpha masking.
    pub textured_triangles: usize,
    /// Submitted albedo or shaded triangles with at least one supported binding whose
    /// image, usable UVs, or sampling layout was unavailable, counted once across all panels.
    pub fallback_texture_triangles: usize,
    /// Submitted shaded, lit triangles that used a geometric normal for at least one corner.
    pub fallback_normal_triangles: usize,
    /// Submitted shaded triangles whose normal maps needed a frame from UV derivatives
    /// or an orthogonal tangent fallback.
    pub fallback_tangent_triangles: usize,
    /// Submitted shaded triangles with unsupported material layers or models, or whose
    /// blend or transmission is approximated by sorted compositing.
    pub approximated_material_triangles: usize,
    /// Mesh instance placements that submitted at least one triangle.
    pub rendered_instances: usize,
    /// Mesh instance records with visible owners, including batches with zero placements.
    pub visible_mesh_instances: usize,
    /// Mesh instance records with a hidden owner or ancestor in the sampled pose.
    pub hidden_instances: usize,
    /// Unplaced meshes that submitted triangles when the scene had no mesh instance records.
    pub unplaced_meshes_rendered: usize,
    /// Visible point primitives counted across placements.
    pub unrendered_point_primitives: usize,
    /// Point elements in those primitives, counted in corner order.
    pub unrendered_points: usize,
    /// Visible line primitives counted across placements.
    pub unrendered_line_primitives: usize,
    /// Segments in those primitives, including closing segments in loops.
    pub unrendered_line_segments: usize,
    /// Triangles discarded because their corners span zero area in render coordinates.
    pub skipped_degenerate_triangles: usize,
    /// Polygon faces discarded because their topology or geometry could not form a valid fan.
    pub skipped_polygon_faces: usize,
    /// Source surface faces submitted with reflected winding, counted once per placement.
    pub reflected_faces: usize,
    /// World-space center subtracted from evaluated vertices before narrowing to `f32`.
    pub recenter_offset_world: [f64; 3],
    /// Number of pixels with a visible surface fragment across all panels.
    pub covered_pixel_count: usize,
    /// Number of pixels showing a section cap across all panels, before transparency and guides.
    pub section_cap_pixels: usize,
    /// Number of output pixels, including dividers, guides, and background.
    pub total_pixel_count: usize,
    /// Number of covered pixels whose visible face points away from its panel camera.
    pub backfacing_pixel_count: usize,
    /// World-space minimum over visible vertices, including points and lines.
    pub bounds_min: Option<[f64; 3]>,
    /// World-space maximum over visible vertices, including points and lines.
    pub bounds_max: Option<[f64; 3]>,
    /// World-space minimum used to frame the panels before section clipping.
    pub framed_bounds_min: Option<[f64; 3]>,
    /// World-space maximum used to frame the panels before section clipping.
    pub framed_bounds_max: Option<[f64; 3]>,
}

/// The selected preview settings and observed geometry and pixel coverage.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PreviewReport {
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Surface coloring used for the render.
    pub mode: PreviewMode,
    /// Arrangement of the rendered views.
    pub layout: PreviewLayout,
    /// Aggregate geometry and pixel coverage across panels.
    pub coverage: CoverageReport,
    /// Panels in reading order, from left to right and top to bottom.
    pub panels: Vec<PanelReport>,
    /// The physical contact report used to color a contact preview.
    pub contacts: Option<ContactAuditReport>,
}

/// Rendered pixels and their corresponding diagnostic report.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PreviewOutput {
    /// Preview pixels ready for display or encoding by a caller.
    pub image: PreviewImage,
    /// Diagnostic coverage for the rendered views.
    pub report: PreviewReport,
}
