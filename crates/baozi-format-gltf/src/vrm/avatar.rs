//! Decode the VRM 1.0 avatar profile, including humanoid and expression bindings.
//! VRM 0.x uses a separate importer. Both keep source IDs until scene and
//! appearance projection can remap the bindings.

mod expressions;

use std::{collections::BTreeMap, mem::size_of};

use baozi_core::{MetadataMap, MetadataValue, NodeId};
use baozi_import::ImportError;
use serde::Deserialize;

use super::{
    Reader, VrmAvatar, VrmFirstPerson, VrmHumanBone, VrmHumanoid, VrmLookAt, VrmLookAtKind,
    VrmLookAtRange, VrmMeshAnnotation, VrmMeshAnnotationKind, VrmMeta, VrmV1ProfileIssue,
    check_spec_version,
    value::{
        PayloadScratch, RawEntries, named_entries, optional_finite_array, optional_finite_f32,
        optional_look_at_input_max_f32, remove_keys, take_object,
    },
};
use crate::{integer, schema::item};

pub(super) const NAME: &str = "VRMC_vrm";

pub(super) fn read(
    reader: &Reader<'_, '_>,
) -> Result<(Option<VrmAvatar>, Option<usize>), ImportError> {
    let Some((raw, mut metadata, mut scratch)) =
        reader.payload::<RawAvatar>(reader.doc.extensions.as_ref(), NAME)?
    else {
        return Ok((None, None));
    };
    check_spec_version(NAME, &raw.spec_version)?;
    let thumbnail = raw
        .meta
        .as_ref()
        .and_then(|meta| meta.thumbnail_image)
        .map(|index| index as usize);
    if let Some(index) = thumbnail {
        item(&reader.doc.images, index, "VRM thumbnail image")?;
    }
    // Split modeled fields from retained extension metadata and account for
    // the storage moved into the avatar as payload scratch is released.
    scratch.retain(&[(raw.spec_version.capacity(), 1)])?;
    let mut avatar = VrmAvatar::new(raw.spec_version);
    avatar.meta = raw
        .meta
        .map(|meta| meta.convert(take_object(&mut metadata, "meta"), reader, &mut scratch))
        .transpose()?;
    avatar.humanoid = raw
        .humanoid
        .map(|humanoid| {
            humanoid.convert(take_object(&mut metadata, "humanoid"), reader, &mut scratch)
        })
        .transpose()?;
    avatar.first_person = raw
        .first_person
        .map(|first_person| {
            first_person.convert(
                take_object(&mut metadata, "firstPerson"),
                reader,
                &mut scratch,
            )
        })
        .transpose()?;
    avatar.look_at = raw
        .look_at
        .map(|look_at| look_at.convert(take_object(&mut metadata, "lookAt"), reader, &mut scratch))
        .transpose()?;
    avatar.expressions = raw
        .expressions
        .map(|expressions| {
            expressions.convert(
                take_object(&mut metadata, "expressions"),
                reader,
                &mut scratch,
            )
        })
        .transpose()?;
    remove_keys(
        &mut metadata,
        &[
            "specVersion",
            "meta",
            "humanoid",
            "firstPerson",
            "lookAt",
            "expressions",
        ],
    );
    scratch.retain_metadata(&metadata, reader.ctx)?;
    avatar.metadata = metadata;
    for issue in avatar.v1_profile_issues() {
        let code = match issue {
            VrmV1ProfileIssue::UnsupportedSpecVersion(_)
            | VrmV1ProfileIssue::DuplicateHumanoidBoneNode(_) => continue,
            VrmV1ProfileIssue::MissingMeta | VrmV1ProfileIssue::MissingHumanoid => {
                "vrm.avatar_profile"
            }
            VrmV1ProfileIssue::MissingMetaName
            | VrmV1ProfileIssue::InvalidMetaAuthors
            | VrmV1ProfileIssue::MissingMetaLicenseUrl
            | VrmV1ProfileIssue::UnsupportedMetaLicenseUrl(_)
            | VrmV1ProfileIssue::InvalidMetaAvatarPermission(_)
            | VrmV1ProfileIssue::InvalidMetaCommercialUsage(_)
            | VrmV1ProfileIssue::InvalidMetaCreditNotation(_)
            | VrmV1ProfileIssue::InvalidMetaModification(_) => "vrm.avatar_meta",
            VrmV1ProfileIssue::MissingRequiredHumanoidBones(_) => "vrm.avatar_humanoid",
            _ => "vrm.avatar_profile",
        };
        reader.recover(code, issue.to_string())?;
    }
    Ok((Some(avatar), thumbnail))
}

pub(super) fn loses_required_bone(avatar: &VrmAvatar, nodes: &[Option<NodeId>]) -> bool {
    // Losing an existing required bone during scene selection invalidates the
    // avatar profile, unlike dropping an optional binding.
    let Some(humanoid) = &avatar.humanoid else {
        return false;
    };
    VrmHumanoid::REQUIRED_V1_BONES.iter().any(|name| {
        humanoid
            .human_bones
            .get(*name)
            .is_some_and(|bone| nodes.get(bone.node.index()).is_some_and(Option::is_none))
    })
}

#[derive(Deserialize)]
#[serde(rename = "VrmAvatar", rename_all = "camelCase")]
struct RawAvatar {
    spec_version: String,
    meta: Option<RawMeta>,
    humanoid: Option<RawHumanoid>,
    first_person: Option<RawFirstPerson>,
    look_at: Option<RawLookAt>,
    expressions: Option<expressions::RawExpressions>,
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
    references: Option<Vec<String>>,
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
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmMeta, ImportError> {
        let references = reader.check_nonempty_opt(
            self.references,
            "vrm.avatar_empty_array",
            "VRMC_vrm meta.references",
        )?;
        scratch.retain(&[
            (self.authors.capacity(), size_of::<String>()),
            (references.capacity(), size_of::<String>()),
        ])?;
        let optional_strings = [
            self.name.as_ref(),
            self.version.as_ref(),
            self.copyright_information.as_ref(),
            self.contact_information.as_ref(),
            self.third_party_licenses.as_ref(),
            self.license_url.as_ref(),
            self.avatar_permission.as_ref(),
            self.commercial_usage.as_ref(),
            self.credit_notation.as_ref(),
            self.modification.as_ref(),
            self.other_license_url.as_ref(),
        ];
        for value in optional_strings
            .into_iter()
            .flatten()
            .chain(&self.authors)
            .chain(&references)
        {
            reader.ctx.check_cancelled()?;
            scratch.retain(&[(value.capacity(), 1)])?;
        }
        remove_keys(
            &mut metadata,
            &[
                "name",
                "version",
                "authors",
                "copyrightInformation",
                "contactInformation",
                "references",
                "thirdPartyLicenses",
                "thumbnailImage",
                "licenseUrl",
                "avatarPermission",
                "allowExcessivelyViolentUsage",
                "allowExcessivelySexualUsage",
                "commercialUsage",
                "allowPoliticalOrReligiousUsage",
                "allowAntisocialOrHateUsage",
                "creditNotation",
                "allowRedistribution",
                "modification",
                "otherLicenseUrl",
            ],
        );
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut meta = VrmMeta::default();
        meta.name = self.name;
        meta.version = self.version;
        meta.authors = self.authors;
        meta.copyright_information = self.copyright_information;
        meta.contact_information = self.contact_information;
        meta.references = references;
        meta.third_party_licenses = self.third_party_licenses;
        meta.license_url = self.license_url;
        meta.avatar_permission = self.avatar_permission;
        meta.allow_excessively_violent_usage = self.allow_excessively_violent_usage;
        meta.allow_excessively_sexual_usage = self.allow_excessively_sexual_usage;
        meta.commercial_usage = self.commercial_usage;
        meta.allow_political_or_religious_usage = self.allow_political_or_religious_usage;
        meta.allow_antisocial_or_hate_usage = self.allow_antisocial_or_hate_usage;
        meta.credit_notation = self.credit_notation;
        meta.allow_redistribution = self.allow_redistribution;
        meta.modification = self.modification;
        meta.other_license_url = self.other_license_url;
        meta.metadata = metadata;
        Ok(meta)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmHumanoid", rename_all = "camelCase")]
struct RawHumanoid {
    #[serde(deserialize_with = "named_entries")]
    human_bones: RawEntries<RawHumanBone>,
}

impl RawHumanoid {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmHumanoid, ImportError> {
        let mut unmodeled_bones = take_object(&mut metadata, "humanBones");
        let mut bones = BTreeMap::new();
        reader
            .budget
            .charge_arrays(&[(self.human_bones.len(), size_of::<(String, VrmHumanBone)>())])?;
        for (name, raw) in self.human_bones.into_rows() {
            reader.ctx.check_cancelled()?;
            scratch.retain(&[(name.capacity(), 1)])?;
            let mut bone = VrmHumanBone::new(NodeId(raw.node));
            bone.metadata = take_object(&mut unmodeled_bones, &name);
            bone.metadata.remove("node");
            scratch.retain_metadata(&bone.metadata, reader.ctx)?;
            bones.insert(name, bone);
        }
        // Keep residual entries at their original JSON path for round-tripping.
        if !unmodeled_bones.is_empty() {
            metadata.insert("humanBones".into(), MetadataValue::Map(unmodeled_bones));
        }
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut humanoid = VrmHumanoid::new(bones);
        humanoid.metadata = metadata;
        Ok(humanoid)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmHumanBone")]
struct RawHumanBone {
    #[serde(deserialize_with = "integer::deserialize")]
    node: u32,
}

#[derive(Deserialize)]
#[serde(rename = "VrmFirstPerson", rename_all = "camelCase")]
struct RawFirstPerson {
    #[serde(default)]
    mesh_annotations: Option<Vec<RawMeshAnnotation>>,
}

impl RawFirstPerson {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmFirstPerson, ImportError> {
        let raw_annotations = reader.check_nonempty_opt(
            self.mesh_annotations,
            "vrm.avatar_empty_array",
            "VRMC_vrm firstPerson.meshAnnotations",
        )?;
        let converted = reader.rows(
            raw_annotations,
            &mut metadata,
            "meshAnnotations",
            |raw, mut metadata| {
                let source_node = item(&reader.doc.nodes, raw.node as usize, "VRM node")?;
                if source_node.mesh.is_none() {
                    reader.recover(
                        "vrm.first_person_mesh",
                        format!(
                            "VRMC_vrm firstPerson meshAnnotation references node {} without a mesh",
                            raw.node
                        ),
                    )?;
                    return Ok(None);
                }
                remove_keys(&mut metadata, &["node", "type"]);
                scratch.retain_metadata(&metadata, reader.ctx)?;
                let mut annotation = VrmMeshAnnotation::new(NodeId(raw.node), raw.kind.into());
                annotation.metadata = metadata;
                Ok(Some(annotation))
            },
        )?;
        let annotations = converted.into_iter().flatten().collect();
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut first_person = VrmFirstPerson::new(annotations);
        first_person.metadata = metadata;
        Ok(first_person)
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

#[derive(Deserialize)]
#[serde(rename = "VrmMeshAnnotationKind", rename_all = "camelCase")]
enum RawMeshAnnotationKind {
    Auto,
    Both,
    ThirdPersonOnly,
    FirstPersonOnly,
}

impl From<RawMeshAnnotationKind> for VrmMeshAnnotationKind {
    fn from(raw: RawMeshAnnotationKind) -> Self {
        match raw {
            RawMeshAnnotationKind::Auto => Self::Auto,
            RawMeshAnnotationKind::Both => Self::Both,
            RawMeshAnnotationKind::ThirdPersonOnly => Self::ThirdPersonOnly,
            RawMeshAnnotationKind::FirstPersonOnly => Self::FirstPersonOnly,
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
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmLookAt, ImportError> {
        let mut look_at = VrmLookAt::default();
        look_at.offset_from_head_bone = self.offset_from_head_bone;
        look_at.kind = self.kind.map(Into::into);
        let mut range = |field, raw: Option<RawLookAtRange>| {
            let object = take_object(&mut metadata, field);
            raw.map(|raw| raw.convert(object, reader, scratch))
                .transpose()
        };
        look_at.range_map_horizontal_inner =
            range("rangeMapHorizontalInner", self.range_map_horizontal_inner)?;
        look_at.range_map_horizontal_outer =
            range("rangeMapHorizontalOuter", self.range_map_horizontal_outer)?;
        look_at.range_map_vertical_down =
            range("rangeMapVerticalDown", self.range_map_vertical_down)?;
        look_at.range_map_vertical_up = range("rangeMapVerticalUp", self.range_map_vertical_up)?;
        remove_keys(&mut metadata, &["offsetFromHeadBone", "type"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        look_at.metadata = metadata;
        Ok(look_at)
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmLookAtKind", rename_all = "camelCase")]
enum RawLookAtKind {
    Bone,
    Expression,
}

impl From<RawLookAtKind> for VrmLookAtKind {
    fn from(raw: RawLookAtKind) -> Self {
        match raw {
            RawLookAtKind::Bone => Self::Bone,
            RawLookAtKind::Expression => Self::Expression,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename = "VrmLookAtRange", rename_all = "camelCase")]
struct RawLookAtRange {
    #[serde(default, deserialize_with = "optional_look_at_input_max_f32")]
    input_max_value: Option<f32>,
    #[serde(default, deserialize_with = "optional_finite_f32")]
    output_scale: Option<f32>,
}

impl RawLookAtRange {
    fn convert(
        self,
        mut metadata: MetadataMap,
        reader: &Reader<'_, '_>,
        scratch: &mut PayloadScratch,
    ) -> Result<VrmLookAtRange, ImportError> {
        remove_keys(&mut metadata, &["inputMaxValue", "outputScale"]);
        scratch.retain_metadata(&metadata, reader.ctx)?;
        let mut range = VrmLookAtRange::new(self.input_max_value, self.output_scale);
        range.metadata = metadata;
        Ok(range)
    }
}
