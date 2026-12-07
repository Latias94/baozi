#![forbid(unsafe_code)]

use std::path::Path;
use std::process::{Command, Output};

use baozi::eval::quality::analyze_scene_quality;
use baozi::{ImportMode, Importer};
use serde_json::{Value, json};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../baozi-model/tests/fixtures/m8_bevel_l_bracket.bzi"
);

fn run(dir: &Path, args: &[&str], status: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn bevel_fixture_checks_formats_and_exports_with_default_and_overridden_params() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["fmt", "--check", FIXTURE], 0);

    for (name, flags, params, digest, vertices, glb_vertices, triangles) in [
        (
            "default.glb",
            &[][..],
            json!({"bevel_w": 0.003, "segs": 4}),
            "5d1d17adb55dd1171c988df3d5d172749be536287216d8bdb51744886be5a870",
            256,
            848,
            504,
        ),
        (
            "overrides.glb",
            &["--param", "bevel_w=4mm", "--param", "segs=2"][..],
            json!({"bevel_w": 0.004, "segs": 2}),
            "684a7e8f71a395e39c35ea9933d16d985cbd66b67568c2d8850bc5e549da75fd",
            112,
            344,
            216,
        ),
    ] {
        let checked = run(dir, &[&["check", FIXTURE, "--json"][..], flags].concat(), 0);
        let checked: Value = serde_json::from_slice(&checked.stdout).unwrap();
        assert_eq!(checked["files"][0]["lowered_digest"], digest);
        assert_eq!(checked["files"][0]["stats"]["usage"]["csg_ops"], 0);

        let build = [
            "build",
            FIXTURE,
            "-o",
            name,
            "--lint",
            "--fail-on",
            "warning",
            "--json",
        ];
        let built = run(dir, &[&build[..], flags].concat(), 0);
        let report: Value = serde_json::from_slice(&built.stdout).unwrap();
        assert_eq!(report["recipe_digest"], digest);
        assert_eq!(report["resolved_params"], params);
        assert_eq!(report["lint"]["passed"], true);
        assert_eq!(report["lint"]["metrics"]["is_watertight"], true);
        assert_eq!(report["counts"]["meshes"], 2);
        assert_eq!(report["counts"]["vertices"], vertices);
        assert_eq!(report["counts"]["triangles"], triangles);

        let scene = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_file(dir.join(name))
            .unwrap()
            .scene;
        let quality = analyze_scene_quality(&scene).unwrap();
        assert_eq!(scene.meshes.len(), 2);
        assert!(quality.is_watertight, "{quality:?}");
        assert_eq!(quality.vertex_count, glb_vertices);
        assert_eq!(quality.triangle_count, triangles);
    }
}

#[test]
fn bevel_fixture_rejects_colliding_override_before_publication() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    run(dir, &["check", FIXTURE, "--param", "bevel_w=6mm"], 0);

    let args = [
        "build",
        FIXTURE,
        "-o",
        "collision.glb",
        "--lint",
        "--fail-on",
        "warning",
        "--json",
        "--param",
        "bevel_w=6mm",
    ];
    let first: Value = serde_json::from_slice(&run(dir, &args, 1).stdout).unwrap();
    let repeated: Value = serde_json::from_slice(&run(dir, &args, 1).stdout).unwrap();
    let diagnostic = &first["diagnostics"][0];
    assert_eq!(diagnostic["code"], "build.failed");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("bevel leaves insufficient clearance"),
        "{diagnostic}"
    );
    assert_eq!(first["diagnostics"], repeated["diagnostics"]);
    assert_eq!(first["written_files"], json!([]));
    assert!(!dir.join("collision.glb").exists());
}
