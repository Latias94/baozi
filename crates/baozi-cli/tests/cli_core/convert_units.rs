use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{ImportMode, Importer, Scene};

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

#[test]
fn gpu_preset_conditions_geometry_before_glb_and_usdz_export() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 1 0 2\nv 3 0 2\nv 1 2 2\nvn 0 0 1\nf 1//1 2//1 3//1\n",
    )
    .unwrap();

    for (filename, magic) in [("gpu.glb", b"glTF"), ("gpu.usdz", b"PK\x03\x04")] {
        let output = baozi(
            dir.path(),
            &[
                "convert",
                "triangle.obj",
                filename,
                "--preset",
                "gpu",
                "--progress",
            ],
        );
        assert!(output.status.success(), "{filename}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let export = stderr.find("progress: export ").expect(&stderr);
        for pass in [
            "narrow_positions_to_f32",
            "convert_materials_to_metallic_roughness",
        ] {
            let step = format!("progress: postprocess {pass} ");
            assert!(stderr.find(&step).is_some_and(|offset| offset < export));
        }
        let path = dir.path().join(filename);
        assert!(fs::read(&path).unwrap().starts_with(magic));
        let report = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_file(path)
            .unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.face_count(), 1);
        let (points, normals) = world_geometry(&report.scene);
        assert_eq!(points, [[1.0, 0.0, 2.0], [1.0, 2.0, 2.0], [3.0, 0.0, 2.0]]);
        assert!(!normals.is_empty());
        assert!(normals.iter().all(|&normal| normal == [0.0, 0.0, 1.0]));
    }

    let output = baozi(
        dir.path(),
        &[
            "convert",
            "triangle.obj",
            "gpu.3mf",
            "--preset",
            "gpu",
            "--unit",
            "cm",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.path().join("gpu.3mf"))
        .unwrap();
    assert_eq!(report.scene.space.unit_scale_to_meters, Some(0.01));
    assert_eq!(
        world_geometry(&report.scene).0,
        [[1.0, 0.0, 2.0], [1.0, 2.0, 2.0], [3.0, 0.0, 2.0]],
    );

    let rejected = baozi(
        dir.path(),
        &[
            "convert",
            "triangle.obj",
            "conflict.glb",
            "--preset",
            "gpu",
            "--space",
            "unity",
        ],
    );
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("Omit --space or use --space gltf"),
        "{stderr}"
    );
    assert!(!dir.path().join("conflict.glb").exists());
}

fn world_geometry(scene: &Scene) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let worlds = scene.compute_world_transforms();
    let mut placements = scene.placements(&worlds);
    let placement = placements.next().unwrap();
    assert!(placements.next().is_none());
    let primitive = &scene[placement.mesh].primitives[0];
    let mut points = primitive
        .positions
        .to_f64_vec()
        .into_iter()
        .map(|point| placement.transform.transform_point3_f64(point))
        .collect::<Vec<_>>();
    points.sort_by(|left, right| left.partial_cmp(right).unwrap());
    let normals = primitive
        .normals
        .iter()
        .flat_map(|normals| &normals.values)
        .map(|normal| {
            placement
                .transform
                .transform_normal_f64(normal.map(f64::from))
                .unwrap()
        })
        .collect();
    (points, normals)
}
