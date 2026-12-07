use serde_json::{json, to_value};

use crate::edit::tests::{revision, run};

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
    for name in ["tagged", "painted", "inset", "extruded"] {
        assert_eq!(defs[name]["selector"], face("housing"), "{name}");
    }
    assert_eq!(defs["tagged"]["tag"], "body");
    assert_eq!(defs["shell"]["open_faces"], face("housing"));
    assert_eq!(defs["beveled"]["selector"], edge("housing"));
    assert_eq!(
        defs["subdivided"]["creases"][0]["selector"],
        edge("housing")
    );
    assert_eq!(defs["inset"]["source"], "housing");
    assert_eq!(defs["aligned"]["source"], "cover");
    assert_eq!(defs["aligned"]["target"], "housing");
    assert_eq!(renamed.roots[0].source, "housing");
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
