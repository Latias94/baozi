use baozi_model::ModelBudget;
use baozi_model::csg::CsgControl;
use serde_json::{json, to_value};

use crate::edit::tests::{revision, run};
use crate::edit::{EditOp, apply_ops};
use crate::{CancellationToken, SessionBudget, SessionErrorKind};

use super::visit_def_references;

#[test]
fn renames_rewrite_nested_origins_and_geometry_edges_without_touching_tags() {
    let face =
        |origin| json!({"or":["top", {"and":[{"not":{"from_part":origin}}, {"tag":"body"}]}]});
    let edge = |origin| {
        json!({"and":["sharp", {"or":[{"not":{"on_seam":{"a":origin,"b":origin}}},
        {"face_tag":{"tag":"body", "match_mode":"both"}}]}]})
    };
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{
            "body":{"op":"box", "size":[1,1,1]},
            "lid":{"op":"box", "size":[1,1,1]},
            "aligned":{"op":"align", "source":"lid", "target":"body", "y":{"source":"min", "target":"max"}},
            "tagged":{"op":"tag_faces", "source":"body", "tag":"body", "selector":face("body")},
            "painted":{"op":"paint_material", "source":"body", "material":"plain", "selector":face("body")},
            "shell":{"op":"shell", "source":"body", "thickness":0.01, "open_faces":face("body")},
            "inset":{"op":"inset_faces", "source":"body", "distance":0.1, "selector":face("body")},
            "extruded":{"op":"extrude_faces", "source":"inset", "distance":0.1, "selector":face("body")},
            "cut":{"op":"face_feature", "source":"body", "selector":face("body"), "tag":"body",
                "operation":{"kind":"cut_extrude", "profile":{"outer":[[0,0],[0.1,0],[0,0.1]]}, "depth":0.1}},
            "beveled":{"op":"bevel_edges", "source":"body", "width":0.01, "selector":edge("body")},
            "subdivided":{"op":"subdivide", "source":"body", "levels":1, "creases":[{"selector":edge("body"),"weight":1}]}
        },
        "materials":{"plain":{}},
        "roots":[{"source":"body"}, {"source":"aligned"}]
    }}]));
    let renamed = run(
        json!([
            {"op":"rename_def", "from":"body", "to":"housing", "rewrite_refs":true},
            {"op":"rename_def", "from":"lid", "to":"cover", "rewrite_refs":true}
        ]),
        Some(&baseline),
    )
    .unwrap()
    .recipe;
    let defs = to_value(renamed.defs).unwrap();
    for name in ["tagged", "painted", "inset", "extruded", "cut"] {
        assert_eq!(defs[name]["selector"], face("housing"), "{name}");
    }
    assert_eq!(defs["tagged"]["tag"], "body");
    assert_eq!(defs["cut"]["source"], "housing");
    assert_eq!(defs["cut"]["tag"], "body");
    assert_eq!(defs["shell"]["open_faces"], face("housing"));
    assert_eq!(defs["beveled"]["selector"], edge("housing"));
    assert_eq!(
        defs["subdivided"]["creases"][0]["selector"],
        edge("housing")
    );
    assert_eq!(defs["inset"]["source"], "housing");
    assert_eq!(defs["aligned"]["source"], "cover");
    assert_eq!(defs["aligned"]["target"], "housing");
    assert_eq!(renamed.roots[0].source.as_deref(), Some("housing"));
}

#[test]
fn rename_checks_cumulative_growth_of_nested_provenance_before_serializing() {
    let faces = vec![json!({"not":{"from_part":"p"}}); 8];
    let edges = vec![json!({"not":{"on_seam":{"a":"p","b":"p"}}}); 4];
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{
            "p":{"op":"box", "size":[1,1,1]},
            "tagged":{"op":"tag_faces", "source":"p", "tag":"panel", "selector":{"or":faces}},
            "beveled":{"op":"bevel_edges", "source":"tagged", "width":0.01, "selector":{"and":edges}}
        },
        "roots":[{"source":"beveled"}]
    }}]));
    let max_recipe_bytes = baseline.recipe_canonical_json.len();
    let budget = SessionBudget {
        model: ModelBudget {
            max_recipe_bytes,
            ..ModelBudget::default()
        },
        ..SessionBudget::default()
    };
    let error = apply_ops(
        Some(&baseline),
        &[EditOp::RenameDef {
            from: "p".into(),
            // Only the combined growth of face and edge origins crosses the limit.
            to: "n".repeat(max_recipe_bytes / 12 + 1),
            rewrite_refs: true,
        }],
        &budget,
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("rename growth"), "{error}");
}

#[test]
fn rename_growth_is_cumulative_across_the_edit_batch() {
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{"p":{"op":"box", "size":[1,1,1]}},
        "roots":[{"source":"p"}]
    }}]));
    let baseline_bytes = baseline.recipe_canonical_json.len();
    let name = "n".repeat(baseline_bytes + 1);
    let rename = |from: &str, to: &str| EditOp::RenameDef {
        from: from.into(),
        to: to.into(),
        rewrite_refs: true,
    };
    let mut budget = SessionBudget::default();
    budget.model.max_recipe_bytes = 3 * baseline_bytes;
    let ops = [rename("p", &name), rename(&name, "p"), rename("p", &name)];
    apply_ops(Some(&baseline), &ops[..2], &budget, None).unwrap();
    let error = apply_ops(Some(&baseline), &ops, &budget, None).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(error.message.contains("rename growth"), "{error}");
}

#[test]
fn renamed_canonical_recipe_checks_the_escaped_output_size() {
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{"p":{"op":"box", "size":[1,1,1]}},
        "roots":[{"source":"p"}]
    }}]));
    let name = "\\\"\né".repeat(16);
    let escaped = serde_json::to_string(&name).unwrap().len();
    let limit = baseline.recipe_canonical_json.len() + 2 * (escaped - 3);
    let op = EditOp::RenameDef {
        from: "p".into(),
        to: name.clone(),
        rewrite_refs: true,
    };
    let mut budget = SessionBudget::default();
    budget.model.max_recipe_bytes = limit;
    let edited = apply_ops(Some(&baseline), std::slice::from_ref(&op), &budget, None).unwrap();
    assert_eq!(edited.recipe_canonical_json.len(), limit);
    assert_eq!(
        edited.recipe.roots[0].source.as_deref(),
        Some(name.as_str())
    );

    budget.model.max_recipe_bytes -= 1;
    let error = apply_ops(Some(&baseline), &[op], &budget, None).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::BudgetExceeded);
    assert!(
        error
            .message
            .contains("canonical recipe exceeds byte budget"),
        "{error}"
    );
}

#[test]
fn provenance_walk_stops_after_cancellation_inside_nested_selectors() {
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{
            "p":{"op":"box", "size":[1,1,1]},
            "tagged":{"op":"tag_faces", "source":"p", "tag":"panel", "selector":{
                "or":[{"not":{"from_part":"first"}}, {"not":{"from_part":"second"}}]
            }}
        }
    }}]));
    let mut recipe = baseline.recipe(&ModelBudget::default()).unwrap();
    let token = CancellationToken::new();
    let control = CsgControl {
        cancel: Some(&token),
        ..CsgControl::default()
    };
    let mut visited = Vec::new();
    let error = visit_def_references(&mut recipe, control, |reference| {
        visited.push(reference.clone());
        if reference == "first" {
            token.cancel();
        }
        Ok(())
    })
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::Cancelled);
    assert_eq!(visited, ["p", "first"]);
}

#[test]
fn align_only_inherits_source_sockets_and_placements_but_checks_both_dependencies() {
    let baseline = revision(json!([{"op":"replace_recipe", "recipe":{
        "schema_version":1,
        "defs":{
            "body":{"op":"box", "size":[1,1,1]},
            "socketed":{"op":"define_sockets", "source":"body", "sockets":[
                {"name":"pin", "origin":[0,0,0], "up":[0,1,0], "forward":[0,0,1]}]},
            "inset":{"op":"inset_faces", "source":"socketed", "distance":0.1, "selector":{"from_part":"aligned"}},
            "extruded":{"op":"extrude_faces", "source":"inset", "distance":0.1, "selector":"top"},
            "moving":{"op":"group", "children":[{"source":"extruded", "name":"moving_part"}]},
            "fixed":{"op":"group", "children":[{"source":"socketed", "name":"fixed_part"}]},
            "aligned":{"op":"align", "source":"moving", "target":"fixed", "y":{"source":"min", "target":"max"}},
            "attached":{"op":"attach_socket", "target":"aligned", "target_socket":{"named":"pin"},
                "child":"body", "child_socket":{"anchor":"bottom_center"}}
        },
        "roots":[{"source":"attached"}],
        "animations":[{"target":"moving_part", "timestamps":[0], "values":{"translation":[[0,0,0]]}}]
    }}]));
    for (ops, expected) in [
        (
            json!([{"op":"remove_def", "name":"fixed"}]),
            "unknown definition \"fixed\"",
        ),
        (
            json!([{"op":"patch_def_field", "name":"aligned", "path":"target", "value":"aligned"}]),
            "cycle",
        ),
        (
            json!([{"op":"upsert_animation", "index":0, "animation":{"target":"fixed_part", "timestamps":[0],
            "values":{"translation":[[0,0,0]]}}}]),
            "unknown animation or motion target \"fixed_part\"",
        ),
    ] {
        let error = run(ops, Some(&baseline)).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
    }
}
