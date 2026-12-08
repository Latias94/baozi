use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

use crate::{
    AttributeDomain, CancellationToken, CustomAttributeData, Mat4, MorphDelta, NodeId, Positions,
    Primitive, Scene, TangentBasis, TexcoordValues, TopologyKind, TypedAttribute,
    physics::valid_rigid_body_transform,
};

mod animations;
mod error;
mod physics;

pub use error::{AttributeLengthError, ValidationError};

const CHECKPOINT_ITEMS: usize = 4096;

thread_local! {
    static VALIDATION_TOKEN: RefCell<Option<CancellationToken>> = const { RefCell::new(None) };
}

struct RestoreToken(Option<CancellationToken>);

impl Drop for RestoreToken {
    fn drop(&mut self) {
        VALIDATION_TOKEN.replace(self.0.take());
    }
}

#[derive(Clone, Copy)]
struct ValidationCheck<'a>(Option<&'a CancellationToken>);

impl ValidationCheck<'_> {
    fn check(self) -> Result<(), ValidationError> {
        if self.0.is_some_and(CancellationToken::is_cancelled) {
            return Err(ValidationError::Cancelled);
        }
        Ok(())
    }

    fn at(self, index: usize) -> Result<(), ValidationError> {
        if index.is_multiple_of(CHECKPOINT_ITEMS) {
            self.check()?;
        }
        Ok(())
    }

    fn find<T>(
        self,
        mut items: impl Iterator<Item = T>,
        mut predicate: impl FnMut(&T) -> bool,
    ) -> Result<Option<T>, ValidationError> {
        if self.0.is_none() {
            return Ok(items.find(predicate));
        }
        while let Some(first) = items.next() {
            self.check()?;
            if predicate(&first) {
                return Ok(Some(first));
            }
            if let Some(item) = items
                .by_ref()
                .take(CHECKPOINT_ITEMS - 1)
                .find(&mut predicate)
            {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }

    fn all<T>(
        self,
        items: impl Iterator<Item = T>,
        mut predicate: impl FnMut(T) -> bool,
    ) -> Result<bool, ValidationError>
    where
        T: Copy,
    {
        Ok(self.find(items, |&item| !predicate(item))?.is_none())
    }
}

impl Scene {
    /// Checks arena references, hierarchy consistency, and entity payloads.
    ///
    /// The root and child lists must reach each node exactly once, and parent and child links
    /// must agree. Each mesh instance must appear exactly once on its placing node.
    /// Primitive checks include topology counts, vertex indices, attribute lengths, and numeric
    /// values. Encoded images are checked for nonempty bytes, and external images for a nonempty URI.
    /// Rigid bodies require uniformly scaled local and world frames. Joints require a parent
    /// link and a name unique within the scene. Mimic dependencies must resolve without cycles.
    /// Collision filters require two distinct, valid node IDs per unordered pair.
    /// VRM checks include referenced entities, spring parameters and links, and constraint dependencies.
    ///
    /// # Errors
    ///
    /// Returns the first [`ValidationError`] encountered.
    pub fn validate(&self) -> Result<(), ValidationError> {
        VALIDATION_TOKEN.with_borrow(|token| self.validate_scene(false, token.as_ref()))
    }

    /// Checks scene structure and channel layouts while permitting overlapping sparse morph tracks.
    ///
    /// This is for writers that diagnose and resolve sparse-to-sparse and sparse-to-dense
    /// conflicts during projection. Other callers should use [`Self::validate`].
    ///
    /// # Errors
    ///
    /// Returns the first [`ValidationError`] outside the permitted conflicts.
    pub fn validate_allowing_sparse_morph_conflicts(&self) -> Result<(), ValidationError> {
        VALIDATION_TOKEN.with_borrow(|token| self.validate_scene(true, token.as_ref()))
    }

    /// Runs a caller-supplied validation policy with cooperative cancellation.
    ///
    /// Calls to [`Self::validate`] and [`Self::validate_allowing_sparse_morph_conflicts`] inside
    /// the policy on the calling thread use `token`. This lets hosts pass cancellation through
    /// existing validation callbacks that accept only a scene. Custom checks can poll the token
    /// directly. An observed cancellation request takes precedence over the policy's result.
    pub fn validate_with_policy(
        &self,
        token: &CancellationToken,
        validate: impl FnOnce(&Self) -> Result<(), ValidationError>,
    ) -> Result<(), ValidationError> {
        let check = ValidationCheck(Some(token));
        check.check()?;
        let _restore = RestoreToken(VALIDATION_TOKEN.replace(Some(token.clone())));
        let result = validate(self);
        check.check()?;
        result
    }

    pub(crate) fn validate_scene(
        &self,
        allow_sparse_morph_conflicts: bool,
        token: Option<&CancellationToken>,
    ) -> Result<(), ValidationError> {
        let check = ValidationCheck(token);
        check.check()?;
        if self
            .space
            .unit_scale_to_meters
            .is_some_and(|scale| !scale.is_finite() || scale <= 0.0)
            || self
                .space
                .up_axis
                .zip(self.space.front_axis)
                .is_some_and(|(up, front)| !up.is_orthogonal_to(front))
        {
            return Err(ValidationError::InvalidSpace);
        }
        self.validate_hierarchy(check)?;
        self.validate_attachments(check)?;
        self.validate_meshes(check)?;
        self.validate_appearance(check)?;
        self.validate_animations(allow_sparse_morph_conflicts, check)?;
        if let Some(vrm) = &self.vrm {
            vrm.validate(self)?;
        }
        check.check()
    }

    fn validate_hierarchy(&self, check: ValidationCheck<'_>) -> Result<(), ValidationError> {
        let mut linked = vec![false; self.nodes.len()];
        for (index, &root) in self.roots.iter().enumerate() {
            check.at(index)?;
            self.check_link(&mut linked, root, None)?;
        }
        let mut placed = vec![false; self.mesh_instances.len()];
        let mut joint_names = HashMap::new();
        let mut has_mimic = false;
        let mut has_rigid_bodies = false;
        for (index, node) in self.nodes.iter().enumerate() {
            check.at(index)?;
            let id = NodeId(index as u32);
            if let Some(parent) = node.parent {
                check_id("node", parent.0, self.nodes.len())?;
            }
            if !node.transform.is_valid()
                || node.transform_f64.is_some_and(|exact| !exact.is_valid())
            {
                return Err(ValidationError::InvalidTransform(id));
            }
            if node.is_site
                && (node.name.as_deref().is_none_or(str::is_empty)
                    || node.rigid_body.is_some()
                    || node.joint.is_some()
                    || !node.mesh_instances.is_empty())
            {
                return Err(ValidationError::InvalidSite(id));
            }
            if let Some(body) = &node.rigid_body {
                has_rigid_bodies = true;
                if !body.is_valid() {
                    return Err(ValidationError::InvalidRigidBody(id));
                }
                if !valid_rigid_body_transform(node.transform.to_matrix()) {
                    return Err(ValidationError::InvalidRigidBodyTransform(id));
                }
            }
            if let Some(joint) = &node.joint {
                if node.parent.is_none() || !joint.is_valid() {
                    return Err(ValidationError::InvalidJoint(id));
                }
                if joint_names.insert(joint.name.as_str(), id).is_some() {
                    return Err(ValidationError::DuplicateJointName(
                        joint.name.as_str().into(),
                    ));
                }
                has_mimic |= joint.mimic.is_some();
            }
            for (index, &child) in node.children.iter().enumerate() {
                check.at(index)?;
                self.check_link(&mut linked, child, Some(id))?;
            }
            for (index, &instance) in node.mesh_instances.iter().enumerate() {
                check.at(index)?;
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                if self[instance].node != id
                    || std::mem::replace(&mut placed[instance.index()], true)
                {
                    return Err(ValidationError::InvalidInstance(instance.index()));
                }
            }
            let mut cameras = (node.cameras.len() > 1).then(HashSet::new);
            for (index, &camera) in node.cameras.iter().enumerate() {
                check.at(index)?;
                check_id("camera", camera.0, self.cameras.len())?;
                if cameras.as_mut().is_some_and(|seen| !seen.insert(camera)) {
                    return Err(ValidationError::DuplicateCameraAttachment { node: id, camera });
                }
            }
            let mut lights = (node.lights.len() > 1).then(HashSet::new);
            for (index, &light) in node.lights.iter().enumerate() {
                check.at(index)?;
                check_id("light", light.0, self.lights.len())?;
                if lights.as_mut().is_some_and(|seen| !seen.insert(light)) {
                    return Err(ValidationError::DuplicateLightAttachment { node: id, light });
                }
            }
        }
        if let Some((index, _)) = check.find(linked.iter().enumerate(), |(_, linked)| !**linked)? {
            return Err(ValidationError::InvalidHierarchy(NodeId(index as u32)));
        }
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            check.at(index)?;
            check_id("node", instance.node.0, self.nodes.len())?;
            if !placed[index] {
                return Err(ValidationError::InvalidInstance(index));
            }
        }

        linked.fill(false);
        let mut pending = self.roots.clone();
        let mut visited = 0;
        let mut worlds = Vec::new();
        if has_rigid_bodies {
            worlds
                .try_reserve_exact(self.nodes.len())
                .map_err(|_| ValidationError::AllocationFailed("rigid-body world transforms"))?;
            worlds.resize(self.nodes.len(), Mat4::IDENTITY);
        }
        while let Some(id) = pending.pop() {
            check.at(visited)?;
            visited += 1;
            // Unique, matching incoming links were checked above.
            let node = &self[id];
            linked[id.index()] = true;
            if has_rigid_bodies {
                let local = node.transform.to_matrix();
                let world = node
                    .parent
                    .map_or(local, |parent| worlds[parent.index()] * local);
                if node.rigid_body.is_some() && !valid_rigid_body_transform(world) {
                    return Err(ValidationError::InvalidRigidBodyTransform(id));
                }
                worlds[id.index()] = world;
            }
            pending.extend_from_slice(&node.children);
        }
        if let Some((index, _)) = check.find(linked.iter().enumerate(), |(_, linked)| !**linked)? {
            return Err(ValidationError::CycleDetected(NodeId(index as u32)));
        }
        if has_mimic {
            physics::validate_mimic(self, &joint_names, check)?;
        }
        physics::validate_collision_filters(self, check)
    }

    fn check_link(
        &self,
        linked: &mut [bool],
        child: NodeId,
        parent: Option<NodeId>,
    ) -> Result<(), ValidationError> {
        check_id("node", child.0, self.nodes.len())?;
        if self[child].parent != parent || std::mem::replace(&mut linked[child.index()], true) {
            return Err(ValidationError::InvalidHierarchy(child));
        }
        Ok(())
    }

    fn validate_meshes(&self, check: ValidationCheck<'_>) -> Result<(), ValidationError> {
        for (index, mesh) in self.meshes.iter().enumerate() {
            check.at(index)?;
            if !valid_morph_weights(&mesh.default_morph_weights, mesh.morph_targets.len(), check)? {
                return Err(ValidationError::InvalidMorph);
            }
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                check.at(index)?;
                self.validate_primitive(primitive, check)?;
                if primitive.morph_deltas.len() != mesh.morph_targets.len() {
                    return Err(ValidationError::InvalidMorph);
                }
                for (index, target) in primitive.morph_deltas.iter().enumerate() {
                    check.at(index)?;
                    if (target.normals.is_some()
                        && primitive
                            .normals
                            .as_ref()
                            .is_none_or(|normals| normals.domain != AttributeDomain::Vertex))
                        || (target.tangents.is_some()
                            && primitive
                                .tangents
                                .as_ref()
                                .is_none_or(|tangents| tangents.domain != AttributeDomain::Vertex))
                    {
                        return Err(ValidationError::InvalidMorph);
                    }
                    for delta in [&target.positions, &target.normals, &target.tangents]
                        .into_iter()
                        .flatten()
                    {
                        validate_morph_delta(delta, primitive.positions.len(), check)?;
                    }
                }
            }
        }
        let mut max_joints = HashMap::new();
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            check.at(index)?;
            check_id("mesh", instance.mesh.0, self.meshes.len())?;
            if let Some(transforms) = &instance.instance_transforms
                && let Some((transform, _)) = check
                    .find(transforms.iter().enumerate(), |(_, value)| {
                        !value.is_valid()
                    })?
            {
                return Err(ValidationError::InvalidInstanceTransform {
                    instance: index,
                    transform,
                });
            }
            let mesh = &self[instance.mesh];
            if let Some(weights) = &instance.morph_weights
                && !valid_morph_weights(weights, mesh.morph_targets.len(), check)?
            {
                return Err(ValidationError::InvalidMorph);
            }
            if let Some(skin) = instance.skin {
                check_id("skin", skin.0, self.skins.len())?;
                let joint_count = self[skin].joints.len();
                let max_joint = match max_joints.entry(instance.mesh) {
                    std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let mut maximum = None;
                        for (index, primitive) in mesh.primitives.iter().enumerate() {
                            check.at(index)?;
                            if let Some(rows) = &primitive.influences {
                                for chunk in rows.joints.chunks(CHECKPOINT_ITEMS) {
                                    check.check()?;
                                    maximum = maximum.max(chunk.iter().copied().max());
                                }
                            }
                        }
                        *entry.insert(maximum)
                    }
                };
                if max_joint.is_some_and(|joint| joint as usize >= joint_count) {
                    return Err(ValidationError::InvalidInfluences);
                }
            }
        }
        Ok(())
    }

    fn validate_primitive(
        &self,
        primitive: &Primitive,
        check: ValidationCheck<'_>,
    ) -> Result<(), ValidationError> {
        let vertices = primitive.positions.len();
        let corners = primitive.corner_count();
        let valid_topology = match (primitive.topology, &primitive.polygon_face_sizes) {
            (TopologyKind::Polygons, Some(sizes)) => valid_polygon_sizes(sizes, corners, check)?,
            (TopologyKind::Polygons, None) | (_, Some(_)) => false,
            (TopologyKind::Points, None) => true,
            (TopologyKind::Lines, None) => corners.is_multiple_of(2),
            (TopologyKind::Triangles, None) => corners.is_multiple_of(3),
            (TopologyKind::LineLoop | TopologyKind::LineStrip, None) => {
                corners == 0 || corners >= 2
            }
            (TopologyKind::TriangleStrip | TopologyKind::TriangleFan, None) => {
                corners == 0 || corners >= 3
            }
        };
        if !valid_topology {
            return Err(ValidationError::TopologyMismatch {
                topology: primitive.topology,
                corners,
            });
        }
        if let Some(material) = primitive.material {
            check_id("material", material.0, self.materials.len())?;
        }
        let mut variants = (primitive.material_variants.len() > 1).then(HashSet::new);
        for (index, &(variant, material)) in primitive.material_variants.iter().enumerate() {
            check.at(index)?;
            check_id("material variant", variant.0, self.material_variants.len())?;
            check_id("material", material.0, self.materials.len())?;
            if variants.as_mut().is_some_and(|seen| !seen.insert(variant)) {
                return Err(ValidationError::DuplicateMaterialVariantMapping(variant));
            }
        }
        if let Some(indices) = &primitive.indices
            && let Some(&index) =
                check.find(indices.iter(), |&&index| index as usize >= vertices)?
        {
            return Err(ValidationError::InvalidIndex { index, vertices });
        }
        match &primitive.positions {
            Positions::F32(values) => check_finite(
                "positions",
                check.all(values.iter().flatten(), |v| v.is_finite())?,
            )?,
            Positions::F64(values) => check_finite(
                "positions",
                check.all(values.iter().flatten(), |v| v.is_finite())?,
            )?,
        }
        for (name, attribute) in [
            ("normals", &primitive.normals),
            ("bitangents", &primitive.bitangents),
        ] {
            if let Some(attribute) = attribute {
                validate_vectors(primitive, name, attribute, check)?;
            }
        }
        if let Some(tangents) = &primitive.tangents {
            check_len(
                "tangents",
                primitive.domain_len(tangents.domain),
                tangents.values.len(),
            )?;
            let signed = tangents.basis != TangentBasis::Unknown;
            for (index, tangent) in tangents.values.iter().enumerate() {
                check.at(index)?;
                check_finite("tangents", tangent.iter().all(|value| value.is_finite()))?;
                if signed && !matches!(tangent[3], -1.0 | 1.0) {
                    return Err(ValidationError::InvalidTangentSign);
                }
            }
        }
        for (index, texcoord) in primitive.texcoords.iter().enumerate() {
            check.at(index)?;
            let (length, finite) = match &texcoord.values {
                TexcoordValues::Vec2(values) => (
                    values.len(),
                    check.all(values.iter().flatten(), |v| v.is_finite())?,
                ),
                TexcoordValues::Vec3(values) => (
                    values.len(),
                    check.all(values.iter().flatten(), |v| v.is_finite())?,
                ),
            };
            check_len(
                "texture coordinates",
                primitive.domain_len(texcoord.domain),
                length,
            )?;
            check_finite("texture coordinates", finite)?;
        }
        for (index, color) in primitive.colors.iter().enumerate() {
            check.at(index)?;
            check_len(
                "colors",
                primitive.domain_len(color.domain),
                color.values.len(),
            )?;
            check_finite(
                "colors",
                check.all(color.values.iter().flatten(), |value| value.is_finite())?,
            )?;
        }
        if let Some(groups) = &primitive.smoothing_groups {
            check_len("smoothing groups", primitive.face_count(), groups.len())?;
        }
        for (index, attribute) in primitive.custom_attributes.iter().enumerate() {
            check.at(index)?;
            if attribute.name.is_empty() {
                return Err(ValidationError::EmptyCustomAttributeName);
            }
            if attribute.lanes == 0 {
                return Err(ValidationError::ZeroCustomAttributeLanes);
            }
            let (length, finite) = match &attribute.data {
                CustomAttributeData::F32(values) => {
                    (values.len(), check.all(values.iter(), |v| v.is_finite())?)
                }
                CustomAttributeData::F64(values) => {
                    (values.len(), check.all(values.iter(), |v| v.is_finite())?)
                }
                CustomAttributeData::I32(values) => (values.len(), true),
                CustomAttributeData::U32(values) => (values.len(), true),
            };
            let expected = primitive
                .domain_len(attribute.domain)
                .checked_mul(attribute.lanes);
            if expected != Some(length) {
                return Err(length_error(
                    "custom attribute scalars",
                    expected.unwrap_or(usize::MAX),
                    length,
                ));
            }
            check_finite("custom attribute", finite)?;
        }
        if let Some(rows) = &primitive.influences
            && (rows.offsets.len() != vertices.saturating_add(1)
                || rows.offsets.first() != Some(&0)
                || rows.offsets.last().map(|&end| end as usize) != Some(rows.joints.len())
                || rows.joints.len() != rows.weights.len()
                || !check.all(rows.offsets.windows(2), |pair| pair[0] <= pair[1])?
                || !check.all(rows.weights.iter(), |&weight| {
                    weight.is_finite() && weight >= 0.0
                })?)
        {
            return Err(ValidationError::InvalidInfluences);
        }
        if let Some(bounds) = primitive.bounds
            && (vertices == 0 || !bounds.is_valid())
        {
            return Err(ValidationError::InvalidBounds);
        }
        Ok(())
    }

    fn validate_appearance(&self, check: ValidationCheck<'_>) -> Result<(), ValidationError> {
        for (index, image) in self.images.iter().enumerate() {
            check.at(index)?;
            if !image.is_valid() {
                return Err(ValidationError::InvalidImage(index));
            }
        }
        for (index, texture) in self.textures.iter().enumerate() {
            check.at(index)?;
            check_id("image", texture.image.0, self.images.len())?;
            if let Some(sampler) = texture.sampler {
                check_id("sampler", sampler.0, self.samplers.len())?;
            }
        }
        for (index, material) in self.materials.iter().enumerate() {
            check.at(index)?;
            if !material.is_valid() {
                return Err(ValidationError::InvalidMaterial(index));
            }
            for (index, binding) in material.bindings.iter().enumerate() {
                check.at(index)?;
                check_id("texture", binding.texture.0, self.textures.len())?;
            }
        }
        Ok(())
    }

    fn validate_attachments(&self, check: ValidationCheck<'_>) -> Result<(), ValidationError> {
        for (index, skin) in self.skins.iter().enumerate() {
            check.at(index)?;
            if skin.joints.is_empty()
                || skin.joints.len() != skin.inverse_bind_matrices.len()
                || !check.all(skin.inverse_bind_matrices.iter(), |matrix| {
                    matrix.is_finite() && matrix.is_affine()
                })?
            {
                return Err(ValidationError::InvalidSkin(index));
            }
            if let Some(skeleton) = skin.skeleton {
                check_id("node", skeleton.0, self.nodes.len())?;
            }
            let mut joints = HashSet::with_capacity(skin.joints.len());
            for (offset, &joint) in skin.joints.iter().enumerate() {
                check.at(offset)?;
                check_id("node", joint.0, self.nodes.len())?;
                if !joints.insert(joint) {
                    return Err(ValidationError::InvalidSkin(index));
                }
            }
        }
        for (index, camera) in self.cameras.iter().enumerate() {
            check.at(index)?;
            if !camera.is_valid() {
                return Err(ValidationError::InvalidCamera(index));
            }
        }
        for (index, light) in self.lights.iter().enumerate() {
            check.at(index)?;
            if !light.is_valid() {
                return Err(ValidationError::InvalidLight(index));
            }
        }
        Ok(())
    }
}

fn valid_polygon_sizes(
    sizes: &[u32],
    corners: usize,
    check: ValidationCheck<'_>,
) -> Result<bool, ValidationError> {
    let mut total = 0usize;
    for chunk in sizes.chunks(CHECKPOINT_ITEMS) {
        check.check()?;
        let Some(next) = chunk.iter().try_fold(total, |total, &size| {
            (size >= 3)
                .then(|| total.checked_add(size as usize))
                .flatten()
        }) else {
            return Ok(false);
        };
        total = next;
    }
    Ok(total == corners)
}

fn valid_morph_weights(
    weights: &[f32],
    count: usize,
    check: ValidationCheck<'_>,
) -> Result<bool, ValidationError> {
    Ok(weights.len() == count && check.all(weights.iter(), |weight| weight.is_finite())?)
}

fn validate_morph_delta(
    delta: &MorphDelta,
    vertices: usize,
    check: ValidationCheck<'_>,
) -> Result<(), ValidationError> {
    let values = match delta {
        MorphDelta::Dense(values) if values.len() == vertices => values,
        MorphDelta::Sparse { indices, values }
            if indices.len() == values.len()
                && check.all(indices.windows(2), |pair| pair[0] < pair[1])?
                && indices
                    .last()
                    .is_none_or(|&last| (last as usize) < vertices) =>
        {
            values
        }
        _ => return Err(ValidationError::InvalidMorph),
    };
    check_finite(
        "morph delta",
        check.all(values.iter().flatten(), |value| value.is_finite())?,
    )
}

fn validate_vectors<const N: usize>(
    primitive: &Primitive,
    name: &'static str,
    attribute: &TypedAttribute<[f32; N]>,
    check: ValidationCheck<'_>,
) -> Result<(), ValidationError> {
    check_len(
        name,
        primitive.domain_len(attribute.domain),
        attribute.values.len(),
    )?;
    check_finite(
        name,
        check.all(attribute.values.iter().flatten(), |value| value.is_finite())?,
    )
}

fn check_len(
    attribute: &'static str,
    expected: usize,
    actual: usize,
) -> Result<(), ValidationError> {
    if expected == actual {
        Ok(())
    } else {
        Err(length_error(attribute, expected, actual))
    }
}

fn length_error(attribute: &'static str, expected: usize, actual: usize) -> ValidationError {
    ValidationError::AttributeLengthMismatch(Box::new(AttributeLengthError::new(
        attribute, expected, actual,
    )))
}

pub(crate) fn check_finite(name: &'static str, finite: bool) -> Result<(), ValidationError> {
    if finite {
        Ok(())
    } else {
        Err(ValidationError::NonFiniteValue(name))
    }
}

pub(crate) fn check_id(arena: &'static str, id: u32, len: usize) -> Result<(), ValidationError> {
    if (id as usize) < len {
        Ok(())
    } else {
        Err(ValidationError::InvalidId { arena, id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_stream_checks_cancellation_before_examining_the_next_batch() {
        let token = CancellationToken::new();
        let mut visited = 0;
        let result = ValidationCheck(Some(&token)).all(0..CHECKPOINT_ITEMS * 2, |_| {
            visited += 1;
            token.cancel();
            true
        });
        assert_eq!(result, Err(ValidationError::Cancelled));
        assert_eq!(visited, CHECKPOINT_ITEMS);
    }
}
