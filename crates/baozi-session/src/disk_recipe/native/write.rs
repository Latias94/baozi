use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use baozi_model::recipe::text::{
    FsModuleResolver, TextParseBudget, format_source_bzi_with_control,
};

use super::{Capture, Sources, confined_path, disk_changed, entry_name, read_bytes, workspace};
use crate::revision::bzi_control;
use crate::store::disk_paths::TempFile;
use crate::{
    DiskRecipeBinding, DiskRecipeDiagnostic, DiskRecipeObservation, DiskRecipeSnapshot, EditOp,
    SessionBudget, SessionControl, SessionError, SessionErrorKind, error::invalid,
};

pub(crate) struct ModuleWrite {
    target: Target,
    sources: Sources,
    resolver: FsModuleResolver,
    original: Option<Vec<u8>>,
    replacement: Vec<u8>,
}

pub(crate) enum ModulePreparation {
    Ready {
        revision: Option<Box<ModuleRevision>>,
        write: Box<ModuleWrite>,
    },
    Invalid(DiskRecipeDiagnostic),
}

pub(crate) struct ModuleRevision {
    pub(crate) binding: DiskRecipeBinding,
    pub(crate) replacement: EditOp,
    pub(crate) inputs: Vec<PathBuf>,
}

struct Target {
    id: String,
    path: PathBuf,
    exists: bool,
}

impl Target {
    fn resolve(resolver: &FsModuleResolver, id: &str) -> Result<Self, SessionError> {
        let excluded = |message: &str| {
            SessionError::new(SessionErrorKind::PathExcluded, format!("{id}: {message}"))
        };
        if !is_bzi(Path::new(id))
            || id.contains(['\\', ':'])
            || id.chars().any(char::is_control)
            || id.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(excluded(
                "expected a relative .bzi file inside the recipe directory",
            ));
        }
        let root = resolver.root_dir();
        let requested = root.join(id);
        let (path, exists) = match fs::symlink_metadata(&requested) {
            Ok(_) => (
                confined_path(resolver, id).map_err(|message| excluded(&message))?,
                true,
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let parent = requested.parent().expect("relative module parent");
                let canonical =
                    fs::canonicalize(parent).map_err(|err| excluded(&err.to_string()))?;
                if !canonical.starts_with(root) || !canonical.is_dir() {
                    return Err(excluded("module parent escapes the recipe directory"));
                }
                (
                    canonical.join(requested.file_name().expect("module filename")),
                    false,
                )
            }
            Err(error) => return Err(excluded(&error.to_string())),
        };
        if !is_bzi(&path) {
            return Err(excluded("module must resolve to a .bzi file"));
        }
        Ok(Self {
            id: id.into(),
            path,
            exists,
        })
    }

    fn recheck(&self, resolver: &FsModuleResolver) -> Result<(), SessionError> {
        let current = Self::resolve(resolver, &self.id)?;
        if current.path != self.path || current.exists != self.exists {
            return Err(disk_changed());
        }
        Ok(())
    }
}

fn is_bzi(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bzi"))
}

impl ModuleWrite {
    pub(crate) fn path(&self) -> &Path {
        &self.target.path
    }

    pub(crate) fn prepare(
        entry: &Path,
        binding: Option<&DiskRecipeBinding>,
        path: &str,
        content: &str,
        budget: &SessionBudget,
        control: &SessionControl,
    ) -> Result<ModulePreparation, SessionError> {
        if binding.is_some_and(|binding| binding.entry != entry) {
            return Err(invalid(
                "write_module requires the authorized entry to match its disk binding",
            ));
        }
        let params = binding.map_or(&[][..], |binding| binding.params.as_slice());
        let resolver = workspace(entry)?;
        let target = Target::resolve(&resolver, path.strip_prefix("./").unwrap_or(path))?;
        let mut capture = Capture::new(&resolver, budget, control);
        capture.overlay = Some((&target.id, &target.path, content));
        let original = target
            .exists
            .then(|| read_bytes(&target.path, capture.limit, control))
            .transpose()?;
        let entry_bytes = (target.path != entry)
            .then(|| read_bytes(entry, capture.limit, control))
            .transpose()?;
        let source = entry_bytes
            .as_deref()
            .map_or(Ok(content), std::str::from_utf8);
        let parsed = match source {
            Ok(text) => capture
                .parse(text, params, budget)
                .map(|parsed| (text, parsed))
                .map_err(|error| {
                    DiskRecipeDiagnostic::from_disk_error(&entry_name(entry), error, control)
                }),
            Err(error) => Err(Ok(DiskRecipeDiagnostic::invalid_utf8(entry, error))),
        };
        let tracked =
            target.path == entry || capture.sources.borrow().files.contains_key(&target.path);
        let (revision, mut sources) = if tracked {
            let (text, parsed) = match parsed {
                Ok(parsed) => parsed,
                Err(error) => return Ok(ModulePreparation::Invalid(error?)),
            };
            let snapshot = capture.snapshot(entry, text, params, budget, parsed)?;
            if matches!(
                DiskRecipeSnapshot::observe(entry, binding, budget, control)?,
                DiskRecipeObservation::Changed(_)
            ) {
                return Err(disk_changed());
            }
            let inputs = snapshot.input_paths().map(Path::to_owned).collect();
            let revision = ModuleRevision {
                binding: snapshot.binding,
                replacement: snapshot.replacement,
                inputs,
            };
            (Some(Box::new(revision)), snapshot.sources)
        } else {
            if let Err(error) = parsed {
                let diagnostic = error?;
                if binding.is_some_and(|binding| {
                    binding.module_paths.iter().any(|id| {
                        id == &target.id
                            || confined_path(&resolver, id).is_ok_and(|path| path == target.path)
                    })
                }) {
                    return Ok(ModulePreparation::Invalid(diagnostic));
                }
            }
            if let Err(error) = format_source_bzi_with_control(
                content,
                &budget.model,
                &TextParseBudget::for_model(&budget.model),
                bzi_control(control),
            ) {
                return Ok(ModulePreparation::Invalid(
                    DiskRecipeDiagnostic::from_disk_error(&target.id, error, control)?,
                ));
            }
            let mut sources = capture.sources.into_inner();
            sources.files.insert(
                entry.to_owned(),
                entry_bytes.expect("untracked module uses the disk entry"),
            );
            (None, sources)
        };
        // A not-yet-created import is revalidated by the target itself.
        if !target.exists {
            sources.imports.remove(&target.id);
        }
        sources.files.remove(&target.path);
        Ok(ModulePreparation::Ready {
            revision,
            write: Box::new(Self {
                target,
                sources,
                resolver,
                original,
                replacement: content.as_bytes().to_vec(),
            }),
        })
    }

    pub(crate) fn publish(
        self,
        control: &SessionControl,
        publish_head: impl FnOnce() -> Result<Option<String>, SessionError>,
    ) -> Result<Option<String>, SessionError> {
        self.target.recheck(&self.resolver)?;
        let path = &self.target.path;
        let dir = path.parent().expect("module parent");
        let permissions = self
            .target
            .exists
            .then(|| fs::metadata(path).map(|metadata| metadata.permissions()))
            .transpose()?;
        let stage = |source: &[u8]| -> Result<TempFile, SessionError> {
            let (temp, mut file) = TempFile::unique(dir, "baozi-module")?;
            if let Some(permissions) = &permissions {
                file.set_permissions(permissions.clone())?;
            }
            temp.write(&mut file, source, control)?;
            temp.sync(&file)?;
            Ok(temp)
        };
        let next = stage(&self.replacement)?;
        let backup = self.original.as_deref().map(stage).transpose()?;
        self.sources.check_current(&self.resolver, control)?;
        self.target.recheck(&self.resolver)?;
        if let Some(original) = &self.original
            && read_bytes(path, original.len(), control)? != *original
        {
            return Err(disk_changed());
        }
        control.check()?;
        if backup.is_some() {
            next.rename(path)?;
        } else {
            next.link_new(path)?;
        }
        match publish_head() {
            Ok(warning) => Ok(warning),
            Err(error) => {
                // Avoid undoing a distinct disk edit that arrived after publication.
                if read_bytes(path, self.replacement.len(), &SessionControl::default())
                    .is_ok_and(|current| current == self.replacement)
                {
                    let restored = match backup {
                        Some(backup) => backup.rename(path),
                        None => fs::remove_file(path).map_err(SessionError::from),
                    };
                    restored.map_err(|restore| {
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
