use baozi_core::GeometryRoleFlags as Roles;
use serde_json::{Map, Value, json};

use crate::object_extras;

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
