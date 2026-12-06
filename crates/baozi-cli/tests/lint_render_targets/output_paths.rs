use super::*;

#[test]
fn preview_trailing_directory_markers_agree_in_dry_run_and_render() {
    for marker in ["quad\\", "quad/"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
        fs::write(
            dir.join("box.json"),
            br#"{
                "schema_version": 1,
                "defs": {"body": {"op": "box", "size": [1, 1, 1]}},
                "roots": [{"source": "body"}]
            }"#,
        )
        .unwrap();
        assert_render_path_rejected(dir, marker, "clay", "expected an output filename");

        let dry_run = run(
            dir,
            &[
                "build",
                "box.json",
                "--out",
                "out.glb",
                "--render",
                marker,
                "--mode=clay,normals",
                "--size=32",
                "--dry-run",
                "--json",
            ],
        );
        assert_eq!(dry_run.status.code(), Some(0), "{marker}: {dry_run:?}");
        let plan: Value = serde_json::from_slice(&dry_run.stdout).unwrap();
        assert_eq!(plan["dry_run"], true);
        assert_eq!(plan["written_files"], json!([]));
        assert_eq!(fs::read_dir(dir).unwrap().count(), 2);

        let rendered = render(dir, "in.glb", marker, &["--mode=clay,normals", "--size=32"]);
        assert_eq!(plan["renders"].as_array().unwrap().len(), 2);
        assert_eq!(rendered["outputs"].as_array().unwrap().len(), 2);
        let planned_files = plan["planned_files"].as_array().unwrap();
        assert_eq!(planned_files.len(), 3);
        for (index, mode) in ["clay", "normals"].into_iter().enumerate() {
            let expected = Path::new("quad").join(format!("{mode}.png"));
            assert!(
                planned_files
                    .iter()
                    .any(|file| Path::new(file.as_str().unwrap()) == expected)
            );
            assert_eq!(
                Path::new(plan["renders"][index]["path"].as_str().unwrap()),
                expected
            );
            assert_eq!(
                Path::new(rendered["outputs"][index]["path"].as_str().unwrap()),
                expected
            );
            assert!(
                fs::read(dir.join(expected))
                    .unwrap()
                    .starts_with(b"\x89PNG\r\n\x1a\n")
            );
        }
        assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
    }
}

fn assert_render_path_rejected(dir: &Path, path: &str, modes: &str, reason: &str) {
    let rendered = run(
        dir,
        &[
            "render",
            "in.glb",
            path,
            "--mode",
            modes,
            "--size=32",
            "--json",
        ],
    );
    assert_eq!(rendered.status.code(), Some(1), "{path}: {rendered:?}");
    assert!(rendered.stdout.is_empty(), "{rendered:?}");
    assert!(
        String::from_utf8_lossy(&rendered.stderr).contains(reason),
        "{rendered:?}"
    );
}

#[test]
fn render_rejects_parent_traversal() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    fs::create_dir(dir.join("nested")).unwrap();

    for (path, modes) in [
        ("nested/../escaped/preview.png", "clay"),
        ("nested/../escaped/", "clay,normals"),
        ("nested/..\\", "clay,normals"),
    ] {
        assert_render_path_rejected(dir, path, modes, "parent traversal");
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn render_rejects_symlinked_parents_and_leaves() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    let real = dir.join("real");
    fs::create_dir(&real).unwrap();
    let sentinel = real.join("sentinel");
    fs::write(&sentinel, b"untouched").unwrap();
    symlink(&real, dir.join("redirected")).unwrap();
    symlink(&sentinel, dir.join("leaf.png")).unwrap();
    fs::create_dir(dir.join("partially_linked")).unwrap();
    symlink(&sentinel, dir.join("partially_linked/normals.png")).unwrap();

    for (path, modes) in [
        ("redirected/child/preview.png", "clay"),
        ("redirected/child/", "clay,normals"),
        ("redirected/", "clay,normals"),
        ("redirected\\", "clay,normals"),
        ("leaf.png", "clay"),
        ("partially_linked/", "clay,normals"),
    ] {
        assert_render_path_rejected(dir, path, modes, "symlink");
    }
    assert_eq!(fs::read_dir(&real).unwrap().count(), 1);
    assert_eq!(fs::read(&sentinel).unwrap(), b"untouched");
    assert_eq!(fs::read_link(dir.join("leaf.png")).unwrap(), sentinel);
    assert_eq!(
        fs::read_dir(dir.join("partially_linked")).unwrap().count(),
        1
    );
}

#[cfg(windows)]
#[test]
fn render_rejects_junction_parents() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    let real = dir.join("real");
    fs::create_dir(&real).unwrap();
    let junction = Command::new("cmd.exe")
        .current_dir(dir)
        .args(["/d", "/c", "mklink", "/j", "redirected"])
        .arg(&real)
        .output()
        .unwrap();
    assert!(junction.status.success(), "{junction:?}");

    assert_render_path_rejected(dir, "redirected/child/preview.png", "clay", "reparse point");
    assert_eq!(fs::read_dir(real).unwrap().count(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn render_accepts_the_macos_system_temp_alias() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &cube(1.0, [0.0; 3], false));
    let path = Path::new("/tmp")
        .join(dir.file_name().unwrap())
        .join("nested/preview.png");

    let rendered = render(dir, "in.glb", path.to_str().unwrap(), &["--size=32"]);
    assert_eq!(
        Path::new(rendered["outputs"][0]["path"].as_str().unwrap()),
        path
    );
    assert!(path.is_file());
}
