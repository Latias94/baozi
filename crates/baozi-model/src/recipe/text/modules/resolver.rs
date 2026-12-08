use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;

use super::{SourceResolver, builtin};

/// Synchronous provider of UTF-8 BZI modules.
///
/// The parser resolves imports before calling the provider. File IDs are relative
/// to the module root, use `/` separators, and contain no `.` or `..` components.
pub trait ModuleResolver {
    /// Loads a canonical module ID or returns an explanation of the failure.
    fn load(&mut self, canonical_id: &str) -> Result<String, String>;

    /// Loads a canonical module ID with a limit on the returned source bytes.
    fn load_bounded(&mut self, canonical_id: &str, max_bytes: usize) -> Result<String, String> {
        let source = self.load(canonical_id)?;
        if source.len() > max_bytes {
            Err("module exceeds the remaining BZI source byte budget".into())
        } else {
            Ok(source)
        }
    }
}

/// Resolves the embedded `std/fasteners` and `std/profiles` sources without I/O.
#[derive(Debug, Default, Clone, Copy)]
pub struct BuiltinModuleResolver;

impl ModuleResolver for BuiltinModuleResolver {
    fn load(&mut self, canonical_id: &str) -> Result<String, String> {
        builtin(canonical_id)
            .map(str::to_owned)
            .ok_or_else(|| "no file module provider was supplied".into())
    }
}

/// Loads UTF-8 files under a caller-selected directory.
///
/// Use a stable module directory during parsing. Symlinks are resolved before
/// opening a module, and targets outside the canonical directory are rejected.
#[derive(Debug, Clone)]
pub struct FsModuleResolver {
    root_dir: PathBuf,
}

impl FsModuleResolver {
    /// Sets the sandbox root for relative imports.
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    fn read(&self, id: &str, max_bytes: usize) -> Result<String, String> {
        if !super::is_canonical_file_id(id) {
            return Err("invalid canonical module ID".into());
        }
        let root = fs::canonicalize(&self.root_dir).map_err(|error| error.to_string())?;
        let path = fs::canonicalize(root.join(id)).map_err(|error| error.to_string())?;
        if !path.starts_with(&root) {
            return Err("module path escapes the filesystem root".into());
        }
        if !fs::metadata(&path)
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("module path must identify a regular file".into());
        }
        let file = File::open(path).map_err(|error| error.to_string())?;
        let mut source = String::new();
        file.take((max_bytes as u64).saturating_add(1))
            .read_to_string(&mut source)
            .map_err(|error| error.to_string())?;
        if source.len() > max_bytes {
            return Err("module exceeds the remaining BZI source byte budget".into());
        }
        Ok(source)
    }
}

impl ModuleResolver for FsModuleResolver {
    fn load(&mut self, canonical_id: &str) -> Result<String, String> {
        self.read(canonical_id, usize::MAX)
    }

    fn load_bounded(&mut self, canonical_id: &str, max_bytes: usize) -> Result<String, String> {
        self.read(canonical_id, max_bytes)
    }
}

impl SourceResolver for FsModuleResolver {
    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, crate::error::ModelError> {
        self.read(
            logical_ref,
            crate::budget::ModelBudget::default().max_recipe_bytes,
        )
        .map(Some)
        .map_err(|error| {
            crate::error::ModelError::new(crate::error::ModelErrorKind::InvalidRecipe, error)
        })
    }
}

pub(in crate::recipe::text) struct LegacyResolver<'a>(
    pub(in crate::recipe::text) &'a dyn SourceResolver,
);

impl ModuleResolver for LegacyResolver<'_> {
    fn load(&mut self, canonical_id: &str) -> Result<String, String> {
        self.0
            .resolve(canonical_id)
            .map_err(|error| error.message)?
            .ok_or_else(|| "no file module provider was supplied".into())
    }
}
