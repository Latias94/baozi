mod avatar;
mod spring;

use std::collections::BTreeMap;

use baozi_core::vrm::{
    VrmAimAxis, VrmConstraintKind, VrmNodeConstraintBinding, VrmRollAxis, VrmSpecVersion,
};
use baozi_core::{MetadataMap, Scene};
use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value};

use super::{
    Builder, extension, geometry::MaterialUses, graph::Graph, metadata_value, object_extras,
};

const AVATAR: &str = "VRMC_vrm";
const SPRING: &str = "VRMC_springBone";
const EXTENDED_COLLIDER: &str = "VRMC_springBone_extended_collider";
const CONSTRAINT: &str = "VRMC_node_constraint";

pub(super) fn write(
    builder: &mut Builder<'_, '_>,
    scene: &Scene,
    graph: &mut Graph,
    materials: &MaterialUses,
) -> Result<(), ExportError> {
    let Some(vrm) = scene.vrm.as_deref().filter(|vrm| !vrm.is_empty()) else {
        return Ok(());
    };
    let is_v1 = vrm.spec_version == VrmSpecVersion::V1;
    let mut detached = Map::new();
    if !is_v1 {
        builder.ctx.warn_loss(
            "gltf.vrm_version",
            "this VRM payload requires extras because only VRM 1.0 can be emitted as glTF extensions",
        )?;
        if vrm.spec_version == VrmSpecVersion::V0 {
            field(&mut detached, "specVersion", "0.x");
        }
    }
    if let Some(avatar) = &vrm.avatar {
        let material_destinations = if is_v1 && avatar.referenced_materials().next().is_some() {
            materials.destinations(builder.ctx)?
        } else {
            BTreeMap::new()
        };
        let ids = avatar::OutputIds {
            scene,
            nodes: &graph.nodes,
            instance_nodes: &graph.instance_nodes,
            meshes: builder
                .root
                .get("meshes")
                .and_then(Value::as_array)
                .map(Vec::as_slice),
            images: &builder.image_ids,
            material_ids: &builder.resources.materials,
            material_destinations: &material_destinations,
        };
        let has_required_meta = avatar.meta.as_ref().is_some_and(|meta| {
            meta.name.as_deref().is_some_and(|s| !s.is_empty())
                && !meta.authors.is_empty()
                && meta.authors.iter().all(|a| !a.is_empty())
                && meta.license_url.as_deref().is_some_and(|s| !s.is_empty())
                && meta.avatar_permission.as_deref().is_none_or(|v| {
                    matches!(
                        v,
                        "onlyAuthor" | "onlySeparatelyLicensedPerson" | "everyone"
                    )
                })
                && meta.commercial_usage.as_deref().is_none_or(|v| {
                    matches!(v, "personalNonProfit" | "personalProfit" | "corporation")
                })
                && meta
                    .credit_notation
                    .as_deref()
                    .is_none_or(|v| matches!(v, "required" | "unnecessary"))
                && meta.modification.as_deref().is_none_or(|v| {
                    matches!(
                        v,
                        "prohibited" | "allowModification" | "allowModificationRedistribution"
                    )
                })
        });
        let use_extension = is_v1 && avatar.humanoid.is_some() && has_required_meta;
        let (payload, missing) = avatar::write(builder.ctx, avatar, &ids, !use_extension)?;
        if !is_v1 {
            detached.insert("avatar".into(), payload);
        } else {
            let payload = clean_payload(builder, payload, AVATAR)?;
            if use_extension {
                if missing {
                    builder.ctx.warn_loss(
                        "gltf.vrm_avatar_reference",
                        "omitted VRM thumbnail, expression, or first-person references missing from the exported scene",
                    )?;
                }
                builder.root_extension(AVATAR, payload);
            } else {
                builder.ctx.warn_loss(
                    "gltf.vrm_avatar",
                    "VRM avatar data could not be emitted with a complete humanoid profile",
                )?;
                detached.insert("avatar".into(), payload);
            }
        }
    }
    if let Some(spring) = &vrm.spring_bone {
        let (payload, extended_colliders) = spring::write(builder.ctx, spring, is_v1)?;
        if is_v1 {
            let mut payload = clean_payload(builder, payload, SPRING)?;
            if !extended_colliders.is_empty() {
                builder.extend(EXTENDED_COLLIDER);
                if let Some(colliders) = payload.get_mut("colliders").and_then(Value::as_array_mut)
                {
                    for (index, ext_payload) in extended_colliders {
                        let cleaned = clean_payload(builder, ext_payload, EXTENDED_COLLIDER)?;
                        if let Some(collider_obj) =
                            colliders.get_mut(index).and_then(Value::as_object_mut)
                        {
                            extension(collider_obj, EXTENDED_COLLIDER, cleaned);
                        }
                    }
                }
            }
            builder.root_extension(SPRING, payload);
        } else {
            detached.insert("springBone".into(), payload);
        }
    }
    let mut detached_constraints = Vec::new();
    for binding in &vrm.node_constraints {
        let mut payload = constraint(builder.ctx, binding)?;
        if !is_v1 {
            field(&mut payload, "node", binding.node.index());
            detached_constraints.push(Value::Object(payload));
            continue;
        }
        field(&mut payload, "specVersion", "1.0");
        let payload = clean_payload(builder, Value::Object(payload), CONSTRAINT)?;
        // Graph construction emits the source nodes first in scene arena order.
        if let Some(node) = graph.nodes.get_mut(binding.node.index()) {
            builder.extend(CONSTRAINT);
            extension(node, CONSTRAINT, payload);
        } else {
            builder.ctx.warn_loss(
                "gltf.vrm_constraint",
                "omitted a VRM constraint that refers to a node outside the exported scene",
            )?;
        }
    }
    optional(
        &mut detached,
        "nodeConstraints",
        (!detached_constraints.is_empty()).then_some(detached_constraints),
    );
    if !detached.is_empty() {
        object_extras(&mut builder.root).insert("baoziVrmMetadata".into(), Value::Object(detached));
    }
    Ok(())
}

fn constraint(
    ctx: &mut ExportContext<'_>,
    binding: &VrmNodeConstraintBinding,
) -> Result<Map<String, Value>, ExportError> {
    let value = &binding.constraint;
    let mut parameters = object(ctx, &value.metadata)?;
    field(&mut parameters, "source", value.source.index());
    optional(
        &mut parameters,
        "weight",
        (value.weight != 1.0).then_some(value.weight),
    );
    let kind = match value.kind {
        VrmConstraintKind::Roll(axis) => {
            let axis = match axis {
                VrmRollAxis::X => "X",
                VrmRollAxis::Y => "Y",
                VrmRollAxis::Z => "Z",
                _ => {
                    return Err(ExportError::unsupported(
                        "gltf.vrm_constraint",
                        "unknown VRM roll axis",
                    ));
                }
            };
            field(&mut parameters, "rollAxis", axis);
            "roll"
        }
        VrmConstraintKind::Aim(axis) => {
            let axis = match axis {
                VrmAimAxis::PositiveX => "PositiveX",
                VrmAimAxis::NegativeX => "NegativeX",
                VrmAimAxis::PositiveY => "PositiveY",
                VrmAimAxis::NegativeY => "NegativeY",
                VrmAimAxis::PositiveZ => "PositiveZ",
                VrmAimAxis::NegativeZ => "NegativeZ",
                _ => {
                    return Err(ExportError::unsupported(
                        "gltf.vrm_constraint",
                        "unknown VRM aim axis",
                    ));
                }
            };
            field(&mut parameters, "aimAxis", axis);
            "aim"
        }
        VrmConstraintKind::Rotation => "rotation",
        _ => {
            return Err(ExportError::unsupported(
                "gltf.vrm_constraint",
                "unknown VRM constraint operation",
            ));
        }
    };
    let mut choice = object(ctx, &binding.choice_metadata)?;
    for key in ["roll", "aim", "rotation"] {
        choice.remove(key);
    }
    field(&mut choice, kind, Value::Object(parameters));
    let mut output = object(ctx, &binding.metadata)?;
    field(&mut output, "constraint", Value::Object(choice));
    Ok(output)
}

fn object(
    ctx: &mut ExportContext<'_>,
    metadata: &MetadataMap,
) -> Result<Map<String, Value>, ExportError> {
    ctx.check_cancelled()?;
    metadata
        .iter()
        .map(|(key, value)| Ok((key.clone(), metadata_value(ctx, value)?)))
        .collect()
}

fn field(output: &mut Map<String, Value>, name: &str, value: impl Into<Value>) {
    output.insert(name.into(), value.into());
}

fn optional<T: Into<Value>>(output: &mut Map<String, Value>, name: &str, value: Option<T>) {
    if let Some(value) = value {
        field(output, name, value);
    } else {
        output.remove(name);
    }
}

fn array<T>(
    ctx: &mut ExportContext<'_>,
    values: &[T],
    encode: impl Fn(&mut ExportContext<'_>, &T) -> Result<Value, ExportError>,
) -> Result<Option<Value>, ExportError> {
    if values.is_empty() {
        return Ok(None);
    }
    let rows = values
        .iter()
        .map(|value| encode(ctx, value))
        .collect::<Result<_, _>>()?;
    Ok(Some(Value::Array(rows)))
}

fn clean_payload(
    builder: &mut Builder<'_, '_>,
    mut payload: Value,
    name: &str,
) -> Result<Value, ExportError> {
    let custom_path = (name == AVATAR).then_some(&["expressions", "custom"][..]);
    let mut removed = RemovedFields::default();
    retain_value(&mut payload, custom_path, &mut removed);
    if removed.extensions {
        builder.warn_extension_metadata(name, "extensions")?;
    }
    if removed.arrays_with_nulls {
        builder.ctx.warn_loss(
            "gltf.vrm_null_array",
            format!("omitted {name} fields with null array elements"),
        )?;
    }
    Ok(payload)
}

#[derive(Default)]
struct RemovedFields {
    extensions: bool,
    arrays_with_nulls: bool,
}

fn retain_value(
    value: &mut Value,
    custom_path: Option<&[&str]>,
    removed: &mut RemovedFields,
) -> bool {
    match value {
        Value::Object(fields) => {
            // JsonCheck treats keys in the custom expression map as expression names.
            let custom_names = matches!(custom_path, Some([]));
            fields.retain(|key, child| {
                if !custom_names {
                    match key.as_str() {
                        "extras" => return true,
                        "extensions" => {
                            removed.extensions = true;
                            return false;
                        }
                        _ => {}
                    }
                }
                let remaining_path = match custom_path {
                    Some([field, rest @ ..]) if key == *field => Some(rest),
                    _ => None,
                };
                retain_value(child, remaining_path, removed)
            });
            true
        }
        Value::Array(items) => {
            // Drop the containing field to preserve array indices.
            let mut keep = true;
            for item in items {
                keep &= retain_value(item, None, removed);
            }
            removed.arrays_with_nulls |= !keep;
            keep
        }
        Value::Null => false,
        _ => true,
    }
}
