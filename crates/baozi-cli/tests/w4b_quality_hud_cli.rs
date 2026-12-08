#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use baozi::CancellationToken;
use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{Image, ImageData};
use serde_json::{Value, json};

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

fn write_recipe(dir: &Path, name: &str, recipe: &Value) {
    fs::write(dir.join(name), serde_json::to_vec(recipe).unwrap()).unwrap();
}

fn surface_recipe() -> Value {
    json!({
        "schema_version": 1,
        "materials": {"pattern": {"base_color_texture": {"texture": "tiles"}}},
        "textures": {"tiles": {"kind": "checker", "width": 512, "height": 128,
            "color_a": [1, 1, 1, 1], "color_b": [0, 0, 0, 1], "tiles": [4, 4]}},
        "defs": {
            "stock": {"op": "box", "size": [0.1, 0.06, 0.04]},
            "atlas": {"op": "auto_uv", "source": "stock", "resolution": 1024, "gutter_px": 10},
            "baked": {"op": "bake_surface_maps", "source": "atlas", "resolution": 1024,
                "gutter_px": 12, "cavity_ao": {"ao_darkening": 0.3, "ao_roughness_boost": 0.2,
                    "ray_samples": 16, "max_distance_m": 0.03}},
            "marked": {"op": "project_decal", "source": "baked", "resolution": 512,
                "gutter_px": 8, "face_selector": "top",
                "projection": {"kind": "planar", "origin": [0, 0.03, 0], "u_axis": [1, 0, 0],
                    "v_axis": [0, 0, -1], "width_m": 0.1, "height_m": 0.04, "max_depth_m": 0.01,
                    "front_facing_only": true},
                "pattern": {"kind": "caution_stripes", "color_a": [1, 0, 0, 1],
                    "color_b": [0, 0, 0, 0], "count": 3, "angle_deg": 45}},
        },
        "roots": [
            {"source": "marked", "name": "housing", "ground": true,
                "rigid_body": {"kind": "static"},
                "children": [
                    {"source": "stock", "name": "cover", "material": "pattern",
                        "rigid_body": {"kind": "dynamic", "mass_kg": 1},
                        "joint": {"name": "slide", "kind": "prismatic", "axis": [1, 0, 0],
                            "limits": {"lower_m": 0, "upper_m": 0.02}},
                        "transform": {"translate": [0.102, 0, 0]}}
                ]}
        ]
    })
}

#[track_caller]
fn assert_ortho_quad(render: &Value) {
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
fn draft_builds_the_effective_surface_recipe_and_reuses_contacts_in_clay() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut recipe = surface_recipe();
    write_recipe(dir, "high.json", &recipe);
    for (name, gutter) in [("atlas", 2), ("baked", 3), ("marked", 4)] {
        recipe["defs"][name]["resolution"] = json!(256);
        recipe["defs"][name]["gutter_px"] = json!(gutter);
    }
    recipe["defs"]["baked"]["cavity_ao"]["ray_samples"] = json!(4);
    recipe["textures"]["tiles"]["width"] = json!(256);
    write_recipe(dir, "effective.json", &recipe);

    let preview = [
        "--dry-run",
        "--lint",
        "--check-contacts",
        "--kinematic-sweep",
        "--sweep-samples",
        "3",
        "--render",
        "out.png",
        "--layout",
        "ortho_quad",
        "--vlm-hud",
        "--size",
        "193",
    ];
    let draft = run(
        dir,
        &[&["build", "high.json", "--quality", "draft"][..], &preview].concat(),
        0,
    );
    let effective = run(
        dir,
        &[&["build", "effective.json"][..], &preview].concat(),
        0,
    );
    let production = run(dir, &[&["build", "high.json"][..], &preview].concat(), 0);
    assert_eq!(draft["quality"], "draft");
    assert_eq!(effective["quality"], "production");
    assert_eq!(production["quality"], "production");
    assert_eq!(draft["recipe_digest"], effective["recipe_digest"]);
    assert_eq!(draft["build_key"], effective["build_key"]);
    assert_ne!(draft["build_key"], production["build_key"]);
    let sizes = |report: &Value| {
        report["lint"]["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|image| {
                (
                    image["width"].as_u64().unwrap(),
                    image["height"].as_u64().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    let draft_sizes = sizes(&draft);
    assert!(draft_sizes.contains(&(256, 128)), "{draft_sizes:?}");
    assert!(draft_sizes.contains(&(256, 256)), "{draft_sizes:?}");
    assert!(draft_sizes.iter().all(|&(w, h)| w <= 256 && h <= 256));
    assert!(sizes(&production).contains(&(1024, 1024)));
    for report in [&draft, &effective, &production] {
        let render = &report["renders"][0];
        assert_ortho_quad(render);
        assert_eq!(render["mode"], "clay");
        assert_eq!(render["contacts"], report["lint"]["contacts"]);
        assert_eq!(render["contacts"]["status_counts"]["near_gap"], 1);
    }
    assert_eq!(
        draft["renders"][0]["coverage"],
        production["renders"][0]["coverage"]
    );
    assert_eq!(draft["lint"]["contacts"], production["lint"]["contacts"]);
    let sweep = &draft["lint"]["kinematic_sweep"];
    assert_eq!(sweep, &production["lint"]["kinematic_sweep"]);
    assert_eq!(sweep["passed"], true);
    assert!(sweep["pose_evaluations"].as_u64().unwrap() > 1);
    assert_eq!(draft["written_files"], json!([]));
    assert!(!dir.join("out.png").exists());
}

const BZI: &str = r#"bzi 1
stock = box(100mm, 60mm, 40mm)
baked = bake_surface_maps {
    source: stock, resolution: 512,
    cavity_ao: {ao_darkening: 0.3, ao_roughness_boost: 0.2, ray_samples: 16, max_distance_m: 30mm}
}
root {source: baked, name: "housing", ground: true}
root {source: stock, name: "cover", ground: true, transform: {translate: [50mm, 10mm, 5mm]}}
"#;

fn assert_collision_png(path: &Path) {
    let image = Image::new(ImageData::Encoded {
        bytes: fs::read(path).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    });
    let png =
        decode_image_rgba8(&image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
    assert_eq!((png.width, png.height), (193, 193));
    assert!(png.bytes.as_chunks::<4>().0.contains(&[255, 32, 32, 255]));
}

#[test]
fn standalone_render_accepts_out_and_projects_contact_callouts() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("assembly.bzi"), BZI).unwrap();
    let draft = run(
        dir,
        &[
            "build",
            "assembly.bzi",
            "--out",
            "assembly.glb",
            "--quality",
            "draft",
        ],
        0,
    );
    let clamped = BZI
        .replace("resolution: 512", "resolution: 256, gutter_px: 2")
        .replace("ray_samples: 16", "ray_samples: 4");
    fs::write(dir.join("effective.bzi"), clamped).unwrap();
    let effective = run(
        dir,
        &[
            "build",
            "effective.bzi",
            "--out",
            "effective.glb",
            "--quality",
            "production",
        ],
        0,
    );
    assert_eq!(draft["recipe_digest"], effective["recipe_digest"]);

    let output = run(
        dir,
        &[
            "render",
            "assembly.glb",
            "--out",
            "out.png",
            "--layout",
            "ortho-quad",
            "--vlm-hud",
            "--mode",
            "contact",
            "--size",
            "193",
        ],
        0,
    );
    let render = &output["outputs"][0];
    assert_ortho_quad(render);
    assert_eq!(render["contacts"]["status_counts"]["intersecting"], 1);
    assert_collision_png(&dir.join("out.png"));
}

#[test]
fn failed_contact_lint_publishes_the_requested_hud_only() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("assembly.bzi"), BZI).unwrap();
    let result = run(
        dir,
        &[
            "build",
            "assembly.bzi",
            "--quality",
            "draft",
            "--lint",
            "--check-contacts",
            "--out",
            "blocked.glb",
            "--render",
            "collisions.png",
            "--vlm-hud",
            "--size",
            "193",
        ],
        1,
    );
    assert_eq!(result["lint"]["passed"], false);
    let render = &result["renders"][0];
    assert_eq!(render["mode"], "clay");
    assert_eq!(render["contacts"], result["lint"]["contacts"]);
    assert_eq!(render["contacts"]["status_counts"]["intersecting"], 1);
    assert!(!dir.join("blocked.glb").exists());
    assert_collision_png(&dir.join("collisions.png"));

    let conflict = run(
        dir,
        &[
            "build",
            "assembly.bzi",
            "--quality",
            "draft",
            "--lint",
            "--check-contacts",
            "--out",
            "blocked.glb",
            "--render",
            "blocked.glb/collisions.png",
            "--vlm-hud",
            "--size",
            "193",
        ],
        1,
    );
    assert!(!dir.join("blocked.glb").exists());
    assert_eq!(conflict["written_files"], json!([]));
}

#[test]
fn hud_and_quality_flags_respect_build_and_render_arguments() {
    let temp = tempfile::tempdir().unwrap();
    for (args, message) in [
        (
            &["build", "input.bzi", "-o", "out.glb", "--vlm-hud"][..],
            "--render",
        ),
        (
            &[
                "session",
                "checkout",
                "--session",
                "work",
                "--out",
                "out.bzi",
                "--quality",
                "draft",
            ][..],
            "unexpected argument",
        ),
        (
            &[
                "session",
                "checkout",
                "--session",
                "work",
                "--out",
                "out.bzi",
                "--vlm-hud",
            ][..],
            "unexpected argument",
        ),
        (
            &[
                "build",
                "input.bzi",
                "--dry-run",
                "--render",
                "out.png",
                "--layout",
                "ortho-quad",
                "--view",
                "front",
            ][..],
            "requires a single view",
        ),
        (
            &[
                "render",
                "in.glb",
                "out.png",
                "--layout",
                "ortho_quad",
                "--orbit",
                "20,30",
            ][..],
            "requires a single view",
        ),
        (
            &["render", "in.glb", "out.png", "--out", "duplicate.png"][..],
            "cannot be used with",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
            .current_dir(temp.path())
            .args(args)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}
