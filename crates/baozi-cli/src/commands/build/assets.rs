//! Confine external imports to a single root and fingerprint the files they observed.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Read, SeekFrom};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};

use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::import::{SharedByteBudget, io::AssetHandle};
use baozi::model::csg::CsgControl;
use baozi::model::external::{
    ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset, ResolvedImageAsset,
    ResolvedImageSource, image_content_digest,
};
use baozi::model::recipe::compute_build_key;
use baozi::model::{
    ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep, ModelError, ModelErrorKind,
    ModelLedger,
};
use baozi::model_cleanup::condition_external_scene;
use baozi::scene::{Image, ImageData};
use baozi::{
    AssetIo, AssetObservation, AssetPath, CancellationToken, Diagnostic, ExternalRefPolicy,
    FsAssetIo, ImportLimits, IoError, Scene, SharedBytes,
};

use crate::cli::GltfStrictPresetArg;
use crate::commands::{importer, paths::canonical_destination};

pub(in crate::commands) struct Resolver<'a> {
    io: SnapshotIo<'a>,
    pub(super) resolved_inputs: Vec<PathBuf>,
    pub(in crate::commands) diagnostics: Vec<Diagnostic>,
    strict_preset: Option<GltfStrictPresetArg>,
    cancellation: &'a CancellationToken,
    limits: ImportLimits,
}

impl<'a> Resolver<'a> {
    pub(in crate::commands) fn new(
        root: PathBuf,
        recipe: PathBuf,
        strict_preset: Option<GltfStrictPresetArg>,
        cancellation: &'a CancellationToken,
    ) -> io::Result<Self> {
        if !root.is_dir() {
            return Err(io::Error::other(format!(
                "asset root is not a directory: {}",
                root.display()
            )));
        }
        Ok(Self {
            io: SnapshotIo {
                fs: FsAssetIo::new(&root).with_policy(ExternalRefPolicy::SameRoot),
                root,
                refusal: Mutex::default(),
                cache: Mutex::default(),
                ready: Condvar::new(),
                cancellation,
            },
            resolved_inputs: vec![recipe],
            diagnostics: Vec::new(),
            strict_preset,
            cancellation,
            limits: ImportLimits::default(),
        })
    }

    pub(in crate::commands) fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.limits = limits;
        self
    }

    pub(in crate::commands) fn protect_inputs(&mut self, inputs: Vec<PathBuf>) {
        self.resolved_inputs.extend(inputs);
    }

    fn fingerprint(
        &mut self,
        path: &AssetPath,
        status: AssetObservation,
    ) -> Result<String, ModelError> {
        let file = self.io.root.join(path.as_str());
        // Retain the logical path as well as the physical input for alias checks.
        self.resolved_inputs.push(file.clone());
        if let Ok(canonical) = fs::canonicalize(&file) {
            self.resolved_inputs.push(canonical);
        }
        let cache = self.io.cache.get_mut().expect("asset cache mutex");
        match (cache.files.get(path), status) {
            (Some(Some(file)), AssetObservation::Loaded { byte_len, .. })
                if file.bytes.len() as u64 == byte_len =>
            {
                Ok(file.digest.clone())
            }
            (Some(Some(file)), AssetObservation::Failed) => Ok(file.digest.clone()),
            (Some(None), AssetObservation::Missing) => Ok("missing".into()),
            _ => Err(asset_error(
                path,
                "import observation has no matching asset snapshot",
            )),
        }
    }
}

impl ExternalAssetResolver for Resolver<'_> {
    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        reject_parent_segments(&req.logical_ref)
            .map_err(|error| asset_error(&req.logical_ref, error))?;
        let path = AssetPath::new(&req.logical_ref)
            .map_err(|error| asset_error(&req.logical_ref, error))?;
        let budget = ledger.budget();
        let remaining_bytes = (budget.max_memory_bytes - ledger.usage().memory_bytes) as u64;
        let defaults = self.limits;
        let limits = defaults
            .with_max_total_bytes(defaults.max_total_bytes.min(remaining_bytes))
            .with_max_vertices(defaults.max_vertices.min(budget.max_vertices))
            .with_max_indices(
                defaults
                    .max_indices
                    .min(budget.max_triangles.saturating_mul(3)),
            )
            .with_max_nodes(defaults.max_nodes.min(budget.max_nodes))
            .with_max_depth(defaults.max_depth.min(budget.max_depth));
        let cache = self.io.cache.get_mut().expect("asset cache mutex");
        cache.max_file = limits.max_file_bytes;
        cache.remaining = limits.max_total_bytes;
        let result = importer(
            self.strict_preset.is_some(),
            self.strict_preset,
            limits,
            None,
            self.cancellation,
        )
        .read_asset(&self.io, &path);
        if let Some(refusal) = self.io.refusal.get_mut().expect("asset IO mutex").take() {
            return Err(asset_error(&path, refusal));
        }
        let report = result.map_err(|error| asset_error(&path, error))?;
        let cache = self.io.cache.get_mut().expect("asset cache mutex");
        ledger.charge_memory((limits.max_total_bytes - cache.remaining) as usize)?;
        let mut digests = BTreeMap::new();
        for observed in report.observed_assets {
            let digest = self.fingerprint(&observed.path, observed.status)?;
            digests.insert(observed.path.as_str().to_owned(), digest);
        }
        self.diagnostics.extend(report.diagnostics);
        Ok(ResolvedExternalAsset {
            scene: report.scene,
            content_digest: compute_build_key(path.as_str(), &digests, "kitbash dependencies v1"),
            logical_ref: path.as_str().to_owned(),
        })
    }

    fn resolve_image(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        let fail = |error: IoError| match error {
            IoError::Cancelled => ModelError::new(ModelErrorKind::Cancelled, error.to_string()),
            IoError::LimitExceeded { .. } => {
                ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string())
            }
            _ => asset_error(&req.logical_ref, error),
        };
        reject_parent_segments(&req.logical_ref).map_err(fail)?;
        let path = AssetPath::new(&req.logical_ref).map_err(|error| fail(error.into()))?;
        let extension = std::path::Path::new(path.as_str())
            .extension()
            .and_then(|ext| ext.to_str());
        let png = extension.is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
        let svg = extension.is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
        if !png && !svg {
            return Err(asset_error(&path, "expected a local .png or .svg image"));
        }
        let remaining = ledger.budget().max_memory_bytes - ledger.usage().memory_bytes;
        let limits = DecodeLimits::from_import_limits(self.limits);
        let max_input = limits
            .max_input_bytes
            .min(if svg { 4 * 1024 * 1024 } else { usize::MAX });
        let cache = self.io.cache.get_mut().expect("asset cache mutex");
        cache.max_file = max_input as u64;
        cache.remaining = remaining as u64;
        let AssetHandle::Bytes(bytes) = self.io.open(&path).map_err(fail)? else {
            unreachable!("image snapshot always has shared bytes");
        };
        check_snapshot_limit(bytes.len() as u64, max_input as u64).map_err(fail)?;
        let cache = self.io.cache.get_mut().expect("asset cache mutex");
        ledger.charge_memory(remaining - cache.remaining as usize)?;
        self.fingerprint(&path, AssetObservation::loaded(bytes.len() as u64))?;
        let content_digest =
            image_content_digest(&bytes, CsgControl::new(Some(self.cancellation), None))?;
        let overhead = content_digest.len() + path.as_str().len();
        ledger.charge_memory(overhead)?;
        let source = if svg {
            let text = std::str::from_utf8(&bytes).map_err(|error| asset_error(&path, error))?;
            ledger.charge_memory(text.len())?;
            ResolvedImageSource::Svg(text.to_owned())
        } else {
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Err(asset_error(&path, "invalid PNG signature"));
            }
            let image = Image::new(ImageData::Encoded {
                bytes,
                media_type: Some("image/png".into()),
                uri: None,
            });
            let available = ledger.budget().max_memory_bytes - ledger.usage().memory_bytes;
            let limits = limits.with_max_pixel_bytes(limits.max_pixel_bytes.min(available));
            let decoded =
                decode_image_rgba8(&image, limits, self.cancellation).map_err(|error| {
                    use baozi::PostProcessErrorKind as Kind;
                    let kind = match error.kind() {
                        Kind::Cancelled => ModelErrorKind::Cancelled,
                        Kind::LimitExceeded(_) | Kind::Allocation(_) => {
                            ModelErrorKind::BudgetExceeded
                        }
                        _ => ModelErrorKind::ExternalAssetError,
                    };
                    ModelError::new(kind, format!("{path}: {error}"))
                })?;
            ledger.charge_memory(decoded.bytes.len())?;
            ResolvedImageSource::Rgba8 {
                width: decoded.width,
                height: decoded.height,
                pixels: decoded.bytes.into_vec(),
            }
        };
        Ok(ResolvedImageAsset {
            source,
            content_digest,
            logical_ref: path.as_str().to_owned(),
        })
    }

    fn condition_external(
        &self,
        scene: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        condition_external_scene(scene, steps, def_name, logical_ref, ledger, control)
    }
}

fn asset_error(path: impl std::fmt::Display, error: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        ModelErrorKind::ExternalAssetError,
        format!("{path}: {error}"),
    )
}

// Keep the existing framed SHA-256 fingerprint for arbitrary binary assets.
fn digest_bytes(bytes: &[u8], cancellation: &CancellationToken) -> Result<String, IoError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = [0; 16384];
    let empty = BTreeMap::new();
    let mut digest = compute_build_key("", &empty, "kitbash file v1");
    for chunk in bytes.chunks(hex.len() / 2) {
        if cancellation.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        let (pairs, _) = hex.as_chunks_mut::<2>();
        for (byte, pair) in chunk.iter().zip(pairs) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 0x0f)];
        }
        let block = std::str::from_utf8(&hex[..chunk.len() * 2]).expect("hex is ASCII");
        digest = compute_build_key(&digest, &empty, block);
    }
    Ok(digest)
}

struct AssetSnapshot {
    bytes: SharedBytes,
    digest: String,
}

#[derive(Default)]
struct SnapshotCache {
    // A missing dependency also stays missing for the remainder of this build.
    files: HashMap<AssetPath, Option<AssetSnapshot>>,
    loading: std::collections::HashSet<AssetPath>,
    max_file: u64,
    remaining: u64,
}

struct SnapshotIo<'a> {
    fs: FsAssetIo,
    root: PathBuf,
    cache: Mutex<SnapshotCache>,
    ready: Condvar,
    cancellation: &'a CancellationToken,
    // Some importers recover from sidecar errors in lenient mode. A path policy
    // violation must still fail the entire recipe.
    refusal: Mutex<Option<String>>,
}

impl SnapshotIo<'_> {
    fn check_path(&self, path: &AssetPath) -> Result<(), IoError> {
        self.fs.check_resolved_reference(path, path)?;
        let destination = canonical_destination(&self.root.join(path.as_str()))?;
        if !destination.starts_with(&self.root) {
            return Err(IoError::OutsideRoot);
        }
        Ok(())
    }

    fn enforce<T>(&self, path: &str, result: Result<T, IoError>) -> Result<T, IoError> {
        if let Err(
            error @ (IoError::OutsideRoot
            | IoError::UnsupportedPath
            | IoError::ExternalDenied
            | IoError::Path(_)),
        ) = &result
        {
            self.refusal
                .lock()
                .expect("asset IO mutex")
                .get_or_insert_with(|| format!("{path}: {error}"));
        }
        result
    }

    fn check_cancelled(&self) -> Result<(), IoError> {
        if self.cancellation.is_cancelled() {
            return Err(IoError::Cancelled);
        }
        Ok(())
    }

    fn snapshot(
        &self,
        path: &AssetPath,
        reserve: impl FnOnce(u64) -> Result<(), IoError>,
    ) -> Result<AssetSnapshot, IoError> {
        self.check_path(path)?;
        let handle = self.fs.open(path)?;
        let bytes = match handle {
            AssetHandle::Bytes(bytes) => {
                reserve(bytes.len() as u64)?;
                bytes
            }
            AssetHandle::Stream(mut stream) => {
                let len = stream.seek(SeekFrom::End(0))?;
                reserve(len)?;
                stream.rewind()?;
                let len = usize::try_from(len).map_err(io::Error::other)?;
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(len).map_err(io::Error::other)?;
                bytes.resize(len, 0);
                for chunk in bytes.chunks_mut(64 * 1024) {
                    if self.cancellation.is_cancelled() {
                        return Err(IoError::Cancelled);
                    }
                    stream.read_exact(chunk)?;
                }
                if stream.read(&mut [0])? != 0 {
                    return Err(io::Error::other("file grew while capturing asset snapshot").into());
                }
                bytes.into()
            }
            _ => return Err(io::Error::other("unsupported asset handle").into()),
        };
        let digest = digest_bytes(&bytes, self.cancellation)?;
        Ok(AssetSnapshot { bytes, digest })
    }
}

impl AssetIo for SnapshotIo<'_> {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.check_cancelled()?;
        let mut cache = self.cache.lock().expect("asset cache mutex");
        loop {
            self.check_cancelled()?;
            if let Some(file) = cache.files.get(path) {
                return snapshot_handle(file.as_ref());
            }
            if !cache.loading.contains(path) {
                break;
            }
            cache = self
                .ready
                .wait_timeout(cache, std::time::Duration::from_millis(10))
                .expect("asset cache mutex")
                .0;
        }
        let overhead =
            (size_of::<(AssetPath, Option<AssetSnapshot>)>() + path.as_str().len() + 64) as u64;
        check_snapshot_limit(overhead, cache.remaining)?;
        cache.remaining -= overhead;
        cache.loading.insert(path.clone());
        drop(cache);

        let mut charged = overhead;
        let result = self.enforce(
            path.as_str(),
            self.snapshot(path, |length| {
                let mut cache = self.cache.lock().expect("asset cache mutex");
                self.check_cancelled()?;
                check_snapshot_limit(length, cache.max_file.min(cache.remaining))?;
                cache.remaining -= length;
                charged += length;
                Ok(())
            }),
        );
        let mut cache = self.cache.lock().expect("asset cache mutex");
        cache.loading.remove(path);
        self.ready.notify_all();
        let result = self.check_cancelled().and_then(|()| {
            let file = match result {
                Ok(file) => Some(file),
                Err(IoError::Io(error))
                    if error.kind() == io::ErrorKind::NotFound && charged == overhead =>
                {
                    None
                }
                Err(error) => return Err(error),
            };
            cache.files.try_reserve(1).map_err(io::Error::other)?;
            Ok(file)
        });
        let file = result.inspect_err(|_| cache.remaining += charged)?;
        let handle = snapshot_handle(file.as_ref());
        cache.files.insert(path.clone(), file);
        handle
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.enforce(
            reference,
            (|| {
                reject_parent_segments(reference)?;
                let path = self.fs.resolve(origin, reference)?;
                self.check_path(&path)?;
                Ok(path)
            })(),
        )
    }

    fn check_resolved_reference(
        &self,
        origin: &AssetPath,
        path: &AssetPath,
    ) -> Result<(), IoError> {
        self.enforce(
            path.as_str(),
            self.fs
                .check_resolved_reference(origin, path)
                .and_then(|()| self.check_path(path)),
        )
    }

    fn list_dir_bounded(
        &self,
        dir: &AssetPath,
        max_entries: usize,
        budget: &SharedByteBudget,
        cancellation: &CancellationToken,
    ) -> Result<Vec<AssetPath>, IoError> {
        self.enforce(
            dir.as_str(),
            self.check_path(dir).and_then(|()| {
                self.fs
                    .list_dir_bounded(dir, max_entries, budget, cancellation)
            }),
        )
    }
}

fn check_snapshot_limit(actual: u64, maximum: u64) -> Result<(), IoError> {
    if actual > maximum {
        return Err(IoError::LimitExceeded {
            resource: "asset snapshot bytes",
            maximum,
            actual,
        });
    }
    Ok(())
}

fn snapshot_handle(file: Option<&AssetSnapshot>) -> Result<AssetHandle, IoError> {
    file.map(|file| AssetHandle::Bytes(file.bytes.clone()))
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound).into())
}

fn reject_parent_segments(reference: &str) -> Result<(), IoError> {
    if reference
        .split(['/', '\\'])
        .any(|component| component == "..")
    {
        Err(IoError::OutsideRoot)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_resolution_fingerprints_original_bytes_and_denies_traversal() {
        use baozi::model::ModelBudget;
        let fixture = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(fixture.path()).unwrap();
        let png = baozi::image_codec::encode_rgba8_png(1, 1, &[12, 34, 56, 78]).unwrap();
        fs::write(root.join("dot.png"), &png).unwrap();
        let cancellation = CancellationToken::new();
        let mut resolver =
            Resolver::new(root.clone(), root.join("model.bzi"), None, &cancellation).unwrap();
        let resolve = |resolver: &mut Resolver<'_>, reference: &str| {
            resolver.resolve_image(
                &ExternalAssetRequest {
                    logical_ref: reference.into(),
                    declaring_asset: None,
                },
                &mut ModelLedger::new(&ModelBudget::default()),
            )
        };
        let image = resolve(&mut resolver, "./dot.png").unwrap();
        assert_eq!(image.logical_ref, "dot.png");
        assert_eq!(
            image.content_digest,
            image_content_digest(&png, CsgControl::default()).unwrap()
        );
        assert!(
            matches!(image.source, ResolvedImageSource::Rgba8 { width: 1, height: 1, pixels } if pixels == [12, 34, 56, 78])
        );
        assert!(resolve(&mut resolver, "dir/../dot.png").is_err());

        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            let target = outside.path().join("dot.png");
            fs::write(&target, &png).unwrap();
            std::os::unix::fs::symlink(target, root.join("escape.png")).unwrap();
            assert!(
                resolve(&mut resolver, "escape.png")
                    .unwrap_err()
                    .message
                    .contains("root")
            );
        }
    }

    #[test]
    fn fingerprints_and_reopens_the_bytes_imported_before_a_same_length_edit() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let path = AssetPath::new("triangle.obj").unwrap();
        let file = root.join(path.as_str());
        let original = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let edited = b"v 0 0 0\nv 2 0 0\nv 0 1 0\nf 1 2 3\n";
        fs::write(&file, original).unwrap();
        let cancellation = CancellationToken::new();
        let mut resolver = Resolver::new(root, file.clone(), None, &cancellation).unwrap();
        let limits = ImportLimits::default();
        let cache = resolver.io.cache.get_mut().unwrap();
        cache.max_file = original.len() as u64 - 1;
        cache.remaining = 4096;
        assert!(matches!(
            resolver.io.open(&path),
            Err(IoError::LimitExceeded { .. })
        ));
        resolver.io.cache.get_mut().unwrap().max_file = limits.max_file_bytes;
        let report = importer(false, None, limits, None, &cancellation)
            .read_asset(&resolver.io, &path)
            .unwrap();
        let observed = &report.observed_assets[0];
        fs::write(file, edited).unwrap();

        assert_eq!(observed.path, path);
        assert_eq!(
            resolver.fingerprint(&path, observed.status).unwrap(),
            digest_bytes(original, &cancellation).unwrap()
        );
        let AssetHandle::Bytes(bytes) = resolver.io.open(&path).unwrap() else {
            panic!("asset must be backed by shared bytes");
        };
        assert_eq!(bytes.as_ref(), original);
        let cache = resolver.io.cache.get_mut().unwrap();
        assert!(bytes.ptr_eq(&cache.files[&path].as_ref().unwrap().bytes));
    }

    #[test]
    fn concurrent_snapshots_share_one_charge_and_keep_negative_lookups() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let token = CancellationToken::new();
        let mut resolver =
            Resolver::new(root.clone(), root.join("recipe.bzi"), None, &token).unwrap();
        let io = &mut resolver.io;
        let path = AssetPath::new("part.bin").unwrap();
        fs::write(root.join("part.bin"), [1, 2, 3]).unwrap();
        let cache = io.cache.get_mut().unwrap();
        cache.remaining = 4096;
        cache.max_file = 2;
        assert!(matches!(io.open(&path), Err(IoError::LimitExceeded { .. })));
        let cache = io.cache.get_mut().unwrap();
        assert_eq!(cache.remaining, 4096);
        cache.max_file = 3;
        let read = || match io.open(&path).unwrap() {
            AssetHandle::Bytes(bytes) => bytes,
            _ => unreachable!(),
        };
        std::thread::scope(|scope| {
            let other = scope.spawn(read);
            assert!(read().ptr_eq(&other.join().unwrap()));
        });
        let after = io.cache.get_mut().unwrap().remaining;
        assert_eq!(
            after,
            4096 - (size_of::<(AssetPath, Option<AssetSnapshot>)>() + path.as_str().len() + 64 + 3)
                as u64
        );
        let missing = AssetPath::new("missing.bin").unwrap();
        assert!(io.open(&missing).is_err());
        fs::write(root.join("missing.bin"), [0]).unwrap();
        assert!(
            matches!(io.open(&missing),Err(IoError::Io(error)) if error.kind()==io::ErrorKind::NotFound)
        );
        token.cancel();
        assert!(matches!(io.open(&path), Err(IoError::Cancelled)));
    }
}
