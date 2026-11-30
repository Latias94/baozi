//! Serde representations shared by VRM import and scene metadata projection.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, de};

use super::{
    VrmAvatar,
    types::{
        VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmExpression,
        VrmExpressionOverride, VrmExpressions, VrmFirstPerson, VrmHumanBone, VrmHumanoid,
        VrmLookAt, VrmLookAtKind, VrmLookAtRange, VrmMaterialColorBind, VrmMaterialColorKind,
        VrmMeshAnnotation, VrmMeshAnnotationKind, VrmMeta, VrmMorphTargetBind, VrmSourceImageIndex,
        VrmSourceMaterialIndex, VrmSourceNodeIndex, VrmSphere, VrmSpring, VrmSpringBone,
        VrmSpringJoint, VrmTextureTransformBind,
    },
    value::{
        finite_array, finite_f32, nonnegative_f32, optional_finite_array, optional_finite_f32,
        unit_f32,
    },
};
use crate::integer;

#[derive(Deserialize)]
#[serde(rename = "VrmAvatar", rename_all = "camelCase")]
pub(super) struct RawAvatar {
    spec_version: String,
    meta: Option<RawMeta>,
    humanoid: Option<RawHumanoid>,
    first_person: Option<RawFirstPerson>,
    look_at: Option<RawLookAt>,
    expressions: Option<RawExpressions>,
}

impl RawAvatar {
    pub(super) fn project(self) -> VrmAvatar {
        VrmAvatar {
            spec_version: self.spec_version,
            meta: self.meta.map(RawMeta::project),
            humanoid: self.humanoid.map(RawHumanoid::project),
            first_person: self.first_person.map(RawFirstPerson::project),
            look_at: self.look_at.map(RawLookAt::project),
            expressions: self.expressions.map(RawExpressions::project),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMeta", rename_all = "camelCase")]
struct RawMeta {
    name: Option<String>,
    version: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    copyright_information: Option<String>,
    contact_information: Option<String>,
    #[serde(default)]
    references: Vec<String>,
    third_party_licenses: Option<String>,
    #[serde(default, deserialize_with = "integer::optional")]
    thumbnail_image: Option<u32>,
    license_url: Option<String>,
    avatar_permission: Option<String>,
    allow_excessively_violent_usage: Option<bool>,
    allow_excessively_sexual_usage: Option<bool>,
    commercial_usage: Option<String>,
    allow_political_or_religious_usage: Option<bool>,
    allow_antisocial_or_hate_usage: Option<bool>,
    credit_notation: Option<String>,
    allow_redistribution: Option<bool>,
    modification: Option<String>,
    other_license_url: Option<String>,
}

impl RawMeta {
    fn project(self) -> VrmMeta {
        VrmMeta {
            name: self.name,
            version: self.version,
            authors: self.authors,
            copyright_information: self.copyright_information,
            contact_information: self.contact_information,
            references: self.references,
            third_party_licenses: self.third_party_licenses,
            thumbnail_image: self.thumbnail_image.map(VrmSourceImageIndex::new),
            license_url: self.license_url,
            avatar_permission: self.avatar_permission,
            allow_excessively_violent_usage: self.allow_excessively_violent_usage,
            allow_excessively_sexual_usage: self.allow_excessively_sexual_usage,
            commercial_usage: self.commercial_usage,
            allow_political_or_religious_usage: self.allow_political_or_religious_usage,
            allow_antisocial_or_hate_usage: self.allow_antisocial_or_hate_usage,
            credit_notation: self.credit_notation,
            allow_redistribution: self.allow_redistribution,
            modification: self.modification,
            other_license_url: self.other_license_url,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmHumanoid", rename_all = "camelCase")]
struct RawHumanoid {
    human_bones: BTreeMap<String, RawHumanBone>,
}

impl RawHumanoid {
    fn project(self) -> VrmHumanoid {
        VrmHumanoid {
            human_bones: self
                .human_bones
                .into_iter()
                .map(|(name, bone)| (name, bone.project()))
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmHumanBone")]
struct RawHumanBone {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
}

impl RawHumanBone {
    fn project(self) -> VrmHumanBone {
        VrmHumanBone {
            node: VrmSourceNodeIndex::new(self.node),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmFirstPerson", rename_all = "camelCase")]
struct RawFirstPerson {
    #[serde(default)]
    mesh_annotations: Vec<RawMeshAnnotation>,
}

impl RawFirstPerson {
    fn project(self) -> VrmFirstPerson {
        VrmFirstPerson {
            mesh_annotations: self
                .mesh_annotations
                .into_iter()
                .map(RawMeshAnnotation::project)
                .collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMeshAnnotation")]
struct RawMeshAnnotation {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(rename = "type")]
    kind: RawMeshAnnotationKind,
}

impl RawMeshAnnotation {
    fn project(self) -> VrmMeshAnnotation {
        VrmMeshAnnotation {
            node: VrmSourceNodeIndex::new(self.node),
            kind: self.kind.project(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMeshAnnotationKind", rename_all = "camelCase")]
enum RawMeshAnnotationKind {
    Auto,
    Both,
    ThirdPersonOnly,
    FirstPersonOnly,
}

impl RawMeshAnnotationKind {
    fn project(self) -> VrmMeshAnnotationKind {
        match self {
            Self::Auto => VrmMeshAnnotationKind::Auto,
            Self::Both => VrmMeshAnnotationKind::Both,
            Self::ThirdPersonOnly => VrmMeshAnnotationKind::ThirdPersonOnly,
            Self::FirstPersonOnly => VrmMeshAnnotationKind::FirstPersonOnly,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmLookAt", rename_all = "camelCase")]
struct RawLookAt {
    #[serde(default, deserialize_with = "optional_finite_array")]
    offset_from_head_bone: Option<[f32; 3]>,
    #[serde(rename = "type")]
    kind: Option<RawLookAtKind>,
    range_map_horizontal_inner: Option<RawLookAtRange>,
    range_map_horizontal_outer: Option<RawLookAtRange>,
    range_map_vertical_down: Option<RawLookAtRange>,
    range_map_vertical_up: Option<RawLookAtRange>,
}

impl RawLookAt {
    fn project(self) -> VrmLookAt {
        VrmLookAt {
            offset_from_head_bone: self.offset_from_head_bone,
            kind: self.kind.map(RawLookAtKind::project),
            range_map_horizontal_inner: self
                .range_map_horizontal_inner
                .map(RawLookAtRange::project),
            range_map_horizontal_outer: self
                .range_map_horizontal_outer
                .map(RawLookAtRange::project),
            range_map_vertical_down: self.range_map_vertical_down.map(RawLookAtRange::project),
            range_map_vertical_up: self.range_map_vertical_up.map(RawLookAtRange::project),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmLookAtKind", rename_all = "camelCase")]
enum RawLookAtKind {
    Bone,
    Expression,
}

impl RawLookAtKind {
    fn project(self) -> VrmLookAtKind {
        match self {
            Self::Bone => VrmLookAtKind::Bone,
            Self::Expression => VrmLookAtKind::Expression,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmLookAtRange", rename_all = "camelCase")]
struct RawLookAtRange {
    #[serde(default, deserialize_with = "optional_finite_f32")]
    input_max_value: Option<f32>,
    #[serde(default, deserialize_with = "optional_finite_f32")]
    output_scale: Option<f32>,
}

impl RawLookAtRange {
    fn project(self) -> VrmLookAtRange {
        VrmLookAtRange {
            input_max_value: self.input_max_value,
            output_scale: self.output_scale,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmExpressions")]
struct RawExpressions {
    #[serde(default)]
    preset: BTreeMap<String, RawExpression>,
    #[serde(default)]
    custom: BTreeMap<String, RawExpression>,
}

impl RawExpressions {
    fn project(self) -> VrmExpressions {
        let project_entry =
            |(name, expression): (String, RawExpression)| (name, expression.project());
        VrmExpressions {
            preset: self.preset.into_iter().map(project_entry).collect(),
            custom: self.custom.into_iter().map(project_entry).collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmExpression", rename_all = "camelCase")]
struct RawExpression {
    #[serde(default)]
    morph_target_binds: Vec<RawMorphTargetBind>,
    #[serde(default)]
    material_color_binds: Vec<RawMaterialColorBind>,
    #[serde(default)]
    texture_transform_binds: Vec<RawTextureTransformBind>,
    #[serde(default)]
    is_binary: bool,
    #[serde(default)]
    override_blink: RawExpressionOverride,
    #[serde(default)]
    override_look_at: RawExpressionOverride,
    #[serde(default)]
    override_mouth: RawExpressionOverride,
}

impl RawExpression {
    fn project(self) -> VrmExpression {
        VrmExpression {
            morph_target_binds: self
                .morph_target_binds
                .into_iter()
                .map(RawMorphTargetBind::project)
                .collect(),
            material_color_binds: self
                .material_color_binds
                .into_iter()
                .map(RawMaterialColorBind::project)
                .collect(),
            texture_transform_binds: self
                .texture_transform_binds
                .into_iter()
                .map(RawTextureTransformBind::project)
                .collect(),
            is_binary: self.is_binary,
            override_blink: self.override_blink.project(),
            override_look_at: self.override_look_at.project(),
            override_mouth: self.override_mouth.project(),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename = "VrmExpressionOverride", rename_all = "camelCase")]
enum RawExpressionOverride {
    #[default]
    None,
    Block,
    Blend,
}

impl RawExpressionOverride {
    fn project(self) -> VrmExpressionOverride {
        match self {
            Self::None => VrmExpressionOverride::None,
            Self::Block => VrmExpressionOverride::Block,
            Self::Blend => VrmExpressionOverride::Blend,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMorphTargetBind")]
struct RawMorphTargetBind {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(deserialize_with = "integer::deserialize")]
    index: u32,
    #[serde(deserialize_with = "finite_f32")]
    weight: f32,
}

impl RawMorphTargetBind {
    fn project(self) -> VrmMorphTargetBind {
        VrmMorphTargetBind {
            node: VrmSourceNodeIndex::new(self.node),
            index: self.index,
            weight: self.weight,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMaterialColorBind", rename_all = "camelCase")]
struct RawMaterialColorBind {
    #[serde(deserialize_with = "integer::deserialize")]
    material: u32,
    #[serde(rename = "type")]
    kind: RawMaterialColorKind,
    #[serde(deserialize_with = "finite_array")]
    target_value: [f32; 4],
}

impl RawMaterialColorBind {
    fn project(self) -> VrmMaterialColorBind {
        VrmMaterialColorBind {
            material: VrmSourceMaterialIndex::new(self.material),
            kind: self.kind.project(),
            target_value: self.target_value,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmMaterialColorKind", rename_all = "camelCase")]
enum RawMaterialColorKind {
    Color,
    EmissionColor,
    ShadeColor,
    MatcapColor,
    RimColor,
    OutlineColor,
}

impl RawMaterialColorKind {
    fn project(self) -> VrmMaterialColorKind {
        match self {
            Self::Color => VrmMaterialColorKind::Color,
            Self::EmissionColor => VrmMaterialColorKind::EmissionColor,
            Self::ShadeColor => VrmMaterialColorKind::ShadeColor,
            Self::MatcapColor => VrmMaterialColorKind::MatcapColor,
            Self::RimColor => VrmMaterialColorKind::RimColor,
            Self::OutlineColor => VrmMaterialColorKind::OutlineColor,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmTextureTransformBind")]
struct RawTextureTransformBind {
    #[serde(deserialize_with = "integer::deserialize")]
    material: u32,
    #[serde(default = "unit_uv_scale", deserialize_with = "finite_array")]
    scale: [f32; 2],
    #[serde(default, deserialize_with = "finite_array")]
    offset: [f32; 2],
}

impl RawTextureTransformBind {
    fn project(self) -> VrmTextureTransformBind {
        VrmTextureTransformBind {
            material: VrmSourceMaterialIndex::new(self.material),
            scale: self.scale,
            offset: self.offset,
        }
    }
}

fn unit_uv_scale() -> [f32; 2] {
    [1.0; 2]
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpringBone", rename_all = "camelCase")]
pub(super) struct RawSpringBone {
    spec_version: String,
    #[serde(default, deserialize_with = "nonempty_vec")]
    colliders: Vec<RawCollider>,
    #[serde(default)]
    collider_groups: Vec<RawColliderGroup>,
    #[serde(default)]
    springs: Vec<RawSpring>,
}

impl RawSpringBone {
    pub(super) fn project(self) -> VrmSpringBone {
        VrmSpringBone {
            spec_version: self.spec_version,
            colliders: self
                .colliders
                .into_iter()
                .map(RawCollider::project)
                .collect(),
            collider_groups: self
                .collider_groups
                .into_iter()
                .map(RawColliderGroup::project)
                .collect(),
            springs: self.springs.into_iter().map(RawSpring::project).collect(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmCollider")]
struct RawCollider {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    shape: RawColliderShape,
}

impl RawCollider {
    fn project(self) -> VrmCollider {
        VrmCollider {
            node: VrmSourceNodeIndex::new(self.node),
            shape: self.shape.project(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmColliderShape")]
struct RawColliderShape {
    sphere: Option<RawSphere>,
    capsule: Option<RawCapsule>,
}

impl RawColliderShape {
    fn project(self) -> VrmColliderShape {
        VrmColliderShape {
            sphere: self.sphere.map(RawSphere::project),
            capsule: self.capsule.map(RawCapsule::project),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmSphere")]
struct RawSphere {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
}

impl RawSphere {
    fn project(self) -> VrmSphere {
        VrmSphere {
            offset: self.offset,
            radius: self.radius,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename = "VrmCapsule")]
struct RawCapsule {
    #[serde(deserialize_with = "finite_array")]
    offset: [f32; 3],
    #[serde(deserialize_with = "nonnegative_f32")]
    radius: f32,
    #[serde(deserialize_with = "finite_array")]
    tail: [f32; 3],
}

impl RawCapsule {
    fn project(self) -> VrmCapsule {
        VrmCapsule {
            offset: self.offset,
            radius: self.radius,
            tail: self.tail,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmColliderGroup")]
struct RawColliderGroup {
    name: Option<String>,
    #[serde(deserialize_with = "nonempty_indices")]
    colliders: Vec<u32>,
}

impl RawColliderGroup {
    fn project(self) -> VrmColliderGroup {
        VrmColliderGroup {
            name: self.name,
            colliders: self.colliders,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpring", rename_all = "camelCase")]
struct RawSpring {
    name: Option<String>,
    #[serde(deserialize_with = "nonempty_vec")]
    joints: Vec<RawSpringJoint>,
    #[serde(default, deserialize_with = "integer::vec")]
    collider_groups: Vec<u32>,
    #[serde(default, deserialize_with = "integer::optional")]
    center: Option<u32>,
}

impl RawSpring {
    fn project(self) -> VrmSpring {
        VrmSpring {
            name: self.name,
            joints: self
                .joints
                .into_iter()
                .map(RawSpringJoint::project)
                .collect(),
            collider_groups: self.collider_groups,
            center: self.center.map(VrmSourceNodeIndex::new),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmSpringJoint", rename_all = "camelCase")]
struct RawSpringJoint {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    hit_radius: f32,
    #[serde(default = "unit_stiffness", deserialize_with = "nonnegative_f32")]
    stiffness: f32,
    #[serde(default, deserialize_with = "nonnegative_f32")]
    gravity_power: f32,
    #[serde(default = "down_gravity", deserialize_with = "finite_array")]
    gravity_dir: [f32; 3],
    #[serde(default = "default_drag_force", deserialize_with = "unit_f32")]
    drag_force: f32,
}

impl RawSpringJoint {
    fn project(self) -> VrmSpringJoint {
        VrmSpringJoint {
            node: VrmSourceNodeIndex::new(self.node),
            hit_radius: self.hit_radius,
            stiffness: self.stiffness,
            gravity_power: self.gravity_power,
            gravity_dir: self.gravity_dir,
            drag_force: self.drag_force,
        }
    }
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
