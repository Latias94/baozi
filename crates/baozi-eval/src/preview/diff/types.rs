use std::collections::BTreeMap;

use baozi_core::{Axis, FrontFaceWinding, Handedness, UvOrigin};

use crate::preview::{PreviewBudget, PreviewImage, PreviewLayout, PreviewView};

/// Surface data encoded by a comparison capture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualDiffMode {
    /// Unlit material, vertex, and texture color, with alpha cutouts.
    #[default]
    Albedo,
    /// Neutral shading from geometric normals, independent of material data.
    Clay,
    /// Authored canonical-space directions encoded as RGB, with geometric fallback for absent normals.
    Normals,
}

/// How a pair of scenes fits into each comparison viewport.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualFraming {
    /// Both scenes use the union of their visible, face-referenced metric bounds.
    #[default]
    SharedCanonicalUnion,
    /// Each scene is centered and scaled independently. Metric depth deltas are disabled.
    PerSceneFit,
}

/// Threshold profile for perceptual and geometric comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualDiffProfile {
    /// Tolerances for visually faithful conversion.
    #[default]
    Strict,
    /// More permissive tolerances for lossy geometry and texture processing.
    Lossy,
}

/// Inclusive pass thresholds applied to each panel with comparable data.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct VisualDiffThresholds {
    /// Minimum silhouette intersection over union.
    pub min_silhouette_iou: f32,
    /// Maximum far-from-boundary mismatch as a fraction of silhouette union.
    pub max_out_of_band_silhouette_ratio: f32,
    /// Maximum size of one 8-connected silhouette mismatch beyond the boundary tolerance.
    pub max_out_of_band_component_pixels: u64,
    /// Maximum 99th percentile depth difference divided by the shared bounds radius.
    pub max_depth_delta_p99_fraction: f32,
    /// Maximum proportion of compared pixels with different facing.
    pub max_backface_xor_ratio: f32,
    /// Maximum 99th percentile difference in CIEDE2000 units.
    pub max_delta_e_p99: f32,
    /// Maximum block mean difference in CIEDE2000 units.
    pub max_patch_delta_e: f32,
    /// Minimum mean block structural similarity.
    pub min_ssim: f32,
}

impl VisualDiffProfile {
    /// Returns the thresholds used by this profile.
    pub const fn thresholds(self) -> VisualDiffThresholds {
        match self {
            Self::Strict => VisualDiffThresholds {
                min_silhouette_iou: 0.985,
                max_out_of_band_silhouette_ratio: 0.002,
                max_out_of_band_component_pixels: 6,
                max_depth_delta_p99_fraction: 0.005,
                max_backface_xor_ratio: 0.002,
                max_delta_e_p99: 2.5,
                max_patch_delta_e: 5.0,
                min_ssim: 0.97,
            },
            Self::Lossy => VisualDiffThresholds {
                min_silhouette_iou: 0.96,
                max_out_of_band_silhouette_ratio: 0.01,
                max_out_of_band_component_pixels: 24,
                max_depth_delta_p99_fraction: 0.015,
                max_backface_xor_ratio: 0.01,
                max_delta_e_p99: 6.0,
                max_patch_delta_e: 10.0,
                min_ssim: 0.92,
            },
        }
    }
}

/// Dimensions, metric settings, and resource limits for a visual comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct VisualDiffConfig {
    /// Width of one complete layout, before composing the optional three-column image.
    pub width: u32,
    /// Height of one complete layout.
    pub height: u32,
    /// Single view or front, right, top, and isometric quad.
    pub layout: PreviewLayout,
    /// Surface data to capture and compare.
    pub mode: VisualDiffMode,
    /// Shared metric or independent framing.
    pub framing: VisualFraming,
    /// Thresholds for the verdict.
    pub profile: VisualDiffProfile,
    /// Chebyshev radius used for boundary tolerance and interior erosion.
    pub boundary_tolerance_px: u32,
    /// Include a diagnostic composite of both inputs and their differences.
    /// Its three-column width must fit [`PreviewBudget::max_width`].
    pub heatmap: bool,
    /// Combined resource limits, including the two sets of supplied decoded textures in albedo mode.
    pub budget: PreviewBudget,
}

impl Default for VisualDiffConfig {
    fn default() -> Self {
        Self {
            width: 512,
            height: 512,
            layout: PreviewLayout::Quad,
            mode: VisualDiffMode::Albedo,
            framing: VisualFraming::SharedCanonicalUnion,
            profile: VisualDiffProfile::Strict,
            boundary_tolerance_px: 1,
            heatmap: false,
            budget: PreviewBudget::default().with_max_memory_bytes(256 * 1024 * 1024),
        }
    }
}

/// The conventions used to map source coordinates into right-handed meters, with
/// positive X right, positive Y up, and positive Z front.
///
/// Unspecified conventions use the glTF defaults. If one declared axis is parallel
/// to the default for the other, the inferred direction is `+Z` for up or `+Y` for front.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SpaceResolutionReport {
    /// Source direction mapped to positive canonical Y.
    pub up_axis: Axis,
    /// Source direction mapped to positive canonical Z.
    pub front_axis: Axis,
    /// Source basis orientation, used to resolve the right direction.
    pub handedness: Handedness,
    /// Source front-face corner order.
    pub front_face_winding: FrontFaceWinding,
    /// Source UV origin.
    pub uv_origin: UvOrigin,
    /// Multiplicative conversion to meters.
    pub unit_scale_to_meters: f64,
    /// Whether the source omitted its up direction.
    pub up_axis_inferred: bool,
    /// Whether the source omitted its front direction.
    pub front_axis_inferred: bool,
    /// Whether the source omitted handedness.
    pub handedness_inferred: bool,
    /// Whether the source omitted front-face winding.
    pub front_face_winding_inferred: bool,
    /// Whether the source omitted its UV origin.
    pub uv_origin_inferred: bool,
    /// Whether the source omitted units and was interpreted as meters.
    pub unit_scale_inferred: bool,
}

impl Default for SpaceResolutionReport {
    fn default() -> Self {
        Self {
            up_axis: Axis::PosY,
            front_axis: Axis::PosZ,
            handedness: Handedness::RightHanded,
            front_face_winding: FrontFaceWinding::CounterClockwise,
            uv_origin: UvOrigin::TopLeft,
            unit_scale_to_meters: 1.0,
            up_axis_inferred: true,
            front_axis_inferred: true,
            handedness_inferred: true,
            front_face_winding_inferred: true,
            uv_origin_inferred: true,
            unit_scale_inferred: true,
        }
    }
}

/// Axis-aligned bounds in canonical meters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualBounds {
    /// Minimum coordinate on each canonical axis.
    pub min: [f64; 3],
    /// Maximum coordinate on each canonical axis.
    pub max: [f64; 3],
}

/// Comparison raster projection in canonical right-handed meters.
///
/// Subtract `origin_m` before dotting with the view axes. The left and right image edges
/// are `±half_width_m` on `right`. The bottom and top edges are `±half_height_m` on `up`.
/// Depth is the signed distance along `-toward` from the plane through `origin_m`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisualOrthoFrustum {
    /// Recenter point shared by all panels using the same bounds.
    pub origin_m: [f64; 3],
    /// Unit vector toward the right of the viewport.
    pub right: [f32; 3],
    /// Unit vector toward the top of the viewport.
    pub up: [f32; 3],
    /// Unit vector pointing toward the eye, equal to `right × up`.
    pub toward: [f32; 3],
    /// Horizontal half extent in meters.
    pub half_width_m: f32,
    /// Vertical half extent in meters.
    pub half_height_m: f32,
    /// Nearest signed depth included by the orthographic projection.
    pub near_m: f32,
    /// Farthest signed depth included by the orthographic projection.
    pub far_m: f32,
    /// Panel width in pixels.
    pub viewport_width: u32,
    /// Panel height in pixels.
    pub viewport_height: u32,
    /// Named view direction.
    pub view: PreviewView,
}

/// Unoutlined row-major surface buffers of one panel. Each contains `width * height` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct ComparisonSurface {
    /// Panel width in pixels.
    pub width: u32,
    /// Panel height in pixels.
    pub height: u32,
    /// Top-to-bottom RGBA8 samples. Albedo RGB is sRGB and admitted cutouts are opaque.
    pub rgba: Vec<[u8; 4]>,
    /// Linear camera-space depth in meters, with positive infinity for background.
    pub depth_m: Vec<f32>,
    /// Background (`0`), front-facing (`1`), or back-facing (`2`).
    pub surface_mask: Vec<u8>,
    /// Number of pixels with multiple fragments at the winning depth.
    pub coplanar_tie_pixels: u64,
}

/// Geometry and appearance coverage for a comparison input, counted once across all views.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct ComparisonCaptureCoverage {
    /// Source faces that submitted at least one nondegenerate triangle.
    pub rendered_faces: u64,
    /// Nondegenerate triangles submitted by the source faces.
    pub rendered_triangles: u64,
    /// Submitted faces whose effective instance or skin transform reflected their winding.
    pub reflected_faces: u64,
    /// Hidden mesh instance records, including inherited visibility.
    pub hidden_instances: usize,
    /// Visible point primitives that did not contribute to a surface.
    pub skipped_point_primitives: u64,
    /// Visible line primitives that did not contribute to a surface.
    pub skipped_line_primitives: u64,
    /// Visible surface primitives with neither a complete surface face nor a polygon record.
    pub skipped_empty_surface_primitives: u64,
    /// Visible polygon faces that did not yield a valid triangle fan.
    pub skipped_polygon_faces: u64,
    /// Zero-area triangles discarded from visible primitives.
    pub skipped_degenerate_triangles: u64,
    /// Submitted albedo faces with unavailable material data or unsupported compositing.
    pub uncomparable_appearance_faces: u64,
    /// Submitted albedo faces referencing a missing material.
    pub missing_material_faces: u64,
    /// Submitted albedo faces with a required binding that lacked decoded texels or usable UVs.
    pub missing_texture_faces: u64,
    /// Submitted albedo faces requesting alpha blending.
    pub blend_faces: u64,
    /// Bounds of the canonical corners of admitted visible triangles.
    pub visible_bounds_m: Option<VisualBounds>,
    /// Bounds of all evaluated vertices, including hidden placements, unused vertices, points and lines.
    pub full_bounds_m: Option<VisualBounds>,
    /// Resolved source-space conventions and their provenance.
    pub space: SpaceResolutionReport,
}

/// A captured panel and its projection and input coverage.
#[derive(Debug, Clone, PartialEq)]
pub struct ComparisonPanelCapture {
    /// Surface data represented by this capture.
    pub mode: VisualDiffMode,
    /// Named view direction.
    pub view: PreviewView,
    /// Canonical projection used to rasterize the panel.
    pub frustum: VisualOrthoFrustum,
    /// Visible samples from the depth-tested surfaces.
    pub surface: ComparisonSurface,
    /// Input-level coverage shared by all panels from the same capture.
    pub coverage: ComparisonCaptureCoverage,
}

/// The result of applying the selected comparison thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualDiffVerdict {
    /// The comparable surfaces passed the thresholds, or both inputs were empty.
    Match,
    /// A panel failed a threshold or had a surface on one side only.
    Different,
    /// The captures could not establish a result because of coverage or appearance limitations.
    Inconclusive,
}

impl VisualDiffVerdict {
    /// Returns whether the comparison established a match.
    pub const fn is_match(self) -> bool {
        matches!(self, Self::Match)
    }
}

/// The reason a comparison did not establish a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualDiffFailure {
    /// Only one input covered any pixels in this view.
    SingleSidedEmpty(PreviewView),
    /// Silhouette intersection over union was below its minimum.
    SilhouetteIou(PreviewView),
    /// The out-of-band silhouette ratio exceeded its maximum.
    OutOfBandSilhouetteRatio(PreviewView),
    /// An out-of-band component exceeded its size limit.
    OutOfBandComponent(PreviewView),
    /// The 99th percentile relative depth error exceeded its maximum.
    DepthDeltaP99Fraction(PreviewView),
    /// The proportion of pixels with different facing exceeded its maximum.
    BackfaceXorRatio(PreviewView),
    /// The 99th percentile color difference exceeded its maximum.
    DeltaEP99(PreviewView),
    /// A patch mean color difference exceeded its maximum.
    PatchDeltaE(PreviewView),
    /// Mean structural similarity was below its minimum.
    Ssim(PreviewView),
    /// Every capture had zero covered pixels despite submitted or skipped geometry.
    InconclusiveCoverage,
    /// At least one submitted face lacked comparable albedo data.
    UncomparableAppearance,
}

/// Pixel metrics and projection data for one pair of aligned panels.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VisualPanelMetrics {
    /// Named view direction.
    pub view: PreviewView,
    /// Projection used by the left panel.
    pub left_frustum: VisualOrthoFrustum,
    /// Projection used by the right panel.
    pub right_frustum: VisualOrthoFrustum,
    /// Pixels covered on the left.
    pub left_covered_pixels: u64,
    /// Pixels covered on the right.
    pub right_covered_pixels: u64,
    /// Pixels covered on either side.
    pub union_pixels: u64,
    /// Pixels covered on both sides.
    pub intersection_pixels: u64,
    /// Intersection divided by union, or one if both silhouettes are empty.
    pub silhouette_iou: f32,
    /// One-sided pixels without opposite coverage inside the boundary tolerance.
    pub out_of_band_silhouette_pixels: u64,
    /// Out-of-band pixels divided by union, or zero if both silhouettes are empty.
    pub out_of_band_silhouette_ratio: f32,
    /// Size of the largest 8-connected out-of-band component.
    pub max_out_of_band_component_pixels: u64,
    /// Mutual pixels away from both silhouettes and sharp depth steps.
    pub interior_pixels: u64,
    /// Whether pixel statistics recover any mutually covered region without interior samples.
    pub used_overlap_fallback: bool,
    /// The 95th percentile absolute depth difference in meters.
    pub depth_delta_p95_m: Option<f32>,
    /// The 99th percentile absolute depth difference in meters.
    pub depth_delta_p99_m: Option<f32>,
    /// The maximum absolute depth difference in meters.
    pub depth_delta_max_m: Option<f32>,
    /// The 99th percentile depth difference divided by the shared bounds radius.
    pub depth_delta_p99_fraction: Option<f32>,
    /// Number of compared pixels with different facing.
    pub backface_xor_pixels: u64,
    /// Fraction of compared pixels with different facing, or zero without comparable pixels.
    pub backface_xor_ratio: f32,
    /// Total visible back-facing pixels on the left.
    pub left_backface_pixels: u64,
    /// Total visible back-facing pixels on the right.
    pub right_backface_pixels: u64,
    /// The 95th percentile pixel difference, in CIEDE2000 units.
    pub delta_e_p95: Option<f32>,
    /// The 99th percentile pixel difference, in CIEDE2000 units.
    pub delta_e_p99: Option<f32>,
    /// The maximum pixel difference, in CIEDE2000 units.
    pub delta_e_max: Option<f32>,
    /// The largest mean CIEDE2000 difference among 8×8 windows with at least 32 compared pixels.
    pub max_patch_delta_e: Option<f32>,
    /// Number of stride-one 8×8 windows with at least 32 compared pixels, used by patch difference and SSIM.
    pub valid_patch_windows: u64,
    /// Mean SSIM on linear Rec.709 luma across qualifying blocks.
    pub ssim: Option<f32>,
    /// The 99th percentile edge-weighted color and luma-gradient diagnostic.
    pub spatial_color_error_p99: Option<f32>,
    /// Pixels with tied winning depth on the left.
    pub left_coplanar_tie_pixels: u64,
    /// Pixels with tied winning depth on the right.
    pub right_coplanar_tie_pixels: u64,
}

/// A visual comparison report and its optional diagnostic image.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VisualDiffOutput {
    /// Threshold and coverage result.
    pub verdict: VisualDiffVerdict,
    /// True only when the verdict is [`VisualDiffVerdict::Match`].
    pub equal: bool,
    /// Surface data compared by the metrics.
    pub mode: VisualDiffMode,
    /// Ordered set of views.
    pub layout: PreviewLayout,
    /// Threshold profile applied to the panels.
    pub profile: VisualDiffProfile,
    /// Whether the projections were fitted independently.
    pub independent_framing: bool,
    /// Half the diagonal of the union of the face-referenced bounds, in meters.
    /// Empty bounds use one meter as the comparison scale.
    pub union_radius_m: f64,
    /// Per-view metrics in layout reading order.
    pub panels: Vec<VisualPanelMetrics>,
    /// View with the worst value for each applicable metric. Ties prefer layout reading order.
    pub worst_panel: BTreeMap<&'static str, PreviewView>,
    /// Visible-geometry and appearance accounting for the left input.
    pub left_coverage: ComparisonCaptureCoverage,
    /// Visible-geometry and appearance accounting for the right input.
    pub right_coverage: ComparisonCaptureCoverage,
    /// Failing thresholds and coverage explanations.
    pub failure_reasons: Vec<VisualDiffFailure>,
    /// Optional left, right, and difference layouts combined into a single RGBA8 image.
    pub heatmap: Option<PreviewImage>,
}
