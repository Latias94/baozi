use std::fmt::Write as _;

use baozi_model::ModelBudget;
use baozi_model::recipe::text::{TextParseBudget, parse_recipe_bzi};
use baozi_model::recipe::{NodeDef, TemplateBudget, metadata};
use baozi_session::{apply_patch_def_field, registry};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[test]
fn node_catalog_matches_model_metadata_in_order() {
    let nodes = registry::node_ops();
    let descriptors = metadata::node_ops();
    assert_eq!(nodes.len(), 40);
    assert_eq!(nodes.len(), descriptors.len());
    for (operation, descriptor) in nodes.iter().zip(descriptors) {
        assert_eq!(operation.name, descriptor.name);
        let node: NodeDef = serde_json::from_value(operation.example.clone()).unwrap();
        assert_eq!(metadata::node_op_for_def(&node), descriptor);
        let top_level_paths: Vec<_> = operation
            .fields
            .iter()
            .filter(|field| !field.path.contains('.'))
            .map(|field| field.path)
            .collect();
        let descriptor_names: Vec<_> = descriptor.fields.iter().map(|field| field.name).collect();
        assert_eq!(top_level_paths, descriptor_names, "{}", operation.name);
    }
}

#[test]
fn operations_match_the_registry_snapshots() {
    let actual = [
        ("node_ops", registry::node_ops()),
        ("edit_ops", registry::edit_ops()),
        ("tools", registry::tools()),
    ]
    .map(|(category, operations)| {
        let snapshot: Vec<_> = operations
            .iter()
            .map(|op| json!([op.name, op.fields, op.example, op.schema]))
            .collect();
        let bytes = serde_json::to_vec(&snapshot).unwrap();
        let mut hex = String::new();
        for byte in Sha256::digest(bytes) {
            write!(hex, "{byte:02x}").unwrap();
        }
        (category, hex)
    });
    assert_eq!(
        actual
            .each_ref()
            .map(|(category, hash)| (*category, hash.as_str())),
        [
            (
                "node_ops",
                "24a5c838f2474f17367fbe47cc896ba51576d433b98b9f3c2d5b46043ac00ceb"
            ),
            (
                "edit_ops",
                "18cab20e99aa83b62ef7e243d28fa2d04f2f93a82773f5fd69715b2a41d77a89"
            ),
            (
                "tools",
                "1dba2b6909a4a460521d8a06df506f6cdbd9d3f7dde792deac1756d7b5a42fa5"
            ),
        ]
    );
}

#[test]
fn describe_decal_aliases_match_project_decal() {
    let project_decal = registry::describe(Some("project_decal")).unwrap();
    for alias in ["decal_pattern", "mesh_card", "decal_card"] {
        assert_eq!(
            registry::describe(Some(alias)).unwrap(),
            project_decal,
            "{alias}"
        );
    }
}

#[test]
fn describe_sweep_exposes_legacy_and_tagged_paths_with_exclusive_scales() {
    let description = registry::describe(Some("sweep")).unwrap();
    let schema = &description["node_ops"][0]["schema"];
    let paths = schema["$defs"]["path"]["oneOf"].as_array().unwrap();
    assert_eq!(paths[0]["required"], json!(["points"]));
    assert_eq!(paths[0]["additionalProperties"], false);
    assert!(paths[0]["properties"].get("kind").is_none());
    for (path, kind) in paths[1..]
        .iter()
        .zip(["arc", "cubic_bezier", "catmull_rom", "polyline_3d"])
    {
        assert_eq!(path["properties"]["kind"]["const"], kind);
        assert_eq!(path["required"][0], "kind");
        assert_eq!(path["additionalProperties"], false);
    }
    assert_eq!(paths.len(), 5);
    let scales = &schema["allOf"][0]["not"]["allOf"];
    assert_eq!(scales[0]["required"], json!(["scale_end"]));
    assert_eq!(scales[1]["required"], json!(["profile_scale_curve"]));
    assert_eq!(
        scales[1]["properties"]["profile_scale_curve"]["not"],
        json!({"type":"null"})
    );
}

#[test]
fn describe_skeleton_hull_projects_joint_units_and_defaults() {
    let description = registry::describe(Some("skeleton_hull")).unwrap();
    let op = &description["node_ops"][0];
    let schema = &op["schema"];
    assert_eq!(schema["required"], json!(["op", "nodes"]));
    let fields = &schema["properties"];
    assert_eq!(fields["nodes"]["minItems"], 2);
    assert_eq!(
        fields["nodes"]["items"]["$ref"],
        "#/$defs/skeleton_hull_node"
    );
    assert_eq!(
        fields["segments"],
        json!({"type": "integer", "minimum": 4.0, "maximum": 32.0, "default": 8})
    );
    assert_eq!(fields["cap_style"]["enum"], json!(["flat", "domed"]));
    assert_eq!(fields["cap_style"]["default"], "flat");
    let joint = &schema["$defs"]["skeleton_hull_node"];
    assert_eq!(joint["required"], json!(["id", "position", "radius"]));
    let fields = &joint["properties"];
    assert_eq!(fields["parent"]["anyOf"][1], json!({"type": "null"}));
    for (field, size) in [("position", 3), ("radius", 2)] {
        assert_eq!(fields[field]["minItems"], size);
        assert_eq!(fields[field]["maxItems"], size);
        assert_eq!(fields[field]["items"]["x-baozi-unit"], "m");
    }
    assert_eq!(fields["radius"]["items"]["exclusiveMinimum"], 0.0);
    assert_eq!(fields["roll_deg"]["x-baozi-unit"], "deg");
    assert_eq!(fields["roll_deg"]["default"], 0.0);

    let def: NodeDef = serde_json::from_value(op["example"].clone()).unwrap();
    let patch = registry::parse_patch_value(&def, "/nodes/1/radius/0", "25mm").unwrap();
    assert_eq!(patch, json!(0.025));
}

#[test]
fn legacy_patch_lengths_keep_their_bits_and_reject_invalid_indices() {
    let node: NodeDef = serde_json::from_value(json!({"op":"box","size":[1,1,1]})).unwrap();
    for input in ["9mm", "9 mm"] {
        let value = registry::parse_patch_value(&node, "/size/0", input).unwrap();
        assert_eq!(value.as_f64().unwrap().to_bits(), 0x3f82_6e97_8d4f_df3c);
        let mut patched = node.clone();
        apply_patch_def_field(&mut patched, "/size/0", value).unwrap();
        let NodeDef::Box { size } = patched else {
            unreachable!()
        };
        assert_eq!(size[0].to_bits(), 0x3f82_6e97_8d4f_df3c);
    }
    for path in ["/size/00", "/size/+1", "/size/-1", "/size/3", "/size/+"] {
        assert!(
            registry::parse_patch_value(&node, path, "9mm").is_err(),
            "{path}"
        );
    }
    let parsed = parse_recipe_bzi(
        "bzi 1\npart = box(9mm, 1, 1)\n",
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    let NodeDef::Box { size } = parsed.resolved.recipe.defs["part"] else {
        unreachable!()
    };
    assert_eq!(size[0].to_bits(), 0x3f82_6e97_8d4f_df3b);
}

#[test]
fn describe_align_requires_at_least_one_non_null_axis() {
    let description = registry::describe(Some("align")).unwrap();
    let schema = &description["node_ops"][0]["schema"];
    assert_eq!(schema["required"], json!(["op", "source", "target"]));
    let choices = ["x", "y", "z"]
        .map(|axis| json!({"required": [axis], "properties": {(axis): {"not": {"type": "null"}}}}));
    assert_eq!(schema["anyOf"], json!(choices));
}

#[test]
fn describe_replacement_accepts_object_or_string_and_exposes_parameter_shapes() {
    let description = registry::describe(Some("replace_recipe")).unwrap();
    let recipe = &description["edit_ops"][0]["schema"]["properties"]["recipe"];
    let choices = recipe["anyOf"].as_array().unwrap();
    let [object, string] = choices.as_slice() else {
        panic!("expected only object and string recipe shapes");
    };
    assert_eq!(object["type"], "object");
    assert_eq!(string, &json!({"type": "string"}));
    let parameters = object["properties"]["params"]["additionalProperties"]["oneOf"]
        .as_array()
        .unwrap();
    let float = parameters
        .iter()
        .find(|schema| schema["properties"]["type"]["const"] == "float")
        .unwrap();
    assert_eq!(float["properties"]["default"]["type"], "number");
    assert_eq!(float["properties"]["default"]["x-baozi-unit"], "unitless");
    assert!(!parameters.iter().any(|schema| matches!(
        schema["properties"]["type"]["const"].as_str(),
        Some("length" | "angle")
    )));
}

#[test]
fn describe_placement_exposes_site_inertia_and_actuator_fields() {
    let description = registry::describe(Some("upsert_root")).unwrap();
    let placement = &description["edit_ops"][0]["schema"]["$defs"]["placement"]["properties"];
    let rigid_body = &placement["rigid_body"]["anyOf"][0];
    assert_eq!(
        rigid_body["properties"]["virtual_inertia"],
        json!({ "type": "boolean", "default": false })
    );
    assert_eq!(rigid_body["required"], json!(["kind"]));
    assert_eq!(placement["site"]["type"], "boolean");
    assert_eq!(placement["site"]["default"], false);

    let revolute = &placement["joint"]["anyOf"][0]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|joint| joint["properties"]["kind"]["const"] == "revolute")
        .unwrap()["properties"];
    let armature = &revolute["armature"]["anyOf"][0];
    assert_eq!(armature["minimum"], 0.0);
    assert!(armature["description"].as_str().unwrap().contains("kg·m²"));
    let actuator = &revolute["actuator"]["anyOf"][0];
    assert_eq!(actuator["required"], json!(["mode"]));
    let fields = &actuator["properties"];
    assert_eq!(
        fields["mode"]["enum"],
        json!(["passive", "position", "velocity", "torque"])
    );
    for (field, unit) in [
        ("kp", "Nm/rad"),
        ("kd", "Nms/rad"),
        ("effort", "Nm"),
        ("gear", "nonzero"),
    ] {
        let slot = &fields[field]["anyOf"][0];
        assert_eq!(slot["type"], "number");
        assert!(slot["description"].as_str().unwrap().contains(unit));
    }
}

#[test]
fn describe_exposes_named_morphs_and_the_exclusive_external_skin_source() {
    let placement = registry::describe(Some("upsert_root")).unwrap();
    let defs = &placement["edit_ops"][0]["schema"]["$defs"];
    let overrides = &defs["placement"]["properties"]["morph_weights"];
    assert_eq!(overrides["type"], "object");
    assert_eq!(overrides["additionalProperties"]["type"], "number");
    assert_eq!(
        overrides["additionalProperties"]["x-baozi-unit"],
        "unitless"
    );
    assert_eq!(overrides["default"], json!({}));
    let skin = &defs["skin"];
    assert_eq!(skin["required"], json!(["weights"]));
    assert_eq!(
        skin["properties"]["from_placement"]["anyOf"][0]["type"],
        "string"
    );
    assert_eq!(
        skin["properties"]["skin_index"]["anyOf"][0]["type"],
        "integer"
    );
    let choices = &skin["allOf"][0]["oneOf"];
    assert_eq!(choices[0]["required"], json!(["skeleton"]));
    assert_eq!(choices[1]["required"], json!(["from_placement"]));

    let animation = registry::describe(Some("upsert_animation")).unwrap();
    let variants = animation["edit_ops"][0]["schema"]["$defs"]["animation"]["properties"]["values"]
        ["oneOf"]
        .as_array()
        .unwrap();
    let morph = variants
        .iter()
        .find_map(|variant| variant["properties"].get("morph_weight"))
        .unwrap();
    assert_eq!(morph["required"], json!(["channel", "values"]));
    assert_eq!(morph["properties"]["channel"]["type"], "string");
    assert_eq!(morph["properties"]["values"]["items"]["type"], "number");
}

#[test]
fn describe_exposes_contact_friction_and_geometry_options() {
    let edit = registry::describe(Some("upsert_material")).unwrap();
    let material = &edit["edit_ops"][0]["schema"]["$defs"]["material"]["properties"];
    for name in ["torsional_friction", "rolling_friction"] {
        let slot = &material[name]["anyOf"][0];
        assert_eq!(slot["type"], "number");
        assert_eq!(slot["minimum"], 0.0);
    }
    for (op, flag) in [
        ("cylinder", "circumscribed"),
        ("face_feature", "allow_multi_region"),
    ] {
        let node = registry::describe(Some(op)).unwrap();
        let slot = &node["node_ops"][0]["schema"]["properties"][flag];
        assert_eq!(slot["type"], "boolean");
        assert_eq!(slot["default"], false);
    }
}

#[test]
fn describe_leaves_generic_float_overrides_without_a_fixed_unit() {
    let edit = registry::describe(Some("set_param")).unwrap();
    let variants = edit["edit_ops"][0]["schema"]["properties"]["value"]["anyOf"]
        .as_array()
        .unwrap();
    let float = variants
        .iter()
        .find(|slot| slot["type"] == "number")
        .unwrap();
    assert_eq!(float, &json!({"type": "number"}));
    let tagged_float = variants
        .iter()
        .filter_map(|slot| slot["oneOf"].as_array())
        .flatten()
        .find(|slot| slot["properties"]["kind"]["const"] == "float")
        .unwrap();
    assert_eq!(tagged_float["properties"]["value"], *float);
}

#[test]
fn describe_compile_profile_exposes_normal_weighting_and_its_legacy_default() {
    let edit = registry::describe(Some("set_compile_profile")).unwrap();
    let profile = &edit["edit_ops"][0]["schema"]["properties"]["profile"]["properties"];
    assert_eq!(
        profile["normal_weighting"],
        json!({
            "default": "triangle_area", "enum": ["triangle_area", "face_weighted"], "type": "string"
        })
    );
}

#[test]
fn describe_oscillation_amplitude_dispatches_units_from_the_channel() {
    let description = registry::describe(Some("upsert_motion")).unwrap();
    let motion = description["edit_ops"][0]["schema"]["$defs"]["motion"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schema| schema["properties"]["kind"]["const"] == "oscillate")
        .unwrap();
    assert_eq!(motion["properties"]["amplitude"]["type"], "number");
    assert_eq!(motion["properties"]["duration"]["x-baozi-unit"], "s");
    let unit_for = |channel: &str| {
        motion["allOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|branch| {
                branch["if"]["properties"]["channel"]["properties"]["kind"]["const"] == channel
            })
            .and_then(|branch| branch["then"]["properties"]["amplitude"]["x-baozi-unit"].as_str())
    };
    for (channel, unit) in [("rotate", "deg"), ("translate", "m"), ("scale", "unitless")] {
        assert_eq!(unit_for(channel), Some(unit));
    }
    let bounds = registry::describe(Some("paint_material")).unwrap();
    let selector = &bounds["node_ops"][0]["schema"]["$defs"]["face_selector"]["oneOf"];
    assert!(
        selector
            .as_array()
            .unwrap()
            .iter()
            .any(|branch: &Value| branch["properties"]["area_gt"]["x-baozi-unit"] == "m²")
    );
}
