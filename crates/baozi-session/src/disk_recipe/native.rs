use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::{
    FsModuleResolver, ParsedBziRecipe, SourceResolver, TextError,
    parse_recipe_bzi_with_raw_params_with_control,
};
use baozi_model::{ModelError, ModelErrorKind};
use serde_json::value::{RawValue, to_raw_value};
use sha2::{Digest, Sha256};

use super::{DiskRecipeBinding, WorkspaceTree};
use crate::edit::BziModules;
use crate::revision::bzi_control;
use crate::store::hex;
use crate::{
    DiskRecipeDiagnostic, EditOp, SessionBudget, SessionControl, SessionError, SessionErrorKind,
    error::invalid,
};

mod import_scan;
mod journal;
mod write;
pub(crate) use journal::{pending, reconcile};
pub(crate) use write::{DiskWrite, SourceBatch, TreeBase};

/// A disk observation relative to the last verified session binding.
#[non_exhaustive]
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
    pub(crate) fn from_disk_error(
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

    pub(crate) fn invalid_utf8(entry: &Path, error: std::str::Utf8Error) -> Self {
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
    paths: Vec<PathBuf>,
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
        capture.snapshot(entry, source, params, &[], budget, parsed)
    }

    /// Files that the replacement depends on, including the entry.
    pub fn input_paths(&self) -> impl Iterator<Item = &Path> {
        self.paths.iter().map(PathBuf::as_path)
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
                    let written = prior.map_or(&[][..], |binding| binding.written_paths.as_slice());
                    let snapshot =
                        capture.snapshot(entry, source, params, written, budget, parsed)?;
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
        let known = prior
            .into_iter()
            .flat_map(|binding| binding.module_paths.iter().chain(&binding.written_paths));
        import_scan::discover(&mut sources, &files, entry, known, capture.limit, control)?;
        let relative = sources.relative_files(files.root_dir())?;
        Ok(DiskRecipeObservation::Invalid {
            fingerprint: fingerprint(relative, &BTreeMap::new(), control)?,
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
    overlay: Option<&'a BTreeMap<PathBuf, String>>,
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

    pub(crate) fn entry_text(&self, entry: &Path) -> Result<Vec<u8>, SessionError> {
        read_bytes(entry, self.limit, self.control)
    }

    pub(crate) fn use_overlay(&mut self, overlay: &'a BTreeMap<PathBuf, String>) {
        self.overlay = Some(overlay);
    }

    pub(crate) fn parse(
        &self,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
    ) -> Result<ParsedBziRecipe, TextError> {
        parse_recipe_bzi_with_raw_params_with_control(
            source,
            params,
            &budget.model,
            &budget.text_parse_budget(),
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
        written: &[String],
        budget: &SessionBudget,
        mut parsed: ParsedBziRecipe,
    ) -> Result<DiskRecipeSnapshot, SessionError> {
        let (recipe, overrides) = if self.sources.borrow().imports.is_empty() {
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
        self.check_entry(entry, source.as_bytes())?;
        let tree = self.into_tree(entry, source, params, written, true)?;
        Ok(DiskRecipeSnapshot {
            binding: tree.binding.clone(),
            replacement: EditOp::ReplaceRecipe {
                recipe,
                params: overrides,
                refresh_assets: false,
            },
            paths: tree.input_paths().collect(),
        })
    }

    fn check_entry(&self, entry: &Path, original: &[u8]) -> Result<(), SessionError> {
        if read_bytes(entry, original.len(), self.control)? != original {
            return Err(disk_changed());
        }
        Ok(())
    }

    pub(crate) fn imports_overlay(
        &self,
        entry: &Path,
        bytes: &[u8],
        binding: Option<&DiskRecipeBinding>,
    ) -> Result<bool, SessionError> {
        let Some(overlay) = self.overlay else {
            return Ok(false);
        };
        let sources = self.sources.borrow();
        let mut known = sources.imports.keys().cloned().collect::<BTreeSet<_>>();
        known.extend(
            binding
                .into_iter()
                .flat_map(|binding| binding.module_paths.iter().cloned()),
        );
        // A root syntax error can hide imports from the parser. Discover the raw graph too.
        let mut observed = Sources::default();
        observed.files.insert(entry.to_owned(), bytes.to_vec());
        let discovered = import_scan::discover(
            &mut observed,
            self.files,
            entry,
            &known,
            self.limit,
            self.control,
        )?;
        Ok(overlay.contains_key(entry)
            || sources
                .imports
                .values()
                .chain(observed.files.keys())
                .any(|path| overlay.contains_key(path))
            || discovered.iter().any(|id| {
                write::Target::resolve(self.files, id)
                    .is_ok_and(|target| overlay.contains_key(target.path()))
            }))
    }

    pub(crate) fn used(&self, path: &Path) -> bool {
        self.sources
            .borrow()
            .imports
            .values()
            .any(|loaded| loaded == path)
    }

    pub(crate) fn into_tree(
        self,
        entry: &Path,
        source: &str,
        params: &[(String, String)],
        written: &[String],
        include_imports: bool,
    ) -> Result<WorkspaceTree, SessionError> {
        let mut sources = self.sources.into_inner();
        if !include_imports {
            sources = Sources::default();
        }
        let root = self.files.root_dir();
        let mut remaining = self
            .limit
            .checked_sub(source.len())
            .ok_or_else(source_budget)?;
        for (path, bytes) in &sources.files {
            if path != entry {
                remaining = remaining
                    .checked_sub(bytes.len())
                    .ok_or_else(source_budget)?;
            }
        }
        for id in written {
            let target = write::Target::canonical(self.files, id)?;
            if sources.files.contains_key(target.path()) || target.path() == entry {
                continue;
            }
            let bytes = match self.overlay.and_then(|overlay| overlay.get(target.path())) {
                Some(text) if text.len() <= remaining => text.as_bytes().to_vec(),
                Some(_) => return Err(source_budget()),
                None if target.exists() => read_bytes(target.path(), remaining, self.control)?,
                None => continue,
            };
            remaining -= bytes.len();
            sources.files.insert(target.path().to_owned(), bytes);
        }
        sources.check_current(self.files, self.overlay, self.control)?;
        sources
            .files
            .insert(entry.to_owned(), source.as_bytes().to_vec());
        let aliases = sources
            .imports
            .iter()
            .map(|(id, path)| Ok((id.clone(), relative_path(root, path)?)))
            .collect::<Result<BTreeMap<_, _>, SessionError>>()?;
        let mut tree = WorkspaceTree {
            binding: DiskRecipeBinding {
                entry: entry.to_owned(),
                fingerprint: String::new(),
                params: params.to_vec(),
                module_paths: aliases.keys().cloned().collect(),
                written_paths: written.to_vec(),
            },
            sources: BTreeMap::new(),
            aliases: aliases
                .into_iter()
                .filter(|(id, physical)| id != physical)
                .collect(),
            originals: BTreeMap::new(),
        };
        for (path, bytes) in sources.files {
            tree.sources.insert(relative_path(root, &path)?, bytes);
        }
        tree.update_fingerprint(self.control)?;
        Ok(tree)
    }
}

fn source_budget() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "workspace source bytes exceed the recipe budget",
    )
}

#[derive(Default)]
struct Sources {
    files: BTreeMap<PathBuf, Vec<u8>>,
    imports: BTreeMap<String, PathBuf>,
}

impl Sources {
    fn relative_files(&self, root: &Path) -> Result<BTreeMap<String, &[u8]>, SessionError> {
        self.files
            .iter()
            .map(|(path, bytes)| Ok((relative_path(root, path)?, bytes.as_slice())))
            .collect()
    }

    fn check_current(
        &self,
        resolver: &FsModuleResolver,
        overlay: Option<&BTreeMap<PathBuf, String>>,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for (id, path) in &self.imports {
            let current = if overlay.is_some_and(|overlay| overlay.contains_key(path)) {
                write::Target::resolve(resolver, id)
                    .map(|target| target.path().to_owned())
                    .ok()
            } else {
                confined_path(resolver, id).ok()
            };
            if current.as_ref() != Some(path) {
                return Err(disk_changed());
            }
        }
        for (path, source) in &self.files {
            if overlay.is_some_and(|overlay| overlay.contains_key(path)) {
                continue;
            }
            if read_bytes(path, source.len(), control)? != *source {
                return Err(disk_changed());
            }
        }
        Ok(())
    }
}

impl SourceResolver for Capture<'_> {
    fn entry_id(&self) -> Option<&str> {
        *self.sources.borrow_mut() = Sources::default();
        self.files.entry_id()
    }

    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        self.resolve_bounded(id, self.limit)
    }

    fn resolve_bounded(&self, id: &str, max_bytes: usize) -> Result<Option<String>, ModelError> {
        let error = |message: String| ModelError::new(ModelErrorKind::InvalidRecipe, message);
        let limit = self.limit.min(max_bytes);
        let path = match confined_path(self.files, id) {
            Ok(path) => path,
            Err(message) => {
                let overlay_target = self.overlay.and_then(|overlay| {
                    let target = write::Target::resolve(self.files, id).ok()?;
                    overlay
                        .contains_key(target.path())
                        .then(|| target.path().to_owned())
                });
                overlay_target.ok_or_else(|| error(message))?
            }
        };
        let mut sources = self.sources.borrow_mut();
        sources.imports.insert(id.into(), path.clone());
        let bytes = match sources.files.entry(path) {
            std::collections::btree_map::Entry::Occupied(file) => {
                let existing = file.into_mut();
                if existing.len() > limit {
                    return Err(ModelError::new(
                        ModelErrorKind::BudgetExceeded,
                        "module exceeds the remaining BZI source byte budget",
                    ));
                }
                existing
            }
            std::collections::btree_map::Entry::Vacant(file) => {
                let bytes = match self.overlay.and_then(|overlay| overlay.get(file.key())) {
                    Some(text) => {
                        if text.len() > limit {
                            return Err(ModelError::new(
                                ModelErrorKind::BudgetExceeded,
                                "module exceeds the remaining BZI source byte budget",
                            ));
                        }
                        text.as_bytes().to_vec()
                    }
                    _ => read_bytes(file.key(), limit, self.control).map_err(|err| {
                        let kind = match err.kind {
                            SessionErrorKind::BudgetExceeded => ModelErrorKind::BudgetExceeded,
                            SessionErrorKind::Cancelled => ModelErrorKind::Cancelled,
                            _ => ModelErrorKind::InvalidRecipe,
                        };
                        ModelError::new(kind, err.message)
                    })?,
                };
                file.insert(bytes)
            }
        };
        std::str::from_utf8(bytes)
            .map(|source| Some(source.to_owned()))
            .map_err(|err| error(err.to_string()))
    }
}

impl WorkspaceTree {
    pub(crate) fn empty(entry: &Path) -> Self {
        Self {
            binding: DiskRecipeBinding {
                entry: entry.to_owned(),
                fingerprint: String::new(),
                params: Vec::new(),
                module_paths: Vec::new(),
                written_paths: Vec::new(),
            },
            sources: BTreeMap::new(),
            aliases: BTreeMap::new(),
            originals: BTreeMap::new(),
        }
    }

    pub(crate) fn input_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let root = self.binding.entry.parent().expect("workspace root");
        self.sources.keys().map(move |id| root.join(id))
    }

    pub(crate) fn modules(&self) -> Result<Option<BziModules>, SessionError> {
        if self.binding.module_paths.is_empty() {
            return Ok(None);
        }
        Ok(Some(BziModules {
            entry: entry_name(&self.binding.entry),
            imports: self
                .binding
                .module_paths
                .iter()
                .map(|id| {
                    let physical = self.aliases.get(id).unwrap_or(id);
                    let source = source_text(Path::new(id), &self.sources[physical])?;
                    Ok((id.clone(), source.to_owned()))
                })
                .collect::<Result<_, SessionError>>()?,
        }))
    }

    pub(crate) fn update_fingerprint(
        &mut self,
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        self.binding.fingerprint = fingerprint(
            self.sources
                .iter()
                .map(|(id, bytes)| (id, bytes.as_slice())),
            &self.aliases,
            control,
        )?;
        Ok(())
    }

    pub(crate) fn matches_observation(
        &self,
        observed: &DiskRecipeBinding,
        control: &SessionControl,
    ) -> Result<bool, SessionError> {
        if observed.written_paths == self.binding.written_paths {
            return Ok(observed.fingerprint == self.binding.fingerprint);
        }
        // An explicit bind can observe the import graph before consulting the commit's
        // tracked but unused modules. Verify that graph and retain the extra modules.
        let entry = entry_name(&self.binding.entry);
        let observed_paths: BTreeSet<_> = self
            .binding
            .module_paths
            .iter()
            .map(|id| self.aliases.get(id).unwrap_or(id))
            .chain(&observed.written_paths)
            .chain([&entry])
            .collect();
        let sources = self.sources.iter().filter_map(|(id, bytes)| {
            observed_paths
                .contains(id)
                .then_some((id, bytes.as_slice()))
        });
        Ok(observed.fingerprint == fingerprint(sources, &self.aliases, control)?)
    }
}

fn fingerprint<'a>(
    sources: impl IntoIterator<Item = (impl AsRef<str>, &'a [u8])>,
    aliases: &BTreeMap<String, String>,
    control: &SessionControl,
) -> Result<String, SessionError> {
    let mut hash = Sha256::new();
    if !aliases.is_empty() {
        hash.update(b"baozi-disk-recipe-aliases-v1\0");
        for (id, path) in aliases {
            for text in [id, path] {
                hash.update((text.len() as u64).to_le_bytes());
                hash.update(text.as_bytes());
            }
        }
    }
    hash.update(b"baozi-disk-recipe-v1\0");
    for (path, source) in sources {
        for bytes in [path.as_ref().as_bytes(), source] {
            hash.update((bytes.len() as u64).to_le_bytes());
            for block in bytes.chunks(32 * 1024) {
                control.check()?;
                hash.update(block);
            }
        }
    }
    Ok(hex(&hash.finalize()))
}

pub(crate) fn relative_path(root: &Path, path: &Path) -> Result<String, SessionError> {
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
    Ok(components.join("/"))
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

pub(crate) fn disk_changed() -> SessionError {
    SessionError::new(
        SessionErrorKind::HeadConflict,
        "disk recipe changed during the transaction, retry against the refreshed head",
    )
}
