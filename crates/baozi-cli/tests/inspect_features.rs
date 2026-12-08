use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn inspect_only_adds_feature_details_when_requested() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("rig.gltf"),
        r#"{
          "asset":{"version":"2.0"},
          "scene":0,
          "scenes":[{"name":"Rig","nodes":[0,1],"extras":{"nested":{"kept":true}}}],
          "nodes":[{"camera":0,"extras":{"nested":[{"kept":true}]}},{"camera":0}],
          "cameras":[{
            "type":"perspective",
            "perspective":{"yfov":0.8,"znear":0.1},
            "extras":{"nested":[{"kept":true}]}
          }]
        }"#,
    )
    .unwrap();

    let text = run(directory.path(), &["inspect", "rig.gltf"]);
    let with_features = run(directory.path(), &["inspect", "--features", "rig.gltf"]);
    assert!(text.status.success(), "{text:?}");
    assert!(with_features.status.success(), "{with_features:?}");
    assert_eq!(text.stderr, with_features.stderr);
    let text = std::str::from_utf8(&text.stdout).unwrap();
    assert!(!text.contains("Features:"));
    let with_features = std::str::from_utf8(&with_features.stdout).unwrap();
    assert_eq!(
        with_features.strip_prefix(text),
        Some(concat!(
            "Features:\n",
            "  Cameras: node#0, node#1, camera#0\n",
            "  Metadata: scene, node#0, camera#0\n"
        ))
    );

    let plain = run(directory.path(), &["inspect", "rig.gltf", "--json"]);
    let json_args = ["inspect", "rig.gltf", "--json", "--features", "--strict"];
    let json = run(directory.path(), &json_args);
    assert!(plain.status.success(), "{plain:?}");
    assert!(json.status.success(), "{json:?}");
    assert_eq!(plain.stderr, json.stderr);
    assert_eq!(json.stdout, run(directory.path(), &json_args).stdout);
    let plain: Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert!(plain.get("features").is_none());
    let mut json: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        json.as_object_mut().unwrap().remove("features"),
        Some(json!({
            "cameras": [
                {"kind":"node","id":0},
                {"kind":"node","id":1},
                {"kind":"camera","id":0}
            ],
            "metadata": [
                {"kind":"scene"},
                {"kind":"node","id":0},
                {"kind":"camera","id":0}
            ]
        }))
    );
    assert_eq!(json, plain);
}

#[test]
fn an_empty_audit_is_explicit_and_the_flag_is_inspect_only() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("empty.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{}]}"#,
    )
    .unwrap();

    let text = run(directory.path(), &["inspect", "empty.gltf", "--features"]);
    assert!(text.status.success(), "{text:?}");
    assert!(text.stdout.ends_with(b"Features:\n  (none)\n"), "{text:?}");
    let parts = run(directory.path(), &["inspect", "empty.gltf", "--parts"]);
    assert!(parts.status.success(), "{parts:?}");
    assert!(parts.stdout.ends_with(b"Parts:\n  (none)\n"), "{parts:?}");
    let json = run(
        directory.path(),
        &["inspect", "empty.gltf", "--features", "--json"],
    );
    assert!(json.status.success(), "{json:?}");
    let report: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report.get("features"), Some(&json!({})));

    for mode in ["--scenes", "--deps"] {
        let result = run(
            directory.path(),
            &["inspect", "empty.gltf", mode, "--features"],
        );
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
    }
}
