use std::{fs, process::Command};

#[test]
fn validate_strict_rejects_shear_but_lenient_reports_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shear.gltf");
    fs::write(
        &path,
        br#"{"asset":{"version":"2.0"},"scenes":[{"nodes":[0]}],"nodes":[{"matrix":[1,0,0,0,0.5,1,0,0,0,0,1,0,0,0,0,1]}]}"#,
    )
    .unwrap();
    let validate = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_baozi"));
        command.current_dir(dir.path()).arg("validate").arg(&path);
        command
    };
    let strict = validate().arg("--strict").output().unwrap();
    assert_eq!(strict.status.code(), Some(1), "{strict:?}");
    assert!(String::from_utf8_lossy(&strict.stderr).contains("not decomposable to TRS"));

    let lenient = validate().output().unwrap();
    assert!(lenient.status.success(), "{lenient:?}");
    assert!(String::from_utf8_lossy(&lenient.stderr).contains("gltf-node-matrix-non-trs"));
}
