use serde_json::json;

use crate::SessionErrorKind;
use crate::edit::tests::{revision, run};

#[test]
fn skeleton_hull_parents_are_local_and_definition_renames_keep_them_intact() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": {
        "schema_version": 1,
        "defs": {
            "cage": {"op": "skeleton_hull", "nodes": [
                {"id": "cage", "position": [0, 0, 0], "radius": [0.02, 0.02]},
                {"id": "local_tip", "parent": "cage", "position": [0, 0.2, 0], "radius": [0.01, 0.01]}
            ]},
            "refined": {"op": "subdivide", "source": "cage", "levels": 1}
        },
        "roots": [{"source": "refined"}]
    }}]));
    let renamed = run(
        json!([
            {"op": "rename_def", "from": "cage", "to": "renamed", "rewrite_refs": true}
        ]),
        Some(&baseline),
    )
    .unwrap();
    let defs = serde_json::to_value(&renamed.recipe.defs).unwrap();
    assert_eq!(defs["refined"]["source"], "renamed");
    assert_eq!(defs["renamed"]["nodes"][0]["id"], "cage");
    assert_eq!(defs["renamed"]["nodes"][1]["parent"], "cage");

    let error = run(
        json!([
            {"op": "patch_def_field", "name": "cage", "path": "/nodes/1/parent", "value": "refined"}
        ]),
        Some(&baseline),
    )
    .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(
        error
            .message
            .contains("\"local_tip\" has missing parent \"refined\"")
    );
}

#[test]
fn normal_projection_proxy_is_a_definition_reference() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": {
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [1, 1, 1]},
            "proxy": {"op": "box", "size": [2, 2, 2]},
            "projected": {"op": "transfer_normals", "source": "stock",
                          "mode": {"kind": "from_surface", "proxy": "proxy"}, "blend": 1}
        },
        "roots": [{"source": "projected"}]
    }}]));
    let rename = |rewrite_refs| {
        run(
            json!([{"op": "rename_def", "from": "proxy", "to": "guide", "rewrite_refs": rewrite_refs}]),
            Some(&baseline),
        )
    };
    let error = rename(false).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("unknown definition \"proxy\""),
        "{error}"
    );
    let renamed = rename(true).unwrap().recipe;
    assert_eq!(
        serde_json::to_value(&renamed.defs["projected"]).unwrap()["mode"]["proxy"],
        "guide"
    );
}

#[test]
fn kitbash_sources_are_checked_and_rewritten_by_definition_edits() {
    for definition in [
        json!({"op": "condition_external", "source": "part", "steps": [{"step": "weld_vertices"}]}),
        json!({"op": "fit_bounds", "source": "part", "target_extent_m": 1.0}),
        json!({"op": "collision_proxy", "source": "part"}),
    ] {
        let baseline = revision(json!([
            {"op": "upsert_def", "name": "part", "def": {"op": "external_part", "logical_ref": "part.glb"}},
            {"op": "upsert_def", "name": "kitbash", "def": definition}
        ]));
        let rename = |rewrite_refs| {
            run(
                json!([{"op": "rename_def", "from": "part", "to": "renamed", "rewrite_refs": rewrite_refs}]),
                Some(&baseline),
            )
        };
        let error = rename(false).unwrap_err();
        assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
        assert!(
            error
                .message
                .contains("references unknown definition \"part\"")
        );

        let edited = rename(true).unwrap();
        let kitbash = serde_json::to_value(&edited.recipe.defs["kitbash"]).unwrap();
        assert_eq!(kitbash["source"], "renamed");
    }
}

#[test]
fn sockets_follow_condition_and_fit_and_are_replaced_by_a_proxy() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": {
        "schema_version": 1,
        "defs": {
            "part": {"op": "external_part", "logical_ref": "part.glb"},
            "socketed": {"op": "define_sockets", "source": "part", "sockets": [
                {"name": "mount", "origin": [0, 0, 0], "up": [0, 1, 0], "forward": [0, 0, 1]}
            ]},
            "cleanup": {"op": "condition_external", "source": "socketed", "steps": [{"step": "weld_vertices"}]},
            "fitted": {"op": "fit_bounds", "source": "cleanup", "fit_box_m": [1, 2, 3]},
            "proxy": {"op": "collision_proxy", "source": "fitted"},
            "cap": {"op": "box", "size": [1, 1, 1]},
            "pair": {
                "op": "attach_socket", "target": "fitted", "target_socket": {"named": "mount"},
                "child": "cap", "child_socket": {"anchor": "bottom_center"}
            }
        },
        "roots": [{"source": "pair"}]
    }}]));
    let target_proxy =
        json!({"op": "patch_def_field", "name": "pair", "path": "target", "value": "proxy"});
    let error = run(json!([target_proxy]), Some(&baseline)).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(
        error
            .message
            .contains("missing socket \"mount\" on definition \"proxy\"")
    );

    run(
        json!([
            target_proxy,
            {"op": "patch_def_field", "name": "pair", "path": "target_socket", "value": {"anchor": "top_center"}}
        ]),
        Some(&baseline),
    )
    .unwrap();
}

#[test]
fn a_fitted_group_keeps_its_targets_and_a_proxy_keeps_its_authored_placements() {
    let baseline = revision(json!([{"op": "replace_recipe", "recipe": {
        "schema_version": 1,
        "defs": {
            "body": {"op": "box", "size": [1, 1, 1]},
            "group": {"op": "group", "children": [{"source": "body", "name": "inner"}]},
            "fitted": {"op": "fit_bounds", "source": "group", "target_extent_m": 1.0},
            "proxy": {"op": "collision_proxy", "source": "fitted"}
        },
        "roots": [{"source": "fitted", "name": "outer", "children": [{"source": "body", "name": "explicit"}]}],
        "animations": [{"target": "inner", "timestamps": [0], "values": {"translation": [[0, 0, 0]]}},
                       {"target": "outer", "timestamps": [0], "values": {"translation": [[0, 0, 0]]}}],
        "motions": [{"kind": "spin", "target": "explicit", "axis": [0, 1, 0],
                     "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 90}]
    }}]));
    let place_proxy = json!({
        "op": "upsert_root", "target": {"index": 0},
        "root": {"source": "proxy", "name": "outer", "children": [{"source": "body", "name": "explicit"}]}
    });
    let error = run(json!([place_proxy]), Some(&baseline)).unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::InvalidRecipe);
    assert!(
        error
            .message
            .contains("unknown animation or motion target \"inner\"")
    );

    run(
        json!([place_proxy, {"op": "remove_animation", "index": 0}]),
        Some(&baseline),
    )
    .unwrap();
}
