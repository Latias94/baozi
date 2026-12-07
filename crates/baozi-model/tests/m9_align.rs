use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn build(doc: &Value) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(doc).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn aligned(source: Value) -> Value {
    json!({
        "schema_version": 1,
        "defs": {
            "body": {"op": "box", "size": [3, 2, 2]},
            "source": source,
            "target": {"op": "box", "size": [2, 2, 2]},
            "aligned": {"op": "align", "source": "source", "target": "target",
                "x": {"source": "max", "target": "max", "offset": 0.75}}
        },
        "roots": [{"source": "aligned"}]
    })
}

#[test]
fn align_recovers_the_local_anchor_after_a_large_source_translation() {
    let magnitude = 2_f64.powi(55);
    let mut doc = aligned(json!({"op": "transform", "source": "body",
        "transform": {"translate": [magnitude, 3., 0.]}}));
    assert_placed_bounds(&build(&doc).unwrap(), 1.75);

    doc["defs"]["target"] = json!({"op": "transform", "source": "body",
        "transform": {"translate": [magnitude, 0., 0.]}});
    doc["defs"]["aligned"]["x"]["offset"] = json!(-magnitude + 4.);
    assert_placed_bounds(&build(&doc).unwrap(), 4.);
}

fn assert_placed_bounds(model: &CompiledModel, max_x: f64) {
    let scene = &model.scene;
    let worlds = scene.compute_world_transforms();
    let placed = scene.placements(&worlds).next().unwrap();
    let positions = &scene[placed.mesh].primitives[0].positions;
    let points: Vec<_> = (0..positions.len())
        .map(|i| placed.transform.transform_point3_f64(positions.get_f64(i)))
        .collect();
    assert_eq!(points.iter().map(|p| p[0]).reduce(f64::max), Some(max_x));
    assert_eq!(points.iter().map(|p| p[1]).reduce(f64::min), Some(2.));
}

#[test]
fn align_rejects_a_nested_placement_that_misses_the_requested_anchor() {
    let mut doc = aligned(json!({"op": "group", "children": [{"source": "body",
        "transform": {"translate": [2_f64.powi(55), 0., 0.]}}]}));
    // This shift exactly cancels the nested translation, leaving a maximum of 1.5.
    doc["defs"]["aligned"]["x"]["offset"] = json!(0.25);
    let error = build(&doc).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("align") && error.message.contains("anchor"),
        "{error}"
    );
}
