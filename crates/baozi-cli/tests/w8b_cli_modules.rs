#![forbid(unsafe_code)]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use baozi::scene::RigidBodyPhysics;
use serde_json::{Value, json};

const ASSEMBLY: &str = r#"bzi 1
use "./sub.bzi" as sub
use "std/fasteners" as iso
use "std/profiles" as prof
param width: length = 24mm
link = sub.link(width)
tab = prof.mounting_tab(20mm, 10mm, 2mm) | extrude(2mm)
bolt = iso.shcs_bolt(4, 12mm)
node { source: link, name: link }
node { source: tab, name: tab, translate: [0, 40mm, 0] }
node { source: bolt, name: bolt, translate: [0, 80mm, 0] }
"#;

#[track_caller]
fn run(dir: &Path, args: &[&str], stdin: Option<&str>, status: i32) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(source) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn file_modules_work_across_recipe_commands() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("project/parts")).unwrap();
    fs::write(dir.join("project/main.bzi"), ASSEMBLY).unwrap();
    fs::write(
        dir.join("project/sub.bzi"),
        r#"bzi 1
use "./parts/link.bzi" as parts
part link(width: length) -> shape { parts.block(width) }
"#,
    )
    .unwrap();
    fs::write(
        dir.join("project/parts/link.bzi"),
        r#"bzi 1
part block(width: length) -> shape { box(width, 10mm, 20mm) }
"#,
    )
    .unwrap();
    let input = "project/main.bzi";

    let check = run(dir, &["check", input, "--param", "width=30mm"], None, 0);
    assert_eq!(check["files"][0]["passed"], true);
    let build = run(
        dir,
        &[
            "build",
            input,
            "--out",
            "out.glb",
            "--lint",
            "--param",
            "width=30mm",
        ],
        None,
        0,
    );
    assert_eq!(build["lint"]["passed"], true);
    assert!(fs::read(dir.join("out.glb")).unwrap().starts_with(b"glTF"));
    let render = run(
        dir,
        &[
            "render",
            input,
            "preview.png",
            "--size",
            "64",
            "--quality",
            "draft",
        ],
        None,
        0,
    );
    assert_eq!(render["format"], "bzi");
    assert!(
        fs::read(dir.join("preview.png"))
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    let lint = run(dir, &["lint", input], None, 0);
    assert_eq!(lint["passed"], true);
    let apply = run(
        dir,
        &[
            "apply",
            input,
            "--init",
            "--session",
            "work",
            "--param",
            "width=30mm",
        ],
        None,
        0,
    );
    assert_eq!(apply["committed"], true);

    fs::remove_file(dir.join("project/sub.bzi")).unwrap();
    let inspect = run(dir, &["session", "inspect", "--session", "work"], None, 0);
    assert_eq!(
        inspect["data"]["revision"]["recipe_digest"],
        check["files"][0]["lowered_digest"]
    );
    run(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--out",
            "replay.glb",
        ],
        None,
        0,
    );
    assert!(
        fs::read(dir.join("replay.glb"))
            .unwrap()
            .starts_with(b"glTF")
    );
    run(
        dir,
        &[
            "build",
            "--session",
            "work",
            "--checkout-recipe",
            "expanded.json",
        ],
        None,
        0,
    );
    let recipe: Value =
        serde_json::from_slice(&fs::read(dir.join("expanded.json")).unwrap()).unwrap();
    let module_box = recipe["defs"]
        .as_object()
        .unwrap()
        .values()
        .find(|definition| definition["op"] == "box")
        .unwrap();
    assert_eq!(module_box["size"], json!([0.03, 0.01, 0.02]));
}

#[test]
fn relative_import_cannot_escape_the_entry_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("project/parts")).unwrap();
    fs::write(dir.join("escape.bzi"), "bzi 1\nlet width: length = 10mm\n").unwrap();
    let source = "bzi 1\nuse \"../../escape.bzi\" as outside\n";
    fs::write(dir.join("project/parts/main.bzi"), source).unwrap();
    let report = run(dir, &["check", "project/parts/main.bzi"], None, 1);
    let diagnostic = &report["files"][0]["diagnostics"][0];
    assert_eq!(diagnostic["code"], "bzi.module_path");
    assert_eq!(diagnostic["line"], 2);
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("escapes the module root")
    );
}

#[cfg(unix)]
#[test]
fn symlinked_module_cannot_escape_the_entry_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("project")).unwrap();
    fs::write(dir.join("outside.bzi"), "bzi 1\nlet width: length = 10mm\n").unwrap();
    std::os::unix::fs::symlink("../outside.bzi", dir.join("project/sub.bzi")).unwrap();
    fs::write(
        dir.join("project/main.bzi"),
        "bzi 1\nuse \"./sub.bzi\" as sub\n",
    )
    .unwrap();
    let report = run(dir, &["check", "project/main.bzi"], None, 1);
    let diagnostic = &report["files"][0]["diagnostics"][0];
    assert_eq!(diagnostic["code"], "bzi.module_load");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("escapes the filesystem root")
    );
}

#[test]
fn stdin_resolves_the_standard_library_without_looking_up_local_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let builtins = r#"bzi 1
use "std/fasteners" as iso
use "std/profiles" as prof
assert iso.bolt_clearance(4) == 4.5mm
tab = prof.mounting_tab(20mm, 10mm, 2mm) | extrude(2mm)
node { source: tab }
"#;
    assert_eq!(run(dir, &["check", "-"], Some(builtins), 0)["passed"], true);
    fs::write(dir.join("sub.bzi"), "bzi 1\nlet included = 1\n").unwrap();
    let file_import = "bzi 1\nuse \"./sub.bzi\" as sub\n";
    let report = run(dir, &["check", "-"], Some(file_import), 1);
    assert_eq!(
        report["files"][0]["diagnostics"][0]["code"],
        "bzi.module_load"
    );
}

#[test]
fn render_protects_module_inputs_from_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let module = "bzi 1\npart body() -> shape { box(10mm, 10mm, 10mm) }\n";
    fs::write(dir.join("sub.bzi"), module).unwrap();
    fs::write(
        dir.join("main.bzi"),
        "bzi 1\nuse \"./sub.bzi\" as sub\nbody = sub.body()\nnode { source: body }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args([
            "render",
            "main.bzi",
            "sub.bzi",
            "--size",
            "64",
            "--overwrite",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("refusing to overwrite input asset"),
        "{stderr}"
    );
    assert_eq!(fs::read_to_string(dir.join("sub.bzi")).unwrap(), module);
}

#[test]
fn bzi_virtual_inertia_survives_session_and_robotics_exports() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("wrist.bzi"),
        r#"bzi 1
stock = box(10mm, 10mm, 10mm)
node { source: stock, name: base, rigid_body: { kind: static }, children: [
    node { name: pitch_link, translate: [0, 0, 30mm],
        rigid_body: { kind: dynamic, virtual_inertia: true },
        joint: { kind: revolute, name: pitch, limits: { lower: -90deg, upper: 90deg } }, children: [
        node { source: stock, name: tip, translate: [0, 0, 30mm],
            rigid_body: { kind: dynamic, mass_kg: 1 }, joint: { kind: fixed, name: fixed_tip } }
    ] }
] }
"#,
    )
    .unwrap();
    let check = run(dir, &["check", "wrist.bzi"], None, 0);
    assert_eq!(check["passed"], true);
    let apply = run(
        dir,
        &["apply", "wrist.bzi", "--init", "--session", "wrist"],
        None,
        0,
    );
    assert_eq!(apply["committed"], true);
    for format in ["urdf", "mjcf", "usdz"] {
        let output = format!("{format}/wrist.{format}");
        run(dir, &["build", "wrist.bzi", "--out", &output], None, 0);
        let scene = baozi::load_file(dir.join(output)).unwrap().scene;
        scene.validate().unwrap();
        let pitch = scene
            .nodes
            .iter()
            .find(|node| {
                node.joint
                    .as_ref()
                    .is_some_and(|joint| joint.name == "pitch")
            })
            .unwrap();
        let body = pitch.rigid_body.unwrap();
        let mass = if format == "usdz" {
            f64::from(1e-4_f32)
        } else {
            1e-4
        };
        assert_eq!(body.mass_kg, mass, "{format}");
        assert!(
            RigidBodyPhysics::inertia_is_positive_definite(body.inertia_tensor),
            "{format}"
        );
        for value in &body.inertia_tensor[..3] {
            assert!((value - 1e-8).abs() < 1e-14, "{format}: {body:?}");
        }
    }
}

#[test]
fn recipe_json_mimic_exports_and_sweeps_one_independent_joint() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let recipe = json!({
        "schema_version": 1,
        "defs": { "stock": { "op": "box", "size": [0.01, 0.01, 0.02] } },
        "roots": [{ "name": "base", "source": "stock", "rigid_body": { "kind": "static" }, "children": [
            { "name": "right_jaw", "source": "stock", "transform": { "translate": [0.04, 0, 0] },
                "rigid_body": { "kind": "dynamic", "mass_kg": 1 },
                "joint": { "name": "right_jaw_joint", "kind": "prismatic", "axis": [1, 0, 0],
                    "mimic": { "joint": "left_jaw_joint", "multiplier": -1.0, "offset": 0.0 } } },
            { "name": "left_jaw", "source": "stock", "transform": { "translate": [-0.04, 0, 0] },
                "rigid_body": { "kind": "dynamic", "mass_kg": 1 },
                "joint": { "name": "left_jaw_joint", "kind": "prismatic", "axis": [1, 0, 0],
                    "limits": { "lower_m": 0, "upper_m": 0.01 } } }
        ] }]
    });
    let input = "gripper.recipe.json";
    fs::write(dir.join(input), serde_json::to_vec(&recipe).unwrap()).unwrap();
    let lint = run(
        dir,
        &["lint", input, "--kinematic-sweep", "--sweep-samples", "3"],
        None,
        0,
    );
    assert_eq!(lint["kinematic_sweep"]["passed"], true);
    assert_eq!(lint["kinematic_sweep"]["incomplete"], false);
    assert_eq!(
        lint["kinematic_sweep"]["movable_joints"],
        json!(["left_jaw_joint"])
    );

    for format in ["urdf", "mjcf", "usdz"] {
        let output = format!("{format}/gripper.{format}");
        run(dir, &["build", input, "--out", &output], None, 0);
        let scene = baozi::load_file(dir.join(output)).unwrap().scene;
        scene.validate().unwrap();
        let mimic = scene
            .nodes
            .iter()
            .find_map(|node| node.joint.as_ref()?.mimic.as_ref())
            .unwrap();
        assert_eq!(mimic.joint, "left_jaw_joint", "{format}");
        assert_eq!((mimic.multiplier, mimic.offset), (-1.0, 0.0), "{format}");
    }
}
