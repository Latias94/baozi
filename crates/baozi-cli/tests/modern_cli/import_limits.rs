use super::*;

#[test]
fn resource_limits_apply_to_all_imports_and_each_side_of_diff() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("partial.obj"), PARTIAL_OBJ).unwrap();
    fs::write(
        dir.path().join("small.gltf"),
        r#"{"asset":{"version":"2.0"}}"#,
    )
    .unwrap();
    for (flag, amount) in [
        ("--max-file-bytes", "45"),
        ("--max-total-bytes", "45"),
        ("--max-vertices", "2"),
        ("--max-indices", "2"),
        ("--max-meshes", "0"),
    ] {
        for prefix in [
            &["inspect", "partial.obj"][..],
            &["validate", "partial.obj"],
            &["diff", "small.gltf", "partial.obj"],
            &["diff", "partial.obj", "small.gltf"],
            &["convert", "partial.obj", "out.glb"],
        ] {
            let args = [prefix, &[flag, amount]].concat();
            failure(&run(dir.path(), &args), 1, "error: import partial.obj:");
        }
    }
}

#[test]
fn inspects_a_draco_compressed_gltf_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let asset =
        root.join("tools/consumers/assets/fixtures/upstream/Models/Box/glTF-Draco/Box.gltf");
    let output = run(&root, &["inspect", "--json", asset.to_str().unwrap()]);
    let decoded = report(&output);
    assert_eq!(decoded["format"], "gltf");
    assert_eq!(decoded["counts"]["vertices"], 24);
    assert_eq!(decoded["counts"]["triangles"], 12);
    assert_eq!(decoded["bounds"]["min"], json!([-0.5, -0.5, -0.5]));
    assert_eq!(decoded["bounds"]["max"], json!([0.5, 0.5, 0.5]));
}
