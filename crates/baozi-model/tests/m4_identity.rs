//! Frozen identities captured from the pre-M4 compiler and M4 template coverage.

use std::collections::BTreeMap;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::{MotionDef, NodeDef, ParamValue, TextureDef};
use baozi_model::rig::WeightStrategy;
use baozi_model::texture::TextureDef as ProceduralTexture;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::json;

fn compile(recipe: &Recipe, options: CompileOptions) -> CompiledModel {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &options,
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
}

#[test]
fn legacy_v1_recipes_canonicalize_with_explicit_y_up() {
    // The pre-M4 recipes keep their geometry and now serialize their implicit Y-up axis.
    for (input, canonical, digest, without_csg, with_csg) in [
        (
            include_bytes!("fixtures/m4-legacy/m1.json").as_slice(),
            include_str!("fixtures/m4-legacy/m1.canonical.json"),
            "9c7d81a82ad32dc6c7f8d536e991e12eddf78266b651995d9f974e977dda7528",
            "f5a01f2ce92bc33cc57ce6339b21fee19c88edbe08ead02f5ec97f7536239d40",
            "1e17a37c485e1bfe5086282749c5539282ea85e85bedbad0ffbc25136f28f895",
        ),
        (
            include_bytes!("fixtures/m4-legacy/m2.json").as_slice(),
            include_str!("fixtures/m4-legacy/m2.canonical.json"),
            "a9cef4b60247d78ef7256fe94803a1e975ebedc5dfef818b9feb83861bb09815",
            "5042c3efee4a68f0ade6fea1f08765b4b98a7e2f97152e512569a998376ef51d",
            "6e06c699c20568433edab3c237edbde38ad82af94b4238b635ede85a92a5d511",
        ),
        (
            include_bytes!("fixtures/m4-legacy/m3.json").as_slice(),
            include_str!("fixtures/m4-legacy/m3.canonical.json"),
            "8a2256c2313dc905501213e739a70755b6aaa7acf03cce9969a69fe18b7fb18b",
            "8b6d1f47f2abca39c7b2a658e003249996240cdb72f1baaea014eefa0b1d274d",
            "59c7b35a0dabf34d705e6daf27f9b71f8756164de5d9069a3e22893158fc4455",
        ),
    ] {
        let recipe = Recipe::from_json_bounded(input, &ModelBudget::default()).unwrap();
        assert_eq!(recipe.to_canonical_json().unwrap(), canonical);
        assert_eq!(recipe.digest().unwrap(), digest);
        let model = compile(&recipe, CompileOptions::default());
        assert_eq!(model.recipe_digest, digest);
        assert_eq!(
            model.build_key,
            if cfg!(feature = "csg") {
                with_csg
            } else {
                without_csg
            }
        );
        assert!(
            !model
                .scene
                .metadata
                .contains_key("baozi_mating_relations_v1")
        );
    }
}

#[test]
fn unsigned_seed_overrides_replay_resolved_json_without_losing_type_or_bits() {
    let budget = ModelBudget::default();
    for seed in [0, 7, i64::MAX as u64, u64::MAX] {
        let input = json!({
            "schema_version":1,
            "params":{"seed":{"type":"uint", "default":1, "min":0, "max":u64::MAX}},
            "textures":{"steel":{"kind":"brushed_metal", "width":1, "height":1,
                "streaks":1, "color_a":[0,0,0,1], "color_b":[1,1,1,1], "seed":{"$param":"seed"}}}
        });
        let input = serde_json::to_vec(&input).unwrap();
        let authored = BTreeMap::from([("seed".into(), ParamValue::Uint(seed))]);
        let first = Recipe::from_json_with_params(&input, &authored, &budget).unwrap();
        let encoded = serde_json::to_vec(&first.resolved_params).unwrap();
        let decoded: BTreeMap<String, ParamValue> = serde_json::from_slice(&encoded).unwrap();
        if let Ok(signed) = i64::try_from(seed) {
            assert_eq!(decoded["seed"], ParamValue::Int(signed));
        }
        let replay = Recipe::from_json_with_params(&input, &decoded, &budget).unwrap();
        assert_eq!(replay.resolved_params["seed"], ParamValue::Uint(seed));
        assert!(
            matches!(replay.recipe.textures["steel"], TextureDef::Procedural(ProceduralTexture::BrushedMetal { seed: actual, .. }) if actual == seed)
        );
        assert_eq!(
            first.recipe.digest().unwrap(),
            replay.recipe.digest().unwrap()
        );
    }
}

const TEMPLATE: &str = r#"{
  "schema_version": 1,
  "params": {
    "steps": {"type":"int","default":1},
    "factor": {"type":"float","default":0.25},
    "seed": {"type":"uint","default":18446744073709551610},
    "tip": {"type":"string","default":"elbow"},
    "target": {"type":"string","default":"arm"}
  },
  "textures": {
    "steel": {
      "kind":"brushed_metal","width":4,"height":2,"streaks":3,
      "color_a":[0,0,0,1],"color_b":[1,1,1,1],"seed":{"$expr":"seed + steps"}
    },
    "normal": {
      "kind":"normal_map","width":4,"height":4,
      "height_source":{"kind":"brushed_metal","streaks":2,"seed":{"$param":"seed"}}
    }
  },
  "materials": {
    "steel": {
      "clearcoat":{"$expr":"factor * 2"},"alpha_mode":{"mode":"mask","cutoff":{"$param":"factor"}},
      "base_color_texture":{"texture":"steel","rotation_deg":{"$expr":"factor * 90"}},
      "normal_texture":{"texture":"normal"}
    }
  },
  "defs": {
    "box":{"op":"box","size":[2,2,2]},
    "rounded":{
      "op":"subdivide","source":"box","levels":{"$param":"steps"},
      "creases":[{"selector":{"and":["all",{"dihedral_angle_gt":{"$expr":"factor * 120"}}]},
                  "weight":{"$expr":"factor * 2"}}]
    }
  },
  "skeletons":{"rig":{"joints":[{"name":"base"},{"name":{"$param":"tip"},"parent":"base"}]}},
  "roots":[{"source":"box","children":[{
    "source":"rounded","name":{"$param":"target"},"material":"steel","attach":{"kind":"on_top","gap":{"$param":"factor"}},
    "skin":{"skeleton":"rig","weights":{"kind":"axis_gradient","axis":[1,0,0],"stops":[
      {"coord":{"$expr":"-factor * 4"},"joint":"base"},{"coord":{"$expr":"factor * 4"},"joint":{"$param":"tip"}}
    ]}}
  }]}],
  "motions":[{"kind":"spin","target":{"$param":"target"},"axis":[0,1,0],
              "start_time":0,"start_angle_deg":0,
              "duration":{"$expr":"4 * factor"},"angle_deg":{"$expr":"factor * 1440"}}]
}"#;

#[test]
fn nested_m4_templates_resolve_and_canonicalize_idempotently() {
    let budget = ModelBudget::default();
    let result =
        Recipe::from_json_with_params(TEMPLATE.as_bytes(), &BTreeMap::new(), &budget).unwrap();
    let recipe = &result.recipe;
    assert_eq!(
        result.resolved_params["seed"],
        ParamValue::Uint(u64::MAX - 5)
    );
    assert!(matches!(
        recipe.defs["rounded"],
        NodeDef::Subdivide { levels: 1, .. }
    ));
    assert!(matches!(
        recipe.motions[0],
        MotionDef::Spin {
            duration: 1.0,
            angle_deg: 360.0,
            ..
        }
    ));
    assert!(
        matches!(recipe.textures["steel"], TextureDef::Procedural(ProceduralTexture::BrushedMetal { seed, .. }) if seed == u64::MAX - 4)
    );
    assert_eq!(recipe.materials["steel"].clearcoat, Some(0.5));
    let skin = recipe.roots[0].children[0].skin.as_ref().unwrap();
    let WeightStrategy::AxisGradient { stops, .. } = &skin.weights else {
        panic!("expected gradient")
    };
    assert_eq!(
        (stops[0].coord, stops[1].coord, stops[1].joint.as_str()),
        (-1.0, 1.0, "elbow")
    );
    let canonical = recipe.to_canonical_json().unwrap();
    let decoded = Recipe::from_json_bounded(canonical.as_bytes(), &budget).unwrap();
    assert_eq!(decoded.to_canonical_json().unwrap(), canonical);
    let model = compile(&decoded, CompileOptions::default());
    assert_eq!(model.scene.images.len(), 2);
    assert_eq!(model.scene.skins.len(), 1);
    assert_eq!(model.scene.animations[0].channels[0].timestamps.len(), 9);
    assert_eq!(model.mating_relations[0].expected_gap_meters, 0.25);
}

#[test]
fn crease_selector_depth_and_unsigned_seed_overflow_are_bounded() {
    let budget = ModelBudget::default();
    let mut template: serde_json::Value = serde_json::from_str(TEMPLATE).unwrap();
    template["textures"]["steel"]["seed"] = json!({"$expr":"seed + 6"});
    assert_eq!(
        Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget)
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );

    template["textures"]["steel"]["seed"] = json!({"$param":"seed"});
    let mut recipe =
        Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget).unwrap();
    let Some(NodeDef::Subdivide { creases, .. }) = recipe.defs.get_mut("rounded") else {
        panic!("expected subdivision")
    };
    let mut selector = baozi_model::selector::EdgeSelector::All;
    for _ in 0..256 {
        selector = baozi_model::selector::EdgeSelector::Not(Box::new(selector));
    }
    template["defs"]["rounded"]["creases"][0]["selector"] =
        serde_json::to_value(&selector).unwrap();
    creases[0].selector = selector;
    let err =
        Recipe::from_json_bounded(&serde_json::to_vec(&template).unwrap(), &budget).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(
        recipe.to_canonical_json().unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
}
