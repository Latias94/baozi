use std::collections::BTreeSet;

use baozi_model::recipe::NodeDef;
use serde_json::{Value, json};

use crate::registry::Dimension;

use super::{entries, parse_patch_value};

#[test]
fn every_node_example_roundtrips_and_required_fields_are_enforced() {
    let entries = entries();
    let mut expected: BTreeSet<_> = [
        "box",
        "chamfered_box",
        "cylinder",
        "cone",
        "sphere",
        "capsule",
        "torus",
        "extrude",
        "revolve",
        "sweep",
        "loft",
        "shell",
        "deform",
        "bevel_edges",
        "subdivide",
        "transform",
        "mirror",
        "paint_material",
        "tag_faces",
        "array_linear",
        "array_radial",
        "define_sockets",
        "boolean",
        "group",
        "place_on_top",
        "attach_socket",
        "external_part",
        "external_solid",
    ]
    .into_iter()
    .collect();
    let mut names = BTreeSet::new();
    for entry in entries {
        assert!(names.insert(entry.name), "duplicate node {}", entry.name);
        assert_eq!(entry.schema["properties"]["op"]["const"], entry.name);
        let node: NodeDef = serde_json::from_value(entry.example.clone())
            .unwrap_or_else(|error| panic!("node {}: {error}", entry.name));
        assert!(
            expected.remove(tag(&node)),
            "missing or unexpected {}",
            entry.name
        );
        assert_eq!(tag(&node), entry.name);
        let encoded = serde_json::to_value(&node).unwrap();
        let decoded: NodeDef = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(decoded).unwrap(),
            encoded,
            "{}",
            entry.name
        );

        for field in &entry.fields {
            assert_eq!(
                entry.schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field.path)),
                field.required
            );
            if field.required {
                let mut invalid = entry.example.clone();
                assert!(
                    invalid
                        .as_object_mut()
                        .unwrap()
                        .remove(field.path)
                        .is_some()
                );
                assert!(
                    serde_json::from_value::<NodeDef>(invalid).is_err(),
                    "{} accepted missing {}",
                    entry.name,
                    field.path
                );
            }
        }
        let mut invalid = entry.example;
        invalid["unknown"] = json!(true);
        assert!(
            serde_json::from_value::<NodeDef>(invalid).is_err(),
            "{}",
            entry.name
        );
    }
    assert!(expected.is_empty(), "unregistered variants: {expected:?}");
}

#[test]
fn recursive_node_schema_drives_cli_unit_parsing() {
    let node = |value: Value| serde_json::from_value::<NodeDef>(value).unwrap();
    let body = node(json!({"op":"box","size":[1,2,3]}));
    let entries = entries();
    let body_entry = entries.iter().find(|entry| entry.name == "box").unwrap();
    assert_eq!(body_entry.fields[0].dimension, Dimension::LengthMeters);
    assert_eq!(
        body_entry.schema["properties"]["size"]["items"]["x-baozi-unit"],
        "m"
    );
    assert_eq!(
        parse_patch_value(&body, "/size/0", "25mm").unwrap(),
        json!(0.025)
    );
    assert_eq!(
        parse_patch_value(&body, "size.1", "25cm").unwrap(),
        json!(0.25)
    );
    assert_eq!(
        parse_patch_value(&body, "/size/2", "2in").unwrap(),
        json!(0.0508)
    );
    assert!(parse_patch_value(&body, "/size/3", "1m").is_err());

    let group =
        node(json!({"op":"group","children":[{"source":"body","children":[{"source":"body"}]}]}));
    let path = "/children/0/children/0";
    assert_eq!(
        parse_patch_value(&group, &format!("{path}/transform/translate/1"), "1m").unwrap(),
        json!(1.0)
    );
    assert!(parse_patch_value(&group, &format!("{path}/transform/rotate_deg/1"), "25mm").is_err());
    assert!(parse_patch_value(&group, &format!("{path}/transform/scale/1"), "25mm").is_err());
    assert_eq!(
        parse_patch_value(&group, &format!("{path}/source"), "25mm").unwrap(),
        json!("25mm")
    );

    let paint = node(
        json!({"op":"paint_material","source":"body","material":"black","selector":{
            "not":{"and":[{"in_box":{"min":[0,0,0],"max":[1,1,1]}},{"facing":{"dir":[0,1,0],"angle_tol_deg":5}}]}
        }}),
    );
    assert_eq!(
        parse_patch_value(&paint, "/selector/not/and/0/in_box/max/2", "50cm").unwrap(),
        json!(0.5)
    );
    assert!(parse_patch_value(&paint, "/selector/not/and/1/facing/angle_tol_deg", "50cm").is_err());
}

fn tag(value: &NodeDef) -> &'static str {
    match value {
        NodeDef::Box { .. } => "box",
        NodeDef::ChamferedBox { .. } => "chamfered_box",
        NodeDef::Cylinder { .. } => "cylinder",
        NodeDef::Cone { .. } => "cone",
        NodeDef::Sphere { .. } => "sphere",
        NodeDef::Capsule { .. } => "capsule",
        NodeDef::Torus { .. } => "torus",
        NodeDef::Extrude { .. } => "extrude",
        NodeDef::Revolve { .. } => "revolve",
        NodeDef::Sweep { .. } => "sweep",
        NodeDef::Loft { .. } => "loft",
        NodeDef::Shell { .. } => "shell",
        NodeDef::Deform { .. } => "deform",
        NodeDef::BevelEdges { .. } => "bevel_edges",
        NodeDef::Subdivide { .. } => "subdivide",
        NodeDef::Transform { .. } => "transform",
        NodeDef::Mirror { .. } => "mirror",
        NodeDef::PaintMaterial { .. } => "paint_material",
        NodeDef::TagFaces { .. } => "tag_faces",
        NodeDef::ArrayLinear { .. } => "array_linear",
        NodeDef::ArrayRadial { .. } => "array_radial",
        NodeDef::DefineSockets { .. } => "define_sockets",
        NodeDef::Boolean { .. } => "boolean",
        NodeDef::Group { .. } => "group",
        NodeDef::PlaceOnTop { .. } => "place_on_top",
        NodeDef::AttachSocket { .. } => "attach_socket",
        NodeDef::ExternalPart { .. } => "external_part",
        NodeDef::ExternalSolid { .. } => "external_solid",
    }
}
