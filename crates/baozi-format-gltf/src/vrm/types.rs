use std::collections::BTreeMap;

use baozi_import::ImportError;
use serde::{Deserialize, Deserializer, de};

use super::value::{
    finite_array, finite_f32, nonnegative_f32, optional_finite_array, optional_finite_f32, unit_f32,
};
use crate::{integer, schema::item};

/// An index into the source glTF `nodes` array, not a scene `NodeId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceNodeIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// An index into the source glTF `materials` array, not a scene `MaterialId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceMaterialIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// An index into the source glTF `images` array, not a scene `ImageId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct VrmSourceImageIndex(#[serde(deserialize_with = "integer::deserialize")] pub u32);

/// Authored attribution and usage terms for the avatar.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmMeta {
    pub name: Option<String>,
    pub version: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    pub copyright_information: Option<String>,
    pub contact_information: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    pub third_party_licenses: Option<String>,
    /// Source image reference. Embedded thumbnails are retained in the scene image arena.
    /// An external URI is loaded only when a selected texture already references that image.
    pub thumbnail_image: Option<VrmSourceImageIndex>,
    pub license_url: Option<String>,
    pub avatar_permission: Option<String>,
    pub allow_excessively_violent_usage: Option<bool>,
    pub allow_excessively_sexual_usage: Option<bool>,
    pub commercial_usage: Option<String>,
    pub allow_political_or_religious_usage: Option<bool>,
    pub allow_antisocial_or_hate_usage: Option<bool>,
    pub credit_notation: Option<String>,
    pub allow_redistribution: Option<bool>,
    pub modification: Option<String>,
    pub other_license_url: Option<String>,
}

/// Humanoid bone bindings keyed by their VRM names.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmHumanoid {
    pub human_bones: BTreeMap<String, VrmHumanBone>,
}

/// The source node assigned to a humanoid bone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct VrmHumanBone {
    pub node: VrmSourceNodeIndex,
}

/// Visibility annotations for a first-person camera.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmFirstPerson {
    #[serde(default)]
    pub mesh_annotations: Vec<VrmMeshAnnotation>,
}

/// Visibility of the mesh attached to a source glTF node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct VrmMeshAnnotation {
    pub node: VrmSourceNodeIndex,
    #[serde(rename = "type")]
    pub kind: VrmMeshAnnotationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmMeshAnnotationKind {
    Auto,
    Both,
    ThirdPersonOnly,
    FirstPersonOnly,
}

/// Eye gaze configuration in the source model's coordinate system.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmLookAt {
    #[serde(default, deserialize_with = "optional_finite_array")]
    pub offset_from_head_bone: Option<[f32; 3]>,
    #[serde(rename = "type")]
    pub kind: Option<VrmLookAtKind>,
    pub range_map_horizontal_inner: Option<VrmLookAtRange>,
    pub range_map_horizontal_outer: Option<VrmLookAtRange>,
    pub range_map_vertical_down: Option<VrmLookAtRange>,
    pub range_map_vertical_up: Option<VrmLookAtRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmLookAtKind {
    Bone,
    Expression,
}

/// Mapping from an input angle in degrees to a bone angle or expression weight.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmLookAtRange {
    #[serde(default, deserialize_with = "optional_finite_f32")]
    pub input_max_value: Option<f32>,
    #[serde(default, deserialize_with = "optional_finite_f32")]
    pub output_scale: Option<f32>,
}

/// Standard and custom expressions keyed by their authored names.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmExpressions {
    #[serde(default)]
    pub preset: BTreeMap<String, VrmExpression>,
    #[serde(default)]
    pub custom: BTreeMap<String, VrmExpression>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmExpression {
    #[serde(default)]
    pub morph_target_binds: Vec<VrmMorphTargetBind>,
    #[serde(default)]
    pub material_color_binds: Vec<VrmMaterialColorBind>,
    #[serde(default)]
    pub texture_transform_binds: Vec<VrmTextureTransformBind>,
    #[serde(default)]
    pub is_binary: bool,
    #[serde(default)]
    pub override_blink: VrmExpressionOverride,
    #[serde(default)]
    pub override_look_at: VrmExpressionOverride,
    #[serde(default)]
    pub override_mouth: VrmExpressionOverride,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmExpressionOverride {
    #[default]
    None,
    Block,
    Blend,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VrmMorphTargetBind {
    pub node: VrmSourceNodeIndex,
    /// Morph target index within the mesh attached to `node`.
    #[serde(deserialize_with = "integer::deserialize")]
    pub index: u32,
    #[serde(deserialize_with = "finite_f32")]
    pub weight: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmMaterialColorBind {
    pub material: VrmSourceMaterialIndex,
    #[serde(rename = "type")]
    pub kind: VrmMaterialColorKind,
    #[serde(deserialize_with = "finite_array")]
    pub target_value: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VrmMaterialColorKind {
    Color,
    EmissionColor,
    ShadeColor,
    MatcapColor,
    RimColor,
    OutlineColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VrmTextureTransformBind {
    pub material: VrmSourceMaterialIndex,
    #[serde(default = "unit_uv_scale", deserialize_with = "finite_array")]
    pub scale: [f32; 2],
    #[serde(default, deserialize_with = "finite_array")]
    pub offset: [f32; 2],
}

fn unit_uv_scale() -> [f32; 2] {
    [1.0; 2]
}

/// Spring chains and collider tables in their original source order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpringBone {
    pub spec_version: String,
    #[serde(default, deserialize_with = "nonempty_vec")]
    pub colliders: Vec<VrmCollider>,
    #[serde(default)]
    pub collider_groups: Vec<VrmColliderGroup>,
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

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmCollider {
    pub node: VrmSourceNodeIndex,
    pub shape: VrmColliderShape,
}

/// One collider shape, defined in the local coordinates of its node.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmColliderShape {
    pub sphere: Option<VrmSphere>,
    pub capsule: Option<VrmCapsule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VrmSphere {
    #[serde(deserialize_with = "finite_array")]
    pub offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct VrmCapsule {
    #[serde(deserialize_with = "finite_array")]
    pub offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    pub radius: f32,
    #[serde(deserialize_with = "finite_array")]
    pub tail: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VrmColliderGroup {
    pub name: Option<String>,
    /// Indices into [`VrmSpringBone::colliders`].
    #[serde(deserialize_with = "nonempty_indices")]
    pub colliders: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpring {
    pub name: Option<String>,
    #[serde(deserialize_with = "nonempty_vec")]
    pub joints: Vec<VrmSpringJoint>,
    /// Indices into [`VrmSpringBone::collider_groups`].
    #[serde(default, deserialize_with = "integer::vec")]
    pub collider_groups: Vec<u32>,
    pub center: Option<VrmSourceNodeIndex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VrmSpringJoint {
    pub node: VrmSourceNodeIndex,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    pub hit_radius: f32,
    #[serde(default = "unit_stiffness", deserialize_with = "nonnegative_f32")]
    pub stiffness: f32,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    pub gravity_power: f32,
    #[serde(default = "down_gravity", deserialize_with = "finite_array")]
    pub gravity_dir: [f32; 3],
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
