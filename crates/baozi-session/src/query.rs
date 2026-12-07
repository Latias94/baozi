use std::collections::{BTreeMap, BTreeSet};

use crate::artifact;
use crate::audit::Evaluation;
use crate::build::RunOptions;
use crate::error::invalid;
use crate::history::{HeadManifest, find_revision, load_commit, read_revision};
use crate::store::{Maintenance, valid_id};
use crate::{
    BuildOutputs, ChangedParts, QueryKind, SessionArtifactRef, SessionControl, SessionError,
    SessionErrorKind, SessionReceipt, registry,
};

impl Evaluation<'_, '_> {
    pub(crate) fn query(&self, request: QueryKind) -> Result<SessionReceipt, SessionError> {
        let mut receipt = SessionReceipt::new(self.head.public.clone());
        receipt.data = match request {
            QueryKind::Describe { op } => registry::describe(op.as_deref())?,
            QueryKind::Summary { revision } => {
                let selected = find_revision(self.store, self.head, &revision)?;
                let recipe_rev = selected.revision_id();
                let revision = read_revision(self.store, recipe_rev)?;
                if let Some(revision) = revision {
                    let recipe = revision.recipe(&self.budget.model)?;
                    serde_json::json!({
                        "recipe_rev": recipe_rev,
                        "recipe_digest": revision.recipe_digest,
                        "name": recipe.name,
                        "defs": recipe.defs.len(),
                        "roots": recipe.roots.len(),
                        "materials": recipe.materials.len(),
                        "textures": recipe.textures.len(),
                        "skeletons": recipe.skeletons.len(),
                        "animations": recipe.animations.len(),
                        "motions": recipe.motions.len(),
                        "template_attached": revision.template_attached(),
                        "locked_file_count": revision.asset_lock.relative_paths().count(),
                    })
                } else {
                    serde_json::json!({ "recipe_rev": null })
                }
            }
            QueryKind::Inspect { revision, def } => {
                let selected = find_revision(self.store, self.head, &revision)?;
                let revision = read_revision(self.store, selected.revision_id())?
                    .ok_or_else(|| not_found("selected history state has no recipe"))?;
                let recipe = revision.recipe(&self.budget.model)?;
                if let Some(name) = def {
                    let definition = recipe
                        .defs
                        .get(&name)
                        .ok_or_else(|| not_found(format!("unknown definition {name:?}")))?;
                    serde_json::json!({ "name": name, "definition": definition })
                } else {
                    serde_json::json!({ "recipe": recipe, "revision": revision })
                }
            }
            QueryKind::Diff { against, revision } => {
                let old = find_revision(self.store, self.head, &against)?;
                let new = find_revision(self.store, self.head, &revision)?;
                let old_revision = read_revision(self.store, old.revision_id())?;
                let new_revision = read_revision(self.store, new.revision_id())?;
                receipt.changed_parts = Some(ChangedParts::between(
                    old_revision.as_ref(),
                    new_revision.as_ref(),
                    &self.budget.model,
                )?);
                serde_json::json!({ "equal": old.revision_id() == new.revision_id(), "against": old.revision_id(), "recipe_rev": new.revision_id() })
            }
            QueryKind::Lint {
                revision,
                verify,
                delivery,
            } => {
                let selected = find_revision(self.store, self.head, &revision)?;
                let id = selected
                    .revision_id()
                    .ok_or_else(|| not_found("selected history state has no recipe"))?;
                let revision = read_revision(self.store, Some(id))?.expect("presence checked");
                let outputs = BuildOutputs {
                    delivery,
                    ..BuildOutputs::default()
                };
                let result = match self
                    .compile_locked(&revision, verify.strict)
                    .and_then(|build| {
                        self.evaluate(
                            build,
                            &revision,
                            id,
                            RunOptions {
                                outputs: &outputs,
                                verify: &verify,
                                lint: true,
                                summarize_spatial: true,
                                bzi_budget: None,
                            },
                        )
                    }) {
                    Ok(result) => result,
                    Err(error) => return self.rejected(&mut receipt, error),
                };
                result.audit.list_in(&mut receipt, None, None);
                receipt.gate_failures = result.gate_failures;
                receipt.build_key = Some(result.build_key);
                result.data
            }
            QueryKind::ReadArtifact {
                store_instance_id,
                artifact_id,
                offset,
                max_bytes,
            } => {
                if store_instance_id != self.head.public.store_instance_id {
                    return Err(SessionError::new(
                        SessionErrorKind::StoreInstanceMismatch,
                        "artifact belongs to a different store generation",
                    ));
                }
                let result = lookup_artifacts(self.store, self.head, &[artifact_id], self.control)?;
                receipt.artifact_chunk =
                    Some(artifact::chunk(self.store, &result[0], offset, max_bytes)?);
                receipt.artifacts = result;
                serde_json::Value::Null
            }
        };
        Ok(receipt)
    }
}

pub(crate) fn lookup_artifacts(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    ids: &[String],
    control: &SessionControl,
) -> Result<Vec<SessionArtifactRef>, SessionError> {
    if ids.iter().any(|id| !valid_id(id)) {
        return Err(invalid("malformed artifact handle"));
    }
    let mut remaining: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    if remaining.len() != ids.len() {
        return Err(invalid("duplicate artifact handle"));
    }
    let mut found = BTreeMap::new();
    let mut seq = head.public.commit_seq;
    let mut cursor = head.public.head_commit.clone();
    while !remaining.is_empty() {
        control.check()?;
        let Some(id) = cursor else {
            break;
        };
        let commit = load_commit(store, head, &id, seq)?;
        for artifact in commit.artifacts {
            collect_artifact(artifact, head, &mut remaining, &mut found)?;
        }
        seq -= 1;
        cursor = commit.parent_commit;
    }
    if !remaining.is_empty() {
        let pins = {
            let _guard = store.commit(false, control)?;
            store.pins(&head.public.store_instance_id)?
        };
        for artifact in pins {
            collect_artifact(artifact, head, &mut remaining, &mut found)?;
        }
    }
    ids.iter()
        .map(|id| {
            found
                .remove(id)
                .ok_or_else(|| not_found("artifact is not retained in this generation"))
        })
        .collect()
}

fn collect_artifact(
    artifact: SessionArtifactRef,
    head: &HeadManifest,
    remaining: &mut BTreeSet<&str>,
    found: &mut BTreeMap<String, SessionArtifactRef>,
) -> Result<(), SessionError> {
    if remaining.remove(artifact.artifact_id.as_str()) {
        artifact.validate_handle(&head.public.store_instance_id)?;
        found.insert(artifact.artifact_id.clone(), artifact);
    }
    Ok(())
}

fn not_found(message: impl std::fmt::Display) -> SessionError {
    SessionError::new(SessionErrorKind::NotFound, message)
}
