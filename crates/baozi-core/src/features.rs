use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{
    AnimationClipId, AnimationInterpolation, AnimationTarget, AttributeDomain, CameraId, ImageData,
    ImageId, LightId, Material, MaterialId, MaterialVariantId, MeshId, MeshInstanceId, MetadataMap,
    NodeId, Positions, Primitive, SamplerId, Scene, ShadingModel, SkinId, TextureId, TextureRole,
    TextureTransform, TopologyKind,
};

/// An optional scene property that a consumer can explicitly allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "snake_case")
)]
#[non_exhaustive]
pub enum SceneFeature {
    /// Double-precision position storage.
    PositionsF64,
    /// Any topology other than independent triangles, including strips and fans.
    NonTriangleTopology,
    /// Normals in a corner or face domain.
    NonVertexNormals,
    /// Tangents or explicit bitangents in a corner or face domain.
    NonVertexTangents,
    /// Color channels in a corner or face domain.
    NonVertexColors,
    /// Texture coordinate channels in a corner or face domain.
    NonVertexTexcoords,
    /// Two or more texture coordinate channels on the same primitive.
    MultipleTexcoordSets,
    /// Geometry color channels, including those also flagged as non-vertex.
    VertexColors,
    /// Additional named geometry attributes.
    CustomAttributes,
    /// Morph definitions, primitive payloads, or instance weight overrides.
    MorphTargets,
    /// Skin definitions, primitive influence rows, or instance skin assignments.
    Skinning,
    /// Explicit instance transform lists, including empty and single-entry lists.
    GpuInstancing,
    /// Camera definitions or node placements.
    Cameras,
    /// Light definitions or node placements.
    Lights,
    /// Material variant definitions or primitive material overrides.
    MaterialVariants,
    /// Specular-glossiness shading, factors, or dedicated texture roles.
    PbrSpecularGlossiness,
    /// Legacy Phong shading, factor groups, or dedicated ambient and shininess maps.
    LegacyMaterial,
    /// Unlit shading that uses no scene lighting.
    Unlit,
    /// Nonzero emission, nondefault emissive strength, or an emissive map.
    Emissive,
    /// A surface index of refraction or legacy optical density.
    Ior,
    /// Chromatic dispersion strength (`KHR_materials_dispersion`).
    Dispersion,
    /// Standalone specular factors or a specular texture role.
    Specular,
    /// Clearcoat factors or maps.
    Clearcoat,
    /// Transmission factors or a transmission map.
    Transmission,
    /// Lambertian diffuse transmission factors or maps.
    DiffuseTransmission,
    /// Volume factors or a thickness map.
    Volume,
    /// Sheen factors or maps.
    Sheen,
    /// Anisotropy factors or an anisotropy map.
    Anisotropy,
    /// Iridescence factors or maps.
    Iridescence,
    /// Toon shading, factors, or dedicated texture roles.
    Toon,
    /// Authored texture transforms that differ from the identity fields.
    TextureTransforms,
    /// Images stored as external references, not embedded images with a provenance URI.
    ExternalImages,
    /// Images stored as encoded bytes.
    EncodedImages,
    /// Images stored as decoded pixels.
    RawImages,
    /// Channels targeting node transforms.
    NodeAnimations,
    /// Channels targeting all or individual morph weights.
    MorphAnimations,
    /// Channels targeting a property by pointer.
    PointerAnimations,
    /// Channels using [`AnimationInterpolation::CubicSpline`], distinct from Bézier.
    CubicSplineAnimations,
    /// Nonempty metadata maps, including those on nested mesh data.
    Metadata,
    /// Nodes with authored visibility set to false.
    NodeVisibility,
}

/// The arena entity owning a feature occurrence.
///
/// Data without an arena ID is attributed to its owner, so primitive and morph-target
/// data use the mesh ID and animation channels use the clip ID. Ordering follows
/// the variant order below and then ascending ID within each arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(tag = "kind", content = "id", rename_all = "snake_case")
)]
#[non_exhaustive]
pub enum FeatureEntity {
    /// The scene itself.
    Scene,
    /// A node, including any camera or light placements it owns.
    Node(NodeId),
    /// A logical mesh and its primitives and morph targets.
    Mesh(MeshId),
    /// A mesh instance.
    MeshInstance(MeshInstanceId),
    /// A material and its texture bindings.
    Material(MaterialId),
    /// A skin definition.
    Skin(SkinId),
    /// An image.
    Image(ImageId),
    /// An animation clip and its channels.
    AnimationClip(AnimationClipId),
    /// A camera definition, which may have zero or multiple placements.
    Camera(CameraId),
    /// A light definition, which may have zero or multiple placements.
    Light(LightId),
    /// A material variant definition, whether or not a primitive uses it.
    MaterialVariant(MaterialVariantId),
    /// A texture sampler definition.
    Sampler(SamplerId),
    /// A texture definition.
    Texture(TextureId),
}

impl fmt::Display for FeatureEntity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, index) = match *self {
            Self::Scene => return formatter.write_str("scene"),
            Self::Node(id) => ("node", id.0),
            Self::Mesh(id) => ("mesh", id.0),
            Self::MeshInstance(id) => ("mesh_instance", id.0),
            Self::Material(id) => ("material", id.0),
            Self::Skin(id) => ("skin", id.0),
            Self::Image(id) => ("image", id.0),
            Self::AnimationClip(id) => ("animation_clip", id.0),
            Self::Camera(id) => ("camera", id.0),
            Self::Light(id) => ("light", id.0),
            Self::MaterialVariant(id) => ("material_variant", id.0),
            Self::Sampler(id) => ("sampler", id.0),
            Self::Texture(id) => ("texture", id.0),
        };
        write!(formatter, "{kind}#{index}")
    }
}

/// A read-only snapshot of the audited features present in a scene.
///
/// With `serde`, it serializes as a map from snake_case feature names to entity
/// lists. Entities serialize as objects with a `kind` and, for arenas, a numeric `id`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize), serde(transparent))]
pub struct SceneFeatureReport {
    features: BTreeMap<SceneFeature, Vec<FeatureEntity>>,
}

impl SceneFeatureReport {
    /// Iterates over present features in enum order and their sorted, unique entities.
    pub fn iter(&self) -> impl Iterator<Item = (SceneFeature, &[FeatureEntity])> {
        self.features
            .iter()
            .map(|(&feature, entities)| (feature, entities.as_slice()))
    }

    /// Returns the sorted, unique entities for a feature, or an empty slice if absent.
    pub fn entities(&self, feature: SceneFeature) -> &[FeatureEntity] {
        self.features.get(&feature).map_or(&[], Vec::as_slice)
    }

    /// Returns whether the scene has none of the audited features.
    pub fn is_empty(&self) -> bool {
        self.features.is_empty()
    }

    fn record(&mut self, feature: SceneFeature, entity: FeatureEntity) {
        let entities = self.features.entry(feature).or_default();
        if entities.last() != Some(&entity) {
            debug_assert!(entities.last().is_none_or(|last| *last < entity));
            entities.push(entity);
        }
    }

    fn record_present<const N: usize>(
        &mut self,
        entity: FeatureEntity,
        features: [(SceneFeature, bool); N],
    ) {
        for (feature, present) in features {
            if present {
                self.record(feature, entity);
            }
        }
    }

    fn record_metadata(&mut self, entity: FeatureEntity, metadata: &MetadataMap) {
        if !metadata.is_empty() {
            self.record(SceneFeature::Metadata, entity);
        }
    }

    fn record_definition(
        &mut self,
        feature: SceneFeature,
        entity: FeatureEntity,
        metadata: &MetadataMap,
    ) {
        self.record(feature, entity);
        self.record_metadata(entity, metadata);
    }
}

/// A whitelist of optional features understood by a consumer.
///
/// Every audited feature not explicitly allowed is unsupported. This does not
/// validate the scene or check properties outside [`SceneFeature`], such as custom
/// shading models, image codecs, UV component counts, or animation extrapolation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneCapabilities {
    allowed: BTreeSet<SceneFeature>,
}

impl SceneCapabilities {
    /// Creates an empty whitelist.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one allowed feature.
    pub fn with(mut self, feature: SceneFeature) -> Self {
        self.allowed.insert(feature);
        self
    }

    /// Adds all supplied features. Repeating a feature has no effect.
    pub fn with_all(mut self, features: impl IntoIterator<Item = SceneFeature>) -> Self {
        self.allowed.extend(features);
        self
    }

    /// Returns whether the feature is explicitly allowed.
    pub fn supports(&self, feature: SceneFeature) -> bool {
        self.allowed.contains(&feature)
    }

    /// Whitelist for self-contained static metallic-roughness assets.
    ///
    /// Allows only emission, encoded images, and raw images among audited
    /// features. External images, non-vertex domains, additional UV sets, advanced
    /// material lobes, unlit shading, and scene attachments need explicit opt-in.
    pub fn basic_pbr_static() -> Self {
        use SceneFeature::{Emissive, EncodedImages, RawImages};
        Self::new().with_all([Emissive, EncodedImages, RawImages])
    }

    /// Extends [`Self::basic_pbr_static`] with skinning and node animation only.
    ///
    /// Morph targets, morph and pointer animation, cubic splines, and GPU
    /// instancing remain unsupported unless explicitly allowed.
    pub fn realtime_skinned_pbr() -> Self {
        use SceneFeature::{NodeAnimations, Skinning};
        Self::basic_pbr_static().with_all([Skinning, NodeAnimations])
    }
}

/// One present feature that a capability whitelist does not allow.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct UnsupportedFeatureUsage {
    /// The feature not allowed by the whitelist.
    pub feature: SceneFeature,
    /// All sorted, unique owning entities for this feature.
    pub entities: Vec<FeatureEntity>,
}

impl Scene {
    /// Audits all stored entities, even definitions with no live references.
    ///
    /// This does not validate references, follow source files, or read metadata
    /// values. An authored metadata key counts regardless of its value.
    pub fn inspect_features(&self) -> SceneFeatureReport {
        use SceneFeature::*;

        let mut report = SceneFeatureReport::default();
        report.record_metadata(FeatureEntity::Scene, &self.metadata);
        for (id, node) in self.nodes_iter() {
            let entity = FeatureEntity::Node(id);
            report.record_present(
                entity,
                [
                    (NodeVisibility, !node.visible),
                    (Cameras, !node.cameras.is_empty()),
                    (Lights, !node.lights.is_empty()),
                ],
            );
            report.record_metadata(entity, &node.metadata);
        }
        for (id, mesh) in self.meshes_iter() {
            let entity = FeatureEntity::Mesh(id);
            let morphs = !mesh.morph_targets.is_empty() || !mesh.default_morph_weights.is_empty();
            let metadata = !mesh.metadata.is_empty()
                || mesh
                    .morph_targets
                    .iter()
                    .any(|target| !target.metadata.is_empty());
            report.record_present(entity, [(MorphTargets, morphs), (Metadata, metadata)]);
            for primitive in &mesh.primitives {
                inspect_primitive(primitive, entity, &mut report);
            }
        }
        for (id, instance) in self.mesh_instances_iter() {
            let entity = FeatureEntity::MeshInstance(id);
            report.record_present(
                entity,
                [
                    (MorphTargets, instance.morph_weights.is_some()),
                    (Skinning, instance.skin.is_some()),
                    (GpuInstancing, instance.instance_transforms.is_some()),
                ],
            );
            report.record_metadata(entity, &instance.metadata);
        }
        for (id, material) in self.materials_iter() {
            inspect_material(material, FeatureEntity::Material(id), &mut report);
        }
        for (id, skin) in self.skins_iter() {
            report.record_definition(Skinning, FeatureEntity::Skin(id), &skin.metadata);
        }
        for (id, image) in self.images_iter() {
            let feature = match image.data {
                ImageData::External { .. } => ExternalImages,
                ImageData::Encoded { .. } => EncodedImages,
                ImageData::Pixels { .. } => RawImages,
            };
            report.record_definition(feature, FeatureEntity::Image(id), &image.metadata);
        }
        for (id, clip) in self.animations_iter() {
            let entity = FeatureEntity::AnimationClip(id);
            report.record_metadata(entity, &clip.metadata);
            for marker in &clip.markers {
                report.record_metadata(entity, &marker.metadata);
            }
            for channel in &clip.channels {
                let feature = match channel.target {
                    AnimationTarget::NodeTranslation(_)
                    | AnimationTarget::NodeRotation(_)
                    | AnimationTarget::NodeScale(_)
                    | AnimationTarget::NodeEulerRotation { .. } => NodeAnimations,
                    AnimationTarget::MeshInstanceMorphWeights(_)
                    | AnimationTarget::SparseMorphWeight { .. } => MorphAnimations,
                    AnimationTarget::Pointer(_) => PointerAnimations,
                };
                report.record(feature, entity);
                if channel.interpolation == AnimationInterpolation::CubicSpline {
                    report.record(CubicSplineAnimations, entity);
                }
            }
        }
        for (id, camera) in self.cameras_iter() {
            report.record_definition(Cameras, FeatureEntity::Camera(id), &camera.metadata);
        }
        for (id, light) in self.lights_iter() {
            report.record_definition(Lights, FeatureEntity::Light(id), &light.metadata);
        }
        for (id, variant) in self.material_variants_iter() {
            report.record_definition(
                MaterialVariants,
                FeatureEntity::MaterialVariant(id),
                &variant.metadata,
            );
        }
        for (id, sampler) in self.samplers_iter() {
            report.record_metadata(FeatureEntity::Sampler(id), &sampler.metadata);
        }
        for (id, texture) in self.textures_iter() {
            report.record_metadata(FeatureEntity::Texture(id), &texture.metadata);
        }
        report
    }

    /// Reports every present feature not allowed by `caps`, in feature order.
    pub fn check_capabilities(&self, caps: &SceneCapabilities) -> Vec<UnsupportedFeatureUsage> {
        self.inspect_features()
            .features
            .into_iter()
            .filter(|(feature, _)| !caps.supports(*feature))
            .map(|(feature, entities)| UnsupportedFeatureUsage { feature, entities })
            .collect()
    }
}

fn inspect_primitive(
    primitive: &Primitive,
    entity: FeatureEntity,
    report: &mut SceneFeatureReport,
) {
    use SceneFeature::*;

    let non_vertex = |domain| domain != AttributeDomain::Vertex;
    let f64_positions = matches!(primitive.positions, Positions::F64(_));
    let non_triangle = primitive.topology != TopologyKind::Triangles;
    let mut normals = primitive.normals.iter().map(|attribute| attribute.domain);
    let tangents = primitive.tangents.iter().map(|attribute| attribute.domain);
    let bitangents = primitive
        .bitangents
        .iter()
        .map(|attribute| attribute.domain);
    let mut colors = primitive.colors.iter().map(|channel| channel.domain);
    let mut texcoords = primitive.texcoords.iter().map(|channel| channel.domain);
    report.record_present(
        entity,
        [
            (PositionsF64, f64_positions),
            (NonTriangleTopology, non_triangle),
            (NonVertexNormals, normals.any(non_vertex)),
            (
                NonVertexTangents,
                tangents.chain(bitangents).any(non_vertex),
            ),
            (NonVertexColors, colors.any(non_vertex)),
            (NonVertexTexcoords, texcoords.any(non_vertex)),
            (MultipleTexcoordSets, primitive.texcoords.len() > 1),
            (VertexColors, !primitive.colors.is_empty()),
            (CustomAttributes, !primitive.custom_attributes.is_empty()),
            (MorphTargets, !primitive.morph_deltas.is_empty()),
            (Skinning, primitive.influences.is_some()),
            (MaterialVariants, !primitive.material_variants.is_empty()),
        ],
    );
    report.record_metadata(entity, &primitive.metadata);
}

fn inspect_material(material: &Material, entity: FeatureEntity, report: &mut SceneFeatureReport) {
    use SceneFeature::*;

    let specular_glossiness = material.pbr_specular_glossiness.is_some()
        || material.shading_model == ShadingModel::PbrSpecularGlossiness;
    let legacy = material.legacy.is_some() || material.shading_model == ShadingModel::LegacyPhong;
    let emissive = material.emissive != [0.0; 3]
        || material.emissive_strength != 1.0
        || material
            .legacy
            .is_some_and(|legacy| legacy.emissive != [0.0; 3]);
    let ior = material
        .ior
        .or_else(|| material.legacy.and_then(|legacy| legacy.optical_density));
    let toon = material.toon.is_some() || material.shading_model == ShadingModel::Toon;
    report.record_present(
        entity,
        [
            (PbrSpecularGlossiness, specular_glossiness),
            (LegacyMaterial, legacy),
            (Unlit, material.shading_model == ShadingModel::Unlit),
            (Emissive, emissive),
            (Ior, ior.is_some()),
            (Dispersion, material.dispersion.is_some()),
            (Specular, material.specular.is_some()),
            (Clearcoat, material.clearcoat.is_some()),
            (Transmission, material.transmission.is_some()),
            (DiffuseTransmission, material.diffuse_transmission.is_some()),
            (Volume, material.volume.is_some()),
            (Sheen, material.sheen.is_some()),
            (Anisotropy, material.anisotropy.is_some()),
            (Iridescence, material.iridescence.is_some()),
            (Toon, toon),
        ],
    );
    report.record_metadata(entity, &material.metadata);
    for binding in &material.bindings {
        if binding.transform != TextureTransform::IDENTITY {
            report.record(TextureTransforms, entity);
        }
        if let Some(feature) = texture_role_feature(binding.role) {
            report.record(feature, entity);
        }
    }
}

fn texture_role_feature(role: TextureRole) -> Option<SceneFeature> {
    use SceneFeature as Feature;
    use TextureRole::*;

    Some(match role {
        SpecularGlossiness | Glossiness => Feature::PbrSpecularGlossiness,
        Ambient | Shininess => Feature::LegacyMaterial,
        Emissive => Feature::Emissive,
        Specular | SpecularFactor | SpecularColor => Feature::Specular,
        Clearcoat | ClearcoatRoughness | ClearcoatNormal => Feature::Clearcoat,
        Transmission => Feature::Transmission,
        DiffuseTransmission | DiffuseTransmissionColor => Feature::DiffuseTransmission,
        Thickness => Feature::Volume,
        SheenColor | SheenRoughness => Feature::Sheen,
        Anisotropy => Feature::Anisotropy,
        Iridescence | IridescenceThickness => Feature::Iridescence,
        ShadeColor | ShadingShift | Matcap | Rim | OutlineWidth | UvAnimationMask => Feature::Toon,
        BaseColor | Diffuse | Metallic | Roughness | MetallicRoughness | Normal | Occlusion
        | Opacity | Displacement | Height => return None,
    })
}
