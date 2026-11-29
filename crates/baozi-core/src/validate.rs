use std::collections::{HashMap, HashSet};

use crate::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AttributeDomain,
    AuthoredTransform, CameraId, CustomAttributeData, LightId, MaterialVariantId, MorphDelta,
    NodeId, Positions, Primitive, Quat, Scene, TangentBasis, TexcoordValues, TopologyKind,
    TypedAttribute,
};

/// A structural or numeric error in scene data or an operation on it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ValidationError {
    /// A typed reference points outside its arena.
    #[error("invalid {arena} ID {id}")]
    InvalidId {
        /// Name of the referenced arena or entity kind.
        arena: &'static str,
        /// Invalid zero-based index.
        id: u32,
    },
    /// The hierarchy contains a cycle. The ID identifies a node unreachable from any root.
    #[error("node hierarchy contains a cycle at {0:?}")]
    CycleDetected(NodeId),
    /// The node has a missing, repeated, or inconsistent root or parent link.
    #[error("inconsistent parent, child, or root link for {0:?}")]
    InvalidHierarchy(NodeId),
    /// The node's authored local transform fails [`AuthoredTransform::is_valid`].
    #[error("invalid local transform for {0:?}")]
    InvalidTransform(NodeId),
    /// The mesh instance is unlinked, linked more than once, or linked by the wrong node.
    /// The payload is the instance's arena index.
    #[error("mesh instance {0} must belong to exactly one node")]
    InvalidInstance(usize),
    /// A repeated placement has an invalid local transform.
    #[error("invalid local transform at placement {transform} of mesh instance {instance}")]
    InvalidInstanceTransform {
        /// Arena index of the mesh instance.
        instance: usize,
        /// Index within the instance's placement transforms.
        transform: usize,
    },
    /// A node lists the same camera attachment more than once.
    #[error("node {node:?} attaches camera {camera:?} more than once")]
    DuplicateCameraAttachment {
        /// Node with the repeated attachment.
        node: NodeId,
        /// Repeated camera ID.
        camera: CameraId,
    },
    /// A node lists the same light attachment more than once.
    #[error("node {node:?} attaches light {light:?} more than once")]
    DuplicateLightAttachment {
        /// Node with the repeated attachment.
        node: NodeId,
        /// Repeated light ID.
        light: LightId,
    },
    /// A primitive's corner count or polygon face sizes are incompatible with its topology.
    #[error("invalid corner or polygon counts for {topology:?} with {corners} corners")]
    TopologyMismatch {
        /// Topology used to interpret the corner stream.
        topology: TopologyKind,
        /// Actual number of entries in the explicit or implicit corner stream.
        corners: usize,
    },
    /// An attribute payload has the wrong element or scalar count.
    #[error(transparent)]
    AttributeLengthMismatch(Box<AttributeLengthError>),
    /// A custom attribute has an empty name.
    #[error("custom attribute name must not be empty")]
    EmptyCustomAttributeName,
    /// A custom attribute specifies zero scalars per element.
    #[error("custom attribute lane count must be greater than zero")]
    ZeroCustomAttributeLanes,
    /// A signed tangent basis requires a handedness sign of `-1` or `1` in the fourth component.
    #[error("tangent handedness must be -1 or 1")]
    InvalidTangentSign,
    /// A checked numeric value is NaN or infinite. The payload names the context.
    #[error("non-finite value in {0}")]
    NonFiniteValue(&'static str),
    /// A corner references a vertex outside the primitive's position stream.
    #[error("vertex index {index} exceeds vertex count {vertices}")]
    InvalidIndex {
        /// Invalid zero-based vertex index.
        index: u32,
        /// Number of positions in the primitive.
        vertices: usize,
    },
    /// A morph weight or delta layout is inconsistent with the mesh's targets or attributes.
    #[error("inconsistent morph targets or deltas")]
    InvalidMorph,
    /// Vertex influence rows have an invalid layout, weight, or joint palette index.
    #[error("invalid vertex influence rows or joint palette indices")]
    InvalidInfluences,
    /// A skin has invalid joints or inverse bind matrices. The payload is its arena index.
    #[error("invalid skin {0}")]
    InvalidSkin(usize),
    /// Palette computation requires one inverse bind matrix per joint.
    #[error("the skin must supply one inverse bind matrix per joint")]
    InvalidSkinPalette,
    /// A clip has an invalid duration or channel. The payload is its arena index.
    #[error("invalid animation {0}")]
    InvalidAnimation(usize),
    /// Material factors or binding parameters are invalid. The payload is the material's arena index.
    #[error("invalid material {0}")]
    InvalidMaterial(usize),
    /// A primitive assigns multiple overrides for the same material variant ID.
    #[error("primitive maps material variant {0:?} more than once")]
    DuplicateMaterialVariantMapping(MaterialVariantId),
    /// An image has invalid payload dimensions or missing data. The payload is its arena index.
    #[error("invalid image {0}")]
    InvalidImage(usize),
    /// Camera projection, axes, or optical dimensions are invalid. The payload is its arena index.
    #[error("invalid camera {0}")]
    InvalidCamera(usize),
    /// Light emission, shape, axes, or attenuation is invalid. The payload is its arena index.
    #[error("invalid light {0}")]
    InvalidLight(usize),
    /// The declared length scale is invalid, or the up and front axes are on the same axis.
    #[error("invalid scene space")]
    InvalidSpace,
    /// A primitive supplies invalid extrema or bounds for an empty position stream.
    #[error("invalid primitive bounds")]
    InvalidBounds,
    /// Appending the scenes would mix different coordinate, unit, or rendering conventions.
    #[error("cannot append scenes with different space conventions")]
    IncompatibleSceneSpace,
    /// The resulting arena cannot be indexed by its scene ID type. The payload names the arena.
    #[error("{0} arena exceeds the range of scene IDs")]
    ArenaIdOverflow(&'static str),
    /// The named reference kind cannot be safely remapped during scene composition.
    #[error("cannot remap {0}")]
    UnsupportedSceneReference(&'static str),
    /// Both scenes supply unequal values for the named scene metadata key.
    #[error("conflicting scene metadata for key {0:?}")]
    ConflictingSceneMetadata(Box<str>),
}

/// An attribute stream with an unexpected element or scalar count.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{attribute} has {actual} values, expected {expected}")]
#[non_exhaustive]
pub struct AttributeLengthError {
    /// Name of the attribute or stream being checked.
    pub attribute: &'static str,
    /// Required count for the declared domain and layout.
    pub expected: usize,
    /// Count supplied by the payload.
    pub actual: usize,
}

impl AttributeLengthError {
    /// Describes the expected and actual element counts of the named attribute.
    pub const fn new(attribute: &'static str, expected: usize, actual: usize) -> Self {
        Self {
            attribute,
            expected,
            actual,
        }
    }
}

const _: () = assert!(std::mem::size_of::<ValidationError>() <= 24);

impl Scene {
    /// Checks arena references, hierarchy consistency, and entity payloads.
    ///
    /// The root and child lists must reach each node exactly once, and parent and child links
    /// must agree. Each mesh instance must appear exactly once on its placing node.
    /// Primitive checks include topology counts, vertex indices, attribute lengths, and numeric
    /// values. Encoded images are checked for nonempty bytes, and external images for a nonempty URI.
    ///
    /// # Errors
    ///
    /// Returns the first [`ValidationError`] encountered.
    pub fn validate(&self) -> Result<(), ValidationError> {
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
        self.validate_hierarchy()?;
        self.validate_attachments()?;
        self.validate_meshes()?;
        self.validate_appearance()?;
        self.validate_animations()
    }

    fn validate_hierarchy(&self) -> Result<(), ValidationError> {
        let mut linked = vec![false; self.nodes.len()];
        for &root in &self.roots {
            self.check_link(&mut linked, root, None)?;
        }
        let mut placed = vec![false; self.mesh_instances.len()];
        for (index, node) in self.nodes.iter().enumerate() {
            let id = NodeId(index as u32);
            if let Some(parent) = node.parent {
                check_id("node", parent.0, self.nodes.len())?;
            }
            if !node.transform.is_valid() {
                return Err(ValidationError::InvalidTransform(id));
            }
            for &child in &node.children {
                self.check_link(&mut linked, child, Some(id))?;
            }
            for &instance in &node.mesh_instances {
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                if self[instance].node != id
                    || std::mem::replace(&mut placed[instance.index()], true)
                {
                    return Err(ValidationError::InvalidInstance(instance.index()));
                }
            }
            let mut cameras = (node.cameras.len() > 1).then(HashSet::new);
            for &camera in &node.cameras {
                check_id("camera", camera.0, self.cameras.len())?;
                if cameras.as_mut().is_some_and(|seen| !seen.insert(camera)) {
                    return Err(ValidationError::DuplicateCameraAttachment { node: id, camera });
                }
            }
            let mut lights = (node.lights.len() > 1).then(HashSet::new);
            for &light in &node.lights {
                check_id("light", light.0, self.lights.len())?;
                if lights.as_mut().is_some_and(|seen| !seen.insert(light)) {
                    return Err(ValidationError::DuplicateLightAttachment { node: id, light });
                }
            }
        }
        if let Some(index) = linked.iter().position(|linked| !linked) {
            return Err(ValidationError::InvalidHierarchy(NodeId(index as u32)));
        }
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            check_id("node", instance.node.0, self.nodes.len())?;
            if !placed[index] {
                return Err(ValidationError::InvalidInstance(index));
            }
        }

        linked.fill(false);
        let mut pending = self.roots.clone();
        while let Some(node) = pending.pop() {
            // Unique, matching incoming links were checked above.
            linked[node.index()] = true;
            pending.extend_from_slice(&self[node].children);
        }
        if let Some(index) = linked.iter().position(|linked| !linked) {
            return Err(ValidationError::CycleDetected(NodeId(index as u32)));
        }
        Ok(())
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

    fn validate_meshes(&self) -> Result<(), ValidationError> {
        for mesh in &self.meshes {
            if !valid_morph_weights(&mesh.default_morph_weights, mesh.morph_targets.len()) {
                return Err(ValidationError::InvalidMorph);
            }
            for primitive in &mesh.primitives {
                self.validate_primitive(primitive)?;
                if primitive.morph_deltas.len() != mesh.morph_targets.len() {
                    return Err(ValidationError::InvalidMorph);
                }
                for target in &primitive.morph_deltas {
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
                        validate_morph_delta(delta, primitive.positions.len())?;
                    }
                }
            }
        }
        let mut max_joints = HashMap::new();
        for (index, instance) in self.mesh_instances.iter().enumerate() {
            check_id("mesh", instance.mesh.0, self.meshes.len())?;
            if let Some(transforms) = &instance.instance_transforms
                && let Some(transform) = transforms
                    .iter()
                    .position(|transform| !transform.is_valid())
            {
                return Err(ValidationError::InvalidInstanceTransform {
                    instance: index,
                    transform,
                });
            }
            let mesh = &self[instance.mesh];
            if instance
                .morph_weights
                .as_ref()
                .is_some_and(|weights| !valid_morph_weights(weights, mesh.morph_targets.len()))
            {
                return Err(ValidationError::InvalidMorph);
            }
            if let Some(skin) = instance.skin {
                check_id("skin", skin.0, self.skins.len())?;
                let joint_count = self[skin].joints.len();
                let max_joint = max_joints.entry(instance.mesh).or_insert_with(|| {
                    mesh.primitives
                        .iter()
                        .filter_map(|primitive| primitive.influences.as_ref())
                        .flat_map(|rows| rows.joints.iter().copied())
                        .max()
                });
                if max_joint.is_some_and(|joint| joint as usize >= joint_count) {
                    return Err(ValidationError::InvalidInfluences);
                }
            }
        }
        Ok(())
    }

    fn validate_primitive(&self, primitive: &Primitive) -> Result<(), ValidationError> {
        let vertices = primitive.positions.len();
        let corners = primitive.corner_count();
        let valid_topology = match (primitive.topology, &primitive.polygon_face_sizes) {
            (TopologyKind::Polygons, Some(sizes)) => {
                sizes.iter().try_fold(0usize, |total, &size| {
                    (size >= 3)
                        .then(|| total.checked_add(size as usize))
                        .flatten()
                }) == Some(corners)
            }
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
        for &(variant, material) in &primitive.material_variants {
            check_id("material variant", variant.0, self.material_variants.len())?;
            check_id("material", material.0, self.materials.len())?;
            if variants.as_mut().is_some_and(|seen| !seen.insert(variant)) {
                return Err(ValidationError::DuplicateMaterialVariantMapping(variant));
            }
        }
        if let Some(indices) = &primitive.indices
            && let Some(&index) = indices.iter().find(|&&index| index as usize >= vertices)
        {
            return Err(ValidationError::InvalidIndex { index, vertices });
        }
        match &primitive.positions {
            Positions::F32(values) => {
                check_finite("positions", values.iter().flatten().all(|v| v.is_finite()))?
            }
            Positions::F64(values) => {
                check_finite("positions", values.iter().flatten().all(|v| v.is_finite()))?
            }
        }
        for (name, attribute) in [
            ("normals", &primitive.normals),
            ("bitangents", &primitive.bitangents),
        ] {
            if let Some(attribute) = attribute {
                validate_vectors(primitive, name, attribute)?;
            }
        }
        if let Some(tangents) = &primitive.tangents {
            check_len(
                "tangents",
                primitive.domain_len(tangents.domain),
                tangents.values.len(),
            )?;
            let signed = tangents.basis != TangentBasis::Unknown;
            for tangent in &tangents.values {
                check_finite("tangents", tangent.iter().all(|value| value.is_finite()))?;
                if signed && !matches!(tangent[3], -1.0 | 1.0) {
                    return Err(ValidationError::InvalidTangentSign);
                }
            }
        }
        for texcoord in &primitive.texcoords {
            let (length, finite) = match &texcoord.values {
                TexcoordValues::Vec2(values) => {
                    (values.len(), values.iter().flatten().all(|v| v.is_finite()))
                }
                TexcoordValues::Vec3(values) => {
                    (values.len(), values.iter().flatten().all(|v| v.is_finite()))
                }
            };
            check_len(
                "texture coordinates",
                primitive.domain_len(texcoord.domain),
                length,
            )?;
            check_finite("texture coordinates", finite)?;
        }
        for color in &primitive.colors {
            check_len(
                "colors",
                primitive.domain_len(color.domain),
                color.values.len(),
            )?;
            check_finite(
                "colors",
                color.values.iter().flatten().all(|value| value.is_finite()),
            )?;
        }
        if let Some(groups) = &primitive.smoothing_groups {
            check_len("smoothing groups", primitive.face_count(), groups.len())?;
        }
        for attribute in &primitive.custom_attributes {
            if attribute.name.is_empty() {
                return Err(ValidationError::EmptyCustomAttributeName);
            }
            if attribute.lanes == 0 {
                return Err(ValidationError::ZeroCustomAttributeLanes);
            }
            let (length, finite) = match &attribute.data {
                CustomAttributeData::F32(values) => {
                    (values.len(), values.iter().all(|v| v.is_finite()))
                }
                CustomAttributeData::F64(values) => {
                    (values.len(), values.iter().all(|v| v.is_finite()))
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
                || rows.offsets.windows(2).any(|pair| pair[0] > pair[1])
                || rows
                    .weights
                    .iter()
                    .any(|&weight| !weight.is_finite() || weight < 0.0))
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

    fn validate_appearance(&self) -> Result<(), ValidationError> {
        for (index, image) in self.images.iter().enumerate() {
            if !image.is_valid() {
                return Err(ValidationError::InvalidImage(index));
            }
        }
        for texture in &self.textures {
            check_id("image", texture.image.0, self.images.len())?;
            if let Some(sampler) = texture.sampler {
                check_id("sampler", sampler.0, self.samplers.len())?;
            }
        }
        for (index, material) in self.materials.iter().enumerate() {
            if !material.is_valid() {
                return Err(ValidationError::InvalidMaterial(index));
            }
            for binding in &material.bindings {
                check_id("texture", binding.texture.0, self.textures.len())?;
            }
        }
        Ok(())
    }

    fn validate_attachments(&self) -> Result<(), ValidationError> {
        for (index, skin) in self.skins.iter().enumerate() {
            if skin.joints.is_empty()
                || skin.joints.len() != skin.inverse_bind_matrices.len()
                || !skin
                    .inverse_bind_matrices
                    .iter()
                    .all(|matrix| matrix.is_finite() && matrix.is_affine())
            {
                return Err(ValidationError::InvalidSkin(index));
            }
            if let Some(skeleton) = skin.skeleton {
                check_id("node", skeleton.0, self.nodes.len())?;
            }
            let mut joints = HashSet::with_capacity(skin.joints.len());
            for &joint in &skin.joints {
                check_id("node", joint.0, self.nodes.len())?;
                if !joints.insert(joint) {
                    return Err(ValidationError::InvalidSkin(index));
                }
            }
        }
        for (index, camera) in self.cameras.iter().enumerate() {
            if !camera.is_valid() {
                return Err(ValidationError::InvalidCamera(index));
            }
        }
        for (index, light) in self.lights.iter().enumerate() {
            if !light.is_valid() {
                return Err(ValidationError::InvalidLight(index));
            }
        }
        Ok(())
    }

    fn validate_animations(&self) -> Result<(), ValidationError> {
        for (index, clip) in self.animations.iter().enumerate() {
            if !clip.duration.is_finite() || clip.duration < 0.0 {
                return Err(ValidationError::InvalidAnimation(index));
            }
            let mut targets = HashSet::new();
            let mut rotations = HashSet::new();
            let mut grouped_morphs = HashSet::new();
            let mut sparse_morphs = HashSet::new();
            for channel in &clip.channels {
                let unique = match &channel.target {
                    AnimationTarget::NodeRotation(node)
                    | AnimationTarget::NodeEulerRotation { node, .. } => rotations.insert(node),
                    AnimationTarget::MeshInstanceMorphWeights(instance) => {
                        !sparse_morphs.contains(instance) && grouped_morphs.insert(instance)
                    }
                    AnimationTarget::SparseMorphWeight { instance, .. } => {
                        sparse_morphs.insert(instance);
                        !grouped_morphs.contains(instance) && targets.insert(&channel.target)
                    }
                    _ => targets.insert(&channel.target),
                };
                if !unique || !self.valid_channel(channel, clip.duration)? {
                    return Err(ValidationError::InvalidAnimation(index));
                }
            }
        }
        Ok(())
    }

    fn valid_channel(
        &self,
        channel: &AnimationChannel,
        duration: f64,
    ) -> Result<bool, ValidationError> {
        if channel.interpolation == AnimationInterpolation::Slerp
            && !matches!(channel.values, AnimationValues::Quat(_))
        {
            return Ok(false);
        }
        let keys = &channel.timestamps;
        let cubic = matches!(
            channel.interpolation,
            AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
        );
        let stride = if cubic { 3 } else { 1 };
        if keys.is_empty()
            || keys
                .iter()
                .any(|&time| !time.is_finite() || !(0.0..=duration).contains(&time))
            || keys.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Ok(false);
        }
        let Some(samples) = keys.len().checked_mul(stride) else {
            return Ok(false);
        };
        let valid = match &channel.values {
            AnimationValues::Scalar(v) => v.len() == samples && v.iter().all(|x| x.is_finite()),
            AnimationValues::Vec2(v) => finite_samples(v, samples),
            AnimationValues::Vec3(v) => finite_samples(v, samples),
            AnimationValues::Vec4(v) => finite_samples(v, samples),
            AnimationValues::Quat(v) => {
                finite_samples(v, samples)
                    && v.iter()
                        .skip(usize::from(cubic))
                        .step_by(stride)
                        .all(|&q| Quat::from(q).is_admissible_rotation())
            }
            AnimationValues::MorphWeights {
                target_count,
                values,
            } => {
                *target_count != 0
                    && samples.checked_mul(*target_count) == Some(values.len())
                    && values.iter().all(|weight| weight.is_finite())
            }
        };
        let compatible = match &channel.target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeScale(node)
            | AnimationTarget::NodeEulerRotation { node, .. } => {
                check_id("node", node.0, self.nodes.len())?;
                matches!(self[*node].transform, AuthoredTransform::Trs { .. })
                    && matches!(channel.values, AnimationValues::Vec3(_))
            }
            AnimationTarget::NodeRotation(node) => {
                check_id("node", node.0, self.nodes.len())?;
                matches!(self[*node].transform, AuthoredTransform::Trs { .. })
                    && matches!(channel.values, AnimationValues::Quat(_))
            }
            AnimationTarget::MeshInstanceMorphWeights(instance) => {
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                let mesh = self[*instance].mesh;
                matches!(channel.values, AnimationValues::MorphWeights { target_count, .. } if target_count == self[mesh].morph_targets.len())
            }
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index,
            } => {
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                let mesh = self[*instance].mesh;
                matches!(channel.values, AnimationValues::Scalar(_))
                    && (*target_index as usize) < self[mesh].morph_targets.len()
            }
            AnimationTarget::Pointer(pointer) => !pointer.is_empty(),
        };
        Ok(valid && compatible)
    }
}

fn valid_morph_weights(weights: &[f32], count: usize) -> bool {
    weights.len() == count && weights.iter().all(|weight| weight.is_finite())
}

fn validate_morph_delta(delta: &MorphDelta, vertices: usize) -> Result<(), ValidationError> {
    let values = match delta {
        MorphDelta::Dense(values) if values.len() == vertices => values,
        MorphDelta::Sparse { indices, values }
            if indices.len() == values.len()
                && indices.windows(2).all(|pair| pair[0] < pair[1])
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
        values.iter().flatten().all(|value| value.is_finite()),
    )
}

fn finite_samples<const N: usize>(samples: &[[f32; N]], expected: usize) -> bool {
    samples.len() == expected && samples.iter().flatten().all(|value| value.is_finite())
}

fn validate_vectors<const N: usize>(
    primitive: &Primitive,
    name: &'static str,
    attribute: &TypedAttribute<[f32; N]>,
) -> Result<(), ValidationError> {
    check_len(
        name,
        primitive.domain_len(attribute.domain),
        attribute.values.len(),
    )?;
    check_finite(
        name,
        attribute
            .values
            .iter()
            .flatten()
            .all(|value| value.is_finite()),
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

fn check_finite(name: &'static str, finite: bool) -> Result<(), ValidationError> {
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
