use serde::{Deserialize, Serialize};

use crate::math::Vec3D;
use crate::selector::FaceSelector;

/// An authored right-handed frame in the coordinate space of a definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum FrameSpec {
    /// Uses an explicit origin and two independent directions.
    Explicit {
        /// Origin in meters.
        origin: Vec3D,
        /// Direction of local +Z.
        normal: Vec3D,
        /// Projected into the plane to determine local +Y.
        up: Vec3D,
    },
    /// Uses the area centroid and outward normal of selected coplanar faces.
    Face {
        /// Definition whose placed faces determine the frame.
        source: String,
        /// Selects the coplanar faces.
        selector: FaceSelector,
        /// Local +Y hint. Defaults to the recipe's up axis.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        up: Option<Vec3D>,
        /// Allow one frame to span disconnected coplanar regions.
        #[serde(default, skip_serializing_if = "super::is_default")]
        allow_multi_region: bool,
    },
    /// Reuses a named socket's position and axes.
    Socket {
        /// Definition containing the socket.
        source: String,
        /// Socket name local to the definition.
        socket: String,
    },
    /// Translates along the base axes and rotates about the base normal.
    Transform {
        /// Frame to transform.
        base: Box<FrameSpec>,
        /// Translation along the base frame's X, Y and Z in meters.
        #[serde(default, skip_serializing_if = "super::is_default")]
        translate_local: Vec3D,
        /// Right-handed rotation around local +Z in degrees.
        #[serde(default, skip_serializing_if = "super::is_default")]
        rotate_z_deg: f64,
    },
}

impl FrameSpec {
    pub(crate) fn normalize_floats(&mut self) -> Result<(), crate::ModelError> {
        use crate::builder::normalize_numbers;
        let mut frame = self;
        loop {
            match frame {
                Self::Transform {
                    base,
                    translate_local,
                    rotate_z_deg,
                } => {
                    normalize_numbers(translate_local.iter_mut().chain([rotate_z_deg]))?;
                    frame = base;
                }
                Self::Explicit { origin, normal, up } => {
                    return normalize_numbers(origin.iter_mut().chain(normal).chain(up));
                }
                Self::Face { up, selector, .. } => {
                    normalize_numbers(up.iter_mut().flatten())?;
                    return selector.normalize_frame_selector();
                }
                Self::Socket { .. } => return Ok(()),
            }
        }
    }

    pub(crate) fn check_json_depth(&self, mut depth: usize) -> Result<(), crate::ModelError> {
        let mut frame = self;
        loop {
            crate::builder::check_json_depth(depth)?;
            match frame {
                Self::Transform { base, .. } => {
                    crate::builder::check_json_depth(depth + 2)?;
                    frame = base;
                    depth += 1;
                }
                Self::Face { selector, .. } => {
                    crate::builder::check_json_depth(depth + 2)?;
                    return selector.check_json_depth(depth + 1);
                }
                Self::Explicit { .. } => return crate::builder::check_json_depth(depth + 2),
                Self::Socket { .. } => return crate::builder::check_json_depth(depth + 1),
            }
        }
    }
}

/// Where a projected decal's appearance is stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DecalMode {
    /// Paints the source mesh's base color atlas.
    #[default]
    #[serde(alias = "texture_bake")]
    Atlas,
    /// Creates conformal visual geometry with its own transparent texture.
    MeshCard,
}

pub(crate) const fn default_chart_angle() -> f64 {
    45.0
}

pub(super) const fn default_atlas_resolution() -> u32 {
    1024
}

pub(super) const fn default_bake_resolution() -> u32 {
    256
}

pub(crate) const fn default_gutter() -> u32 {
    4
}

pub(crate) const MAX_BAKE_RESOLUTION: u32 = if cfg!(target_arch = "wasm32") {
    512
} else {
    1024
};

/// Material exposed by wear near convex logical edges.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeWearSpec {
    /// Linear RGB of the exposed material, with channels in `[0, 1]`.
    pub wear_color: [f32; 3],
    /// Absolute roughness of the exposed material in `[0, 1]`.
    pub wear_roughness: f32,
    /// Absolute metallic value of the exposed material in `[0, 1]`.
    pub wear_metallic: f32,
    /// Exclusive minimum convex dihedral angle in degrees.
    pub dihedral_threshold_deg: f64,
    /// Maximum distance from an eligible edge, in local meters.
    pub wear_width_m: f64,
    /// Blend weight at the edge, in `[0, 1]`.
    pub intensity: f32,
}

/// Ambient occlusion and the separate material changes from cavity dirt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CavityAoSpec {
    /// Maximum proportional reduction of linear base RGB in an occluded cavity.
    pub ao_darkening: f32,
    /// Maximum additive roughness change in an occluded cavity.
    pub ao_roughness_boost: f32,
    /// Number of Fibonacci hemisphere rays per covered texel, from 4 to 32.
    pub ray_samples: u32,
    /// Positive maximum ray distance in local meters.
    pub max_distance_m: f64,
}

/// Periodic fBm variation added to absolute roughness in atlas UV space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoughnessNoiseSpec {
    /// Integer lattice period of the first octave, from 1 to 256.
    pub scale: u32,
    /// Number of octaves, from 1 to 6.
    pub octaves: u32,
    /// Amplitude multiplier per octave in thousandths, from 100 to 900.
    pub persistence_bp: u32,
    /// Deterministic lattice seed.
    pub seed: u64,
    /// Maximum signed change in roughness, in `[0, 1]`.
    pub amplitude: f32,
}

/// A projector defined in the local metric space of the receiving mesh.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum DecalProjection {
    /// Projects onto a plane with the authored axes defining the positive normal.
    Planar {
        /// Center of the projection in meters.
        origin: Vec3D,
        /// Direction of increasing horizontal pattern coordinates.
        u_axis: Vec3D,
        /// Direction defining the vertical axis and projector orientation.
        v_axis: Vec3D,
        /// Full projected width in meters.
        width_m: f64,
        /// Full projected height in meters.
        height_m: f64,
        /// Maximum distance from the projector plane, in meters.
        max_depth_m: f64,
        /// Restricts the projection to normals pointing toward the positive side.
        front_facing_only: bool,
    },
    /// Wraps a pattern around an axis over a specified angular span.
    /// Lettering and badge borders use the arc length at the midpoint of the radial range.
    Cylindrical {
        /// Point at the center of the axial range, in meters.
        axis_origin: Vec3D,
        /// Direction of increasing axial coordinate.
        axis_dir: Vec3D,
        /// Radial direction at the center of the angular range.
        zero_angle_dir: Vec3D,
        /// Full angular coverage in degrees, up to 360.
        angular_span_deg: f64,
        /// Full axial coverage in meters.
        height_m: f64,
        /// Inner radial limit in meters.
        min_radius_m: f64,
        /// Outer radial limit in meters.
        max_radius_m: f64,
        /// Restricts the projection to faces pointing radially outward.
        front_facing_only: bool,
    },
}

/// Deterministic two-dimensional patterns with straight linear RGBA colors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum DecalPattern {
    /// Centered lettering from the built-in stroke font.
    Text {
        /// Printable ASCII and the symbols Ω, μ, ±, °, ⌀, and ×.
        text: String,
        /// Linear RGBA of the strokes.
        #[serde(default = "default_text_color")]
        color: [f32; 4],
        /// Optional solid background over the projection rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<[f32; 4]>,
        /// Stroke width as a fraction of the shorter projected dimension.
        #[serde(default = "default_text_stroke_width")]
        stroke_width: f32,
    },
    /// Alternating bands rotated in the projection plane.
    CautionStripes {
        /// Linear RGBA of even bands.
        color_a: [f32; 4],
        /// Linear RGBA of odd bands.
        color_b: [f32; 4],
        /// Number of band pairs per normalized pattern unit.
        count: u32,
        /// Rotation of the bands in degrees.
        angle_deg: f32,
    },
    /// Equally spaced tick marks around a central dial.
    RadialDial {
        /// Total number of ticks around the dial.
        ticks: u32,
        /// Interval between major ticks.
        major_every: u32,
        /// Linear RGBA of the ticks.
        color: [f32; 4],
        /// Optional solid background over the projection rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<[f32; 4]>,
        /// Inner radius of the major tick marks in normalized pattern units.
        inner_radius: f32,
        /// Outer radius of the tick marks in normalized pattern units.
        outer_radius: f32,
    },
    /// Built-in stroke lettering with a border 6% of the shorter projected dimension.
    Badge {
        /// Linear RGBA of the border.
        border_color: [f32; 4],
        /// Linear RGBA of the interior.
        fill_color: [f32; 4],
        /// Label in the supported built-in font repertoire.
        text: String,
        /// Linear RGBA of the label strokes.
        text_color: [f32; 4],
        /// Label stroke width as a fraction of the shorter projected dimension.
        /// When omitted, the stroke width scales with the fitted font size.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke_width: Option<f32>,
    },
    /// A sequence of stroked line segments in normalized projection coordinates.
    Polyline {
        /// Control points in the projection rectangle, with coordinates in `[0, 1]`.
        points: Vec<[f32; 2]>,
        /// Connects the last point to the first.
        closed: bool,
        /// Linear RGBA of the stroke.
        color: [f32; 4],
        /// Stroke width in normalized pattern coordinates.
        stroke_width: f32,
    },
    /// Filled and stroked profile in the projector's centered metric coordinates.
    Sketch {
        /// Profile in meters, including holes. Cylindrical X measures arc length at the
        /// midpoint of the projector's radius range, and Y measures axial distance.
        profile: crate::profile::Profile2D,
        /// Linear RGBA applied inside the outline, above the background.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<[f32; 4]>,
        /// Gradient applied inside the outline, composited source-over the solid fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gradient: Option<DecalGradient>,
        /// Linear RGBA applied above the fill and gradient along every profile boundary.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke: Option<[f32; 4]>,
        /// Stroke width as a fraction of the shorter projection dimension. Defaults to `0.02`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stroke_width: Option<f32>,
        /// Linear RGBA under the entire projection rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<[f32; 4]>,
    },
    /// PNG pixels sampled in linear light with bilinear filtering.
    Image {
        /// Resolver-owned reference to a local PNG.
        logical_ref: String,
        /// Component-wise linear RGBA multiplier. Defaults to white.
        #[serde(default = "default_white")]
        tint: [f32; 4],
    },
    /// A local SVG rasterized at the projector's target resolution.
    Svg {
        /// Resolver-owned reference to a local UTF-8 SVG.
        logical_ref: String,
        /// Component-wise linear RGBA multiplier. Defaults to white.
        #[serde(default = "default_white")]
        tint: [f32; 4],
        /// Linear RGBA underneath the SVG, before applying the tint.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<[f32; 4]>,
    },
}

impl DecalPattern {
    /// Returns the reference supplied to the image resolver, if any.
    pub fn image_ref(&self) -> Option<&str> {
        match self {
            Self::Image { logical_ref, .. } | Self::Svg { logical_ref, .. } => Some(logical_ref),
            _ => None,
        }
    }
}

/// A gradient in bottom-left projector UVs with linearly interpolated linear RGBA stops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum DecalGradient {
    /// Project UV onto the line from `start` to `end`, clamping to the endpoint colors.
    Linear {
        /// First point in `[0, 1]²`.
        start: [f32; 2],
        /// Second point in `[0, 1]²`, distinct from `start`.
        end: [f32; 2],
        /// Linear RGBA at `start`.
        color_a: [f32; 4],
        /// Linear RGBA at `end`.
        color_b: [f32; 4],
    },
    /// Interpolate from the center to the radius in normalized UV units.
    Radial {
        /// Center in `[0, 1]²`.
        center: [f32; 2],
        /// Positive radius in UV units.
        radius: f32,
        /// Linear RGBA at the center.
        color_a: [f32; 4],
        /// Linear RGBA at and beyond the radius.
        color_b: [f32; 4],
    },
}

fn default_white() -> [f32; 4] {
    [1.0; 4]
}

fn default_text_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_text_stroke_width() -> f32 {
    0.06
}
