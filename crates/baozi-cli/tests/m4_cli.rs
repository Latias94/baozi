#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[track_caller]
fn assert_exit(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[track_caller]
fn report(output: &Output, code: i32) -> Value {
    assert_exit(output, code);
    serde_json::from_slice(&output.stdout).unwrap()
}

fn recipe(dir: &Path, value: &Value) {
    fs::write(dir.join("part.json"), serde_json::to_vec(value).unwrap()).unwrap();
}

fn build(dir: &Path, file: &str, flags: &[&str]) -> Output {
    run(
        dir,
        &[&["build", "part.json", "--out", file, "--json"], flags].concat(),
    )
}

fn track(clip: &str, first: f64, last: f64) -> Value {
    json!({
        "clip": clip, "target": "mover", "timestamps": [0, 1],
        "values": {"translation": [[first, 0, 0], [last, 0, 0]]}
    })
}

fn moving_boxes() -> Value {
    json!({
        "schema_version": 1,
        "defs": {"block": {"op": "box", "size": [1, 1, 1]}},
        "roots": [
            {"source": "block", "name": "stationary"},
            {"source": "block", "name": "mover", "transform": {"translate": [3, 0, 0]}}
        ],
        "animations": [track("idle", 3.0, 3.0), track("spin", 3.0, -2.5), track("0", 5.0, 5.0)]
    })
}

#[test]
fn build_audits_the_sampled_pose_and_does_not_publish_on_failure() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    recipe(dir, &moving_boxes());
    let at_rest = report(&build(dir, "rest.glb", &["--lint", "--check-contacts"]), 0);
    assert_eq!(at_rest["lint"]["contacts"]["status_counts"]["disjoint"], 1);
    assert!(at_rest.get("pose_at").is_none());
    assert!(at_rest.get("clip").is_none());

    let mid = report(
        &build(
            dir,
            "rejected.glb",
            &[
                "--lint",
                "--check-contacts",
                "--pose-at",
                "0.5",
                "--clip",
                "spin",
            ],
        ),
        1,
    );
    assert_eq!(mid["pose_at"], 0.5);
    assert_eq!(
        mid["clip"],
        json!({"selector": "spin", "index": 1, "name": "spin"})
    );
    assert_eq!(mid["lint"]["passed"], false);
    assert_eq!(mid["lint"]["contacts"]["status_counts"]["intersecting"], 1);
    assert_eq!(mid["planned_files"], json!([]));
    assert_eq!(mid["written_files"], json!([]));
    assert!(!dir.join("rejected.glb").exists());

    let combined = report(
        &build(
            dir,
            "selected.glb",
            &[
                "--lint",
                "--render",
                "selected.png",
                "--view",
                "iso",
                "--size",
                "96",
                "--pose-at",
                "0.5",
                "--clip",
                "name:0",
            ],
        ),
        0,
    );
    assert_eq!(combined["clip"]["index"], 2);
    assert_eq!(combined["clip"]["name"], "0");
    assert_eq!(combined["lint"]["metrics"]["bounds_max_meters"][0], 5.5);
    assert_eq!(combined["renders"][0]["coverage"]["bounds_max"][0], 5.5);
    assert!(combined["lint"].get("contacts").is_none());

    for flags in [
        &["--lint", "--size", "96"][..],
        &["--lint", "--view", "iso"],
        &["--lint", "--mode", "contact"],
        &["--lint", "--clip", "spin"],
        &["--pose-at", "0.5"],
        &["--check-contacts"],
        &[
            "--render",
            "no.png",
            "--mode",
            "contact",
            "--contact-tolerance",
            "0.001",
        ],
        &[
            "--lint",
            "--check-contacts",
            "--contact-tolerance",
            "0.02",
            "--near-gap",
            "0.01",
        ],
    ] {
        assert_exit(&build(dir, "bad-flags.glb", flags), 2);
    }
    assert!(!dir.join("bad-flags.glb").exists());
}

#[test]
fn selects_names_and_numeric_indices_independently_for_lint_diff_and_bake() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut model = moving_boxes();
    recipe(dir, &model);
    assert_exit(&build(dir, "left.glb", &[]), 0);
    for (selector, max) in [("0", 3.5), ("name:0", 5.5), ("spin", 0.75)] {
        let audited = report(
            &run(
                dir,
                &[
                    "lint",
                    "left.glb",
                    "--pose-at",
                    "0.5",
                    "--clip",
                    selector,
                    "--json",
                ],
            ),
            0,
        );
        assert_eq!(
            audited["metrics"]["bounds_max_meters"][0], max,
            "{selector}"
        );
    }
    let rendered = report(
        &run(
            dir,
            &[
                "render",
                "left.glb",
                "sample.png",
                "--pose-at",
                "0.5",
                "--clip",
                "spin",
                "--view",
                "iso",
                "--size",
                "64",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(rendered["outputs"][0]["coverage"]["bounds_max"][0], 0.75);

    model["animations"].as_array_mut().unwrap().swap(0, 1);
    recipe(dir, &model);
    assert_exit(&build(dir, "right.glb", &[]), 0);
    let diff = |left, right, clip| {
        run(
            dir,
            &[
                "diff",
                left,
                right,
                "--visual-only",
                "--pose-at",
                "0.5",
                "--clip",
                clip,
                "--visual-size",
                "128",
                "--json",
            ],
        )
    };
    assert_eq!(
        report(&diff("left.glb", "right.glb", "spin"), 0)["visual"]["verdict"],
        "match"
    );
    assert_eq!(
        report(&diff("left.glb", "right.glb", "0"), 3)["visual"]["verdict"],
        "different"
    );
    assert_exit(
        &run(
            dir,
            &[
                "convert",
                "left.glb",
                "pose.glb",
                "--bake-frame",
                "0.5",
                "--bake-clip",
                "spin",
            ],
        ),
        0,
    );
    assert_eq!(
        report(&diff("pose.glb", "right.glb", "spin"), 0)["visual"]["verdict"],
        "match"
    );

    model["animations"].as_array_mut().unwrap().remove(0);
    recipe(dir, &model);
    assert_exit(&build(dir, "missing.glb", &[]), 0);
    for (left, right, side) in [
        ("left.glb", "missing.glb", "right"),
        ("missing.glb", "right.glb", "left"),
    ] {
        let output = diff(left, right, "spin");
        assert_exit(&output, 1);
        assert!(String::from_utf8_lossy(&output.stderr).contains(&format!(
            "sample {side} pose: animation clip \"spin\" was not found"
        )));
    }
    let output = diff("left.glb", "missing.glb", "2");
    assert_exit(&output, 1);
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("sample right pose: animation clip index 2 is out of range for 2 clips")
    );

    let mut duplicate = baozi::Importer::default()
        .read_file(dir.join("left.glb"))
        .unwrap()
        .scene;
    duplicate.add_animation(duplicate.animations[1].clone());
    let (encoded, _) = baozi::export::Exporter::default()
        .export_to_memory("duplicate.glb", &duplicate)
        .unwrap();
    fs::write(dir.join("duplicate.glb"), encoded.primary).unwrap();
    let output = diff("left.glb", "duplicate.glb", "spin");
    assert_exit(&output, 1);
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("sample right pose: multiple animation clips are named \"spin\"")
    );
}

fn mating_boxes(gap: f64, protrudes: bool) -> Value {
    json!({
        "schema_version": 1,
        "defs": {
            "base": {"op": "box", "size": [2, 1, 2]},
            "pin": {"op": "box", "size": [0.5, 1, 0.5]}
        },
        "roots": [{
            "source": "base", "name": "base", "ground": true,
            "children": [{
                "source": "pin", "name": "pin",
                "attach": {"kind": "on_top", "gap": gap},
                "transform": {"translate": [0, if protrudes { -0.25 } else { 0.0 }, 0]}
            }]
        }]
    })
}

#[test]
fn mating_only_exempts_physical_contacts_and_round_trips_through_glb() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    recipe(dir, &mating_boxes(0.0, false));
    let build_report = report(
        &build(
            dir,
            "flush.glb",
            &["--lint", "--check-contacts", "--embed-mating-metadata"],
        ),
        0,
    );
    let built = &build_report["lint"]["contacts"];
    assert_eq!(built["pairs"][0]["classification"], "contact");
    assert_eq!(built["pairs"][0]["exempted_mating"], true);

    let glb = fs::read(dir.join("flush.glb")).unwrap();
    let json_bytes = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let document: Value = serde_json::from_slice(&glb[20..20 + json_bytes]).unwrap();
    assert!(document["extras"]["baozi_mating_relations_v1"][0]["reference_node"].is_u64());
    let lint = report(
        &run(dir, &["lint", "flush.glb", "--check-contacts", "--json"]),
        0,
    );
    assert_eq!(lint["contacts"]["pairs"][0]["exempted_mating"], true);

    recipe(dir, &mating_boxes(0.0, true));
    let bad = report(&build(dir, "pin.glb", &["--lint", "--check-contacts"]), 1);
    assert_eq!(
        bad["lint"]["contacts"]["pairs"][0]["classification"],
        "intersecting"
    );
    assert_eq!(
        bad["lint"]["contacts"]["pairs"][0]["exempted_mating"],
        false
    );
    assert!(!dir.join("pin.glb").exists());
}

#[test]
fn target_conversion_transforms_mating_frames_and_drops_unmapped_nodes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut model = mating_boxes(0.001, false);
    recipe(dir, &model);
    let dropped = report(
        &build(
            dir,
            "dropped.obj",
            &[
                "--target",
                "unreal",
                "--lint",
                "--check-contacts",
                "--dry-run",
            ],
        ),
        0,
    );
    let audited = &dropped["lint"];
    assert!(
        audited["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "contact.mating_unmapped" && finding["severity"] == "warning"
            })
    );
    assert_eq!(audited["contacts"]["pairs"][0]["exempted_mating"], false);

    model["animations"] = json!([{
        "clip": "hold", "target": "pin", "timestamps": [0, 1],
        "values": {"translation": [[0, 0, 0], [0, 0, 0]]}
    }]);
    recipe(dir, &model);
    let preserved = report(
        &build(
            dir,
            "converted.obj",
            &[
                "--target",
                "unreal",
                "--lint",
                "--check-contacts",
                "--near-gap",
                "0.002",
                "--contact-tolerance",
                "0.0001",
                "--warn-on-near-gap",
                "--dry-run",
            ],
        ),
        0,
    );
    let audited = &preserved["lint"];
    assert_eq!(audited["metrics"]["unit_scale_to_meters"], 0.01);
    let pair = &audited["contacts"]["pairs"][0];
    assert_eq!(pair["classification"], "near_gap");
    assert_eq!(pair["exempted_mating"], true);
    assert!((pair["min_surface_distance_m"].as_f64().unwrap() - 0.001).abs() < 1e-7);
}

#[test]
fn renders_shaded_and_contact_pngs_for_build_and_standalone_assets() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut model = mating_boxes(0.001, false);
    model["materials"]["surface"] = json!({
        "metallic_roughness_texture": {"texture": "orm"},
        "normal_texture": {"texture": "normal"},
        "occlusion_texture": {"texture": "orm"}
    });
    model["textures"] = json!({
        "orm": {"kind": "metallic_roughness", "width": 8, "height": 8,
                "metallic": 0.5, "roughness": 0.5, "occlusion": 0.8},
        "normal": {"kind": "normal_map", "width": 8, "height": 8,
                   "height_source": {"kind": "sine", "cycles": [1, 1]}}
    });
    model["roots"][0]["material"] = json!("surface");
    recipe(dir, &model);
    let built = report(
        &build(
            dir,
            "preview.glb",
            &[
                "--lint",
                "--check-contacts",
                "--render",
                "build.png",
                "--mode",
                "shaded,contact",
                "--view",
                "iso",
                "--size",
                "96",
                "--near-gap",
                "0.002",
            ],
        ),
        0,
    );
    assert_eq!(built["renders"][0]["mode"], "shaded");
    assert!(
        built["renders"][0]["coverage"]["textured_triangles"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        built["renders"][1]["contacts"]["pairs"][0]["exempted_mating"],
        true
    );
    let narrow = report(
        &build(
            dir,
            "narrow.glb",
            &[
                "--lint",
                "--check-contacts",
                "--render",
                "narrow.png",
                "--mode",
                "contact",
                "--size",
                "96",
                "--near-gap",
                "0.0005",
                "--dry-run",
            ],
        ),
        0,
    );
    assert_eq!(narrow["lint"]["contacts"]["status_counts"]["disjoint"], 1);
    assert_eq!(
        narrow["renders"][0]["contacts"]["status_counts"]["disjoint"],
        1
    );

    let rendered = report(
        &run(
            dir,
            &[
                "render",
                "preview.glb",
                "preview.png",
                "--mode",
                "shaded,contact",
                "--view",
                "iso",
                "--size",
                "96",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(
        rendered["outputs"][1]["contacts"]["pairs"][0]["exempted_mating"],
        false
    );
    let standalone = report(
        &run(
            dir,
            &[
                "lint",
                "preview.glb",
                "--check-contacts",
                "--warn-on-near-gap",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(standalone["contacts"]["status_counts"]["near_gap"], 1);
    assert!(
        standalone["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["code"] == "contact.near_gap" && finding["severity"] == "warning"
            })
    );
    for prefix in ["build", "preview"] {
        for mode in ["shaded", "contact"] {
            assert!(
                fs::read(dir.join(format!("{prefix}-{mode}.png")))
                    .unwrap()
                    .starts_with(b"\x89PNG\r\n\x1a\n")
            );
        }
    }
}
