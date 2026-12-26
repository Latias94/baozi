use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::check_recipe_graph;
use baozi_model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe};
use serde_json::{Value, json};

fn check(value: Value) -> Result<(), ModelError> {
    let recipe: Recipe = serde_json::from_value(value).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let diagnostics = check_recipe_graph(&recipe, &mut ledger, CsgControl::default())?;
    assert!(diagnostics.is_empty());
    assert_eq!(ledger.usage().vertices, 0);
    assert_eq!(ledger.usage().triangles, 0);
    assert_eq!(ledger.usage().textures, 0);
    Ok(())
}

fn rigged_recipe() -> Value {
    json!({
        "schema_version": 1,
        "defs": {"mesh": {"op": "box", "size": [1, 1, 1]}},
        "skeletons": {"rig": {"joints": [{"name": "tip", "parent": "base"}, {"name": "base"}]}},
        "roots": [{"source": "mesh", "name": "arm", "skin": {
            "skeleton": "rig", "weights": {"kind": "rigid", "joint": "base"}
        }}]
    })
}

fn track(target: &str) -> Value {
    json!({"target": target, "timestamps": [0, 1], "values": {"translation": [[0, 0, 0], [1, 0, 0]]}})
}

fn spin(target: &str) -> Value {
    json!({"kind": "spin", "target": target, "axis": [0, 1, 0], "start_time": 0,
        "duration": 1, "start_angle_deg": 0, "angle_deg": 90})
}

#[test]
fn checks_skeleton_parents_even_without_a_skin_placement() {
    let mut recipe = rigged_recipe();
    recipe["roots"] = json!([]);
    check(recipe.clone()).unwrap();
    recipe["skeletons"]["rig"]["joints"][0]["parent"] = json!("missing");
    let error = check(recipe.clone()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("unknown parent \"missing\""));
    recipe["skeletons"]["rig"]["joints"][0]["parent"] = json!("base");
    recipe["skeletons"]["rig"]["joints"][1]["parent"] = json!("tip");
    assert!(check(recipe).unwrap_err().message.contains("cycle"));
}

#[test]
fn validates_every_form_of_weight_joint_reference() {
    let mut recipe = rigged_recipe();
    check(recipe.clone()).unwrap();
    for weights in [
        json!({"kind": "rigid", "joint": "missing"}),
        json!({"kind": "axis_gradient", "axis": [0, 1, 0], "stops": [
            {"coord": 0, "joint": "base"}, {"coord": 1, "joint": "missing"}
        ]}),
        json!({"kind": "by_face_tag", "fallback_joint": "missing", "rules": {}}),
        json!({"kind": "by_face_tag", "fallback_joint": "base", "rules": {"unused": "missing"}}),
    ] {
        recipe["roots"][0]["skin"]["weights"] = weights;
        let error = check(recipe.clone()).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("unknown joint \"missing\""));
        assert_eq!(error.node.as_deref(), Some("arm"));
    }
}

#[test]
fn animation_and_motion_targets_resolve_against_the_placed_scene() {
    let mut recipe = rigged_recipe();
    recipe["defs"]["external"] = json!({"op": "external_part", "logical_ref": "missing.glb"});
    recipe["defs"]["assembly"] = json!({"op": "place_on_top", "target": "external", "child": "mesh",
        "target_name": "stand", "child_name": "lid"});
    recipe["defs"]["unused"] =
        json!({"op": "group", "children": [{"source": "mesh", "name": "ghost"}]});
    recipe["roots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source": "assembly", "children": [{"source": "mesh", "name": "knob"}]}));
    recipe["animations"] = json!([track("arm"), track("tip"), track("stand"), track("knob")]);
    recipe["motions"] = json!([spin("arm/base"), spin("lid")]);
    check(recipe.clone()).unwrap();

    recipe["animations"][0] = track("ghost");
    // A bare target can be a joint that will only be known when the asset is loaded.
    check(recipe.clone()).unwrap();
    let mut procedural = recipe.clone();
    procedural["defs"]["assembly"]["target"] = json!("mesh");
    assert_eq!(
        check(procedural).unwrap_err().kind,
        ModelErrorKind::UnknownReference
    );
    recipe["animations"][0] = track("arm");
    recipe["motions"][0] = spin("arm/missing");
    assert_eq!(
        check(recipe).unwrap_err().kind,
        ModelErrorKind::UnknownReference
    );
}

#[test]
fn rejects_ambiguous_joint_and_placement_targets() {
    let mut recipe = rigged_recipe();
    recipe["roots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source": "mesh", "name": "tip"}));
    recipe["animations"] = json!([track("tip")]);
    let error = check(recipe.clone()).unwrap_err();
    assert!(error.message.contains("ambiguous animation target \"tip\""));

    let mut second_skin = recipe["roots"][0].clone();
    second_skin["name"] = json!("other_arm");
    recipe["roots"][1] = second_skin;
    recipe["animations"] = json!([track("arm/tip")]);
    recipe["motions"] = json!([spin("tip")]);
    check(recipe.clone()).unwrap();

    let second_skin = recipe["roots"][1].take();
    recipe["roots"][1] = json!({"children": [second_skin]});
    let error = check(recipe.clone()).unwrap_err();
    assert!(error.message.contains("ambiguous joint target \"tip\""));
    recipe["motions"][0] = spin("other_arm/tip");
    check(recipe).unwrap();
}

#[test]
fn arrays_contribute_only_emitted_placements_and_expose_repeated_names() {
    let mut recipe = rigged_recipe();
    recipe["defs"]["group"] =
        json!({"op": "group", "children": [{"source": "mesh", "name": "copy"}]});
    recipe["defs"]["array"] =
        json!({"op": "array_linear", "source": "group", "count": 1, "step": [1, 0, 0]});
    recipe["defs"]["mirror"] = json!({"op": "mirror", "source": "array", "axis": "x"});
    recipe["roots"][0] = json!({"source": "mirror"});
    recipe["animations"] = json!([track("copy")]);
    check(recipe.clone()).unwrap();

    recipe["defs"]["array"]["count"] = json!(0);
    assert_eq!(
        check(recipe.clone()).unwrap_err().kind,
        ModelErrorKind::UnknownReference
    );
    recipe["defs"]["array"]["count"] = json!(1_000_000);
    assert_eq!(
        check(recipe).unwrap_err().kind,
        ModelErrorKind::DuplicateName
    );
}

#[test]
fn validates_mounts_and_references_without_resolving_assets() {
    let mut recipe = rigged_recipe();
    recipe["defs"]["external"] = json!({"op": "external_part", "logical_ref": "missing.glb"});
    recipe["defs"]["pinned"] = json!({"op": "define_sockets", "source": "external", "sockets": [
        {"name": "pin", "origin": [0, 0, 0], "up": [0, 1, 0], "forward": [0, 0, 1]}
    ]});
    recipe["defs"]["mounted"] = json!({"op": "attach_socket", "target": "pinned", "target_socket": {"named": "pin"},
        "child": "mesh", "child_socket": {"anchor": "center"}});
    recipe["roots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source": "mounted"}));
    check(recipe.clone()).unwrap();
    recipe["roots"][1]["attach"] = json!({"kind": "on_top"});
    assert_eq!(
        check(recipe.clone()).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    recipe["roots"][1]["attach"] = Value::Null;
    recipe["defs"]["mounted"]["target"] = json!("external");
    assert_eq!(
        check(recipe.clone()).unwrap_err().kind,
        ModelErrorKind::MissingSocket
    );
    recipe["defs"]["mounted"]["target"] = json!("pinned");
    recipe["materials"] = json!({"paint": {"base_color_texture": {"texture": "missing"}}});
    let error = check(recipe).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::UnknownReference);
    assert!(error.message.contains("unknown texture \"missing\""));
}

#[test]
fn rejects_structurally_incompatible_sources_without_geometry() {
    let mut recipe = rigged_recipe();
    recipe["defs"]["group"] = json!({"op": "group", "children": [{"source": "mesh"}]});
    recipe["roots"][0]["source"] = json!("group");
    check(recipe.clone()).unwrap();

    recipe["defs"]["external"] = json!({"op": "external_part", "logical_ref": "missing.glb"});
    recipe["defs"]["group"]["children"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source": "external"}));
    let error = check(recipe.clone()).unwrap_err();
    assert!(
        error
            .message
            .contains("skin binding requires compiled mesh geometry or a group of meshes")
    );

    recipe["roots"] = json!([]);
    recipe["defs"]["clean"] = json!({"op": "condition_external", "source": "mesh",
        "steps": [{"step": "remove_degenerates"}]});
    let error = check(recipe).unwrap_err();
    assert!(
        error
            .message
            .contains("condition_external requires an external scene")
    );
}

#[test]
fn session_metadata_preserves_override_dimension_and_cleanup_description() {
    use baozi_model::recipe::metadata::{
        FieldShape, RecordKind as R, ScalarWidth, ValueDimension, parameter_override, record,
    };

    let FieldShape::AnyOf(overrides) = parameter_override().shape else {
        panic!("missing override alternatives");
    };
    let float = overrides
        .iter()
        .find(|slot| slot.shape == FieldShape::Scalar(ScalarWidth::F64))
        .unwrap();
    assert_eq!(float.dimension, ValueDimension::Other);
    let tagged_float = record(R::TypedParamValue)
        .field(Some("float"), "value")
        .unwrap();
    assert_eq!(tagged_float.slot.dimension, ValueDimension::Other);
    let max_error = record(R::Cleanup)
        .field(Some("simplify"), "max_error")
        .unwrap();
    assert_eq!(
        max_error.slot.description,
        Some("Maximum error in source mesh-local units")
    );
}
