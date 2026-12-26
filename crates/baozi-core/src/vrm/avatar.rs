use std::collections::BTreeMap;

use crate::{ImageId, MaterialId, MeshInstanceId, MetadataMap, NodeId, Scene};

use super::remap_id;

/// An avatar profile expressed using the VRM 1.0 schema.
///
/// The VRM 1.0 schema requires [`Self::meta`] and [`Self::humanoid`].
/// See the [`VRMC_vrm` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.schema.json).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmAvatar {
    /// Authored extension version, such as `"1.0"`.
    pub spec_version: String,
    /// Avatar attribution and usage terms.
    pub meta: Option<VrmMeta>,
    /// Mapping from humanoid bone names to scene nodes.
    pub humanoid: Option<VrmHumanoid>,
    /// Mesh visibility settings for first- and third-person views.
    pub first_person: Option<VrmFirstPerson>,
    /// Gaze settings for driving eye bones or expressions.
    pub look_at: Option<VrmLookAt>,
    /// Preset and custom expression bindings.
    pub expressions: Option<VrmExpressions>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Authored attribution and usage terms for the avatar.
///
/// Omitted `Option` fields remain `None`, including when the schema defines a default.
/// See the [VRM metadata schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.meta.schema.json)
/// for allowed values and defaults.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmMeta {
    /// Display name of the avatar model.
    pub name: Option<String>,
    /// Authored version of the avatar model.
    pub version: Option<String>,
    /// Names of the model's authors in source order.
    pub authors: Vec<String>,
    /// Copyright notice for the model.
    pub copyright_information: Option<String>,
    /// Contact information for the authors.
    pub contact_information: Option<String>,
    /// References to source material or original works used by the model.
    pub references: Vec<String>,
    /// License notices for incorporated third-party works.
    pub third_party_licenses: Option<String>,
    /// Thumbnail image in the scene image arena.
    pub thumbnail_image: Option<ImageId>,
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
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Humanoid bone bindings keyed by their VRM names.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmHumanoid {
    /// Scene node bindings for VRM bone names such as `hips` or `leftHand`.
    pub human_bones: BTreeMap<String, VrmHumanBone>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    /// Unmodeled members of the `humanBones` dictionary can be stored in a nested
    /// map at `humanBones`. The typed entries in [`Self::human_bones`] take precedence.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// The scene node assigned to a humanoid bone.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmHumanBone {
    /// Scene node that serves as this humanoid bone.
    pub node: NodeId,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Visibility annotations for a first-person camera.
///
/// The [first-person specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/firstPerson.md)
/// treats unannotated meshes as [`VrmMeshAnnotationKind::Auto`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmFirstPerson {
    /// Explicit VRM 0.x first-person bone. `None` uses the default reference frame.
    #[cfg_attr(feature = "serde", serde(default))]
    pub first_person_bone: Option<NodeId>,
    /// Per-node visibility rules for meshes in the avatar.
    pub mesh_annotations: Vec<VrmMeshAnnotation>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Visibility of the mesh attached to a scene node.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmMeshAnnotation {
    /// Scene node whose attached mesh is annotated.
    pub node: NodeId,
    /// Camera perspective in which the mesh is visible.
    pub kind: VrmMeshAnnotationKind,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Camera visibility policy for a first-person mesh annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmLookAt {
    /// Offset of the gaze origin in the head bone's local coordinates, in meters.
    /// For VRM 0.x, an explicit [`VrmFirstPerson::first_person_bone`] supplies the frame.
    pub offset_from_head_bone: Option<[f32; 3]>,
    /// Whether gaze output drives bone rotations or an expression weight.
    pub kind: Option<VrmLookAtKind>,
    /// Mapping for horizontal rotation of an eye toward the nose in bone mode.
    pub range_map_horizontal_inner: Option<VrmLookAtRange>,
    /// Mapping for outward horizontal eye rotation or left/right gaze expression weights.
    pub range_map_horizontal_outer: Option<VrmLookAtRange>,
    /// Input/output mapping for downward gaze.
    pub range_map_vertical_down: Option<VrmLookAtRange>,
    /// Input/output mapping for upward gaze.
    pub range_map_vertical_up: Option<VrmLookAtRange>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Destination controlled by a VRM LookAt mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum VrmLookAtKind {
    /// Rotate the humanoid eye bones. Output values are angles in degrees.
    Bone,
    /// Drive an expression. Output values are expression weights.
    Expression,
}

/// Mapping from an input angle in degrees to a bone angle or expression weight.
///
/// See the [LookAt range schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.lookAt.rangeMap.schema.json).
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmLookAtRange {
    /// Input yaw or pitch magnitude in degrees at which the output saturates.
    /// The VRM schema specifies `0.0..=180.0`.
    pub input_max_value: Option<f32>,
    /// Saturation value for a mapped angle, in degrees for bone mode or as a weight for
    /// expression mode.
    pub output_scale: Option<f32>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Standard and custom expressions keyed by their authored names.
///
/// See the [expression specification](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/expressions.md).
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmExpressions {
    /// Standard VRM expression presets, keyed by names such as `happy` or `blink`.
    pub preset: BTreeMap<String, VrmExpression>,
    /// Additional expressions keyed by names supplied by the asset.
    pub custom: BTreeMap<String, VrmExpression>,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    /// Unmodeled members of the `preset` dictionary can be stored in a nested map
    /// at `preset`. The typed entries in [`Self::preset`] take precedence.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Bindings and override policy for one VRM expression.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmExpression {
    /// Morph target contributions scaled by the expression weight.
    pub morph_target_binds: Vec<VrmMorphTargetBind>,
    /// Material color values applied when the expression is active.
    pub material_color_binds: Vec<VrmMaterialColorBind>,
    /// UV scale and offset values applied when the expression is active.
    pub texture_transform_binds: Vec<VrmTextureTransformBind>,
    /// When true, weights above `0.5` evaluate to `1.0` and all others evaluate to `0.0`.
    pub is_binary: bool,
    /// How this expression affects procedural blink weights.
    pub override_blink: VrmExpressionOverride,
    /// How this expression affects procedural gaze weights.
    pub override_look_at: VrmExpressionOverride,
    /// How this expression affects procedural lip-sync weights.
    pub override_mouth: VrmExpressionOverride,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// How an expression affects the weights of a procedural expression category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmMorphTargetBind {
    /// Scene node containing the target mesh.
    pub node: NodeId,
    /// Morph target index within a mesh attached to `node`.
    pub index: u32,
    /// Morph target weight at full expression strength. VRM specifies `0.0..=1.0`.
    pub weight: f32,
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// One expression binding to a material color channel.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmMaterialColorBind {
    /// Scene material whose color is changed.
    pub material: MaterialId,
    /// Material color channel receiving [`Self::target_value`].
    pub kind: VrmMaterialColorKind,
    /// Target color as RGBA. Only RGBA material parameters use the alpha component.
    pub target_value: [f32; 4],
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

/// Material color channel controlled by an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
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
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct VrmTextureTransformBind {
    /// Scene material whose texture coordinates are changed.
    pub material: MaterialId,
    /// UV scale. Defaults to `[1.0, 1.0]`.
    pub scale: [f32; 2],
    /// UV offset. Defaults to `[0.0, 0.0]`.
    pub offset: [f32; 2],
    /// Authored members outside the typed schema, including `extras` and `extensions`.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: MetadataMap,
}

impl VrmAvatar {
    /// Creates an empty profile with the authored extension version.
    pub fn new(spec_version: impl Into<String>) -> Self {
        Self {
            spec_version: spec_version.into(),
            meta: None,
            humanoid: None,
            first_person: None,
            look_at: None,
            expressions: None,
            metadata: MetadataMap::new(),
        }
    }

    /// Enumerates the avatar's node references, which may contain repeated IDs.
    pub fn referenced_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        let bones = self
            .humanoid
            .iter()
            .flat_map(|humanoid| humanoid.human_bones.values().map(|bone| bone.node));
        let annotations = self.first_person.iter().flat_map(|first_person| {
            first_person
                .first_person_bone
                .into_iter()
                .chain(first_person.mesh_annotations.iter().map(|entry| entry.node))
        });
        let morphs = self.morph_target_binds().map(|bind| bind.node);
        bones.chain(annotations).chain(morphs)
    }

    /// Enumerates the avatar's material references, which may contain repeated IDs.
    pub fn referenced_materials(&self) -> impl Iterator<Item = MaterialId> + '_ {
        self.expression_values().flat_map(|expression| {
            expression
                .material_color_binds
                .iter()
                .map(|bind| bind.material)
                .chain(
                    expression
                        .texture_transform_binds
                        .iter()
                        .map(|bind| bind.material),
                )
        })
    }

    /// Enumerates the avatar's image references.
    pub fn referenced_images(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.meta.iter().filter_map(|meta| meta.thumbnail_image)
    }

    pub(super) fn expression_values(&self) -> impl Iterator<Item = &VrmExpression> {
        self.expressions.iter().flat_map(|expressions| {
            expressions
                .preset
                .values()
                .chain(expressions.custom.values())
        })
    }

    fn expression_values_mut(&mut self) -> impl Iterator<Item = &mut VrmExpression> {
        self.expressions.iter_mut().flat_map(|expressions| {
            expressions
                .preset
                .values_mut()
                .chain(expressions.custom.values_mut())
        })
    }

    pub(crate) fn morph_target_binds(&self) -> impl Iterator<Item = &VrmMorphTargetBind> {
        self.expression_values()
            .flat_map(|expression| &expression.morph_target_binds)
    }

    pub(crate) fn retain_mesh_references(&mut self, scene: &Scene) {
        if let Some(first_person) = &mut self.first_person {
            first_person
                .mesh_annotations
                .retain(|annotation| !scene[annotation.node].mesh_instances.is_empty());
        }
        for expression in self.expression_values_mut() {
            expression
                .morph_target_binds
                .retain(|bind| bind.target_instances(scene).next().is_some());
        }
    }

    pub(super) fn remap_references(
        &mut self,
        mut nodes: impl FnMut(NodeId) -> Option<NodeId>,
        mut materials: impl FnMut(MaterialId) -> Option<MaterialId>,
        images: impl FnMut(ImageId) -> Option<ImageId>,
        required_bones: &[&str],
    ) -> bool {
        if let Some(humanoid) = &mut self.humanoid {
            let mut missing_required = false;
            humanoid.human_bones.retain(|name, bone| {
                let keep = remap_id(&mut bone.node, &mut nodes);
                missing_required |= !keep && required_bones.contains(&name.as_str());
                keep
            });
            if missing_required {
                return false;
            }
        }
        if let Some(meta) = &mut self.meta {
            meta.thumbnail_image = meta.thumbnail_image.and_then(images);
        }
        if let Some(first_person) = &mut self.first_person {
            if let Some(bone) = first_person.first_person_bone {
                first_person.first_person_bone = nodes(bone);
                if first_person.first_person_bone.is_none()
                    && let Some(look_at) = &mut self.look_at
                {
                    look_at.offset_from_head_bone = None;
                }
            }
            first_person
                .mesh_annotations
                .retain_mut(|entry| remap_id(&mut entry.node, &mut nodes));
        }
        for expression in self.expression_values_mut() {
            expression
                .morph_target_binds
                .retain_mut(|bind| remap_id(&mut bind.node, &mut nodes));
            expression
                .material_color_binds
                .retain_mut(|bind| remap_id(&mut bind.material, &mut materials));
            expression
                .texture_transform_binds
                .retain_mut(|bind| remap_id(&mut bind.material, &mut materials));
        }
        true
    }
}

impl VrmMeta {
    /// Canonical VRM 1.0 Public License URL (`https://vrm.dev/licenses/1.0/`).
    pub const LICENSE_URL_V1: &'static str = "https://vrm.dev/licenses/1.0/";

    /// Valid VRM 1.0 values for [`Self::avatar_permission`].
    pub const AVATAR_PERMISSIONS_V1: &'static [&'static str] =
        &["onlyAuthor", "onlySeparatelyLicensedPerson", "everyone"];

    /// Valid VRM 1.0 values for [`Self::commercial_usage`].
    pub const COMMERCIAL_USAGES_V1: &'static [&'static str] =
        &["personalNonProfit", "personalProfit", "corporation"];

    /// Valid VRM 1.0 values for [`Self::credit_notation`].
    pub const CREDIT_NOTATIONS_V1: &'static [&'static str] = &["required", "unnecessary"];

    /// Valid VRM 1.0 values for [`Self::modification`].
    pub const MODIFICATIONS_V1: &'static [&'static str] = &[
        "prohibited",
        "allowModification",
        "allowModificationRedistribution",
    ];
}

impl VrmHumanoid {
    /// All 55 standard humanoid bone names defined by the VRM 1.0 schema.
    pub const STANDARD_V1_BONES: &'static [&'static str] = &[
        "hips",
        "spine",
        "chest",
        "upperChest",
        "neck",
        "head",
        "leftEye",
        "rightEye",
        "jaw",
        "leftUpperLeg",
        "leftLowerLeg",
        "leftFoot",
        "leftToes",
        "rightUpperLeg",
        "rightLowerLeg",
        "rightFoot",
        "rightToes",
        "leftShoulder",
        "leftUpperArm",
        "leftLowerArm",
        "leftHand",
        "rightShoulder",
        "rightUpperArm",
        "rightLowerArm",
        "rightHand",
        "leftThumbMetacarpal",
        "leftThumbProximal",
        "leftThumbDistal",
        "leftIndexProximal",
        "leftIndexIntermediate",
        "leftIndexDistal",
        "leftMiddleProximal",
        "leftMiddleIntermediate",
        "leftMiddleDistal",
        "leftRingProximal",
        "leftRingIntermediate",
        "leftRingDistal",
        "leftLittleProximal",
        "leftLittleIntermediate",
        "leftLittleDistal",
        "rightThumbMetacarpal",
        "rightThumbProximal",
        "rightThumbDistal",
        "rightIndexProximal",
        "rightIndexIntermediate",
        "rightIndexDistal",
        "rightMiddleProximal",
        "rightMiddleIntermediate",
        "rightMiddleDistal",
        "rightRingProximal",
        "rightRingIntermediate",
        "rightRingDistal",
        "rightLittleProximal",
        "rightLittleIntermediate",
        "rightLittleDistal",
    ];

    /// Bone names required by the VRM 1.0 humanoid schema.
    pub const REQUIRED_V1_BONES: &'static [&'static str] = &[
        "hips",
        "spine",
        "head",
        "leftUpperLeg",
        "leftLowerLeg",
        "leftFoot",
        "rightUpperLeg",
        "rightLowerLeg",
        "rightFoot",
        "leftUpperArm",
        "leftLowerArm",
        "leftHand",
        "rightUpperArm",
        "rightLowerArm",
        "rightHand",
    ];

    /// Creates a humanoid from its named bone bindings.
    pub fn new(human_bones: BTreeMap<String, VrmHumanBone>) -> Self {
        Self {
            human_bones,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmHumanBone {
    /// Assigns a scene node to a humanoid bone.
    pub const fn new(node: NodeId) -> Self {
        Self {
            node,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmFirstPerson {
    /// Creates the per-node visibility settings for an avatar.
    pub fn new(mesh_annotations: Vec<VrmMeshAnnotation>) -> Self {
        Self {
            first_person_bone: None,
            mesh_annotations,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmMeshAnnotation {
    /// Assigns a visibility policy to a node's mesh.
    pub const fn new(node: NodeId, kind: VrmMeshAnnotationKind) -> Self {
        Self {
            node,
            kind,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmLookAtRange {
    /// Creates a gaze range mapping with the authored input and output values.
    pub const fn new(input_max_value: Option<f32>, output_scale: Option<f32>) -> Self {
        Self {
            input_max_value,
            output_scale,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmExpressions {
    /// All 18 standard preset expression names defined by the VRM 1.0 schema.
    pub const STANDARD_V1_PRESETS: &'static [&'static str] = &[
        "happy",
        "angry",
        "sad",
        "relaxed",
        "surprised",
        "aa",
        "ih",
        "ou",
        "ee",
        "oh",
        "blink",
        "blinkLeft",
        "blinkRight",
        "lookUp",
        "lookDown",
        "lookLeft",
        "lookRight",
        "neutral",
    ];

    /// Returns a non-colliding custom expression name (`{name}_custom`, `{name}_custom_1`, …)
    /// that avoids both [`Self::STANDARD_V1_PRESETS`] and any name accepted by `is_taken`.
    pub fn disambiguate_v1_custom_name(
        name: &str,
        mut is_taken: impl FnMut(&str) -> bool,
    ) -> String {
        let mut suffix = 0usize;
        loop {
            let candidate = if suffix == 0 {
                format!("{name}_custom")
            } else {
                format!("{name}_custom_{suffix}")
            };
            if !is_taken(&candidate) && !Self::STANDARD_V1_PRESETS.contains(&candidate.as_str()) {
                return candidate;
            }
            suffix += 1;
        }
    }
}

impl VrmMorphTargetBind {
    /// Binds an expression to a target index on the node's mesh.
    pub const fn new(node: NodeId, index: u32, weight: f32) -> Self {
        Self {
            node,
            index,
            weight,
            metadata: MetadataMap::new(),
        }
    }

    pub(crate) fn target_instances<'a>(
        &self,
        scene: &'a Scene,
    ) -> impl Iterator<Item = MeshInstanceId> + use<'a> {
        let target = self.index as usize;
        scene
            .node(self.node)
            .into_iter()
            .flat_map(|node| node.mesh_instances.iter().copied())
            .filter(move |&id| {
                scene
                    .mesh_instance(id)
                    .and_then(|instance| scene.mesh(instance.mesh))
                    .is_some_and(|mesh| target < mesh.morph_targets.len())
            })
    }
}

impl VrmMaterialColorBind {
    /// Binds an expression to the given material color and RGBA target value.
    pub const fn new(
        material: MaterialId,
        kind: VrmMaterialColorKind,
        target_value: [f32; 4],
    ) -> Self {
        Self {
            material,
            kind,
            target_value,
            metadata: MetadataMap::new(),
        }
    }
}

impl VrmTextureTransformBind {
    /// Binds an expression to the given UV scale and offset on a material.
    pub const fn new(material: MaterialId, scale: [f32; 2], offset: [f32; 2]) -> Self {
        Self {
            material,
            scale,
            offset,
            metadata: MetadataMap::new(),
        }
    }
}
