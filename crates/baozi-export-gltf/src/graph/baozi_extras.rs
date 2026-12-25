use baozi_core::{AnimationMarker, GeometryRoleFlags as Roles};
use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value, json};

use crate::{metadata_value, object_extras};

pub(super) fn write_node(node: &mut Map<String, Value>, site: bool) {
    // Regenerate the reserved field from the scene's typed data.
    if let Some(Value::Object(extras)) = node.get_mut("extras")
        && extras.remove("baozi").is_some()
        && extras.is_empty()
    {
        node.remove("extras");
    }
    if site {
        object_extras(node).insert("baozi".into(), json!({"v": 1, "site": true}));
    }
}

pub(super) fn write_roles(node: &mut Map<String, Value>, roles: Roles) {
    if roles == Roles::SOLID_DEFAULT || roles == Roles::STRUCTURAL_VISUAL {
        return;
    }
    let names: Vec<_> = [
        (Roles::VISUAL, "visual"),
        (Roles::COLLIDER, "collider"),
        (Roles::STRUCTURAL_MASS, "mass"),
        (Roles::MANUFACTURABLE, "manufacturable"),
    ]
    .into_iter()
    .filter_map(|(flag, name)| roles.contains(flag).then_some(name))
    .collect();
    let payload = object_extras(node)
        .entry("baozi")
        .or_insert_with(|| json!({"v": 1}));
    payload["roles"] = json!(names);
}

pub(crate) fn write_animation_markers(
    ctx: &mut ExportContext<'_>,
    animation: &mut Map<String, Value>,
    markers: &[AnimationMarker],
) -> Result<(), ExportError> {
    // Regenerate the reserved `extras.baozi` object from typed animation markers.
    if let Some(Value::Object(extras)) = animation.get_mut("extras")
        && extras.remove("baozi").is_some()
        && extras.is_empty()
    {
        animation.remove("extras");
    }
    if markers.is_empty() {
        return Ok(());
    }
    let mut rows = Vec::with_capacity(markers.len());
    for marker in markers {
        ctx.check_cancelled()?;
        let mut entry = Map::new();
        entry.insert("name".into(), json!(marker.name));
        entry.insert("time".into(), json!(marker.time));
        if let Some(duration) = marker.duration {
            entry.insert("duration".into(), json!(duration));
        }
        if !marker.metadata.is_empty() {
            let mut meta = Map::new();
            for (k, v) in &marker.metadata {
                meta.insert(k.clone(), metadata_value(ctx, v)?);
            }
            entry.insert("metadata".into(), Value::Object(meta));
        }
        rows.push(Value::Object(entry));
    }
    object_extras(animation).insert("baozi".into(), json!({"v": 1, "markers": rows}));
    Ok(())
}
