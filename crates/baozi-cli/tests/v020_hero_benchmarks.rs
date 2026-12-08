#![forbid(unsafe_code)]

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const JUNCTION: &str = "hero_industrial_junction_box";
const CASE: &str = "hero_scifi_equipment_case";
const ARM: &str = "hero_desktop_robot_arm_4dof";
const CAMERA: &str = "reverse_hybrid_camera_body";

const JUNCTION_DEFAULT_MM: [f64; 3] = [203.45, 70.5, 125.0];
const CASE_DEFAULT_MM: [f64; 3] = [244.3781, 92.0, 219.9076];
const ARM_DEFAULT_MM: [f64; 3] = [203.9616, 397.7655, 156.0];

const JUNCTION_DELTA: &[&str] = &[
    "box_width=195mm",
    "box_depth=135mm",
    "box_height=76mm",
    "wall_thickness=7mm",
];
const CASE_DELTA: &[&str] = &["case_width=280mm", "case_depth=195mm", "case_height=104mm"];
const ARM_DELTA: &[&str] = &[
    "upper_arm_len=200mm",
    "forearm_len=170mm",
    "wrist_stroke=45mm",
];
const CAMERA_DELTA: &[&str] = &["body_width=148mm", "body_height=78mm", "body_depth=40mm"];
const JOINTS: [&str; 4] = ["base_yaw", "shoulder_pitch", "elbow_pitch", "wrist_slide"];
const ARM_SWEEP_SAMPLES: u64 = 16;

fn recipe(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/recipes")
        .join(format!("{name}.bzi"))
}

#[track_caller]
fn cli(dir: &Path, args: &[&str]) -> Output {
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

#[track_caller]
fn report(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&cli(dir, args).stdout).unwrap()
}

#[track_caller]
fn check_recipe(dir: &Path, name: &str, params: &[&str]) -> Value {
    let path = recipe(name);
    let mut args = vec!["check", path.to_str().unwrap(), "--json"];
    for param in params {
        args.extend(["--param", param]);
    }
    let checked = report(dir, &args);
    assert_eq!(checked["passed"], true, "{name}: {checked}");
    assert_eq!(checked["files"][0]["dropped_diagnostics"], 0, "{name}");
    checked
}

#[track_caller]
fn assert_formatted(dir: &Path, name: &str) {
    let path = recipe(name);
    let formatted = report(dir, &["fmt", "--check", path.to_str().unwrap(), "--json"]);
    assert_eq!(formatted["passed"], true, "{name}");
    assert_eq!(formatted["files"][0]["changed"], false, "{name}");
}

#[track_caller]
fn dry_build(dir: &Path, name: &str, params: &[&str], sweep: bool) -> Value {
    let path = recipe(name);
    let sweep_samples = ARM_SWEEP_SAMPLES.to_string();
    let mut args = vec![
        "build",
        path.to_str().unwrap(),
        "--out",
        "hero.glb",
        "--dry-run",
        "--lint",
        "--check-contacts",
        "--json",
    ];
    if sweep {
        args.extend(["--kinematic-sweep", "--sweep-samples", &sweep_samples]);
    }
    // An intact preview checks visual winding and counts the visual triangles.
    args.extend([
        "--render", "hero.png", "--mode", "shaded", "--view", "iso", "--size", "160",
    ]);
    for param in params {
        args.extend(["--param", param]);
    }
    let result = report(dir, &args);
    let lint = &result["lint"];
    let metrics = &lint["metrics"];
    let contacts = &lint["contacts"];
    assert_eq!(lint["passed"], true, "{name}: {lint}");
    assert_eq!(lint["finding_set_complete"], true, "{name}");
    assert_eq!(lint["summary"]["errors"], 0, "{name}");
    assert_eq!(lint["summary"]["warnings"], 0, "{name}: {lint}");
    assert_eq!(metrics["is_watertight"], true, "{name}");
    for metric in [
        "boundary_edges",
        "non_manifold_edges",
        "non_manifold_vertices",
        "inconsistent_winding_edges",
        "degenerate_triangles",
        "duplicate_triangles",
    ] {
        assert_eq!(metrics[metric], 0, "{name}: {metric}");
    }
    assert_eq!(contacts["status_counts"]["intersecting"], 0, "{name}");
    assert_eq!(contacts["status_counts"]["unknown"], 0, "{name}");
    assert_eq!(contacts["incomplete"], false, "{name}");
    assert_eq!(contacts["unexamined_pairs"], 0, "{name}");
    assert_eq!(result["written_files"], json!([]), "{name}");
    let coverage = &result["renders"][0]["coverage"];
    assert_eq!(coverage["backfacing_pixel_count"], 0, "{name}: {coverage}");
    assert_eq!(
        coverage["fallback_texture_triangles"], 0,
        "{name}: {coverage}"
    );
    assert!(
        coverage["covered_pixel_count"].as_u64().unwrap() > 0,
        "{name}"
    );
    assert!(!dir.join("hero.glb").exists());
    assert!(!dir.join("hero.png").exists());
    result
}

fn extents_mm(report: &Value) -> [f64; 3] {
    std::array::from_fn(|axis| {
        report["lint"]["metrics"]["extents_meters"][axis]
            .as_f64()
            .unwrap()
            * 1000.0
    })
}

#[track_caller]
fn assert_extents_mm(name: &str, actual: [f64; 3], expected: [f64; 3]) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 0.1,
            "{name}: axis {axis} extent {}mm, expected {}mm (full actual {actual:?})",
            actual[axis],
            expected[axis],
        );
    }
}

#[track_caller]
fn assert_sweep(sweep: &Value, stroke: f64) {
    assert_eq!(sweep["passed"], true, "{sweep}");
    assert_eq!(sweep["incomplete"], false, "{sweep}");
    assert_eq!(sweep["coverage"], "sampled");
    assert_eq!(sweep["movable_joints"], json!(JOINTS));
    assert_eq!(sweep["collisions"], json!([]));
    // The explicit budget covers rest, each axis's limits and midpoint, and Halton samples.
    assert_eq!(sweep["samples_per_joint"], ARM_SWEEP_SAMPLES);
    assert_eq!(
        sweep["pose_evaluations"],
        ARM_SWEEP_SAMPLES * JOINTS.len() as u64
    );
    assert!((sweep["max_step_rad"].as_f64().unwrap() - 150.0_f64.to_radians()).abs() < 1e-8);
    assert!((sweep["max_step_m"].as_f64().unwrap() - stroke / 2.0).abs() < 1e-8);
}

#[track_caller]
fn assert_delta_edit(
    name: &str,
    params: &[&str],
    expected_mm: [f64; 3],
    sweep_stroke: Option<f64>,
) {
    let temp = tempfile::tempdir().unwrap();
    let default_check = check_recipe(temp.path(), name, &[]);
    let delta_check = check_recipe(temp.path(), name, params);
    assert_ne!(
        default_check["files"][0]["lowered_digest"], delta_check["files"][0]["lowered_digest"],
        "{name}: lowered digest should reflect parameter edits"
    );
    let after = dry_build(temp.path(), name, params, sweep_stroke.is_some());
    assert_extents_mm(name, extents_mm(&after), expected_mm);
    if let Some(stroke) = sweep_stroke {
        assert_sweep(&after["lint"]["kinematic_sweep"], stroke);
    }
}

#[test]
fn hero_junction_box_passes_check_fmt_and_default_contact_lint() {
    let temp = tempfile::tempdir().unwrap();
    check_recipe(temp.path(), JUNCTION, &[]);
    assert_formatted(temp.path(), JUNCTION);
    let result = dry_build(temp.path(), JUNCTION, &[], false);
    assert_extents_mm(JUNCTION, extents_mm(&result), JUNCTION_DEFAULT_MM);
}

#[test]
fn hero_junction_box_survives_parametric_delta_edit() {
    assert_delta_edit(
        JUNCTION,
        JUNCTION_DELTA,
        [
            JUNCTION_DEFAULT_MM[0] + 35.0,
            JUNCTION_DEFAULT_MM[1] + 12.0,
            JUNCTION_DEFAULT_MM[2] + 20.0,
        ],
        None,
    );
}

#[test]
fn hero_scifi_case_passes_check_fmt_and_default_contact_lint() {
    let temp = tempfile::tempdir().unwrap();
    check_recipe(temp.path(), CASE, &[]);
    assert_formatted(temp.path(), CASE);
    let result = dry_build(temp.path(), CASE, &[], false);
    assert_extents_mm(CASE, extents_mm(&result), CASE_DEFAULT_MM);
}

#[test]
fn hero_scifi_case_survives_parametric_delta_edit() {
    assert_delta_edit(
        CASE,
        CASE_DELTA,
        [
            CASE_DEFAULT_MM[0] + 40.0,
            CASE_DEFAULT_MM[1] + 12.0,
            CASE_DEFAULT_MM[2] + 20.0,
        ],
        None,
    );
}

#[test]
fn hero_camera_body_survives_parametric_delta_edit() {
    let temp = tempfile::tempdir().unwrap();
    let before = dry_build(temp.path(), CAMERA, &[], false);
    check_recipe(temp.path(), CAMERA, CAMERA_DELTA);
    let after = dry_build(temp.path(), CAMERA, CAMERA_DELTA, false);
    assert_ne!(before["recipe_digest"], after["recipe_digest"], "{CAMERA}");
    assert_ne!(before["build_key"], after["build_key"], "{CAMERA}");
    let before_mm = extents_mm(&before);
    assert_extents_mm(
        CAMERA,
        extents_mm(&after),
        [before_mm[0] + 12.0, before_mm[1] + 6.0, before_mm[2] + 6.0],
    );
}

#[test]
fn hero_robot_arm_4dof_passes_check_fmt_and_kinematic_sweep() {
    let temp = tempfile::tempdir().unwrap();
    check_recipe(temp.path(), ARM, &[]);
    assert_formatted(temp.path(), ARM);
    let rest = dry_build(temp.path(), ARM, &[], true);
    assert_extents_mm(ARM, extents_mm(&rest), ARM_DEFAULT_MM);
    assert_sweep(&rest["lint"]["kinematic_sweep"], 0.035);
}

#[test]
fn hero_robot_arm_4dof_delta_edit_passes_kinematic_sweep() {
    // Only the forearm extends horizontally in the rest pose. The quill stroke
    // changes its insertion depth without moving the tool tip at zero travel.
    let shoulder = 20.0_f64.to_radians();
    let forearm = 55.0_f64.to_radians();
    assert_delta_edit(
        ARM,
        ARM_DELTA,
        [
            ARM_DEFAULT_MM[0] + 30.0 * forearm.sin(),
            ARM_DEFAULT_MM[1] + 35.0 * shoulder.cos() + 30.0 * forearm.cos(),
            ARM_DEFAULT_MM[2],
        ],
        Some(0.045),
    );
}

#[track_caller]
fn assert_robotics_bundle(dir: &Path, asset: &Path, attribute: &str) {
    let xml = fs::read_to_string(asset).unwrap();
    assert!(xml.starts_with("<?xml"));
    let prefix = format!(" {attribute}=\"");
    let filenames: Vec<_> = xml
        .match_indices(&prefix)
        .map(|(index, _)| xml[index + prefix.len()..].split_once('"').unwrap().0)
        .collect();
    // At least one visual and one collision mesh for each of the five links.
    assert!(filenames.len() >= 10, "{}", asset.display());
    for filename in filenames {
        assert!(baozi::export::util::is_portable_sidecar(filename));
        assert!(filename.ends_with(".stl"));
        let bytes = fs::read(dir.join(filename)).unwrap();
        assert!(bytes.len() >= 84, "{filename}: missing STL header");
        let triangles = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        assert!(triangles > 0);
        assert_eq!(bytes.len(), 84 + triangles * 50, "{filename}");
    }
    let imported = baozi::Importer::default()
        .with_option(
            baozi::formats::urdf::UrdfOptions::default()
                .with_geometry_mode(baozi::formats::urdf::UrdfGeometryMode::VisualAndCollision),
        )
        .with_option(
            baozi::formats::mjcf::MjcfOptions::default()
                .with_geometry_mode(baozi::formats::mjcf::MjcfGeometryMode::AllGeoms),
        )
        .read_file(asset)
        .unwrap();
    let scene = &imported.scene;
    scene.validate().unwrap();
    let bodies: Vec<_> = scene
        .nodes
        .iter()
        .filter_map(|node| node.rigid_body)
        .collect();
    let base = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some("base_pedestal"))
        .unwrap()
        .rigid_body
        .unwrap();
    assert_eq!(base.kind, baozi::physics::RigidBodyKind::Static);
    assert_eq!(base.mass_kg, 0.0);
    assert_eq!(bodies.len(), 5);
    assert_eq!(
        scene
            .nodes
            .iter()
            .filter(|node| node.joint.is_some())
            .count(),
        4
    );
    assert_eq!(
        bodies
            .iter()
            .filter(|body| body.kind == baozi::physics::RigidBodyKind::Dynamic
                && body.mass_kg > 0.0)
            .count(),
        4
    );
    assert!(
        scene
            .mesh_instances
            .iter()
            .any(|instance| instance.collision_role.is_visual())
    );
    assert!(
        scene
            .mesh_instances
            .iter()
            .any(|instance| !instance.collision_role.is_visual())
    );
}

#[track_caller]
fn run_if_installed(program: &str, args: &[&str]) {
    let system = Path::new("/usr/bin").join(program);
    let executable = if system.is_file() {
        system.as_os_str()
    } else {
        program.as_ref()
    };
    match Command::new(executable).args(args).output() {
        Ok(output) => assert!(
            output.status.success(),
            "{program} {args:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => (),
        Err(error) => panic!("{program}: {error}"),
    }
}

#[test]
fn hero_robot_arm_4dof_exports_visual_glb_and_simready_usdz() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = recipe(ARM);
    let input = path.to_str().unwrap();

    let glb_dir = dir.join("glb");
    fs::create_dir(&glb_dir).unwrap();
    let glb_report = report(
        &glb_dir,
        &[
            "build", input, "--out", "arm.glb", "--lint", "--render", "arm.png", "--mode",
            "shaded", "--view", "iso", "--size", "160", "--json",
        ],
    );
    let glb = glb_dir.join("arm.glb");
    assert!(glb.is_file());
    let scene = baozi::load_file(&glb).unwrap().scene;
    scene.validate().unwrap();
    assert!(
        scene
            .mesh_instances
            .iter()
            .all(|instance| instance.collision_role.is_visual())
    );
    let triangles: usize = scene
        .mesh_instances
        .iter()
        .map(|instance| {
            scene[instance.mesh]
                .primitives
                .iter()
                .map(|primitive| primitive.face_count())
                .sum::<usize>()
        })
        .sum();
    assert_eq!(
        json!(triangles),
        glb_report["renders"][0]["coverage"]["rendered_triangles"]
    );
    assert!(
        triangles
            < glb_report["lint"]["metrics"]["evaluated_triangles"]
                .as_u64()
                .unwrap() as usize
    );

    let usdz_dir = dir.join("usdz");
    fs::create_dir(&usdz_dir).unwrap();
    report(&usdz_dir, &["build", input, "--out", "arm.usdz", "--json"]);
    let usdz = usdz_dir.join("arm.usdz");
    assert!(usdz.is_file());
    run_if_installed("usdchecker", &[usdz.to_str().unwrap()]);
    run_if_installed("usdcat", &["--loadOnly", usdz.to_str().unwrap()]);
    baozi::load_file(&usdz).unwrap().scene.validate().unwrap();
}

#[track_caller]
fn assert_robot_arm_robotics_export(extension: &str, attribute: &str) {
    let temp = tempfile::tempdir().unwrap();
    let bundle = temp.path();
    let path = recipe(ARM);
    let input = path.to_str().unwrap();
    let name = format!("arm.{extension}");
    let built = report(bundle, &["build", input, "--out", &name, "--json"]);
    let asset = bundle.join(&name);
    assert!(asset.is_file());
    assert_robotics_bundle(bundle, &asset, attribute);
    let lint = report(
        bundle,
        &[
            "lint",
            &name,
            "--kinematic-sweep",
            "--sweep-samples",
            &ARM_SWEEP_SAMPLES.to_string(),
            "--json",
        ],
    );
    assert_eq!(lint["passed"], true, "{name}: {lint}");
    assert_sweep(&lint["kinematic_sweep"], 0.035);
    assert!(built["written_files"].as_array().unwrap().len() >= 11);
}

#[test]
fn hero_robot_arm_4dof_exports_urdf_with_roundtrip_sweep() {
    assert_robot_arm_robotics_export("urdf", "filename");
}

#[test]
fn hero_robot_arm_4dof_exports_mjcf_with_roundtrip_sweep() {
    assert_robot_arm_robotics_export("mjcf", "file");
}
