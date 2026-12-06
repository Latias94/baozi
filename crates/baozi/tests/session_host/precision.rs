use baozi::session::{BaoziSessionHost, MemoryStore, Session, SessionControl, SessionReceipt};
use serde_json::json;

fn export_thin_wall(precision_check: bool, target: &str, filenames: &[&str]) -> SessionReceipt {
    // The legacy CLI fixture remains distinguishable in meters and collapses in Unreal centimeters.
    let request = json!({
        "tool": "edit", "request_id": "wall", "expected_head": "force_latest",
        "ops": [
            {"op": "replace_recipe", "recipe": {
                "schema_version": 1,
                "defs": {
                    "box": {"op": "box", "size": [0.002, 2, 2]},
                    "wall": {"op": "transform", "source": "box",
                             "transform": {"translate": [131072.007, 0, 0]}},
                },
                "roots": [{"source": "wall"}],
            }},
            {"op": "set_compile_profile", "profile": {"validate_f32_export_precision": precision_check}},
        ],
        "verify": {"strict": false},
        "outputs": {
            "delivery": {"target": target},
            "exports": filenames.iter().map(|name| json!({"filename": name})).collect::<Vec<_>>(),
        },
    });
    Session::new(MemoryStore::new())
        .with_host(BaoziSessionHost)
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn assert_precision_collapse(receipt: SessionReceipt) {
    assert!(!receipt.committed);
    assert_eq!(receipt.head.commit_seq, 0);
    assert!(receipt.artifacts.is_empty());
    assert!(
        receipt
            .gate_failures
            .iter()
            .any(|failure| failure.message.contains("precision collapse")),
        "{:?}",
        receipt.gate_failures
    );
}

#[test]
fn thin_wall_precision_is_checked_after_unreal_stl_conditioning() {
    let meters = export_thin_wall(true, "none", &["wall.stl"]);
    assert!(meters.committed, "{:?}", meters.gate_failures);
    assert_eq!(meters.artifacts.len(), 1);

    assert_precision_collapse(export_thin_wall(true, "unreal", &["wall.stl"]));

    let opt_out = export_thin_wall(false, "unreal", &["wall.stl"]);
    assert!(opt_out.committed, "{:?}", opt_out.gate_failures);
    assert_eq!(opt_out.artifacts.len(), 1);
}

#[cfg(feature = "export-gltf")]
#[test]
fn thin_wall_precision_is_checked_again_for_the_second_export_format() {
    let glb = export_thin_wall(true, "unreal", &["wall.glb"]);
    assert!(glb.committed, "{:?}", glb.gate_failures);
    assert_eq!(glb.artifacts.len(), 1);

    assert_precision_collapse(export_thin_wall(true, "unreal", &["wall.glb", "wall.stl"]));
}
