//! Recipe v1 authoring types and canonical JSON identity.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::budget::{ModelBudget, ModelLedger};
use crate::csg::{BooleanOp, CsgEngineKind};
use crate::error::ModelError;
use crate::material::MaterialDef;
use crate::ops::subdivide::{CreaseRule, SubdivisionScheme};
use crate::ops::{DeformKind, ShellDirection};
use crate::profile::Profile2D;
use crate::rig::{SkeletonDef, SkinBindDef};
use crate::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use crate::socket::{Socket, SocketRef};
use crate::texture::TextureDef;
use crate::{LoftSection, Path3D};

mod animation;
mod assembly;
mod canonical;
mod conditioning;
pub mod metadata;
pub mod params;
/// Parsing and formatting for the `.bzi 1` recipe language.
pub mod text;

pub use animation::*;
pub(crate) use assembly::ALIGN_AXES_REQUIRED;
pub use assembly::{AlignAnchor, AttachToParent, AxisAlign};
pub use conditioning::{CollisionProxyKind, ExternalCleanupStep};
pub use params::{ParamDecl, ParamKind, ParamValue, ResolvedRecipe, TemplateBudget};

pub use canonical::compute_build_key;

/// The supported recipe schema version.
pub use crate::RECIPE_SCHEMA_VERSION as SCHEMA_VERSION;

pub(crate) fn hex_digest(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
        hex.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    hex
}

/// A versioned procedural model with named definitions and ordered placements.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Version of the JSON operation graph.
    pub schema_version: u32,
    /// Optional display name for the assembled model.
    #[serde(default)]
    pub name: Option<String>,
    /// Named material definitions.
    #[serde(default)]
    pub materials: BTreeMap<String, MaterialDef>,
    /// Reusable modeling operations keyed by definition name.
    #[serde(default)]
    pub defs: BTreeMap<String, NodeDef>,
    /// Ordered scene root placements.
    #[serde(default)]
    pub roots: Vec<InstanceNode>,
    /// Ordered tracks targeting named placements.
    #[serde(default)]
    pub animations: Vec<AnimationTrackDef>,
    /// Ordered procedural motions targeting placements or joints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionDef>,
    /// Named joint forests instantiated by skinned placements.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skeletons: BTreeMap<String, SkeletonDef>,
    /// Named procedural textures shared by material bindings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub textures: BTreeMap<String, TextureDef>,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: None,
            materials: BTreeMap::new(),
            defs: BTreeMap::new(),
            roots: Vec::new(),
            animations: Vec::new(),
            motions: Vec::new(),
            skeletons: BTreeMap::new(),
            textures: BTreeMap::new(),
        }
    }
}

impl Recipe {
    pub(crate) fn normalized(self) -> Result<Self, ModelError> {
        canonical::normalize(self)
    }

    /// Decodes bounded v1 JSON, rejects duplicate keys, and normalizes signed zero.
    pub fn from_json_bounded(bytes: &[u8], budget: &ModelBudget) -> Result<Self, ModelError> {
        params::resolve(
            bytes,
            params::Overrides::Typed(&BTreeMap::new()),
            &mut ModelLedger::new(budget),
            &TemplateBudget::default(),
            true,
        )
        .map(|resolved| resolved.recipe)
    }

    /// Resolves a recipe template using typed overrides and default template limits.
    pub fn from_json_with_params(
        bytes: &[u8],
        overrides: &BTreeMap<String, ParamValue>,
        budget: &ModelBudget,
    ) -> Result<ResolvedRecipe, ModelError> {
        Self::from_json_with_params_budgeted(bytes, overrides, budget, &TemplateBudget::default())
    }

    /// Resolves a recipe template with independent model and template limits.
    pub fn from_json_with_params_budgeted(
        bytes: &[u8],
        overrides: &BTreeMap<String, ParamValue>,
        budget: &ModelBudget,
        template_budget: &TemplateBudget,
    ) -> Result<ResolvedRecipe, ModelError> {
        Self::from_json_with_params_and_ledger(
            bytes,
            overrides,
            &mut ModelLedger::new(budget),
            template_budget,
        )
    }

    /// Resolves a recipe template with CLI values parsed against the declared kinds.
    pub fn from_json_with_cli_params(
        bytes: &[u8],
        raw_pairs: &[(String, String)],
        budget: &ModelBudget,
        template_budget: &TemplateBudget,
    ) -> Result<ResolvedRecipe, ModelError> {
        Self::from_json_with_cli_params_and_ledger(
            bytes,
            raw_pairs,
            &mut ModelLedger::new(budget),
            template_budget,
        )
    }

    /// Resolves a JSON template using typed overrides and a caller-owned ledger.
    pub fn from_json_with_params_and_ledger(
        bytes: &[u8],
        overrides: &BTreeMap<String, ParamValue>,
        ledger: &mut ModelLedger,
        template_budget: &TemplateBudget,
    ) -> Result<ResolvedRecipe, ModelError> {
        params::resolve(
            bytes,
            params::Overrides::Typed(overrides),
            ledger,
            template_budget,
            false,
        )
    }

    /// Resolves a JSON template using CLI overrides and a caller-owned ledger.
    pub fn from_json_with_cli_params_and_ledger(
        bytes: &[u8],
        raw_pairs: &[(String, String)],
        ledger: &mut ModelLedger,
        template_budget: &TemplateBudget,
    ) -> Result<ResolvedRecipe, ModelError> {
        params::resolve(
            bytes,
            params::Overrides::Cli(raw_pairs),
            ledger,
            template_budget,
            false,
        )
    }

    pub(crate) fn canonical_json_bounded(
        &self,
        ledger: &mut ModelLedger,
    ) -> Result<String, ModelError> {
        canonical::json_bounded(self, ledger, usize::MAX)
    }

    /// Serializes canonical v1 JSON using the caller's remaining byte and memory limits.
    pub fn canonical_json_with_ledger(
        &self,
        ledger: &mut ModelLedger,
    ) -> Result<String, ModelError> {
        self.canonical_json_bounded(ledger)
    }

    /// Serializes v1 JSON with sorted keys, frozen legacy defaults, and canonical floats.
    pub fn to_canonical_json(&self) -> Result<String, ModelError> {
        canonical::json(self)
    }

    /// Serializes canonical v1 JSON under the model's output byte and memory limits.
    pub fn to_canonical_json_bounded(&self, budget: &ModelBudget) -> Result<String, ModelError> {
        self.canonical_json_bounded(&mut ModelLedger::new(budget))
    }

    /// Returns the lowercase SHA-256 hex digest of the canonical recipe JSON.
    pub fn digest(&self) -> Result<String, ModelError> {
        self.to_canonical_json()
            .map(|json| canonical::sha256_hex(json.as_bytes()))
    }
}

pub(crate) fn charge_recipe_structure(
    recipe: &Recipe,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    crate::builder::check_recipe_depth(recipe)?;
    ledger.charge_nodes(recipe.defs.len())?;
    charge_placements(&recipe.roots, 1, ledger)?;
    for node in recipe.defs.values() {
        if let NodeDef::Group { children } = node {
            charge_placements(children, 1, ledger)?;
        }
    }
    Ok(())
}

fn charge_placements(
    placements: &[InstanceNode],
    depth: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    if placements.is_empty() {
        return Ok(());
    }
    ledger.check_depth(depth)?;
    ledger.charge_nodes(placements.len())?;
    for placement in placements {
        charge_placements(&placement.children, depth + 1, ledger)?;
    }
    Ok(())
}

/// A local transform applied as scale, Euler rotation, then translation.
///
/// Euler angles use degrees and rotate about fixed axes in X, Y, Z order.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TransformDef {
    /// Offset along the parent axes in meters.
    pub translate: [f64; 3],
    /// Rotation angles about X, Y, and Z in degrees.
    pub rotate_deg: [f64; 3],
    /// Local scale along the three coordinate axes.
    pub scale: [f64; 3],
}

impl Default for TransformDef {
    fn default() -> Self {
        Self {
            translate: [0.0; 3],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
        }
    }
}

/// One placed use of a definition, optionally with its own named children.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceNode {
    /// Name of the reusable definition being placed.
    pub source: String,
    /// Optional placement name, used by animation tracks.
    #[serde(default)]
    pub name: Option<String>,
    /// Transform relative to the parent placement or scene root.
    #[serde(default)]
    pub transform: TransformDef,
    /// Places the bottom of the transformed bounds on the parent's `Y = 0` plane.
    #[serde(default)]
    pub ground: bool,
    /// Optional material applied to this placement.
    #[serde(default)]
    pub material: Option<String>,
    /// Ordered placements relative to this placement's frame.
    #[serde(default)]
    pub children: Vec<InstanceNode>,
    /// Optional mount frame computed from this placement and its parent's source geometry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachToParent>,
    /// Optional skeletal binding for a single mesh placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<SkinBindDef>,
}

impl InstanceNode {
    /// Places a named definition with the identity transform and no overrides.
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            name: None,
            transform: TransformDef::default(),
            ground: false,
            material: None,
            children: Vec::new(),
            attach: None,
            skin: None,
        }
    }
}

/// The local coordinate axis normal to a mirror plane through the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MirrorAxis {
    /// Reflect across the local YZ plane.
    X,
    /// Reflect across the local XZ plane.
    Y,
    /// Reflect across the local XY plane.
    Z,
}

fn default_bevel_segments() -> u32 {
    1
}

fn default_face_scale() -> f64 {
    1.0
}

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn default_true() -> bool {
    true
}

fn is_true(flag: &bool) -> bool {
    *flag
}

/// One reusable procedural modeling operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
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
    /// A straight or tapered cylinder along Y.
    Cylinder {
        /// Radius at the bottom in meters.
        radius_bottom: f64,
        /// Radius at the top in meters.
        radius_top: f64,
        /// Distance between caps in meters.
        height: f64,
        /// Number of circumferential subdivisions.
        segments: u32,
    },
    /// A cone along Y with the apex at the top.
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
    /// A capsule with hemispherical ends and a cylindrical midsection along Y.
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
    /// A centered torus around Y.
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
    /// A profile extruded along Y, optionally with beveled caps.
    Extrude {
        /// Profile outline and holes in the XZ sketch plane.
        profile: Profile2D,
        /// Distance between caps in meters.
        height: f64,
        /// Optional top cap bevel inset in meters.
        #[serde(default)]
        top_chamfer: Option<f64>,
        /// Optional bottom cap bevel inset in meters.
        #[serde(default)]
        bottom_chamfer: Option<f64>,
    },
    /// A closed curve revolved around Y.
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
        /// Sampled path and frame settings.
        path: Path3D,
        /// Optional final profile scale.
        #[serde(default)]
        scale_end: Option<f64>,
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
    /// Centers a child's bottom bounds over a target's top bounds.
    PlaceOnTop {
        /// Definition supplying the support bounds.
        target: String,
        /// Definition being placed on the support.
        child: String,
        /// Additional vertical separation in meters.
        #[serde(default)]
        gap: f64,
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
