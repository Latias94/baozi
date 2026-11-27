use std::path::{Path, PathBuf};

use baozi::export::{ExportMode, Exporter};
use baozi::{ImportMode, Importer, Pipeline, Scene, SceneSpace};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .with_file_name("assets")
        .join("fixtures")
}

pub fn khronos_fixture(name: &str) -> PathBuf {
    let (format, extension) = if name == "SimpleInstancing" {
        ("glTF-Binary", "glb")
    } else {
        ("glTF", "gltf")
    };
    fixtures()
        .join("upstream/Models")
        .join(name)
        .join(format)
        .join(format!("{name}.{extension}"))
}

pub fn import_khronos(name: &str) -> Scene {
    let mode = if name == "SimpleSkin" {
        ImportMode::Lenient
    } else {
        ImportMode::Strict
    };
    import(&khronos_fixture(name), mode)
}

pub fn import(path: &Path, mode: ImportMode) -> Scene {
    Importer::default()
        .with_mode(mode)
        .read_file(path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .scene
}

pub fn roundtrip(source: &Scene, mode: ExportMode, asset: &str) -> Scene {
    let (bytes, report) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes("roundtrip.glb", source)
        .unwrap_or_else(|error| panic!("{asset}: GLB export: {error}"));
    if mode == ExportMode::Strict {
        assert!(
            report.diagnostics.is_empty(),
            "{asset}: strict export diagnostics: {:?}",
            report.diagnostics
        );
    }
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("roundtrip.glb", &bytes)
        .unwrap_or_else(|error| panic!("{asset}: GLB readback: {error}"));
    assert!(
        report.diagnostics.is_empty(),
        "{asset}: strict readback diagnostics: {:?}",
        report.diagnostics
    );
    let output = report.scene;
    output.validate().unwrap();
    assert_eq!(
        output.mesh_instances.len(),
        source.mesh_instances.len(),
        "{asset}"
    );
    assert_eq!(output.skins.len(), source.skins.len(), "{asset}");
    assert_eq!(output.animations.len(), source.animations.len(), "{asset}");
    assert_eq!(
        output.material_variants, source.material_variants,
        "{asset}"
    );
    assert_eq!(output.cameras, source.cameras, "{asset}");
    assert_eq!(output.lights, source.lights, "{asset}");
    let mut canonical = source.clone();
    Pipeline::new()
        .with_target_space(SceneSpace::GLTF)
        .run(&mut canonical)
        .unwrap();
    let expected = canonical.compute_bounds();
    let actual = output.compute_bounds();
    if let (Some(expected), Some(actual)) = (expected, actual) {
        near(expected.min.to_array(), actual.min.to_array());
        near(expected.max.to_array(), actual.max.to_array());
    } else {
        assert_eq!(expected, actual, "{asset}: bounds");
    }
    output
}

pub fn near(expected: [f32; 3], actual: [f32; 3]) {
    for (expected, actual) in expected.into_iter().zip(actual) {
        let tolerance = 1.0e-6 * expected.abs().max(actual.abs()).max(1.0);
        assert!(
            (expected - actual).abs() <= tolerance,
            "{expected} differs from {actual}"
        );
    }
}
