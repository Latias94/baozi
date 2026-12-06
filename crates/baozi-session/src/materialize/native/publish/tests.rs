use baozi_core::SharedBytes;

use super::super::{MaterializeSpec, plan};
use super::*;

#[test]
fn reports_each_target_when_a_destination_changes_after_preflight() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let control = SessionControl {
        export_root: Some(root.clone()),
        ..SessionControl::default()
    };
    let spec = MaterializeSpec {
        output_dir: root.clone(),
        overwrite: true,
    };
    let files = ["staged.bin", "conflicting.bin", "unattempted.bin"]
        .map(|name| (name.to_owned(), SharedBytes::from(&b"wanted"[..])));
    let plan = plan(None, &spec, &files, &[], &control).unwrap();
    fs::write(root.join("conflicting.bin"), b"other writer").unwrap();

    let report = publish(&plan, 5, &control);
    assert_eq!(report.commit_seq, 5);
    assert_eq!(report.status, MaterializationStatus::Failed);
    assert_eq!(report.error.unwrap().kind, Kind::MaterializationConflict);
    assert_eq!(
        report
            .files
            .iter()
            .map(|file| file.status)
            .collect::<Vec<_>>(),
        [Outcome::Skipped, Outcome::Conflict, Outcome::Skipped]
    );
    assert_eq!(
        fs::read(root.join("conflicting.bin")).unwrap(),
        b"other writer"
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn partial_publication_restores_prior_bytes_and_removes_new_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let control = SessionControl {
        export_root: Some(root.clone()),
        ..SessionControl::default()
    };
    let spec = MaterializeSpec {
        output_dir: root.clone(),
        overwrite: true,
    };
    let files = [
        "overwrite.bin",
        "create.bin",
        "conflicting.bin",
        "unattempted.bin",
    ]
    .map(|name| (name.to_owned(), SharedBytes::from(&b"wanted"[..])));
    let overwritten = root.join("overwrite.bin");
    let conflict_path = root.join("conflicting.bin");
    fs::write(&overwritten, b"original").unwrap();
    let plan = plan(None, &spec, &files, &[], &control).unwrap();
    let mut staged = plan
        .targets
        .iter()
        .enumerate()
        .map(|(index, target)| Staged::new(&plan, target, index, &control).unwrap())
        .collect::<Vec<_>>();
    fs::write(&conflict_path, b"other writer").unwrap();

    let mut outcomes = [Outcome::Skipped; 4];
    let error = publish_staged(&mut staged, &mut outcomes, &control).unwrap_err();
    assert_eq!(error.kind, Kind::MaterializationConflict);
    assert_eq!(
        outcomes,
        [
            Outcome::Failed,
            Outcome::Failed,
            Outcome::Conflict,
            Outcome::Skipped
        ]
    );
    drop(staged);
    assert_eq!(fs::read(overwritten).unwrap(), b"original");
    assert_eq!(fs::read(conflict_path).unwrap(), b"other writer");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
}

#[test]
fn cancellation_during_publication_preserves_another_writers_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let control = SessionControl {
        export_root: Some(root.clone()),
        ..SessionControl::default()
    };
    let spec = MaterializeSpec {
        output_dir: root.clone(),
        overwrite: true,
    };
    let files = [("final.bin".to_owned(), SharedBytes::from(&b"wanted"[..]))];
    let path = root.join("final.bin");
    fs::write(&path, b"original").unwrap();
    let plan = plan(None, &spec, &files, &[], &control).unwrap();
    let mut staged = [Staged::new(&plan, &plan.targets[0], 0, &control).unwrap()];
    staged[0].install().unwrap();

    let newer = root.join("other-tmp.bin");
    fs::write(&newer, b"newer writer").unwrap();
    fs::rename(newer, &path).unwrap();
    control.cancellation.cancel();
    let mut outcomes = [Outcome::Written];
    let error = publish_staged(&mut staged, &mut outcomes, &control).unwrap_err();
    assert_eq!(error.kind, Kind::MaterializationConflict);
    assert_eq!(outcomes, [Outcome::Conflict]);
    drop(staged);
    assert_eq!(fs::read(path).unwrap(), b"newer writer");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}
