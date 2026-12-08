#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

const SLIDER: &str = r#"bzi 1
block = box(1m, 1m, 1m)
place {
    source: block, name: base, rigid_body: {kind: static},
    children: [place {
        source: block, name: carriage, translate: [2m, 0.2m, 0.1m],
        rigid_body: {kind: dynamic, mass_kg: 1},
        joint: {name: rail, kind: prismatic, axis: [-1, 0, 0], limits: {lower: 0m, upper: 1.5m}}
    }]
}
"#;

#[track_caller]
fn cli(dir: &Path, args: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .args(["--session", "work", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

const EXEMPT_NEIGHBORS: &[&str] = &[
    "--kinematic-sweep",
    "--sweep-samples",
    "5",
    "--exempt-direct-joint-neighbors",
];

fn install(dir: &Path) -> Value {
    fs::write(dir.join("slider.bzi"), SLIDER).unwrap();
    let receipt = cli(
        dir,
        &[
            &["session", "apply", "slider.bzi", "--init"][..],
            EXEMPT_NEIGHBORS,
        ]
        .concat(),
        0,
    );
    assert_eq!(receipt["committed"], true);
    assert_exempt_neighbors(&receipt);
    receipt
}

#[track_caller]
fn assert_exempt_neighbors(receipt: &Value) {
    let sweep = &receipt["data"]["kinematic_sweep"];
    assert_eq!(sweep["passed"], true);
    assert_eq!(sweep["samples_per_joint"], 5);
    assert_eq!(sweep["pose_evaluations"], 6);
    assert_eq!(sweep["collisions"][0]["is_direct_joint_neighbor"], true);
    assert!(receipt["gate_failures"].as_array().unwrap().is_empty());
}

#[track_caller]
fn assert_sweep_rejected(receipt: &Value) {
    assert_eq!(receipt["data"]["kinematic_sweep"]["passed"], false);
    let gate = receipt["gate_failures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["code"] == "kinematic_sweep.intersecting")
        .expect("confirmed collision must block the command");
    let message = gate["message"].as_str().unwrap();
    for label in ["base", "carriage", "rail="] {
        assert!(message.contains(label), "{message}");
    }
}

#[test]
fn session_commands_gate_failed_sweeps_and_accept_neighbor_exemptions() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let installed = install(dir);

    for command in ["lint", "build"] {
        let automatic = cli(dir, &["session", command], 1);
        assert_eq!(
            automatic["data"]["spatial_summary"]["kinematic_sweep_passed"],
            false
        );
        assert_sweep_rejected(&automatic);
        let options = [
            &["session", command, "--contact-tolerance", "0.00001"][..],
            EXEMPT_NEIGHBORS,
        ]
        .concat();
        assert_exempt_neighbors(&cli(dir, &options, 0));
    }

    let edit = [
        "session",
        "edit",
        "--ops-json",
        r#"[{"op":"set_name","name":"updated"}]"#,
    ];
    for command in [&edit[..], &["session", "apply", "slider.bzi"][..]] {
        let rejected = cli(dir, &[command, &["--kinematic-sweep"]].concat(), 1);
        assert_sweep_rejected(&rejected);
        assert_eq!(rejected["committed"], false);
        assert_eq!(rejected["head"], installed["head"]);
    }
    let committed = cli(dir, &[&edit[..], EXEMPT_NEIGHBORS].concat(), 0);
    assert_eq!(committed["committed"], true);
    assert_exempt_neighbors(&committed);
}

#[test]
fn session_checkout_of_articulated_revision_omits_geometry_and_sweep() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let installed = install(dir);
    let args = [
        "session",
        "checkout",
        "--out",
        "out.bzi",
        "--format",
        "bzi",
        "--template",
    ];
    let path = dir.join("out.bzi");
    let preview = cli(dir, &[&args[..], &["--dry-run"]].concat(), 0);
    assert_eq!(preview["dry_run"], true);
    assert!(preview["materialization"].is_null());
    assert_eq!(
        preview["data"]["planned_artifacts"][0]["filename"],
        "out.bzi"
    );
    assert!(!path.exists());

    let receipt = cli(dir, &args, 0);
    assert_eq!(receipt["head"], installed["head"]);
    assert!(receipt["build_key"].is_null());
    assert!(receipt["data"].get("kinematic_sweep").is_none());
    assert!(receipt["data"].get("spatial_summary").is_none());
    assert_eq!(receipt["artifacts"], json!([]));
    assert_eq!(receipt["materialization"]["status"], "complete");
    assert_eq!(
        receipt["materialization"]["files"],
        json!([{"filename": "out.bzi", "status": "written"}])
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), SLIDER);

    let matched = cli(dir, &args, 0);
    assert_eq!(
        matched["materialization"]["files"][0]["status"],
        "already_matched"
    );
    fs::write(&path, "existing content").unwrap();
    let conflict = cli(dir, &args, 1);
    assert_eq!(conflict["code"], "materialization_conflict");
    assert_eq!(fs::read_to_string(&path).unwrap(), "existing content");
    let replaced = cli(dir, &[&args[..], &["--overwrite"]].concat(), 0);
    assert_eq!(replaced["materialization"]["files"][0]["status"], "written");
    assert_eq!(fs::read_to_string(&path).unwrap(), SLIDER);

    let protected = cli(
        dir,
        &[
            "session",
            "checkout",
            "--out",
            "work/out.bzi",
            "--format",
            "bzi",
        ],
        1,
    );
    assert_eq!(protected["code"], "path_excluded");
    assert!(!dir.join("work/out.bzi").exists());
}
