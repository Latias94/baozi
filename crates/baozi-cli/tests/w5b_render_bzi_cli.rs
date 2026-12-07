#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const RECIPE: &str = r#"bzi 1
stock = box(100mm, 60mm, 40mm)
proxy = collision_proxy(stock, convex_hull(8))
place {
    source: stock, name: housing, ground: true, rigid_body: {kind: static}, collision: proxy,
    children: [place {
        source: stock, name: cover, translate: [100mm, 0, 0],
        rigid_body: {kind: dynamic, mass_kg: 1},
        joint: {name: slide, kind: prismatic, axis: [1, 0, 0], limits: {lower: 0mm, upper: 20mm}}
    }]
}
"#;

#[track_caller]
fn run(dir: &Path, args: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[track_caller]
fn assert_quad_png(path: &Path, render: &Value) {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(render["bytes"], bytes.len());
    assert_eq!(render["layout"], "ortho-quad");
    let labels: Vec<_> = render["panels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|panel| panel["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["FRONT", "RIGHT", "TOP", "ISO"]);
}

#[test]
fn build_writes_only_the_preview_and_honors_dry_run_and_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), RECIPE).unwrap();
    let args = [
        "build",
        "model.bzi",
        "--render",
        "preview.png",
        "--quality",
        "draft",
        "--layout",
        "ortho-quad",
        "--vlm-hud",
        "--size",
        "193",
    ];
    let dry = run(dir, &[args.as_slice(), &["--dry-run"]].concat(), 0);
    assert_eq!(dry["planned_files"], json!(["preview.png"]));
    assert_eq!(dry["written_files"], json!([]));
    assert!(!dir.join("preview.png").exists());

    let report = run(dir, &args, 0);
    assert_eq!(report["output"], Value::Null);
    assert_eq!(report["written_files"], json!(["preview.png"]));
    assert_quad_png(&dir.join("preview.png"), &report["renders"][0]);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);

    fs::write(dir.join("preview.png"), b"existing").unwrap();
    let failed = run(dir, &args, 1);
    assert_eq!(failed["written_files"], json!([]));
    assert_eq!(fs::read(dir.join("preview.png")).unwrap(), b"existing");
    let replaced = run(dir, &[args.as_slice(), &["--overwrite"]].concat(), 0);
    assert_quad_png(&dir.join("preview.png"), &replaced["renders"][0]);
}

#[test]
fn preview_only_build_runs_contact_lint_and_sweep() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), RECIPE).unwrap();
    let report = run(
        dir,
        &[
            "build",
            "model.bzi",
            "--render",
            "preview.png",
            "--mode",
            "clay,contact",
            "--layout",
            "ortho-quad",
            "--vlm-hud",
            "--size",
            "193",
            "--lint",
            "--check-contacts",
            "--kinematic-sweep",
            "--sweep-samples",
            "3",
        ],
        0,
    );
    assert_eq!(report["lint"]["contacts"]["status_counts"]["contact"], 1);
    assert_eq!(report["lint"]["kinematic_sweep"]["passed"], true);
    assert_eq!(
        report["written_files"],
        json!(["preview-clay.png", "preview-contact.png"])
    );
    for (index, mode) in ["clay", "contact"].into_iter().enumerate() {
        assert_quad_png(
            &dir.join(format!("preview-{mode}.png")),
            &report["renders"][index],
        );
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
}

#[test]
fn preview_only_build_writes_the_contact_preview_when_lint_fails() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let intersecting = RECIPE.replace("[100mm, 0, 0]", "[50mm, 10mm, 5mm]");
    fs::write(dir.join("model.bzi"), intersecting).unwrap();
    let args = [
        "build",
        "model.bzi",
        "--render",
        "preview.png",
        "--mode",
        "contact",
        "--layout",
        "ortho-quad",
        "--size",
        "193",
        "--lint",
        "--check-contacts",
    ];
    let dry = run(dir, &[args.as_slice(), &["--dry-run"]].concat(), 1);
    assert_eq!(dry["written_files"], json!([]));
    assert!(!dir.join("preview.png").exists());

    let report = run(dir, &args, 1);
    assert_eq!(report["lint"]["passed"], false);
    assert_eq!(
        report["lint"]["contacts"]["status_counts"]["intersecting"],
        1
    );
    assert_eq!(report["written_files"], json!(["preview.png"]));
    assert_quad_png(&dir.join("preview.png"), &report["renders"][0]);
}

#[test]
fn render_compiles_a_bzi_recipe_for_the_selected_preview_modes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), RECIPE).unwrap();
    let report = run(
        dir,
        &[
            "render",
            "model.bzi",
            "preview.png",
            "--layout",
            "ortho-quad",
            "--vlm-hud",
            "--mode",
            "contact",
            "--size",
            "193",
            "--pose-at",
            "0",
        ],
        0,
    );
    assert_eq!(report["format"], "bzi");
    assert_eq!(report["pose_at"], 0.0);
    let render = &report["outputs"][0];
    assert_eq!(render["contacts"]["status_counts"]["contact"], 1);
    assert_quad_png(&dir.join("preview.png"), render);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);

    let report = run(
        dir,
        &[
            "render",
            "model.bzi",
            "inspection.png",
            "--mode",
            "shaded",
            "--orbit",
            "30,15",
            "--focus-part",
            "housing/cover",
            "--clip-plane",
            "x=0.1",
            "--ssao",
            "--studio-ibl",
            "--size",
            "193",
        ],
        0,
    );
    let render = &report["outputs"][0];
    assert_eq!(render["panels"][0]["label"], "ORBIT(30,15)");
    let coverage = &render["coverage"];
    let focus_x = coverage["recenter_offset_world"][0].as_f64().unwrap();
    assert!((focus_x - 0.1).abs() < 1e-6);
    assert_eq!(coverage["rendered_triangles"], 26);
    assert!(dir.join("inspection.png").is_file());
}

#[test]
fn render_resolves_external_parts_relative_to_the_recipe_and_protects_them() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir(dir.join("models")).unwrap();
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    fs::write(dir.join("models/part.obj"), obj).unwrap();
    fs::write(
        dir.join("models/model.bzi"),
        "bzi 1\npart = external_part(\"part.obj\")\nroot {source: part}\n",
    )
    .unwrap();
    let report = run(
        dir,
        &["render", "models/model.bzi", "part.png", "--size", "64"],
        0,
    );
    assert_eq!(report["outputs"][0]["coverage"]["rendered_triangles"], 1);

    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args([
            "render",
            "models/model.bzi",
            "models/part.obj",
            "--size",
            "64",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("refusing to overwrite input asset"),
        "{stderr}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("models/part.obj")).unwrap(),
        obj
    );
}
