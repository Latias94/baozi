use std::fs;

use crate::{MaterializationStatus, MaterializedFileOutcome as Outcome};

use super::*;

fn fixture() -> (tempfile::TempDir, MaterializeSpec, SessionControl) {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let spec = MaterializeSpec {
        output_dir: root.join("out"),
        overwrite: false,
        target_filenames: Default::default(),
    };
    let control = SessionControl {
        export_root: Some(root),
        ..SessionControl::default()
    };
    (temp, spec, control)
}

fn batch(files: &[(&str, &[u8])]) -> Vec<(String, SharedBytes)> {
    files
        .iter()
        .map(|(name, bytes)| ((*name).into(), (*bytes).into()))
        .collect()
}

#[test]
fn requires_a_writable_call_and_an_authorized_export_root() {
    let (_temp, spec, control) = fixture();
    let files = batch(&[("asset.bin", b"requested bytes")]);
    let denied = SessionControl::default();
    assert_eq!(
        materialize(None, &spec, &files, &[], 1, &denied)
            .unwrap_err()
            .kind,
        Kind::PathExcluded
    );
    let read_only = SessionControl {
        read_only: true,
        ..control
    };
    assert_eq!(
        materialize(None, &spec, &files, &[], 1, &read_only)
            .unwrap_err()
            .kind,
        Kind::ReadOnly
    );
    assert!(!spec.output_dir.exists());
}

#[test]
fn preflight_rejects_a_late_conflict_without_writing_earlier_targets() {
    let (_temp, spec, control) = fixture();
    fs::create_dir(&spec.output_dir).unwrap();
    let later = spec.output_dir.join("later.bin");
    fs::write(&later, b"existing").unwrap();
    let files = batch(&[
        ("nested/first.bin", b"sidecar"),
        ("later.bin", b"different"),
    ]);
    assert_eq!(
        materialize(None, &spec, &files, &[], 9, &control)
            .unwrap_err()
            .kind,
        Kind::MaterializationConflict
    );
    assert!(!spec.output_dir.join("nested").exists());
    assert_eq!(fs::read(&later).unwrap(), b"existing");

    let files = batch(&[("nested", b"file"), ("nested/child.bin", b"child")]);
    assert_eq!(
        preflight_materialization(None, &spec, &files, &[], &control)
            .unwrap_err()
            .kind,
        Kind::MaterializationConflict
    );
    let duplicates = batch(&[("first.bin", b"a"), ("first.bin", b"b")]);
    assert_eq!(
        preflight_materialization(None, &spec, &duplicates, &[], &control)
            .unwrap_err()
            .kind,
        Kind::MaterializationConflict
    );
    let traversal = batch(&[("nested/../first.bin", b"file")]);
    assert_eq!(
        preflight_materialization(None, &spec, &traversal, &[], &control)
            .unwrap_err()
            .kind,
        Kind::PathExcluded
    );
}

#[test]
fn writes_changed_files_and_recognizes_matching_content() {
    let (_temp, mut spec, control) = fixture();
    let files = batch(&[("nested/first.bin", b"sidecar"), ("later.bin", b"main")]);
    let report = materialize(None, &spec, &files, &[], 4, &control).unwrap();
    assert_eq!(report.commit_seq, 4);
    assert_eq!(report.status, MaterializationStatus::Complete);
    assert!(report.error.is_none());
    assert_eq!(report.files[0].filename, "nested/first.bin");
    assert!(
        report
            .files
            .iter()
            .all(|file| file.status == Outcome::Written)
    );
    assert_eq!(
        fs::read(spec.output_dir.join("nested/first.bin")).unwrap(),
        b"sidecar"
    );

    let repeated = materialize(None, &spec, &files, &[], 4, &control).unwrap();
    assert!(
        repeated
            .files
            .iter()
            .all(|file| file.status == Outcome::AlreadyMatched)
    );
    spec.overwrite = true;
    let changed = batch(&[("nested/first.bin", b"sidecar"), ("later.bin", b"edited")]);
    let report = materialize(None, &spec, &changed, &[], 5, &control).unwrap();
    assert_eq!(report.files[0].status, Outcome::AlreadyMatched);
    assert_eq!(report.files[1].status, Outcome::Written);
    assert_eq!(
        fs::read(spec.output_dir.join("later.bin")).unwrap(),
        b"edited"
    );
}

#[test]
fn always_excludes_session_paths_and_protected_input_hard_links() {
    let (_temp, mut spec, mut control) = fixture();
    let root = control.export_root.as_ref().unwrap();
    let session = root.join("session");
    fs::create_dir(&session).unwrap();
    fs::write(session.join("HEAD"), b"session state").unwrap();
    fs::create_dir(&spec.output_dir).unwrap();
    let input = root.join("recipe.json");
    fs::write(&input, b"recipe").unwrap();
    control.input_paths.push(input.clone());
    fs::hard_link(&input, spec.output_dir.join("input-link.bin")).unwrap();
    let session_link = spec.output_dir.join("session-link.bin");
    fs::hard_link(session.join("HEAD"), &session_link).unwrap();

    assert_eq!(
        exclude_session_path(&session, &session_link)
            .unwrap_err()
            .kind,
        Kind::PathExcluded
    );
    assert_eq!(
        exclude_session_path(&session, &session.join("child/new.bin"))
            .unwrap_err()
            .kind,
        Kind::PathExcluded
    );
    spec.overwrite = true;
    for name in ["session-link.bin", "input-link.bin", "missing.png"] {
        let files = batch(&[(name, b"output")]);
        let missing_input = spec.output_dir.join("missing.png");
        assert_eq!(
            preflight_materialization(Some(&session), &spec, &files, &[missing_input], &control)
                .unwrap_err()
                .kind,
            Kind::PathExcluded
        );
    }
    spec.output_dir = session.join("subdir");
    assert_eq!(
        preflight_materialization(
            Some(&session),
            &spec,
            &batch(&[("file.bin", b"x")]),
            &[],
            &control
        )
        .unwrap_err()
        .kind,
        Kind::PathExcluded
    );
    assert_eq!(fs::read(&input).unwrap(), b"recipe");
    assert_eq!(fs::read(session.join("HEAD")).unwrap(), b"session state");
}

#[cfg(unix)]
#[test]
fn excludes_symlinks_into_or_through_session_directory() {
    use std::os::unix::fs::symlink;

    let (_temp, spec, control) = fixture();
    let root = control.export_root.as_ref().unwrap();
    let session = root.join("session");
    fs::create_dir(&session).unwrap();
    fs::create_dir(&spec.output_dir).unwrap();
    symlink(&session, spec.output_dir.join("session-alias")).unwrap();
    symlink(&spec.output_dir, session.join("redirect")).unwrap();
    let alias = spec.output_dir.join("session-alias");
    for path in [
        alias.join("new.bin"),
        alias.join("redirect/new.bin"),
        session.join("redirect/new.bin"),
    ] {
        assert_eq!(
            exclude_session_path(&session, &path).unwrap_err().kind,
            Kind::PathExcluded
        );
    }
    let files = batch(&[("session-alias/new.bin", b"output")]);
    assert_eq!(
        preflight_materialization(Some(&session), &spec, &files, &[], &control)
            .unwrap_err()
            .kind,
        Kind::PathExcluded
    );
}

#[test]
fn session_lock_serializes_materialization_and_honors_the_timeout() {
    let (_temp, spec, mut control) = fixture();
    let session = control.export_root.as_ref().unwrap().join("session");
    fs::create_dir(&session).unwrap();
    let held = acquire_lock(&session, &control).unwrap();
    control.lock_timeout = Duration::ZERO;
    let files = batch(&[("asset.bin", b"data")]);
    assert_eq!(
        materialize(Some(&session), &spec, &files, &[], 7, &control)
            .unwrap_err()
            .kind,
        Kind::LockTimeout
    );
    assert!(!spec.output_dir.exists());
    drop(held);
    assert_eq!(
        materialize(Some(&session), &spec, &files, &[], 7, &control)
            .unwrap()
            .status,
        MaterializationStatus::Complete
    );
    assert!(session.join("MATERIALIZE.lock").is_file());
}

#[test]
fn distinct_sessions_share_the_destination_directory_lock() {
    let (_temp, spec, mut control) = fixture();
    fs::create_dir(&spec.output_dir).unwrap();
    let root = control.export_root.as_ref().unwrap().clone();
    let other_session = root.join("other-session");
    fs::create_dir(&other_session).unwrap();
    let files = batch(&[("target.bin", b"data")]);
    let plan = plan(None, &spec, &files, &[], &control).unwrap();
    let held = locks::lock_directory(&plan.guard, &spec.output_dir, &control).unwrap();
    control.lock_timeout = Duration::ZERO;
    let report = materialize(Some(&other_session), &spec, &files, &[], 1, &control).unwrap();
    assert_eq!(report.status, MaterializationStatus::Failed);
    assert_eq!(report.error.unwrap().kind, Kind::LockTimeout);
    assert!(!spec.output_dir.join("target.bin").exists());
    drop(held);
    assert_eq!(
        materialize(None, &spec, &files, &[], 1, &control)
            .unwrap()
            .status,
        MaterializationStatus::Complete
    );
}

#[cfg(unix)]
#[test]
fn native_roots_reject_redirects_in_ancestors() {
    let (_temp, _, mut control) = fixture();
    let root = control.export_root.as_ref().unwrap().clone();
    let real = root.join("real");
    fs::create_dir_all(real.join("child")).unwrap();
    std::os::unix::fs::symlink(&real, root.join("alias")).unwrap();
    control.export_root = Some(root.join("alias/child"));
    let spec = MaterializeSpec {
        output_dir: control.export_root.clone().unwrap(),
        overwrite: false,
        target_filenames: Default::default(),
    };
    let error = preflight_materialization(
        None,
        &spec,
        &batch(&[("asset.bin", b"data")]),
        &[],
        &control,
    )
    .unwrap_err();
    assert_eq!(error.kind, Kind::PathExcluded);
    assert!(!real.join("child/asset.bin").exists());
}

#[cfg(unix)]
#[test]
fn native_root_recheck_detects_redirect_to_same_directory() {
    let (_temp, _, control) = fixture();
    let parent = control.export_root.unwrap();
    let original = parent.join("original");
    let moved = parent.join("moved");
    fs::create_dir_all(original.join("child")).unwrap();
    let root = NativeRoot::new(&original.join("child")).unwrap();
    fs::rename(&original, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &original).unwrap();
    assert_eq!(root.recheck().unwrap_err().kind, Kind::PathExcluded);
}
