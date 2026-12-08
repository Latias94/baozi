#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const HOUSING: &str = r#"bzi 1
option up_axis = +Y
body = cylinder(72mm, 80mm, 8)
tool = box(200mm, 30mm, 200mm) | translate(0, -40mm, 0)
cut = body | difference(tool)
beveled = cut | bevel_edges(on_seam("body", "tool"), 1mm)
marked = tag_faces {source: beveled, selector: {tag: "bevel"}, tag: "seam_verified", assertion: non_empty}
inset = marked | inset_faces({and: [bottom, from("tool")]}, 5mm, -2mm, false, non_empty)
housing = shell {source: inset, thickness: 0.5mm, open_faces: top, assertion: non_empty}
lid_raw = box(60mm, 12mm, 50mm)
lid = lid_raw | align(housing, y: {source: min, target: max, offset: 3mm})
root {source: housing, name: "housing"}
root {source: lid, name: "lid"}
"#;

#[track_caller]
fn run(dir: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn png(dir: &Path, name: &str) -> Vec<u8> {
    let bytes = fs::read(dir.join(name)).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{name}");
    for offset in [16, 20] {
        assert_eq!(
            u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()),
            512
        );
    }
    bytes
}

#[test]
fn hard_surface_graph_builds_renders_and_reports_spatial_summary() {
    let temp = tempfile::tempdir().unwrap();
    let dir = &temp.path().canonicalize().unwrap();
    fs::write(dir.join("housing.bzi"), HOUSING).unwrap();
    let legacy = run(
        dir,
        &["build", "housing.bzi", "-o", "housing.glb", "--lint"],
    );
    assert_eq!(legacy["counts"]["meshes"], 2);
    assert_eq!(legacy["counts"]["triangles"], 232);
    assert_eq!(legacy["lint"]["metrics"]["is_watertight"], true);
    let weighted = run(
        dir,
        &[
            "build",
            "housing.bzi",
            "-o",
            "weighted.glb",
            "--normal-weighting",
            "face-weighted",
            "--render",
            "build-preview.png",
            "--mode",
            "part-id",
            "--show-dimensions",
            "--size",
            "512",
        ],
    );
    assert_eq!(weighted["recipe_digest"], legacy["recipe_digest"]);
    assert_ne!(weighted["build_key"], legacy["build_key"]);
    png(dir, "build-preview.png");

    for (mode, flag, name) in [
        ("clay", "--ssao", "clay-ssao.png"),
        ("part-id", "--show-dimensions", "parts-dimensions.png"),
    ] {
        let plain = format!("{mode}.png");
        run(
            dir,
            &[
                "render",
                "housing.glb",
                &plain,
                "--mode",
                mode,
                "--layout",
                "single",
                "--size",
                "512",
            ],
        );
        let report = run(
            dir,
            &[
                "render",
                "housing.glb",
                name,
                "--mode",
                mode,
                "--layout",
                "single",
                "--size",
                "512",
                flag,
            ],
        );
        assert_eq!(report["outputs"][0]["mode"], mode);
        assert_ne!(
            png(dir, &plain),
            png(dir, name),
            "{flag} must affect the preview"
        );
    }

    let applied = run(
        dir,
        &[
            "session",
            "apply",
            "housing.bzi",
            "--session",
            "work",
            "--init",
        ],
    );
    assert_eq!(applied["committed"], true);
    let built = run(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--out",
            "session.glb",
            "--render",
            "preview/",
            "--mode",
            "clay,part-id",
            "--ssao",
            "--show-dimensions",
            "--size",
            "512",
            "--check-contacts",
            "--no-strict",
        ],
    );
    let summary = &built["data"]["spatial_summary"];
    assert_eq!(summary["part_count"], 2);
    assert_eq!(summary["triangle_count"], 232);
    for (axis, expected) in [0.144, 0.082, 0.144].into_iter().enumerate() {
        let extent = summary["extents_m"][axis].as_f64().unwrap();
        let min = summary["bounds_min_m"][axis].as_f64().unwrap();
        let max = summary["bounds_max_m"][axis].as_f64().unwrap();
        assert!((extent - expected).abs() < 1e-6, "{summary}");
        assert!((extent - (max - min)).abs() < 1e-12);
        assert!((summary["aspect_ratio"][axis].as_f64().unwrap() - expected / 0.144).abs() < 1e-6);
    }
    assert_eq!(summary["intersecting_pairs"], 0);
    // The lid is narrower than the open housing, leaving lateral clearance at the rim.
    assert_eq!(summary["near_gap_pairs"], 0);
    assert_eq!(summary["touching_pairs"], 0);
    assert_eq!(summary["unknown_pairs"], 0);
    assert_eq!(summary["floating_parts"], json!(["housing", "lid"]));
    assert_eq!(summary["floating_parts_total"], 2);
    assert_eq!(summary["floating_parts_truncated"], false);
    assert_eq!(summary["contact_incomplete"], false);
    png(dir, "preview/clay.png");
    png(dir, "preview/part-id.png");

    let lint = run(
        dir,
        &[
            "session",
            "lint",
            "--session",
            "work",
            "--check-contacts",
            "--no-strict",
        ],
    );
    assert_eq!(lint["data"]["spatial_summary"], *summary);
}
