#![forbid(unsafe_code)]

use std::fs;
use std::process::Command;

use serde_json::Value;

#[test]
fn render_json_reports_the_rounded_orbit_panel_label() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir.path())
        .args([
            "render",
            "triangle.obj",
            "orbit.png",
            "--orbit",
            "35.1249,-20.25",
            "--size",
            "160",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let render = &report["outputs"][0];
    assert_eq!(render["layout"], "single");
    let panel = &render["panels"][0];
    assert_eq!(panel["view"], "orbit");
    assert_eq!(panel["label"], "ORBIT(35.125,-20.25)");
    assert!(panel["covered_pixels"].as_u64().unwrap() > 0);
}
