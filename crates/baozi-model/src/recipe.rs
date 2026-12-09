//! Recipe v1 authoring types and canonical JSON identity.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::budget::{ModelBudget, ModelLedger};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::material::MaterialDef;
use crate::rig::{SkeletonDef, SkinBindDef};

mod animation;
mod assembly;
mod canonical;
mod conditioning;
pub mod metadata;
mod node;
pub mod params;
/// Declarative sweep paths.
pub mod path;
mod physics;
pub(crate) mod surface;
/// Parsing and formatting for the `.bzi 1` recipe language.
pub mod text;
mod textures;

pub use crate::ops::NormalTransferMode;
pub use crate::primitives::{HullCapStyle, SkeletonHullNode};
pub use animation::*;
pub(crate) use assembly::ALIGN_AXES_REQUIRED;
pub use assembly::{AlignAnchor, AttachToParent, AxisAlign};
pub use conditioning::{CollisionProxyKind, ExternalCleanupStep};
pub(crate) use node::normalize_profile;
pub use node::{FaceFeatureOp, FaceFrameOrigin, NodeDef};
pub use params::{ParamDecl, ParamKind, ParamValue, ResolvedRecipe, TemplateBudget};
pub use path::PathSpec;
pub use physics::{
    JointActuatorDef, JointActuatorMode, JointAuthoringDef, JointLimitsDef, JointMimicDef,
    KinematicJointKind, RigidBodyDef, RigidBodyKind,
};
pub use surface::{
    CavityAoSpec, DecalGradient, DecalMode, DecalPattern, DecalProjection, EdgeWearSpec, FrameSpec,
    RoughnessNoiseSpec,
};
pub use textures::{TextureDef, TextureDefinitions};

pub use canonical::compute_build_key;
pub(crate) use canonical::tag_surface_build;
pub(crate) use physics::{validate_collision_references, validate_rigid_body_scale};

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

/// Positive vertical axis for recipe geometry and semantic placement.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpAxis {
    /// The glTF convention, with +Y vertical.
    #[default]
    #[serde(alias = "y")]
    PosY,
    /// The robotics and Blender scene convention, with +Z vertical.
    #[serde(alias = "z")]
    PosZ,
}

impl UpAxis {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::PosY => 1,
            Self::PosZ => 2,
        }
    }

    pub(crate) const fn direction(self) -> [f64; 3] {
        match self {
            Self::PosY => [0.0, 1.0, 0.0],
            Self::PosZ => [0.0, 0.0, 1.0],
        }
    }

    pub(crate) const fn scene_space(self) -> baozi_core::SceneSpace {
        match self {
            Self::PosY => baozi_core::SceneSpace::GLTF,
            Self::PosZ => baozi_core::SceneSpace::BLENDER,
        }
    }
}

/// A versioned procedural model with named definitions and ordered placements.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Recipe {
    /// Version of the JSON operation graph.
    pub schema_version: u32,
    /// Positive vertical axis. Legacy JSON without this field defaults to +Y.
    #[serde(default)]
    pub up_axis: UpAxis,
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
    /// Named procedural and resolver-backed textures shared by material bindings.
    #[serde(default, skip_serializing_if = "texture_definitions_empty")]
    pub textures: TextureDefinitions,
}

fn texture_definitions_empty(textures: &TextureDefinitions) -> bool {
    textures.is_empty()
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            up_axis: UpAxis::default(),
            name: None,
            materials: BTreeMap::new(),
            defs: BTreeMap::new(),
            roots: Vec::new(),
            animations: Vec::new(),
            motions: Vec::new(),
            skeletons: BTreeMap::new(),
            textures: TextureDefinitions::default(),
        }
    }
}

impl Recipe {
    /// Visits authored external scene and image references, including unplaced definitions.
    /// The same reference may occur more than once.
    pub fn external_assets(&self) -> impl Iterator<Item = &str> {
        self.defs
            .values()
            .filter_map(|def| match def {
                NodeDef::ExternalPart { logical_ref }
                | NodeDef::ExternalSolid { logical_ref, .. } => Some(logical_ref.as_str()),
                _ => None,
            })
            .chain(self.external_images())
    }

    /// Visits authored PNG and SVG references in textures and decal patterns.
    pub fn external_images(&self) -> impl Iterator<Item = &str> {
        self.textures
            .values()
            .filter_map(TextureDef::image_ref)
            .chain(self.defs.values().filter_map(|def| match def {
                NodeDef::ProjectDecal { pattern, .. } => pattern.image_ref(),
                _ => None,
            }))
    }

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

    /// Serializes canonical JSON after the compiler has validated all graph references.
    pub(crate) fn canonical_json_after_graph_validation(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<String, ModelError> {
        canonical::json_after_graph_validation(self, ledger, control)
    }

    /// Serializes canonical v1 JSON using the caller's remaining byte and memory limits.
    pub fn canonical_json_with_ledger(
        &self,
        ledger: &mut ModelLedger,
    ) -> Result<String, ModelError> {
        canonical::json_bounded(self, ledger, usize::MAX)
    }

    /// Serializes v1 JSON with sorted keys, an explicit up axis, and canonical floats.
    pub fn to_canonical_json(&self) -> Result<String, ModelError> {
        canonical::json(self)
    }

    /// Serializes canonical v1 JSON under the model's output byte and memory limits.
    pub fn to_canonical_json_bounded(&self, budget: &ModelBudget) -> Result<String, ModelError> {
        self.canonical_json_with_ledger(&mut ModelLedger::new(budget))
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
    check_recipe_depth(recipe)?;
    ledger.charge_nodes(recipe.defs.len())?;
    charge_placements(&recipe.roots, 1, ledger)?;
    for node in recipe.defs.values() {
        if let NodeDef::Group { children } = node {
            charge_placements(children, 1, ledger)?;
        }
    }
    Ok(())
}

fn check_recipe_depth(recipe: &Recipe) -> Result<(), ModelError> {
    crate::builder::check_recipe_depth(recipe)?;
    for (name, node) in &recipe.defs {
        if let NodeDef::FaceFeature {
            operation: FaceFeatureOp::InFrame { operation, .. },
            ..
        } = node
            && !matches!(
                operation.as_ref(),
                FaceFeatureOp::CutExtrude { .. } | FaceFeatureOp::BossExtrude { .. }
            )
        {
            return Err(ModelError::new(
                crate::ModelErrorKind::InvalidRecipe,
                "in_frame requires a cut_extrude or boss_extrude operation",
            )
            .at_definition(name));
        }
        for frame in node.frame_specs() {
            // Socket frames are nested under defs, the node, operation and socket map.
            frame
                .check_json_depth(5)
                .map_err(|error| error.at_definition(name))?;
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

/// A placed definition or a transform-only frame, optionally with children.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceNode {
    /// Name of the reusable definition being placed, or `None` for a pivot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Optional placement name, used by animation tracks.
    #[serde(default)]
    pub name: Option<String>,
    /// Transform relative to the parent placement or scene root.
    #[serde(default)]
    pub transform: TransformDef,
    /// Seats the transformed bounds, including children, at zero along the scene's up axis.
    #[serde(default)]
    pub ground: bool,
    /// Optional material applied to this placement. Requires a source definition.
    #[serde(default)]
    pub material: Option<String>,
    /// Ordered placements relative to this placement's frame.
    #[serde(default)]
    pub children: Vec<InstanceNode>,
    /// Optional mount frame computed from this placement and its parent's source geometry.
    /// Both placements must have a source definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachToParent>,
    /// Optional skeletal binding for a single mesh placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<SkinBindDef>,
    /// Named morph weight overrides for this occurrence of a mesh or external asset.
    /// Use `mesh/morph` or `#mesh_ordinal/morph` to select a mesh instance explicitly.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub morph_weights: BTreeMap<String, f64>,
    /// Optional rigid-body parameters for this link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigid_body: Option<RigidBodyDef>,
    /// Optional joint connecting this link directly to its parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<JointAuthoringDef>,
    /// Optional definition providing collision-only geometry in this link's frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<String>,
    /// Marks a named placement as a massless reference frame.
    #[serde(default, skip_serializing_if = "is_default")]
    pub site: bool,
}

impl InstanceNode {
    /// Places a named definition with the identity transform and no overrides.
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: Some(source.into()),
            ..Self::pivot()
        }
    }

    /// Creates a transform-only placement with the identity transform and no children.
    pub fn pivot() -> Self {
        Self {
            source: None,
            name: None,
            transform: TransformDef::default(),
            ground: false,
            material: None,
            children: Vec::new(),
            attach: None,
            skin: None,
            morph_weights: BTreeMap::new(),
            rigid_body: None,
            joint: None,
            collision: None,
            site: false,
        }
    }

    pub(crate) fn label(&self) -> &str {
        self.name
            .as_deref()
            .or(self.source.as_deref())
            .unwrap_or("pivot")
    }

    pub(crate) fn needs_link(&self) -> bool {
        self.rigid_body.is_some() || self.joint.is_some() || self.collision.is_some() || self.site
    }

    pub(crate) fn validate_fields(&self) -> Result<(), ModelError> {
        if let Some(skin) = &self.skin {
            skin.validate_source()?;
        }
        for (channel, &weight) in &self.morph_weights {
            if channel.is_empty() || !weight.is_finite() || !(weight as f32).is_finite() {
                return Err(crate::rig::invalid(format!(
                    "morph_weights requires a nonempty channel and a finite f32 weight, got {channel:?}: {weight}"
                )));
            }
        }
        if self.site
            && (self.name.as_deref().is_none_or(str::is_empty)
                || self.source.is_some()
                || self.rigid_body.is_some()
                || self.joint.is_some()
                || self.collision.is_some())
        {
            return Err(ModelError::new(
                crate::ModelErrorKind::InvalidRecipe,
                "site requires a name and a transform-only placement without link physics",
            ));
        }
        if self.source.is_some() {
            return Ok(());
        }
        let field = if self.attach.is_some() {
            "attach"
        } else if self.skin.is_some() {
            "skin"
        } else if !self.morph_weights.is_empty() {
            "morph_weights"
        } else if self.material.is_some() {
            "material"
        } else {
            return Ok(());
        };
        Err(ModelError::new(
            crate::ModelErrorKind::InvalidRecipe,
            format!("`{field}` requires a placement source"),
        ))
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

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ModelErrorKind;
    use baozi_core::CancellationToken;

    #[test]
    fn collision_graph_and_validated_canonical_json_honor_cancellation() {
        let budget = ModelBudget::default();
        let recipe = Recipe::from_json_bounded(
            br#"{"schema_version":1,"defs":{"body":{"op":"box","size":[1,1,1]}},"roots":[{"source":"body","collision":"body"}]}"#,
            &budget,
        )
        .unwrap();
        let mut ledger = ModelLedger::new(&budget);
        let cancel = CancellationToken::new();
        let control = CsgControl {
            cancel: Some(&cancel),
            ..CsgControl::default()
        };
        crate::compile::validate_graph(&recipe, &mut ledger, control).unwrap();
        let usage = ledger.usage();
        cancel.cancel();

        let error = recipe
            .canonical_json_after_graph_validation(&mut ledger, control)
            .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
        let error = physics::validate_collision_references_with_control(
            &recipe,
            Some(&mut ledger),
            control,
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
        assert_eq!(ledger.usage(), usage);
    }
}
