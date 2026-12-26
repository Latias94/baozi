use std::{io::ErrorKind, mem::size_of};

use baozi_core::Scene;
#[cfg(feature = "archive")]
use baozi_import::ZipAssetIo;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, FormatImporter, FormatInfo, FormatRegistry,
    ImportContext, ImportError, ImportErrorKind, ImportLimits, Importer, IoError, MemoryAssetIo,
    SharedByteBudget,
};

fn asset(path: &str) -> AssetPath {
    AssetPath::new(path).unwrap()
}

struct ListingPlugin<F>(F);

impl<F> FormatImporter for ListingPlugin<F>
where
    F: Fn(&mut ImportContext<'_>) -> Result<(), ImportError> + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("list_test", "Directory Listing Test", &["toy"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.0(ctx)?;
        Ok(Scene::default())
    }
}

fn importer(
    check: impl Fn(&mut ImportContext<'_>) -> Result<(), ImportError> + Send + Sync + 'static,
) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(ListingPlugin(check)).unwrap();
    Importer::new(registry)
}

#[test]
fn directory_listing_is_optional() {
    struct PrimaryIo;

    impl AssetIo for PrimaryIo {
        fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
            Ok(AssetHandle::Bytes(b"primary".as_slice().into()))
        }
    }

    assert!(matches!(
        PrimaryIo.list_dir(&asset(".")),
        Err(IoError::Unsupported)
    ));

    let importer =
        importer(|ctx| ctx.list_dir(&asset(".")).map(|_| ())).with_format_id("list_test");
    let unsupported = importer
        .read_asset(&PrimaryIo, &asset("model.toy"))
        .unwrap_err();
    assert!(matches!(unsupported.io_error(), Some(IoError::Unsupported)));
    let absent = importer.read_bytes("model.toy", b"primary").unwrap_err();
    assert!(matches!(absent.io_error(), Some(IoError::NoBackend)));
}

#[test]
fn default_bounded_listing_checks_count_bytes_and_cancellation() {
    struct ListOnlyIo<F>(F);

    impl<F: Fn() -> Result<Vec<AssetPath>, IoError> + Send + Sync> AssetIo for ListOnlyIo<F> {
        fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
            Err(std::io::Error::from(ErrorKind::NotFound).into())
        }

        fn list_dir(&self, _: &AssetPath) -> Result<Vec<AssetPath>, IoError> {
            self.0()
        }
    }

    let token = CancellationToken::new();
    let bytes = ("alpha".len() + "beta".len() + 2 * size_of::<AssetPath>()) as u64;
    let budget = SharedByteBudget::new(bytes);
    let fitting = ListOnlyIo(|| Ok(vec![asset("alpha"), asset("beta")]));
    assert_eq!(
        fitting
            .list_dir_bounded(&asset("."), 2, &budget, &token)
            .unwrap(),
        [asset("alpha"), asset("beta")]
    );
    assert_eq!(budget.used(), bytes);
    assert!(matches!(
        fitting.list_dir_bounded(&asset("."), 2, &budget, &token),
        Err(IoError::LimitExceeded {
            resource: "directory listing bytes",
            ..
        })
    ));
    assert!(matches!(
        fitting.list_dir_bounded(&asset("."), 1, &budget, &token),
        Err(IoError::LimitExceeded {
            resource: "directory entries",
            actual: 2,
            maximum: 1,
        })
    ));

    let cancelling = ListOnlyIo(|| {
        token.cancel();
        Err(IoError::Unsupported)
    });
    assert!(matches!(
        cancelling.list_dir_bounded(&asset("."), 2, &budget, &token),
        Err(IoError::Cancelled)
    ));
    let must_not_call = ListOnlyIo(|| panic!("cancelled listing called the backend"));
    assert!(matches!(
        must_not_call.list_dir_bounded(&asset("."), 2, &budget, &token),
        Err(IoError::Cancelled)
    ));
}

#[test]
fn import_context_checks_results_from_custom_bounded_backends() {
    struct CustomIo {
        cancel_during_listing: bool,
    }

    impl AssetIo for CustomIo {
        fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
            Ok(AssetHandle::Bytes(b"primary".as_slice().into()))
        }

        fn list_dir_bounded(
            &self,
            _: &AssetPath,
            max_entries: usize,
            _: &SharedByteBudget,
            cancellation: &CancellationToken,
        ) -> Result<Vec<AssetPath>, IoError> {
            assert_eq!(max_entries, 1);
            if self.cancel_during_listing {
                cancellation.cancel();
            }
            Ok(vec![asset("alpha"), asset("beta")])
        }
    }

    for cancel_during_listing in [false, true] {
        let cancellation = CancellationToken::new();
        importer(move |ctx| {
            assert!(!ctx.cancellation().is_cancelled());
            let error = ctx.list_dir(&asset(".")).unwrap_err();
            assert_eq!(ctx.cancellation().is_cancelled(), cancel_during_listing);
            if cancel_during_listing {
                assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
            } else {
                assert!(matches!(
                    error.kind(),
                    ImportErrorKind::LimitExceeded {
                        maximum: 1,
                        actual: 2,
                        ..
                    }
                ));
            }
            Err(error)
        })
        .with_cancellation(cancellation.clone())
        .with_limits(ImportLimits::default().with_max_files(1))
        .with_format_id("list_test")
        .read_asset(
            &CustomIo {
                cancel_during_listing,
            },
            &asset("model.toy"),
        )
        .unwrap_err();
        assert_eq!(cancellation.is_cancelled(), cancel_during_listing);
    }
}

#[test]
fn memory_lists_only_distinct_direct_children_in_the_requested_namespace() {
    let mut io = MemoryAssetIo::new();
    assert!(io.list_dir(&asset(".")).unwrap().is_empty());
    for path in [
        "models/z.anim",
        "models/armor/mesh.toy",
        "models/armor/paint.png",
        "models/a.anim",
        "models2/other.anim",
        "readme.txt",
        "https://example.com/models/remote.anim",
        "/absolute/asset.toy",
        "//server/share/foreign.toy",
        "C:drive-relative.toy",
        "C:/drive-absolute.toy",
    ] {
        io.insert(asset(path), b"asset".as_slice());
    }
    assert_eq!(
        io.list_dir(&asset(".")).unwrap(),
        [asset("models"), asset("models2"), asset("readme.txt")]
    );
    let models = asset("models");
    let children = [
        asset("models/a.anim"),
        asset("models/armor"),
        asset("models/z.anim"),
    ];
    assert_eq!(io.list_dir(&models).unwrap(), children);
    assert!(matches!(
        io.list_dir_bounded(
            &models,
            1,
            &SharedByteBudget::new(0),
            &CancellationToken::new()
        ),
        Err(IoError::LimitExceeded {
            resource: "directory listing bytes",
            ..
        })
    ));
    assert_eq!(
        io.list_dir_bounded(
            &models,
            3,
            &SharedByteBudget::new(1024),
            &CancellationToken::new()
        )
        .unwrap(),
        children
    );
    assert!(matches!(
        io.list_dir(&asset("models/a.anim")),
        Err(IoError::Io(error)) if error.kind() == ErrorKind::NotADirectory
    ));
    assert!(matches!(
        io.list_dir(&asset("missing")),
        Err(IoError::Io(error)) if error.kind() == ErrorKind::NotFound
    ));
    assert!(matches!(
        io.list_dir(&asset("https://example.com/models")),
        Err(IoError::UnsupportedPath)
    ));
    assert_eq!(io.list_dir(&asset("/")).unwrap(), [asset("/absolute")]);
    assert_eq!(
        io.list_dir(&asset("C:")).unwrap(),
        [asset("C:drive-relative.toy")]
    );
}

#[test]
fn plugins_can_list_the_primary_directory_at_the_root_or_nested() {
    let importer = importer(|ctx| {
        let source = ctx.source_path();
        let siblings = ctx.list_dir(&source.parent_dir())?;
        assert_eq!(
            siblings,
            [source.clone(), source.resolve_from_file("preview.png")?]
        );
        Ok(())
    });
    for (model, preview) in [
        ("model.toy", "preview.png"),
        ("models/model.toy", "models/preview.png"),
    ] {
        let model = asset(model);
        let mut io = MemoryAssetIo::new();
        io.insert(model.clone(), b"primary".as_slice());
        io.insert(asset(preview), b"preview".as_slice());
        importer.read_asset(&io, &model).unwrap();
    }
}

#[test]
fn memory_listing_charges_retained_paths_to_the_import_budget() {
    let primary = asset("model.toy");
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), b"x".as_slice());
    let path = asset(&format!("parts/{}", "a".repeat(128 * 1024)));
    let listing_bytes = (size_of::<AssetPath>() + path.as_str().len()) as u64;
    io.insert(path.clone(), b"".as_slice());

    for available in [0, listing_bytes - 1, listing_bytes] {
        let expected_path = path.clone();
        importer(move |ctx| {
            let dir = asset("parts");
            let retained = if available == listing_bytes {
                let listing = ctx.list_dir(&dir)?;
                assert!(listing.as_slice() == std::slice::from_ref(&expected_path));
                Some(listing)
            } else {
                None
            };
            assert!(matches!(
                ctx.list_dir(&dir),
                Err(error) if matches!(error.kind(), ImportErrorKind::LimitExceeded {
                    resource: "directory listing bytes",
                    ..
                })
            ));
            assert_eq!(
                ctx.budget().used(),
                1 + if retained.is_some() { listing_bytes } else { 0 }
            );
            Ok(())
        })
        .with_limits(ImportLimits::default().with_max_total_bytes(1 + available))
        .with_format_id("list_test")
        .read_asset(&io, &primary)
        .unwrap();
    }
}

#[cfg(feature = "archive")]
fn zip_listing_fixture() -> Vec<u8> {
    use std::io::Write;

    use rawzip::{CompressionMethod, ZipArchiveWriter};

    let mut zip = ZipArchiveWriter::new(Vec::new());
    zip.new_dir("bundle/empty/").create().unwrap();
    for (path, bytes) in [
        ("bundle/model.toy", b"primary".as_slice()),
        ("bundle/animations/z.anim", b"z".as_slice()),
        ("bundle/animations/a.anim", b"a".as_slice()),
        ("bundle2/readme.txt", b"other".as_slice()),
    ] {
        let (mut entry, config) = zip
            .new_file(path)
            .compression_method(CompressionMethod::STORE)
            .start()
            .unwrap();
        let mut written = config.wrap(&mut entry);
        written.write_all(bytes).unwrap();
        let (_, descriptor) = written.finish().unwrap();
        entry.finish(descriptor).unwrap();
    }
    zip.finish().unwrap()
}

#[cfg(feature = "archive")]
#[test]
fn external_importer_lists_and_reads_zip_siblings_through_context() {
    let cancellation = CancellationToken::new();
    let archive = ZipAssetIo::from_bytes_with_cancellation(
        zip_listing_fixture().into(),
        &ImportLimits::default(),
        cancellation.clone(),
    )
    .unwrap();
    assert_eq!(
        archive.list_dir(&asset(".")).unwrap(),
        [asset("bundle"), asset("bundle2")]
    );
    assert_eq!(
        archive.list_dir(&asset("bundle")).unwrap(),
        [
            asset("bundle/animations"),
            asset("bundle/empty"),
            asset("bundle/model.toy")
        ]
    );
    assert!(archive.list_dir(&asset("bundle/empty")).unwrap().is_empty());
    assert!(matches!(
        archive.list_dir(&asset("/bundle")),
        Err(IoError::OutsideRoot)
    ));

    let report = importer(|ctx| {
        let limit = ctx.list_dir(&asset("bundle")).unwrap_err();
        assert!(matches!(
            limit.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "directory entries",
                actual: 3,
                maximum: 2,
            }
        ));
        let budget_before = ctx.budget().used();
        let siblings = ctx.list_dir(&asset("bundle/animations"))?;
        assert_eq!(
            siblings,
            [
                asset("bundle/animations/a.anim"),
                asset("bundle/animations/z.anim")
            ]
        );
        let listing_bytes = 2 * ("bundle/animations/a.anim".len() + size_of::<AssetPath>());
        assert_eq!(ctx.budget().used(), budget_before + listing_bytes as u64);
        let origin = ctx.source_path().clone();
        let reference = siblings[0].as_str().strip_prefix("bundle/").unwrap();
        let (path, bytes) = ctx.read_relative(&origin, reference)?;
        assert_eq!(path, siblings[0]);
        assert_eq!(bytes.as_ref(), b"a");
        Ok(())
    })
    .with_limits(ImportLimits::default().with_max_files(2))
    .with_format_id("list_test")
    .read_asset(&archive, &asset("bundle/model.toy"))
    .unwrap();
    assert_eq!(
        report.loaded_assets().cloned().collect::<Vec<_>>(),
        [asset("bundle/model.toy"), asset("bundle/animations/a.anim")]
    );
    cancellation.cancel();
    assert!(matches!(
        archive.list_dir(&asset(".")),
        Err(IoError::Cancelled)
    ));
}

#[cfg(feature = "archive")]
#[test]
fn primary_zip_listing_uses_the_imports_remaining_bytes() {
    let bytes = zip_listing_fixture();
    let budget = SharedByteBudget::new(u64::MAX);
    let archive = ZipAssetIo::with_budget(
        AssetHandle::Bytes(bytes.as_slice().into()),
        &ImportLimits::default(),
        CancellationToken::new(),
        budget.clone(),
    )
    .unwrap();
    let indexed = bytes.len() as u64 + budget.used();
    drop(archive);
    importer(move |ctx| {
        let archive = ctx.open_primary_zip()?;
        let used = ctx.budget().used();
        assert_eq!(used, indexed);
        assert!(matches!(
            archive.list_dir(&asset("bundle")),
            Err(IoError::LimitExceeded {
                resource: "directory listing bytes",
                ..
            })
        ));
        assert_eq!(ctx.budget().used(), used);
        assert!(archive.list_dir(&asset("bundle/empty")).unwrap().is_empty());
        Ok(())
    })
    .with_limits(ImportLimits::default().with_max_total_bytes(indexed))
    .with_format_id("list_test")
    .read_bytes("package.toy", &bytes)
    .unwrap();
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod filesystem {
    use std::{fs, path::PathBuf};

    use baozi_import::{ExternalRefPolicy, FsAssetIo};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("baozi-list-dir-{test}-{}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn directories_are_sorted_and_deny_prevents_discovery() {
        let temp = TempDir::new("basic");
        fs::create_dir_all(temp.0.join("models/empty")).unwrap();
        for path in ["models/z.anim", "models/a.anim", "primary.toy"] {
            fs::write(temp.0.join(path), b"asset").unwrap();
        }
        let io = FsAssetIo::new(&temp.0);
        assert_eq!(
            io.list_dir(&asset(".")).unwrap(),
            [asset("models"), asset("primary.toy")]
        );
        let paths = ["models/a.anim", "models/empty", "models/z.anim"];
        assert_eq!(io.list_dir(&asset("models")).unwrap(), paths.map(asset));
        assert!(io.list_dir(&asset("models/empty")).unwrap().is_empty());
        let directory = asset("models");
        let cancellation = CancellationToken::new();
        assert!(matches!(
            io.list_dir_bounded(&directory, 1, &SharedByteBudget::new(0), &cancellation),
            Err(IoError::LimitExceeded {
                resource: "directory listing bytes",
                ..
            })
        ));
        assert!(matches!(
            io.list_dir_bounded(&directory, 2, &SharedByteBudget::new(1024), &cancellation),
            Err(IoError::LimitExceeded {
                actual: 3,
                maximum: 2,
                ..
            })
        ));
        let bytes = paths
            .iter()
            .map(|path| path.len() + size_of::<AssetPath>())
            .sum::<usize>() as u64;
        let budget = SharedByteBudget::new(bytes - 1);
        assert!(matches!(
            io.list_dir_bounded(&directory, 3, &budget, &cancellation),
            Err(IoError::LimitExceeded { resource: "directory listing bytes", actual, maximum })
                if actual == bytes && maximum == bytes - 1
        ));
        assert_eq!(budget.used(), 0);
        let denied = io.with_policy(ExternalRefPolicy::Deny);
        assert!(matches!(
            denied.list_dir(&asset(".")),
            Err(IoError::ExternalDenied)
        ));
        assert!(denied.open(&asset("primary.toy")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn discovery_confines_links_and_does_not_rewrite_filenames() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new("links");
        let bundle = temp.0.join("bundle");
        let outside = temp.0.join("bundle-outside");
        fs::create_dir_all(bundle.join("dir")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(bundle.join("dir/name"), b"legitimate").unwrap();
        fs::write(bundle.join(r"dir\name"), b"unrepresentable").unwrap();
        fs::write(bundle.join("pack:other"), b"namespace-like").unwrap();
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

            fs::write(
                bundle.join(OsStr::from_bytes(b"non-utf8-\xff")),
                b"unrepresentable",
            )
            .unwrap();
        }
        fs::write(outside.join("private.anim"), b"outside").unwrap();
        symlink(&outside, bundle.join("escape_dir")).unwrap();
        symlink(outside.join("private.anim"), bundle.join("escape_file")).unwrap();
        symlink(bundle.join("dir"), bundle.join("inside_dir")).unwrap();
        symlink(bundle.join("dir/name"), bundle.join("inside_file")).unwrap();
        symlink(bundle.join("missing"), bundle.join("broken")).unwrap();

        for policy in [ExternalRefPolicy::SameRoot, ExternalRefPolicy::Unrestricted] {
            let io = FsAssetIo::new(&bundle).with_policy(policy);
            assert_eq!(
                io.list_dir(&asset(".")).unwrap(),
                [asset("dir"), asset("inside_dir"), asset("inside_file")]
            );
            assert_eq!(
                io.list_dir(&asset("inside_dir")).unwrap(),
                [asset("inside_dir/name")]
            );
            assert!(matches!(
                io.list_dir(&asset("escape_dir")),
                Err(IoError::OutsideRoot)
            ));
        }
    }
}
