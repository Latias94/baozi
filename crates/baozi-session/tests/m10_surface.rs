#![forbid(unsafe_code)]

use baozi_session::{MemoryStore, RecipeRevision, Session, SessionControl, SessionReceipt};
use serde_json::{Value, json};

fn run(session: &Session, request: Value) -> SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn edit(session: &Session, id: &str, ops: Value) -> SessionReceipt {
    run(
        session,
        json!({
            "tool":"edit", "request_id":id, "expected_head":"force_latest", "ops":ops,
        }),
    )
}

#[test]
fn surface_modifiers_keep_sources_origins_sockets_and_placement_targets() {
    let session = Session::new(MemoryStore::new());
    let recipe = json!({
        "schema_version":1,
        "defs":{
            "plate":{"op":"box", "size":[0.2,0.1,0.15]},
            "with_socket":{"op":"define_sockets", "source":"plate", "sockets":[
                {"name":"fixture", "origin":[0,0.07,0], "up":[0,1,0], "forward":[0,0,1]}
            ]},
            "atlas":{"op":"auto_uv", "source":"with_socket", "resolution":128},
            "baked":{"op":"bake_surface_maps", "source":"atlas", "resolution":128},
            "decal":{
                "op":"project_decal", "source":"baked", "resolution":128,
                "face_selector":{"and":["top",{"or":[{"from_part":"plate"},{"tag":"extra"}]},
                    {"not":{"from_part":"probe"}},{"material":1}]},
                "projection":{
                    "kind":"planar", "origin":[0,0.05,0], "u_axis":[1,0,0], "v_axis":[0,0,-1],
                    "width_m":0.12, "height_m":0.06, "max_depth_m":0.001, "front_facing_only":true
                },
                "pattern":{"kind":"text", "text":"M10", "color":[1,1,1,1], "stroke_width":0.05}
            },
            "probe":{"op":"box", "size":[0.02,0.02,0.02]},
            "assembly":{"op":"attach_socket", "target":"decal", "target_socket":{"named":"fixture"},
                "child":"probe", "child_socket":{"anchor":"bottom_center"}, "child_name":"probe"}
        },
        "roots":[{"source":"assembly", "name":"assembly"}],
        "animations":[{"target":"probe", "timestamps":[0,1],
            "values":{"translation":[[0,0.08,0],[0,0.12,0]]}}]
    });
    let applied = edit(
        &session,
        "surface",
        json!([{"op":"replace_recipe", "recipe":recipe}]),
    );
    assert!(applied.committed, "{:?}", applied.gate_failures);

    let refused = edit(
        &session,
        "dangling",
        json!([{"op":"remove_def", "name":"atlas"}]),
    );
    assert!(refused.rejected(), "{refused:?}");
    assert_eq!(refused.head, applied.head);

    let renamed = edit(
        &session,
        "rename",
        json!([
            {"op":"rename_def", "from":"plate", "to":"base_plate", "rewrite_refs":true},
            {"op":"rename_def", "from":"with_socket", "to":"mounted_plate", "rewrite_refs":true},
            {"op":"rename_def", "from":"atlas", "to":"plate_atlas", "rewrite_refs":true},
            {"op":"rename_def", "from":"baked", "to":"baked_plate", "rewrite_refs":true},
            {"op":"rename_def", "from":"probe", "to":"sensor", "rewrite_refs":true}
        ]),
    );
    assert!(renamed.committed, "{:?}", renamed.gate_failures);
    let with_palette = edit(
        &session,
        "palette",
        json!([{"op":"upsert_material", "name":"metal", "material":{}}]),
    );
    assert!(with_palette.committed, "{:?}", with_palette.gate_failures);
    let inspect = run(&session, json!({"tool":"query", "action":"inspect"}));
    let revision: RecipeRevision =
        serde_json::from_value(inspect.data["revision"].clone()).unwrap();
    let checkout: Value = serde_json::from_slice(&revision.checkout(false).unwrap()).unwrap();
    let defs = &checkout["defs"];
    assert_eq!(defs["mounted_plate"]["source"], "base_plate");
    assert_eq!(defs["plate_atlas"]["source"], "mounted_plate");
    assert_eq!(defs["baked_plate"]["source"], "plate_atlas");
    assert_eq!(defs["decal"]["source"], "baked_plate");
    assert_eq!(
        defs["decal"]["face_selector"],
        json!({"and":["top",{"or":[{"from_part":"base_plate"},{"tag":"extra"}]},
            {"not":{"from_part":"sensor"}},{"material":2}]})
    );
    assert_eq!(defs["assembly"]["child"], "sensor");
    assert_eq!(defs["assembly"]["child_name"], "probe");
    let built = run(
        &session,
        json!({"tool":"build", "pose":{"kind":"at_time", "time_seconds":0.5}}),
    );
    assert!(!built.rejected(), "{:?}", built.gate_failures);
    assert_eq!(built.data["spatial_summary"]["part_count"], 2);
}
