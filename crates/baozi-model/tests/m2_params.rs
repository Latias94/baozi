use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::material::MaterialDef;
use baozi_model::recipe::{
    InstanceNode, NodeDef, ParamDecl, ParamKind, ParamValue, TemplateBudget,
};
use baozi_model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelErrorKind, Recipe, RecipeBuilder,
    compile_recipe,
};
use serde_json::{Value, json};

const TEMPLATE: &str = r#"{
  "schema_version": 1,
  "params": {
    "width": {"type":"float","default":1.2,"min":0.2,"max":5.0},
    "vents": {"type":"int","default":4,"min":1,"max":12},
    "grounded": {"type":"bool","default":true},
    "body_mat": {"type":"string","default":"painted_steel"},
    "unused": {"type":"string","default":"note"}
  },
  "materials": {"painted_steel":{"metallic":0.5,"roughness":0.2}},
  "defs": {
    "body": {"op":"chamfered_box","size":[{"$param":"width"},0.7,0.8],"chamfer":0.04},
    "vent": {"op":"box","size":[0.05,0.1,0.05]},
    "vents": {"op":"array_linear","source":"vent","count":{"$param":"vents"},
              "step":[{"$expr":"width / (vents + 1)"},0,0]}
  },
  "roots": [
    {"name":"body","source":"body","ground":{"$param":"grounded"},"material":{"$param":"body_mat"}},
    {"name":"vents","source":"vents","ground":true,"transform":{"translate":[0,0,0.5]}}
  ]
}"#;

const LITERAL: &str = r#"{
  "schema_version":1,
  "materials":{"painted_steel":{"metallic":0.5,"roughness":0.2}},
  "defs":{
    "body":{"op":"chamfered_box","size":[1.2,0.7,0.8],"chamfer":0.04},
    "vent":{"op":"box","size":[0.05,0.1,0.05]},
    "vents":{"op":"array_linear","source":"vent","count":4,"step":[0.24,0,0]}
  },
  "roots":[
    {"name":"body","source":"body","ground":true,"material":"painted_steel"},
    {"name":"vents","source":"vents","ground":true,"transform":{"translate":[0,0,0.5]}}
  ]
}"#;

fn compile(recipe: &Recipe) -> CompiledModel {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}

fn resolve(value: &Value) -> Result<Recipe, baozi_model::ModelError> {
    Recipe::from_json_bounded(&serde_json::to_vec(value).unwrap(), &ModelBudget::default())
}

#[test]
fn crate_and_vents_identity_and_geometry() {
    let budget = ModelBudget::default();
    let defaults =
        Recipe::from_json_with_params(TEMPLATE.as_bytes(), &BTreeMap::new(), &budget).unwrap();
    let explicit =
        Recipe::from_json_with_params(TEMPLATE.as_bytes(), &defaults.resolved_params, &budget)
            .unwrap();
    assert!(defaults.had_template_markers);
    assert!(explicit.had_template_markers);
    let literal = Recipe::from_json_bounded(LITERAL.as_bytes(), &budget).unwrap();
    let bounded = Recipe::from_json_bounded(TEMPLATE.as_bytes(), &budget).unwrap();
    let canonical = literal.to_canonical_json().unwrap();
    for recipe in [&defaults.recipe, &explicit.recipe, &bounded] {
        assert_eq!(recipe.to_canonical_json().unwrap(), canonical);
        assert_eq!(recipe.digest().unwrap(), literal.digest().unwrap());
    }
    let model = compile(&defaults.recipe);
    assert_eq!(model.build_key, compile(&literal).build_key);
    assert_eq!(model.scene.mesh_instances.len(), 5);
    let (min, max) = model.scene.compute_bounds_f64().unwrap();
    assert!((min[0] + 0.6).abs() < 1e-7);
    assert!(min[1].abs() < 1e-7);
    assert!((max[1] - 0.7).abs() < 1e-7);
    assert_eq!(
        model.scene.materials[1].name.as_deref(),
        Some("painted_steel")
    );
    assert!(
        model
            .scene
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .any(|primitive| primitive.material == Some(baozi_core::MaterialId::new(1)))
    );
    assert_eq!(
        defaults.recipe.roots[0].material.as_deref(),
        Some("painted_steel")
    );
    assert!(matches!(
        defaults.recipe.defs["vents"],
        NodeDef::ArrayLinear { count: 4, .. }
    ));
    let changed = Recipe::from_json_with_params(
        TEMPLATE.as_bytes(),
        &BTreeMap::from([
            ("width".into(), ParamValue::Float(2.0)),
            ("vents".into(), ParamValue::Int(6)),
        ]),
        &budget,
    )
    .unwrap();
    let changed_model = compile(&changed.recipe);
    assert_ne!(changed_model.recipe_digest, model.recipe_digest);
    assert_ne!(changed_model.build_key, model.build_key);
    assert_eq!(changed_model.scene.mesh_instances.len(), 7);
    assert!((changed_model.scene.compute_bounds_f64().unwrap().0[0] + 1.0).abs() < 1e-7);
    let ungrounded = Recipe::from_json_with_params(
        TEMPLATE.as_bytes(),
        &BTreeMap::from([("grounded".into(), ParamValue::Bool(false))]),
        &budget,
    )
    .unwrap();
    assert!(
        (compile(&ungrounded.recipe)
            .scene
            .compute_bounds_f64()
            .unwrap()
            .0[1]
            + 0.35)
            .abs()
            < 1e-7
    );
    let unused = Recipe::from_json_with_params(
        TEMPLATE.as_bytes(),
        &BTreeMap::from([("unused".into(), ParamValue::String("changed".into()))]),
        &budget,
    )
    .unwrap();
    assert_ne!(unused.resolved_params, defaults.resolved_params);
    assert_eq!(
        unused.recipe.digest().unwrap(),
        defaults.recipe.digest().unwrap()
    );
    assert_eq!(compile(&unused.recipe).build_key, model.build_key);
}

#[test]
fn legacy_dollar_map_keys_and_single_pass_strings() {
    let legacy = br#"{"schema_version":1,"defs":{"$param":{"op":"box","size":[1,1,1]}},"materials":{"$expr":{}},"roots":[{"source":"$param","material":"$expr"}]}"#;
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(legacy, &budget).unwrap();
    let explicit = Recipe::from_json_with_params(legacy, &BTreeMap::new(), &budget).unwrap();
    assert_eq!(recipe.digest().unwrap(), explicit.recipe.digest().unwrap());
    compile(&recipe).scene.validate().unwrap();
    let recipe = resolve(&json!({"schema_version":1,"params":{"name":{"type":"string","default":"{\"$expr\":\"1/0\"}"}},"name":{"$param":"name"}})).unwrap();
    assert_eq!(recipe.name.as_deref(), Some(r#"{"$expr":"1/0"}"#));
}

fn expr(expression: &str) -> Value {
    json!({"schema_version":1,"params":{"small":{"type":"int","default":9007199254740991_i64},"edge":{"type":"int","default":9007199254740992_i64},"large":{"type":"int","default":9007199254740993_i64},"lowest":{"type":"int","default":i64::MIN}},"defs":{"box":{"op":"box","size":[{"$expr":expression},1,1]}}})
}

fn expression_value(expression: &str) -> f64 {
    let recipe = resolve(&expr(expression)).unwrap();
    let NodeDef::Box { size } = recipe.defs["box"] else {
        panic!("expected box")
    };
    size[0]
}

#[test]
fn checked_numeric_expressions() {
    for (expression, expected) in [
        ("small + 0.0", 9007199254740991.0),
        ("edge + 0.0", 9007199254740992.0),
        ("9007199254740994 + 0.0", 9007199254740994.0),
        ("large - 1", 9007199254740992.0),
        ("round(2.5)", 3.0),
        ("round(-2.5)", -3.0),
        ("floor(-2.1) + ceil(2.1)", 0.0),
        ("min(5, 2) + max(1.0, 3)", 5.0),
        ("clamp(abs(-3), 0, 2)", 2.0),
        ("2 + 3 * (4 - 1)", 11.0),
        ("5 / 2", 2.5),
    ] {
        assert_eq!(expression_value(expression), expected, "{expression}");
    }
    assert_eq!(expression_value("-0.0").to_bits(), 0.0_f64.to_bits());
    for expression in [
        "large + 0.0",
        "9007199254740993 + 0.0",
        "9223372036854775807 + 0.0",
        "large / 1",
        "-lowest",
        "abs(lowest)",
        "-(-9223372036854775808)",
        "abs(-9223372036854775808)",
        "9223372036854775807 + 1",
        "lowest - 1",
        "9223372036854775807 * 2",
        "round(9223372036854775808.0)",
        "1 / 0",
        "clamp(2, 3, 1)",
        "1e308 * 2",
        "1e400",
        "unknown",
        "min(1)",
        "1 2",
    ] {
        let error = resolve(&expr(expression)).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe, "{expression}");
        assert!(error.message.contains("defs.box.size[0]"), "{error}");
    }
}

#[test]
fn target_numeric_ranges_and_animation_narrowing() {
    for (op, field) in [("array_linear", "count"), ("cylinder", "segments")] {
        for expression in ["-1", "1.5", "1e30"] {
            let mut node = if op == "array_linear" {
                json!({"op":op,"source":"a","step":[1,0,0]})
            } else {
                json!({"op":op,"radius_bottom":1,"radius_top":1,"height":1})
            };
            node[field] = json!({"$expr":expression});
            let value = json!({"schema_version":1,"params":{},"defs":{"a":node}});
            assert_eq!(
                resolve(&value).unwrap_err().kind,
                ModelErrorKind::InvalidRecipe
            );
        }
    }
    let valid = json!({"schema_version":1,"params":{},"defs":{"a":{"op":"cylinder","radius_bottom":1,"radius_top":1,"height":1,"segments":{"$expr":"12.0"}}}});
    assert!(matches!(
        resolve(&valid).unwrap().defs["a"],
        NodeDef::Cylinder { segments: 12, .. }
    ));
    let animation = json!({"schema_version":1,"params":{},"animations":[{"target":"a","timestamps":[0],"values":{"translation":[[{"$expr":"1e40"},0,0]]}}]});
    let error = resolve(&animation).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error
            .message
            .contains("animations[0].values.translation[0][0]")
    );
}

#[test]
fn declarations_overrides_and_cli_validation() {
    let budget = ModelBudget::default();
    let limits = TemplateBudget::default();
    let valid: ParamDecl =
        serde_json::from_str(r#"{"type":"float","default":2,"min":1,"max":3}"#).unwrap();
    assert_eq!(valid.default, ParamValue::Float(2.0));
    for declaration in [
        json!({"type":"int","default":2,"min":3,"max":1}),
        json!({"type":"float","default":8,"max":2}),
        json!({"type":"bool","default":true,"min":false}),
        json!({"type":"int","default":1.5}),
        json!({"type":"string","default":{"$param":"other"}}),
    ] {
        assert_eq!(
            resolve(&json!({"schema_version":1,"params":{"x":declaration}}))
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    for (key, value) in [
        ("unknown", ParamValue::Int(1)),
        ("vents", ParamValue::Int(13)),
        ("width", ParamValue::Int(1)),
        ("width", ParamValue::Float(f64::NAN)),
    ] {
        assert_eq!(
            Recipe::from_json_with_params(
                TEMPLATE.as_bytes(),
                &BTreeMap::from([(key.into(), value)]),
                &budget
            )
            .unwrap_err()
            .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    let parse_cli = |pairs: &[(&str, &str)]| {
        Recipe::from_json_with_cli_params(
            TEMPLATE.as_bytes(),
            &pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<Vec<_>>(),
            &budget,
            &limits,
        )
    };
    assert_eq!(
        parse_cli(&[("vents", "4"), ("vents", "5")])
            .unwrap_err()
            .kind,
        ModelErrorKind::DuplicateName
    );
    assert_eq!(
        parse_cli(&[("unknown", "4")]).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    assert_eq!(
        parse_cli(&[("vents", "4.0")]).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    assert_eq!(
        parse_cli(&[
            ("width", "1.2"),
            ("vents", "4"),
            ("grounded", "true"),
            ("body_mat", "painted_steel")
        ])
        .unwrap()
        .recipe
        .digest()
        .unwrap(),
        Recipe::from_json_bounded(LITERAL.as_bytes(), &budget)
            .unwrap()
            .digest()
            .unwrap()
    );
    assert_eq!(
        ParamValue::parse_cli_value(ParamKind::String, "a=b").unwrap(),
        ParamValue::String("a=b".into())
    );
}

#[test]
fn marker_positions_and_duplicate_json_keys() {
    for marker in [
        json!({"$param":"small","extra":0}),
        json!({"$expr":2}),
        json!({"$unknown":"small"}),
        json!({"$param":"unknown"}),
    ] {
        let mut recipe = expr("1");
        recipe["defs"]["box"]["size"][0] = marker;
        let error = resolve(&recipe).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("defs.box.size[0]"));
    }
    for field in ["schema_version", "op"] {
        let mut recipe = expr("1");
        if field == "op" {
            recipe["defs"]["box"][field] = json!({"$param":"small"});
        } else {
            recipe[field] = json!({"$expr":"1"});
        }
        assert_eq!(
            resolve(&recipe).unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    for input in [
        r#"{"schema_version":1,"params":{"x":{"type":"int","default":1,"default":2}}}"#,
        r#"{"schema_version":1,"params":{},"name":{"$param":"x","$param":"y"}}"#,
        r#"{"schema_version":1,"materials":{"a":{},"\u0061":{}}}"#,
    ] {
        assert_eq!(
            Recipe::from_json_bounded(input.as_bytes(), &ModelBudget::default())
                .unwrap_err()
                .kind,
            ModelErrorKind::DuplicateName
        );
    }
}

#[test]
fn unsupported_schema_precedes_parameter_semantics() {
    for input in [
        br#"{"schema_version":2,"params":[]}"#.as_slice(),
        br#"{"params":{"a":{},"b":{}},"schema_version":2}"#,
    ] {
        let error = Recipe::from_json_with_params_budgeted(
            input,
            &BTreeMap::new(),
            &ModelBudget::default(),
            &TemplateBudget::default().with_max_params(1),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::UnsupportedSchemaVersion);
    }
}

#[test]
fn expression_without_declarations_activates_legacy_expansion_limit() {
    let mut template = json!({
        "schema_version": 1,
        "defs": {"$param": {"op": "box", "size": [1, 1, 1]}},
        "materials": {"$expr": {}},
        "name": "x".repeat(TemplateBudget::default().max_expanded_bytes),
        "roots": [{"source": "$param", "transform": {"translate": [{"$expr": "1/3"}, 0, 0]}}],
    });
    let budget = ModelBudget {
        max_recipe_bytes: 2 * TemplateBudget::default().max_expanded_bytes,
        ..ModelBudget::default()
    };
    let Err(error) = Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget)
    else {
        panic!("a declaration-free expression must activate the expanded byte limit");
    };
    template["params"] = json!({});
    let declared_error =
        Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget).unwrap_err();
    for error in [error, declared_error] {
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert!(error.message.contains("expanded recipe bytes"), "{error}");
    }
    template.as_object_mut().unwrap().remove("params");
    template["roots"][0]["transform"]["translate"][0] = json!(1);
    Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget).unwrap();
}

#[test]
fn template_marker_presence_is_independent_of_resolved_parameters() {
    assert_eq!(baozi_model::CRATE_VERSION, env!("CARGO_PKG_VERSION"));
    let budget = ModelBudget::default();
    for (json, marked) in [
        (r#"{"schema_version":1,"name":"$expr"}"#, false),
        (r#"{"schema_version":1,"params":{}}"#, true),
        (
            r#"{"schema_version":1,"defs":{"box":{"op":"box","size":[{"$expr":"1+1"},1,1]}}}"#,
            true,
        ),
    ] {
        let resolved =
            Recipe::from_json_with_params(json.as_bytes(), &BTreeMap::new(), &budget).unwrap();
        assert_eq!(resolved.had_template_markers, marked);
        assert!(resolved.resolved_params.is_empty());
        assert_eq!(
            resolved.recipe.digest().unwrap(),
            Recipe::from_json_bounded(json.as_bytes(), &budget)
                .unwrap()
                .digest()
                .unwrap()
        );
    }
}

#[test]
fn node_limit_is_checked_during_json_parsing() {
    let budget = ModelBudget {
        max_nodes: 0,
        ..ModelBudget::default()
    };
    for input in [
        br#"{"schema_version":1,"defs":{"a":{"op":"box","size":[1,1,1]},"b":{"op":"box","size":[1,1,1]}}}"#.as_slice(),
        br#"{"schema_version":1,"defs":{"a": {"op":"box","size":[1,1,1],"size":[2,2,2]}}}"#,
        br#"{"schema_version":1,"roots":[{"source":"a","source":"b"}]}"#,
    ] {
        let error = Recipe::from_json_bounded(input, &budget).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert!(error.message.contains("nodes"), "{error}");
    }
    let budget = ModelBudget {
        max_nodes: 3,
        ..budget
    };
    let nested = br#"{"schema_version":1,"defs":{"group":{"children":[{"source":"leaf","children":[{"source":"leaf"}]}],"op":"group"}},"roots":[{"source":"group"}]}"#;
    assert_eq!(
        Recipe::from_json_bounded(nested, &budget).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    Recipe::from_json_bounded(
        nested,
        &ModelBudget {
            max_nodes: 4,
            ..budget
        },
    )
    .unwrap();
}

#[test]
fn typed_entry_points_reject_overdeep_edge_selectors() {
    fn bevel(depth: usize) -> NodeDef {
        let selector = (0..depth).fold(EdgeSelector::All, |inner, _| {
            EdgeSelector::Not(Box::new(inner))
        });
        NodeDef::BevelEdges {
            source: "box".into(),
            selector,
            width: 0.1,
            segments: 1,
            assertion: SelectorAssertion::None,
        }
    }
    let budget = ModelBudget::default();
    let mut recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .define("bevel", bevel(252))
        .build()
        .unwrap();
    let canonical = recipe.to_canonical_json().unwrap();
    Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();

    let error = RecipeBuilder::new()
        .define("bevel", bevel(260))
        .build()
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    recipe.defs.insert("bevel".into(), bevel(260));
    assert_eq!(
        recipe.to_canonical_json().unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(
        compile_recipe(
            &recipe,
            &budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default()
        )
        .unwrap_err()
        .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[test]
fn structural_depth_includes_placement_defaults_and_selector_arrays() {
    let budget = ModelBudget {
        max_depth: usize::MAX,
        ..ModelBudget::default()
    };
    let placement = (1..126).fold(InstanceNode::new("box"), |child, _| {
        InstanceNode::new("box").with_child(child)
    });
    let recipe = RecipeBuilder::new()
        .root(placement.clone())
        .build()
        .unwrap();
    let canonical = recipe.to_canonical_json().unwrap();
    Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();
    let error = RecipeBuilder::new()
        .define(
            "group",
            NodeDef::Group {
                children: vec![placement],
            },
        )
        .build()
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);

    let leaf = FaceSelector::Facing {
        dir: [0.0, 1.0, 0.0],
        angle_tol_deg: 5.0,
    };
    let selector = (0..125).fold(leaf, |inner, index| {
        if index % 2 == 0 {
            FaceSelector::And(vec![FaceSelector::All, inner])
        } else {
            FaceSelector::Or(vec![inner, FaceSelector::All])
        }
    });
    let error = RecipeBuilder::new()
        .define(
            "tag",
            NodeDef::TagFaces {
                source: "box".into(),
                tag: "top".into(),
                selector,
                assertion: SelectorAssertion::None,
            },
        )
        .build()
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
}

#[test]
fn independent_template_limits_and_bounded_canonical_compile() {
    let budget = ModelBudget::default();
    for limits in [
        TemplateBudget::default().with_max_params(4),
        TemplateBudget::default().with_max_substitutions(2),
        TemplateBudget::default().with_max_expr_bytes(4),
        TemplateBudget::default().with_max_expr_tokens(3),
        TemplateBudget::default().with_max_expr_depth(1),
        TemplateBudget::default().with_max_eval_steps(2),
        TemplateBudget::default().with_max_expanded_bytes(100),
    ] {
        assert_eq!(
            Recipe::from_json_with_params_budgeted(
                TEMPLATE.as_bytes(),
                &BTreeMap::new(),
                &budget,
                &limits
            )
            .unwrap_err()
            .kind,
            ModelErrorKind::BudgetExceeded
        );
    }
    let value = json!({"schema_version":1,"params":{"s":{"type":"string","default":"x"}},"name":{"$param":"s"}});
    let bytes = serde_json::to_vec(&value).unwrap();
    let overrides = BTreeMap::from([("s".into(), ParamValue::String("\n".repeat(1000)))]);
    for limits in [
        TemplateBudget::default().with_max_expanded_bytes(1500),
        TemplateBudget::default().with_max_override_bytes(1000),
    ] {
        assert_eq!(
            Recipe::from_json_with_params_budgeted(&bytes, &overrides, &budget, &limits)
                .unwrap_err()
                .kind,
            ModelErrorKind::BudgetExceeded
        );
    }
}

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
            r#""name":null,"roots":[],"schema_version":1}"#,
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
