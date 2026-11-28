#![cfg(all(feature = "fs", not(target_family = "wasm")))]

use std::{
    fs, io,
    io::Write,
    time::{Duration, SystemTime},
};

use baozi_core::Scene;
use baozi_export::{
    CancellationToken, ExportContext, ExportError, ExportErrorKind, ExportFormatInfo,
    ExportOptions, ExportRegistry, Exporter, FormatExporter, SidecarPolicy,
};

struct Bundle(&'static [(&'static str, &'static [u8])]);

impl FormatExporter for Bundle {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo {
            id: "bundle",
            name: "Test bundle",
            extensions: &["bundle"],
        }
    }

    fn export(
        &self,
        _scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        for (name, contents) in self.0 {
            context.write_sidecar(name, contents)?;
        }
        writer.write_all(b"new primary")?;
        Ok(())
    }
}

fn exporter(sidecars: &'static [(&'static str, &'static [u8])]) -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(Bundle(sidecars)).unwrap();
    Exporter::new(registry)
}

#[test]
fn default_rejects_a_conflicting_sidecar_without_changing_existing_files() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let primary = directory.join("model.bundle");
    let sidecar = directory.join("existing.bin");
    fs::write(&primary, b"old primary").unwrap();
    fs::write(&sidecar, b"old").unwrap();

    let error = exporter(&[("new.bin", b"created"), ("existing.bin", b"new")])
        .export_to_file(&primary, &Scene::default())
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        ExportErrorKind::Asset { name, source }
            if name == "existing.bin" && source.kind() == io::ErrorKind::AlreadyExists
    ));
    assert_eq!(fs::read(primary).unwrap(), b"old primary");
    assert_eq!(fs::read(sidecar).unwrap(), b"old");
    assert!(!directory.join("new.bin").exists());
    assert_eq!(directory.read_dir().unwrap().count(), 2);
}

#[test]
fn overwrite_replaces_conflicts_and_reuses_identical_sidecars() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let primary = directory.join("model.bundle");
    let identical = directory.join("identical.bin");
    fs::write(&primary, b"old primary").unwrap();
    fs::write(directory.join("same-size.bin"), b"old").unwrap();
    fs::write(directory.join("different-size.bin"), b"old contents").unwrap();
    fs::write(&identical, b"same").unwrap();
    let old_timestamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&identical)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(old_timestamp))
        .unwrap();
    let modified = fs::metadata(&identical).unwrap().modified().unwrap();

    let report = exporter(&[
        ("same-size.bin", b"new"),
        ("different-size.bin", b"new"),
        ("identical.bin", b"same"),
        ("new.bin", b"created"),
    ])
    .export_to_file_with(
        &primary,
        &Scene::default(),
        &ExportOptions::new().with_option(SidecarPolicy::Overwrite),
    )
    .unwrap();

    assert_eq!(
        report.written_sidecars,
        [
            "same-size.bin",
            "different-size.bin",
            "identical.bin",
            "new.bin"
        ]
    );
    assert_eq!(fs::read(primary).unwrap(), b"new primary");
    for name in ["same-size.bin", "different-size.bin"] {
        assert_eq!(fs::read(directory.join(name)).unwrap(), b"new");
    }
    assert_eq!(fs::read(&identical).unwrap(), b"same");
    assert_eq!(
        fs::metadata(identical).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(fs::read(directory.join("new.bin")).unwrap(), b"created");
    assert_eq!(directory.read_dir().unwrap().count(), 5);
}

#[test]
fn overwrite_restores_replaced_sidecars_when_later_publication_fails() {
    for fail_primary in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let primary = directory.join("model.bundle");
        let last = directory.join("last.bin");
        fs::write(directory.join("first.bin"), b"old first").unwrap();
        fs::write(directory.join("second.bin"), b"old second").unwrap();
        let mut exporter = exporter(&[
            ("first.bin", b"replacement"),
            ("new.bin", b"created"),
            ("second.bin", b"replacement"),
            ("last.bin", b"last"),
        ])
        .with_option(SidecarPolicy::Overwrite);
        if fail_primary {
            let blocked = primary.clone();
            exporter = exporter.with_progress(move |event| {
                if event.stage == "publish" {
                    fs::create_dir(&blocked).unwrap();
                }
            });
        } else {
            fs::write(&primary, b"old primary").unwrap();
            fs::create_dir(&last).unwrap();
            fs::write(last.join("marker"), b"existing directory").unwrap();
        }

        let error = exporter
            .export_to_file(&primary, &Scene::default())
            .unwrap_err();

        let failed_name = if fail_primary {
            "model.bundle"
        } else {
            "last.bin"
        };
        assert!(matches!(error.kind(), ExportErrorKind::Asset { name, .. } if name == failed_name));
        assert_eq!(fs::read(directory.join("first.bin")).unwrap(), b"old first");
        assert_eq!(
            fs::read(directory.join("second.bin")).unwrap(),
            b"old second"
        );
        assert!(!directory.join("new.bin").exists());
        if fail_primary {
            assert!(primary.is_dir());
            assert!(!last.exists());
            assert_eq!(directory.read_dir().unwrap().count(), 3);
        } else {
            assert_eq!(fs::read(primary).unwrap(), b"old primary");
            assert_eq!(
                fs::read(last.join("marker")).unwrap(),
                b"existing directory"
            );
            assert_eq!(directory.read_dir().unwrap().count(), 4);
        }
    }
}

#[test]
fn cancellation_before_publication_preserves_conflicting_sidecars() {
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let primary = directory.join("model.bundle");
    let sidecar = directory.join("existing.bin");
    fs::write(&primary, b"old primary").unwrap();
    fs::write(&sidecar, b"old sidecar").unwrap();
    let token = CancellationToken::new();
    let cancel = token.clone();

    let error = exporter(&[("existing.bin", b"replacement"), ("new.bin", b"created")])
        .with_option(SidecarPolicy::Overwrite)
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "publish" {
                cancel.cancel();
            }
        })
        .export_to_file(&primary, &Scene::default())
        .unwrap_err();

    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(fs::read(primary).unwrap(), b"old primary");
    assert_eq!(fs::read(sidecar).unwrap(), b"old sidecar");
    assert_eq!(directory.read_dir().unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn overwrite_rejects_sidecar_symlinks_even_when_the_target_has_identical_bytes() {
    use std::os::unix::fs::symlink;

    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let target = directory.join("target.bin");
    let sidecar = directory.join("linked.bin");
    let primary = directory.join("model.bundle");
    fs::write(&target, b"geometry").unwrap();
    symlink(&target, &sidecar).unwrap();

    let error = exporter(&[("linked.bin", b"geometry")])
        .with_option(SidecarPolicy::Overwrite)
        .export_to_file(&primary, &Scene::default())
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        ExportErrorKind::Asset { name, source }
            if name == "linked.bin" && source.kind() == io::ErrorKind::AlreadyExists
    ));
    assert_eq!(fs::read_link(sidecar).unwrap(), target);
    assert_eq!(fs::read(target).unwrap(), b"geometry");
    assert!(!primary.exists());
    assert_eq!(directory.read_dir().unwrap().count(), 2);
}
