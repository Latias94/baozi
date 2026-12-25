use std::collections::HashSet;

use baozi_core::{
    AuthoredTransform, Axis, Mat4, MetadataValue, Node, NodeId, Quat, Scene, SceneSpace, Vec3,
    vrm::{VrmHumanoid, VrmMeta, VrmSpecVersion, VrmSpringJoint},
};

use super::space::ConvertSpace;
use crate::{PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "normalize_vrm";
const VRM0_TAIL_LENGTH_METERS: f32 = 0.07;
const VRM1_LICENSE_URL: &str = "https://vrm.dev/licenses/1.0/";
const VRM1_PRESET_EXPRESSIONS: &[&str] = &[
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

/// Summary of mutations performed by [`NormalizeVrm`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NormalizeVrmStats {
    /// Whether a VRM 0.x payload was upgraded to [`VrmSpecVersion::V1`].
    pub upgraded_from_v0: bool,
    /// Whether the scene was rotated 180 degrees around its up axis (`-Z` to `+Z` front).
    pub rotated_180: bool,
    /// Number of explicit leaf tail nodes synthesized for VRM 0.x SpringBone chains.
    pub tail_nodes_added: usize,
}

/// Normalizes VRM 0.x scenes to canonical VRM 1.0 orientation, SpringBone tail semantics,
/// and VRM 1.0 validation invariants.
///
/// Scenes without [`Scene::vrm`] or already using [`VrmSpecVersion::V1`] are left unchanged.
/// By default, VRM 0.x assets are rotated 180 degrees around the scene's up axis so they face
/// the same forward axis as VRM 1.0, and each VRM 0.x SpringBone chain leaf receives an explicit
/// 7 cm tail child node so every chain uses the VRM 1.0 `N joints -> N - 1 segments` convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct NormalizeVrm {
    /// Rotate VRM 0.x scenes 180 degrees around the up axis so their facing matches VRM 1.0.
    pub rotate_v0_to_v1_front: bool,
    /// Materialize explicit 7 cm leaf tail nodes on VRM 0.x SpringBone chains.
    pub materialize_v0_spring_tails: bool,
}

impl Default for NormalizeVrm {
    fn default() -> Self {
        Self {
            rotate_v0_to_v1_front: true,
            materialize_v0_spring_tails: true,
        }
    }
}

impl NormalizeVrm {
    /// Configures whether VRM 0.x assets are rotated 180 degrees around the up axis.
    #[must_use]
    pub const fn with_rotate_v0_to_v1_front(mut self, value: bool) -> Self {
        self.rotate_v0_to_v1_front = value;
        self
    }

    /// Configures whether explicit 7 cm tail nodes are materialized for VRM 0.x SpringBone chains.
    #[must_use]
    pub const fn with_materialize_v0_spring_tails(mut self, value: bool) -> Self {
        self.materialize_v0_spring_tails = value;
        self
    }

    /// Runs VRM normalization and returns detailed counts.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<NormalizeVrmStats, PostProcessError> {
        ctx.check_cancelled()?;
        let mut stats = NormalizeVrmStats::default();
        let Some(vrm) = scene.vrm.as_deref() else {
            return Ok(stats);
        };
        if vrm.spec_version != VrmSpecVersion::V0 {
            return Ok(stats);
        }

        // 1. Rotate VRM 0.x (-front) to match VRM 1.0 (+front) in the scene's declared basis.
        if self.rotate_v0_to_v1_front {
            let declared = scene.space;
            let up = declared.up_axis.unwrap_or(Axis::PosY);
            let target_front = declared.front_axis.unwrap_or_else(|| {
                if up.is_orthogonal_to(Axis::PosZ) {
                    Axis::PosZ
                } else {
                    Axis::PosY
                }
            });
            let source_front = opposite_axis(target_front);
            let source_space = SceneSpace {
                up_axis: Some(up),
                front_axis: Some(source_front),
                ..declared
            };
            let target_space = SceneSpace {
                up_axis: Some(up),
                front_axis: Some(target_front),
                ..declared
            };
            scene.space = source_space;
            let result = ConvertSpace::new(target_space).run(scene, ctx);
            scene.space = declared;
            result?;
            stats.rotated_180 = true;
        }

        // 2. Materialize explicit 7 cm tail nodes on VRM 0.x SpringBone chains.
        let has_legacy_springs = scene
            .vrm
            .as_deref()
            .and_then(|vrm| vrm.spring_bone.as_ref())
            .is_some_and(|spring| spring.spec_version != "1.0" && !spring.springs.is_empty());
        if has_legacy_springs {
            if self.materialize_v0_spring_tails {
                stats.tail_nodes_added = materialize_v0_spring_tails(scene, ctx)?;
            } else {
                ctx.warn(
                    NAME,
                    "materialize_v0_spring_tails is disabled; VRM 0.x SpringBone chains keep legacy implicit leaf tails",
                );
            }
        }

        // 3. Reconcile remaining VRM 0.x -> VRM 1.0 schema invariants.
        reconcile_v1_invariants(scene, self.materialize_v0_spring_tails, ctx)?;
        stats.upgraded_from_v0 = true;
        Ok(stats)
    }
}

impl PostProcessPass for NormalizeVrm {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

fn opposite_axis(axis: Axis) -> Axis {
    match axis {
        Axis::PosX => Axis::NegX,
        Axis::NegX => Axis::PosX,
        Axis::PosY => Axis::NegY,
        Axis::NegY => Axis::PosY,
        Axis::PosZ => Axis::NegZ,
        Axis::NegZ => Axis::PosZ,
    }
}

fn materialize_v0_spring_tails(
    scene: &mut Scene,
    ctx: &mut PassContext<'_>,
) -> Result<usize, PostProcessError> {
    let worlds = scene.compute_world_transforms();
    if scene.space.unit_scale_to_meters.is_none() {
        ctx.warn(
            NAME,
            "scene has no declared unit_scale_to_meters; assuming meters for VRM 0.x 7 cm spring tails",
        );
    }
    let unit_scale = scene.space.unit_scale_to_meters.unwrap_or(1.0);
    if !unit_scale.is_finite() || unit_scale <= 0.0 {
        return Err(PostProcessError::invalid(
            "scene unit scale must be positive and finite",
        ));
    }
    let tail_len = (f64::from(VRM0_TAIL_LENGTH_METERS) / unit_scale) as f32;
    if !tail_len.is_finite() || tail_len <= 0.0 {
        return Err(PostProcessError::invalid(
            "VRM 0.x tail length exceeds f32 range in scene units",
        ));
    }
    let world_eps = (1e-6_f64 / unit_scale) as f32;
    let up = scene.space.up_axis.unwrap_or(Axis::PosY).as_vec3();

    let leaf_nodes: Vec<Option<NodeId>> = scene
        .vrm
        .as_deref()
        .and_then(|vrm| vrm.spring_bone.as_ref())
        .map(|sb| {
            sb.springs
                .iter()
                .map(|spring| spring.joints.last().map(|j| j.node))
                .collect()
        })
        .unwrap_or_default();

    let mut new_tails: Vec<Option<NodeId>> = Vec::new();
    new_tails.try_reserve_exact(leaf_nodes.len())?;
    let mut added = 0usize;

    for leaf in leaf_nodes {
        ctx.check_cancelled()?;
        let Some(head) = leaf else {
            new_tails.push(None);
            continue;
        };
        let head_world = worlds[head];
        let parent = scene[head].parent;
        let incoming = parent.map_or(Vec3::ZERO, |p| {
            translation_of(head_world) - translation_of(worlds[p])
        });
        let fallback = head_world.transform_vector3(up).normalize_or_zero();
        let dir = if incoming.length() > world_eps {
            incoming.normalize_or_zero()
        } else if fallback.length() > 1e-6 {
            fallback
        } else {
            up
        };
        let world_offset = dir * tail_len;
        // Validate the reconstructed world-space tail length rather than comparing local-space
        // magnitude against a fixed world epsilon (which breaks under large ancestor scales).
        let local_offset = head_world
            .inverse()
            .map(|inv| inv.transform_vector3(world_offset))
            .filter(|local| {
                if !local.is_finite() {
                    return false;
                }
                let reconstructed = head_world.transform_vector3(*local);
                reconstructed.is_finite() && (reconstructed.length() - tail_len).abs() <= tail_len * 0.05
            })
            .ok_or_else(|| {
                PostProcessError::invalid(
                    "VRM 0.x spring leaf joint has a singular or non-representable world transform; cannot materialize 7 cm tail",
                )
            })?;

        let tail_id = NodeId(
            u32::try_from(scene.nodes.len())
                .map_err(|_| PostProcessError::invalid("node arena exceeds u32 indices"))?,
        );
        let parent_label = scene[head]
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .map_or_else(|| format!("node_{}", head.0), ToOwned::to_owned);
        let mut tail_node = Node::default();
        tail_node.name = Some(format!("{parent_label}_vrm_tail"));
        tail_node.parent = Some(head);
        tail_node.transform = AuthoredTransform::Trs {
            translation: local_offset,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        scene.nodes.try_reserve(1)?;
        scene.nodes.push(tail_node);
        scene[head].children.try_reserve(1)?;
        scene[head].children.push(tail_id);
        new_tails.push(Some(tail_id));
        added += 1;
    }

    if let Some(spring_bone) = scene
        .vrm
        .as_deref_mut()
        .and_then(|vrm| vrm.spring_bone.as_mut())
    {
        for (spring, tail) in spring_bone.springs.iter_mut().zip(new_tails) {
            if let Some(tail_id) = tail {
                spring.joints.try_reserve(1)?;
                spring.joints.push(VrmSpringJoint::new(tail_id));
            }
        }
        spring_bone.spec_version = "1.0".into();
    }
    Ok(added)
}

fn migrate_v0_license(meta: &mut VrmMeta, ctx: &mut PassContext<'_>) {
    if meta.license_url.as_deref().is_some_and(|s| !s.is_empty()) {
        return;
    }
    let Some(MetadataValue::String(license_name)) = meta.metadata.get("licenseName") else {
        ctx.warn(
            NAME,
            "VRM 0.x avatar metadata lacks licenseName/licenseUrl; left license_url unset so strict VRM 1.0 export will flag missing license terms",
        );
        return;
    };
    // Follow the official VRM 0.x -> VRM 1.0 license migration rules (UniVRM MigrationVrmMeta),
    // retaining the original `licenseName` in metadata for auditability and refusing to invent
    // permissions for unknown/unmapped licenses.
    match license_name.as_str() {
        "Redistribution_Prohibited" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(false);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification.get_or_insert_with(|| "prohibited".into());
        }
        "CC0" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "unnecessary".into());
            meta.modification
                .get_or_insert_with(|| "allowModificationRedistribution".into());
        }
        "CC_BY" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification
                .get_or_insert_with(|| "allowModificationRedistribution".into());
        }
        "CC_BY_NC" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification
                .get_or_insert_with(|| "allowModificationRedistribution".into());
            meta.commercial_usage = Some("personalNonProfit".into());
        }
        "CC_BY_SA" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification
                .get_or_insert_with(|| "allowModificationRedistribution".into());
        }
        "CC_BY_NC_SA" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification
                .get_or_insert_with(|| "allowModificationRedistribution".into());
            meta.commercial_usage = Some("personalNonProfit".into());
        }
        "CC_BY_ND" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification.get_or_insert_with(|| "prohibited".into());
        }
        "CC_BY_NC_ND" => {
            meta.license_url = Some(VRM1_LICENSE_URL.into());
            meta.allow_redistribution.get_or_insert(true);
            meta.credit_notation
                .get_or_insert_with(|| "required".into());
            meta.modification.get_or_insert_with(|| "prohibited".into());
            meta.commercial_usage = Some("personalNonProfit".into());
        }
        "Other" => {
            if meta
                .other_license_url
                .as_deref()
                .is_some_and(|s| !s.is_empty())
            {
                meta.license_url = Some(VRM1_LICENSE_URL.into());
                meta.allow_redistribution.get_or_insert(false);
                meta.credit_notation
                    .get_or_insert_with(|| "required".into());
                meta.modification.get_or_insert_with(|| "prohibited".into());
            } else {
                ctx.warn(
                    NAME,
                    "VRM 0.x licenseName \"Other\" has no otherLicenseUrl; left license_url unset",
                );
            }
        }
        other => {
            ctx.warn(
                NAME,
                format!(
                    "VRM 0.x licenseName {other:?} has no canonical VRM 1.0 mapping; left license_url unset"
                ),
            );
        }
    }
}

fn reconcile_v1_invariants(
    scene: &mut Scene,
    materialize_tails: bool,
    ctx: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    let worlds = scene.compute_world_transforms();
    let head_node = scene.vrm.as_deref().and_then(|vrm| vrm.human_bone("head"));
    let first_person_bone = scene
        .vrm
        .as_deref()
        .and_then(|vrm| vrm.avatar.as_ref())
        .and_then(|avatar| avatar.first_person.as_ref())
        .and_then(|fp| fp.first_person_bone);
    let has_look_at_offset = scene
        .vrm
        .as_deref()
        .and_then(|vrm| vrm.avatar.as_ref())
        .and_then(|avatar| avatar.look_at.as_ref())
        .and_then(|look_at| look_at.offset_from_head_bone)
        .is_some();

    enum LookAtRebase {
        NotNeeded,
        Rebased([f32; 3]),
        Failed,
    }

    // Re-express lookAt offset in head bone local space when VRM 0.x authored another bone.
    let look_at_rebase = if let Some(fp_bone) = first_person_bone {
        if Some(fp_bone) == head_node || !has_look_at_offset {
            LookAtRebase::NotNeeded
        } else if let Some(head) = head_node
            && let Some(offset) = scene
                .vrm
                .as_deref()
                .and_then(|vrm| vrm.avatar.as_ref())
                .and_then(|avatar| avatar.look_at.as_ref())
                .and_then(|look_at| look_at.offset_from_head_bone)
        {
            let world_point = worlds[fp_bone].transform_point3(Vec3::from(offset));
            worlds[head]
                .inverse()
                .map(|inv| inv.transform_point3(world_point))
                .filter(|point| point.is_finite())
                .map(Vec3::to_array)
                .map_or(LookAtRebase::Failed, LookAtRebase::Rebased)
        } else {
            LookAtRebase::Failed
        }
    } else {
        LookAtRebase::NotNeeded
    };

    let invalid_centers = find_invalid_v1_spring_centers(scene, ctx)?;

    let Some(vrm) = scene.vrm.as_deref_mut() else {
        return Ok(());
    };
    vrm.spec_version = VrmSpecVersion::V1;

    if let Some(avatar) = &mut vrm.avatar {
        avatar.spec_version = "1.0".into();
        if let Some(meta) = &mut avatar.meta {
            migrate_v0_license(meta, ctx);
        }
        if let Some(humanoid) = &mut avatar.humanoid {
            // Prioritize required VRM 1.0 humanoid bones before optional bones when pruning
            // duplicate node bindings so optional bindings (e.g. "chest") never evict required
            // bones (e.g. "spine").
            let mut seen = HashSet::new();
            let mut keep_keys = HashSet::new();
            for &required in VrmHumanoid::REQUIRED_V1_BONES {
                if let Some(bone) = humanoid.human_bones.get(required)
                    && seen.insert(bone.node)
                {
                    keep_keys.insert(required.to_owned());
                }
            }
            for (name, bone) in &humanoid.human_bones {
                if !keep_keys.contains(name) && seen.insert(bone.node) {
                    keep_keys.insert(name.clone());
                }
            }
            let before = humanoid.human_bones.len();
            humanoid
                .human_bones
                .retain(|name, _| keep_keys.contains(name));
            let dropped = before - humanoid.human_bones.len();
            if dropped != 0 {
                ctx.warn(
                    NAME,
                    format!(
                        "removed {dropped} duplicate VRM 0.x humanoid bone bindings during VRM 1.0 upgrade"
                    ),
                );
            }
            let missing_required = VrmHumanoid::REQUIRED_V1_BONES
                .iter()
                .filter(|&&name| !humanoid.human_bones.contains_key(name))
                .count();
            if missing_required != 0 {
                ctx.warn(
                    NAME,
                    format!(
                        "VRM 0.x humanoid is missing {missing_required} required VRM 1.0 humanoid bone binding(s)"
                    ),
                );
            }
        }
        match look_at_rebase {
            LookAtRebase::NotNeeded => {
                if let Some(fp) = &mut avatar.first_person {
                    fp.first_person_bone = None;
                }
            }
            LookAtRebase::Rebased(offset) => {
                if let Some(look_at) = &mut avatar.look_at {
                    look_at.offset_from_head_bone = Some(offset);
                }
                if let Some(fp) = &mut avatar.first_person {
                    fp.first_person_bone = None;
                }
            }
            LookAtRebase::Failed => {
                ctx.warn(
                    NAME,
                    "could not rebase VRM 0.x firstPersonBone lookAt offset onto head bone; preserved first_person_bone",
                );
            }
        }
        if let Some(look_at) = &mut avatar.look_at {
            for range in [
                &mut look_at.range_map_horizontal_inner,
                &mut look_at.range_map_horizontal_outer,
                &mut look_at.range_map_vertical_down,
                &mut look_at.range_map_vertical_up,
            ]
            .into_iter()
            .flatten()
            {
                if let Some(max) = &mut range.input_max_value
                    && !(0.0..=180.0).contains(max)
                {
                    *max = max.clamp(0.0, 180.0);
                    ctx.warn(
                        NAME,
                        "clamped VRM 0.x look-at input_max_value into VRM 1.0 [0, 180] range",
                    );
                }
            }
        }
        if let Some(expressions) = &mut avatar.expressions {
            // Disambiguate V0 custom expressions whose names collide with reserved V1 preset names.
            let collisions: Vec<String> = expressions
                .custom
                .keys()
                .filter(|name| VRM1_PRESET_EXPRESSIONS.contains(&name.as_str()))
                .cloned()
                .collect();
            for name in collisions {
                if let Some(expr) = expressions.custom.remove(&name) {
                    let mut suffix = 0usize;
                    let renamed = loop {
                        let candidate = if suffix == 0 {
                            format!("{name}_custom")
                        } else {
                            format!("{name}_custom_{suffix}")
                        };
                        if !expressions.custom.contains_key(&candidate)
                            && !VRM1_PRESET_EXPRESSIONS.contains(&candidate.as_str())
                        {
                            break candidate;
                        }
                        suffix += 1;
                    };
                    ctx.warn(
                        NAME,
                        format!(
                            "renamed VRM 0.x custom expression {name:?} to {renamed:?} to avoid colliding with VRM 1.0 preset name"
                        ),
                    );
                    expressions.custom.insert(renamed, expr);
                }
            }

            let mut clamped = 0usize;
            for expression in expressions
                .preset
                .values_mut()
                .chain(expressions.custom.values_mut())
            {
                for bind in &mut expression.morph_target_binds {
                    if !(0.0..=1.0).contains(&bind.weight) {
                        bind.weight = bind.weight.clamp(0.0, 1.0);
                        clamped += 1;
                    }
                }
            }
            if clamped != 0 {
                ctx.warn(
                    NAME,
                    format!(
                        "clamped {clamped} VRM 0.x expression morph weights into VRM 1.0 [0, 1] range"
                    ),
                );
            }
        }
    }

    if let Some(spring_bone) = &mut vrm.spring_bone {
        if materialize_tails || spring_bone.springs.is_empty() {
            spring_bone.spec_version = "1.0".into();
        }
        for index in invalid_centers {
            spring_bone.springs[index].center = None;
            ctx.warn(
                NAME,
                format!(
                    "cleared VRM 0.x spring {index} center node that violates VRM 1.0 ancestor rules"
                ),
            );
        }
    }
    Ok(())
}

fn find_invalid_v1_spring_centers(
    scene: &Scene,
    ctx: &PassContext<'_>,
) -> Result<Vec<usize>, PostProcessError> {
    let Some(spring_bone) = scene
        .vrm
        .as_deref()
        .and_then(|vrm| vrm.spring_bone.as_ref())
    else {
        return Ok(Vec::new());
    };
    let ancestors =
        |start: Option<NodeId>| std::iter::successors(start, |&node| scene[node].parent);
    let mut chain_bones = HashSet::new();
    for spring in &spring_bone.springs {
        ctx.check_cancelled()?;
        let [first, ..] = spring.joints.as_slice() else {
            continue;
        };
        let tip = spring.joints.last().unwrap_or(first).node;
        for bone in ancestors(Some(tip))
            .take_while(|&node| node != first.node)
            .chain(std::iter::once(first.node))
        {
            chain_bones.try_reserve(1)?;
            chain_bones.insert(bone);
        }
    }
    let mut invalid = Vec::new();
    for (index, spring) in spring_bone.springs.iter().enumerate() {
        ctx.check_cancelled()?;
        let (Some(center), Some(first)) = (spring.center, spring.joints.first()) else {
            continue;
        };
        let is_ancestor = ancestors(Some(first.node)).any(|node| node == center);
        let in_other_chain =
            ancestors(Some(center)).any(|node| node != first.node && chain_bones.contains(&node));
        if !is_ancestor || in_other_chain {
            invalid.try_reserve(1)?;
            invalid.push(index);
        }
    }
    Ok(invalid)
}

fn translation_of(matrix: Mat4) -> Vec3 {
    Vec3::new(
        matrix.columns[3][0],
        matrix.columns[3][1],
        matrix.columns[3][2],
    )
}
