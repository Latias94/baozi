use super::*;
use baozi_model::ModelBudget;
use serde_json::json;

pub(crate) fn run(
    input: Value,
    baseline: Option<&RecipeRevision>,
) -> Result<EditCandidate, SessionError> {
    let ops = serde_json::from_value::<Vec<EditOp>>(input).unwrap();
    apply_ops(baseline, &ops, &SessionBudget::default(), None)
}

pub(crate) fn revision(input: Value) -> RecipeRevision {
    run(input, None)
        .unwrap()
        .finish(Default::default(), Default::default())
        .unwrap()
}

#[test]
fn replace_preserves_original_json_duplicate_keys_decimal_and_max_selector_depth() {
    let raw = r#"{ "schema_version":1, "defs": {"box": {"op":"box", "size":[0.10000000000000002, 1, 1]}}}"#;
    let op: EditOp =
        serde_json::from_str(&format!(r#"{{"recipe":{raw},"op":"replace_recipe"}}"#)).unwrap();
    assert!(serde_json::to_string(&op).unwrap().contains(raw));
    let candidate = apply_ops(None, &[op], &SessionBudget::default(), None).unwrap();
    let NodeDef::Box { size } = candidate.recipe.defs["box"] else {
        panic!("expected a box")
    };
    assert_eq!(size[0].to_bits(), 0.10000000000000002_f64.to_bits());

    let duplicate: EditOp = serde_json::from_str(
        r#"{"op":"replace_recipe","recipe":{"schema_version":1,"name":"first","name":"second"}}"#,
    )
    .unwrap();
    let error = apply_ops(None, &[duplicate], &SessionBudget::default(), None).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(error.message.contains("duplicate recipe key"));

    let selector = format!(r#"{}"all"{}"#, r#"{"not":"#.repeat(252), "}".repeat(252));
    let deep: EditOp = serde_json::from_str(&format!(r#"{{"recipe":{{"schema_version":1,"defs":{{"body":{{"op":"box","size":[1,1,1]}},"tagged":{{"op":"tag_faces","source":"body","selector":{selector},"tag":"part"}}}}}},"op":"replace_recipe"}}"#)).unwrap();
    apply_ops(None, &[deep], &SessionBudget::default(), None).unwrap();
}

#[test]
fn plain_parameter_edits_parse_the_original_numeric_tokens() {
    let expected = 0.967_668_123_640_407_3_f64;
    let ops: Vec<EditOp> = serde_json::from_str(
        r#"[
          {"op":"replace_recipe","recipe":{"schema_version":1},"params":{
            "float":0.9676681236404073458,"int":1,"uint":18446744073709551615,
            "bool":true,"text":"123","zero":-0
          }},
          {"op":"set_param","name":"float","value":0.9676681236404073458}
        ]"#,
    )
    .unwrap();
    let [
        EditOp::ReplaceRecipe { params, .. },
        EditOp::SetParam {
            value: ParamValue::Float(value),
            ..
        },
    ] = ops.as_slice()
    else {
        panic!("expected a recipe replacement and float parameter edit");
    };
    assert_eq!(value.to_bits(), expected.to_bits());
    let ParamValue::Float(replace_value) = params["float"] else {
        panic!("expected float override")
    };
    assert_eq!(replace_value.to_bits(), expected.to_bits());
    assert_eq!(params["int"], ParamValue::Int(1));
    assert_eq!(params["uint"], ParamValue::Uint(u64::MAX));
    assert_eq!(params["bool"], ParamValue::Bool(true));
    assert_eq!(params["text"], ParamValue::String("123".into()));
    let ParamValue::Float(zero) = params["zero"] else {
        panic!("expected negative float zero")
    };
    assert_eq!(zero.to_bits(), (-0.0_f64).to_bits());

    for invalid in ["null", "{}", "[]", "1e999"] {
        let set = format!(r#"{{"op":"set_param","name":"x","value":{invalid}}}"#);
        let replace = format!(
            r#"{{"op":"replace_recipe","recipe":{{"schema_version":1}},"params":{{"x":{invalid}}}}}"#
        );
        assert!(serde_json::from_str::<EditOp>(&set).is_err(), "{set}");
        assert!(
            serde_json::from_str::<EditOp>(&replace).is_err(),
            "{replace}"
        );
    }
}

#[test]
fn template_defaults_are_not_promoted_to_overrides_and_detachment_follows_batch_order() {
    let mut budget = SessionBudget::default();
    budget.templates = budget.templates.with_max_override_bytes(32);
    let initial = json!({"op":"replace_recipe","recipe": {
        "schema_version":1, "params": {
            "w":{"type":"float","default":1.0}, "z":{"type":"float","default":1.0},
            "unused":{"type":"string","default":"large default".repeat(100)}
        }, "defs":{"body":{"op":"box","size":[{"$param":"w"},1,{"$param":"z"}]}}
    }, "params":{"w":2.0}});
    let edits = serde_json::from_value::<Vec<EditOp>>(json!([
        initial,
        {"op":"set_param","name":"z","value":3.0},
        {"op":"set_compile_profile","profile":{"smooth_angle_deg":12}},
    ]))
    .unwrap();
    let compiled = apply_ops(None, &edits, &budget, None)
        .unwrap()
        .finish(Default::default(), Default::default())
        .unwrap();
    assert_eq!(
        compiled.param_overrides,
        BTreeMap::from([
            ("w".into(), ParamValue::Float(2.0)),
            ("z".into(), ParamValue::Float(3.0))
        ])
    );
    assert_eq!(compiled.resolved_params.len(), 3);
    assert_eq!(compiled.compile_profile.smooth_angle_deg, 12.0);
    let after = run(json!([
        {"op":"set_name","name":"detached"},
        {"op":"replace_recipe","recipe":{"schema_version":1,"defs":{"body":{"op":"box","size":[{"$expr":"2+3"},1,1]}}}},
        {"op":"set_name","name":"detached again"},
    ]), Some(&compiled)).unwrap();
    assert_eq!(
        after
            .diagnostics
            .iter()
            .filter(|d| d.code == "session.template_detached")
            .count(),
        1
    );
    let detached = after
        .finish(Default::default(), Default::default())
        .unwrap();
    assert!(detached.template_source_json.is_none());
    assert!(detached.param_overrides.is_empty() && detached.resolved_params.is_empty());
    assert_eq!(
        detached.checkout(true).unwrap_err().kind,
        SessionErrorKind::TemplateDetached
    );
    let error = run(
        json!([{"op":"set_param","name":"w","value":3.0}]),
        Some(&detached),
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::TemplateDetached);
}

#[test]
fn rename_rewrites_typed_edges_and_leaves_other_namespaces() {
    let baseline = revision(json!([{"op":"replace_recipe","recipe": {
        "schema_version":1,
        "materials":{"gear":{}},
        "skeletons":{"gear":{"joints":[{"name":"gear"}]}},
        "defs":{
            "gear":{"op":"box","size":[1,1,1]},
            "socketed":{"op":"define_sockets","source":"gear","sockets":[{"name":"gear","origin":[0,0,0],"up":[0,1,0],"forward":[0,0,1]}]},
            "pair":{"op":"attach_socket","target":"socketed","target_socket":{"named":"gear"},"child":"gear","child_socket":{"anchor":"bottom_center"},"child_name":"gear"},
            "stack":{"op":"place_on_top","target":"gear","child":"gear","target_name":"gear"},
            "boolean":{"op":"boolean","operation":"intersection","left":"gear","right":"gear"},
            "group":{"op":"group","children":[{"source":"gear","name":"gear","children":[{"source":"gear","material":"gear"}]}]}
        },
        "roots":[{"source":"gear","name":"gear","skin":{"skeleton":"gear","weights":{"kind":"rigid","joint":"gear"}}}],
        "animations":[{"target":"gear/gear","timestamps":[0,1],"values":{"scale":[[1,1,1],[1,1,1]]}}]
    }}]));
    let error = run(
        json!([{"op":"rename_def","from":"gear","to":"socketed","rewrite_refs":true}]),
        Some(&baseline),
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
    let error = run(
        json!([{"op":"rename_def","from":"gear","to":"drive.gear"}]),
        Some(&baseline),
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    let candidate = run(
        json!([{"op":"rename_def","from":"gear","to":"drive.gear","rewrite_refs":true}]),
        Some(&baseline),
    )
    .unwrap();
    let recipe = serde_json::to_value(&candidate.recipe).unwrap();
    assert_eq!(
        recipe["defs"]["group"]["children"][0]["children"][0]["source"],
        "drive.gear"
    );
    assert_eq!(
        recipe["defs"]["group"]["children"][0]["children"][0]["material"],
        "gear"
    );
    assert_eq!(recipe["defs"]["pair"]["target_socket"]["named"], "gear");
    assert_eq!(recipe["defs"]["pair"]["child"], "drive.gear");
    assert_eq!(recipe["defs"]["pair"]["child_name"], "gear");
    assert_eq!(recipe["defs"]["stack"]["target"], "drive.gear");
    assert_eq!(recipe["defs"]["stack"]["child"], "drive.gear");
    assert_eq!(recipe["defs"]["boolean"]["left"], "drive.gear");
    assert_eq!(recipe["defs"]["boolean"]["right"], "drive.gear");
    assert_eq!(recipe["roots"][0]["name"], "gear");
    assert_eq!(recipe["roots"][0]["skin"]["weights"]["joint"], "gear");
    assert_eq!(recipe["animations"][0]["target"], "gear/gear");
}

#[test]
fn material_slots_follow_names_through_inserts_removals_and_nested_patches() {
    let baseline = revision(json!([{"op":"replace_recipe","recipe": {
        "schema_version":1, "materials":{"a":{}, "b":{}, "z":{}},
        "defs":{
            "body":{"op":"box", "size":[1,1,1]},
            "paint":{"op":"paint_material", "source":"body", "material":"z", "selector":{"and":[{"material":1},{"not":{"material":2}}]}},
            "shell":{"op":"shell", "source":"body", "thickness":0.1, "open_faces":{"or":[{"material":2},"all"]}},
            "tag":{"op":"tag_faces", "source":"body", "tag":"cap", "selector":{"material":2}}
        }
    }}]));
    let error = run(
        json!([
            {"op":"remove_material","name":"a"},
            {"op":"patch_def_field","name":"paint","path":"/assertion","value":"non_empty"},
        ]),
        Some(&baseline),
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(error.message.contains("/selector/and/0/material"));
    let candidate = run(
        json!([
            {"op":"remove_material","name":"a"},
            {"op":"patch_def_field","name":"paint","path":"/selector/and/0/material","value":1},
            {"op":"rename_def","from":"paint","to":"painted"},
        ]),
        Some(&baseline),
    )
    .unwrap();
    let recipe = serde_json::to_value(&candidate.recipe).unwrap();
    assert_eq!(
        recipe["defs"]["painted"]["selector"],
        json!({"and":[{"material":1},{"not":{"material":1}}]})
    );
    assert_eq!(
        recipe["defs"]["shell"]["open_faces"]["or"][0],
        json!({"material":1})
    );
    assert_eq!(recipe["defs"]["tag"]["selector"], json!({"material":1}));
    assert_eq!(
        candidate
            .diagnostics
            .iter()
            .filter(|d| d.code == "session.material_slot_remapped")
            .count(),
        1
    );
    let candidate = candidate
        .finish(Default::default(), Default::default())
        .unwrap();
    let next = run(
        json!([{"op":"upsert_material","name":"a","material":{}}]),
        Some(&candidate),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&next.recipe.defs["tag"]).unwrap()["selector"],
        json!({"material":2})
    );
}

#[test]
fn references_in_unplaced_definitions_are_checked_at_the_batch_boundary() {
    let recipe = json!({"op":"replace_recipe","recipe":{
        "schema_version":1,
        "defs":{"body":{"op":"box","size":[1,1,1]}, "group":{"op":"group","children":[{
            "source":"body","material":"steel","skin":{"skeleton":"rig","weights":{"kind":"by_face_tag","rules":{"cap":"joint"},"fallback_joint":"joint"}}
        }]}, "external":{"op":"external_solid","logical_ref":"piece.glb","material":"steel"}},
        "materials":{"steel":{"occlusion_texture":{"texture":"mask"}}},
        "skeletons":{"rig":{"joints":[{"name":"joint"}]}},
        "textures":{"mask":{"kind":"metallic_roughness","width":1,"height":1,"metallic":0,"roughness":1,"occlusion":1}}
    }});
    let baseline = revision(json!([recipe]));
    for (operation, missing_reference) in [
        (json!({"op":"remove_def","name":"body"}), "definition"),
        (json!({"op":"remove_material","name":"steel"}), "material"),
        (json!({"op":"remove_texture","name":"mask"}), "texture"),
        (json!({"op":"remove_skeleton","name":"rig"}), "skeleton"),
        (
            json!({"op":"upsert_skeleton","name":"rig","skeleton":{"joints":[{"name":"other"}]}}),
            "joint",
        ),
    ] {
        let error = run(json!([operation]), Some(&baseline)).unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
        assert!(error.message.contains(missing_reference), "{error}");
    }
    run(
        json!([
            {"op":"remove_texture","name":"mask"},
            {"op":"upsert_material","name":"steel","material":{}},
        ]),
        Some(&baseline),
    )
    .unwrap();
}

#[test]
fn placement_setters_distinguish_authored_generated_joint_and_ambiguous_names() {
    let baseline = revision(json!([{"op":"replace_recipe","recipe":{
        "schema_version":1,"materials":{"steel":{}},
        "defs":{
            "body":{"op":"box","size":[1,1,1]},
            "unused":{"op":"group","children":[{"source":"body","name":"authored","material":"steel"}]},
            "pair":{"op":"place_on_top","target":"body","child":"body","child_name":"generated"}
        },
        "roots":[{"source":"pair"},{"source":"body","name":"skinned","skin":{"skeleton":"rig","weights":{"kind":"rigid","joint":"joint"}}}],
        "skeletons":{"rig":{"joints":[{"name":"joint"}]}}
    }}]));
    let candidate = run(json!([
        {"op":"set_placement_material","name":"authored","material":null},
        {"op":"set_placement_transform","name":"authored","transform":{"translate":[1,0,0]}},
        {"op":"upsert_animation","animation":{"target":"generated","timestamps":[0],"values":{"translation":[[0,0,0]]}}},
        {"op":"upsert_motion","motion":{"kind":"spin","target":"skinned/joint","axis":[0,1,0],"start_time":0,"duration":1,"start_angle_deg":0,"angle_deg":90}},
    ]), Some(&baseline)).unwrap();
    let json = serde_json::to_value(&candidate.recipe).unwrap();
    assert!(json["defs"]["unused"]["children"][0]["material"].is_null());
    assert_eq!(
        json["defs"]["unused"]["children"][0]["transform"]["translate"],
        json!([1.0, 0.0, 0.0])
    );
    for name in ["generated", "joint", "skinned/joint"] {
        let error = run(
            json!([{"op":"set_placement_transform","name":name,"transform":{}}]),
            Some(&baseline),
        )
        .unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
    }
    let error = run(
        json!([
            {"op":"upsert_root","target":"append","root":{"source":"body","name":"authored"}},
            {"op":"set_placement_transform","name":"authored","transform":{}},
        ]),
        Some(&baseline),
    )
    .unwrap_err();
    assert!(error.message.contains("ambiguous"));
    let published = candidate
        .finish(Default::default(), Default::default())
        .unwrap();
    for op in [
        json!({"op":"remove_root","target":{"index":0}}),
        json!({"op":"remove_root","target":{"name":"skinned"}}),
    ] {
        assert_eq!(
            run(json!([op]), Some(&published)).unwrap_err().kind,
            SessionErrorKind::InvalidRecipe
        );
    }
    let after = run(
        json!([
            {"op":"remove_root","target":{"index":0}},
            {"op":"remove_animation","index":0},
            {"op":"remove_motion","index":0},
            {"op":"upsert_root","target":{"index":0},"root":{"source":"body","name":"now-first"}},
        ]),
        Some(&published),
    )
    .unwrap();
    assert_eq!(after.recipe.roots[0].name.as_deref(), Some("now-first"));
}

#[test]
fn edits_validate_external_bindings_and_morph_tracks_without_assets() {
    let baseline = revision(json!([{"op":"replace_recipe","recipe":{
        "schema_version":1,
        "defs":{
            "body":{"op":"external_part","logical_ref":"avatar.glb"},
            "panel":{"op":"box","size":[1,1,1]}
        },
        "roots":[{"name":"avatar","source":"body","morph_weights":{"smile":0.5}}]
    }}]));
    let mount = json!({"op":"upsert_root","target":"append","root":{
        "source":"panel","name":"coat","skin":{
            "from_placement":"avatar","weights":{"kind":"rigid","joint":"arm"}
        }
    }});
    let candidate = run(
        json!([
            mount,
            {"op":"upsert_animation","animation":{"target":"avatar/face","timestamps":[0,1],
             "values":{"morph_weight":{"channel":"smile","values":[0,1]}}}},
            {"op":"upsert_animation","animation":{"target":"avatar/arm","timestamps":[0],
             "values":{"translation":[[0,0,0]]}}}
        ]),
        Some(&baseline),
    )
    .unwrap();
    let mounted = candidate
        .finish(Default::default(), Default::default())
        .unwrap();
    assert_eq!(
        mounted
            .recipe(&ModelBudget::default())
            .unwrap()
            .animations
            .len(),
        2
    );
    let error = run(
        json!([{"op":"remove_root","target":{"name":"avatar"}}]),
        Some(&mounted),
    )
    .unwrap_err();
    assert!(error.message.contains("unknown placement"), "{error}");

    let mut invalid = mount;
    invalid["root"]["skin"]
        .as_object_mut()
        .unwrap()
        .remove("from_placement");
    let error = run(
        json!([
            {"op":"upsert_def","name":"panel","def":{"op":"box","size":[1,1,1]}},
            invalid
        ]),
        None,
    )
    .unwrap_err();
    assert!(
        error
            .message
            .contains("exactly one of skeleton and from_placement"),
        "{error}"
    );
}

#[test]
fn patch_handles_default_leaves_and_pointer_escapes() {
    let recipe = run(json!([
        {"op":"upsert_def","name":"sub.div","def":{"op":"subdivide","source":"body","levels":1}},
        {"op":"upsert_def","name":"body","def":{"op":"box","size":[1,1,1]}},
        {"op":"upsert_skeleton","name":"rig","skeleton":{"joints":[{"name":"joint"}]}},
        {"op":"upsert_def","name":"group","def":{"op":"group","children":[{"source":"body","skin":{"skeleton":"rig","weights":{"kind":"by_face_tag","rules":{},"fallback_joint":"joint"}}}]}},
        {"op":"patch_def_field","name":"sub.div","path":"smooth_normals","value":false},
        {"op":"patch_def_field","name":"body","path":"size.1","value":2},
        {"op":"patch_def_field","name":"group","path":"/children/0/skin/weights/rules/a~1b~0c.d","value":"joint"},
    ]), None).unwrap().recipe;
    assert_eq!(
        serde_json::to_value(&recipe.defs["sub.div"]).unwrap()["smooth_normals"],
        false
    );
    assert_eq!(
        serde_json::to_value(&recipe.defs["body"]).unwrap()["size"][1],
        2.0
    );
    assert_eq!(
        serde_json::to_value(&recipe.defs["group"]).unwrap()["children"][0]["skin"]["weights"]["rules"]
            ["a/b~c.d"],
        "joint"
    );
}

#[test]
fn intent_distinguishes_param_variants_and_exact_profile_float_bits() {
    let hash = |op: EditOp| {
        let mut hash = Sha256::new();
        op.intent(&mut hash);
        hash.finalize()
    };
    let set_param = |value| EditOp::SetParam {
        name: "x".into(),
        value,
    };
    assert_ne!(
        hash(set_param(ParamValue::Uint(1))),
        hash(set_param(ParamValue::Int(1)))
    );
    let replace = |value| EditOp::ReplaceRecipe {
        recipe: RawValue::NULL.to_owned(),
        params: BTreeMap::from([("x".into(), value)]),
        refresh_assets: false,
    };
    assert_ne!(
        hash(replace(ParamValue::Uint(1))),
        hash(replace(ParamValue::Int(1)))
    );
    let profile = |smooth_angle_deg| EditOp::SetCompileProfile {
        profile: CompileProfile {
            smooth_angle_deg,
            ..CompileProfile::default()
        },
    };
    assert_ne!(hash(profile(-0.0)), hash(profile(0.0)));
}

#[test]
fn thirty_bytes_cannot_replace_a_recipe() {
    let op: EditOp = serde_json::from_value(
        json!({"op":"replace_recipe","recipe":{"schema_version":1,"name":"a long name here"}}),
    )
    .unwrap();
    let budget = SessionBudget {
        model: ModelBudget::default().with_max_recipe_bytes(30),
        ..SessionBudget::default()
    };
    assert_eq!(
        apply_ops(None, &[op], &budget, None).unwrap_err().kind,
        SessionErrorKind::BudgetExceeded
    );
}
