use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{ImportMode, Importer};
use serde_json::{Value, json};

const STL: &str = "solid triangle
facet normal 0 0 1
outer loop
vertex 0 0 0
vertex 1 0 0
vertex 0 1 0
endloop
endfacet
endsolid triangle
";
const OBJ: &str =
    "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.25 0.25\nvt 0.75 0.25\nvt 0.25 0.75\nf 1/1 2/2 3/3\n";
const PARTIAL_OBJ: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.5\nvn 0 0 1\n  f 1/1/1 2//1 3/1\n";

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("baozi starts")
}

fn inspect(dir: &Path, filename: &str) -> Value {
    let output = run(dir, &["inspect", filename, "--json"]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("one JSON report")
}

fn failed<'a>(output: &'a Output, stage: &str) -> &'a str {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let prefix = format!("error: {stage} ");
    assert!(
        stderr.lines().any(|line| line.starts_with(&prefix)),
        "{stderr}"
    );
    stderr
}

#[test]
fn inspect_json_reports_scene_space_bounds_and_geometry_counts() {
    let dir = tempfile::tempdir().unwrap();
    let input = "quad mesh.obj";
    fs::write(
        dir.path().join(input),
        "v 0 0 0\nv 2 0 0\nv 2 3 0\nv 0 3 0\nf 1 2 3 4\nl 1 2\n",
    )
    .unwrap();

    assert_eq!(
        inspect(dir.path(), input),
        json!({
            "format": "obj",
            "name": null,
            "scene_space": {
                "handedness": null,
                "up_axis": null,
                "front_axis": null,
                "unit_scale_to_meters": null,
                "front_face_winding": null,
                "uv_origin": "BottomLeft"
            },
            "bounds": {"min": [0.0, 0.0, 0.0], "max": [2.0, 3.0, 0.0]},
            "counts": {
                "nodes": 1, "meshes": 1, "primitives": 2, "vertices": 6,
                "triangles": 2, "materials": 0, "images": 0, "skins": 0,
                "animations": 0, "variants": 0
            },
            "diagnostics": []
        })
    );

    fs::write(
        dir.path().join("empty.gltf"),
        r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"name":"Empty stage"}]}"#,
    )
    .unwrap();
    let empty = inspect(dir.path(), "empty.gltf");
    assert_eq!(empty["name"], "Empty stage");
    assert_eq!(empty["bounds"], Value::Null);
}

#[test]
fn import_modes_report_diagnostics_with_source_locations() {
    let dir = tempfile::tempdir().unwrap();
    let input = "partial mesh.obj";
    fs::write(dir.path().join(input), PARTIAL_OBJ).unwrap();

    let report = inspect(dir.path(), input);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    let warning = &diagnostics[0];
    assert_eq!(warning["code"], "obj.partial_texcoord_channel");
    assert_eq!(warning["severity"], "warning");
    assert!(warning["message"].is_string());
    assert_eq!(
        warning["location"],
        json!({
            "path": input,
            "line": 6,
            "column": 3,
            "byte_span": {"start": PARTIAL_OBJ.find("f 1/").unwrap(), "end": PARTIAL_OBJ.len() - 1}
        })
    );

    let validated = run(dir.path(), &["validate", input]);
    assert!(validated.status.success(), "{validated:?}");
    assert!(String::from_utf8_lossy(&validated.stdout).contains("Valid"));
    let stderr = String::from_utf8_lossy(&validated.stderr);
    assert!(
        stderr.contains("import: warning[obj.partial_texcoord_channel]"),
        "{stderr}"
    );
    assert!(stderr.contains("partial mesh.obj:6:3"), "{stderr}");

    for args in [
        &["inspect", input, "--json", "--strict"][..],
        &["validate", input, "--strict"],
        &["convert", input, "rejected.glb", "--strict"],
    ] {
        let output = run(dir.path(), args);
        let stderr = failed(&output, "import");
        assert!(stderr.contains("partial mesh.obj:6:3"), "{stderr}");
    }
    assert!(!dir.path().join("rejected.glb").exists());

    let missing = "missing material.obj";
    let with_mtllib = format!("# Materials\n  mtllib missing.mtl\n{OBJ}");
    fs::write(dir.path().join(missing), with_mtllib).unwrap();
    let result = run(dir.path(), &["validate", missing, "--strict"]);
    let stderr = failed(&result, "import");
    assert!(stderr.contains("missing material.obj:2:3"), "{stderr}");
}

#[test]
fn convert_stl_and_obj_then_inspect_glb() {
    let dir = tempfile::tempdir().unwrap();
    for (input, data, output, options) in [
        (
            "triangle mesh.stl",
            STL,
            "from stl.glb",
            &["--preset", "fast", "--strict"][..],
        ),
        (
            "triangle mesh.obj",
            OBJ,
            "from obj.glb",
            &[
                "--space",
                "unity",
                "--preset",
                "max",
                "--flip-uvs",
                "--optimize",
            ],
        ),
    ] {
        fs::write(dir.path().join(input), data).unwrap();
        let mut args = vec!["convert", input, output];
        args.extend_from_slice(options);
        let converted = run(dir.path(), &args);
        assert!(converted.status.success(), "{converted:?}");
        assert!(
            fs::read(dir.path().join(output))
                .unwrap()
                .starts_with(b"glTF")
        );
        if input.ends_with(".obj") {
            let stderr = String::from_utf8_lossy(&converted.stderr);
            assert!(
                stderr.contains("postprocess: warning[flip_uvs]"),
                "{stderr}"
            );
        }

        let report = inspect(dir.path(), output);
        assert_eq!(report["format"], "gltf");
        assert_eq!(report["scene_space"]["handedness"], "RightHanded");
        assert_eq!(report["scene_space"]["uv_origin"], "TopLeft");
        assert_eq!(report["counts"]["triangles"], 1);
        assert_eq!(report["counts"]["vertices"], 3);
    }
}

#[test]
fn convert_optimize_prunes_unused_nodes_without_selecting_a_preset() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("nodes.gltf"),
        r#"{
            "asset": {"version": "2.0"},
            "nodes": [{"name": "Unused"}, {"name": "Retained", "extras": {"keep": true}}],
            "scenes": [{"nodes": [0, 1]}],
            "scene": 0
        }"#,
    )
    .unwrap();

    let baseline = run(
        dir.path(),
        &["convert", "nodes.gltf", "baseline.glb", "--strict"],
    );
    assert!(baseline.status.success(), "{baseline:?}");
    let optimized = run(
        dir.path(),
        &[
            "convert",
            "nodes.gltf",
            "optimized.glb",
            "--optimize",
            "--strict",
        ],
    );
    assert!(optimized.status.success(), "{optimized:?}");
    assert_eq!(inspect(dir.path(), "baseline.glb")["counts"]["nodes"], 2);
    assert_eq!(inspect(dir.path(), "optimized.glb")["counts"]["nodes"], 1);
}

#[test]
fn convert_optimizes_polygon_indices_for_gltf() {
    let dir = tempfile::tempdir().unwrap();
    let input = "quads.obj";
    let mut obj = String::new();
    for patch in 0..8 {
        for (x, y) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)] {
            writeln!(obj, "v {} {y} 0", patch * 3 + x).unwrap();
        }
    }
    for [left, right, top_right, top_left] in [[1, 2, 5, 4], [2, 3, 6, 5]] {
        for patch in 0..8 {
            let base = patch * 6;
            writeln!(
                obj,
                "f {} {} {} {}",
                base + left,
                base + right,
                base + top_right,
                base + top_left
            )
            .unwrap();
        }
    }
    fs::write(dir.path().join(input), obj).unwrap();
    let convert = |name, options: &[&str]| {
        let mut args = vec!["convert", input, name, "--space", "gltf", "--strict"];
        args.extend_from_slice(options);
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{output:?}");
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_file(dir.path().join(name))
            .unwrap()
            .scene
    };
    let baseline = convert("quad.glb", &[]);
    let optimized = convert("quad-opt.GLB", &["--optimize"]);
    assert_eq!(baseline.compute_bounds(), optimized.compute_bounds());
    let cache_misses = |scene: baozi::Scene| {
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.face_count(), 32);
        let mut cache = Vec::new();
        let mut misses = 0;
        for &index in primitive.indices.as_deref().unwrap() {
            if let Some(hit) = cache.iter().position(|&cached| cached == index) {
                cache.remove(hit);
            } else {
                misses += 1;
            }
            cache.insert(0, index);
            cache.truncate(16);
        }
        misses
    };
    let before = cache_misses(baseline);
    let after = cache_misses(optimized);
    assert!(
        after < before,
        "{after} optimized misses vs {before} before"
    );
}

#[test]
fn convert_writes_self_contained_gltf_for_similar_output_names() {
    let dir = tempfile::tempdir().unwrap();
    for (input, output, width) in [
        ("original.stl", "my scene.gltf", "1"),
        ("wider.stl", "my_scene.gltf", "2"),
    ] {
        let source = STL.replace("vertex 1 0 0", &format!("vertex {width} 0 0"));
        fs::write(dir.path().join(input), source).unwrap();
        let result = run(dir.path(), &["convert", input, output, "--strict"]);
        assert!(result.status.success(), "{result:?}");
        assert_eq!(inspect(dir.path(), output)["counts"]["triangles"], 1);
    }
    assert!(!dir.path().join("my_scene.bin").exists());
}

#[test]
fn convert_reports_export_loss_and_rejects_it_in_strict_mode() {
    let dir = tempfile::tempdir().unwrap();
    let input = "triangle mesh.obj";
    fs::write(dir.path().join(input), OBJ).unwrap();

    let converted = run(dir.path(), &["convert", input, "lenient.ply"]);
    assert!(converted.status.success(), "{converted:?}");
    let stderr = String::from_utf8_lossy(&converted.stderr);
    assert!(stderr.contains("export: warning[ply.space]"), "{stderr}");
    assert!(dir.path().join("lenient.ply").is_file());

    let rejected = run(dir.path(), &["convert", input, "strict.ply", "--strict"]);
    let stderr = failed(&rejected, "export");
    assert!(stderr.contains("ply.space"), "{stderr}");
    assert!(!dir.path().join("strict.ply").exists());
}

#[test]
fn convert_returns_an_error_when_the_output_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("triangle mesh.stl"), STL).unwrap();
    let output = "missing folder/out mesh.glb";

    let result = run(dir.path(), &["convert", "triangle mesh.stl", output]);
    let stderr = failed(&result, "export");
    assert!(stderr.contains("out mesh.glb"), "{stderr}");
    assert!(!dir.path().join(output).exists());
}
