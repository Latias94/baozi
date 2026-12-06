use super::*;

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn respects_the_host_grant_and_protects_paths_under_the_selected_subdirectory() {
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let grant = root.join("grant");
    let selected = grant.join("selected");
    fs::create_dir_all(&selected).unwrap();
    let primary = selected.join("main.mesh");
    fs::write(&primary, b"native").unwrap();
    let recipe = unplaced_part();
    let mut fixture = Fixture::default();
    let host = Host(basic_import);
    let mut ingest = AssetIngest {
        asset_root: Some(selected.clone()),
        ..AssetIngest::default()
    };
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );

    fixture.control.asset_root = Some(grant);
    ingest.asset_root = Some(root);
    assert_eq!(
        fixture
            .prepare(&recipe, None, Some(&ingest), &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );

    ingest.asset_root = Some(selected);
    let captured = fixture
        .prepare(&recipe, None, Some(&ingest), &host)
        .unwrap();
    assert!(!captured.input_protection.is_empty());
    assert_eq!(
        captured.lock.authorized_root_paths().collect::<Vec<_>>(),
        [PathBuf::from("selected").join("main.mesh")]
    );
    fs::remove_file(primary).unwrap();
    fixture.control.asset_root = None;
    fixture.control.read_only = true;
    let replay = fixture
        .prepare(&recipe, Some(&captured.lock), None, &host)
        .unwrap();
    assert_eq!(replay.lock, captured.lock);
    assert!(replay.input_protection.is_empty());
}

#[cfg(all(feature = "fs", unix))]
#[test]
fn refuses_native_symlinks_even_if_the_importer_ignores_the_error() {
    use std::fs;
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    fs::write(root.join("main.mesh"), b"asset").unwrap();
    symlink("main.mesh", root.join("linked.mesh")).unwrap();
    let fixture = Fixture {
        control: SessionControl {
            asset_root: Some(root),
            ..SessionControl::default()
        },
        ..Fixture::default()
    };
    let host = Host(|io, path, options| {
        assert!(!io.exists(&AssetPath::new("linked.mesh").unwrap()));
        basic_import(io, path, options)
    });
    assert_eq!(
        fixture
            .prepare(&unplaced_part(), None, None, &host)
            .err()
            .unwrap()
            .kind,
        Kind::PathExcluded
    );
}
