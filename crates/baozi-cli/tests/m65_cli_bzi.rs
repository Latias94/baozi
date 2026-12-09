#![forbid(unsafe_code)]

use std::f64::consts::TAU;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, SystemTime};

use baozi::{Importer, Scene};
use serde_json::{Value, json};

#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;
#[path = "support/m65_recipe_checks.rs"]
mod recipe_checks;

const PARTS: &str = r#"bzi 1
# Retain this source comment.
param width: length = 1m
param tilt: angle = 0deg
param count: uint = 2
param enabled: bool = true
part stand(size: length, angle: angle) -> shape {
    box(size, 2cm, 2cm) | rotate_y(angle)
}
base = stand(width, tilt)
root {source: base}
if enabled {
    for i in 0..count {
        piece_{i} = box(width, 1cm, 1cm)
        root {source: piece_{i}, translate: [0, 1m + 2cm * i, 0]}
    }
}
"#;

#[track_caller]
fn run(dir: &Path, args: &[&str], input: Option<&str>, status: i32) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[track_caller]
fn decode(output: Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[track_caller]
fn report(dir: &Path, args: &[&str], status: i32) -> Value {
    decode(run(dir, args, None, status))
}

fn digest(dir: &Path, session: &str) -> Value {
    report(
        dir,
        &["session", "inspect", "--session", session, "--json"],
        0,
    )["data"]["revision"]["recipe_digest"]
        .clone()
}

#[test]
fn check_reports_positioned_bzi_diagnostics_and_stdin_without_assets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let valid = "bzi 1\nparam w: length = 10mm\nscan = external_part(\"absent.glb\")\nroot {source: scan, translate: [w, 0, 0]}\n";
    fs::write(dir.join("scan.bzi"), valid).unwrap();
    let error = "bzi 1\nlet wrong = 10mm + 45deg\n";
    let result = decode(run(
        dir,
        &["check", "scan.bzi", "-", "--json"],
        Some(error),
        1,
    ));
    assert_eq!(result["passed"], false);
    let files = result["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["path"], "scan.bzi");
    assert_eq!(files[0]["passed"], true);
    assert_eq!(files[0]["lowered_digest"].as_str().unwrap().len(), 64);
    assert_eq!(files[0]["stats"]["usage"]["vertices"], 0);
    assert_eq!(files[1]["path"], "-");
    assert_eq!(files[1]["passed"], false);
    assert!(files[1]["lowered_digest"].is_null());
    assert_eq!(files[1]["dropped_diagnostics"], 0);
    assert!(files[1]["max_dropped_severity"].is_null());
    let diagnostic = &files[1]["diagnostics"][0];
    assert_eq!(diagnostic["code"], "bzi.dimension_mismatch");
    assert_eq!(diagnostic["severity"], "error");
    assert_eq!(diagnostic["line"], 2);
    let span = &diagnostic["byte_span"];
    let start = span["start"].as_u64().unwrap() as usize;
    let end = span["end"].as_u64().unwrap() as usize;
    assert_eq!(diagnostic["column"], start - "bzi 1\n".len() + 1);
    assert!(error[start..end].contains("45deg"));
    assert!(diagnostic["message"].is_string());
    assert_eq!(diagnostic["loop_iterations"], json!([]));
    assert!(diagnostic.get("hint").is_some());
    run(dir, &["check", "-", "-"], None, 2);

    let baseline = &files[0]["lowered_digest"];
    let changed = report(dir, &["check", "scan.bzi", "--param", "w=2cm", "--json"], 0);
    assert_ne!(&changed["files"][0]["lowered_digest"], baseline);
    report(
        dir,
        &["check", "scan.bzi", "--param", "w=2deg", "--json"],
        1,
    );
    assert!(!dir.join("absent.glb").exists());
}

#[test]
fn check_gates_assertions_recursion_and_lint_thresholds() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = "bzi 1\nfor i in -1..1 { assert i >= 0, \"negative index\" }\n";
    let result = decode(run(dir, &["check", "--json", "-"], Some(source), 1));
    let diagnostic = result["files"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["code"] == "bzi.assertion_failed")
        .unwrap();
    assert_eq!(diagnostic["loop_iterations"], json!([["i", -1]]));
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("negative index")
    );

    let recursive = "bzi 1\nfn recurse(x: int) -> int { recurse(x) }\nassert recurse(1) == 1\n";
    let output = run(dir, &["check", "-"], Some(recursive), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("recurs"));

    let warning = "bzi 1\nif false { block = box(1m, 1m, 1m) }\n";
    for (threshold, status) in [("warning", 1), ("error", 0)] {
        let result = decode(run(
            dir,
            &["check", "-", "--json", "--fail-on", threshold],
            Some(warning),
            status,
        ));
        assert!(
            result["files"][0]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["code"] == "bzi.constant_condition"
                    && item["severity"] == "warning")
        );
        assert_eq!(result["passed"], status == 0);
    }
    let info = "bzi 1\nparam unused: bool = false\n";
    run(dir, &["check", "-", "--fail-on", "info"], Some(info), 1);
}

#[test]
fn check_resolves_json_templates_and_checks_unplaced_definitions() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut value = json!({"schema_version": 1,
        "params": {"width": {"type": "float", "default": 1.0}},
        "defs": {
            "scan": {"op": "external_part", "logical_ref": "missing.glb"},
            "body": {"op": "box", "size": [{"$param": "width"}, 1.0, 1.0]},
        }, "roots": [{"source": "scan"}, {"source": "body"}]
    });
    let check = |recipe: &Value, status| {
        fs::write(dir.join("recipe.json"), recipe.to_string()).unwrap();
        report(
            dir,
            &["check", "recipe.json", "--param", "width=2.5", "--json"],
            status,
        )
    };
    let ok = check(&value, 0);
    assert_eq!(ok["files"][0]["lowered_digest"].as_str().unwrap().len(), 64);
    value["defs"]["broken"] = json!({"op": "transform", "source": "undefined", "transform": {}});
    let broken = check(&value, 1);
    assert_eq!(
        broken["files"][0]["diagnostics"][0]["code"],
        "json.unknown_reference"
    );
    value["defs"]["broken"]["source"] = json!("broken");
    let cycle = check(&value, 1);
    assert_eq!(
        cycle["files"][0]["diagnostics"][0]["code"],
        "json.cycle_detected"
    );
    assert!(cycle["files"][0]["diagnostics"][0]["byte_span"].is_null());
    assert!(!dir.join("missing.glb").exists());
}

#[test]
fn fmt_is_idempotent_and_preserves_unchanged_mtime() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join("rough.bzi");
    let rough = "bzi 1\npart=box(1m,2m,3m)#keep\nroot{source:part}\nassert false\n";
    fs::write(&path, rough).unwrap();
    let check = report(dir, &["fmt", "--check", "rough.bzi", "--json"], 1);
    assert_eq!(
        check,
        json!({"passed": false, "files": [{"path": "rough.bzi", "changed": true}]})
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), rough);
    let stdout = run(dir, &["fmt", "--stdout", "-"], Some(rough), 0).stdout;
    assert!(String::from_utf8_lossy(&stdout).contains("#keep"));
    assert_eq!(
        report(dir, &["fmt", "rough.bzi", "--json"], 0)["files"][0]["changed"],
        true
    );
    assert_eq!(fs::read(&path).unwrap(), stdout);
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let mtime = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(
        report(dir, &["fmt", "rough.bzi", "--json"], 0)["files"][0]["changed"],
        false
    );
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);
    run(dir, &["fmt", "--check", "rough.bzi"], None, 0);
    run(
        dir,
        &["fmt", "--check", "-"],
        Some(&String::from_utf8(stdout).unwrap()),
        0,
    );
    run(dir, &["fmt", "-"], None, 2);
    run(dir, &["fmt", "--stdout", "rough.bzi", "other.bzi"], None, 2);
}

#[test]
fn skeleton_hull_check_fmt_and_describe_share_the_recipe_contract() {
    use baozi::model::ModelBudget;
    use baozi::model::recipe::TemplateBudget;
    use baozi::model::recipe::text::{TextParseBudget, format_recipe_bzi, parse_recipe_bzi};
    use baozi::session::registry;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = r#"bzi 1
cage=skeleton_hull{nodes:[
    {id:"wrist/base",position:[0mm,0mm,0mm],radius:[20mm,15mm]},
    {id:tip,parent:"wrist/base",position:[0mm,180mm,0mm],radius:[12mm,9mm],roll_deg:15deg}
],segments:7,cap_style:domed}
refined = cage | subdivide { levels: 1, scheme: catmull_clark }
root{source:refined}
"#;
    let budget = ModelBudget::default();
    let limits = TextParseBudget::default();
    let parsed = parse_recipe_bzi(source, &budget, &limits, &TemplateBudget::default()).unwrap();
    let recipe = parsed.recipe();
    fs::write(dir.join("hull.bzi"), source).unwrap();
    fs::write(dir.join("hull.json"), recipe.to_canonical_json().unwrap()).unwrap();
    fs::write(
        dir.join("canonical.bzi"),
        format_recipe_bzi(recipe, &budget, &limits).unwrap(),
    )
    .unwrap();
    for file in report(
        dir,
        &["check", "hull.bzi", "hull.json", "canonical.bzi", "--json"],
        0,
    )["files"]
        .as_array()
        .unwrap()
    {
        assert_eq!(file["lowered_digest"], recipe.digest().unwrap());
        assert_eq!(file["stats"]["usage"]["vertices"], 0);
    }
    let formatted = run(dir, &["fmt", "--stdout", "hull.bzi"], None, 0).stdout;
    fs::write(dir.join("formatted.bzi"), &formatted).unwrap();
    run(dir, &["fmt", "--check", "formatted.bzi"], None, 0);
    assert_eq!(
        run(dir, &["fmt", "--stdout", "formatted.bzi"], None, 0).stdout,
        formatted
    );

    let bad = source.replace("parent:\"wrist/base\"", "parent:missing");
    let checked = decode(run(dir, &["check", "-", "--json"], Some(&bad), 1));
    let diagnostic = &checked["files"][0]["diagnostics"][0];
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("\"tip\" has missing parent \"missing\"")
    );
    assert_eq!(diagnostic["line"], 2);

    let described = report(dir, &["describe", "skeleton_hull", "--json"], 0);
    assert_eq!(
        described,
        registry::describe(Some("skeleton_hull")).unwrap()
    );
    for version in ["2024-11-05", "2025-03-26"] {
        let mut server = mcp_stdio::Server::start(dir, &["--init"]);
        assert_eq!(server.init(version)["protocolVersion"], version);
        server.list_tools(json!(2), version);
        let queried = server.call(
            "query",
            json!({"action": "describe", "op": "skeleton_hull"}),
            false,
        );
        assert_eq!(queried["data"], described);
        server.finish(0);
    }
}

#[cfg(unix)]
#[test]
fn fmt_rejects_symlink_outputs_and_parent_traversal() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let rough = "bzi 1\nbody=box(1m,1m,1m)\n";
    fs::create_dir(dir.join("original")).unwrap();
    fs::write(dir.join("original/input.bzi"), rough).unwrap();
    symlink("original/input.bzi", dir.join("leaf.bzi")).unwrap();
    symlink("original", dir.join("parent")).unwrap();
    for path in [
        "leaf.bzi",
        "parent/input.bzi",
        "original/../original/input.bzi",
    ] {
        let error = report(dir, &["fmt", path, "--json"], 1);
        assert!(error["files"][0]["error"].is_string());
        assert_eq!(
            fs::read_to_string(dir.join("original/input.bzi")).unwrap(),
            rough
        );
    }
}

#[test]
fn session_set_uses_dimensions_and_patches_generated_definitions_in_the_same_batch() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("parts.bzi"), PARTS).unwrap();
    report(
        dir,
        &[
            "session",
            "apply",
            "parts.bzi",
            "--init",
            "--session",
            "work",
            "--json",
        ],
        0,
    );
    let baseline = digest(dir, "work");
    report(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--set",
            "param.width=15deg",
            "--json",
        ],
        1,
    );
    assert_eq!(digest(dir, "work"), baseline);
    report(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--set",
            "param.width=150cm",
            "--set",
            "param.tilt=45deg",
            "--set",
            "param.count=uint(3)",
            "--set",
            "defs.piece_2./size/2=20mm",
            "--set",
            "defs.piece_2./size/1=25mm",
            "--json",
        ],
        0,
    );
    report(
        dir,
        &[
            "session",
            "checkout",
            "--session",
            "work",
            "--out",
            "expanded.json",
            "--json",
        ],
        0,
    );
    let graph: Value =
        serde_json::from_slice(&fs::read(dir.join("expanded.json")).unwrap()).unwrap();
    assert_eq!(graph["defs"]["piece_2"]["size"], json!([1.5, 0.025, 0.02]));
    assert_eq!(graph["roots"].as_array().unwrap().len(), 4);
    assert!(
        graph["defs"]
            .as_object()
            .unwrap()
            .values()
            .any(|def| def["transform"]["rotate_deg"] == json!([0.0, 45.0, 0.0]))
    );
}

#[test]
fn mcp_accepts_bzi_strings_and_checks_out_toggled_topology() {
    for version in ["2024-11-05", "2025-03-26"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        fs::create_dir(dir.join("output")).unwrap();
        let mut server = mcp_stdio::Server::start(&dir, &["--init", "--export-root", "output"]);
        assert_eq!(server.init(version)["protocolVersion"], version);
        let tools = server.list_tools(json!("tools"), version);
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 4);
        let edited = server.call(
            "edit",
            json!({
                "request_id": "replace-bzi", "expected_head": "force_latest",
                "ops": [{"op": "replace_recipe", "recipe": PARTS}],
            }),
            false,
        );
        assert_eq!(edited["committed"], true);
        let before = digest(&dir, "work");
        let edited = server.call(
            "edit",
            json!({
                "request_id": "toggle", "expected_head": "force_latest",
                "ops": [{"op": "set_param", "name": "enabled", "value": false}],
            }),
            false,
        );
        assert_eq!(edited["committed"], true);
        let after = digest(&dir, "work");
        assert_ne!(before, after);
        server.call(
            "build",
            json!({
                "checkout_recipe": {"filename": "out.bzi", "template": true, "format": "bzi"},
                "exports": [{"filename": "out.glb"}],
                "materialize": {"output_dir": "output"},
            }),
            false,
        );
        let checked_out = fs::read_to_string(dir.join("output/out.bzi")).unwrap();
        assert!(checked_out.starts_with(PARTS));
        assert!(checked_out.contains("override enabled = false"));
        let scene = Importer::default()
            .read_file(dir.join("output/out.glb"))
            .unwrap()
            .scene;
        assert_eq!(scene.mesh_instances.len(), 1);
        server.finish(0);
    }
}

const FLANGE: &str = r#"bzi 1
option up_axis = +Y
# Machine the flange and its optional boss.
param bolt_count: uint = 6 [4..12]
param with_boss: bool = true
override bolt_count = uint(6) # Initial bolt pattern
fn ring(x: length, z: length, radius: length, clockwise: bool) -> [[length; 2]] {
    [for j in 0..32 {
        let a = (if clockwise { -360deg } else { 360deg }) * j / 32
        [x + radius * cos(a), z + radius * sin(a)]
    }]
}
fn section(count: uint) -> profile {
    profile {outer: ring(0, 0, 45mm, false), holes: [for i in 0..count {
        let a = 360deg * i / count
        ring(31mm * cos(a), 31mm * sin(a), 3mm, true)
    }]}
}
part plate(count: uint) -> shape {
    extrude {profile: section(count), height: 10mm} | translate(0, 0, 0)
}
flange = plate(bolt_count)
root {source: flange, name: flange}
if with_boss {
    boss = cylinder(14mm, 10mm, 32) | translate(0, 10mm, 0)
    root {source: boss, name: boss}
}
assert bolt_count >= 5, "at least five bolts"
"#;

type Triangle = [[f64; 3]; 3];

fn flange_triangles(scene: &Scene) -> Vec<Triangle> {
    let world = scene.compute_world_transforms();
    scene
        .mesh_instances
        .iter()
        .flat_map(|instance| {
            let transform = world.get(instance.node).unwrap();
            scene[instance.mesh]
                .primitives
                .iter()
                .flat_map(move |primitive| {
                    (0..primitive.corner_count()).step_by(3).map(move |corner| {
                        [0, 1, 2].map(|offset| {
                            transform.transform_point3_f64(
                                primitive
                                    .positions
                                    .get_f64(primitive.vertex_index(corner + offset)),
                            )
                        })
                    })
                })
        })
        .collect()
}

fn vertical_top(mesh: &[Triangle], x: f64, z: f64) -> Option<f64> {
    mesh.iter()
        .filter_map(|&[a, b, c]| {
            let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
            let u = [b[0] - a[0], b[2] - a[2]];
            let v = [c[0] - a[0], c[2] - a[2]];
            let q = [x - a[0], z - a[2]];
            let area = cross(u, v);
            if area.abs() < 1e-15 {
                return None;
            }
            let s = cross(q, v) / area;
            let t = cross(u, q) / area;
            (s >= -1e-10 && t >= -1e-10 && s + t <= 1.0 + 1e-10)
                .then(|| a[1] + s * (b[1] - a[1]) + t * (c[1] - a[1]))
        })
        .max_by(f64::total_cmp)
}

fn check_flange(scene: &Scene, count: usize, has_boss: bool) {
    let mesh = flange_triangles(scene);
    let top_at = |r, a: f64| vertical_top(&mesh, r * a.cos(), r * a.sin());
    let covered = |r, a| top_at(r, a).is_some();
    let sampled = (0..720)
        .map(|i| covered(0.031, TAU * (f64::from(i) + 0.37) / 720.0))
        .collect::<Vec<_>>();
    assert_eq!(
        (0..720)
            .filter(|&i| !sampled[i] && sampled[(i + 719) % 720])
            .count(),
        count
    );
    for i in 0..count {
        let angle = TAU * (i as f64) / (count as f64);
        assert!(!covered(0.031, angle));
        assert!(covered(0.025, angle) && covered(0.037, angle));
    }
    let expected_height = if has_boss { 0.010 } else { 0.0 };
    for i in 0..8 {
        let angle = TAU * f64::from(i) / 8.0;
        let center_top = top_at(0.008, angle).expect("covered flange center");
        let deck_top = top_at(0.037, angle).expect("covered outer flange deck");
        assert!((deck_top - 0.005).abs() < 1e-6, "deck top: {deck_top}");
        assert!(
            (center_top - deck_top - expected_height).abs() < 1e-6,
            "center top {center_top}, deck top {deck_top}, expected boss height {expected_height}"
        );
    }
}

#[test]
fn flange_check_format_apply_edit_build_and_replay() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("flange.bzi"),
        run(dir, &["fmt", "--stdout", "-"], Some(FLANGE), 0).stdout,
    )
    .unwrap();
    let checked = report(dir, &["check", "flange.bzi", "--json"], 0);
    run(dir, &["fmt", "--check", "flange.bzi"], None, 0);
    report(
        dir,
        &[
            "session",
            "apply",
            "flange.bzi",
            "--init",
            "--session",
            "work",
            "--no-strict",
            "--out",
            "before.glb",
            "--json",
        ],
        0,
    );
    assert_eq!(digest(dir, "work"), checked["files"][0]["lowered_digest"]);
    let read_mesh = |name| Importer::default().read_file(dir.join(name)).unwrap().scene;
    check_flange(&read_mesh("before.glb"), 6, true);
    report(
        dir,
        &[
            "session",
            "edit",
            "--session",
            "work",
            "--set",
            "param.bolt_count=8",
            "--set",
            "param.with_boss=false",
            "--json",
        ],
        0,
    );
    report(
        dir,
        &[
            "session",
            "checkout",
            "--session",
            "work",
            "--out",
            "out.bzi",
            "--format",
            "bzi",
            "--template",
            "--json",
        ],
        0,
    );
    report(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--no-strict",
            "--out",
            "after.glb",
            "--json",
        ],
        0,
    );
    check_flange(&read_mesh("after.glb"), 8, false);
    let out = fs::read_to_string(dir.join("out.bzi")).unwrap();
    for authored in [
        "# Machine the flange",
        "# Initial bolt pattern",
        "part plate",
        "fn ring",
        "if with_boss",
        "for i in 0..count",
        "override bolt_count = uint(8)",
        "override with_boss = false",
    ] {
        assert!(out.contains(authored), "missing {authored:?}: {out}");
    }
    report(
        dir,
        &[
            "session",
            "apply",
            "out.bzi",
            "--init",
            "--session",
            "replay",
            "--json",
        ],
        0,
    );
    assert_eq!(digest(dir, "work"), digest(dir, "replay"));
}

#[test]
fn documented_bzi_examples_check_and_compile() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let examples = include_str!("../../../docs/bzi-language.md")
        .split("```bzi\n")
        .skip(1);
    assert_eq!(examples.clone().count(), 13);
    for (index, block) in examples.enumerate() {
        let file = format!("example-{index}.bzi");
        let (source, _) = block.split_once("\n```").unwrap();
        fs::write(dir.join(&file), source).unwrap();
        report(dir, &["check", &file, "--json"], 0);
        report(
            dir,
            &[
                "build",
                &file,
                "--out",
                "example.glb",
                "--dry-run",
                "--json",
            ],
            0,
        );
    }
}

#[test]
fn documented_unit_literals_parse() {
    let temp = tempfile::tempdir().unwrap();
    let mut source = String::from("bzi 1\n");
    let mut rows = 0;
    for (kind, description) in include_str!("../../../docs/bzi-language.md")
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|line| line.split_once("` | "))
        .filter(|(kind, _)| matches!(*kind, "length" | "angle"))
    {
        rows += 1;
        let literals = description
            .split('`')
            .skip(1)
            .step_by(2)
            .collect::<Vec<_>>();
        assert!(!literals.is_empty(), "no {kind} literals in the unit table");
        for (i, literal) in literals.into_iter().enumerate() {
            source.push_str(&format!("param {kind}_{i}: {kind} = {literal}\n"));
        }
    }
    assert_eq!(rows, 2);
    let result = decode(run(
        temp.path(),
        &["check", "-", "--json"],
        Some(&source),
        0,
    ));
    assert!(result["files"][0]["lowered_digest"].is_string());
}
