use std::collections::BTreeMap;

use baozi_import::ImportError;
use serde::{Deserialize, Deserializer, de};

use super::value::{
    finite_array, finite_f32, nonnegative_f32, optional_finite_array, optional_finite_f32, unit_f32,
};
use crate::{integer, schema::item};

/// Zero-based index into the source glTF `nodes` array.
///
/// Resolve it to a scene node with [`VrmMetadata::node_id`](super::VrmMetadata::node_id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceNodeIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// Zero-based index into the source glTF `materials` array.
///
/// Resolve it to a scene material with [`VrmMetadata::material_id`](super::VrmMetadata::material_id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceMaterialIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// Zero-based index into the source glTF `images` array.
///
/// Resolve it to a scene image with [`VrmMetadata::image_id`](super::VrmMetadata::image_id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceImageIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// Authored attribution and usage terms for the avatar.
///
/// Omitted `Option` fields remain `None`, including when the schema defines a default.
/// See the [VRM metadata schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.meta.schema.json)
/// for allowed values and defaults.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmMeta {
    /// Display name of the avatar model.
    pub name: Option<String>,
    /// Authored version of the avatar model.
    pub version: Option<String>,
    /// Names of the model's authors in source order.
    #[serde(default)]
    pub authors: Vec<String>,
    /// Copyright notice for the model.
    pub copyright_information: Option<String>,
    /// Contact information for the authors.
    pub contact_information: Option<String>,
    /// References to source material or original works used by the model.
    #[serde(default)]
    pub references: Vec<String>,
    /// License notices for incorporated third-party works.
    pub third_party_licenses: Option<String>,
    /// Source image reference. Embedded thumbnails are retained in the scene image arena.
    /// An external URI is loaded only when a selected texture already references that image.
    pub thumbnail_image: Option<VrmSourceImageIndex>,
    /// URL of the VRM license governing use of the avatar.
    pub license_url: Option<String>,
    /// Who may perform as the avatar, such as `onlyAuthor` or `everyone`.
    pub avatar_permission: Option<String>,
    /// Whether the avatar may be used in excessively violent content.
    pub allow_excessively_violent_usage: Option<bool>,
    /// Whether the avatar may be used in excessively sexual content.
    pub allow_excessively_sexual_usage: Option<bool>,
    /// Permitted commercial usage tier, from personal nonprofit to corporate use.
    pub commercial_usage: Option<String>,
    /// Whether the avatar may be used in political or religious content.
    pub allow_political_or_religious_usage: Option<bool>,
    /// Whether the avatar may be used in content involving antisocial activity or hate speech.
    pub allow_antisocial_or_hate_usage: Option<bool>,
    /// Whether the license requires displaying model credits.
    pub credit_notation: Option<String>,
    /// Whether the avatar may be redistributed.
    pub allow_redistribution: Option<bool>,
    /// Terms for modifying the avatar or redistributing modified versions.
    pub modification: Option<String>,
    /// URL of additional license terms for the avatar.
    pub other_license_url: Option<String>,
}

/// Humanoid bone bindings keyed by their VRM names.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmHumanoid {
    /// Source node bindings for VRM bone names such as `hips` or `leftHand`.
    pub human_bones: BTreeMap<String, VrmHumanBone>,
}

/// The source node assigned to a humanoid bone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct VrmHumanBone {
    /// Source glTF node that serves as this humanoid bone.
    pub node: VrmSourceNodeIndex,
}

/// Visibility annotations for a first-person camera.
///
/// The [first-person specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/firstPerson.md)
/// treats unannotated meshes as [`VrmMeshAnnotationKind::Auto`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmFirstPerson {
    /// Per-node visibility rules for meshes in the avatar.
    #[serde(default)]
    pub mesh_annotations: Vec<VrmMeshAnnotation>,
}

/// Visibility of the mesh attached to a source glTF node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct VrmMeshAnnotation {
    /// Source glTF node whose attached mesh is annotated.
    pub node: VrmSourceNodeIndex,
    /// Camera perspective in which the mesh is visible.
    #[serde(rename = "type")]
    pub kind: VrmMeshAnnotationKind,
}

/// Camera visibility policy for a first-person mesh annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmMeshAnnotationKind {
    /// Hide triangles with vertices weighted to the head bone or its descendants in first-person view.
    Auto,
    /// Show the mesh in both first- and third-person views.
    Both,
    /// Show the mesh only in third-person view.
    ThirdPersonOnly,
    /// Show the mesh only in first-person view.
    FirstPersonOnly,
}

/// Eye gaze configuration in the source model's coordinate system.
///
/// See the [LookAt specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/lookAt.md).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmLookAt {
    /// Offset of the gaze origin in the head bone's local coordinates, in meters.
    #[serde(default, deserialize_with = "optional_finite_array")]
    pub offset_from_head_bone: Option<[f32; 3]>,
    /// Whether gaze output drives bone rotations or an expression weight.
    #[serde(rename = "type")]
    pub kind: Option<VrmLookAtKind>,
    /// Mapping for horizontal rotation of an eye toward the nose in bone mode.
    pub range_map_horizontal_inner: Option<VrmLookAtRange>,
    /// Mapping for outward horizontal eye rotation or left/right gaze expression weights.
    pub range_map_horizontal_outer: Option<VrmLookAtRange>,
    /// Input/output mapping for downward gaze.
    pub range_map_vertical_down: Option<VrmLookAtRange>,
    /// Input/output mapping for upward gaze.
    pub range_map_vertical_up: Option<VrmLookAtRange>,
}

/// Destination controlled by a VRM LookAt mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmLookAtKind {
    /// Rotate the humanoid eye bones. Output values are angles in degrees.
    Bone,
    /// Drive an expression. Output values are expression weights.
    Expression,
}

/// Mapping from an input angle in degrees to a bone angle or expression weight.
///
/// See the [LookAt range schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.lookAt.rangeMap.schema.json).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmLookAtRange {
    /// Input yaw or pitch magnitude in degrees at which the output saturates.
    /// The VRM schema specifies `0.0..=180.0`. Deserialization checks for a finite `f32`.
    #[serde(default, deserialize_with = "optional_finite_f32")]
    pub input_max_value: Option<f32>,
    /// Saturation value for a mapped angle, in degrees for bone mode or as a weight for
    /// expression mode.
    #[serde(default, deserialize_with = "optional_finite_f32")]
    pub output_scale: Option<f32>,
}

/// Standard and custom expressions keyed by their authored names.
///
/// See the [expression specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/expressions.md).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmExpressions {
    /// Standard VRM expression presets, keyed by names such as `happy` or `blink`.
    #[serde(default)]
    pub preset: BTreeMap<String, VrmExpression>,
    /// Additional expressions keyed by names supplied by the asset.
    #[serde(default)]
    pub custom: BTreeMap<String, VrmExpression>,
}

/// Bindings and override policy for one VRM expression.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmExpression {
    /// Morph target contributions scaled by the expression weight.
    #[serde(default)]
    pub morph_target_binds: Vec<VrmMorphTargetBind>,
    /// Material color values applied when the expression is active.
    #[serde(default)]
    pub material_color_binds: Vec<VrmMaterialColorBind>,
    /// UV scale and offset values applied when the expression is active.
    #[serde(default)]
    pub texture_transform_binds: Vec<VrmTextureTransformBind>,
    /// When true, weights above `0.5` evaluate to `1.0` and all others evaluate to `0.0`.
    #[serde(default)]
    pub is_binary: bool,
    /// How this expression affects procedural blink weights.
    #[serde(default)]
    pub override_blink: VrmExpressionOverride,
    /// How this expression affects procedural gaze weights.
    #[serde(default)]
    pub override_look_at: VrmExpressionOverride,
    /// How this expression affects procedural lip-sync weights.
    #[serde(default)]
    pub override_mouth: VrmExpressionOverride,
}

/// How an expression affects the weights of a procedural expression category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmExpressionOverride {
    /// Preserve the target expression weights.
    #[default]
    None,
    /// Set the target expression weights to zero whenever this expression has positive weight.
    Block,
    /// Reduce the target expression weights in proportion to this expression's effective weight.
    Blend,
}

/// One expression binding to a morph target.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VrmMorphTargetBind {
    /// Source glTF node containing the target mesh.
    pub node: VrmSourceNodeIndex,
    /// Morph target index within the mesh attached to `node`.
    #[serde(deserialize_with = "integer::deserialize")]
    pub index: u32,
    /// Morph target weight at full expression strength. VRM specifies `0.0..=1.0`.
    /// Deserialization checks for a finite `f32`.
    #[serde(deserialize_with = "finite_f32")]
    pub weight: f32,
}

/// One expression binding to a material color channel.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmMaterialColorBind {
    /// Source glTF material whose color is changed.
    pub material: VrmSourceMaterialIndex,
    /// Material color channel receiving [`Self::target_value`].
    #[serde(rename = "type")]
    pub kind: VrmMaterialColorKind,
    /// Target color as RGBA. Only RGBA material parameters use the alpha component.
    #[serde(deserialize_with = "finite_array")]
    pub target_value: [f32; 4],
}

/// Material color channel controlled by an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmMaterialColorKind {
    /// glTF `baseColorFactor`.
    Color,
    /// glTF `emissiveFactor`.
    EmissionColor,
    /// MToon `shadeColorFactor`.
    ShadeColor,
    /// MToon `matcapFactor`.
    MatcapColor,
    /// MToon `parametricRimColorFactor`.
    RimColor,
    /// MToon `outlineColorFactor`.
    OutlineColor,
}

/// One expression binding to a material's `TEXCOORD_0` transform.
/// The transform applies to all UV-mapped textures of the material.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VrmTextureTransformBind {
    /// Source glTF material whose texture coordinates are changed.
    pub material: VrmSourceMaterialIndex,
    /// UV scale. Defaults to `[1.0, 1.0]`.
    #[serde(default = "unit_uv_scale", deserialize_with = "finite_array")]
    pub scale: [f32; 2],
    /// UV offset. Defaults to `[0.0, 0.0]`.
    #[serde(default, deserialize_with = "finite_array")]
    pub offset: [f32; 2],
}

fn unit_uv_scale() -> [f32; 2] {
    [1.0; 2]
}

/// Spring chains and collider tables in their original source order.
///
/// See the [`VRMC_springBone` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_springBone-1.0/schema/VRMC_springBone.schema.json).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpringBone {
    /// Authored extension version. The importer accepts `"1.0"`.
    pub spec_version: String,
    /// Colliders addressed by [`VrmColliderGroup::colliders`].
    #[serde(default, deserialize_with = "nonempty_vec")]
    pub colliders: Vec<VrmCollider>,
    /// Collider groups addressed by [`VrmSpring::collider_groups`].
    #[serde(default)]
    pub collider_groups: Vec<VrmColliderGroup>,
    /// Spring chains to simulate for the avatar.
    #[serde(default)]
    pub springs: Vec<VrmSpring>,
}

impl VrmSpringBone {
    pub(super) fn nodes(&self) -> impl Iterator<Item = VrmSourceNodeIndex> + '_ {
        self.colliders
            .iter()
            .map(|collider| collider.node)
            .chain(self.springs.iter().flat_map(|spring| {
                spring
                    .center
                    .into_iter()
                    .chain(spring.joints.iter().map(|joint| joint.node))
            }))
    }

    pub(super) fn validate_links(
        &self,
        mut check_cancelled: impl FnMut() -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        for collider in &self.colliders {
            check_cancelled()?;
            if collider.shape.sphere.is_some() == collider.shape.capsule.is_some() {
                return Err(ImportError::invalid_data(
                    "VRMC_springBone collider shape must specify exactly one sphere or capsule",
                ));
            }
        }
        for group in &self.collider_groups {
            for &index in &group.colliders {
                check_cancelled()?;
                item(&self.colliders, index as usize, "VRM spring collider")?;
            }
        }
        for spring in &self.springs {
            for &index in &spring.collider_groups {
                check_cancelled()?;
                item(
                    &self.collider_groups,
                    index as usize,
                    "VRM spring collider group",
                )?;
            }
        }
        Ok(())
    }
}

/// A collision volume attached to a source glTF node.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmCollider {
    /// Source node that supplies the collider's local coordinate frame.
    pub node: VrmSourceNodeIndex,
    /// Collider geometry in the node's local coordinates.
    pub shape: VrmColliderShape,
}

/// One collider shape, defined in the local coordinates of its node.
///
/// Import requires exactly one of [`Self::sphere`] or [`Self::capsule`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmColliderShape {
    /// Sphere defined by its center and radius.
    pub sphere: Option<VrmSphere>,
    /// Capsule defined by its two end centers and radius.
    pub capsule: Option<VrmCapsule>,
}

/// A sphere in the collider node's local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VrmSphere {
    /// Sphere center relative to the node origin, in meters. Defaults to the origin.
    #[serde(deserialize_with = "finite_array")]
    pub offset: [f32; 3],
    /// Nonnegative radius in meters. Defaults to `0.0`.
    #[serde(deserialize_with = "nonnegative_f32")]
    pub radius: f32,
}

/// A capsule in the collider node's local coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VrmCapsule {
    /// Center of the head cap relative to the node origin, in meters. Defaults to the origin.
    #[serde(deserialize_with = "finite_array")]
    pub offset: [f32; 3],
    /// Nonnegative radius of the caps and cylinder, in meters. Defaults to `0.0`.
    #[serde(deserialize_with = "nonnegative_f32")]
    pub radius: f32,
    /// Center of the tail cap relative to the node origin, in meters. Defaults to the origin.
    #[serde(deserialize_with = "finite_array")]
    pub tail: [f32; 3],
}

/// A reusable set of colliders that spring chains can reference.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmColliderGroup {
    /// Optional authored label for the group.
    pub name: Option<String>,
    /// Indices into [`VrmSpringBone::colliders`].
    #[serde(deserialize_with = "nonempty_indices")]
    pub colliders: Vec<u32>,
}

/// A spring chain and the collider groups it interacts with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpring {
    /// Optional authored label for the chain.
    pub name: Option<String>,
    /// Joints in root-to-tip order. VRM requires each joint to descend from its predecessor.
    /// The final joint supplies the tail position.
    #[serde(deserialize_with = "nonempty_vec")]
    pub joints: Vec<VrmSpringJoint>,
    /// Indices into [`VrmSpringBone::collider_groups`].
    #[serde(default, deserialize_with = "integer::vec")]
    pub collider_groups: Vec<u32>,
    /// Source node defining the coordinate frame for inertia. World space is the default.
    pub center: Option<VrmSourceNodeIndex>,
}

/// Simulation settings for a joint in a spring chain.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpringJoint {
    /// Source glTF node represented by this joint.
    pub node: VrmSourceNodeIndex,
    /// Nonnegative collision sphere radius in meters. Defaults to `0.0`.
    #[serde(default, deserialize_with = "nonnegative_f32")]
    pub hit_radius: f32,
    /// Nonnegative strength pulling the segment toward its rest pose. Defaults to `1.0`.
    #[serde(default = "unit_stiffness", deserialize_with = "nonnegative_f32")]
    pub stiffness: f32,
    /// Nonnegative gravity strength along [`Self::gravity_dir`]. Defaults to `0.0`.
    #[serde(default, deserialize_with = "nonnegative_f32")]
    pub gravity_power: f32,
    /// Gravity direction evaluated in world space. Defaults to `[0.0, -1.0, 0.0]`.
    #[serde(default = "down_gravity", deserialize_with = "finite_array")]
    pub gravity_dir: [f32; 3],
    /// Fraction of inertia removed per update in `0.0..=1.0`. Defaults to `0.5`.
    #[serde(default = "default_drag_force", deserialize_with = "unit_f32")]
    pub drag_force: f32,
}

fn unit_stiffness() -> f32 {
    1.0
}

fn down_gravity() -> [f32; 3] {
    [0.0, -1.0, 0.0]
}

fn default_drag_force() -> f32 {
    0.5
}

fn nonempty_vec<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Vec<T>, D::Error> {
    require_nonempty(Vec::deserialize(input)?)
}

fn nonempty_indices<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u32>, D::Error> {
    require_nonempty(integer::vec(input)?)
}

fn require_nonempty<T, E: de::Error>(values: Vec<T>) -> Result<Vec<T>, E> {
    if values.is_empty() {
        return Err(E::invalid_length(0, &"a non-empty VRM array"));
    }
    Ok(values)
}
