use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{ImportMode, Importer};

fn baozi(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn convert_rescales_meters_and_authors_the_requested_3mf_unit() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let output = baozi(dir.path(), &["convert", "triangle.obj", "meters.glb"]);
    assert!(output.status.success(), "{output:?}");

    for (unit, scale) in [("mm", 0.001), ("cm", 0.01), ("m", 1.0), ("in", 0.0254)] {
        let name = format!("{unit}.3mf");
        let output = baozi(
            dir.path(),
            &["convert", "meters.glb", &name, "--strict", "--unit", unit],
        );
        assert!(output.status.success(), "{unit}: {output:?}");
        let bytes = fs::read(dir.path().join(&name)).unwrap();
        let report = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes(&name, &bytes)
            .unwrap();
        assert_eq!(report.scene.space.unit_scale_to_meters, Some(scale));
        let positions = &report.scene.meshes[0].primitives[0].positions;
        let extent = positions
            .to_f64_vec()
            .into_iter()
            .flatten()
            .map(f64::abs)
            .fold(0.0, f64::max);
        assert!((extent * scale - 1.0).abs() < 1e-6, "{unit}: {extent}");
    }
}

#[test]
fn convert_refuses_to_write_nonmeter_units_to_gltf() {
    let dir = tempfile::tempdir().unwrap();
    let output = baozi(
        dir.path(),
        &["convert", "missing.obj", "output.glb", "--unit", "cm"],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("glTF and GLB use meters"), "{stderr}");
    assert!(!dir.path().join("output.glb").exists());
}
