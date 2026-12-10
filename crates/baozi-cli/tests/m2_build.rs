#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::scene::{TexcoordValues, Vec2, Vec3};
use baozi::{ImportMode, Importer, Scene};
use serde_json::{Value, json};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn build(dir: &Path, out: &str, args: &[&str], status: i32) -> Value {
    let output = run(
        dir,
        &[&["build", "recipe.json", "-o", out, "--json"], args].concat(),
    );
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if status != 0 {
        assert!(!output.stderr.is_empty());
    }
    serde_json::from_slice(&output.stdout).unwrap()
}

fn recipe(dir: &Path, value: Value) {
    fs::write(dir.join("recipe.json"), serde_json::to_vec(&value).unwrap()).unwrap();
}

fn readback(dir: &Path, name: &str) -> Scene {
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.join(name))
        .unwrap()
        .scene
}

fn assembly(dir: &Path) {
    let square = json!({"outer":[[-0.1,-0.1],[0.1,-0.1],[0.1,0.1],[-0.1,0.1]]});
    recipe(
        dir,
        json!({
            "schema_version":1,
            "params":{
                "width":{"type":"float","default":1,"min":0.5,"max":2},
                "vents":{"type":"int","default":2,"min":1,"max":8},
                "label":{"type":"string","default":"sample"},
                "insert":{"type":"string","default":"insert.obj"}
            },
            "defs":{
                "stock":{"op":"box","size":[{"$param":"width"},1,1]},
                "lid":{"op":"bevel_edges","source":"stock","selector":"all","width":{"$expr":"width / 20"}},
                "case":{"op":"shell","source":"stock","thickness":0.125},
                "vent":{"op":"sweep","profile":square,"path":{"points":[[0,0,0],[0,0.25,0]]}},
                "grille":{"op":"array_linear","source":"vent","count":{"$param":"vents"},"step":[0,0,0.25]},
                "post":{"op":"loft","sections":[{"profile":square},{"profile":square,"transform":{"translate":[0,1,0]}}]},
                "knob":{"op":"deform","source":"post","deform":{"kind":"twist","axis":"y","angle_deg":15},"segments":2},
                "insert":{"op":"external_part","logical_ref":{"$param":"insert"}}
            },
            "roots":[{"source":"case"},{"source":"lid","transform":{"translate":[0,1.5,0]}},
                     {"source":"grille"},{"source":"knob"},{"source":"insert"}]
        }),
    );
    fs::write(dir.join("insert.obj"), "mtllib insert.mtl\nv 0 0 0\nv .1 0 0\nv 0 .1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl trim\nf 1/1 2/2 3/3\n").unwrap();
    fs::write(dir.join("insert.mtl"), "newmtl trim\nKd 1 0 0\n").unwrap();
}

fn placed_triangles(scene: &Scene) -> usize {
    scene
        .placements(&scene.compute_world_transforms())
        .map(|placement| {
            scene[placement.mesh]
                .primitives
                .iter()
                .map(|draw| draw.face_count())
                .sum::<usize>()
        })
        .sum()
}

#[test]
fn resolved_assembly_and_dependency_identity_survive_export() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assembly(dir);
    let default = build(dir, "default.glb", &[], 0);
    let flags = ["--param", "width=1.8", "--param", "vents=6"];
    let varied = build(dir, "varied.glb", &flags, 0);
    assert_eq!(
        default["resolved_params"],
        json!({"width":1.0,"vents":2,"insert":"insert.obj","label":"sample"})
    );
    assert_eq!(varied["resolved_params"]["width"], 1.8);
    assert_eq!(varied["resolved_params"]["vents"], 6);
    for key in ["recipe_digest", "build_key"] {
        assert_ne!(default[key], varied[key]);
    }
    let a = readback(dir, "default.glb");
    let b = readback(dir, "varied.glb");
    for (scene, width) in [(&a, 1.), (&b, 1.8)] {
        assert!((scene.compute_bounds().unwrap().extents().x - width).abs() < 1e-5);
    }
    // Four additional placements of the capped square sweep (12 triangles each).
    assert_eq!(placed_triangles(&b), placed_triangles(&a) + 4 * 12);
    let mut packed_keys = Vec::new();
    for padding in ["2", "8"] {
        let packed = build(
            dir,
            "atlas.glb",
            &[
                &flags[..],
                &["--dry-run", "--pack-uvs", "--uv-padding", padding],
            ]
            .concat(),
            0,
        );
        assert_eq!(packed["recipe_digest"], varied["recipe_digest"]);
        assert_eq!(packed["resolved_params"], varied["resolved_params"]);
        packed_keys.push(packed["build_key"].clone());
    }
    assert_ne!(packed_keys[0], packed_keys[1]);
    assert!(!dir.join("atlas.glb").exists());
    let unused = build(dir, "unused.glb", &["--param", "label=a=b"], 0);
    assert_eq!(unused["resolved_params"]["label"], "a=b");
    for key in ["recipe_digest", "build_key"] {
        assert_eq!(unused[key], default[key]);
    }
    fs::write(dir.join("insert.mtl"), "newmtl trim\nKd 0 1 0\n").unwrap();
    let sidecar = build(dir, "sidecar.glb", &[], 0);
    assert_eq!(sidecar["recipe_digest"], default["recipe_digest"]);
    assert_ne!(sidecar["build_key"], default["build_key"]);
}

#[test]
fn packing_is_delivery_only_and_dry_run_matches_publication() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    recipe(
        dir,
        json!({"schema_version":1,"params":{"width":{"type":"float","default":2}},
        "defs":{"body":{"op":"box","size":[{"$param":"width"},1,1]}},"roots":[{"source":"body"}]}),
    );
    let run = |flags: &[&str]| {
        build(
            dir,
            "box.glb",
            &[&["--param", "width=1"], flags].concat(),
            0,
        )
    };
    let legacy = run(&["--dry-run"]);
    // Pin the unpacked GLB build key formula (options + version-bound kernel key) for this literal unit box.
    let empty_deps = std::collections::BTreeMap::new();
    let expected_compiled_key = baozi::model::recipe::compute_build_key(
        legacy["recipe_digest"].as_str().unwrap(),
        &empty_deps,
        "CompileOptions { default_engine: Auto, validate_f32_export_precision: true, smooth_angle_deg: 45.0, check_coarse_overlap: false };csg=true",
    );
    let expected_delivery_options = json!({
        "format": "glb",
        "target": null,
        "normal_handedness": "opengl",
        "strict": false,
    })
    .to_string();
    assert_eq!(
        legacy["build_key"],
        baozi::model::recipe::compute_build_key(
            &expected_compiled_key,
            &empty_deps,
            &expected_delivery_options,
        )
    );
    let dry = |flags: &[&str]| run(&[&["--dry-run", "--pack-uvs"], flags].concat());
    let default = dry(&[]);
    let explicit = dry(&[
        "--uv-destination",
        "auto",
        "--uv-padding",
        "4",
        "--uv-resolution",
        "1024",
        "--uv-scope",
        "per-material",
    ]);
    assert_eq!(explicit["build_key"], default["build_key"]);
    let mut keys = std::collections::BTreeSet::new();
    for report in [
        legacy.clone(),
        default,
        dry(&["--uv-padding", "2"]),
        dry(&["--uv-padding", "8"]),
        dry(&["--uv-scope", "scene"]),
        dry(&["--uv-resolution", "256"]),
        dry(&["--uv-dest", "new:1"]),
    ] {
        assert_eq!(report["recipe_digest"], legacy["recipe_digest"]);
        assert!(keys.insert(report["build_key"].as_str().unwrap().to_owned()));
        assert_eq!(report["written_files"], json!([]));
    }
    let failed = build(
        dir,
        "box.glb",
        &[
            "--param",
            "width=1",
            "--pack-uvs",
            "--uv-destination",
            "new:9",
        ],
        1,
    );
    assert_eq!(failed["recipe_digest"], legacy["recipe_digest"]);
    assert_ne!(
        failed["build_key"].as_str().unwrap(),
        legacy["build_key"].as_str().unwrap()
    );
    assert_eq!(failed["diagnostics"][0]["code"], "build.failed");
    assert_eq!(failed["written_files"], json!([]));
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    let published = run(&["--pack-uvs", "--uv-padding", "4"]);
    for key in [
        "build_key",
        "recipe_digest",
        "resolved_params",
        "planned_files",
        "counts",
    ] {
        assert_eq!(explicit[key], published[key]);
    }
    assert_eq!(
        readback(dir, "box.glb").meshes[0].primitives[0]
            .texcoords
            .len(),
        2
    );
}

#[test]
fn zero_uv_resolution_is_rejected_before_opening_the_recipe() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(
        dir.path(),
        &[
            "build",
            "missing.json",
            "-o",
            "out.glb",
            "--pack-uvs",
            "--uv-resolution",
            "0",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--uv-resolution"));
}

#[test]
fn param_errors_use_the_single_build_report() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assembly(dir);
    for (flags, message) in [
        (vec!["width"], "KEY=VALUE"),
        (vec!["=1"], "KEY=VALUE"),
        (vec!["width=1", "width=2"], "duplicate"),
        (vec!["nope=1"], "unknown"),
        (vec!["width=4"], "bounds"),
        (vec!["vents=2.5"], "Int"),
    ] {
        let args = flags
            .into_iter()
            .flat_map(|value| ["--param", value])
            .collect::<Vec<_>>();
        let report = build(dir, "fail.glb", &args, 1);
        assert_eq!(report["diagnostics"][0]["code"], "build.failed");
        assert!(
            report["diagnostics"][0]["message"]
                .as_str()
                .unwrap()
                .contains(message),
            "{report}"
        );
        assert!(!dir.join("fail.glb").exists());
    }
}

#[test]
fn hollow_cube_preserves_both_signed_volumes_through_max() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    recipe(
        dir,
        json!({"schema_version":1,"defs":{"box":{"op":"box","size":[2,2,2]},
        "shell":{"op":"shell","source":"box","thickness":0.25}},"roots":[{"source":"shell"}]}),
    );
    build(dir, "shell.glb", &[], 0);
    let output = run(dir, &["convert", "shell.glb", "max.glb", "--preset", "max"]);
    assert!(output.status.success(), "{output:?}");
    for name in ["shell.glb", "max.glb"] {
        let scene = readback(dir, name);
        let mut volumes = [0.; 2];
        for draw in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            for face in 0..draw.face_count() {
                let [a, b, c] = draw
                    .triangle_corners(face)
                    .unwrap()
                    .map(|corner| Vec3::from(draw.positions.get_f32(draw.vertex_index(corner))));
                let inner = a.to_array().iter().all(|v| v.abs() < 0.9);
                volumes[usize::from(inner)] += a.dot(b.cross(c)) / 6.;
            }
        }
        for (actual, wanted) in volumes.into_iter().zip([8., -1.5_f32.powi(3)]) {
            assert!((actual - wanted).abs() < 1e-5, "{name}: {volumes:?}");
        }
    }
}

// Two convex triangles have disjoint interiors if their projections on at least
// one edge normal have disjoint interiors. Shared edges are allowed.
fn separated(a: &[Vec2; 3], b: &[Vec2; 3]) -> bool {
    [a, b].into_iter().any(|tri| {
        (0..3).any(|i| {
            let edge = tri[(i + 1) % 3] - tri[i];
            let normal = Vec2::new(-edge.y, edge.x);
            let interval = |t: &[Vec2; 3]| {
                t.iter()
                    .map(|p| p.x * normal.x + p.y * normal.y)
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), v| {
                        (min.min(v), max.max(v))
                    })
            };
            let (lo, hi) = interval(a);
            let (other_lo, other_hi) = interval(b);
            hi <= other_lo + 1e-6 || other_hi <= lo + 1e-6
        })
    })
}

#[test]
fn packed_procedural_uv0_survives_each_target() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    recipe(
        dir,
        json!({"schema_version":1,"defs":{"body":{"op":"box","size":[2,1,3]}},"roots":[{"source":"body"}]}),
    );
    for target in ["unity", "bevy", "web"] {
        let name = format!("{target}.glb");
        build(
            dir,
            &name,
            &[
                "--target",
                target,
                "--pack-uvs",
                "--uv-destination",
                "replace:0",
            ],
            0,
        );
        let scene = readback(dir, &name);
        let mut triangles = Vec::new();
        for draw in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            assert_eq!(draw.texcoords.len(), 1);
            let TexcoordValues::Vec2(uv) = &draw.texcoords[0].values else {
                panic!("expected GLB UV0")
            };
            for face in 0..draw.face_count() {
                let tri = draw
                    .triangle_corners(face)
                    .unwrap()
                    .map(|c| Vec2::from(uv[draw.vertex_index(c)]));
                for p in tri {
                    assert!((0.0..=1.).contains(&p.x) && (0.0..=1.).contains(&p.y));
                }
                let u = tri[1] - tri[0];
                let v = tri[2] - tri[0];
                assert!((u.x * v.y - u.y * v.x).abs() > 1e-6);
                assert!(
                    triangles.iter().all(|other| separated(&tri, other)),
                    "{target}: overlapping UV0"
                );
                triangles.push(tri);
            }
        }
        assert_eq!(triangles.len(), 12);
    }
}
