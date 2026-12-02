use std::io::Write;
use std::process::{Command, Stdio};

use baozi::{DiagnosticView, Exporter, ImportMode, ImportReport, Importer, Scene};
use serde_json::Value;

#[path = "gltf_roundtrip/morphs.rs"]
mod morphs;
#[path = "gltf_roundtrip/shaders.rs"]
mod shaders;

const UNIT_SCALE: (&str, &str) = ("gltf.unit_scale", "rescaled scene lengths to meters");
const POSITION_PRECISION: (&str, &str) =
    ("gltf.position_precision", "double-precision coordinates");

fn read_fbx(name: &str, bytes: &[u8], mode: ImportMode) -> ImportReport {
    Importer::default()
        .with_mode(mode)
        .read_bytes(name, bytes)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn strict_fbx(name: &str, bytes: &[u8]) -> Scene {
    let report = read_fbx(name, bytes, ImportMode::Strict);
    assert_diagnostics(name, &report.diagnostics, &[]);
    report.scene
}

fn roundtrip_glb(
    name: &str,
    source: &Scene,
    expected_diagnostics: &[(&str, &str)],
) -> (Scene, Vec<u8>) {
    let (bytes, report) = Exporter::default()
        .export_to_bytes(name, source)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_diagnostics(name, &report.diagnostics, expected_diagnostics);
    assert!(report.written_sidecars.is_empty(), "{name}: {report:?}");
    assert!(bytes.starts_with(b"glTF"), "{name}: expected GLB");
    khronos(name, &bytes);

    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, &bytes)
        .unwrap_or_else(|error| panic!("{name}: Strict GLB readback: {error}"));
    assert_diagnostics(name, &report.diagnostics, &[]);
    (report.scene, bytes)
}

fn assert_diagnostics(
    name: &str,
    actual: &[impl DiagnosticView + std::fmt::Debug],
    expected: &[(&str, &str)],
) {
    assert_eq!(actual.len(), expected.len(), "{name}: {actual:#?}");
    for &(code, detail) in expected {
        assert!(
            actual
                .iter()
                .any(|item| item.code() == code && item.message().contains(detail)),
            "{name}: expected {code} mentioning {detail:?}, got {actual:#?}"
        );
    }
}

fn khronos(name: &str, bytes: &[u8]) {
    let Some(module) = std::env::var_os("BAOZI_GLTF_VALIDATOR") else {
        return;
    };
    let script = r#"
        const fs = require('node:fs');
        require(process.argv[1]).validateBytes(new Uint8Array(fs.readFileSync(0)), {uri: process.argv[2]})
          .then(report => process.stdout.write(JSON.stringify(report.issues)))
          .catch(error => { console.error(error); process.exitCode = 1; });
    "#;
    let mut child = Command::new("node")
        .args(["-e", script, "--"])
        .arg(module)
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{name}: start Khronos glTF Validator: {error}"));
    let written = child.stdin.take().unwrap().write_all(bytes);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{name}: Khronos glTF Validator exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    written.unwrap();
    let issues: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(issues["numErrors"], 0, "{name}: {issues:#}");
}
