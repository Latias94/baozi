use std::{
    collections::{HashMap, HashSet},
    fmt,
};

use crate::{
    NodeId, Scene, ValidationError,
    validate::{check_finite, check_id},
};

use super::{
    VrmAvatar, VrmConstraintKind, VrmData, VrmHumanoid, VrmMeta, VrmNodeConstraint, VrmSpecVersion,
    VrmSpringBone,
};

/// A violation of the required VRM 1.0 (`VRMC_vrm` 1.0) avatar profile.
///
/// [`Scene::validate`] intentionally allows partial or leniently imported VRM avatars so
/// applications can inspect, repair, or migrate them. Use [`VrmAvatar::v1_profile_issues`]
/// or [`VrmAvatar::is_complete_v1_profile`] to enforce the full `VRMC_vrm-1.0` schema and
/// license requirements.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VrmV1ProfileIssue {
    /// `specVersion` is not `"1.0"`.
    UnsupportedSpecVersion(String),
    /// Required `meta` section is absent.
    MissingMeta,
    /// Required `meta.name` is missing or empty.
    MissingMetaName,
    /// Required `meta.authors` is empty or contains an empty string.
    InvalidMetaAuthors,
    /// Required `meta.licenseUrl` is missing or empty.
    MissingMetaLicenseUrl,
    /// `meta.licenseUrl` is not [`VrmMeta::LICENSE_URL_V1`].
    UnsupportedMetaLicenseUrl(String),
    /// `meta.avatarPermission` is outside [`VrmMeta::AVATAR_PERMISSIONS_V1`].
    InvalidMetaAvatarPermission(String),
    /// `meta.commercialUsage` is outside [`VrmMeta::COMMERCIAL_USAGES_V1`].
    InvalidMetaCommercialUsage(String),
    /// `meta.creditNotation` is outside [`VrmMeta::CREDIT_NOTATIONS_V1`].
    InvalidMetaCreditNotation(String),
    /// `meta.modification` is outside [`VrmMeta::MODIFICATIONS_V1`].
    InvalidMetaModification(String),
    /// Required `humanoid` section is absent.
    MissingHumanoid,
    /// One or more of the 15 [`VrmHumanoid::REQUIRED_V1_BONES`] are missing.
    MissingRequiredHumanoidBones(Vec<&'static str>),
    /// Multiple humanoid bones reference the same scene node.
    DuplicateHumanoidBoneNode(NodeId),
}

impl fmt::Display for VrmV1ProfileIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSpecVersion(version) => {
                write!(
                    f,
                    "VRMC_vrm specVersion must be \"1.0\" (found {version:?})"
                )
            }
            Self::MissingMeta => f.write_str("VRMC_vrm requires meta"),
            Self::MissingMetaName => f.write_str("VRMC_vrm meta.name must be a non-empty string"),
            Self::InvalidMetaAuthors => {
                f.write_str("VRMC_vrm meta.authors must contain at least one non-empty string")
            }
            Self::MissingMetaLicenseUrl => {
                f.write_str("VRMC_vrm meta.licenseUrl must be a non-empty string")
            }
            Self::UnsupportedMetaLicenseUrl(url) => write!(
                f,
                "VRMC_vrm meta.licenseUrl must be {:?} (found {url:?})",
                VrmMeta::LICENSE_URL_V1
            ),
            Self::InvalidMetaAvatarPermission(value) => {
                write!(
                    f,
                    "VRMC_vrm meta.avatarPermission has invalid value {value:?}"
                )
            }
            Self::InvalidMetaCommercialUsage(value) => {
                write!(
                    f,
                    "VRMC_vrm meta.commercialUsage has invalid value {value:?}"
                )
            }
            Self::InvalidMetaCreditNotation(value) => {
                write!(
                    f,
                    "VRMC_vrm meta.creditNotation has invalid value {value:?}"
                )
            }
            Self::InvalidMetaModification(value) => {
                write!(f, "VRMC_vrm meta.modification has invalid value {value:?}")
            }
            Self::MissingHumanoid => f.write_str("VRMC_vrm requires humanoid"),
            Self::MissingRequiredHumanoidBones(bones) => {
                write!(
                    f,
                    "VRMC_vrm humanoid.humanBones is missing required VRM 1.0 bone(s): {}",
                    bones.join(", ")
                )
            }
            Self::DuplicateHumanoidBoneNode(node) => {
                write!(
                    f,
                    "VRMC_vrm humanoid.humanBones binds multiple bones to node {}",
                    node.0
                )
            }
        }
    }
}

impl VrmMeta {
    /// Validates `meta` against the VRM 1.0 (`VRMC_vrm.meta`) required fields, canonical
    /// license URL, and license enum values.
    pub fn v1_profile_issues(&self) -> Vec<VrmV1ProfileIssue> {
        let mut issues = Vec::new();
        self.push_v1_profile_issues(&mut issues);
        issues
    }

    fn push_v1_profile_issues(&self, issues: &mut Vec<VrmV1ProfileIssue>) {
        if self.name.as_deref().is_none_or(str::is_empty) {
            issues.push(VrmV1ProfileIssue::MissingMetaName);
        }
        if self.authors.is_empty() || self.authors.iter().any(String::is_empty) {
            issues.push(VrmV1ProfileIssue::InvalidMetaAuthors);
        }
        match self.license_url.as_deref() {
            None | Some("") => issues.push(VrmV1ProfileIssue::MissingMetaLicenseUrl),
            Some(url) if url != Self::LICENSE_URL_V1 => {
                issues.push(VrmV1ProfileIssue::UnsupportedMetaLicenseUrl(url.to_owned()));
            }
            Some(_) => {}
        }
        if let Some(value) = &self.avatar_permission
            && !Self::AVATAR_PERMISSIONS_V1.contains(&value.as_str())
        {
            issues.push(VrmV1ProfileIssue::InvalidMetaAvatarPermission(
                value.clone(),
            ));
        }
        if let Some(value) = &self.commercial_usage
            && !Self::COMMERCIAL_USAGES_V1.contains(&value.as_str())
        {
            issues.push(VrmV1ProfileIssue::InvalidMetaCommercialUsage(value.clone()));
        }
        if let Some(value) = &self.credit_notation
            && !Self::CREDIT_NOTATIONS_V1.contains(&value.as_str())
        {
            issues.push(VrmV1ProfileIssue::InvalidMetaCreditNotation(value.clone()));
        }
        if let Some(value) = &self.modification
            && !Self::MODIFICATIONS_V1.contains(&value.as_str())
        {
            issues.push(VrmV1ProfileIssue::InvalidMetaModification(value.clone()));
        }
    }
}

impl VrmHumanoid {
    /// Validates `humanoid` against the 15 [`Self::REQUIRED_V1_BONES`] and distinct-node
    /// requirements of the VRM 1.0 schema.
    pub fn v1_profile_issues(&self) -> Vec<VrmV1ProfileIssue> {
        let mut issues = Vec::new();
        self.push_v1_profile_issues(&mut issues);
        issues
    }

    fn push_v1_profile_issues(&self, issues: &mut Vec<VrmV1ProfileIssue>) {
        let missing: Vec<&'static str> = Self::REQUIRED_V1_BONES
            .iter()
            .copied()
            .filter(|name| !self.human_bones.contains_key(*name))
            .collect();
        if !missing.is_empty() {
            issues.push(VrmV1ProfileIssue::MissingRequiredHumanoidBones(missing));
        }
        let mut seen = HashSet::new();
        let mut reported = HashSet::new();
        for bone in self.human_bones.values() {
            if !seen.insert(bone.node) && reported.insert(bone.node) {
                issues.push(VrmV1ProfileIssue::DuplicateHumanoidBoneNode(bone.node));
            }
        }
    }
}

impl VrmAvatar {
    /// Validates this avatar against the required VRM 1.0 (`VRMC_vrm` 1.0) profile:
    /// `specVersion == "1.0"`, complete `meta` attribution and license fields, all 15
    /// [`VrmHumanoid::REQUIRED_V1_BONES`], and distinct humanoid bone nodes.
    pub fn v1_profile_issues(&self) -> Vec<VrmV1ProfileIssue> {
        let mut issues = Vec::new();
        if self.spec_version != "1.0" {
            issues.push(VrmV1ProfileIssue::UnsupportedSpecVersion(
                self.spec_version.clone(),
            ));
        }
        match &self.meta {
            Some(meta) => meta.push_v1_profile_issues(&mut issues),
            None => issues.push(VrmV1ProfileIssue::MissingMeta),
        }
        match &self.humanoid {
            Some(humanoid) => humanoid.push_v1_profile_issues(&mut issues),
            None => issues.push(VrmV1ProfileIssue::MissingHumanoid),
        }
        issues
    }

    /// Returns `true` when this avatar satisfies all required VRM 1.0 (`VRMC_vrm` 1.0)
    /// metadata and 15-bone humanoid constraints.
    pub fn is_complete_v1_profile(&self) -> bool {
        self.v1_profile_issues().is_empty()
    }
}

impl VrmData {
    pub(crate) fn validate(&self, scene: &Scene) -> Result<(), ValidationError> {
        for node in self.referenced_nodes() {
            check_id("VRM node", node.0, scene.nodes.len())?;
        }
        for material in self.referenced_materials() {
            check_id("VRM material", material.0, scene.materials.len())?;
        }
        for image in self.referenced_images() {
            check_id("VRM image", image.0, scene.images.len())?;
        }
        if let Some(avatar) = &self.avatar {
            self.check_extension_version(&avatar.spec_version)?;
            validate_avatar(scene, avatar, self.spec_version)?;
        }
        if let Some(spring_bone) = &self.spring_bone {
            self.check_extension_version(&spring_bone.spec_version)?;
            validate_spring_bone(scene, spring_bone)?;
        }
        self.validate_constraints(scene)
    }

    fn check_extension_version(&self, version: &str) -> Result<(), ValidationError> {
        if self.spec_version == VrmSpecVersion::V1 && version != "1.0" {
            return Err(ValidationError::InvalidVrm(
                "unsupported VRM 1.0 extension version",
            ));
        }
        Ok(())
    }

    fn validate_constraints(&self, scene: &Scene) -> Result<(), ValidationError> {
        if self.node_constraints.is_empty() {
            return Ok(());
        }
        let mut constraints = HashMap::new();
        constraints
            .try_reserve(self.node_constraints.len())
            .map_err(|_| ValidationError::AllocationFailed("VRM constraint targets"))?;
        for binding in &self.node_constraints {
            let constraint = &binding.constraint;
            check_finite("VRM constraint weight", constraint.weight.is_finite())?;
            if !(0.0..=1.0).contains(&constraint.weight) {
                return Err(ValidationError::InvalidVrm(
                    "constraint weight must be in [0, 1]",
                ));
            }
            if binding.node == constraint.source {
                return Err(ValidationError::VrmConstraintDependencyCycle(binding.node));
            }
            if constraints.insert(binding.node, constraint).is_some() {
                return Err(ValidationError::DuplicateVrmConstraint(binding.node));
            }
        }
        let mut visited = HashMap::new();
        visited
            .try_reserve(constraints.len())
            .map_err(|_| ValidationError::AllocationFailed("VRM constraint dependencies"))?;
        let mut pending = Vec::new();
        for binding in &self.node_constraints {
            pending
                .try_reserve(1)
                .map_err(|_| ValidationError::AllocationFailed("VRM constraint traversal"))?;
            pending.push(Walk::Enter(Dependency::Rotation(binding.node)));
            while let Some(walk) = pending.pop() {
                let step = match walk {
                    Walk::Enter(step) => step,
                    Walk::Finish(step) => {
                        visited.insert(step, true);
                        continue;
                    }
                };
                match visited.get(&step) {
                    Some(true) => continue,
                    Some(false) => {
                        return Err(ValidationError::VrmConstraintDependencyCycle(step.node()));
                    }
                    None => {}
                }
                visited.try_reserve(1).map_err(|_| {
                    ValidationError::AllocationFailed("VRM constraint dependencies")
                })?;
                visited.insert(step, false);
                pending
                    .try_reserve(3)
                    .map_err(|_| ValidationError::AllocationFailed("VRM constraint traversal"))?;
                pending.push(Walk::Finish(step));
                pending.extend(
                    step.dependencies(scene, &constraints)
                        .into_iter()
                        .flatten()
                        .map(Walk::Enter),
                );
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Dependency {
    Rotation(NodeId),
    World(NodeId),
}

impl Dependency {
    fn node(self) -> NodeId {
        match self {
            Self::Rotation(node) | Self::World(node) => node,
        }
    }

    fn dependencies(
        self,
        scene: &Scene,
        constraints: &HashMap<NodeId, &VrmNodeConstraint>,
    ) -> [Option<Self>; 2] {
        let parent_world = scene[self.node()].parent.map(Self::World);
        let rotation = |node| {
            constraints
                .contains_key(&node)
                .then_some(Self::Rotation(node))
        };
        match self {
            Self::Rotation(target) => {
                let constraint = constraints[&target];
                // Aim reads world matrices. Roll and rotation read the driver's local rotation.
                match constraint.kind {
                    VrmConstraintKind::Aim(_) => {
                        [Some(Self::World(constraint.source)), parent_world]
                    }
                    VrmConstraintKind::Roll(_) | VrmConstraintKind::Rotation => {
                        [rotation(constraint.source), None]
                    }
                }
            }
            Self::World(node) => [rotation(node), parent_world],
        }
    }
}

enum Walk {
    Enter(Dependency),
    Finish(Dependency),
}

fn validate_avatar(
    scene: &Scene,
    avatar: &VrmAvatar,
    version: VrmSpecVersion,
) -> Result<(), ValidationError> {
    let v1 = version == VrmSpecVersion::V1;
    if v1 && let Some(humanoid) = &avatar.humanoid {
        let mut nodes = HashSet::new();
        nodes
            .try_reserve(humanoid.human_bones.len())
            .map_err(|_| ValidationError::AllocationFailed("VRM humanoid nodes"))?;
        if humanoid
            .human_bones
            .values()
            .any(|bone| !nodes.insert(bone.node))
        {
            return Err(ValidationError::InvalidVrm(
                "humanoid bones must reference distinct nodes",
            ));
        }
    }
    if let Some(look_at) = &avatar.look_at {
        check_finite(
            "VRM look-at offset",
            look_at
                .offset_from_head_bone
                .iter()
                .flatten()
                .all(|value| value.is_finite()),
        )?;
        for range in [
            &look_at.range_map_horizontal_inner,
            &look_at.range_map_horizontal_outer,
            &look_at.range_map_vertical_down,
            &look_at.range_map_vertical_up,
        ]
        .into_iter()
        .flatten()
        {
            check_finite(
                "VRM look-at range",
                range
                    .input_max_value
                    .into_iter()
                    .chain(range.output_scale)
                    .all(f32::is_finite),
            )?;
            if v1
                && range
                    .input_max_value
                    .is_some_and(|value| !(0.0..=180.0).contains(&value))
            {
                return Err(ValidationError::InvalidVrm(
                    "look-at input maximum must be in [0, 180]",
                ));
            }
        }
    }
    let mut morph_target_counts = HashMap::new();
    for expression in avatar.expression_values() {
        for bind in &expression.morph_target_binds {
            check_finite("VRM morph target weight", bind.weight.is_finite())?;
            if v1 && !(0.0..=1.0).contains(&bind.weight) {
                return Err(ValidationError::InvalidVrm(
                    "morph target weight must be in [0, 1]",
                ));
            }
            let target_count = if let Some(&count) = morph_target_counts.get(&bind.node) {
                count
            } else {
                let count = scene
                    .node(bind.node)
                    .into_iter()
                    .flat_map(|node| &node.mesh_instances)
                    .filter_map(|&id| scene.mesh_instance(id))
                    .filter_map(|instance| scene.mesh(instance.mesh))
                    .map(|mesh| mesh.morph_targets.len())
                    .max()
                    .unwrap_or_default();
                morph_target_counts
                    .try_reserve(1)
                    .map_err(|_| ValidationError::AllocationFailed("VRM morph target counts"))?;
                morph_target_counts.insert(bind.node, count);
                count
            };
            if bind.index as usize >= target_count {
                return Err(ValidationError::InvalidVrm(
                    "VRM morph target index is out of range for the node's meshes",
                ));
            }
        }
        for bind in &expression.material_color_binds {
            check_finite(
                "VRM material color",
                bind.target_value.into_iter().all(f32::is_finite),
            )?;
        }
        for bind in &expression.texture_transform_binds {
            check_finite(
                "VRM texture transform",
                bind.scale
                    .into_iter()
                    .chain(bind.offset)
                    .all(f32::is_finite),
            )?;
        }
    }
    Ok(())
}

fn validate_spring_bone(scene: &Scene, spring_bone: &VrmSpringBone) -> Result<(), ValidationError> {
    spring_bone.validate_links()?;
    validate_spring_paths(scene, spring_bone)?;
    for collider in &spring_bone.colliders {
        validate_collider_shape(&collider.shape, true)?;
        if let Some(fallback) = &collider.extended_fallback {
            validate_collider_shape(fallback, false)?;
        }
    }
    for joint in spring_bone.springs.iter().flat_map(|spring| &spring.joints) {
        check_finite(
            "VRM spring joint parameters",
            [
                joint.hit_radius,
                joint.stiffness,
                joint.gravity_power,
                joint.drag_force,
            ]
            .into_iter()
            .chain(joint.gravity_dir)
            .all(f32::is_finite),
        )?;
        if joint.hit_radius < 0.0
            || joint.stiffness < 0.0
            || joint.gravity_power < 0.0
            || !(0.0..=1.0).contains(&joint.drag_force)
        {
            return Err(ValidationError::InvalidVrm(
                "spring joint parameter out of range",
            ));
        }
    }
    Ok(())
}

fn validate_spring_paths(
    scene: &Scene,
    spring_bone: &VrmSpringBone,
) -> Result<(), ValidationError> {
    let ancestors =
        |start: Option<NodeId>| std::iter::successors(start, |&node| scene[node].parent);
    let mut bones = HashSet::new();
    for spring in &spring_bone.springs {
        if !spring.has_ordered_joints(scene) {
            return Err(ValidationError::InvalidVrm(
                "each spring joint must be a strict descendant of its predecessor",
            ));
        }
        let [first, ..] = spring.joints.as_slice() else {
            continue;
        };
        let head = first.node;
        let tip = spring.joints.last().unwrap_or(first).node;
        for bone in ancestors(Some(tip))
            .take_while(|&node| node != head)
            .chain(std::iter::once(head))
        {
            bones
                .try_reserve(1)
                .map_err(|_| ValidationError::AllocationFailed("VRM spring paths"))?;
            if !bones.insert(bone) {
                return Err(ValidationError::InvalidVrm(
                    "spring chains must not share joints or intermediate bones",
                ));
            }
        }
    }
    if spring_bone.spec_version == "1.0" {
        for spring in &spring_bone.springs {
            let (Some(center), Some(first)) = (spring.center, spring.joints.first()) else {
                continue;
            };
            if !ancestors(Some(first.node)).any(|node| node == center) {
                return Err(ValidationError::InvalidVrm(
                    "spring center must be the first joint or one of its ancestors",
                ));
            }
            if ancestors(Some(center)).any(|node| node != first.node && bones.contains(&node)) {
                return Err(ValidationError::InvalidVrm(
                    "spring center must not belong to or descend from another spring chain",
                ));
            }
        }
    }
    Ok(())
}

fn validate_collider_shape(
    shape: &super::VrmColliderShape,
    allow_extended: bool,
) -> Result<(), ValidationError> {
    match (&shape.sphere, &shape.capsule, &shape.plane) {
        (Some(sphere), None, None) => {
            if !allow_extended && sphere.inside {
                return Err(ValidationError::InvalidVrm(
                    "fallback collider sphere cannot set inside=true",
                ));
            }
            check_finite(
                "VRM collider parameters",
                sphere.radius.is_finite() && sphere.offset.into_iter().all(f32::is_finite),
            )?;
            if sphere.radius < 0.0 {
                return Err(ValidationError::InvalidVrm(
                    "collider radius must be nonnegative",
                ));
            }
        }
        (None, Some(capsule), None) => {
            if !allow_extended && capsule.inside {
                return Err(ValidationError::InvalidVrm(
                    "fallback collider capsule cannot set inside=true",
                ));
            }
            check_finite(
                "VRM collider parameters",
                capsule.radius.is_finite()
                    && capsule
                        .offset
                        .into_iter()
                        .chain(capsule.tail)
                        .all(f32::is_finite),
            )?;
            if capsule.radius < 0.0 {
                return Err(ValidationError::InvalidVrm(
                    "collider radius must be nonnegative",
                ));
            }
        }
        (None, None, Some(plane)) if allow_extended => {
            check_finite(
                "VRM collider parameters",
                plane
                    .offset
                    .into_iter()
                    .chain(plane.normal)
                    .all(f32::is_finite),
            )?;
            let peak = plane
                .normal
                .into_iter()
                .map(|c| f64::from(c).abs())
                .fold(0.0_f64, f64::max);
            if peak == 0.0 || !peak.is_finite() {
                return Err(ValidationError::InvalidVrm(
                    "collider plane normal must be nonzero",
                ));
            }
        }
        _ => {
            return Err(ValidationError::InvalidVrm(if allow_extended {
                "collider must have one sphere, capsule, or plane"
            } else {
                "fallback collider must have one sphere or capsule"
            }));
        }
    }
    Ok(())
}
