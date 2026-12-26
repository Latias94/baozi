use std::collections::{BTreeMap, BTreeSet};

use baozi_eval::preview::{PreviewLayout, PreviewMode, PreviewReport};
use serde_json::{Value, json};

use crate::artifact::{self, StagedArtifacts};
use crate::audit::Evaluation;
use crate::build::RunOptions;
use crate::error::invalid;
use crate::history::{
    HeadManifest, encode_revision, find_revision, load_commit, read_commit_revision, read_revision,
};
use crate::store::{Maintenance, valid_id};
use crate::{
    ArtifactRole, BuildOutputs, ChangedParts, QueryKind, RenderQuery, SessionArtifactRef,
    SessionControl, SessionError, SessionErrorKind, SessionReceipt, audit::PreparedScene, registry,
};

impl Evaluation<'_, '_> {
    pub(crate) fn query(&self, request: QueryKind) -> Result<SessionReceipt, SessionError> {
        let mut receipt = SessionReceipt::new(self.head.public.clone());
        receipt.data = match request {
            QueryKind::Describe { op } => registry::describe_with_host(op.as_deref(), self.host)?,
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
                        "template_detach_reason": revision.template_detach_reason(),
                        "locked_file_count": revision.asset_lock.relative_paths().count(),
                    })
                } else {
                    serde_json::json!({ "recipe_rev": null, "template_attached": false, "template_detach_reason": "no_recipe" })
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
                // Some older revisions hashed the same recipe with different native inputs.
                let equal = old.revision_id() == new.revision_id()
                    || match (&old_revision, &new_revision) {
                        (Some(old), Some(new)) if old == new => {
                            encode_revision(old)? == encode_revision(new)?
                        }
                        _ => false,
                    };
                serde_json::json!({ "equal": equal, "against": old.revision_id(), "recipe_rev": new.revision_id() })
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
            QueryKind::Render(request) => return self.query_render(request, receipt),
        };
        Ok(receipt)
    }

    fn query_render(
        &self,
        request: RenderQuery,
        mut receipt: SessionReceipt,
    ) -> Result<SessionReceipt, SessionError> {
        let (config, inspection) = request.preview_options()?;
        let pose = request.pose_request()?;
        let selected = find_revision(self.store, self.head, &request.revision)?;
        let id = selected
            .revision_id()
            .ok_or_else(|| not_found("selected history state has no recipe"))?;
        let (revision, mut inputs) =
            read_commit_revision(self.store, selected.record.as_ref())?.expect("presence checked");
        let result = (|| {
            let build = self.compile_locked(&revision, false)?;
            let mut prepared = PreparedScene::new(build, Default::default());
            self.prepare_scene(&mut prepared, &pose, false)?;
            if config.mode == PreviewMode::Contact
                || (config.mode != PreviewMode::Depth && config.show_vlm_hud)
            {
                prepared.contacts = Some(self.analyze_contacts(&prepared, &Default::default())?);
            }
            let preview = self.render_preview(&mut prepared, config, &inspection, false)?;
            let meters_per_unit = prepared
                .build
                .scene
                .space
                .unit_scale_to_meters
                .unwrap_or(1.0);
            receipt.data = preview_summary(&request, id, meters_per_unit, &preview.report)?;
            let warning = inspection
                .section_plane
                .and_then(|plane| plane.outside_bounds(&preview.report.coverage, meters_per_unit));
            receipt.data["diagnostics"] = warning.map_or_else(
                || json!([]),
                |warning| {
                    let mut entry = json!(warning);
                    entry["message"] = json!(warning.to_string());
                    json!([entry])
                },
            );
            receipt.build_key = Some(prepared.build.build_key);
            let png = self.host.encode_png(&preview.image)?;
            if png.len() > self.budget.max_artifact_bytes {
                return Err(SessionError::new(
                    SessionErrorKind::BudgetExceeded,
                    "preview exceeds the artifact byte budget",
                ));
            }
            self.control.check()?;
            if !self.dry_run && !self.store.is_read_only() && self.budget.max_ephemeral_pins != 0 {
                inputs.merge(prepared.build.input_protection);
                let mut artifacts = StagedArtifacts::default();
                artifacts.add_source_revision(id);
                artifacts.push(
                    self.budget,
                    ArtifactRole::Preview,
                    "preview.png".into(),
                    png.clone(),
                )?;
                receipt.artifacts = artifacts.stage(
                    self.store,
                    &self.head.public.store_instance_id,
                    &inputs,
                    false,
                )?;
                self.pin_outputs(&mut receipt)?;
            }
            receipt.preview_png = Some(png);
            Ok(())
        })();
        match result {
            Ok(()) => Ok(receipt),
            Err(error) => self.rejected(&mut receipt, error),
        }
    }
}

fn preview_summary(
    request: &RenderQuery,
    id: &str,
    meters_per_unit: f64,
    report: &PreviewReport,
) -> Result<Value, SessionError> {
    let (mode, shading) = request.resolve_render_style()?;
    let coverage = &report.coverage;
    let bounds = coverage
        .bounds_min
        .zip(coverage.bounds_max)
        .map(|(min, max)| {
            let to_mm = |value| value * meters_per_unit * 1000.0;
            let extents = std::array::from_fn::<_, 3, _>(|axis| to_mm(max[axis] - min[axis]));
            json!({"min_mm": min.map(to_mm), "max_mm": max.map(to_mm), "extents_mm": extents})
        });
    let layout = match report.layout {
        PreviewLayout::Quad => "quad",
        PreviewLayout::OrthoQuad => "ortho-quad",
        PreviewLayout::Single(_) => "single",
        _ => "unknown",
    };
    Ok(json!({
        "recipe_rev": id, "bounds": bounds, "mode": mode, "layout": layout,
        "shading": shading,
        "view": (layout == "single").then(|| request.view.unwrap_or(crate::RenderView::Iso)),
        "camera": "orthographic", "width": report.width, "height": report.height,
        "coverage": {
            "covered_pixel_count": coverage.covered_pixel_count,
            "total_pixel_count": coverage.total_pixel_count,
            "backfacing_pixel_count": coverage.backfacing_pixel_count,
            "section_cap_pixels": coverage.section_cap_pixels,
        },
        "panels": report.panels.iter().map(|panel| json!({
            "view": panel.view.label().to_ascii_lowercase(), "covered_pixels": panel.covered_pixels,
        })).collect::<Vec<_>>(),
    }))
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
