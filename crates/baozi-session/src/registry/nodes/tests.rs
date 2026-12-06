use std::collections::BTreeSet;

use baozi_model::recipe::text::{TextParseBudget, format_recipe_bzi, parse_recipe_bzi};
use baozi_model::recipe::{NodeDef, TemplateBudget};
use baozi_model::{ModelBudget, Recipe};
use serde_json::{Value, json};

use crate::edit::tests::{revision, run};
use crate::registry::{Dimension, describe};

use super::{entries, parse_patch_value};

#[test]
fn every_node_example_roundtrips_and_required_fields_are_enforced() {
    let entries = entries();
    let upsert = describe(Some("upsert_def")).unwrap();
    let upsert_variants = upsert["edit_ops"][0]["schema"]["$defs"]["node"]["oneOf"]
        .as_array()
        .unwrap();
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
        "condition_external",
        "fit_bounds",
        "collision_proxy",
    ]
    .into_iter()
    .collect();
    let mut names = BTreeSet::new();
    assert_eq!(upsert_variants.len(), expected.len());
    assert_eq!(entries.len(), expected.len());
    for (entry, upsert_variant) in entries.into_iter().zip(upsert_variants) {
        assert!(names.insert(entry.name), "duplicate node {}", entry.name);
        assert_eq!(entry.schema["properties"]["op"]["const"], entry.name);
        let mut node_schema = entry.schema.clone();
        node_schema.as_object_mut().unwrap().remove("$defs");
        assert_eq!(*upsert_variant, node_schema);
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

        for field in entry
            .fields
            .iter()
            .filter(|field| !field.path.contains('.'))
        {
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
fn every_node_example_roundtrips_through_bzi_text_with_the_same_recipe_identity() {
    let mut defs = entries()
        .into_iter()
        .map(|entry| (entry.name.to_owned(), entry.example))
        .collect::<serde_json::Map<_, _>>();
    assert_eq!(
        defs.len(),
        31,
        "expected one example per Recipe v1 operation"
    );
    for name in ["body", "cap", "tool"] {
        defs.insert(name.into(), json!({"op": "box", "size": [1, 1, 1]}));
    }
    defs.insert(
        "scan".into(),
        json!({"op": "external_part", "logical_ref": "parts/scan.glb"}),
    );
    let json = json!({"schema_version": 1, "defs": defs, "materials": {"steel": {}}});
    let model_budget = ModelBudget::default();
    let text_budget = TextParseBudget::default();
    let recipe =
        Recipe::from_json_bounded(&serde_json::to_vec(&json).unwrap(), &model_budget).unwrap();
    let text = format_recipe_bzi(&recipe, &model_budget, &text_budget).unwrap();
    let reparsed = parse_recipe_bzi(
        &text,
        &model_budget,
        &text_budget,
        &TemplateBudget::default(),
    )
    .unwrap()
    .resolved
    .recipe;
    assert_eq!(
        reparsed.to_canonical_json().unwrap(),
        recipe.to_canonical_json().unwrap()
    );
    assert_eq!(reparsed.digest().unwrap(), recipe.digest().unwrap());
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

#[test]
fn kitbash_describe_exposes_step_tags_defaults_and_nested_dimensions() {
    let entry = describe(Some("condition_external")).unwrap();
    let condition = &entry["node_ops"][0];
    let steps = &condition["schema"]["properties"]["steps"];
    assert_eq!(steps["minItems"], 1);
    assert_eq!(steps["maxItems"], 32);
    let variants = steps["items"]["oneOf"].as_array().unwrap();
    let example = condition["example"]["steps"].as_array().unwrap();
    assert_eq!(variants.len(), 5);
    assert_eq!(example.len(), variants.len());
    for (schema, step) in variants.iter().zip(example) {
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["properties"]["step"]["const"], step["step"]);
        let mut invalid = step.clone();
        invalid["unknown"] = json!(true);
        assert!(
            serde_json::from_value::<NodeDef>(json!({
                "op": "condition_external", "source": "part", "steps": [invalid]
            }))
            .is_err()
        );
    }
    let simplify = &variants[3]["properties"];
    let normals = &variants[4]["properties"];
    assert_eq!(simplify["lock_boundaries"]["default"], true);
    assert_eq!(simplify["lock_seams"]["default"], true);
    assert_eq!(normals["overwrite_existing"]["default"], false);
    assert_eq!(normals["recompute_tangents"]["default"], false);
    assert_eq!(
        normals["smooth_angle_deg"]["anyOf"][0]["x-baozi-unit"],
        "deg"
    );
    for (path, dimension) in [
        ("steps.*.target_ratio", Dimension::Unitless),
        ("steps.*.target_triangles", Dimension::Count),
        ("steps.*.max_error", Dimension::Other),
        ("steps.*.smooth_angle_deg", Dimension::AngleDegrees),
    ] {
        let field = condition["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|field| field["path"] == path)
            .unwrap_or_else(|| panic!("missing field metadata for {path}"));
        assert_eq!(field["dimension"], json!(dimension));
        assert_eq!(field["nullable"], true);
    }
}

#[test]
fn kitbash_patch_values_use_length_units_only_on_meter_fields() {
    let node = |value| serde_json::from_value::<NodeDef>(value).unwrap();
    let fit = node(json!({"op": "fit_bounds", "source": "body", "fit_box_m": [1, 2, 3]}));
    let proxy = node(json!({"op": "collision_proxy", "source": "fit"}));
    for (definition, path) in [
        (&fit, "target_extent_m"),
        (&fit, "/fit_box_m/1"),
        (&proxy, "margin_m"),
    ] {
        assert_eq!(
            parse_patch_value(definition, path, "25mm").unwrap(),
            json!(0.025)
        );
    }
    assert_eq!(
        parse_patch_value(&fit, "target_extent_m", "null").unwrap(),
        Value::Null
    );
    for (op, fields) in [
        ("fit_bounds", &["target_extent_m", "fit_box_m"][..]),
        ("collision_proxy", &["margin_m"][..]),
    ] {
        let description = describe(Some(op)).unwrap();
        let metadata = description["node_ops"][0]["fields"].as_array().unwrap();
        for field in fields {
            assert!(metadata.iter().any(|metadata| {
                metadata["path"] == *field
                    && metadata["dimension"] == json!(Dimension::LengthMeters)
            }));
        }
    }

    let cleanup = node(
        json!({"op": "condition_external", "source": "part", "steps": [
            {"step": "simplify", "target_ratio": 0.5}, {"step": "recompute_normals"}
        ]}),
    );
    for (path, input, expected) in [
        ("steps.0.max_error", "0.125", json!(0.125)),
        ("/steps/0/target_ratio", "0.75", json!(0.75)),
        ("/steps/1/smooth_angle_deg", "30", json!(30)),
    ] {
        assert_eq!(parse_patch_value(&cleanup, path, input).unwrap(), expected);
        assert!(parse_patch_value(&cleanup, path, "25mm").is_err(), "{path}");
    }
    assert!(parse_patch_value(&cleanup, "steps.1.max_error", "0.1").is_err());
}

#[test]
fn kitbash_fields_can_be_updated_by_parameters_and_typed_patches() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": {
        "schema_version": 1,
        "params": {"error": {"type": "float", "default": 0.125}},
        "defs": {
            "part": {"op": "external_part", "logical_ref": "part.glb"},
            "cleanup": {"op": "condition_external", "source": "part", "steps": [
                {"step": "simplify", "target_triangles": 100, "max_error": {"$param": "error"}}
            ]},
            "fit": {"op": "fit_bounds", "source": "cleanup", "fit_box_m": [1, 2, 3]}
        }
    }}]));
    let updated = run(
        json!([{"op": "set_param", "name": "error", "value": 0.25}]),
        Some(&baseline),
    )
    .unwrap();
    let cleanup = serde_json::to_value(&updated.recipe.defs["cleanup"]).unwrap();
    assert_eq!(cleanup["steps"][0]["max_error"], 0.25);

    let value = parse_patch_value(&updated.recipe.defs["fit"], "/fit_box_m/1", "25cm").unwrap();
    let patched = run(
        json!([{"op": "patch_def_field", "name": "fit", "path": "/fit_box_m/1", "value": value}]),
        Some(&baseline),
    )
    .unwrap();
    let fit = serde_json::to_value(&patched.recipe.defs["fit"]).unwrap();
    assert_eq!(fit["fit_box_m"], json!([1.0, 0.25, 3.0]));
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
        NodeDef::ConditionExternal { .. } => "condition_external",
        NodeDef::FitBounds { .. } => "fit_bounds",
        NodeDef::CollisionProxy { .. } => "collision_proxy",
    }
}
