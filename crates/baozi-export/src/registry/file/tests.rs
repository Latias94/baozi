use std::{fs, io, sync::mpsc, thread, time::Duration};

use crate::context::SidecarBytes;

use super::{
    CancellationToken, ExportErrorKind, SidecarChange, SidecarPolicy, persist_sibling,
    publish_files,
};

#[cfg(unix)]
#[test]
fn the_sidecar_readers_reject_symlinks_at_open_time() {
    use std::os::unix::fs::symlink;

    use super::{backup_sidecar, sidecar_matches};

    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("target.bin");
    let sidecar = folder.path().join("sidecar.bin");
    fs::write(&target, b"original").unwrap();
    symlink(&target, &sidecar).unwrap();

    let checkpoint = || Ok(());
    assert!(sidecar_matches(&sidecar, "sidecar.bin", b"original", &checkpoint).is_err());
    assert!(backup_sidecar(folder.path(), &sidecar, "sidecar.bin", &checkpoint).is_err());
    assert_eq!(folder.path().read_dir().unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn overwrites_an_unreadable_sidecar_when_its_size_differs() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sidecar.bin");
    fs::write(&path, b"original").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o0)).unwrap();

    assert!(matches!(
        persist_sibling(
            folder.path(),
            "sidecar.bin",
            b"new",
            SidecarPolicy::Overwrite,
            &|| Ok(()),
        )
        .unwrap(),
        Some(SidecarChange::Replaced(_))
    ));
    assert_eq!(fs::read(path).unwrap(), b"new");
    assert_eq!(folder.path().read_dir().unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn readonly_backup_cleanup_keeps_the_original_readonly() {
    use super::backup_sidecar;

    let folder = tempfile::tempdir().unwrap();
    let original = folder.path().join("sidecar.bin");
    fs::write(&original, b"original").unwrap();
    let original_permissions = fs::metadata(&original).unwrap().permissions();
    let mut permissions = original_permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&original, permissions).unwrap();

    let backup = backup_sidecar(folder.path(), &original, "sidecar.bin", &|| Ok(())).unwrap();
    drop(backup);
    let readonly = fs::metadata(&original).unwrap().permissions().readonly();
    fs::set_permissions(&original, original_permissions).unwrap();
    assert!(readonly);
    assert_eq!(folder.path().read_dir().unwrap().count(), 1);
}

#[cfg(windows)]
#[test]
fn rollback_restores_the_original_file_and_its_alternate_stream() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sidecar.bin");
    let stream = folder.path().join("sidecar.bin:retained");
    fs::write(&path, b"original").unwrap();
    if let Err(error) = fs::write(&stream, b"alternate stream") {
        // The test directory can be on a filesystem without named streams.
        if matches!(error.raw_os_error(), Some(1 | 50 | 87 | 123)) {
            return;
        }
        panic!("could not create alternate stream: {error}");
    }

    let error = publish_files(
        folder.path(),
        &[("sidecar.bin".into(), SidecarBytes::Owned(b"new".to_vec()))],
        &CancellationToken::new(),
        |name, bytes, checkpoint| {
            persist_sibling(
                folder.path(),
                name,
                bytes,
                SidecarPolicy::Overwrite,
                checkpoint,
            )
        },
        || {
            assert_eq!(fs::read(&path).unwrap(), b"new");
            Err(io::Error::other("primary commit failed").into())
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("primary commit failed"));
    assert_eq!(fs::read(path).unwrap(), b"original");
    assert_eq!(fs::read(stream).unwrap(), b"alternate stream");
    assert_eq!(folder.path().read_dir().unwrap().count(), 1);
}

#[test]
fn cancellation_after_reusing_sidecar_preserves_existing_files() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let primary = directory.join("model.gltf");
    let sidecar = directory.join("shared.bin");
    fs::write(&primary, b"old primary").unwrap();
    fs::write(&sidecar, b"geometry").unwrap();
    let cancellation = CancellationToken::new();

    let error = publish_files(
        directory,
        &[(
            "shared.bin".into(),
            SidecarBytes::Owned(b"geometry".to_vec()),
        )],
        &cancellation,
        |name, bytes, checkpoint| {
            let change =
                persist_sibling(directory, name, bytes, SidecarPolicy::Overwrite, checkpoint)?;
            assert!(change.is_none());
            cancellation.cancel();
            Ok(change)
        },
        || {
            fs::write(&primary, b"new primary")?;
            Ok(())
        },
    )
    .unwrap_err();

    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(fs::read(primary).unwrap(), b"old primary");
    assert_eq!(fs::read(sidecar).unwrap(), b"geometry");
    assert_eq!(directory.read_dir().unwrap().count(), 2);
}

#[test]
fn cancellation_after_replacing_sidecar_reports_the_commit_outcome() {
    for fail_primary in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let existing = directory.join("existing.bin");
        let new = directory.join("new.bin");
        let primary = directory.join("model.gltf");
        fs::write(&existing, b"old sidecar").unwrap();
        fs::write(&primary, b"old primary").unwrap();
        let cancellation = CancellationToken::new();

        let result = publish_files(
            directory,
            &[
                (
                    "existing.bin".into(),
                    SidecarBytes::Owned(b"replacement".to_vec()),
                ),
                (
                    "new.bin".into(),
                    SidecarBytes::Owned(b"new sidecar".to_vec()),
                ),
            ],
            &cancellation,
            |name, bytes, checkpoint| {
                let change =
                    persist_sibling(directory, name, bytes, SidecarPolicy::Overwrite, checkpoint)?;
                if matches!(change, Some(SidecarChange::Replaced(_))) {
                    cancellation.cancel();
                }
                Ok(change)
            },
            || {
                assert_eq!(fs::read(&existing).unwrap(), b"replacement");
                assert_eq!(fs::read(&new).unwrap(), b"new sidecar");
                if fail_primary {
                    return Err(io::Error::other("injected primary commit failure").into());
                }
                fs::write(&primary, b"new primary")?;
                Ok(())
            },
        );

        if fail_primary {
            assert!(matches!(result.unwrap_err().kind(), ExportErrorKind::Io(_)));
            assert_eq!(fs::read(&existing).unwrap(), b"old sidecar");
            assert_eq!(fs::read(&primary).unwrap(), b"old primary");
            assert!(!new.exists());
            assert_eq!(directory.read_dir().unwrap().count(), 2);
        } else {
            result.unwrap();
            assert_eq!(fs::read(&existing).unwrap(), b"replacement");
            assert_eq!(fs::read(&primary).unwrap(), b"new primary");
            assert_eq!(fs::read(&new).unwrap(), b"new sidecar");
            assert_eq!(directory.read_dir().unwrap().count(), 3);
        }
    }
}

#[test]
fn failed_sidecar_restore_retains_the_original() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let sidecar = directory.join("sidecar.bin");
    fs::write(&sidecar, b"original").unwrap();

    let error = publish_files(
        directory,
        &[(
            "sidecar.bin".into(),
            SidecarBytes::Owned(b"replacement".to_vec()),
        )],
        &CancellationToken::new(),
        |name, bytes, checkpoint| {
            persist_sibling(directory, name, bytes, SidecarPolicy::Overwrite, checkpoint)
        },
        || {
            fs::remove_file(&sidecar)?;
            fs::create_dir(&sidecar)?;
            Err(io::Error::other("injected primary commit failure").into())
        },
    )
    .unwrap_err();

    assert!(matches!(error.kind(), ExportErrorKind::Io(_)));
    assert!(sidecar.is_dir());
    let backup = directory
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap())
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".baozi-sidecar-")
        })
        .unwrap();
    assert_eq!(
        fs::read(backup.path().join("sidecar.bin")).unwrap(),
        b"original"
    );
}

#[test]
fn rollback_preserves_sidecar_for_a_competing_export() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let sidecars = &[(
        "shared.bin".into(),
        SidecarBytes::Owned(b"geometry".to_vec()),
    )];
    let persist_sidecar = |name: &str, bytes: &[u8], checkpoint: &dyn Fn() -> _| {
        persist_sibling(
            directory,
            name,
            bytes,
            SidecarPolicy::ReuseIdentical,
            checkpoint,
        )
    };
    thread::scope(|scope| {
        let (published, primary_waiting) = mpsc::channel();
        let (release, allowed_to_fail) = mpsc::channel();
        let failing = scope.spawn(move || {
            publish_files(
                directory,
                sidecars,
                &CancellationToken::new(),
                persist_sidecar,
                || {
                    published.send(()).unwrap();
                    allowed_to_fail.recv().unwrap();
                    Err(io::Error::other("injected primary commit failure").into())
                },
            )
        });
        primary_waiting.recv().unwrap();

        let (starting, contender_ready) = mpsc::channel();
        let (completed, contender_done) = mpsc::channel();
        let successful = scope.spawn(move || {
            starting.send(()).unwrap();
            let result = publish_files(
                directory,
                sidecars,
                &CancellationToken::new(),
                persist_sidecar,
                || {
                    fs::write(directory.join("second.gltf"), b"shared.bin")?;
                    Ok(())
                },
            );
            completed.send(()).unwrap();
            result
        });
        contender_ready.recv().unwrap();
        let completed_during_first_commit = contender_done
            .recv_timeout(Duration::from_millis(200))
            .is_ok();
        release.send(()).unwrap();
        assert!(failing.join().unwrap().is_err());
        successful.join().unwrap().unwrap();
        assert!(!completed_during_first_commit);
        assert_eq!(
            fs::read(directory.join("second.gltf")).unwrap(),
            b"shared.bin"
        );
        assert_eq!(fs::read(directory.join("shared.bin")).unwrap(), b"geometry");
    });
}
