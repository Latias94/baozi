#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs;
use std::num::NonZeroU64;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{AssetIo, ImportLimits, ZipAssetIo};
use serde_json::{Value, json};

#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const ARM: &str = r#"bzi 1
option up_axis = +Y
param travel: length = 250mm
material steel {density_kg_m3: 7800, static_friction: 0.6, dynamic_friction: 0.4, restitution: 0.1}
block = box(1m, 1m, 1m)
housing = collision_proxy(block, convex_hull(8))
carriage = collision_proxy(block, convex_decomposition(4, 0.02, 8))
place {
    source: block, name: base, rigid_body: {kind: static},
    children: [place {
        source: block, name: arm, material: steel, translate: [0, 3m, 0],
        rigid_body: {kind: dynamic}, collision: housing,
        joint: {name: hinge, kind: revolute, axis: [0, 1, 0], limits: {lower: -30deg, upper: 60deg}},
        children: [place {
            source: block, name: slider, translate: [2m, 200mm, 0],
            rigid_body: {kind: dynamic, mass_kg: 1}, collision: carriage,
            joint: {name: rail, kind: prismatic, axis: [-1, 0, 0], limits: {lower: 0mm, upper: travel}}
        }]
    }]
}
"#;

#[track_caller]
fn cli(dir: &Path, args: &[&str], status: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn report(dir: &Path, args: &[&str], status: i32) -> Value {
    serde_json::from_slice(&cli(dir, args, status).stdout).unwrap()
}

fn assert_robotics_bundle(dir: &Path, name: &str, format: &str) {
    let path = dir.join(name);
    let xml = fs::read_to_string(&path).unwrap();
    let (root, link, reference) = match format {
        "urdf" => ("<robot ", "<link ", "filename"),
        "mjcf" => ("<mujoco ", "<body ", "file"),
        _ => unreachable!(),
    };
    assert!(xml.starts_with("<?xml") && xml.contains(root));
    assert_eq!(xml.matches(link).count(), 3);
    let prefix = format!(" {reference}=\"");
    let filenames: Vec<_> = xml
        .match_indices(&prefix)
        .map(|(index, _)| xml[index + prefix.len()..].split_once('"').unwrap().0)
        .collect();
    assert_eq!(filenames.len(), 6);
    for filename in filenames {
        assert!(baozi::export::util::is_portable_sidecar(filename));
        assert!(filename.ends_with(".stl"));
        let bytes = fs::read(dir.join(filename)).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 12);
        assert_eq!(bytes.len(), 84 + 12 * 50);
    }
    let imported = baozi::load_file(path).unwrap();
    imported.scene.validate().unwrap();
    assert_eq!(
        imported
            .scene
            .nodes
            .iter()
            .filter(|node| node.joint.is_some())
            .count(),
        2
    );
}

#[test]
fn build_exports_visual_usd_and_robotics_assets_with_sibling_meshes() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("arm.bzi"), ARM).unwrap();
    for (name, magic) in [("arm.glb", &b"glTF"[..]), ("arm.usdz", &b"PK\x03\x04"[..])] {
        cli(dir, &["build", "arm.bzi", "--out", name], 0);
        let bytes = fs::read(dir.join(name)).unwrap();
        assert!(bytes.starts_with(magic));
        if name.ends_with(".usdz") {
            let archive = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
            let root = archive
                .aligned_stored_root(NonZeroU64::new(64).unwrap())
                .unwrap();
            assert!(archive.open(root).is_ok());
        }
        baozi::load_file(dir.join(name))
            .unwrap()
            .scene
            .validate()
            .unwrap();
    }
    for (name, format) in [("arm.urdf", "urdf"), ("arm.mjcf", "mjcf")] {
        // Each bundle owns a directory so independently written exports can use the same stem.
        let bundle = dir.join(format);
        fs::create_dir(&bundle).unwrap();
        cli(
            dir,
            &["build", "arm.bzi", "--out", &format!("{format}/{name}")],
            0,
        );
        assert_robotics_bundle(&bundle, name, format);
        let output = cli(&bundle, &["lint", name, "--kinematic-sweep"], 0);
        assert!(String::from_utf8_lossy(&output.stdout).contains("Kinematic sweep passed"));
        let result = report(
            &bundle,
            &[
                "lint",
                name,
                "--kinematic-sweep",
                "--for-export",
                format,
                "--json",
            ],
            0,
        );
        assert_eq!(result["kinematic_sweep"]["passed"], true);
        assert_eq!(result["kinematic_sweep"]["incomplete"], false);
        assert_eq!(result["export_simulation"]["format"], format);
        assert_eq!(result["export_simulation"]["sidecar_count"], 6);
    }
    cli(dir, &["convert", "urdf/arm.urdf", "translated.mjcf"], 0);
    assert_robotics_bundle(dir, "translated.mjcf", "mjcf");
}

#[test]
fn robotics_conversion_and_export_lint_keep_usd_collision_geometry() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(
        dir.join("boxes.urdf"),
        r#"<robot name="boxes"><link name="base">
          <visual><geometry><box size="1 1 1"/></geometry></visual>
          <collision><geometry><box size="2 2 2"/></geometry></collision>
        </link></robot>"#,
    )
    .unwrap();
    for extension in ["usda", "usdc", "usdz"] {
        let name = format!("boxes.{extension}");
        cli(dir, &["convert", "boxes.urdf", &name], 0);
        let bytes = fs::read(dir.join(name)).unwrap();
        if extension == "usda" {
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.contains("PhysicsCollisionAPI"));
            assert!(text.contains("purpose = \"guide\""));
        }
        let lint = report(
            dir,
            &["lint", "boxes.urdf", "--for-export", extension, "--json"],
            0,
        );
        assert_eq!(lint["export_simulation"]["output_bytes"], bytes.len());
    }
}

#[test]
fn dry_run_lint_passes_clear_motion_and_gates_sampled_collisions() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("arm.bzi"), ARM).unwrap();
    let common = [
        "build",
        "arm.bzi",
        "--out",
        "arm.urdf",
        "--dry-run",
        "--lint",
        "--kinematic-sweep",
        "--sweep-samples",
        "5",
        "--fail-on",
        "error",
        "--json",
    ];
    for (travel, passed, status) in [("travel=250mm", true, 0), ("travel=1500mm", false, 1)] {
        let mut args = common.to_vec();
        args.extend(["--param", travel]);
        let result = report(dir, &args, status);
        let sweep = &result["lint"]["kinematic_sweep"];
        assert_eq!(result["lint"]["passed"], passed);
        assert_eq!(sweep["passed"], passed);
        assert_eq!(sweep["incomplete"], false);
        assert_eq!(sweep["coverage"], "sampled");
        assert_eq!(sweep["samples_per_joint"], 5);
        let hits = sweep["collisions"].as_array().unwrap();
        assert_eq!(hits.is_empty(), passed);
        assert!(
            hits.iter()
                .all(|hit| hit["pose_label"] != "rest" && hit["is_direct_joint_neighbor"] == true)
        );
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn locked_mcp_frame_still_exposes_sweep_and_exports_through_generic_tools() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = mcp_stdio::Server::start(dir.path(), &["--init"]);
    let version = "2025-03-26";
    server.init(version);
    // This helper asserts the raw size and SHA-256, including the newline, for ID "tools".
    let listing = server.list_tools(json!("tools"), version);
    let names: Vec<_> = listing["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["edit", "history", "query", "build"]);
    let attached = server.call(
        "edit",
        json!({"request_id":"arm", "expected_head":"force_latest", "ops":[
            {"op":"replace_recipe", "recipe":ARM}
        ]}),
        false,
    );
    assert_eq!(attached["committed"], true);
    let verified = server.call(
        "query",
        json!({"action":"lint", "verify":{"kinematic_sweep":{}}}),
        false,
    );
    assert_eq!(verified["data"]["kinematic_sweep"]["passed"], true);
    let built = server.call(
        "build",
        json!({"lint":{"kinematic_sweep":{},"strict":false}, "exports":[
            {"filename":"arm.urdf"}, {"filename":"arm.mjcf"}
        ]}),
        false,
    );
    assert_eq!(
        built["data"]["spatial_summary"]["kinematic_sweep_passed"],
        true
    );
    let artifacts = built["artifacts"].as_array().unwrap();
    assert_eq!(
        artifacts
            .iter()
            .filter(|item| item["role"] == "export")
            .count(),
        2
    );
    // Both robotics exports keep all six sidecars under distinct filenames.
    let mut sidecars = BTreeSet::new();
    for artifact in artifacts.iter().filter(|item| item["role"] == "sidecar") {
        assert!(sidecars.insert(artifact["filename"].as_str().unwrap()));
    }
    for prefix in ["urdf_", "mjcf_"] {
        assert_eq!(
            sidecars
                .iter()
                .filter(|name| name.starts_with(prefix))
                .count(),
            6
        );
    }
    assert_eq!(sidecars.len(), 12);
    server.finish(0);
}
