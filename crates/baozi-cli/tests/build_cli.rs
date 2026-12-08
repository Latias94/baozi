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
fn dry_run_plans_existing_outputs_without_overwriting_them() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_box_recipe(dir, "box.recipe.json", [1.0; 3]);
    for name in ["box.gltf", "box.bin", "box.png"] {
        fs::write(dir.join(name), b"original").unwrap();
    }
    let flags = &["--render", "box.png", "--size", "64"];
    let normal = build(dir, "box.recipe.json", "box.gltf", flags);
    assert_exit(&normal, 1);
    assert!(String::from_utf8_lossy(&normal.stderr).contains("output exists"));

    let report = build_ok(
        dir,
        "box.recipe.json",
        "box.gltf",
        &[flags.as_slice(), &["--dry-run"]].concat(),
    );
    assert_paths(
        &report["planned_files"],
        &["box.gltf", "box.bin", "box.png"],
    );
    assert_eq!(report["written_files"], json!([]));
    for name in ["box.gltf", "box.bin", "box.png"] {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"original");
    }
}

#[test]
fn dry_run_can_compile_lint_or_render_without_an_asset_output() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("model.bzi"),
        "bzi 1\nbody = box(1m, 1m, 1m)\nroot {source: body, ground: true}\n",
    )
    .unwrap();
    let compiled = run(dir, &["build", "model.bzi", "--dry-run", "--json"]);
    assert_exit(&compiled, 0);
    let report = read_report(&compiled);
    assert_eq!(report["dry_run"], true);
    assert_eq!(report["counts"]["triangles"], 12);
    assert!(report["output"].is_null());
    assert!(report["lint"].is_null());
    assert_eq!(report["planned_files"], json!([]));
    assert_eq!(report["written_files"], json!([]));

    let audited = run(
        dir,
        &[
            "build",
            "model.bzi",
            "--dry-run",
            "--lint",
            "--check-contacts",
            "--json",
        ],
    );
    assert_exit(&audited, 0);
    let report = read_report(&audited);
    assert!(report["output"].is_null());
    assert_eq!(report["lint"]["passed"], true);
    assert_eq!(report["lint"]["contacts"]["body_count"], 1);
    assert_eq!(report["planned_files"], json!([]));
    assert_eq!(report["written_files"], json!([]));

    let rendered = run(
        dir,
        &[
            "build",
            "model.bzi",
            "--dry-run",
            "--render",
            "preview.png",
            "--size",
            "64",
            "--json",
        ],
    );
    assert_exit(&rendered, 0);
    assert_paths(&read_report(&rendered)["planned_files"], &["preview.png"]);
    assert_entries(dir, &["model.bzi"]);

    for flags in [&[][..], &["--lint"]] {
        let output = run(dir, &[&["build", "model.bzi"][..], flags].concat());
        assert_exit(&output, 2);
        assert!(String::from_utf8_lossy(&output.stderr).contains("--out"));
    }
}

#[test]
fn double_precision_mesh_formats_keep_geometry_that_would_weld_in_f32() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("micro.bzi"),
        "bzi 1\nbody = box(1mm, 1mm, 1mm)\nroot {source: body, translate: [100000m, 0, 0]}\n",
    )
    .unwrap();
    let failed = build(dir, "micro.bzi", "micro.glb", &[]);
    assert_exit(&failed, 1);
    assert!(String::from_utf8_lossy(&failed.stderr).contains("f32 quantization"));
    assert!(!dir.join("micro.glb").exists());

    build_ok(dir, "micro.bzi", "micro.obj", &[]);
    let obj = fs::read_to_string(dir.join("micro.obj")).unwrap();
    let mut x: Vec<f64> = obj
        .lines()
        .filter_map(|line| line.strip_prefix("v "))
        .map(|vertex| vertex.split_whitespace().next().unwrap().parse().unwrap())
        .collect();
    x.sort_by(f64::total_cmp);
    assert!((x.last().unwrap() - x.first().unwrap() - 0.001).abs() < 1e-9);

    build_ok(dir, "micro.bzi", "micro.ply", &[]);
    let ply = fs::read(dir.join("micro.ply")).unwrap();
    assert!(
        ply.windows(b"property double x\n".len())
            .any(|bytes| bytes == b"property double x\n")
    );
}

#[test]
fn build_conditions_and_fits_an_external_solid_before_cutting_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_glb(dir, "stock.glb", [2.0; 3], &[]);
    let source = r#"bzi 1
hole = box(200mm, 200mm, 2m)
cut = external_solid("stock.glb")
    | condition_external {steps: [weld_vertices {}]}
    | fit_bounds {target_extent_m: 1m, ground_y: false}
    | difference(hole)
root {source: cut}
"#;
    fs::write(dir.join("cut.bzi"), source).unwrap();
    assert_exit(&run(dir, &["check", "cut.bzi", "--json"]), 0);
    let report = build_ok(dir, "cut.bzi", "cut.glb", &[]);
    assert_eq!(report["cleanup"][0]["logical_ref"], "stock.glb");
    assert!(report["counts"]["triangles"].as_u64().unwrap() > 12);

    fs::write(
        dir.join("part.bzi"),
        source.replace("external_solid", "external_part"),
    )
    .unwrap();
    for (command, flags) in [("check", &[][..]), ("build", &["--out", "part.glb"][..])] {
        let output = run(dir, &[&[command, "part.bzi"][..], flags].concat());
        assert_exit(&output, 1);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            text.contains("import the mesh with external_solid(...) instead of external_part(...)"),
            "{text}"
        );
    }
}

#[test]
fn lint_compiles_recipes_and_identifies_colliding_pairs_in_text() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("pair.bzi"),
        r#"bzi 1
body = box(1m, 1m, 1m)
place {source: body, name: stationary}
place {source: body, name: mover, translate: [400mm, 200mm, 100mm]}
"#,
    )
    .unwrap();
    write_box_recipe(dir, "single.recipe.json", [1.0; 3]);
    let result = run(
        dir,
        &["lint", "single.recipe.json", "--check-contacts", "--json"],
    );
    assert_exit(&result, 0);
    assert_eq!(read_report(&result)["contacts"]["body_count"], 1);

    let flags = ["lint", "pair.bzi", "--check-contacts", "--kinematic-sweep"];
    let result = run(dir, &[flags.as_slice(), &["--json"]].concat());
    assert_exit(&result, 1);
    let report = read_report(&result);
    assert_eq!(report["contacts"]["status_counts"]["intersecting"], 1);
    assert_eq!(
        report["kinematic_sweep"]["collisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let result = run(dir, &flags);
    assert_exit(&result, 1);
    let text = String::from_utf8_lossy(&result.stdout);
    for code in ["contact.intersecting", "kinematic_sweep.intersecting"] {
        let (_, details) = text.split_once(code).unwrap();
        let details = details.lines().take(2).collect::<Vec<_>>().join("\n");
        assert!(
            details.contains("stationary") && details.contains("mover"),
            "{text}"
        );
    }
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
#[path = "build_cli/regressions.rs"]
mod regressions;
