use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::{Aabb, Importer};

fn convert(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .arg("convert")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn converts_center_ground_and_extent_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 2 4 6\nv 6 4 6\nv 2 6 8\nf 1 2 3\n",
    )
    .unwrap();
    for (flags, bounds) in [
        (&["--center"][..], [[-2.0, -1.0, -1.0], [2.0, 1.0, 1.0]]),
        (
            &["--ground", "--normalize-extent", "2"][..],
            [[-1.0, 0.0, -0.5], [1.0, 1.0, 0.5]],
        ),
        (
            &["--normalize-extent", "2"][..],
            [[1.0, 2.0, 3.0], [3.0, 3.0, 4.0]],
        ),
    ] {
        let args = [
            &["triangle.obj", "normalized.ply", "--overwrite"][..],
            flags,
        ]
        .concat();
        let output = convert(dir.path(), &args);
        assert!(output.status.success(), "{flags:?}: {output:?}");
        let imported = Importer::default()
            .read_file(dir.path().join("normalized.ply"))
            .unwrap();
        assert_eq!(imported.scene.compute_bounds(), Some(Aabb::from(bounds)));
    }

    let output = convert(dir.path(), &["triangle.obj", "triangle.glb"]);
    assert!(output.status.success(), "{output:?}");
    let output = convert(
        dir.path(),
        &[
            "triangle.glb",
            "normalized.glb",
            "--center",
            "--normalize-extent",
            "2",
            "--loss-policy",
            "strict",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let imported = Importer::default()
        .read_file(dir.path().join("normalized.glb"))
        .unwrap();
    assert_eq!(imported.scene.space.unit_scale_to_meters, Some(1.0));
    assert_eq!(
        imported.scene.compute_bounds(),
        Some(Aabb::from([[-1.0, -0.5, -0.5], [1.0, 0.5, 0.5]]))
    );
}

#[test]
fn rejects_conflicting_anchors_and_invalid_extents_before_import() {
    let dir = tempfile::tempdir().unwrap();
    let output = convert(
        dir.path(),
        &["missing.obj", "out.glb", "--center", "--ground"],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
    for value in ["0", "-1", "NaN", "inf"] {
        let flag = format!("--normalize-extent={value}");
        let output = convert(dir.path(), &["missing.obj", "out.glb", &flag]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("expected a finite positive extent"),
            "{stderr}"
        );
    }
    assert!(!dir.path().join("out.glb").exists());
}

#[test]
fn grounds_geometry_without_an_authored_up_axis_for_3mf() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 2 4 6\nv 6 4 6\nv 2 6 8\nf 1 2 3\n",
    )
    .unwrap();
    let output = convert(dir.path(), &["triangle.obj", "normalized.3mf", "--ground"]);
    assert!(output.status.success(), "{output:?}");
    let imported = Importer::default()
        .read_file(dir.path().join("normalized.3mf"))
        .unwrap();
    assert_eq!(
        imported.scene.compute_bounds(),
        Some(Aabb::from([[-2.0, -1.0, 0.0], [2.0, 1.0, 2.0]]))
    );
}
