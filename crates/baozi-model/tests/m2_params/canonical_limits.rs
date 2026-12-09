use super::*;

#[test]
fn canonical_float_spelling_and_exact_byte_budget() {
    let recipe = Recipe {
        materials: BTreeMap::from([(
            "paint".into(),
            MaterialDef {
                roughness: 0.1_f32,
                metallic: -0.0,
                ..MaterialDef::default()
            },
        )]),
        ..Recipe::default()
    };
    let canonical = recipe.to_canonical_json().unwrap();
    assert_eq!(
        canonical,
        concat!(
            r#"{"animations":[],"defs":{},"materials":{"paint":{"base_color":[1.0,1.0,1.0,1.0],"#,
            r#""double_sided":false,"emissive":[0.0,0.0,0.0],"metallic":0.0,"roughness":0.10000000149011612}},"#,
            r#""name":null,"roots":[],"schema_version":1,"up_axis":"pos_y"}"#,
        )
    );
    let canonical_len = canonical.len();
    let budget = ModelBudget::default();
    let parsed = Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();
    assert_eq!(parsed.digest().unwrap(), recipe.digest().unwrap());
    for limit in [canonical_len - 1, canonical_len] {
        let result = compile_recipe(
            &recipe,
            &ModelBudget {
                max_recipe_bytes: limit,
                ..budget.clone()
            },
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        );
        if limit < canonical_len {
            assert_eq!(result.unwrap_err().kind, ModelErrorKind::BudgetExceeded);
        } else {
            assert_eq!(result.unwrap().stats.usage.recipe_bytes, canonical_len);
        }
    }
}

#[test]
fn canonical_buffer_is_charged_to_memory_budget() {
    let recipe = Recipe::default();
    let len = recipe.to_canonical_json().unwrap().len();
    let budget = ModelBudget {
        max_memory_bytes: len,
        ..ModelBudget::default()
    };
    let compile = |budget| {
        compile_recipe(
            &recipe,
            budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
    };
    assert_eq!(compile(&budget).unwrap().stats.usage.memory_bytes, len);
    let smaller_budget = ModelBudget {
        max_memory_bytes: len - 1,
        ..budget
    };
    assert_eq!(
        compile(&smaller_budget).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn expansion_budget_counts_escaped_json_and_total_expression_work() {
    let budget = ModelBudget::default();
    let mut template = json!({"schema_version":1,"params":{"text":{"type":"string","default":"\n\"\\雪"}},"name":{"$param":"text"}});
    let mut literal = template.clone();
    literal.as_object_mut().unwrap().remove("params");
    literal["name"] = json!("\n\"\\雪");
    let length = serde_json::to_vec(&literal).unwrap().len();
    let bytes = serde_json::to_vec(&template).unwrap();
    for limit in [length - 1, length] {
        let result = Recipe::from_json_with_params_budgeted(
            &bytes,
            &BTreeMap::new(),
            &budget,
            &TemplateBudget::default().with_max_expanded_bytes(limit),
        );
        if limit < length {
            assert_eq!(result.unwrap_err().kind, ModelErrorKind::BudgetExceeded);
        } else {
            assert_eq!(result.unwrap().recipe.name.as_deref(), Some("\n\"\\雪"));
        }
    }
    template["defs"] = json!({"box":{"op":"box","size":[{"$expr":"1+2"},{"$expr":"3+4"},1]}});
    let bytes = serde_json::to_vec(&template).unwrap();
    let limits = TemplateBudget::default().with_max_eval_steps(5);
    assert_eq!(
        Recipe::from_json_with_params_budgeted(&bytes, &BTreeMap::new(), &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    let bytes = serde_json::to_vec(&expr("1+2+3+4")).unwrap();
    let limits = TemplateBudget::default().with_max_expr_depth(3);
    assert_eq!(
        Recipe::from_json_with_params_budgeted(&bytes, &BTreeMap::new(), &budget, &limits)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn nested_schema_positions_resolve_into_typed_fields() {
    let value = json!({
        "schema_version":1,
        "params":{"axis":{"type":"string","default":"x"},"value":{"type":"float","default":0.5},"tag":{"type":"string","default":"top"}},
        "defs":{
            "$param":{"op":"box","size":[1,1,1]},
            "mirror":{"op":"mirror","source":"$param","axis":{"$param":"axis"}},
            "tag":{"op":"tag_faces","source":"mirror","tag":{"$param":"tag"},"selector":{"and":[{"facing":{"dir":[0,1,0],"angle_tol_deg":{"$param":"value"}}},{"area_gt":{"$expr":"value / 2"}}]},"assertion":{"exact_count":{"$expr":"1.0"}}},
            "socket":{"op":"define_sockets","source":"tag","sockets":[{"name":{"$param":"tag"},"origin":[0,{"$param":"value"},0],"up":[0,1,0],"forward":[0,0,1]}]}
        },
        "materials":{"$expr":{"roughness":{"$param":"value"}}},
        "roots":[{"source":"socket","name":"body","material":"$expr"}],
        "animations":[{"target":"body","timestamps":[0,{"$expr":"2 * value"}],"values":{"translation":[[0,0,0],[{"$param":"value"},0,0]]}}]
    });
    let recipe = resolve(&value).unwrap();
    let model = compile(&recipe);
    assert_eq!(model.scene.animations[0].duration, 1.0);
    assert_eq!(recipe.materials["$expr"].roughness, 0.5);
    assert_eq!(model.sockets["body/top"].origin, [0.0, 0.5, 0.0]);
}
