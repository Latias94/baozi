use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const BOX: &str = "bzi 1\nbody = box(120mm, 25mm, 80mm)\nroot { source: body }\n";

#[track_caller]
fn run(dir: &Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    output
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn describe_aliases_match_exact_operations_and_category_queries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (topic, operation) in [
        ("material", "set_material"),
        ("texture", "set_texture"),
        ("mating", "add_mating"),
        ("node", "add_root"),
        ("placement", "add_root"),
        ("root", "add_root"),
        ("joint", "add_root"),
        ("rigid_body", "add_root"),
        ("decal", "project_decal"),
        ("radial_dial", "project_decal"),
        ("badge", "project_decal"),
        ("bake", "bake_surface_maps"),
        ("uv", "auto_uv"),
    ] {
        let describe = |name| json(&run(dir, &["describe", name, "--json"]));
        assert_eq!(describe(topic), describe(operation), "{topic}");
    }
    let node = |name| {
        json(&run(
            dir,
            &["describe", name, "--category", "node_ops", "--json"],
        ))
    };
    assert_eq!(node("uv"), node("auto_uv"));
    let edit = |name| {
        json(&run(
            dir,
            &["describe", name, "--category", "edit_ops", "--json"],
        ))
    };
    assert_eq!(edit("material"), edit("upsert_material"));
    assert_eq!(edit("texture"), edit("upsert_texture"));
    assert_eq!(edit("mating"), edit("upsert_root"));
}

#[test]
fn render_accepts_overwrite_and_keeps_implicit_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), BOX).unwrap();
    let args = ["render", "model.bzi", "preview.png", "--size", "64"];
    for flags in [&[][..], &["--overwrite"][..]] {
        fs::write(dir.join("preview.png"), b"old preview").unwrap();
        run(dir, &[args.as_slice(), flags].concat());
        assert!(
            fs::read(dir.join("preview.png"))
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n")
        );
    }
}

#[test]
fn session_build_uses_the_orthographic_quad_layout() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), BOX).unwrap();
    run(
        dir,
        &[
            "session",
            "apply",
            "model.bzi",
            "--init",
            "--session",
            "work",
        ],
    );
    let receipt = json(&run(
        dir,
        &[
            "session",
            "build",
            "--session",
            "work",
            "--render",
            "session.png",
            "--layout",
            "ortho-quad",
            "--size",
            "96",
            "--json",
        ],
    ));
    assert_eq!(receipt["artifacts"][0]["filename"], "session.png");
    run(
        dir,
        &[
            "render",
            "model.bzi",
            "file.png",
            "--layout",
            "ortho-quad",
            "--size",
            "96",
        ],
    );
    assert_eq!(
        fs::read(dir.join("session.png")).unwrap(),
        fs::read(dir.join("file.png")).unwrap()
    );
}

#[test]
fn rollback_to_restores_the_requested_commit() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let session = |args: &[&str]| {
        json(&run(
            dir,
            &[args, &["--session", "work", "--json"]].concat(),
        ))
    };
    fs::write(dir.join("model.bzi"), BOX).unwrap();
    let first = session(&["session", "apply", "model.bzi", "--init"]);
    fs::write(dir.join("model.bzi"), BOX.replace("120mm", "180mm")).unwrap();
    let second = session(&["session", "apply", "model.bzi"]);
    assert_ne!(first["head"]["recipe_rev"], second["head"]["recipe_rev"]);
    let restored = session(&["session", "rollback", "--to", "1"]);
    assert_eq!(restored["head"]["recipe_rev"], first["head"]["recipe_rev"]);
    assert_eq!(restored["head"]["commit_seq"], 3);
}

const DECALS: &str = r#"bzi 1
option up_axis = +Y
body = box(120mm, 25mm, 80mm)
atlas = body | auto_uv(55deg, 1024, 2)
label = atlas | project_decal(top,
    planar { origin: [0, 12.5mm, 0], u_axis: [1,0,0], v_axis: [0,0,-1],
        width_m: 20mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH1", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
miss = body | project_decal(top,
    planar { origin: [1m, 12.5mm, 0], u_axis: [1,0,0], v_axis: [0,0,-1],
        width_m: 20mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH2", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
small = body | project_decal(top,
    planar { origin: [0, 12.5mm, 0], u_axis: [1,0,0], v_axis: [0,0,-1],
        width_m: 10mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH3", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
flipped = atlas | project_decal(top,
    planar { origin: [0, 12.5mm, 0], u_axis: [1,0,0], v_axis: [0,0,1],
        width_m: 20mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH4", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
floating = atlas | project_decal(top,
    planar { origin: [0, 22.5mm, 0], u_axis: [1,0,0], v_axis: [0,0,-1],
        width_m: 20mm, height_m: 5mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH5", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
tiny = atlas | project_decal(top,
    planar { origin: [0, 12.5mm, 0], u_axis: [1,0,0.3], v_axis: [0.3,0,-1],
        width_m: 100mm, height_m: 0.2mm, max_depth_m: 1mm, front_facing_only: true },
    text { text: "CH6", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
cylindrical_miss = atlas | project_decal(top,
    cylindrical { axis_origin: [0, 1m, 0], axis_dir: [0,1,0], zero_angle_dir: [1,0,0],
        angular_span_deg: 180deg, height_m: 5mm, min_radius_m: 1mm, max_radius_m: 100mm,
        front_facing_only: true },
    text { text: "CH7", color: [1,1,1,1], background: [0,0,0,1], stroke_width: 0.05 }, 128)
root { source: label }
root { source: miss }
root { source: small }
root { source: flipped }
root { source: floating }
root { source: tiny }
root { source: cylindrical_miss }
"#;

#[test]
fn draft_build_quiets_inherited_resolution_warnings_only() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("model.bzi"), DECALS).unwrap();
    for quality in ["draft", "production"] {
        let report = json(&run(
            dir,
            &[
                "build",
                "model.bzi",
                "--render",
                "preview.png",
                "--size",
                "64",
                "--dry-run",
                "--quality",
                quality,
                "--json",
            ],
        ));
        let warnings: Vec<_> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["severity"] == "warning")
            .filter_map(|finding| Some((finding["node"].as_str()?, finding["code"].as_str()?)))
            .collect();
        for node in ["miss", "flipped", "floating", "cylindrical_miss"] {
            assert!(
                warnings.contains(&(node, "model.decal_zero_hit")),
                "{report}"
            );
        }
        assert!(
            warnings.contains(&("small", "model.decal_glyph_too_small")),
            "{report}"
        );
        assert!(
            warnings.contains(&("tiny", "model.decal_glyph_too_small")),
            "{report}"
        );
        assert!(
            warnings.iter().all(|(node, _)| *node != "label"),
            "{report}"
        );
    }
    let preview = run(
        dir,
        &[
            "render",
            "model.bzi",
            "preview.png",
            "--size",
            "64",
            "--quality",
            "draft",
        ],
    );
    let diagnostics = String::from_utf8(preview.stderr).unwrap();
    assert!(
        diagnostics.contains("model.decal_zero_hit: decal node \"flipped\""),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("model.decal_glyph_too_small: decal node \"tiny\""),
        "{diagnostics}"
    );
    assert!(
        !diagnostics.contains("decal node \"label\""),
        "{diagnostics}"
    );
}
