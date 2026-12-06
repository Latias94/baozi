use super::*;

#[test]
fn convert_simplifies_an_indexed_grid_and_exports_ascii_formats() {
    let dir = tempfile::tempdir().unwrap();
    let mut grid = String::new();
    for y in 0..9 {
        for x in 0..9 {
            writeln!(grid, "v {x} {y} 0").unwrap();
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let i = y * 9 + x + 1;
            writeln!(grid, "f {i} {} {} {}", i + 1, i + 10, i + 9).unwrap();
        }
    }
    fs::write(dir.path().join("grid.obj"), grid).unwrap();

    let out = run(
        dir.path(),
        &[
            "convert",
            "grid.obj",
            "grid.stl",
            "--optimize",
            "--simplify",
            "0.5",
            "--stl-ascii",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(
        fs::read(dir.path().join("grid.stl"))
            .unwrap()
            .starts_with(b"solid")
    );
    let triangles = inspect(dir.path(), "grid.stl")["counts"]["triangles"]
        .as_u64()
        .unwrap();
    assert!((1..128).contains(&triangles), "{triangles}");

    let out = run(
        dir.path(),
        &["convert", "grid.stl", "grid.ply", "--ply-ascii"],
    );
    assert!(out.status.success(), "{out:?}");
    assert!(
        fs::read(dir.path().join("grid.ply"))
            .unwrap()
            .starts_with(b"ply\nformat ascii 1.0")
    );
}

#[test]
fn convert_requires_overwrite_to_replace_a_conflicting_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("mesh.stl");
    fs::write(&input, STL).unwrap();
    let args = [
        "convert",
        "mesh.stl",
        "model.gltf",
        "--gltf-buffer",
        "separate",
    ];
    let output = run(dir.path(), &args);
    assert!(output.status.success(), "{output:?}");
    let buffer = dir.path().join("model.bin");
    let old = fs::read(&buffer).unwrap();

    fs::write(input, STL.replace("vertex 1 0 0", "vertex 2 0 0")).unwrap();
    let output = run(dir.path(), &args);
    failed(&output, "export");
    assert_eq!(fs::read(&buffer).unwrap(), old);
    assert_eq!(inspect(dir.path(), "model.gltf")["bounds"]["max"][0], 1.0);

    let mut args = args.to_vec();
    args.push("--overwrite");
    let output = run(dir.path(), &args);
    assert!(output.status.success(), "{output:?}");
    assert_ne!(fs::read(&buffer).unwrap(), old);
    assert_eq!(inspect(dir.path(), "model.gltf")["bounds"]["max"][0], 2.0);
}
