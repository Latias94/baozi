use super::*;

#[test]
fn builds_clay_and_albedo_previews_with_distinct_recipe_colors() {
    use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
    use baozi::scene::{Image, ImageData};

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_json(
        dir,
        "recipe.json",
        &json!({
            "schema_version": 1,
            "materials": {
                "red": {"base_color": [1, 0, 0, 1]},
                "blue": {"base_color": [0, 0, 1, 1]}
            },
            "defs": {"part": {"op": "box", "size": [1, 1, 1]}},
            "roots": [
                {"source": "part", "material": "red", "transform": {"translate": [-0.75, 0, 0]}},
                {"source": "part", "material": "blue", "transform": {"translate": [0.75, 0, 0]}}
            ]
        }),
    );
    let report = build_ok(
        dir,
        "recipe.json",
        "parts.glb",
        &[
            "--render",
            "preview.png",
            "--mode",
            "clay,albedo",
            "--view",
            "front",
            "--size",
            "160",
        ],
    );
    assert_paths(
        &report["written_files"],
        &["parts.glb", "preview-clay.png", "preview-albedo.png"],
    );
    assert_eq!(report["renders"][0]["mode"], "clay");
    assert_eq!(report["renders"][1]["mode"], "albedo");
    assert_eq!(report["renders"][1]["coverage"]["textured_triangles"], 0);
    assert_eq!(
        report["renders"][1]["coverage"]["fallback_texture_triangles"],
        0
    );
    assert!(
        fs::read(dir.join("preview-clay.png"))
            .unwrap()
            .starts_with(PNG_SIGNATURE)
    );

    let image = Image::new(ImageData::Encoded {
        bytes: fs::read(dir.join("preview-albedo.png")).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    let decoded = decode_image_rgba8(
        &image,
        DecodeLimits::default(),
        &baozi::CancellationToken::new(),
    )
    .unwrap();
    let pixels = decoded.bytes.as_chunks::<4>().0;
    let red = pixels[80 * 160 + 38];
    let blue = pixels[80 * 160 + 122];
    assert!(red[0] > 200 && red[1] == 0 && red[2] == 0, "{red:?}");
    assert!(blue[2] > 200 && blue[0] == 0 && blue[1] == 0, "{blue:?}");
}

#[test]
fn asset_root_help_requires_a_stable_directory_tree() {
    let temp = tempfile::tempdir().unwrap();
    let output = run(temp.path(), &["build", "--help"]);
    assert_exit(&output, 0);
    let help = String::from_utf8(output.stdout).unwrap();
    let (_, asset_root) = help.split_once("--asset-root").unwrap();
    let (asset_root, _) = asset_root.split_once("--engine").unwrap();
    assert!(asset_root.contains("stable directory tree"), "{asset_root}");
}

#[test]
fn named_sidecars_make_build_keys_depend_on_the_output_basename() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);
    let a = build_ok(dir, "recipe.json", "a/chair.gltf", &[]);
    let b = build_ok(dir, "recipe.json", "b/chair.gltf", &[]);
    let c = build_ok(dir, "recipe.json", "a/table.gltf", &[]);

    assert_eq!(a["build_key"], b["build_key"]);
    assert_ne!(a["build_key"], c["build_key"]);
    for (path, uri) in [("a/chair.gltf", "chair.bin"), ("a/table.gltf", "table.bin")] {
        let gltf: Value = serde_json::from_slice(&fs::read(dir.join(path)).unwrap()).unwrap();
        assert_eq!(gltf["buffers"][0]["uri"], uri);
    }
}

#[test]
fn usdz_and_glb_reject_a_thin_wall_that_collapses_at_f32_precision() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_translated_wall(dir, 1.0, 16777216.5);
    for out in ["wall.glb", "wall.usdz"] {
        assert_precision_collapse(dir, out, &[]);
    }
    build_ok(dir, "wall.json", "wall.usdz", &["--no-f32-precision-check"]);
}

#[test]
fn strict_build_can_skip_export_position_precision_checks() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // These mesh-local coordinates round to f32 without collapsing any geometry.
    write_box_recipe(dir, "wall.json", [1.2, 2.0, 2.0]);
    for (out, code) in [
        ("wall.glb", "gltf.position_precision"),
        ("wall.usdz", "usd.position_precision"),
    ] {
        let checked = build(dir, "wall.json", out, &["--strict"]);
        assert_exit(&checked, 1);
        let report = read_report(&checked);
        assert!(report["diagnostics"].to_string().contains(code), "{report}");
        assert!(!dir.join(out).exists());

        let report = build_ok(
            dir,
            "wall.json",
            out,
            &["--strict", "--no-f32-precision-check"],
        );
        assert_paths(&report["written_files"], &[out]);
        assert!(
            !report["diagnostics"].to_string().contains(code),
            "{report}"
        );
        assert!(!fs::read(dir.join(out)).unwrap().is_empty());
    }
}

#[test]
fn checks_f32_precision_after_converting_to_unreal_centimeters() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // The two sides round to distinct f32 values in meters and to the same value in centimeters.
    write_translated_wall(dir, 0.002, 131072.007);
    build_ok(dir, "wall.json", "wall.stl", &["--dry-run"]);
    assert_precision_collapse(dir, "wall.stl", &["--target", "unreal"]);
    build_ok(
        dir,
        "wall.json",
        "wall.stl",
        &[
            "--target",
            "unreal",
            "--no-f32-precision-check",
            "--dry-run",
        ],
    );
}

fn write_translated_wall(dir: &Path, thickness: f64, x: f64) {
    write_json(
        dir,
        "wall.json",
        &json!({
            "schema_version": 1,
            "defs": {
                "box": {"op": "box", "size": [thickness, 2, 2]},
                "wall": {"op": "transform", "source": "box",
                         "transform": {"translate": [x, 0, 0]}}
            },
            "roots": [{"source": "wall"}]
        }),
    );
}

fn assert_precision_collapse(dir: &Path, out: &str, flags: &[&str]) {
    let output = build(dir, "wall.json", out, flags);
    assert_exit(&output, 1);
    let report = read_report(&output);
    assert!(
        report["diagnostics"]
            .to_string()
            .contains("precision collapse"),
        "{report}"
    );
    assert!(!dir.join(out).exists());
}

#[cfg(unix)]
#[test]
fn overwrite_rejects_primary_and_sidecar_symlinks() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);
    let unrelated = dir.join("unrelated");
    fs::write(&unrelated, b"untouched").unwrap();
    for (out, leaf) in [("out.glb", "out.glb"), ("out.gltf", "out.bin")] {
        let link = dir.join(leaf);
        symlink(&unrelated, &link).unwrap();
        let output = build(dir, "recipe.json", out, &["--overwrite"]);
        assert_exit(&output, 1);
        let report = read_report(&output);
        assert!(
            report["diagnostics"].to_string().contains("symlink"),
            "{report}"
        );
        assert_eq!(fs::read_link(&link).unwrap(), unrelated);
        assert_eq!(fs::read(&unrelated).unwrap(), b"untouched");
        assert_entries(dir, &["recipe.json", "unrelated", leaf]);
        fs::remove_file(link).unwrap();
    }
}

#[test]
fn publishes_and_replaces_a_single_glb_without_leaving_temporary_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);
    let report = build_ok(dir, "recipe.json", "out.glb", &[]);
    assert_paths(&report["written_files"], &["out.glb"]);
    let asset = dir.join("out.glb");
    let original = fs::read(&asset).unwrap();
    assert!(original.starts_with(b"glTF"));

    write_box_recipe(dir, "recipe.json", [2.0; 3]);
    assert_exit(&build(dir, "recipe.json", "out.glb", &[]), 1);
    assert_eq!(fs::read(&asset).unwrap(), original);
    build_ok(dir, "recipe.json", "out.glb", &["--overwrite"]);
    let updated = fs::read(asset).unwrap();
    assert!(updated.starts_with(b"glTF"));
    assert_ne!(updated, original);
    assert_entries(dir, &["recipe.json", "out.glb"]);
}
