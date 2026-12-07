use baozi_model::ModelBudget;
use baozi_model::recipe::InstanceNode;
use serde_json::{Value, json, to_value};

use crate::CancellationToken;
use crate::edit::tests::{revision, run};

use super::*;

fn baked_roots() -> Value {
    json!({
        "schema_version": 1,
        "materials": {"named": {}},
        "defs": {
            "body": {"op": "box", "size": [1, 1, 1]},
            "baked_a": {"op": "bake_surface_maps", "source": "body", "resolution": 128},
            "baked_b": {"op": "bake_surface_maps", "source": "body", "resolution": 128},
            "tag": {"op": "tag_faces", "source": "baked_a", "tag": "cap", "selector": {"material": 2}}
        },
        "roots": [{"source": "baked_a"}, {"source": "baked_b"}, {"source": "tag"}]
    })
}

#[test]
fn reordering_baked_roots_rejects_a_stale_selector_with_the_same_palette_size() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": baked_roots()}]));
    let mut ops = vec![
        json!({"op": "upsert_root", "target": {"index": 0}, "root": {"source": "baked_b"}}),
        json!({"op": "upsert_root", "target": {"index": 1}, "root": {"source": "baked_a"}}),
    ];
    let error = run(json!(ops), Some(&baseline)).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(
        error
            .message
            .contains("definition \"tag\" at /selector/material")
    );
    assert!(
        error
            .message
            .contains("runtime material source order changed")
    );

    ops.push(
        json!({"op": "patch_def_field", "name": "tag", "path": "/selector/material", "value": 3}),
    );
    let candidate = run(json!(ops), Some(&baseline)).unwrap();
    assert_eq!(
        to_value(&candidate.recipe.defs["tag"]).unwrap()["selector"],
        json!({"material": 3})
    );
}

#[test]
fn rewriting_bake_definition_and_input_names_preserves_the_derived_slot_offset() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": baked_roots()}]));
    let candidate = run(
        json!([
            {"op": "rename_def", "from": "body", "to": "box_body", "rewrite_refs": true},
            {"op": "rename_def", "from": "baked_a", "to": "baked_left", "rewrite_refs": true},
            {"op": "upsert_material", "name": "new", "material": {}}
        ]),
        Some(&baseline),
    )
    .unwrap();

    let tag = to_value(&candidate.recipe.defs["tag"]).unwrap();
    assert_eq!(tag["source"], json!("baked_left"));
    assert_eq!(tag["selector"], json!({"material": 3}));
    assert_eq!(
        candidate.diagnostics[0].code,
        "session.material_slot_remapped"
    );
}

#[test]
fn material_sources_observe_cancellation_during_traversal() {
    let recipe = serde_json::from_value(baked_roots()).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let cancellation = CancellationToken::new();
    let control = CsgControl {
        cancel: Some(&cancellation),
        ..CsgControl::default()
    };
    let mut checks = 0;
    let error = material_sources(&recipe, &mut ledger, || {
        checks += 1;
        if checks == 4 {
            cancellation.cancel();
        }
        control.check().map_err(invalid_model)
    })
    .unwrap_err();
    assert_eq!(checks, 4);
    assert_eq!(error.kind, SessionErrorKind::Cancelled);
    assert!(ledger.usage().memory_bytes > 0);
}

#[test]
fn material_sources_charge_work_for_repeated_placements() {
    let mut recipe: Recipe = serde_json::from_value(baked_roots()).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_triangles: 0,
        ..ModelBudget::default()
    });
    recipe.roots = vec![InstanceNode::new("baked_a"); ledger.max_work_steps() + 1];
    let error = material_sources(&recipe, &mut ledger, || Ok(())).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("work steps"));
}

#[test]
fn material_sources_charge_owned_names_before_copying_them() {
    let mut recipe: Recipe = serde_json::from_value(baked_roots()).unwrap();
    let body = recipe.defs.remove("body").unwrap();
    let long_name = "x".repeat(4_096);
    recipe.defs.insert(long_name.clone(), body);
    for def in recipe.defs.values_mut() {
        if let NodeDef::BakeSurfaceMaps { source, .. } = def {
            source.clone_from(&long_name);
        }
    }

    let mut ledger = ModelLedger::new(&ModelBudget {
        max_memory_bytes: 1_024,
        ..ModelBudget::default()
    });
    let error = material_sources(&recipe, &mut ledger, || Ok(())).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("memory bytes"));
}
