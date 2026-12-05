#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::encode_rgba8_png;
use serde_json::{Value, json};

const ASSET_ROOT: &[&str] = &["--asset-root", "assets"];
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn build(dir: &Path, recipe: &str, out: &str, flags: &[&str]) -> Output {
    run(
        dir,
        &[&["build", recipe, "--out", out, "--json"], flags].concat(),
    )
}

fn assert_exit(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn read_report(output: &Output) -> Value {
    // from_slice requires the entire stdout stream to be one JSON value.
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "expected one JSON report: {error}\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    assert!(report.is_object(), "{report}");
    report
}

fn build_ok(dir: &Path, recipe: &str, out: &str, flags: &[&str]) -> Value {
    let output = build(dir, recipe, out, flags);
    assert_exit(&output, 0);
    let report = read_report(&output);
    assert_path(&report["recipe"], recipe);
    assert_path(&report["output"], out);
    assert_eq!(report["dry_run"], flags.contains(&"--dry-run"));
    assert!(report["counts"].is_object(), "{report}");
    assert!(report["diagnostics"].is_array(), "{report}");
    assert!(report.get("lint").is_some(), "{report}");
    for key in ["renders", "planned_files", "written_files"] {
        assert!(report[key].is_array(), "{key}: {report}");
    }
    for key in ["recipe_digest", "build_key"] {
        let digest = report[key].as_str().unwrap();
        assert_eq!(digest.len(), 64, "{key}: {digest}");
        assert!(
            digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{digest}"
        );
    }
    report
}

fn assert_path(value: &Value, expected: &str) {
    assert!(
        Path::new(value.as_str().unwrap()).ends_with(expected),
        "expected {expected} in {value}"
    );
}

fn assert_paths(value: &Value, expected: &[&str]) {
    let paths = value.as_array().unwrap();
    assert_eq!(paths.len(), expected.len(), "{value}");
    for expected in expected {
        assert!(
            paths
                .iter()
                .any(|entry| Path::new(entry.as_str().unwrap()).ends_with(expected)),
            "missing {expected} in {value}"
        );
    }
}

fn assert_entries(dir: &Path, expected: &[&str]) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(entries, expected, "{}", dir.display());
}

fn write_json(dir: &Path, name: &str, value: &Value) {
    fs::write(dir.join(name), serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn write_box_recipe(dir: &Path, name: &str, size: [f64; 3]) {
    write_json(
        dir,
        name,
        &json!({
            "schema_version": 1,
            "defs": {"body": {"op": "box", "size": size}},
            "roots": [{"source": "body", "ground": true}]
        }),
    );
}

fn write_assembly_recipe(dir: &Path) {
    write_json(
        dir,
        "assembly.json",
        &json!({
            "schema_version": 1,
            "defs": {
                "stock": {"op": "box", "size": [2, 2, 2]},
                "cutter": {"op": "box", "size": [1, 1, 1]},
                "body": {
                    "op": "boolean", "operation": "difference", "left": "stock", "right": "cutter"
                },
                "panel": {"op": "box", "size": [1, 0.25, 1]}
            },
            "roots": [
                {"source": "body", "name": "housing", "ground": true},
                {"source": "panel", "name": "cover", "ground": true, "transform": {"translate": [3, 0, 0]}}
            ]
        }),
    );
}

fn write_external_recipe(dir: &Path, name: &str, logical_ref: &str) {
    write_json(
        dir,
        name,
        &json!({
            "schema_version": 1,
            "defs": {"part": {"op": "external_part", "logical_ref": logical_ref}},
            "roots": [{"source": "part"}]
        }),
    );
}

fn write_glb(dir: &Path, out: &str, size: [f64; 3], flags: &[&str]) {
    write_box_recipe(dir, "fixture.json", size);
    assert_exit(&build(dir, "fixture.json", out, flags), 0);
    fs::remove_file(dir.join("fixture.json")).unwrap();
}

fn write_texture(dir: &Path, pixel: [u8; 4]) {
    let bytes = encode_rgba8_png(2, 2, &pixel.repeat(4)).unwrap();
    fs::write(dir.join("albedo.png"), bytes).unwrap();
}

fn write_textured_gltf(dir: &Path) {
    let positions = [[0.0_f32, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
    let uvs = [[0.0_f32, 0.0], [0.0, 1.0], [1.0, 0.0]];
    let buffer: Vec<u8> = positions
        .into_iter()
        .flatten()
        .chain(uvs.into_iter().flatten())
        .flat_map(f32::to_le_bytes)
        .collect();
    fs::write(dir.join("mesh.bin"), &buffer).unwrap();
    write_texture(dir, [20, 40, 60, 255]);
    write_json(
        dir,
        "source.gltf",
        &json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 0, 1]},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
                {"buffer": 0, "byteOffset": 36, "byteLength": 24, "target": 34962}
            ],
            "buffers": [{"uri": "mesh.bin", "byteLength": buffer.len()}],
            "images": [{"uri": "albedo.png"}],
            "textures": [{"source": 0}],
            "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}]
        }),
    );
}

#[test]
fn builds_a_bevy_csg_assembly_with_lint_and_two_previews() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_assembly_recipe(dir);
    fs::create_dir(dir.join("previews")).unwrap();

    let report = build_ok(
        dir,
        "assembly.json",
        "assembly.glb",
        &[
            "--target",
            "bevy",
            "--lint",
            "--fail-on",
            "warning",
            "--render",
            "previews",
            "--mode",
            "clay,normals",
            "--size",
            "128",
        ],
    );
    assert_eq!(report["lint"]["passed"], true, "{report}");
    let paths = ["assembly.glb", "previews/clay.png", "previews/normals.png"];
    assert_paths(&report["planned_files"], &paths);
    assert_paths(&report["written_files"], &paths);
    let renders = report["renders"].as_array().unwrap();
    assert_eq!(renders.len(), 2, "{report}");
    for (mode, path) in [("clay", paths[1]), ("normals", paths[2])] {
        let render = renders
            .iter()
            .find(|render| render["mode"] == mode)
            .unwrap();
        assert_path(&render["path"], path);
        assert!(fs::read(dir.join(path)).unwrap().starts_with(PNG_SIGNATURE));
    }
    assert_entries(&dir.join("previews"), &["clay.png", "normals.png"]);

    let inspect = run(dir, &["inspect", "assembly.glb", "--strict", "--json"]);
    assert_exit(&inspect, 0);
    let inspected = read_report(&inspect);
    assert_eq!(inspected["format"], "gltf");
    assert_eq!(inspected["diagnostics"], json!([]));
    assert!(
        inspected["counts"]["meshes"].as_u64().unwrap() >= 2,
        "{inspected}"
    );
    assert!(
        inspected["counts"]["triangles"].as_u64().unwrap() > 24,
        "{inspected}"
    );
}

#[test]
fn dry_run_lints_and_plans_companions_and_previews_without_writes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_assembly_recipe(dir);
    fs::create_dir(dir.join("previews")).unwrap();
    let original = fs::read(dir.join("assembly.json")).unwrap();

    let report = build_ok(
        dir,
        "assembly.json",
        "assembly.gltf",
        &[
            "--dry-run",
            "--lint",
            "--render",
            "previews",
            "--mode",
            "clay,normals",
            "--size",
            "128",
        ],
    );
    assert_eq!(report["lint"]["passed"], true, "{report}");
    assert_paths(
        &report["planned_files"],
        &[
            "assembly.gltf",
            "assembly.bin",
            "previews/clay.png",
            "previews/normals.png",
        ],
    );
    assert_eq!(report["renders"].as_array().unwrap().len(), 2, "{report}");
    assert_eq!(report["written_files"], json!([]));
    assert_entries(dir, &["assembly.json", "previews"]);
    assert_entries(&dir.join("previews"), &[]);
    assert_eq!(fs::read(dir.join("assembly.json")).unwrap(), original);
}

#[test]
fn rejects_conflicting_build_flags() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);

    for (flags, names) in [
        (&["--fail-on", "warning"][..], ["--fail-on", "--lint"]),
        (&["--mode", "normals"][..], ["--mode", "--render"]),
        (
            &[
                "--render",
                "preview.png",
                "--layout",
                "quad",
                "--view",
                "front",
            ][..],
            ["--layout", "--view"],
        ),
    ] {
        let output = build(dir, "recipe.json", "out.glb", flags);
        assert_exit(&output, 2);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            names.into_iter().all(|name| stderr.contains(name)),
            "{stderr}"
        );
        assert!(output.stdout.is_empty(), "{output:?}");
    }
    assert_entries(dir, &["recipe.json"]);
}

#[test]
fn kitbashes_external_part_and_solid_and_tracks_asset_changes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("assets")).unwrap();
    write_glb(dir, "assets/source.glb", [1.0; 3], &[]);
    write_json(
        dir,
        "kitbash.json",
        &json!({
            "schema_version": 1,
            "defs": {
                "part": {"op": "external_part", "logical_ref": "source.glb"},
                "solid": {"op": "external_solid", "logical_ref": "source.glb"}
            },
            "roots": [
                {"source": "part"},
                {"source": "solid", "transform": {"translate": [4, 0, 0]}}
            ]
        }),
    );

    let options = [ASSET_ROOT, &["--overwrite"]].concat();
    let first = build_ok(dir, "kitbash.json", "out.glb", &options);
    assert_paths(&first["written_files"], &["out.glb"]);
    assert!(first["counts"]["meshes"].as_u64().unwrap() >= 2, "{first}");
    let inspect = run(dir, &["inspect", "out.glb", "--strict", "--json"]);
    assert_exit(&inspect, 0);
    let options = [options.as_slice(), &["--dry-run"]].concat();
    let repeated = build_ok(dir, "kitbash.json", "out.glb", &options);
    assert_eq!(first["build_key"], repeated["build_key"]);

    write_glb(dir, "assets/source.glb", [2.0; 3], &["--overwrite"]);
    let changed = build_ok(dir, "kitbash.json", "out.glb", &options);
    assert_eq!(first["recipe_digest"], changed["recipe_digest"]);
    assert_ne!(first["build_key"], changed["build_key"]);
}

#[test]
fn tracks_a_texture_only_change_in_the_build_key() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let assets = dir.join("assets");
    fs::create_dir(&assets).unwrap();
    write_textured_gltf(&assets);
    write_external_recipe(dir, "recipe.json", "source.gltf");

    let options = [ASSET_ROOT, &["--dry-run"]].concat();
    let first = build_ok(dir, "recipe.json", "out.glb", &options);
    assert_eq!(first["counts"]["images"], 1, "{first}");
    write_texture(&assets, [90, 40, 60, 255]);
    let changed = build_ok(dir, "recipe.json", "out.glb", &options);
    assert_eq!(first["recipe_digest"], changed["recipe_digest"]);
    assert_ne!(first["build_key"], changed["build_key"]);
    assert_entries(dir, &["assets", "recipe.json"]);
}

#[test]
fn rejects_external_traversal_out_of_the_asset_root() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("assets")).unwrap();
    write_glb(dir, "outside.glb", [1.0; 3], &[]);
    write_external_recipe(dir, "recipe.json", "../outside.glb");

    assert_exit(&build(dir, "recipe.json", "out.glb", ASSET_ROOT), 1);
    assert_entries(dir, &["assets", "outside.glb", "recipe.json"]);
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_to_external_assets_and_nested_buffers_or_textures_outside_root() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let nested = dir.join("assets/nested");
    fs::create_dir_all(&nested).unwrap();
    write_glb(dir, "outside.glb", [1.0; 3], &[]);
    symlink(dir.join("outside.glb"), nested.join("link.glb")).unwrap();
    write_external_recipe(dir, "recipe.json", "nested/link.glb");
    assert_exit(&build(dir, "recipe.json", "out.glb", ASSET_ROOT), 1);

    write_textured_gltf(&nested);
    write_external_recipe(dir, "recipe.json", "nested/source.gltf");
    build_ok(
        dir,
        "recipe.json",
        "out.glb",
        &[ASSET_ROOT, &["--dry-run"]].concat(),
    );
    for name in ["mesh.bin", "albedo.png"] {
        let inside = nested.join(name);
        let outside = dir.join(name);
        fs::rename(&inside, &outside).unwrap();
        symlink(&outside, &inside).unwrap();
        assert_exit(&build(dir, "recipe.json", "out.glb", ASSET_ROOT), 1);
        assert_entries(dir, &["assets", "outside.glb", "recipe.json", name]);
        fs::remove_file(&inside).unwrap();
        fs::rename(&outside, &inside).unwrap();
    }
}

#[test]
fn refuses_to_overwrite_the_recipe_or_any_resolved_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let assets = dir.join("assets");
    fs::create_dir(&assets).unwrap();
    write_glb(dir, "assets/source.glb", [1.0; 3], &[]);
    write_textured_gltf(&assets);
    // Use a supported output extension so a format error cannot mask an input collision.
    let recipe = "recipe.glb";
    write_json(
        dir,
        recipe,
        &json!({
            "schema_version": 1,
            "defs": {
                "solid": {"op": "external_solid", "logical_ref": "source.glb"},
                "part": {"op": "external_part", "logical_ref": "source.gltf"}
            },
            "roots": [{"source": "solid"}, {"source": "part", "transform": {"translate": [3, 0, 0]}}]
        }),
    );
    let options = [ASSET_ROOT, &["--overwrite"]].concat();
    build_ok(
        dir,
        recipe,
        "out.glb",
        &[options.as_slice(), &["--dry-run"]].concat(),
    );
    for (out, render, protected) in [
        (recipe, "preview.png", recipe),
        ("assets/source.glb", "preview.png", "assets/source.glb"),
        ("out.glb", recipe, recipe),
        ("out.glb", "assets/albedo.png", "assets/albedo.png"),
        ("assets/mesh.gltf", "preview.png", "assets/mesh.bin"),
    ] {
        let original = fs::read(dir.join(protected)).unwrap();
        let flags = [options.as_slice(), &["--render", render, "--size", "128"]].concat();
        assert_exit(&build(dir, recipe, out, &flags), 1);
        assert_eq!(
            fs::read(dir.join(protected)).unwrap(),
            original,
            "{protected}"
        );
        assert_entries(dir, &["assets", recipe]);
        assert_entries(
            &assets,
            &["albedo.png", "mesh.bin", "source.glb", "source.gltf"],
        );
    }
}

#[test]
fn refuses_to_publish_colliding_primary_companion_and_render_outputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);

    for (out, render) in [("out.glb", "out.glb"), ("out.gltf", "out.bin")] {
        let flags = ["--overwrite", "--render", render, "--size", "128"];
        assert_exit(&build(dir, "recipe.json", out, &flags), 1);
        assert_entries(dir, &["recipe.json"]);
    }
}

#[cfg(unix)]
#[test]
fn refuses_an_output_that_is_a_hardlink_to_an_input() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("assets")).unwrap();
    write_glb(dir, "assets/source.glb", [1.0; 3], &[]);
    write_external_recipe(dir, "recipe.json", "source.glb");
    fs::hard_link(dir.join("assets/source.glb"), dir.join("alias.glb")).unwrap();
    let original = fs::read(dir.join("alias.glb")).unwrap();

    let flags = [
        ASSET_ROOT,
        &["--overwrite", "--render", "preview.png", "--size", "128"],
    ]
    .concat();
    assert_exit(&build(dir, "recipe.json", "alias.glb", &flags), 1);
    assert_entries(dir, &["alias.glb", "assets", "recipe.json"]);
    assert_eq!(fs::read(dir.join("alias.glb")).unwrap(), original);
    assert_eq!(fs::read(dir.join("assets/source.glb")).unwrap(), original);
}

#[test]
fn overwrite_replaces_existing_non_inputs_only_when_requested() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "recipe.json", [1.0; 3]);
    let preview = dir.join("preview.png");
    let sentinel = b"existing preview";
    fs::write(&preview, sentinel).unwrap();
    let flags = ["--render", "preview.png", "--size", "128"];

    assert_exit(&build(dir, "recipe.json", "out.glb", &flags), 1);
    assert_eq!(fs::read(&preview).unwrap(), sentinel);
    assert_entries(dir, &["preview.png", "recipe.json"]);

    let report = build_ok(
        dir,
        "recipe.json",
        "out.glb",
        &[&flags[..], &["--overwrite"]].concat(),
    );
    assert_paths(&report["written_files"], &["out.glb", "preview.png"]);
    assert!(fs::read(&preview).unwrap().starts_with(PNG_SIGNATURE));
    assert!(fs::read(dir.join("out.glb")).unwrap().starts_with(b"glTF"));
    assert_entries(dir, &["out.glb", "preview.png", "recipe.json"]);
}

#[test]
fn failed_lint_threshold_leaves_no_asset_or_preview() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // A grounded triangle has the quality.open_surface informational finding.
    fs::write(
        dir.join("open.obj"),
        "v 0 0 0\nv 0 0 1\nv 1 0 0\nvn 0 1 0\nf 1//1 2//1 3//1\n",
    )
    .unwrap();
    write_external_recipe(dir, "recipe.json", "open.obj");
    let flags = ["--lint", "--render", "preview.png", "--size", "128"];
    let relaxed = build_ok(
        dir,
        "recipe.json",
        "out.glb",
        &[&flags[..], &["--fail-on", "warning", "--dry-run"]].concat(),
    );
    assert_eq!(relaxed["lint"]["passed"], true, "{relaxed}");

    let failed = build(
        dir,
        "recipe.json",
        "out.glb",
        &[&flags[..], &["--fail-on", "info"]].concat(),
    );
    assert_exit(&failed, 1);
    let report = read_report(&failed);
    assert_eq!(
        report["lint"]["summary"],
        json!({"errors": 0, "warnings": 0, "infos": 1})
    );
    assert_eq!(report["lint"]["passed"], false);
    assert_eq!(report["written_files"], json!([]));
    assert_entries(dir, &["open.obj", "recipe.json"]);
}

#[cfg(test)]
mod regressions {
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
}
