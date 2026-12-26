mod expressions;
mod spring;

use std::collections::{BTreeMap, HashMap};

use baozi_core::{MetadataValue, NodeId};
use baozi_import::{Diagnostic, ImportContext, ImportError, ImportMode};
use serde::{Deserialize, Deserializer, de};

use super::{
    VrmAvatar, VrmData, VrmFirstPerson, VrmHumanBone, VrmHumanoid, VrmLookAt, VrmLookAtKind,
    VrmLookAtRange, VrmMeshAnnotation, VrmMeshAnnotationKind, VrmMeta, VrmSpecVersion, avatar,
};
use crate::schema::{Document, id};
use expressions::{RawV0BlendShapeMaster, convert_expressions};
use spring::{RawV0SecondaryAnimation, convert_secondary_animation};

pub(crate) const NAME: &str = "VRM";

pub(super) fn has_v1_avatar(doc: &Document) -> bool {
    doc.extensions
        .as_ref()
        .is_some_and(|exts| exts.contains_key(avatar::NAME))
}

pub(super) fn sentinel_index<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<usize>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawInt {
        Int(i64),
        Float(f64),
    }
    let Some(value) = Option::<RawInt>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let int = match value {
        RawInt::Int(v) => v,
        RawInt::Float(v)
            if v.is_finite() && v.fract() == 0.0 && v >= -1.0 && v <= (i64::MAX as f64) =>
        {
            v as i64
        }
        RawInt::Float(v) => {
            return Err(de::Error::custom(format!(
                "expected an integer or -1 sentinel, got {v}"
            )));
        }
    };
    if int == -1 {
        Ok(None)
    } else if int >= 0 {
        usize::try_from(int)
            .map(Some)
            .map_err(|_| de::Error::custom("index out of usize range"))
    } else {
        Err(de::Error::custom(format!(
            "index must be nonnegative or -1, got {int}"
        )))
    }
}

pub(super) fn sentinel_index_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Option<usize>>, D::Error> {
    #[derive(Deserialize)]
    struct Item(#[serde(deserialize_with = "sentinel_index")] Option<usize>);
    let Some(items) = Option::<Vec<Item>>::deserialize(deserializer)? else {
        return Ok(Vec::new());
    };
    Ok(items.into_iter().map(|item| item.0).collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0Document {
    spec_version: Option<String>,
    meta: Option<RawV0Meta>,
    humanoid: Option<RawV0Humanoid>,
    first_person: Option<RawV0FirstPerson>,
    blend_shape_master: Option<RawV0BlendShapeMaster>,
    secondary_animation: Option<RawV0SecondaryAnimation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0Meta {
    title: Option<String>,
    version: Option<String>,
    author: Option<String>,
    contact_information: Option<String>,
    reference: Option<String>,
    #[serde(default, deserialize_with = "sentinel_index")]
    texture: Option<usize>,
    allowed_user_name: Option<String>,
    // Official VRM 0.x spec contains the "Ussage" typo; accept both spellings.
    violent_ussage_name: Option<String>,
    violent_usage_name: Option<String>,
    sexual_ussage_name: Option<String>,
    sexual_usage_name: Option<String>,
    commercial_ussage_name: Option<String>,
    commercial_usage_name: Option<String>,
    other_permission_url: Option<String>,
    license_name: Option<String>,
    other_license_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0Humanoid {
    human_bones: Option<Vec<RawV0HumanBone>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0HumanBone {
    bone: Option<String>,
    #[serde(default, deserialize_with = "sentinel_index")]
    node: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawVec3 {
    x: Option<f32>,
    y: Option<f32>,
    z: Option<f32>,
}

impl RawVec3 {
    pub(super) fn to_array(&self) -> Option<[f32; 3]> {
        let arr = [
            self.x.unwrap_or(0.0),
            self.y.unwrap_or(0.0),
            self.z.unwrap_or(0.0),
        ];
        arr.iter().all(|v| v.is_finite()).then_some(arr)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0FirstPerson {
    #[serde(default, deserialize_with = "sentinel_index")]
    first_person_bone: Option<usize>,
    first_person_bone_offset: Option<RawVec3>,
    mesh_annotations: Option<Vec<RawV0MeshAnnotation>>,
    look_at_type_name: Option<String>,
    look_at_horizontal_inner: Option<RawV0DegreeMap>,
    look_at_horizontal_outer: Option<RawV0DegreeMap>,
    look_at_vertical_down: Option<RawV0DegreeMap>,
    look_at_vertical_up: Option<RawV0DegreeMap>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0MeshAnnotation {
    #[serde(default, deserialize_with = "sentinel_index")]
    mesh: Option<usize>,
    first_person_flag: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawV0DegreeMap {
    x_range: Option<f32>,
    y_range: Option<f32>,
    curve: Option<Vec<f32>>,
}

pub(super) fn read(
    payload: &str,
    doc: &Document,
    ctx: &mut ImportContext<'_>,
) -> Result<(VrmData, Option<usize>), ImportError> {
    let raw: RawV0Document = serde_json::from_str(payload)
        .map_err(|error| ImportError::invalid_data(format!("VRM: {error}")))?;
    let spec_version = raw.spec_version.unwrap_or_else(|| "0.0".into());
    if !spec_version.starts_with("0.") {
        report_warning(
            ctx,
            format!("VRM: unsupported specVersion {spec_version:?}"),
        )?;
    }

    let mesh_nodes = build_mesh_node_map(doc);
    let material_names = build_material_name_map(doc);

    let (meta, thumbnail_source) = match raw.meta {
        Some(raw_meta) => convert_meta(raw_meta, doc, ctx)?,
        None => (None, None),
    };
    let humanoid = raw
        .humanoid
        .map(|h| convert_humanoid(h, doc, ctx))
        .transpose()?;
    let (first_person, look_at) = match raw.first_person {
        Some(fp) => convert_first_person(fp, doc, &mesh_nodes, ctx)?,
        None => (None, None),
    };
    let expressions = raw
        .blend_shape_master
        .map(|bsm| convert_expressions(bsm, doc, &mesh_nodes, &material_names, ctx))
        .transpose()?
        .filter(|e| !e.preset.is_empty() || !e.custom.is_empty());

    let mut avatar = VrmAvatar::new(spec_version.clone());
    avatar.meta = meta;
    avatar.humanoid = humanoid;
    avatar.first_person = first_person;
    avatar.look_at = look_at;
    avatar.expressions = expressions;

    let has_avatar = avatar.meta.is_some()
        || avatar.humanoid.is_some()
        || avatar.first_person.is_some()
        || avatar.look_at.is_some()
        || avatar.expressions.is_some();

    let mut data = VrmData::new(VrmSpecVersion::V0);
    data.avatar = has_avatar.then_some(avatar);
    data.spring_bone = raw
        .secondary_animation
        .map(|sa| convert_secondary_animation(sa, &spec_version, doc, ctx))
        .transpose()?
        .filter(|sb| {
            !sb.colliders.is_empty() || !sb.collider_groups.is_empty() || !sb.springs.is_empty()
        });

    Ok((data, thumbnail_source))
}

fn convert_meta(
    raw: RawV0Meta,
    doc: &Document,
    ctx: &mut ImportContext<'_>,
) -> Result<(Option<VrmMeta>, Option<usize>), ImportError> {
    let mut meta = VrmMeta::default();
    meta.name = raw.title.filter(|s| !s.is_empty());
    meta.version = raw.version.filter(|s| !s.is_empty());
    if let Some(author) = raw.author.filter(|s| !s.is_empty()) {
        meta.authors.push(author);
    }
    meta.contact_information = raw.contact_information.filter(|s| !s.is_empty());
    if let Some(reference) = raw.reference.filter(|s| !s.is_empty()) {
        meta.references.push(reference);
    }
    meta.avatar_permission = match raw.allowed_user_name.as_deref() {
        None | Some("") => None,
        Some("OnlyAuthor") => Some("onlyAuthor".into()),
        Some("ExplicitlyLicensedPerson") => Some("onlySeparatelyLicensedPerson".into()),
        Some("Everyone") => Some("everyone".into()),
        Some(other) => {
            report_warning(
                ctx,
                format!("VRM 0.x meta.allowedUserName {other:?} is not a valid VRM 0.x enum value"),
            )?;
            meta.metadata.insert(
                "allowedUserName".into(),
                MetadataValue::String(other.to_owned()),
            );
            None
        }
    };
    let violent = match (raw.violent_ussage_name, raw.violent_usage_name) {
        (Some(value), _) => Some(value),
        (None, Some(value)) => {
            note_quirk(
                ctx,
                "VRM 0.x meta uses 'violentUsageName' instead of VRM 0.x 'violentUssageName'"
                    .into(),
            );
            Some(value)
        }
        (None, None) => None,
    };
    meta.allow_excessively_violent_usage = parse_allow_checked(
        violent.as_deref(),
        "violentUssageName",
        &mut meta.metadata,
        ctx,
    )?;
    let sexual = match (raw.sexual_ussage_name, raw.sexual_usage_name) {
        (Some(value), _) => Some(value),
        (None, Some(value)) => {
            note_quirk(
                ctx,
                "VRM 0.x meta uses 'sexualUsageName' instead of VRM 0.x 'sexualUssageName'".into(),
            );
            Some(value)
        }
        (None, None) => None,
    };
    meta.allow_excessively_sexual_usage = parse_allow_checked(
        sexual.as_deref(),
        "sexualUssageName",
        &mut meta.metadata,
        ctx,
    )?;
    let commercial = match (raw.commercial_ussage_name, raw.commercial_usage_name) {
        (Some(value), _) => Some(value),
        (None, Some(value)) => {
            note_quirk(
                ctx,
                "VRM 0.x meta uses 'commercialUsageName' instead of VRM 0.x 'commercialUssageName'"
                    .into(),
            );
            Some(value)
        }
        (None, None) => None,
    };
    meta.commercial_usage = match commercial.as_deref() {
        None | Some("") => None,
        Some("Allow") => Some("corporation".into()),
        Some("Disallow") => Some("personalNonProfit".into()),
        Some(other) => {
            report_warning(
                ctx,
                format!(
                    "VRM 0.x meta.commercialUssageName {other:?} is not a valid VRM 0.x enum value"
                ),
            )?;
            meta.metadata.insert(
                "commercialUssageName".into(),
                MetadataValue::String(other.to_owned()),
            );
            None
        }
    };
    if let Some(url) = raw.other_permission_url.filter(|s| !s.is_empty()) {
        meta.metadata
            .insert("otherPermissionUrl".into(), MetadataValue::String(url));
    }
    if let Some(license) = raw.license_name.filter(|s| !s.is_empty()) {
        if !matches!(
            license.as_str(),
            "Redistribution_Prohibited"
                | "CC0"
                | "CC_BY"
                | "CC_BY_NC"
                | "CC_BY_SA"
                | "CC_BY_NC_SA"
                | "CC_BY_ND"
                | "CC_BY_NC_ND"
                | "Other"
        ) {
            report_warning(
                ctx,
                format!("VRM 0.x meta.licenseName {license:?} is not a valid VRM 0.x enum value"),
            )?;
        }
        meta.metadata
            .insert("licenseName".into(), MetadataValue::String(license));
    }
    meta.other_license_url = raw.other_license_url.filter(|s| !s.is_empty());

    let mut thumbnail = None;
    if let Some(texture_index) = raw.texture {
        if let Some(tex) = doc.textures.get(texture_index) {
            if let Some(image_index) = resolve_texture_image(tex) {
                if image_index < doc.images.len() {
                    thumbnail = Some(image_index);
                } else {
                    report_corruption(
                        ctx,
                        format!(
                            "VRM meta.texture {texture_index} references image {image_index} out of range"
                        ),
                    )?;
                }
            } else {
                report_corruption(
                    ctx,
                    format!("VRM meta.texture {texture_index} has no image source"),
                )?;
            }
        } else {
            report_corruption(
                ctx,
                format!("VRM meta.texture index {texture_index} is out of range"),
            )?;
        }
    }
    Ok((Some(meta), thumbnail))
}

fn resolve_texture_image(tex: &crate::materials::RawTexture) -> Option<usize> {
    if let Some(source) = tex.source {
        return Some(source);
    }
    #[derive(Deserialize)]
    struct SourceExt {
        source: Option<usize>,
    }
    for name in [crate::schema::WEBP, crate::schema::BASISU] {
        if let Some(raw) = tex.extensions.as_ref().and_then(|e| e.get(name))
            && let Ok(ext) = serde_json::from_str::<SourceExt>(raw.get())
            && let Some(source) = ext.source
        {
            return Some(source);
        }
    }
    None
}

fn parse_allow_checked(
    value: Option<&str>,
    field: &str,
    metadata: &mut baozi_core::MetadataMap,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<bool>, ImportError> {
    match value {
        None | Some("") => Ok(None),
        Some("Allow") => Ok(Some(true)),
        Some("Disallow") => Ok(Some(false)),
        Some(other) => {
            report_warning(
                ctx,
                format!("VRM 0.x meta.{field} {other:?} is not a valid VRM 0.x enum value"),
            )?;
            metadata.insert(field.into(), MetadataValue::String(other.to_owned()));
            Ok(None)
        }
    }
}

fn convert_humanoid(
    raw: RawV0Humanoid,
    doc: &Document,
    ctx: &mut ImportContext<'_>,
) -> Result<VrmHumanoid, ImportError> {
    let mut human_bones = BTreeMap::new();
    for entry in raw.human_bones.unwrap_or_default() {
        ctx.check_cancelled()?;
        let (Some(bone_name), Some(node_index)) = (entry.bone, entry.node) else {
            continue;
        };
        if node_index >= doc.nodes.len() {
            report_corruption(
                ctx,
                format!("VRM humanoid bone {bone_name:?} node {node_index} is out of range"),
            )?;
            continue;
        }
        let canonical = normalize_v0_bone_name(&bone_name);
        human_bones.insert(canonical.into(), VrmHumanBone::new(NodeId(id(node_index)?)));
    }
    Ok(VrmHumanoid::new(human_bones))
}

fn normalize_v0_bone_name(name: &str) -> &str {
    match name {
        "leftThumbProximal" => "leftThumbMetacarpal",
        "leftThumbIntermediate" => "leftThumbProximal",
        "rightThumbProximal" => "rightThumbMetacarpal",
        "rightThumbIntermediate" => "rightThumbProximal",
        other => other,
    }
}

fn convert_first_person(
    raw: RawV0FirstPerson,
    doc: &Document,
    mesh_nodes: &HashMap<usize, Vec<usize>>,
    ctx: &mut ImportContext<'_>,
) -> Result<(Option<VrmFirstPerson>, Option<VrmLookAt>), ImportError> {
    let mut annotations = Vec::new();
    for entry in raw.mesh_annotations.unwrap_or_default() {
        ctx.check_cancelled()?;
        let Some(mesh_index) = entry.mesh else {
            continue;
        };
        if mesh_index >= doc.meshes.len() {
            report_corruption(
                ctx,
                format!("VRM firstPerson meshAnnotation mesh {mesh_index} is out of range"),
            )?;
            continue;
        }
        let kind = match entry.first_person_flag.as_deref().unwrap_or("Auto") {
            "Auto" => VrmMeshAnnotationKind::Auto,
            "Both" => VrmMeshAnnotationKind::Both,
            "ThirdPersonOnly" => VrmMeshAnnotationKind::ThirdPersonOnly,
            "FirstPersonOnly" => VrmMeshAnnotationKind::FirstPersonOnly,
            other => {
                report_warning(
                    ctx,
                    format!("VRM firstPerson unknown mesh annotation flag {other:?}"),
                )?;
                VrmMeshAnnotationKind::Auto
            }
        };
        if let Some(nodes_for_mesh) = mesh_nodes.get(&mesh_index) {
            for &node_index in nodes_for_mesh {
                annotations.push(VrmMeshAnnotation::new(NodeId(id(node_index)?), kind));
            }
        }
    }
    let bone = match raw.first_person_bone {
        Some(index) if index < doc.nodes.len() => Some(NodeId(id(index)?)),
        Some(index) => {
            report_corruption(
                ctx,
                format!("VRM firstPersonBone node {index} is out of range"),
            )?;
            None
        }
        None => None,
    };
    let first_person = if annotations.is_empty() && bone.is_none() {
        None
    } else {
        let mut fp = VrmFirstPerson::new(annotations);
        fp.first_person_bone = bone;
        Some(fp)
    };

    let mut look_at = VrmLookAt::default();
    let mut has_look_at = false;
    if (raw.first_person_bone.is_none() || bone.is_some())
        && let Some(offset) = raw
            .first_person_bone_offset
            .as_ref()
            .and_then(RawVec3::to_array)
    {
        look_at.offset_from_head_bone = Some(offset);
        has_look_at = true;
    }
    if let Some(kind_name) = raw.look_at_type_name.as_deref() {
        look_at.kind = match kind_name {
            "Bone" => Some(VrmLookAtKind::Bone),
            "BlendShape" => Some(VrmLookAtKind::Expression),
            other => {
                report_warning(ctx, format!("VRM unknown lookAtTypeName {other:?}"))?;
                None
            }
        };
        has_look_at |= look_at.kind.is_some();
    }
    look_at.range_map_horizontal_inner = convert_degree_map(raw.look_at_horizontal_inner);
    look_at.range_map_horizontal_outer = convert_degree_map(raw.look_at_horizontal_outer);
    look_at.range_map_vertical_down = convert_degree_map(raw.look_at_vertical_down);
    look_at.range_map_vertical_up = convert_degree_map(raw.look_at_vertical_up);
    has_look_at |= look_at.range_map_horizontal_inner.is_some()
        || look_at.range_map_horizontal_outer.is_some()
        || look_at.range_map_vertical_down.is_some()
        || look_at.range_map_vertical_up.is_some();

    Ok((first_person, has_look_at.then_some(look_at)))
}

fn convert_degree_map(raw: Option<RawV0DegreeMap>) -> Option<VrmLookAtRange> {
    let raw = raw?;
    let mut range = VrmLookAtRange::default();
    range.input_max_value = raw.x_range.filter(|v| v.is_finite());
    range.output_scale = raw.y_range.filter(|v| v.is_finite());
    if let Some(curve) = raw.curve
        && curve.iter().all(|v| v.is_finite())
    {
        range.metadata.insert(
            "curve".into(),
            MetadataValue::Array(
                curve
                    .into_iter()
                    .map(|v| MetadataValue::Float(f64::from(v)))
                    .collect(),
            ),
        );
    }
    Some(range)
}

fn build_mesh_node_map(doc: &Document) -> HashMap<usize, Vec<usize>> {
    let mut map: HashMap<usize, Vec<usize>> = HashMap::new();
    for (node_idx, node) in doc.nodes.iter().enumerate() {
        if let Some(mesh_idx) = node.mesh {
            map.entry(mesh_idx).or_default().push(node_idx);
        }
    }
    map
}

fn build_material_name_map(doc: &Document) -> HashMap<&str, Vec<usize>> {
    let mut map: HashMap<&str, Vec<usize>> = HashMap::new();
    for (mat_idx, mat) in doc.materials.iter().enumerate() {
        if let Some(name) = mat.name.as_deref() {
            map.entry(name).or_default().push(mat_idx);
        }
    }
    map
}

pub(super) const EXPORTER_QUIRK_CODE: &str = "gltf-vrm0.exporter-quirk";

/// Records a known lossless historical VRM 0.x exporter spelling alias without rejecting in Strict.
pub(super) fn note_quirk(ctx: &mut ImportContext<'_>, message: String) {
    ctx.warn(Diagnostic::info(EXPORTER_QUIRK_CODE, message));
}

/// Rejects a known lossless historical VRM 0.x exporter spelling alias in Strict mode and records
/// an informational diagnostic in Lenient mode.
pub(super) fn report_quirk(
    ctx: &mut ImportContext<'_>,
    message: String,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        Err(ImportError::invalid_data(message))
    } else {
        ctx.warn(Diagnostic::info(EXPORTER_QUIRK_CODE, message));
        Ok(())
    }
}

/// Rejects a recoverable VRM 0.x parameter or enum quirk in Strict mode and records a warning in
/// Lenient mode.
pub(super) fn report_warning(
    ctx: &mut ImportContext<'_>,
    message: String,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        Err(ImportError::invalid_data(message))
    } else {
        ctx.warn(Diagnostic::warning("gltf-vrm0", message));
        Ok(())
    }
}

/// Rejects VRM 0.x data corruption (broken indices or non-finite values) in Strict mode and
/// records an error-severity diagnostic in Lenient mode.
pub(super) fn report_corruption(
    ctx: &mut ImportContext<'_>,
    message: String,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        Err(ImportError::invalid_data(message))
    } else {
        ctx.warn(Diagnostic::error("gltf-vrm0", message));
        Ok(())
    }
}
