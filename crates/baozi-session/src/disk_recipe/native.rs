use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::{
    FsModuleResolver, ParsedBziRecipe, SourceResolver, TextError, TextParseBudget,
    parse_recipe_bzi_with_raw_params_with_control,
};
use baozi_model::{ModelError, ModelErrorKind};
use serde_json::value::{RawValue, to_raw_value};
use sha2::{Digest, Sha256};

use super::DiskRecipeBinding;
use crate::revision::bzi_control;
use crate::store::hex;
use crate::{
    DiskRecipeDiagnostic, EditOp, SessionBudget, SessionControl, SessionError, SessionErrorKind,
    error::invalid,
};

mod import_scan;
mod write;
pub(crate) use write::{ModulePreparation, ModuleWrite};

/// A disk observation relative to the last verified session binding.
pub enum DiskRecipeObservation {
    /// The verified source fingerprint still matches the binding.
    Unchanged,
    /// The source graph changed and parsed successfully.
    Changed(Box<DiskRecipeSnapshot>),
    /// The current source graph could not be parsed.
    Invalid {
        /// Fingerprint of the raw entry and the known or discovered local sources.
        fingerprint: String,
        /// The parser's first failure, with its source location when available.
        diagnostic: DiskRecipeDiagnostic,
    },
}

impl DiskRecipeDiagnostic {
    fn from_disk_error(
        file: &str,
        error: TextError,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        control.check()?;
        let kind = bzi_error_kind(&error);
        if kind != SessionErrorKind::InvalidRecipe {
            return Err(SessionError::new(kind, format!("{file}:{error}")));
        }
        Ok(Self::from_text_error(file, error))
    }

    fn invalid_utf8(entry: &Path, error: std::str::Utf8Error) -> Self {
        Self {
            file: entry_name(entry),
            line: None,
            column: None,
            code: "bzi.invalid_utf8",
            message: error.to_string(),
        }
    }
}

/// A validated snapshot of a BZI entry and all local imports loaded during expansion.
pub struct DiskRecipeSnapshot {
    /// Binding to publish together with the expanded recipe.
    pub binding: DiskRecipeBinding,
    /// Replacement operation containing an independently rebuildable recipe.
    pub replacement: EditOp,
    sources: Sources,
}

impl DiskRecipeSnapshot {
    /// Reads the canonical entry and its modules under the session recipe budget.
    /// The caller grants access to the entry's directory.
    pub fn load(
        entry: &Path,
        params: &[(String, String)],
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let bytes = read_bytes(entry, budget.model.max_recipe_bytes, control)?;
        Self::from_source(entry, source_text(entry, &bytes)?, params, budget, control)
    }

    /// Uses already-read entry bytes and resolves all imports relative to the canonical entry.
    pub fn from_source(
        entry: &Path,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        let files = workspace(entry)?;
        let capture = Capture::new(&files, budget, control);
        let parsed = capture.parse(source, params, budget).map_err(|error| {
            control
                .check()
                .err()
                .unwrap_or_else(|| bzi_error(entry, error))
        })?;
        capture.snapshot(entry, source, params, budget, parsed)
    }

    /// Files that the replacement depends on, including the entry.
    pub fn input_paths(&self) -> impl Iterator<Item = &Path> {
        self.sources.files.keys().map(PathBuf::as_path)
    }

    /// Observes the raw sources of a workspace, including those of a broken import graph.
    /// The caller grants access to the canonical entry's directory.
    pub fn observe(
        entry: &Path,
        prior: Option<&DiskRecipeBinding>,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<DiskRecipeObservation, SessionError> {
        let files = workspace(entry)?;
        let capture = Capture::new(&files, budget, control);
        let prior = prior.filter(|binding| binding.entry == entry);
        let params = prior.map_or(&[][..], |binding| binding.params.as_slice());
        let bytes = read_bytes(entry, capture.limit, control)?;
        let diagnostic = match std::str::from_utf8(&bytes) {
            Ok(source) => match capture.parse(source, params, budget) {
                Ok(parsed) => {
                    let snapshot = capture.snapshot(entry, source, params, budget, parsed)?;
                    // Legacy bindings have the same fingerprint without the import IDs.
                    return Ok(
                        if prior
                            .is_some_and(|prior| prior.fingerprint == snapshot.binding.fingerprint)
                        {
                            DiskRecipeObservation::Unchanged
                        } else {
                            DiskRecipeObservation::Changed(Box::new(snapshot))
                        },
                    );
                }
                Err(error) => {
                    DiskRecipeDiagnostic::from_disk_error(&entry_name(entry), error, control)?
                }
            },
            Err(error) => DiskRecipeDiagnostic::invalid_utf8(entry, error),
        };
        let mut sources = capture.sources.into_inner();
        sources.files.insert(entry.to_owned(), bytes);
        let known = prior.map_or(&[][..], |binding| binding.module_paths.as_slice());
        import_scan::discover(&mut sources, &files, entry, known, capture.limit, control)?;
        Ok(DiskRecipeObservation::Invalid {
            fingerprint: sources.fingerprint(files.root_dir(), control)?,
            diagnostic,
        })
    }
}

pub(crate) fn entry_name(entry: &Path) -> String {
    entry
        .file_name()
        .expect("canonical entry filename")
        .to_string_lossy()
        .into_owned()
}

pub(crate) struct Capture<'a> {
    files: &'a FsModuleResolver,
    sources: RefCell<Sources>,
    overlay: Option<(&'a str, &'a Path, &'a str)>,
    limit: usize,
    control: &'a SessionControl,
}

impl<'a> Capture<'a> {
    pub(crate) fn new(
        files: &'a FsModuleResolver,
        budget: &SessionBudget,
        control: &'a SessionControl,
    ) -> Self {
        Self {
            files,
            sources: RefCell::new(Sources::default()),
            overlay: None,
            limit: budget.model.max_recipe_bytes,
            control,
        }
    }

    pub(crate) fn verified_inputs(self) -> Result<Vec<PathBuf>, SessionError> {
        let sources = self.sources.into_inner();
        sources.check_current(self.files, self.control)?;
        Ok(sources.files.into_keys().collect())
    }

    fn parse(
        &self,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
    ) -> Result<ParsedBziRecipe, TextError> {
        parse_recipe_bzi_with_raw_params_with_control(
            source,
            params,
            &budget.model,
            &TextParseBudget::for_model(&budget.model),
            &budget.templates,
            bzi_control(self.control),
            self,
        )
    }

    fn snapshot(
        self,
        entry: &Path,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
        mut parsed: ParsedBziRecipe,
    ) -> Result<DiskRecipeSnapshot, SessionError> {
        let mut sources = self.sources.into_inner();
        let (recipe, overrides) = if sources.files.is_empty() {
            let overrides = params
                .iter()
                .map(|(name, _)| {
                    (
                        name.clone(),
                        parsed
                            .param_overrides
                            .remove(name)
                            .expect("resolved CLI override"),
                    )
                })
                .collect();
            (to_raw_value(source).map_err(invalid)?, overrides)
        } else {
            let graph = parsed
                .recipe()
                .to_canonical_json_bounded(&budget.model)
                .map_err(|error| bzi_error(entry, parsed.annotate_error(error)))?;
            (
                RawValue::from_string(graph).map_err(invalid)?,
                BTreeMap::new(),
            )
        };
        sources
            .files
            .insert(entry.to_owned(), source.as_bytes().to_vec());
        if self.overlay.is_none() {
            sources.check_current(self.files, self.control)?;
        }
        let fingerprint = sources.fingerprint(self.files.root_dir(), self.control)?;
        Ok(DiskRecipeSnapshot {
            binding: DiskRecipeBinding {
                entry: entry.into(),
                fingerprint,
                params: params.to_vec(),
                module_paths: sources.imports.keys().cloned().collect(),
            },
            replacement: EditOp::ReplaceRecipe {
                recipe,
                params: overrides,
                refresh_assets: false,
            },
            sources,
        })
    }
}

#[derive(Default)]
struct Sources {
    files: BTreeMap<PathBuf, Vec<u8>>,
    imports: BTreeMap<String, PathBuf>,
}

impl Sources {
    fn fingerprint(&self, root: &Path, control: &SessionControl) -> Result<String, SessionError> {
        let mut manifest = BTreeMap::new();
        for (path, source) in &self.files {
            let relative = path.strip_prefix(root).map_err(|_| {
                SessionError::new(
                    SessionErrorKind::PathExcluded,
                    "module escaped the entry directory",
                )
            })?;
            let components = relative
                .iter()
                .map(|name| {
                    name.to_str()
                        .ok_or_else(|| invalid("module path is not UTF-8"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            manifest.insert(components.join("/"), source);
        }
        let mut hash = Sha256::new();
        hash.update(b"baozi-disk-recipe-v1\0");
        for (path, source) in manifest {
            for bytes in [path.as_bytes(), source.as_slice()] {
                hash.update((bytes.len() as u64).to_le_bytes());
                for block in bytes.chunks(32 * 1024) {
                    control.check()?;
                    hash.update(block);
                }
            }
        }
        Ok(hex(&hash.finalize()))
    }

    fn check_current(
        &self,
        resolver: &FsModuleResolver,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for (id, path) in &self.imports {
            if confined_path(resolver, id).as_ref().ok() != Some(path) {
                return Err(disk_changed());
            }
        }
        for (path, source) in &self.files {
            if read_bytes(path, source.len(), control)? != *source {
                return Err(disk_changed());
            }
        }
        Ok(())
    }
}

impl SourceResolver for Capture<'_> {
    fn entry_id(&self) -> Option<&str> {
        self.files.entry_id()
    }

    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        let error = |message: String| ModelError::new(ModelErrorKind::InvalidRecipe, message);
        let path = match self.overlay {
            Some((edited, target, _)) if id == edited => target.to_owned(),
            _ => confined_path(self.files, id).map_err(error)?,
        };
        let mut sources = self.sources.borrow_mut();
        sources.imports.insert(id.into(), path.clone());
        let bytes = match sources.files.entry(path) {
            std::collections::btree_map::Entry::Occupied(file) => file.into_mut(),
            std::collections::btree_map::Entry::Vacant(file) => {
                let bytes = match self.overlay {
                    Some((_, target, text)) if file.key() == target => text.as_bytes().to_vec(),
                    _ => read_bytes(file.key(), self.limit, self.control)
                        .map_err(|err| error(err.message))?,
                };
                file.insert(bytes)
            }
        };
        std::str::from_utf8(bytes)
            .map(|source| Some(source.to_owned()))
            .map_err(|err| error(err.to_string()))
    }
}

pub(crate) fn workspace(entry: &Path) -> Result<FsModuleResolver, SessionError> {
    check_canonical(entry)?;
    let files = FsModuleResolver::for_entry(entry)?;
    if Some(files.root_dir()) != entry.parent() {
        return Err(disk_changed());
    }
    Ok(files)
}

fn confined_path(resolver: &FsModuleResolver, id: &str) -> Result<PathBuf, String> {
    let path = resolver.canonical_path(id)?;
    if !path.starts_with(resolver.root_dir()) {
        return Err("module escaped the entry directory".into());
    }
    Ok(path)
}

fn check_canonical(path: &Path) -> Result<(), SessionError> {
    if fs::canonicalize(path)? != path || !fs::metadata(path)?.is_file() {
        return Err(SessionError::new(
            SessionErrorKind::PathExcluded,
            "expected an unchanged canonical recipe file",
        ));
    }
    Ok(())
}

fn read_bytes(
    path: &Path,
    limit: usize,
    control: &SessionControl,
) -> Result<Vec<u8>, SessionError> {
    control.check()?;
    check_canonical(path)?;
    let file = File::open(path)?;
    check_canonical(path)?;
    if !file.metadata()?.is_file() {
        return Err(disk_changed());
    }
    let mut file = file.take((limit as u64).saturating_add(1));
    let mut data = Vec::new();
    let mut block = [0; 8192];
    loop {
        control.check()?;
        match file.read(&mut block) {
            Ok(0) => break,
            Ok(len) => data.extend_from_slice(&block[..len]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        }
    }
    if data.len() > limit {
        return Err(SessionError::new(
            SessionErrorKind::BudgetExceeded,
            format!("recipe source exceeds {limit} bytes"),
        ));
    }
    Ok(data)
}

fn source_text<'a>(path: &Path, bytes: &'a [u8]) -> Result<&'a str, SessionError> {
    std::str::from_utf8(bytes).map_err(|error| {
        SessionError::new(
            SessionErrorKind::InvalidRecipe,
            format!("{}:{error}", path.display()),
        )
    })
}

fn bzi_error(path: &Path, error: TextError) -> SessionError {
    SessionError::new(
        bzi_error_kind(&error),
        format!("{}:{error}", path.display()),
    )
}

fn bzi_error_kind(error: &TextError) -> SessionErrorKind {
    match error.error.kind {
        ModelErrorKind::BudgetExceeded => SessionErrorKind::BudgetExceeded,
        ModelErrorKind::Cancelled => SessionErrorKind::Cancelled,
        _ => SessionErrorKind::InvalidRecipe,
    }
}

fn disk_changed() -> SessionError {
    SessionError::new(
        SessionErrorKind::HeadConflict,
        "disk recipe changed during module write, retry against the refreshed head",
    )
}
