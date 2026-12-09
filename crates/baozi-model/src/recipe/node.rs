use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::LoftSection;
use crate::builder::normalize_numbers;
use crate::csg::{BooleanOp, CsgEngineKind};
use crate::error::ModelError;
use crate::ops::subdivide::{CreaseRule, SubdivisionScheme};
use crate::ops::{DeformKind, NormalTransferMode, ShellDirection};
use crate::primitives::skeleton_hull::default_hull_segments;
use crate::profile::Profile2D;
use crate::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use crate::socket::{Socket, SocketRef};

use super::{
    AxisAlign, CavityAoSpec, CollisionProxyKind, DecalMode, DecalPattern, DecalProjection,
    EdgeWearSpec, ExternalCleanupStep, FrameSpec, HullCapStyle, InstanceNode, MirrorAxis, PathSpec,
    RoughnessNoiseSpec, SkeletonHullNode, TransformDef, conditioning, default_true, is_default,
    surface,
};

fn default_bevel_segments() -> u32 {
    1
}

fn default_face_scale() -> f64 {
    1.0
}

fn is_true(flag: &bool) -> bool {
    *flag
}

/// Anchor for a face feature's local sketch coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FaceFrameOrigin {
    /// Center of the selected faces' bounding rectangle in the workplane.
    #[default]
    Center,
    /// Corner at the minimum local X and Y of the selected faces.
    BoundsMin,
}

/// Profile extrusion and Boolean operation on a selected face workplane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum FaceFeatureOp {
    /// Subtracts a pocket or through cut along the inward face normal.
    CutExtrude {
        /// Outline and optional holes in the workplane's XY coordinates, in meters.
        profile: Profile2D,
        /// Positive depth below the workplane in meters.
        depth: f64,
        /// Translation along the local X and Y axes in meters.
        #[serde(default)]
        offset: [f64; 2],
        /// Nonnegative tool extension above the plane in meters. Defaults to 0.0001 m.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        through_margin: Option<f64>,
    },
    /// Unions a boss along the outward face normal.
    BossExtrude {
        /// Outline and optional holes in the workplane's XY coordinates, in meters.
        profile: Profile2D,
        /// Positive height above the workplane in meters.
        height: f64,
        /// Translation along the local X and Y axes in meters.
        #[serde(default)]
        offset: [f64; 2],
        /// Optional chamfer inset at the exposed cap in meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_chamfer: Option<f64>,
        /// Optional fillet radius at the exposed cap in meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_fillet_m: Option<f64>,
        /// Number of steps per quarter circle. Defaults to four.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fillet_segments: Option<u32>,
        /// Nonnegative tool extension below the plane in meters. Defaults to 0.0001 m.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        embed_margin: Option<f64>,
    },
    /// Applies a cut or boss extrusion in a declarative frame.
    InFrame {
        /// Workplane resolved in the receiving definition's coordinate space.
        frame: FrameSpec,
        /// Cut or boss to apply to the workplane.
        operation: Box<Self>,
    },
    /// Defines sockets on the source from declarative frames.
    DefineSockets {
        /// Socket names and their frames in the source definition's coordinate space.
        sockets: BTreeMap<String, FrameSpec>,
    },
}

impl FaceFeatureOp {
    pub(crate) fn normalize_floats(&mut self) -> Result<(), ModelError> {
        match self {
            Self::CutExtrude {
                profile,
                depth,
                offset,
                through_margin,
            } => {
                normalize_profile(profile)?;
                normalize_numbers(offset.iter_mut().chain([depth]).chain(through_margin))
            }
            Self::BossExtrude {
                profile,
                height,
                offset,
                top_chamfer,
                top_fillet_m,
                embed_margin,
                ..
            } => {
                normalize_profile(profile)?;
                normalize_numbers(
                    offset
                        .iter_mut()
                        .chain([height])
                        .chain(top_chamfer)
                        .chain(top_fillet_m)
                        .chain(embed_margin),
                )
            }
            Self::InFrame { frame, operation } => {
                frame.normalize_floats()?;
                operation.normalize_floats()
            }
            Self::DefineSockets { sockets } => sockets
                .values_mut()
                .try_for_each(FrameSpec::normalize_floats),
        }
    }
}

impl NodeDef {
    pub(crate) fn frame_specs(&self) -> impl Iterator<Item = &FrameSpec> {
        let (frame, sockets) = match self {
            Self::FaceFeature {
                operation: FaceFeatureOp::InFrame { frame, .. },
                ..
            }
            | Self::ProjectDecal {
                frame: Some(frame), ..
            } => (Some(frame), None),
            Self::FaceFeature {
                operation: FaceFeatureOp::DefineSockets { sockets },
                ..
            } => (None, Some(sockets)),
            _ => (None, None),
        };
        frame
            .into_iter()
            .chain(sockets.into_iter().flat_map(BTreeMap::values))
    }
}

pub(crate) fn normalize_profile(profile: &mut Profile2D) -> Result<(), ModelError> {
    normalize_numbers(
        profile
            .outer
            .iter_mut()
            .chain(profile.holes.iter_mut().flatten())
            .flatten(),
    )
}

/// One reusable procedural modeling operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[allow(
    clippy::large_enum_variant,
    reason = "Keep decal patterns inline in the public Recipe API"
)]
#[non_exhaustive]
pub enum NodeDef {
    /// An axis-aligned box centered at the origin.
    Box {
        /// Extents along X, Y, and Z in meters.
        size: [f64; 3],
    },
    /// A centered box with flat bevels on all edges and corners.
    ChamferedBox {
        /// Extents along X, Y, and Z in meters.
        size: [f64; 3],
        /// Bevel inset in meters.
        chamfer: f64,
    },
    /// A straight or tapered cylinder along the recipe's up axis.
    Cylinder {
        /// Radius at the bottom in meters.
        radius_bottom: f64,
        /// Radius at the top in meters.
        radius_top: f64,
        /// Distance between caps in meters.
        height: f64,
        /// Number of circumferential subdivisions.
        segments: u32,
        /// Treats the authored radii as apothems when true.
        #[serde(default, skip_serializing_if = "super::is_default")]
        circumscribed: bool,
    },
    /// A cone with its apex along the recipe's up axis.
    Cone {
        /// Base radius in meters.
        radius: f64,
        /// Base-to-apex distance in meters.
        height: f64,
        /// Number of circumferential subdivisions.
        segments: u32,
    },
    /// A sphere centered at the origin.
    Sphere {
        /// Sphere radius in meters.
        radius: f64,
        /// Number of longitude subdivisions.
        segments_u: u32,
        /// Number of latitude subdivisions.
        segments_v: u32,
    },
    /// A capsule with hemispherical ends along the recipe's up axis.
    Capsule {
        /// Radius of the cylinder and both ends in meters.
        radius: f64,
        /// Length of the straight section in meters.
        cylinder_height: f64,
        /// Number of circumferential subdivisions.
        segments_u: u32,
        /// Number of subdivisions used for the rounded ends.
        segments_v: u32,
    },
    /// A centered torus around the recipe's up axis.
    Torus {
        /// Distance from the origin to the tube centerline in meters.
        major_radius: f64,
        /// Radius of the tube in meters.
        minor_radius: f64,
        /// Number of subdivisions along the centerline.
        major_segments: u32,
        /// Number of subdivisions around each tube cross-section.
        minor_segments: u32,
    },
    /// A profile extruded along the recipe's up axis, optionally with beveled caps.
    Extrude {
        /// Profile outline and holes in the XZ sketch plane for +Y up or XY for +Z up.
        profile: Profile2D,
        /// Distance between caps in meters.
        height: f64,
        /// Optional top cap bevel inset in meters.
        #[serde(default)]
        top_chamfer: Option<f64>,
        /// Optional bottom cap bevel inset in meters.
        #[serde(default)]
        bottom_chamfer: Option<f64>,
        /// Optional top cap fillet radius in meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_fillet_m: Option<f64>,
        /// Optional bottom cap fillet radius in meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bottom_fillet_m: Option<f64>,
        /// Number of steps per rounded cap in `2..=32`. Defaults to four.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fillet_segments: Option<u32>,
    },
    /// A closed curve revolved around the recipe's up axis.
    Revolve {
        /// Ordered pairs of radius and height in meters.
        points_rz: Vec<[f64; 2]>,
        /// Number of circumferential subdivisions.
        segments: u32,
    },
    /// Sweeps a 2D profile along a 3D path using rotation-minimizing frames.
    Sweep {
        /// Profile outline and optional holes.
        profile: Profile2D,
        /// Sampled polyline or a curve sampled during compilation.
        path: PathSpec,
        /// Optional final profile scale.
        #[serde(default)]
        scale_end: Option<f64>,
        /// Piecewise-linear profile scales keyed by normalized path length.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_scale_curve: Option<Vec<[f64; 2]>>,
    },
    /// Lofts an ordered list of placed 2D profiles into a closed solid.
    Loft {
        /// Ordered profiles with their placements and seam indices.
        sections: Vec<LoftSection>,
        /// Connect the last section back to the first.
        #[serde(default)]
        closed: bool,
        /// Optional common number of boundary segments per section.
        #[serde(default)]
        resample_segments: Option<u32>,
    },
    /// Builds a closed branching control cage with quad strips between junctions.
    SkeletonHull {
        /// Joints of a single connected tree with one root.
        nodes: Vec<SkeletonHullNode>,
        /// Vertices per elliptical ring, from 4 to 32. Defaults to 8.
        #[serde(default = "default_hull_segments")]
        segments: u32,
        /// Termination at each valence-one tip. Defaults to flat.
        #[serde(default)]
        cap_style: HullCapStyle,
    },
    /// Offsets a solid into a closed or open-faced wall shell.
    Shell {
        /// Polygon definition to offset.
        source: String,
        /// Wall thickness in meters in the transformed source space.
        thickness: f64,
        /// Which side of the source surface to offset.
        #[serde(default)]
        direction: ShellDirection,
        /// Faces to remove and join at the rim.
        #[serde(default)]
        open_faces: Option<FaceSelector>,
        /// Required number of open faces.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Insets selected logical faces and optionally displaces the inset caps.
    InsetFaces {
        /// Closed solid to inset.
        source: String,
        /// Predicate evaluated on logical faces.
        selector: FaceSelector,
        /// In-plane setback in meters.
        distance: f64,
        /// Signed displacement of the inset caps in meters.
        #[serde(default)]
        depth: f64,
        /// Insets each selected face individually.
        #[serde(default)]
        individual: bool,
        /// Required number of matched faces, if specified.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Extrudes selected logical faces and optionally scales the extruded caps.
    ExtrudeFaces {
        /// Closed solid to extrude.
        source: String,
        /// Predicate evaluated on logical faces.
        selector: FaceSelector,
        /// Signed extrusion distance in meters.
        distance: f64,
        /// Scale of the extruded caps, defaulting to one.
        #[serde(default = "default_face_scale")]
        scale: f64,
        /// Extrudes each selected face individually.
        #[serde(default)]
        individual: bool,
        /// Required number of matched faces, if specified.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Cuts or adds an extruded profile perpendicular to a planar workplane on a solid.
    FaceFeature {
        /// Closed polygon or Boolean solid definition receiving the feature.
        source: String,
        /// Selects one or more coplanar faces with consistent outward normals.
        selector: FaceSelector,
        /// Permits the selector-derived workplane to span disconnected regions.
        #[serde(default, skip_serializing_if = "super::is_default")]
        allow_multi_region: bool,
        /// Direction projected into the plane to set local +Y. Defaults to the recipe's up axis.
        /// Near a parallel normal, uses -Z for Y-up recipes or +Y for Z-up recipes.
        /// An explicit direction must be finite, nonzero, and nonparallel to the normal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        up: Option<[f64; 3]>,
        /// Anchor for the local XY sketch.
        #[serde(default)]
        origin: FaceFrameOrigin,
        /// Extrusion and Boolean operation relative to the selected workplane.
        operation: FaceFeatureOp,
        /// Additional required selection cardinality. A feature always needs a match.
        #[serde(default)]
        assertion: SelectorAssertion,
        /// Semantic tag attached to surviving faces of the extrusion tool.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
    },
    /// Applies a bounded bend, twist, or taper to a polygon solid.
    Deform {
        /// Polygon definition to deform.
        source: String,
        /// Spatial mapping in the transformed source space.
        deform: DeformKind,
        /// Optional number of longitudinal slabs to insert before deformation.
        #[serde(default)]
        segments: Option<u32>,
    },
    /// Applies a three-dimensional Bernstein displacement field over the source bounds.
    LatticeDeform {
        /// Polygon or Boolean solid to deform.
        source: String,
        /// Number of control points per axis, each in `2..=6`.
        dims: [u32; 3],
        /// Meter offsets in X-fastest order: `ix + dims[0] * (iy + dims[1] * iz)`.
        offsets: Vec<[f64; 3]>,
        /// Requires mirrored X offset pairs and zero X offset on a center column.
        #[serde(default)]
        mirror_x: bool,
    },
    /// Projects shading normals without changing the mesh surface.
    TransferNormals {
        /// Polygon or Boolean solid whose shading normals are edited.
        source: String,
        /// Analytical or surface projection in the source coordinate frame.
        mode: NormalTransferMode,
        /// Linear blend before normalization, from zero to one inclusive.
        blend: f64,
        /// Faces receiving overrides. Omission selects all faces.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        face_selector: Option<FaceSelector>,
    },
    /// Bevels selected convex or concave logical edges on a closed polygon solid.
    BevelEdges {
        /// Closed polygon solid to bevel.
        source: String,
        /// Predicate evaluated on logical edges.
        selector: EdgeSelector,
        /// Positive perpendicular setback on each incident face in meters.
        width: f64,
        /// One segment for a flat chamfer (the default), or 2 to 64 for a circular-arc fillet.
        #[serde(default = "default_bevel_segments")]
        segments: u32,
        /// Required number of selected edges.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Refines a closed polygon surface with optional semi-sharp creases.
    Subdivide {
        /// Polygon definition to refine.
        source: String,
        /// Number of subdivision levels, from one to five.
        levels: u32,
        /// Subdivision scheme.
        #[serde(default, skip_serializing_if = "is_default")]
        scheme: SubdivisionScheme,
        /// Logical edge selections and their initial sharpnesses.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        creases: Vec<CreaseRule>,
        /// Joins smooth corner normals within each resulting sector.
        #[serde(default = "default_true", skip_serializing_if = "is_true")]
        smooth_normals: bool,
    },
    /// Unwraps a mesh into a deterministic local-metric UV atlas.
    AutoUv {
        /// Polygon or Boolean solid definition to unwrap.
        source: String,
        /// Maximum angle between normals within the chart growth test, in degrees.
        #[serde(default = "surface::default_chart_angle")]
        angle_threshold_deg: f64,
        /// Square atlas size in pixels. Defaults to 1024.
        #[serde(default = "surface::default_atlas_resolution")]
        resolution: u32,
        /// Padding around each island in pixels. Defaults to 4.
        #[serde(default = "surface::default_gutter")]
        gutter_px: u32,
        /// Authored atlas resolution retained for diagnostics in downsampled previews.
        #[serde(skip)]
        draft_from_resolution: Option<u32>,
    },
    /// Bakes mesh-derived base color and packed occlusion, roughness, and metallic maps.
    BakeSurfaceMaps {
        /// Polygon or Boolean solid definition to bake in its local metric space.
        source: String,
        /// Square texture size in pixels. Defaults to 256.
        #[serde(default = "surface::default_bake_resolution")]
        resolution: u32,
        /// Padding in pixels. Inherits the source stack's gutter, or defaults to 4.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gutter_px: Option<u32>,
        /// Authored atlas resolution retained for diagnostics in downsampled previews.
        #[serde(skip)]
        draft_from_resolution: Option<u32>,
        /// Optional treatment of the convex edges.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge_wear: Option<EdgeWearSpec>,
        /// Optional cavity and ambient occlusion treatment.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cavity_ao: Option<CavityAoSpec>,
        /// Optional periodic variation of the resolved roughness.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        micro_roughness_noise: Option<RoughnessNoiseSpec>,
    },
    /// Projects a vector pattern onto a mesh in local metric space.
    ProjectDecal {
        /// Polygon or Boolean solid definition receiving the projection.
        source: String,
        /// Atlas side length or mesh card's longest edge, in pixels. Defaults to 256.
        #[serde(default = "surface::default_bake_resolution")]
        resolution: u32,
        /// Padding in pixels. Inherits the source stack's gutter, or defaults to 4.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gutter_px: Option<u32>,
        /// Authored atlas resolution retained for diagnostics in downsampled previews.
        #[serde(skip)]
        draft_from_resolution: Option<u32>,
        /// Logical faces eligible to receive the decal.
        face_selector: FaceSelector,
        /// Projector geometry and facing constraint.
        projection: DecalProjection,
        /// Optional frame in which the planar projection's origin and axes are expressed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<FrameSpec>,
        /// Maximum angle between a receiving face normal and the frame's +Z, in degrees.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_angle_deg: Option<f64>,
        /// Pattern evaluated at projected coordinates.
        pattern: DecalPattern,
        /// Whether to paint the mesh's atlas or create a conformal visual mesh.
        #[serde(default, skip_serializing_if = "is_default")]
        mode: DecalMode,
        /// Outward mesh-card offset in meters. The default is 0.00005 m, plus
        /// 0.00001 m per preceding card for Sketch, Image, and SVG layers.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lift_m: Option<f64>,
    },
    /// Applies a local transform to a definition.
    Transform {
        /// Definition to transform.
        source: String,
        /// Translation, rotation, and scale.
        transform: TransformDef,
    },
    /// Translates a definition to align its bounds with a reference definition.
    /// At least one axis must be specified.
    Align {
        /// Definition to translate.
        source: String,
        /// Definition supplying the reference bounds.
        target: String,
        /// Alignment along X, if specified.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<AxisAlign>,
        /// Alignment along Y, if specified.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<AxisAlign>,
        /// Alignment along Z, if specified.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        z: Option<AxisAlign>,
    },
    /// Reflects a definition across a local coordinate plane.
    Mirror {
        /// Definition to reflect.
        source: String,
        /// Axis normal to the mirror plane.
        axis: MirrorAxis,
    },
    /// Assigns a named material to selected logical faces.
    PaintMaterial {
        /// Definition whose faces are selected.
        source: String,
        /// Predicate evaluated on the logical faces.
        selector: FaceSelector,
        /// Name of the material to assign.
        material: String,
        /// Required number of matched faces, if specified.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Replaces the provenance of all faces in a solid or group with one name.
    AsOrigin {
        /// Definition whose faces receive the provenance name.
        source: String,
        /// Nonempty name used by face provenance and Boolean seam selectors.
        origin: String,
    },
    /// Adds a semantic tag to selected logical faces.
    TagFaces {
        /// Definition whose faces are selected.
        source: String,
        /// Predicate evaluated on the logical faces.
        selector: FaceSelector,
        /// Tag to add to each matching face.
        tag: String,
        /// Required number of matched faces, if specified.
        #[serde(default)]
        assertion: SelectorAssertion,
    },
    /// Repeats a definition along a vector, starting at its authored placement.
    ArrayLinear {
        /// Definition to repeat.
        source: String,
        /// Total number of placements, including the first one.
        count: usize,
        /// Offset between adjacent placements in meters.
        step: [f64; 3],
    },
    /// Repeats a definition by rotation around an axis through the origin.
    ArrayRadial {
        /// Definition to repeat.
        source: String,
        /// Total number of placements, including the first one.
        count: usize,
        /// Direction of the rotation axis.
        axis: [f64; 3],
        /// Sweep in degrees, with the end of the sweep excluded.
        angle_deg: f64,
    },
    /// Defines named local socket frames for a definition.
    DefineSockets {
        /// Definition receiving the sockets.
        source: String,
        /// Local sockets with unique names.
        sockets: Vec<Socket>,
    },
    /// Combines two definitions with a solid boolean operation.
    Boolean {
        /// The ordered operation applied to the left and right operands.
        #[serde(rename = "operation")]
        op: BooleanOp,
        /// Name of the left operand definition.
        left: String,
        /// Name of the right operand definition.
        right: String,
        /// Engine override. An omitted value uses the compile options.
        #[serde(default)]
        engine: Option<CsgEngineKind>,
    },
    /// Assembles ordered placements in a shared local frame.
    Group {
        /// Children relative to the group.
        children: Vec<InstanceNode>,
    },
    /// Stacks a child's bottom bounds on a target's top bounds.
    PlaceOnTop {
        /// Definition supplying the support bounds.
        target: String,
        /// Definition being placed on the support.
        child: String,
        /// Additional vertical separation in meters.
        #[serde(default)]
        gap: f64,
        /// Whether to align horizontal centers. `None` centers and diagnoses a displaced child.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        center_xy: Option<bool>,
        /// Optional animation target name for the support placement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_name: Option<String>,
        /// Optional animation target name for the mounted child placement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child_name: Option<String>,
    },
    /// Places a child by aligning a child socket to a target socket.
    AttachSocket {
        /// Definition supplying the target frame.
        target: String,
        /// Named socket or bounding anchor on the target.
        target_socket: SocketRef,
        /// Definition being attached.
        child: String,
        /// Named socket or bounding anchor on the child.
        child_socket: SocketRef,
        /// Optional animation target name for the support placement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_name: Option<String>,
        /// Optional animation target name for the mounted child placement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child_name: Option<String>,
    },
    /// Appends an external scene as an assembly, allowing open meshes.
    ExternalPart {
        /// Resolver-owned logical asset reference.
        logical_ref: String,
    },
    /// Extracts a closed static solid from external scene geometry.
    ExternalSolid {
        /// Resolver-owned logical asset reference.
        logical_ref: String,
        /// Optional name of a node whose attached meshes should be extracted.
        #[serde(default)]
        node_filter: Option<String>,
        /// Optional material overriding the imported material assignments.
        #[serde(default)]
        material: Option<String>,
    },
    /// Applies ordered cleanup steps to an evaluated external scene.
    ConditionExternal {
        /// Definition evaluating to an external scene.
        source: String,
        /// One to thirty-two cleanup steps, run in order in source scene space.
        steps: Vec<ExternalCleanupStep>,
    },
    /// Fits the evaluated bounds uniformly and optionally aligns them to the origin.
    FitBounds {
        /// Definition supplying the visible geometry.
        source: String,
        /// Sets the longest extent to this positive size in meters.
        #[serde(default)]
        target_extent_m: Option<f64>,
        /// Fits within these positive X, Y, Z extents in meters.
        #[serde(default)]
        fit_box_m: Option<[f64; 3]>,
        /// Centers the fitted bounds on X and Z.
        #[serde(default = "default_true")]
        center_xz: bool,
        /// Places the bottom of the fitted bounds at Y = 0.
        #[serde(default = "default_true")]
        ground_y: bool,
    },
    /// Builds a closed polygon proxy enclosing the expanded evaluated bounds.
    CollisionProxy {
        /// Definition supplying the visible geometry.
        source: String,
        /// The shape of the enclosing proxy.
        #[serde(default)]
        kind: CollisionProxyKind,
        /// Nonnegative padding on every side, in meters.
        #[serde(default)]
        margin_m: f64,
        /// Circumferential subdivisions for a capsule, from 8 to 64.
        #[serde(default = "conditioning::default_proxy_segments")]
        segments: u32,
    },
}
