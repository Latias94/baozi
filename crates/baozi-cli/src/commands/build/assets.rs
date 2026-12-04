//! Confine external imports to a single root and fingerprint the files they observed.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use baozi::import::{SharedByteBudget, io::AssetHandle};
use baozi::model::csg::CsgControl;
use baozi::model::external::{ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset};
use baozi::model::recipe::compute_build_key;
use baozi::model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe};
use baozi::{
    AssetIo, AssetObservation, AssetPath, CancellationToken, Diagnostic, ExternalRefPolicy,
    FsAssetIo, ImportLimits, IoError,
};

use crate::commands::{importer, paths::canonical_destination};

pub(super) fn read_recipe(path: &Path, budget: &ModelBudget) -> Result<Recipe, ModelError> {
    if !fs::metadata(path).map_err(recipe_io_error)?.is_file() {
        return Err(recipe_io_error(io::Error::other("expected a regular file")));
    }
    let mut file = File::open(path).map_err(recipe_io_error)?;
    if !file.metadata().map_err(recipe_io_error)?.is_file() {
        return Err(recipe_io_error(io::Error::other("expected a regular file")));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(budget.max_recipe_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(recipe_io_error)?;
    Recipe::from_json_bounded(&bytes, budget)
}

fn recipe_io_error(error: io::Error) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, error.to_string())
}

pub(super) struct Resolver<'a> {
    io: PinnedIo,
    pub(super) resolved_inputs: Vec<PathBuf>,
    pub(super) diagnostics: Vec<Diagnostic>,
    strict: bool,
    cancellation: &'a CancellationToken,
}

impl<'a> Resolver<'a> {
    pub(super) fn new(
        root: PathBuf,
        recipe: PathBuf,
        strict: bool,
        cancellation: &'a CancellationToken,
    ) -> io::Result<Self> {
        if !root.is_dir() {
            return Err(io::Error::other(format!(
                "asset root is not a directory: {}",
                root.display()
            )));
        }
        Ok(Self {
            io: PinnedIo {
                fs: FsAssetIo::new(&root).with_policy(ExternalRefPolicy::SameRoot),
                root,
                refusal: Mutex::default(),
            },
            resolved_inputs: vec![recipe],
            diagnostics: Vec::new(),
            strict,
            cancellation,
        })
    }

    fn fingerprint(
        &mut self,
        path: &AssetPath,
        status: AssetObservation,
        ledger: &mut ModelLedger,
        max_file: u64,
    ) -> Result<String, ModelError> {
        let file = self.io.root.join(path.as_str());
        // Retain the logical path as well as the physical input for alias checks.
        self.resolved_inputs.push(file.clone());
        if let Ok(canonical) = fs::canonicalize(&file) {
            self.resolved_inputs.push(canonical);
        }
        let handle = match self.io.open(path) {
            Ok(handle) => handle,
            Err(IoError::Io(error))
                if error.kind() == io::ErrorKind::NotFound
                    && status == AssetObservation::Missing =>
            {
                return Ok("missing".into());
            }
            Err(error) => return Err(asset_error(path, error)),
        };
        let max_bytes = (ledger.budget().max_memory_bytes - ledger.usage().memory_bytes) as u64;
        let (digest, len) = match handle {
            AssetHandle::Bytes(bytes) => {
                digest_reader(bytes.as_ref(), max_file.min(max_bytes), self.cancellation)
            }
            AssetHandle::Stream(stream) => {
                digest_reader(stream, max_file.min(max_bytes), self.cancellation)
            }
        }?;
        match status {
            AssetObservation::Loaded { byte_len, .. } if len == byte_len => {}
            AssetObservation::Missing | AssetObservation::Loaded { .. } => {
                return Err(asset_error(path, "file changed during compilation"));
            }
            _ => {}
        }
        ledger.charge_memory(len as usize)?;
        Ok(digest)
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
        let defaults = ImportLimits::default();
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
        let result =
            importer(self.strict, limits, None, self.cancellation).read_asset(&self.io, &path);
        if let Some(refusal) = self.io.refusal.get_mut().expect("asset IO mutex").take() {
            return Err(asset_error(&path, refusal));
        }
        let report = result.map_err(|error| asset_error(&path, error))?;
        let mut digests = BTreeMap::new();
        for observed in report.observed_assets {
            let digest = self.fingerprint(
                &observed.path,
                observed.status,
                ledger,
                limits.max_file_bytes,
            )?;
            digests.insert(observed.path.as_str().to_owned(), digest);
        }
        self.diagnostics.extend(report.diagnostics);
        Ok(ResolvedExternalAsset {
            scene: report.scene,
            content_digest: compute_build_key(path.as_str(), &digests, "kitbash dependencies v1"),
            logical_ref: path.as_str().to_owned(),
        })
    }
}

fn asset_error(path: impl std::fmt::Display, error: impl std::fmt::Display) -> ModelError {
    ModelError::new(
        ModelErrorKind::ExternalAssetError,
        format!("{path}: {error}"),
    )
}

// Reuse the kernel's framed SHA-256 function on bounded, fixed-size hex blocks.
// Feeding each result into the next block covers arbitrary binary input with constant storage.
fn digest_reader(
    reader: impl Read,
    max_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<(String, u64), ModelError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = Vec::with_capacity(8192);
    let mut hex = [0; 16384];
    let mut len = 0u64;
    let mut digest = compute_build_key("", &BTreeMap::new(), "kitbash file v1");
    let control = CsgControl {
        cancel: Some(cancellation),
        deadline: None,
    };
    let mut reader = reader.take(max_bytes + 1);
    loop {
        control.check()?;
        buffer.clear();
        let count = (&mut reader)
            .take(8192)
            .read_to_end(&mut buffer)
            .map_err(|error| asset_error("fingerprint", error))?;
        len += count as u64;
        if len > max_bytes {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "external asset exceeds byte budget",
            ));
        }
        if count == 0 {
            return Ok((digest, len));
        }
        let (pairs, _) = hex.as_chunks_mut::<2>();
        for (byte, pair) in buffer.iter().zip(pairs) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 0x0f)];
        }
        let block = std::str::from_utf8(&hex[..count * 2]).expect("hex is ASCII");
        digest = compute_build_key(&digest, &BTreeMap::new(), block);
    }
}

struct PinnedIo {
    fs: FsAssetIo,
    root: PathBuf,
    // Some importers recover from sidecar errors in lenient mode. A path policy
    // violation must still fail the entire recipe.
    refusal: Mutex<Option<String>>,
}

impl PinnedIo {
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
}

impl AssetIo for PinnedIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.enforce(
            path.as_str(),
            self.check_path(path).and_then(|()| self.fs.open(path)),
        )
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
