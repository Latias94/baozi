use std::collections::BTreeMap;
use std::path::Path;

use baozi_model::recipe::text::{
    FsModuleResolver, ParsedBziRecipe, format_source_bzi_with_control,
};
use serde_json::value::to_raw_value;

use crate::audit::Evaluation;
use crate::disk_recipe::{
    Capture, DiskRecipeObservation, DiskRecipeSnapshot, DiskWrite, SavedWorkspace, SourceBatch,
    TreeBase, WorkspaceTree, disk_changed, entry_name, relative_path, workspace,
};
use crate::edit::{EditCandidate, WorkspaceSource, apply_ops_with_control};
use crate::error::invalid;
use crate::history::read_revision;
use crate::revision::{BziBudget, bzi_control};
use crate::{
    CheckoutRecipeFormat, DiskRecipeBinding, DiskRecipeDiagnostic, EditOp, EditRequest,
    SessionError, SessionErrorKind,
};

use super::{Candidate, CommitRecord, RecipeErrorFormatter};

pub(super) struct WorkspaceEdit<'a> {
    pub(super) entry: &'a Path,
    pub(super) binding: Option<&'a DiskRecipeBinding>,
    pub(super) capture_disk: bool,
}

pub(super) struct WorkspacePublication {
    pub(super) tree: WorkspaceTree,
    pub(super) write: DiskWrite,
}

impl WorkspaceEdit<'_> {
    pub(super) fn apply(
        &self,
        eval: &Evaluation<'_, '_>,
        edit: &EditRequest,
        previous: Option<&CommitRecord>,
        prior_revision: Option<&crate::RecipeRevision>,
        budget: &mut BziBudget,
        format_error: Option<&RecipeErrorFormatter<'_>>,
    ) -> Result<(Option<EditCandidate>, WorkspacePublication), SessionError> {
        let entry = self.entry;
        let file = entry_name(entry);
        let control = eval.control;
        let limit = eval.budget.model.max_recipe_bytes;
        let files = workspace(entry)?;
        let prior = previous
            .and_then(|record| matching_tree(record, entry))
            .map(|tree| tree.load(eval.store))
            .transpose()?;
        let prior = prior.as_ref();
        let mut capture = Capture::new(&files, eval.budget, control);
        let writes_modules = edit
            .ops
            .iter()
            .any(|op| matches!(op, EditOp::WriteModule { .. }));
        let batch = writes_modules
            .then(|| SourceBatch::new(&files, &edit.ops, limit, control))
            .transpose()?;
        if let Some(batch) = &batch {
            if eval
                .head
                .disk_recipe
                .as_ref()
                .is_some_and(|binding| binding.entry != entry)
            {
                return Err(invalid(
                    "write_module requires the authorized entry to match its disk binding",
                ));
            }
            capture.use_overlay(&batch.overlay);
        }
        let entry_before = capture.entry_text(entry)?;
        let replacing = edit
            .ops
            .iter()
            .any(|op| matches!(op, EditOp::ReplaceRecipe { .. }));
        let prior_entry = prior
            .and_then(|tree| tree.sources.get(&file))
            .map(Vec::as_slice)
            .or_else(|| {
                prior_revision
                    .and_then(|revision| revision.template_bzi_source.as_deref())
                    .map(str::as_bytes)
            });
        if !self.capture_disk
            && !writes_modules
            && prior_entry.is_some_and(|source| source != entry_before)
        {
            // Refresh and mutation use separate locks. Do not replace an intervening save.
            if !replacing {
                return Err(disk_changed());
            }
            self.check_pending_disk(eval)?;
        }
        let mut written = self
            .binding
            .into_iter()
            .flat_map(|binding| binding.written_paths.iter())
            .chain(
                prior
                    .into_iter()
                    .flat_map(|tree| tree.binding.written_paths.iter()),
            )
            .chain(batch.iter().flat_map(|batch| &batch.written))
            .filter(|id| *id != &file)
            .cloned()
            .collect::<Vec<_>>();
        written.sort_unstable();
        written.dedup();
        let params = self
            .binding
            .map_or(&[][..], |binding| binding.params.as_slice());
        let expand_disk = self.capture_disk || writes_modules;
        let (replacement, parsed) = if expand_disk {
            let disk_source = batch
                .as_ref()
                .and_then(|batch| batch.overlay.get(entry))
                .map_or(entry_before.as_slice(), |text| text.as_bytes());
            let prepared = parse_disk(&capture, entry, disk_source, params, eval);
            if let Some(module_batch) = &batch {
                if let Err(error) = &prepared
                    && (edit.ops.len() != 1
                        || error.bzi_diagnostic.is_none()
                        || capture.imports_overlay(entry, &entry_before, self.binding)?)
                {
                    return Err(error.clone());
                }
                // Source-only modules have no call sites to evaluate. Verify their syntax before writing.
                for (path, text) in &module_batch.overlay {
                    if path == entry || capture.used(path) {
                        continue;
                    }
                    let id = relative_path(files.root_dir(), path)?;
                    format_source_bzi_with_control(
                        text,
                        &eval.budget.model,
                        &eval.budget.text_parse_budget(),
                        bzi_control(control),
                    )
                    .map_err(|error| {
                        diagnostic_error(DiskRecipeDiagnostic::from_disk_error(&id, error, control))
                    })?;
                }
                if prepared.is_err() {
                    drop(capture);
                    let mut batch = batch.expect("module batch");
                    batch.write.watch_entry(entry, &entry_before, control)?;
                    let mut tree = prior
                        .cloned()
                        .unwrap_or_else(|| WorkspaceTree::empty(entry));
                    if tree.binding.fingerprint.is_empty() {
                        tree.sources.insert(file.clone(), entry_before);
                    }
                    for (path, text) in &batch.overlay {
                        tree.sources.insert(
                            relative_path(files.root_dir(), path)?,
                            text.as_bytes().to_vec(),
                        );
                    }
                    if tree
                        .sources
                        .values()
                        .try_fold(limit, |remaining, text| remaining.checked_sub(text.len()))
                        .is_none()
                    {
                        return Err(SessionError::new(
                            SessionErrorKind::BudgetExceeded,
                            "workspace source bytes exceed the recipe budget",
                        ));
                    }
                    tree.binding.written_paths = written;
                    if !tree.binding.fingerprint.is_empty() {
                        tree.update_fingerprint(control)?;
                    }
                    batch.write.preserve_originals(&mut tree)?;
                    return Ok((
                        None,
                        WorkspacePublication {
                            tree,
                            write: batch.write,
                        },
                    ));
                }
                self.check_pending_disk(eval)?;
            }
            let (source, parsed) = prepared?;
            let replacement = EditOp::ReplaceRecipe {
                recipe: to_raw_value(source).map_err(invalid)?,
                params: BTreeMap::new(),
                refresh_assets: edit.ops.iter().any(|op| {
                    matches!(
                        op,
                        EditOp::ReplaceRecipe {
                            refresh_assets: true,
                            ..
                        }
                    )
                }),
            };
            (Some([replacement]), Some(parsed))
        } else {
            (None, None)
        };
        let use_disk_template = expand_disk || edit.ops.iter().any(EditOp::has_bzi_payload);
        let source = WorkspaceSource {
            resolver: &capture,
            parsed: parsed.into(),
            persist_overrides: !expand_disk,
        };
        let ops = replacement
            .as_ref()
            .map_or(edit.ops.as_slice(), |ops| ops.as_slice());
        let mut candidate = apply_ops_with_control(
            prior_revision,
            ops,
            eval.budget,
            format_error,
            budget,
            bzi_control(control),
            Some(&source),
        )?;
        let template_touched = use_disk_template
            || edit
                .ops
                .iter()
                .any(|op| matches!(op, EditOp::SetParam { .. }));
        let template = candidate.template_bzi_source.as_deref();
        let mut tree = if let Some(prior) =
            prior.filter(|_| !template_touched && template.is_some())
        {
            // A compile profile change leaves the authored source and its CLI overrides intact.
            prior.clone()
        } else {
            let expanded;
            let source = match template {
                Some(source) => source,
                None => {
                    let mut limits = eval.budget.text_parse_budget();
                    limits.max_formatted_bytes = limits.max_formatted_bytes.min(limit);
                    expanded =
                        budget.format_expanded(&candidate.recipe, &limits, bzi_control(control))?;
                    &expanded
                }
            };
            let params = if expand_disk { params } else { &[] };
            let mut tree =
                capture.into_tree(entry, source, params, &written, template.is_some())?;
            if let Some(prior) = prior {
                tree.originals.clone_from(&prior.originals);
            }
            tree
        };
        if template.is_some() {
            candidate.bzi_modules = tree.modules()?;
        }
        if self.capture_disk
            && let Some(binding) = self.binding
            && !tree.matches_observation(binding, control)?
        {
            return Err(disk_changed());
        }
        let mut write = match batch {
            Some(batch) => batch.write,
            None => DiskWrite::new(&files, limit)?,
        };
        write.include_tree(&tree, TreeBase::Edit(&entry_before), control)?;
        write.preserve_originals(&mut tree)?;
        Ok((Some(candidate), WorkspacePublication { tree, write }))
    }

    fn check_pending_disk(&self, eval: &Evaluation<'_, '_>) -> Result<(), SessionError> {
        if let Some(binding) = self
            .binding
            .filter(|binding| !binding.fingerprint.is_empty())
            && matches!(
                DiskRecipeSnapshot::observe(self.entry, Some(binding), eval.budget, eval.control)?,
                DiskRecipeObservation::Changed(_)
            )
        {
            return Err(disk_changed());
        }
        Ok(())
    }
}

fn parse_disk<'a>(
    capture: &Capture<'_>,
    entry: &Path,
    bytes: &'a [u8],
    params: &[(String, String)],
    eval: &Evaluation<'_, '_>,
) -> Result<(&'a str, ParsedBziRecipe), SessionError> {
    let source = std::str::from_utf8(bytes)
        .map_err(|error| diagnostic_error(Ok(DiskRecipeDiagnostic::invalid_utf8(entry, error))))?;
    let parsed = capture
        .parse(source, params, eval.budget)
        .map_err(|error| {
            diagnostic_error(DiskRecipeDiagnostic::from_disk_error(
                &entry_name(entry),
                error,
                eval.control,
            ))
        })?;
    Ok((source, parsed))
}

fn diagnostic_error(diagnostic: Result<DiskRecipeDiagnostic, SessionError>) -> SessionError {
    match diagnostic {
        Ok(diagnostic) => {
            let mut error = SessionError::new(SessionErrorKind::InvalidRecipe, &diagnostic.message);
            error.bzi_diagnostic = Some(Box::new(diagnostic));
            error
        }
        Err(error) => error,
    }
}

fn matching_tree<'a>(record: &'a CommitRecord, entry: &Path) -> Option<&'a SavedWorkspace> {
    record
        .workspace
        .as_ref()
        .filter(|tree| tree.binding.entry == entry)
}

pub(super) fn restore_workspace(
    eval: &Evaluation<'_, '_>,
    entry: &Path,
    previous: Option<&CommitRecord>,
    candidate: &Candidate,
) -> Result<WorkspacePublication, SessionError> {
    let parent = entry
        .parent()
        .filter(|parent| parent.is_absolute())
        .ok_or_else(|| invalid("workspace requires an absolute recipe directory"))?;
    if eval
        .head
        .disk_recipe
        .as_ref()
        .is_some_and(|binding| binding.entry != entry)
    {
        return Err(disk_changed());
    }
    let files = FsModuleResolver::new(parent);
    let current = latest_workspace_tree(eval, previous, entry)?;
    let current = current.as_ref();
    let mut wanted = match candidate
        .workspace
        .as_ref()
        .filter(|tree| tree.binding.entry == entry)
    {
        Some(tree) => tree.load(eval.store)?,
        _ => match read_revision(eval.store, candidate.recipe_rev.as_deref())? {
            Some(revision) => {
                // Legacy revisions don't have sibling bytes. Their expanded graph is portable.
                let text = revision.checkout_with_format(
                    revision.template_bzi_source.is_some() && revision.bzi_modules.is_none(),
                    CheckoutRecipeFormat::Bzi,
                    &eval.budget.model,
                    eval.budget.model.max_recipe_bytes,
                )?;
                let mut tree = WorkspaceTree::empty(entry);
                tree.sources.insert(entry_name(entry), text);
                tree.update_fingerprint(eval.control)?;
                tree
            }
            None => genesis_sources(current, entry, &files, eval)?,
        },
    };
    let mut write = DiskWrite::new(&files, eval.budget.model.max_recipe_bytes)?;
    write.include_tree(&wanted, TreeBase::History(current), eval.control)?;
    write.restore_extras(current, &wanted, eval.control)?;
    if let Some(current) = current {
        write.protect_history(current, eval.budget, eval.control)?;
    } else {
        write.protect_unbound_entry(
            entry,
            eval.head.disk_recipe.as_ref(),
            eval.budget,
            eval.control,
        )?;
    }
    // A restored snapshot owns exactly the paths tracked at the target commit.
    if wanted.sources.is_empty() {
        wanted.binding.fingerprint.clear();
    }
    Ok(WorkspacePublication {
        tree: wanted,
        write,
    })
}

fn latest_workspace_tree(
    eval: &Evaluation<'_, '_>,
    previous: Option<&CommitRecord>,
    entry: &Path,
) -> Result<Option<WorkspaceTree>, SessionError> {
    let Some(mut record) = previous.cloned() else {
        return Ok(None);
    };
    loop {
        eval.control.check()?;
        if let Some(tree) = matching_tree(&record, entry) {
            return tree.load(eval.store).map(Some);
        }
        // Stop if an intervening commit explicitly cleared or switched bindings.
        if matches!(
            record.binding_intent,
            Some(crate::history::BindingIntent::Clear)
        ) || record
            .workspace
            .as_ref()
            .is_some_and(|tree| tree.binding.entry != entry)
            || matches!(
                &record.binding_intent,
                Some(crate::history::BindingIntent::Set(b)) if b.entry != entry
            )
        {
            return Ok(None);
        }
        let Some(parent_id) = record.parent_commit.as_deref() else {
            return Ok(None);
        };
        let Some(parent_seq) = record.commit_seq.checked_sub(1) else {
            return Ok(None);
        };
        record = crate::history::load_commit(eval.store, eval.head, parent_id, parent_seq)?;
    }
}

fn genesis_sources(
    current: Option<&WorkspaceTree>,
    entry: &Path,
    files: &FsModuleResolver,
    eval: &Evaluation<'_, '_>,
) -> Result<WorkspaceTree, SessionError> {
    let Some(current) = current else {
        return Ok(WorkspaceTree::empty(entry));
    };
    let mut tree = current.clone();
    for (id, original) in std::mem::take(&mut tree.originals) {
        match original {
            Some(bytes) => {
                tree.sources.insert(id, bytes);
            }
            None => {
                tree.sources.remove(&id);
            }
        }
    }
    let file = entry_name(entry);
    let mut wanted = WorkspaceTree::empty(entry);
    if let Some(bytes) = tree.sources.remove(&file) {
        if let Ok(root) = std::str::from_utf8(&bytes) {
            let overlay = tree
                .sources
                .iter()
                .filter_map(|(id, bytes)| {
                    let text = std::str::from_utf8(bytes).ok()?;
                    Some((files.root_dir().join(id), text.to_owned()))
                })
                .collect();
            let mut capture = Capture::new(files, eval.budget, eval.control);
            capture.use_overlay(&overlay);
            if capture.parse(root, &[], eval.budget).is_ok() {
                let restored = capture.into_tree(entry, root, &[], &[], true)?;
                if !restored
                    .sources
                    .keys()
                    .any(|id| current.originals.get(id) == Some(&None))
                {
                    return Ok(restored);
                }
            }
        }
        eval.control.check()?;
        wanted.sources.insert(file, bytes);
    }
    Ok(wanted)
}
