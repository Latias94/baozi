use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::{
    FsModuleResolver, SourceResolver, TextError, TextParseBudget,
    parse_recipe_bzi_with_raw_params_with_control,
};
use baozi_model::{ModelError, ModelErrorKind};
use serde_json::value::{RawValue, to_raw_value};
use sha2::{Digest, Sha256};

use super::DiskRecipeBinding;
use crate::revision::bzi_control;
use crate::store::{disk_paths::TempFile, hex};
use crate::{
    EditOp, SessionBudget, SessionControl, SessionError, SessionErrorKind, error::invalid,
};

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
        let source = read_source(entry, budget.model.max_recipe_bytes, control)?;
        Self::from_source(entry, &source, params, budget, control)
    }

    /// Uses already-read entry bytes and resolves all imports relative to the canonical entry.
    pub fn from_source(
        entry: &Path,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<Self, SessionError> {
        Self::capture(entry, source, params, budget, control, None)
    }

    /// Files that the replacement depends on, including the entry.
    pub fn input_paths(&self) -> impl Iterator<Item = &Path> {
        self.sources.files.keys().map(PathBuf::as_path)
    }

    fn capture(
        entry: &Path,
        source: &str,
        params: &[(String, String)],
        budget: &SessionBudget,
        control: &SessionControl,
        overlay: Option<(&Path, &str)>,
    ) -> Result<Self, SessionError> {
        check_canonical(entry)?;
        let files = FsModuleResolver::for_entry(entry)?;
        if Some(files.root_dir()) != entry.parent() {
            return Err(disk_changed());
        }
        let resolver = Capture {
            files: &files,
            sources: RefCell::new(Sources::default()),
            overlay,
            limit: budget.model.max_recipe_bytes,
            control,
        };
        let mut parsed = parse_recipe_bzi_with_raw_params_with_control(
            source,
            params,
            &budget.model,
            &TextParseBudget::for_model(&budget.model),
            &budget.templates,
            bzi_control(control),
            &resolver,
        )
        .map_err(|error| {
            control
                .check()
                .err()
                .unwrap_or_else(|| bzi_error(entry, error))
        })?;
        let mut sources = resolver.sources.into_inner();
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
        sources.files.insert(entry.to_owned(), source.to_owned());
        if overlay.is_none() {
            sources.check_current(&files, (entry, source), control)?;
        }
        let fingerprint = sources.fingerprint(files.root_dir(), control)?;
        Ok(Self {
            binding: DiskRecipeBinding {
                entry: entry.into(),
                fingerprint,
                params: params.to_vec(),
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
    files: BTreeMap<PathBuf, String>,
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
            for bytes in [path.as_bytes(), source.as_bytes()] {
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
        original: (&Path, &str),
        control: &SessionControl,
    ) -> Result<(), SessionError> {
        for (id, path) in &self.imports {
            if resolver.canonical_path(id).as_ref().ok() != Some(path) {
                return Err(disk_changed());
            }
        }
        for (path, source) in &self.files {
            let expected = if path == original.0 {
                original.1
            } else {
                source
            };
            if read_source(path, expected.len(), control)? != expected {
                return Err(disk_changed());
            }
        }
        Ok(())
    }
}

struct Capture<'a> {
    files: &'a FsModuleResolver,
    sources: RefCell<Sources>,
    overlay: Option<(&'a Path, &'a str)>,
    limit: usize,
    control: &'a SessionControl,
}

impl SourceResolver for Capture<'_> {
    fn entry_id(&self) -> Option<&str> {
        self.files.entry_id()
    }

    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        let error = |message: String| ModelError::new(ModelErrorKind::InvalidRecipe, message);
        let path = self.files.canonical_path(id).map_err(error)?;
        if !path.starts_with(self.files.root_dir()) {
            return Err(error("module escaped the entry directory".into()));
        }
        let mut sources = self.sources.borrow_mut();
        sources.imports.insert(id.into(), path.clone());
        if let Some(source) = sources.files.get(&path) {
            return Ok(Some(source.clone()));
        }
        let source = match self.overlay {
            Some((target, text)) if path == target => text.to_owned(),
            _ => read_source(&path, self.limit, self.control).map_err(|err| error(err.message))?,
        };
        sources.files.insert(path, source.clone());
        Ok(Some(source))
    }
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

fn read_source(
    path: &Path,
    limit: usize,
    control: &SessionControl,
) -> Result<String, SessionError> {
    control.check()?;
    check_canonical(path)?;
    let mut file = File::open(path)?.take((limit as u64).saturating_add(1));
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
    String::from_utf8(data).map_err(|error| {
        SessionError::new(
            SessionErrorKind::InvalidRecipe,
            format!("{}:{error}", path.display()),
        )
    })
}

fn bzi_error(path: &Path, error: TextError) -> SessionError {
    let kind = match error.error.kind {
        ModelErrorKind::BudgetExceeded => SessionErrorKind::BudgetExceeded,
        ModelErrorKind::Cancelled => SessionErrorKind::Cancelled,
        _ => SessionErrorKind::InvalidRecipe,
    };
    SessionError::new(kind, format!("{}:{error}", path.display()))
}

fn disk_changed() -> SessionError {
    SessionError::new(
        SessionErrorKind::HeadConflict,
        "disk recipe changed during module write, retry against the refreshed head",
    )
}

pub(crate) struct ModuleWrite {
    path: PathBuf,
    sources: Sources,
    resolver: FsModuleResolver,
    original: String,
}

pub(crate) struct ModuleEdit {
    pub(crate) binding: DiskRecipeBinding,
    pub(crate) replacement: EditOp,
    pub(crate) inputs: Vec<PathBuf>,
    pub(crate) write: ModuleWrite,
}

impl ModuleWrite {
    pub(crate) fn prepare(
        binding: &DiskRecipeBinding,
        path: &str,
        content: &str,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<ModuleEdit, SessionError> {
        let id = path.strip_prefix("./").unwrap_or(path);
        if !Path::new(id)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("bzi"))
        {
            return Err(invalid("write_module requires a relative .bzi module path"));
        }
        let resolver = FsModuleResolver::for_entry(&binding.entry)?;
        let path = resolver
            .canonical_path(id)
            .map_err(|message| SessionError::new(SessionErrorKind::PathExcluded, message))?;
        let mut current =
            DiskRecipeSnapshot::load(&binding.entry, &binding.params, budget, control)?;
        if current.binding.fingerprint != binding.fingerprint {
            return Err(disk_changed());
        }
        let original = current
            .sources
            .files
            .remove(&path)
            .filter(|_| path != binding.entry)
            .ok_or_else(|| {
                invalid("write_module requires an imported module of the bound entry")
            })?;
        let entry = &current.sources.files[&binding.entry];
        let snapshot = DiskRecipeSnapshot::capture(
            &binding.entry,
            entry,
            &binding.params,
            budget,
            control,
            Some((&path, content)),
        )?;
        if !snapshot.sources.files.contains_key(&path) {
            return Err(disk_changed());
        }
        let inputs = snapshot.input_paths().map(Path::to_owned).collect();
        Ok(ModuleEdit {
            binding: snapshot.binding,
            replacement: snapshot.replacement,
            inputs,
            write: Self {
                path,
                sources: snapshot.sources,
                resolver,
                original,
            },
        })
    }

    pub(crate) fn publish(
        self,
        control: &SessionControl,
        publish_head: impl FnOnce() -> Result<Option<String>, SessionError>,
    ) -> Result<Option<String>, SessionError> {
        let dir = self.path.parent().expect("module parent");
        let replacement = &self.sources.files[&self.path];
        let stage = |source: &str| -> Result<TempFile, SessionError> {
            let (temp, mut file) = TempFile::unique(dir, "baozi-module")?;
            file.set_permissions(fs::metadata(&self.path)?.permissions())?;
            temp.write(&mut file, source.as_bytes(), control)?;
            temp.sync(&file)?;
            Ok(temp)
        };
        let next = stage(replacement)?;
        let backup = stage(&self.original)?;
        self.sources
            .check_current(&self.resolver, (&self.path, &self.original), control)?;
        control.check()?;
        next.rename(&self.path)?;
        match publish_head() {
            Ok(warning) => Ok(warning),
            Err(error) => {
                // Avoid undoing a distinct disk edit that arrived after publication.
                if read_source(&self.path, replacement.len(), &SessionControl::default())
                    .is_ok_and(|current| current == *replacement)
                {
                    backup.rename(&self.path).map_err(|restore| {
                        SessionError::new(
                            restore.kind,
                            format!("{error}; restoring the module failed: {restore}"),
                        )
                    })?;
                }
                Err(error)
            }
        }
    }
}
