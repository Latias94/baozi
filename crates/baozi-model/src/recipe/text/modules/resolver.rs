use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::{
    CsgControl, Item, ModelBudget, ModelLedger, SourceResolver, Statement, builtin,
    parse_module_document,
};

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

    /// Loads a canonical module ID with a byte limit while preserving structured
    /// errors such as `BudgetExceeded`, `Cancelled`, and `DeadlineExceeded`.
    fn load_bounded_error(
        &mut self,
        canonical_id: &str,
        max_bytes: usize,
    ) -> Result<String, crate::error::ModelError> {
        let source = self
            .load_bounded(canonical_id, max_bytes)
            .map_err(|error| {
                crate::error::ModelError::new(crate::error::ModelErrorKind::InvalidRecipe, error)
            })?;
        if source.len() > max_bytes {
            return Err(crate::error::ModelError::new(
                crate::error::ModelErrorKind::BudgetExceeded,
                "module exceeds the remaining BZI source byte budget",
            ));
        }
        Ok(source)
    }
}

/// Resolves the embedded `std/fasteners`, `std/humanoid`, and `std/profiles` sources without I/O.
#[derive(Debug, Default, Clone, Copy)]
pub struct BuiltinModuleResolver;

impl BuiltinModuleResolver {
    /// Reads function, part, and constant signatures from an embedded module in source order.
    pub fn export_signatures(&self, canonical_id: &str) -> Result<Vec<&'static str>, String> {
        let source =
            builtin(canonical_id).ok_or_else(|| "unknown embedded BZI module".to_owned())?;
        let document = parse_module_document(
            source,
            0,
            0,
            &mut ModelLedger::new(&ModelBudget::default()),
            &Default::default(),
            CsgControl::default(),
        )
        .map_err(|error| error.with_source(source).to_string())?;
        Ok(document
            .statements
            .iter()
            .zip(&document.statement_tokens)
            .filter_map(|(statement, tokens)| {
                let start = document.lossless.get(tokens.start)?.span.start;
                let end = match statement {
                    Item::Entry(Statement::Callable(callable)) => {
                        callable.result.as_ref()?.span.end
                    }
                    Item::Entry(Statement::Let { name, ty, .. }) => {
                        ty.as_ref().map_or(name.span.end, |ty| ty.span.end)
                    }
                    _ => return None,
                };
                Some(&source[start..end])
            })
            .collect())
    }
}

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
    entry_id: Option<String>,
}

impl FsModuleResolver {
    /// Sets the sandbox root for relative imports.
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
            entry_id: Some(super::ROOT_ID.into()),
        }
    }

    /// Uses the canonical entry file's directory as the sandbox root and its filename
    /// as the entry ID for [`SourceResolver`]. Filenames outside the module path syntax
    /// have an anonymous entry, since no import can name them.
    pub fn for_entry(entry: &Path) -> io::Result<Self> {
        let entry = fs::canonicalize(entry)?;
        let root_dir = entry
            .parent()
            .ok_or_else(|| io::Error::other("recipe has no parent directory"))?
            .to_owned();
        let entry_id = entry
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|id| super::is_canonical_file_id(id))
            .map(str::to_owned);
        Ok(Self { root_dir, entry_id })
    }

    /// Returns the directory under which the resolver loads file modules.
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Resolves a canonical module ID to a regular file confined to the module root.
    pub fn canonical_path(&self, id: &str) -> Result<PathBuf, String> {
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
        Ok(path)
    }

    fn read_checked(&self, id: &str, max_bytes: usize) -> Result<String, crate::error::ModelError> {
        let invalid = |error: String| {
            crate::error::ModelError::new(crate::error::ModelErrorKind::InvalidRecipe, error)
        };
        let path = self.canonical_path(id).map_err(invalid)?;
        let file = File::open(path).map_err(|error| invalid(error.to_string()))?;
        let mut source = String::new();
        file.take((max_bytes as u64).saturating_add(1))
            .read_to_string(&mut source)
            .map_err(|error| invalid(error.to_string()))?;
        if source.len() > max_bytes {
            return Err(crate::error::ModelError::new(
                crate::error::ModelErrorKind::BudgetExceeded,
                "module exceeds the remaining BZI source byte budget",
            ));
        }
        Ok(source)
    }

    fn read(&self, id: &str, max_bytes: usize) -> Result<String, String> {
        self.read_checked(id, max_bytes)
            .map_err(|error| error.message)
    }
}

impl ModuleResolver for FsModuleResolver {
    fn load(&mut self, canonical_id: &str) -> Result<String, String> {
        self.read(canonical_id, usize::MAX)
    }

    fn load_bounded(&mut self, canonical_id: &str, max_bytes: usize) -> Result<String, String> {
        self.read(canonical_id, max_bytes)
    }

    fn load_bounded_error(
        &mut self,
        canonical_id: &str,
        max_bytes: usize,
    ) -> Result<String, crate::error::ModelError> {
        self.read_checked(canonical_id, max_bytes)
    }
}

impl SourceResolver for FsModuleResolver {
    fn entry_id(&self) -> Option<&str> {
        self.entry_id.as_deref()
    }

    fn resolve(&self, logical_ref: &str) -> Result<Option<String>, crate::error::ModelError> {
        self.resolve_bounded(logical_ref, ModelBudget::default().max_recipe_bytes)
    }

    fn resolve_bounded(
        &self,
        logical_ref: &str,
        max_bytes: usize,
    ) -> Result<Option<String>, crate::error::ModelError> {
        self.read_checked(logical_ref, max_bytes).map(Some)
    }
}

pub(in crate::recipe::text) struct LegacyResolver<'a>(
    pub(in crate::recipe::text) &'a dyn SourceResolver,
);

impl ModuleResolver for LegacyResolver<'_> {
    fn load(&mut self, canonical_id: &str) -> Result<String, String> {
        self.load_bounded(canonical_id, ModelBudget::default().max_recipe_bytes)
    }

    fn load_bounded(&mut self, canonical_id: &str, max_bytes: usize) -> Result<String, String> {
        self.load_bounded_error(canonical_id, max_bytes)
            .map_err(|error| error.message)
    }

    fn load_bounded_error(
        &mut self,
        canonical_id: &str,
        max_bytes: usize,
    ) -> Result<String, crate::error::ModelError> {
        self.0
            .resolve_bounded(canonical_id, max_bytes)?
            .ok_or_else(|| {
                crate::error::ModelError::new(
                    crate::error::ModelErrorKind::InvalidRecipe,
                    "no file module provider was supplied",
                )
            })
    }
}
