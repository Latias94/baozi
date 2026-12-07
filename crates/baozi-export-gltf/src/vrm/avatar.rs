use std::collections::{BTreeMap, BTreeSet};

use baozi_core::vrm::{
    VrmAvatar, VrmExpression, VrmExpressionOverride, VrmFirstPerson, VrmHumanoid, VrmLookAt,
    VrmLookAtKind, VrmLookAtRange, VrmMaterialColorKind, VrmMeshAnnotationKind, VrmMeta,
};
use baozi_core::{ImageId, NodeId, Scene};
use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value, json};

use super::{field, object, optional};

pub(super) struct OutputIds<'a> {
    pub scene: &'a Scene,
    pub nodes: &'a [Map<String, Value>],
    pub instance_nodes: &'a [Vec<usize>],
    pub meshes: Option<&'a [Value]>,
    pub images: &'a [Option<usize>],
    pub material_ids: &'a [Option<usize>],
    pub material_destinations: &'a BTreeMap<usize, BTreeSet<usize>>,
}

impl OutputIds<'_> {
    fn mesh_hosts(&self, node: NodeId) -> impl Iterator<Item = (usize, &Value)> + '_ {
        self.scene
            .node(node)
            .into_iter()
            .flat_map(|node| &node.mesh_instances)
            .flat_map(|id| self.instance_nodes[id.index()].iter().copied())
            .filter_map(|host| {
                let index = self.nodes.get(host)?.get("mesh")?.as_u64()?;
                let mesh = self.meshes?.get(usize::try_from(index).ok()?)?;
                Some((host, mesh))
            })
    }

    fn image(&self, id: ImageId) -> Option<usize> {
        self.images.get(id.index()).copied().flatten()
    }

    fn materials(&self, source: usize) -> impl Iterator<Item = usize> + '_ {
        let destinations = self.material_destinations.get(&source);
        destinations
            .into_iter()
            .flatten()
            .copied()
            .chain(self.material_ids[source].filter(|_| destinations.is_none()))
    }
}

pub(super) fn write(
    ctx: &mut ExportContext<'_>,
    value: &VrmAvatar,
    ids: &OutputIds<'_>,
    detached: bool,
) -> Result<(Value, bool), ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    let mut missing = false;
    field(&mut output, "specVersion", value.spec_version.as_str());
    let meta = value.meta.as_ref().map(|meta| {
        let image = meta.thumbnail_image.and_then(|id| ids.image(id));
        missing |= image.is_none() && meta.thumbnail_image.is_some();
        write_meta(ctx, meta, image)
    });
    optional(&mut output, "meta", meta.transpose()?);
    optional(
        &mut output,
        "humanoid",
        value
            .humanoid
            .as_ref()
            .map(|value| humanoid(ctx, value))
            .transpose()?,
    );
    optional(
        &mut output,
        "firstPerson",
        value
            .first_person
            .as_ref()
            .map(|value| first_person(ctx, value, ids, detached, &mut missing))
            .transpose()?,
    );
    optional(
        &mut output,
        "lookAt",
        value
            .look_at
            .as_ref()
            .map(|value| look_at(ctx, value))
            .transpose()?,
    );
    let expressions = value.expressions.as_ref().map(|value| {
        let mut expressions = object(ctx, &value.metadata)?;
        for (name, group) in [("preset", &value.preset), ("custom", &value.custom)] {
            let stored = take_fields(&mut expressions, name);
            optional(
                &mut expressions,
                name,
                expression_group(ctx, group, stored, ids, &mut missing)?,
            );
        }
        Ok::<_, ExportError>(Value::Object(expressions))
    });
    optional(&mut output, "expressions", expressions.transpose()?);
    Ok((Value::Object(output), missing))
}

fn write_meta(
    ctx: &mut ExportContext<'_>,
    value: &VrmMeta,
    image: Option<usize>,
) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    for (name, value) in [
        ("name", &value.name),
        ("version", &value.version),
        ("copyrightInformation", &value.copyright_information),
        ("contactInformation", &value.contact_information),
        ("thirdPartyLicenses", &value.third_party_licenses),
        ("licenseUrl", &value.license_url),
        ("avatarPermission", &value.avatar_permission),
        ("commercialUsage", &value.commercial_usage),
        ("creditNotation", &value.credit_notation),
        ("modification", &value.modification),
        ("otherLicenseUrl", &value.other_license_url),
    ] {
        optional(&mut output, name, value.as_deref());
    }
    for (name, value) in [
        (
            "allowExcessivelyViolentUsage",
            value.allow_excessively_violent_usage,
        ),
        (
            "allowExcessivelySexualUsage",
            value.allow_excessively_sexual_usage,
        ),
        (
            "allowPoliticalOrReligiousUsage",
            value.allow_political_or_religious_usage,
        ),
        (
            "allowAntisocialOrHateUsage",
            value.allow_antisocial_or_hate_usage,
        ),
        ("allowRedistribution", value.allow_redistribution),
    ] {
        optional(&mut output, name, value);
    }
    for (name, values) in [
        ("authors", &value.authors),
        ("references", &value.references),
    ] {
        optional(
            &mut output,
            name,
            (!values.is_empty()).then(|| json!(values)),
        );
    }
    optional(&mut output, "thumbnailImage", image);
    Ok(Value::Object(output))
}

fn humanoid(ctx: &mut ExportContext<'_>, value: &VrmHumanoid) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    let mut bones = take_fields(&mut output, "humanBones");
    for (name, value) in &value.human_bones {
        let mut bone = object(ctx, &value.metadata)?;
        field(&mut bone, "node", value.node.index());
        field(&mut bones, name, Value::Object(bone));
    }
    field(&mut output, "humanBones", Value::Object(bones));
    Ok(Value::Object(output))
}

fn first_person(
    ctx: &mut ExportContext<'_>,
    value: &VrmFirstPerson,
    ids: &OutputIds<'_>,
    detached: bool,
    missing: &mut bool,
) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    if detached && let Some(bone) = value.first_person_bone {
        // The exported graph starts with the source nodes in arena order.
        field(&mut output, "firstPersonBone", bone.index());
    }
    let mut annotations = Vec::new();
    for value in &value.mesh_annotations {
        ctx.check_cancelled()?;
        let kind = match value.kind {
            VrmMeshAnnotationKind::Auto => "auto",
            VrmMeshAnnotationKind::Both => "both",
            VrmMeshAnnotationKind::ThirdPersonOnly => "thirdPersonOnly",
            VrmMeshAnnotationKind::FirstPersonOnly => "firstPersonOnly",
            _ => {
                return Err(ExportError::unsupported(
                    "gltf.vrm_avatar",
                    "unknown VRM mesh visibility",
                ));
            }
        };
        let start = annotations.len();
        for (host, _) in ids.mesh_hosts(value.node) {
            let mut annotation = object(ctx, &value.metadata)?;
            field(&mut annotation, "node", host);
            field(&mut annotation, "type", kind);
            annotations.push(Value::Object(annotation));
        }
        *missing |= annotations.len() == start;
    }
    optional(
        &mut output,
        "meshAnnotations",
        (!annotations.is_empty()).then_some(annotations),
    );
    Ok(Value::Object(output))
}

fn look_at(ctx: &mut ExportContext<'_>, value: &VrmLookAt) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(
        &mut output,
        "offsetFromHeadBone",
        value.offset_from_head_bone.map(|offset| json!(offset)),
    );
    let kind = match value.kind {
        None => None,
        Some(VrmLookAtKind::Bone) => Some("bone"),
        Some(VrmLookAtKind::Expression) => Some("expression"),
        _ => {
            return Err(ExportError::unsupported(
                "gltf.vrm_avatar",
                "unknown VRM look-at type",
            ));
        }
    };
    optional(&mut output, "type", kind);
    for (name, value) in [
        (
            "rangeMapHorizontalInner",
            value.range_map_horizontal_inner.as_ref(),
        ),
        (
            "rangeMapHorizontalOuter",
            value.range_map_horizontal_outer.as_ref(),
        ),
        (
            "rangeMapVerticalDown",
            value.range_map_vertical_down.as_ref(),
        ),
        ("rangeMapVerticalUp", value.range_map_vertical_up.as_ref()),
    ] {
        optional(
            &mut output,
            name,
            value.map(|value| range(ctx, value)).transpose()?,
        );
    }
    Ok(Value::Object(output))
}

fn range(ctx: &mut ExportContext<'_>, value: &VrmLookAtRange) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(&mut output, "inputMaxValue", value.input_max_value);
    optional(&mut output, "outputScale", value.output_scale);
    Ok(Value::Object(output))
}

fn expression_group(
    ctx: &mut ExportContext<'_>,
    values: &BTreeMap<String, VrmExpression>,
    mut fields: Map<String, Value>,
    ids: &OutputIds<'_>,
    missing: &mut bool,
) -> Result<Option<Value>, ExportError> {
    for (name, value) in values {
        field(&mut fields, name, expression(ctx, value, ids, missing)?);
    }
    Ok((!fields.is_empty()).then_some(Value::Object(fields)))
}

fn take_fields(object: &mut Map<String, Value>, name: &str) -> Map<String, Value> {
    match object.remove(name) {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

fn expression(
    ctx: &mut ExportContext<'_>,
    value: &VrmExpression,
    ids: &OutputIds<'_>,
    missing: &mut bool,
) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(&mut output, "isBinary", value.is_binary.then_some(true));
    for (name, kind) in [
        ("overrideBlink", value.override_blink),
        ("overrideLookAt", value.override_look_at),
        ("overrideMouth", value.override_mouth),
    ] {
        let kind = match kind {
            VrmExpressionOverride::None => None,
            VrmExpressionOverride::Block => Some("block"),
            VrmExpressionOverride::Blend => Some("blend"),
            _ => {
                return Err(ExportError::unsupported(
                    "gltf.vrm_avatar",
                    "unknown VRM expression override",
                ));
            }
        };
        optional(&mut output, name, kind);
    }

    let mut morphs = Vec::new();
    for value in &value.morph_target_binds {
        ctx.check_cancelled()?;
        let start = morphs.len();
        for (host, mesh) in ids.mesh_hosts(value.node) {
            ctx.check_cancelled()?;
            if mesh["weights"].get(value.index as usize).is_none() {
                continue;
            }
            let mut binding = object(ctx, &value.metadata)?;
            field(&mut binding, "node", host);
            field(&mut binding, "index", value.index);
            field(&mut binding, "weight", value.weight);
            morphs.push(Value::Object(binding));
        }
        *missing |= morphs.len() == start;
    }
    optional(
        &mut output,
        "morphTargetBinds",
        (!morphs.is_empty()).then_some(morphs),
    );

    let mut colors = Vec::new();
    for value in &value.material_color_binds {
        let kind = match value.kind {
            VrmMaterialColorKind::Color => "color",
            VrmMaterialColorKind::EmissionColor => "emissionColor",
            VrmMaterialColorKind::ShadeColor => "shadeColor",
            VrmMaterialColorKind::MatcapColor => "matcapColor",
            VrmMaterialColorKind::RimColor => "rimColor",
            VrmMaterialColorKind::OutlineColor => "outlineColor",
            _ => {
                return Err(ExportError::unsupported(
                    "gltf.vrm_avatar",
                    "unknown VRM material color type",
                ));
            }
        };
        for destination in ids.materials(value.material.index()) {
            let mut binding = object(ctx, &value.metadata)?;
            field(&mut binding, "material", destination);
            field(&mut binding, "type", kind);
            field(&mut binding, "targetValue", json!(value.target_value));
            colors.push(Value::Object(binding));
        }
    }
    optional(
        &mut output,
        "materialColorBinds",
        (!colors.is_empty()).then_some(colors),
    );

    let mut transforms = Vec::new();
    for value in &value.texture_transform_binds {
        for destination in ids.materials(value.material.index()) {
            let mut binding = object(ctx, &value.metadata)?;
            field(&mut binding, "material", destination);
            optional(
                &mut binding,
                "scale",
                (value.scale != [1.0; 2]).then(|| json!(value.scale)),
            );
            optional(
                &mut binding,
                "offset",
                (value.offset != [0.0; 2]).then(|| json!(value.offset)),
            );
            transforms.push(Value::Object(binding));
        }
    }
    optional(
        &mut output,
        "textureTransformBinds",
        (!transforms.is_empty()).then_some(transforms),
    );
    Ok(Value::Object(output))
}
