use baozi_core::Scene;
use serde_json::Value;

use super::{Builder, extension, graph::Graph, metadata_value, object_extras};
use crate::ExportError;

const AVATAR: &str = "VRMC_vrm";
const SPRING: &str = "VRMC_springBone";
const CONSTRAINT: &str = "VRMC_node_constraint";

pub(super) fn write(
    builder: &mut Builder<'_, '_>,
    scene: &Scene,
    graph: &mut Graph,
) -> Result<(), ExportError> {
    let Some(metadata) = scene.metadata.get("vrm") else {
        return Ok(());
    };
    let metadata = metadata_value(builder.ctx, metadata)?;
    let projection = &metadata["projection"];
    let node_count = scene.nodes.len();
    let materials = scene.materials.len();
    let node = |value: &Value| mapped(value, &projection["nodes"], node_count);
    let material = |value: &Value| mapped(value, &projection["materials"], materials);
    let mut detached = serde_json::Map::new();

    if let Some(source) = metadata.get("avatar") {
        let mut avatar = clean_payload(builder, source, AVATAR)?;
        let mut removed = false;
        if let Some(meta) = avatar.get_mut("meta").and_then(Value::as_object_mut)
            && let Some(thumbnail) = meta.get_mut("thumbnailImage")
            && !remap(thumbnail, |value| {
                mapped(value, &projection["images"], builder.image_ids.len())
                    .and_then(|index| builder.image_ids[index])
            })
        {
            removed = true;
            meta.remove("thumbnailImage");
        }
        let valid_bones = avatar
            .pointer_mut("/humanoid/humanBones")
            .and_then(Value::as_object_mut)
            .is_some_and(|bones| {
                bones
                    .values_mut()
                    .all(|bone| remap_member(bone, "node", node))
            });
        if valid_bones && version_one(&avatar) && avatar.get("meta").is_some_and(Value::is_object) {
            removed |= retain(&mut avatar, "/firstPerson/meshAnnotations", |annotation| {
                remap_member(annotation, "node", node)
                    && reference(annotation, "node")
                        .is_some_and(|index| graph.nodes[index].contains_key("mesh"))
            });
            for group in ["/expressions/preset", "/expressions/custom"] {
                if let Some(expressions) = avatar.pointer_mut(group).and_then(Value::as_object_mut)
                {
                    for expression in expressions.values_mut() {
                        removed |= retain(expression, "/morphTargetBinds", |bind| {
                            remap_member(bind, "node", node)
                                && reference(bind, "node").is_some_and(|index| {
                                    let Some(mesh) =
                                        graph.nodes[index].get("mesh").and_then(self::index)
                                    else {
                                        return false;
                                    };
                                    reference(bind, "index").is_some_and(|target| {
                                        builder.root["meshes"][mesh]["weights"]
                                            .get(target)
                                            .is_some_and(Value::is_number)
                                    })
                                })
                        });
                        for field in ["/materialColorBinds", "/textureTransformBinds"] {
                            removed |= retain(expression, field, |bind| {
                                remap_member(bind, "material", material)
                            });
                        }
                    }
                }
            }
            if removed {
                builder.ctx.warn_loss("gltf.vrm_avatar_reference", "omitted VRM thumbnail, expression, or first-person references missing from the exported scene")?;
            }
            builder.root_extension(AVATAR, avatar);
        } else {
            builder.ctx.warn_loss(
                "gltf.vrm_avatar",
                "VRM avatar data could not be emitted with a complete humanoid projection",
            )?;
            detached.insert("avatar".into(), source.clone());
        }
    }
    if let Some(source) = metadata.get("springBone") {
        let mut spring = clean_payload(builder, source, SPRING)?;
        let valid_colliders = all(&mut spring, "/colliders", |collider| {
            remap_member(collider, "node", node)
        });
        let valid_springs = all(&mut spring, "/springs", |spring| {
            spring
                .get_mut("center")
                .is_none_or(|center| remap(center, node))
                && all(spring, "/joints", |joint| remap_member(joint, "node", node))
        });
        if version_one(&spring) && valid_colliders && valid_springs {
            builder.root_extension(SPRING, spring);
        } else {
            builder.ctx.warn_loss(
                "gltf.vrm_spring",
                "VRM spring data refers to nodes outside the exported scene",
            )?;
            detached.insert("springBone".into(), source.clone());
        }
    }
    if let Some(constraints) = metadata.get("nodeConstraints").and_then(Value::as_object) {
        for (key, raw) in constraints {
            let mut payload = clean_payload(builder, raw, CONSTRAINT)?;
            let target = key
                .parse::<u32>()
                .ok()
                .and_then(|value| node(&Value::from(value)));
            let path = [
                "/constraint/roll",
                "/constraint/aim",
                "/constraint/rotation",
            ]
            .into_iter()
            .find(|path| payload.pointer(path).is_some_and(|value| !value.is_null()));
            let valid = version_one(&payload)
                && path
                    .and_then(|path| payload.pointer_mut(path))
                    .is_some_and(|constraint| remap_member(constraint, "source", node));
            if let Some(target) = target.filter(|_| valid) {
                builder.extend(CONSTRAINT);
                extension(&mut graph.nodes[target], CONSTRAINT, payload);
            } else {
                builder.ctx.warn_loss(
                    "gltf.vrm_constraint",
                    "omitted a VRM constraint that refers to a node outside the exported scene",
                )?;
            }
        }
    }
    if !detached.is_empty() {
        object_extras(&mut builder.root).insert("baoziVrmMetadata".into(), Value::Object(detached));
    }
    Ok(())
}

fn clean_payload(
    builder: &mut Builder<'_, '_>,
    source: &Value,
    name: &str,
) -> Result<Value, ExportError> {
    let mut payload = source.clone();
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

fn version_one(payload: &Value) -> bool {
    payload.get("specVersion").and_then(Value::as_str) == Some("1.0")
}

fn mapped(value: &Value, projection: &Value, count: usize) -> Option<usize> {
    let source = index(value)?;
    let projected = index(projection.get(source.to_string())?)?;
    (projected < count).then_some(projected)
}

fn index(value: &Value) -> Option<usize> {
    if let Some(number) = value.as_u64() {
        usize::try_from(number).ok()
    } else {
        let number = value.as_f64()?;
        (number >= 0.0 && number <= f64::from(u32::MAX) && number.fract() == 0.0)
            .then_some(number as usize)
    }
}

fn reference(value: &Value, field: &str) -> Option<usize> {
    index(value.get(field)?)
}

fn remap(value: &mut Value, project: impl Fn(&Value) -> Option<usize>) -> bool {
    if let Some(mapped) = project(value) {
        *value = Value::from(mapped);
        true
    } else {
        false
    }
}

fn remap_member(value: &mut Value, name: &str, project: impl Fn(&Value) -> Option<usize>) -> bool {
    value
        .get_mut(name)
        .is_some_and(|value| remap(value, project))
}

fn retain(value: &mut Value, path: &str, mut predicate: impl FnMut(&mut Value) -> bool) -> bool {
    let Some(values) = value.pointer_mut(path).and_then(Value::as_array_mut) else {
        return false;
    };
    let previous = values.len();
    values.retain_mut(&mut predicate);
    values.len() != previous
}

fn all(value: &mut Value, path: &str, predicate: impl FnMut(&mut Value) -> bool) -> bool {
    value
        .pointer_mut(path)
        .and_then(Value::as_array_mut)
        .is_none_or(|items| items.iter_mut().all(predicate))
}
