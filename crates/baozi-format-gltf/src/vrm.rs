//! VRM 1.0 avatar settings and their references into the imported glTF scene.
//!
//! Available with the `vrm` feature.

mod constraints;
mod raw;
mod types;
mod value;

pub use constraints::{VrmAimAxis, VrmConstraintKind, VrmNodeConstraint, VrmRollAxis};
pub use types::*;
pub(crate) use value::{FiniteF32, read_payload};

use std::{collections::BTreeMap, mem::size_of};

use constraints::DecodedConstraint;
use raw::{RawAvatar, RawSpringBone};

use crate::{
    budget::DecodeBudget,
    schema::{Document, item},
};
use baozi_core::{ImageId, MaterialId, MetadataMap, MetadataValue, NodeId, Scene};
use baozi_import::{ImportContext, ImportError, ImportMode};
use serde::{Deserialize, Serialize, Serializer};

const AVATAR_EXTENSION: &str = "VRMC_vrm";
const SPRING_EXTENSION: &str = "VRMC_springBone";

/// Typed access to VRM 1.0 metadata from an imported scene.
///
/// `Scene::metadata["vrm"]` stores the source `VRMC_vrm` and `VRMC_springBone` payloads
/// under `avatar` and `springBone`, with selected nodes' `VRMC_node_constraint`
/// payloads under `nodeConstraints`. Use [`Self::node_id`], [`Self::material_id`], and
/// [`Self::image_id`] to resolve source indices to scene IDs. Built-in post-processing
/// passes maintain these maps when they compact the corresponding arenas. Custom scene
/// editors that change arena IDs must update the maps to keep the resolutions current.
/// Unknown properties, extras, and nested extensions remain in the metadata map.
/// The importer-owned `projection` entry holds source-to-scene ID maps for the
/// referenced nodes, materials, and thumbnail images that survived selection.
/// References with omitted maps remain unresolved.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VrmMetadata {
    /// Avatar settings from the root `VRMC_vrm` extension, if present.
    pub avatar: Option<VrmAvatar>,
    /// Spring chains and colliders from the root `VRMC_springBone` extension, if present.
    pub spring_bone: Option<VrmSpringBone>,
    /// Node constraints keyed by the source index of the constrained node.
    pub node_constraints: BTreeMap<u32, VrmNodeConstraint>,
    projection: Projection,
}

/// The avatar profile within a VRM 1.0 asset.
///
/// Strict import requires [`Self::meta`] and [`Self::humanoid`].
/// See the [`VRMC_vrm` schema](https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_vrm-1.0/schema/VRMC_vrm.schema.json).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VrmAvatar {
    /// Authored extension version. The importer accepts `"1.0"`.
    pub spec_version: String,
    /// Avatar attribution and usage terms.
    pub meta: Option<VrmMeta>,
    /// Mapping from humanoid bone names to source nodes.
    pub humanoid: Option<VrmHumanoid>,
    /// Mesh visibility settings for first- and third-person views.
    pub first_person: Option<VrmFirstPerson>,
    /// Gaze settings for driving eye bones or expressions.
    pub look_at: Option<VrmLookAt>,
    /// Preset and custom expression bindings.
    pub expressions: Option<VrmExpressions>,
}

impl VrmMetadata {
    /// Reads VRM settings from the scene. Returns `None` for missing or invalid
    /// metadata, including unsupported spec versions, invalid SpringBone collider
    /// shapes or links, cyclic node constraints, and out-of-range projected IDs. Reuse the result for
    /// bone and material queries until the scene's arena IDs change, then read
    /// it again.
    ///
    /// ```
    /// # use baozi_core::Scene;
    /// use baozi_format_gltf::VrmMetadata;
    /// # fn inspect(scene: &Scene) {
    /// if let Some(vrm) = VrmMetadata::from_scene(scene) {
    ///     let hips = vrm.human_bone("hips");
    ///     let head = vrm.human_bone("head");
    /// }
    /// # }
    /// ```
    ///
    /// Decoding the projection directly from JSON fails to compile.
    ///
    /// ```compile_fail
    /// use baozi_format_gltf::VrmMetadata;
    ///
    /// let _ = serde_json::from_str::<VrmMetadata>(r#"{"avatar":{"specVersion":"1.0"}}"#);
    /// ```
    pub fn from_scene(scene: &Scene) -> Option<Self> {
        let value = scene.metadata.get("vrm")?;
        let json = serde_json::to_vec(&JsonMetadata(value)).ok()?;
        let raw: RawMetadata = serde_json::from_slice(&json).ok()?;
        let metadata = raw.project();
        if let Some(avatar) = &metadata.avatar {
            check_spec_version(AVATAR_EXTENSION, &avatar.spec_version).ok()?;
        }
        if let Some(spring_bone) = &metadata.spring_bone {
            check_spec_version(SPRING_EXTENSION, &spring_bone.spec_version).ok()?;
            spring_bone.validate_links(|| Ok(())).ok()?;
        }
        let projection = &metadata.projection;
        for (ids, arena_len) in [
            (&projection.nodes, scene.nodes.len()),
            (&projection.materials, scene.materials.len()),
            (&projection.images, scene.images.len()),
        ] {
            if ids.values().any(|&id| id as usize >= arena_len) {
                return None;
            }
        }
        let constraints = &metadata.node_constraints;
        constraints::validate_dependencies(
            constraints.keys().copied(),
            |target| {
                constraints
                    .get(&target)
                    .map(|constraint| constraint.source.0)
            },
            || Ok(()),
        )
        .ok()?;
        (metadata.avatar.is_some()
            || metadata.spring_bone.is_some()
            || !metadata.node_constraints.is_empty())
        .then_some(metadata)
    }

    /// Resolves a VRM node reference. Nodes that were not referenced or selected
    /// have no mapping.
    pub fn node_id(&self, source: VrmSourceNodeIndex) -> Option<NodeId> {
        self.projection.nodes.get(&source.0).copied().map(NodeId)
    }

    /// Resolves an expression's material reference. Materials that were not
    /// referenced or selected have no mapping.
    pub fn material_id(&self, source: VrmSourceMaterialIndex) -> Option<MaterialId> {
        self.projection
            .materials
            .get(&source.0)
            .copied()
            .map(MaterialId)
    }

    /// Resolves the source thumbnail reference when its image was retained.
    pub fn image_id(&self, source: VrmSourceImageIndex) -> Option<ImageId> {
        self.projection.images.get(&source.0).copied().map(ImageId)
    }

    /// Looks up a humanoid bone by its VRM name, such as `"hips"` or `"leftHand"`.
    pub fn human_bone(&self, name: &str) -> Option<NodeId> {
        let bone = self
            .avatar
            .as_ref()?
            .humanoid
            .as_ref()?
            .human_bones
            .get(name)?;
        self.node_id(bone.node)
    }
}

impl VrmAvatar {
    fn expressions(&self) -> impl Iterator<Item = &VrmExpression> {
        self.expressions.iter().flat_map(|expressions| {
            expressions
                .preset
                .values()
                .chain(expressions.custom.values())
        })
    }

    fn nodes(&self) -> impl Iterator<Item = VrmSourceNodeIndex> + '_ {
        let bones = self
            .humanoid
            .iter()
            .flat_map(|humanoid| humanoid.human_bones.values().map(|bone| bone.node));
        let annotations = self
            .first_person
            .iter()
            .flat_map(|first_person| first_person.mesh_annotations.iter().map(|entry| entry.node));
        let morphs = self
            .expressions()
            .flat_map(|expression| expression.morph_target_binds.iter().map(|bind| bind.node));
        bones.chain(annotations).chain(morphs)
    }

    fn materials(&self) -> impl Iterator<Item = VrmSourceMaterialIndex> + '_ {
        self.expressions().flat_map(|expression| {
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
}

#[derive(Deserialize)]
#[serde(rename = "VrmMetadata", rename_all = "camelCase")]
struct RawMetadata {
    avatar: Option<RawAvatar>,
    spring_bone: Option<RawSpringBone>,
    #[serde(default)]
    node_constraints: BTreeMap<u32, DecodedConstraint>,
    #[serde(default)]
    projection: Projection,
}

impl RawMetadata {
    fn project(self) -> VrmMetadata {
        VrmMetadata {
            avatar: self.avatar.map(RawAvatar::project),
            spring_bone: self.spring_bone.map(RawSpringBone::project),
            node_constraints: self
                .node_constraints
                .into_iter()
                .map(|(node, constraint)| (node, constraint.0))
                .collect(),
            projection: self.projection,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
struct Projection {
    nodes: BTreeMap<u32, u32>,
    materials: BTreeMap<u32, u32>,
    images: BTreeMap<u32, u32>,
}

pub(crate) fn read_metadata(
    doc: &Document,
    node_map: &[Option<NodeId>],
    material_map: &[Option<MaterialId>],
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Option<usize>, ImportError> {
    let extensions = doc.extensions.as_ref();
    let registry = &doc.registered_extensions;
    let avatar = read_payload::<RawAvatar>(extensions, AVATAR_EXTENSION, registry, budget, ctx)?
        .map(|(avatar, metadata)| (avatar.project(), metadata));
    let spring_bone =
        read_payload::<RawSpringBone>(extensions, SPRING_EXTENSION, registry, budget, ctx)?
            .map(|(spring_bone, metadata)| (spring_bone.project(), metadata));
    let constraints = constraints::Constraints::read(doc, node_map, budget, ctx)?;
    if avatar.is_none() && spring_bone.is_none() && constraints.is_empty() {
        return Ok(None);
    }
    ctx.check_cancelled()?;
    let mut thumbnail = None;
    if let Some((avatar, _)) = &avatar {
        check_spec_version(AVATAR_EXTENSION, &avatar.spec_version)?;
        if ctx.mode() == ImportMode::Strict && (avatar.meta.is_none() || avatar.humanoid.is_none())
        {
            return Err(ImportError::invalid_data(
                "VRMC_vrm requires meta and humanoid",
            ));
        }
        check_expression_binds(doc, avatar, ctx)?;
        if let Some(image) = avatar.meta.as_ref().and_then(|meta| meta.thumbnail_image) {
            let index = image.0 as usize;
            item(&doc.images, index, "VRM thumbnail image")?;
            thumbnail = Some(index);
        }
    }
    if let Some((spring_bone, _)) = &spring_bone {
        check_spec_version(SPRING_EXTENSION, &spring_bone.spec_version)?;
        spring_bone.validate_links(|| ctx.check_cancelled())?;
    }

    let required = |name: &'static str| {
        doc.extensions_required
            .iter()
            .flatten()
            .any(|extension| extension == name)
            .then_some(name)
    };
    let avatar_requirement = required(AVATAR_EXTENSION);
    let spring_requirement = required(SPRING_EXTENSION);
    let constraint_requirement = required(constraints::NAME);
    let nodes = avatar
        .iter()
        .flat_map(|(avatar, _)| avatar.nodes())
        .map(|source| (source.0, avatar_requirement))
        .chain(
            spring_bone
                .iter()
                .flat_map(|(spring, _)| spring.nodes())
                .map(|source| (source.0, spring_requirement)),
        )
        .chain(
            constraints
                .references()
                .map(|source| (source, constraint_requirement)),
        );
    let materials = avatar
        .iter()
        .flat_map(|(avatar, _)| avatar.materials())
        .map(|source| (source.0, avatar_requirement));
    let projection = MetadataMap::from([
        (
            "nodes".into(),
            project(nodes, node_map, "VRM node", |id| id.0, budget, ctx)?,
        ),
        (
            "materials".into(),
            project(
                materials,
                material_map,
                "VRM material",
                |id| id.0,
                budget,
                ctx,
            )?,
        ),
    ]);

    let mut metadata = MetadataMap::new();
    if let Some((_, value)) = avatar {
        metadata.insert("avatar".into(), value);
    }
    if let Some((_, value)) = spring_bone {
        metadata.insert("springBone".into(), value);
    }
    if !constraints.is_empty() {
        metadata.insert(
            "nodeConstraints".into(),
            MetadataValue::Map(constraints.into_metadata()),
        );
    }
    metadata.insert("projection".into(), MetadataValue::Map(projection));
    scene
        .metadata
        .insert("vrm".into(), MetadataValue::Map(metadata));
    Ok(thumbnail)
}

pub(crate) fn project_thumbnail_image(
    scene: &mut Scene,
    source: usize,
    index: usize,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    let Some(MetadataValue::Map(vrm)) = scene.metadata.get_mut("vrm") else {
        return Ok(());
    };
    let Some(MetadataValue::Map(projection)) = vrm.get_mut("projection") else {
        return Ok(());
    };
    let key = source.to_string();
    budget.charge_arrays(&[
        ("images".len() + key.len(), 1),
        (2, size_of::<(String, MetadataValue)>()),
    ])?;
    projection.insert(
        "images".into(),
        MetadataValue::Map(MetadataMap::from([(
            key,
            MetadataValue::Uint(index as u64),
        )])),
    );
    Ok(())
}

fn check_expression_binds(
    doc: &Document,
    avatar: &VrmAvatar,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    for binding in avatar
        .expressions()
        .flat_map(|expression| &expression.morph_target_binds)
    {
        ctx.check_cancelled()?;
        let source_node = item(&doc.nodes, binding.node.0 as usize, "VRM node")?;
        let mesh_index = source_node
            .mesh
            .ok_or_else(|| ImportError::invalid_data("VRM morph target node has no mesh"))?;
        let mesh = item(&doc.meshes, mesh_index, "VRM morph target mesh")?;
        if binding.index as usize >= mesh.morph_target_count() {
            return Err(ImportError::invalid_data(format!(
                "VRM morph target index {} is out of range for node {}",
                binding.index, binding.node.0
            )));
        }
    }
    Ok(())
}

pub(crate) fn check_spec_version(name: &str, version: &str) -> Result<(), ImportError> {
    if version != "1.0" {
        return Err(ImportError::invalid_data(format!(
            "{name}: unsupported specVersion {version:?}"
        )));
    }
    Ok(())
}

fn project<T: Copy>(
    sources: impl Iterator<Item = (u32, Option<&'static str>)>,
    map: &[Option<T>],
    kind: &'static str,
    to_index: impl Fn(T) -> u32,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<MetadataValue, ImportError> {
    let mut projected = MetadataMap::new();
    for (source, required) in sources {
        ctx.check_cancelled()?;
        let Some(id) = *item(map, source as usize, kind)? else {
            if let Some(extension) = required {
                return Err(ImportError::invalid_data(format!(
                    "required {extension} references {kind} {source} outside the selected scene"
                )));
            }
            continue;
        };
        if let std::collections::btree_map::Entry::Vacant(entry) =
            projected.entry(source.to_string())
        {
            budget.charge_arrays(&[
                (entry.key().len(), 1),
                (1, size_of::<(String, MetadataValue)>()),
            ])?;
            entry.insert(MetadataValue::Uint(u64::from(to_index(id))));
        }
    }
    Ok(MetadataValue::Map(projected))
}

struct JsonMetadata<'a>(&'a MetadataValue);

impl Serialize for JsonMetadata<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            MetadataValue::Null => serializer.serialize_none(),
            MetadataValue::Bool(value) => serializer.serialize_bool(*value),
            MetadataValue::Int(value) => serializer.serialize_i64(*value),
            MetadataValue::Uint(value) => serializer.serialize_u64(*value),
            MetadataValue::Float(value) if value.is_finite() => serializer.serialize_f64(*value),
            MetadataValue::Float(_) => Err(serde::ser::Error::custom(
                "VRM metadata numbers must be finite",
            )),
            MetadataValue::String(value) => serializer.serialize_str(value),
            MetadataValue::Bytes(value) => value.serialize(serializer),
            MetadataValue::Vec2(value) => value.serialize(serializer),
            MetadataValue::Vec3(value) => value.serialize(serializer),
            MetadataValue::Vec4(value) => value.serialize(serializer),
            MetadataValue::Mat4(value) => value.serialize(serializer),
            MetadataValue::Array(values) => serializer.collect_seq(values.iter().map(JsonMetadata)),
            MetadataValue::Map(values) => {
                serializer.collect_map(values.iter().map(|(key, value)| (key, JsonMetadata(value))))
            }
            _ => Err(serde::ser::Error::custom("unsupported VRM metadata value")),
        }
    }
}
