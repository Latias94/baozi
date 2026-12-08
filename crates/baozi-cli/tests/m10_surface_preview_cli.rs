#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const RECIPE: &str = r#"bzi 1
rail = sweep {
    profile: {outer: [[-4mm, -3mm], [4mm, -3mm], [4mm, 3mm], [-4mm, 3mm]]},
    path: arc_path([0, 0, 0], 33mm, [0, 1, 0], [1, 0, 0], 90deg, 8),
    profile_scale_curve: [[0, 1], [0.5, 1.25], [1, 1]]
}
atlas = auto_uv {source: rail, resolution: 256}
shaded = bake_surface_maps {
    source: atlas,
    resolution: 256,
    edge_wear: {wear_color: [0.5, 0.5, 0.5], wear_roughness: 0.36, wear_metallic: 1,
        dihedral_threshold_deg: 35deg, wear_width_m: 1mm, intensity: 0.8},
    cavity_ao: {ao_darkening: 0.2, ao_roughness_boost: 0.15, ray_samples: 4, max_distance_m: 10mm}
}
marked = project_decal {
    source: shaded, resolution: 256, face_selector: all,
    projection: {kind: "planar", origin: [15mm, 5mm, -15mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width_m: 50mm, height_m: 50mm, max_depth_m: 15mm, front_facing_only: true},
    pattern: {kind: "caution_stripes", color_a: [1, 0.4, 0.05, 0.8], color_b: [0, 0, 0, 0],
        count: 6, angle_deg: 45deg}
}
cover = box(64mm, 40mm, 5mm) | translate(17mm, 8mm, 12mm)
root {source: marked, name: "rail"}
root {source: cover, name: "cover"}
"#;

fn command(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[track_caller]
fn run(dir: &Path, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    let result = command(dir, &args);
    assert!(
        result.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn png(dir: &Path, name: &str) -> Vec<u8> {
    let bytes = fs::read(dir.join(name)).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{name}");
    for offset in [16, 20] {
        assert_eq!(
            u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()),
            160
        );
    }
    bytes
}

#[test]
fn declarative_sweep_surface_maps_and_decal_render_through_asset_and_session_delivery() {
    let temp = tempfile::tempdir().unwrap();
    let dir = &temp.path().canonicalize().unwrap();
    fs::write(dir.join("rail.bzi"), RECIPE).unwrap();
    run(dir, &["check", "rail.bzi"]);
    let built = run(dir, &["build", "rail.bzi", "--out", "rail.glb"]);
    assert_eq!(built["counts"]["meshes"], 2);
    assert!(fs::read(dir.join("rail.glb")).unwrap().starts_with(b"glTF"));

    run(
        dir,
        &[
            "render",
            "rail.glb",
            "plain.png",
            "--mode",
            "shaded",
            "--size",
            "160",
        ],
    );
    let inspection = [
        "--studio-ibl",
        "--orbit",
        "-24.5,18",
        "--focus-part",
        "rail",
        "--ghost-alpha",
        "0.25",
        "--clip-plane",
        "-1,0,0,-0.003",
    ];
    let mut args = vec![
        "render",
        "rail.glb",
        "inspected.png",
        "--mode",
        "shaded",
        "--size",
        "160",
    ];
    args.extend(inspection);
    let preview = run(dir, &args);
    let panel = &preview["outputs"][0];
    assert_eq!(panel["layout"], "single");
    assert_eq!(panel["panels"][0]["view"], "orbit");
    let label = panel["panels"][0]["label"].as_str().unwrap();
    assert!(label.contains("-24.5") && label.contains("18"), "{label}");
    assert!(panel["coverage"]["textured_triangles"].as_u64().unwrap() > 0);
    assert_eq!(panel["coverage"]["fallback_texture_triangles"], 0);
    assert_ne!(png(dir, "plain.png"), png(dir, "inspected.png"));

    let applied = run(
        dir,
        &[
            "session",
            "apply",
            "rail.bzi",
            "--session",
            "work",
            "--init",
        ],
    );
    assert_eq!(applied["committed"], true);
    let mut args = vec![
        "session",
        "build",
        "--session",
        "work",
        "--render",
        "session.png",
        "--mode",
        "shaded",
        "--size",
        "160",
    ];
    args.extend(inspection);
    run(dir, &args);
    png(dir, "session.png");
}

#[test]
fn inspection_flags_validate_the_cli_shape() {
    let temp = tempfile::tempdir().unwrap();
    for (options, message) in [
        (&["--orbit", "10"][..], "azimuth,elevation"),
        (&["--orbit", "10,91"][..], "elevation within"),
        (
            &["--orbit", "20,30", "--view", "front"][..],
            "cannot be used with",
        ),
        (
            &["--orbit", "20,30", "--layout", "quad"][..],
            "requires a single view",
        ),
        (&["--clip-plane", "0,0,0,0"][..], "finite nonzero normal"),
    ] {
        let mut args = vec!["render", "in.glb", "out.png"];
        args.extend(options);
        let result = command(temp.path(), &args);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(message),
            "{stderr}"
        );
    }
    let result = command(
        temp.path(),
        &["session", "build", "--session", "work", "--studio-ibl"],
    );
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("--render"), "{stderr}");
}

#[test]
fn ghost_alpha_is_range_checked_in_render_and_session_build() {
    let temp = tempfile::tempdir().unwrap();
    for prefix in [
        &["render", "in.glb", "out.png"][..],
        &[
            "session",
            "build",
            "--session",
            "work",
            "--render",
            "out.png",
        ][..],
    ] {
        for alpha in ["-1e-50", "1.00000001"] {
            let mut args = prefix.to_vec();
            args.extend(["--ghost-alpha", alpha]);
            let result = command(temp.path(), &args);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.code(), Some(2), "{args:?}: {stderr}");
            assert!(stderr.contains("opacity in [0, 1]"), "{args:?}: {stderr}");
        }
    }
}
