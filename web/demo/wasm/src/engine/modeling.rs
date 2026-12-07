#![forbid(unsafe_code)]
//! Session-backed `.bzi 1` authoring for the workbench.

use std::collections::BTreeMap;

use baozi::model::recipe::ParamValue;
use baozi::model::recipe::text::{TextParseBudget, format_source_bzi};
use baozi::session::{
    BaoziSessionHost, BuildOutputs, CheckoutRecipeFormat, CheckoutRecipeSpec, DeliveryCompression,
    EditOp, EditRequest, ExpectedHead, ExportSpec, GateFailure, HistoryLogEntry, HistoryRequest,
    MemoryStore, QueryKind, RecipeRevision, RenderClipPlane, RenderMode, RenderSpec, RenderView,
    RevisionTarget, Session, SessionBudget, SessionControl, SessionError, SessionErrorKind,
    SessionHead, SessionReceipt, SessionRequest, UndoTarget,
};
use baozi::{
    CustomPropertiesOptions, ImportLimits, ImportMode, ImportOptions, ImportReport, Importer,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

mod diagnostics;
pub use diagnostics::{BziDiagnosticDto, BziParamDto, CheckBziDto};
use diagnostics::{check, params, with_diagnostics};

use super::{WorkbenchSession, inspect::SceneInspectionDto};

const GLB: &str = "preview.glb";
const BZI: &str = "model.bzi";
const PNG: &str = "preview.png";
// Canonical history retains recipes only. Each preview is built in a disposable store.
const MAX_HISTORY_COMMITS: u64 = 16;

#[derive(Debug, Serialize)]
pub struct ModelingOutcome {
    pub head: SessionHead,
    pub recipe_digest: Option<String>,
    pub source: String,
    pub params: Vec<BziParamDto>,
    pub can_undo: bool,
    pub history_truncated: bool,
    pub genesis: bool,
    pub inspection: Option<SceneInspectionDto>,
    #[serde(skip)]
    pub preview_glb: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct ModelingFailure {
    pub message: String,
    pub error_kind: String,
    pub diagnostics: Vec<BziDiagnosticDto>,
    pub gate_failures: Vec<GateFailure>,
    pub head: Option<Box<SessionHead>>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct ModelingPngOptions {
    mode: RenderMode,
    view: Option<RenderView>,
    studio_ibl: Option<bool>,
    focus_part: Option<String>,
    ghost_alpha: Option<f64>,
    clip_plane: Option<RenderClipPlane>,
}

fn png_render_spec(options: &str) -> Result<RenderSpec, String> {
    let options: ModelingPngOptions = if options.trim_start().starts_with('{') {
        serde_json::from_str(options).map_err(|err| err.to_string())?
    } else {
        let mode = match options {
            "clay" => RenderMode::Clay,
            "shaded" => RenderMode::Shaded,
            "normals" => RenderMode::Normals,
            "part_id" => RenderMode::PartId,
            _ => return Err(format!("unknown preview style {options:?}")),
        };
        ModelingPngOptions {
            mode,
            ..Default::default()
        }
    };
    Ok(RenderSpec {
        filename: PNG.into(),
        mode: options.mode,
        view: Some(options.view.unwrap_or(RenderView::Iso)),
        size: Some(512),
        show_grid: None,
        show_overlay: None,
        ssao: None,
        show_dimensions: None,
        studio_ibl: options.studio_ibl,
        focus_part: options.focus_part,
        ghost_alpha: options.ghost_alpha,
        clip_plane: options.clip_plane,
    })
}

impl WorkbenchSession {
    pub fn check_bzi(&self, source: &str) -> CheckBziDto {
        let report = check(source, &BTreeMap::new());
        CheckBziDto {
            passed: report.passed(),
            diagnostics: report.diagnostics.into_iter().map(Into::into).collect(),
            dropped_diagnostics: report.dropped_diagnostics,
            max_dropped_severity: report.max_dropped_severity,
            lowered_digest: report.lowered_digest,
            params: params(source),
        }
    }

    pub fn format_bzi(&self, source: &str) -> Result<String, String> {
        let budget = SessionBudget::default();
        format_source_bzi(
            source,
            &budget.model,
            &TextParseBudget::for_model(&budget.model),
        )
        .map_err(|err| err.to_string())
    }

    pub fn apply_bzi(
        &mut self,
        source: &str,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        let op = call.replace(source, BTreeMap::new())?;
        self.edit_model(&call, op.clone(), op, Some(source))
            .map_err(|err| with_diagnostics(err, source, &BTreeMap::new()))
    }

    pub fn set_bzi_param(
        &mut self,
        name: &str,
        value_json: &str,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        // Decode through the session operation to preserve numeric lexemes and typed parameters.
        let value: &RawValue = serde_json::from_str(value_json).map_err(|err| call.invalid(err))?;
        #[derive(Serialize)]
        struct WireParam<'a> {
            op: &'static str,
            name: &'a str,
            value: &'a RawValue,
        }
        let wire = WireParam {
            op: "set_param",
            name,
            value,
        };
        let json = serde_json::to_string(&wire).map_err(|err| call.invalid(err))?;
        let op: EditOp = serde_json::from_str(&json).map_err(|err| call.invalid(err))?;
        let EditOp::SetParam { name, mut value } = op else {
            return Err(call.invalid("invalid parameter operation"));
        };
        if let ParamValue::Int(n) = value
            && let Ok(n) = u64::try_from(n)
            && params(&self.modeling_source)
                .iter()
                .any(|param| param.name == name && param.kind == "uint")
        {
            value = ParamValue::Uint(n);
        }
        let overrides = BTreeMap::from([(name.clone(), value.clone())]);
        let mut baseline = call.revision(RevisionTarget::Head)?;
        baseline.param_overrides.insert(name.clone(), value.clone());
        let staged = call.replace_revision(baseline)?;
        self.edit_model(&call, EditOp::SetParam { name, value }, staged, None)
            .map_err(|err| with_diagnostics(err, &self.modeling_source, &overrides))
    }

    pub fn undo_bzi(
        &mut self,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        let history = call.history()?;
        let undo = history.first().and_then(|entry| entry.undo_target.as_ref());
        if !self.can_restore(undo) {
            return Err(call.error(
                "not_found",
                "There is no earlier state in this history window.",
            ));
        }
        let (target, can_undo) = match undo {
            Some(UndoTarget::Commit(id)) => {
                let entry = history
                    .iter()
                    .find(|entry| &entry.commit_id == id)
                    .ok_or_else(|| call.internal("missing undo commit"))?;
                (
                    RevisionTarget::Commit(id.clone()),
                    self.can_restore(entry.undo_target.as_ref()),
                )
            }
            _ => (RevisionTarget::Genesis, false),
        };
        let request = HistoryRequest::Undo {
            request_id: call.request_id.clone(),
            expected_head: call.expected.clone(),
            message: None,
        };
        self.restore_model(&call, request, target, can_undo)
    }

    pub fn rollback_bzi(
        &mut self,
        target_commit: &str,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        let target = RevisionTarget::Commit(target_commit.into());
        let request = HistoryRequest::Rollback {
            request_id: call.request_id.clone(),
            expected_head: call.expected.clone(),
            target: target.clone(),
            message: None,
        };
        self.restore_model(&call, request, target, true)
    }

    /// Renders the committed recipe using a JSON options object or a legacy style name.
    pub fn render_bzi_preview_png(&mut self, options: &str) -> Result<Vec<u8>, String> {
        let render = png_render_spec(options)?;
        let call = self.modeling_call(None).map_err(|err| err.message)?;
        let op = call
            .revision(RevisionTarget::Head)
            .and_then(|revision| call.replace_revision(revision))
            .map_err(|err| err.message)?;
        let scratch = ModelingCall::scratch().map_err(|err| err.message)?;
        let receipt = scratch
            .edit(
                op,
                BuildOutputs {
                    renders: vec![render],
                    ..BuildOutputs::default()
                },
            )
            .map_err(|err| err.message)?;
        scratch.read(&receipt, PNG).map_err(|err| err.message)
    }

    pub fn reset_bzi_session(&mut self) {
        self.modeling_session = None;
        self.modeling_source.clear();
        self.modeling_history_truncated = false;
    }

    /// Sets import limits for subsequent model previews.
    pub fn set_model_preview_limits(&mut self, limits: ImportLimits) {
        self.modeling_preview_limits = Some(limits);
    }

    /// Returns the editor text associated with the last committed model.
    pub fn modeling_source(&self) -> &str {
        &self.modeling_source
    }

    fn modeling_call(
        &mut self,
        expected_json: Option<&str>,
    ) -> Result<ModelingCall, ModelingFailure> {
        let session = self
            .modeling_session
            .get_or_insert_with(new_model_session)
            .clone();
        let call = ModelingCall::new(session)?;
        if let Some(json) = expected_json {
            let expected = if let Ok(head) = serde_json::from_str::<SessionHead>(json) {
                head.expected()
            } else {
                let exact = serde_json::from_str(json).map_err(|err| call.invalid(err))?;
                if !matches!(exact, ExpectedHead::Exact { .. }) {
                    return Err(call.invalid("modeling requires an exact head token"));
                }
                exact
            };
            if expected != call.expected {
                return Err(call.error("head_conflict", "The model HEAD has changed."));
            }
        }
        Ok(call)
    }

    fn can_restore(&self, target: Option<&UndoTarget>) -> bool {
        match target {
            Some(UndoTarget::Commit(_)) => true,
            Some(UndoTarget::Genesis) => !self.modeling_history_truncated,
            None => false,
        }
    }

    fn edit_model(
        &mut self,
        call: &ModelingCall,
        publish_op: EditOp,
        stage_op: EditOp,
        source: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let prepared = self.prepare_model(call, stage_op.clone(), source)?;
        let rotate = call.head.commit_seq >= MAX_HISTORY_COMMITS;
        let fresh = rotate.then(ModelingCall::scratch).transpose()?;
        let (publisher, op) = match &fresh {
            Some(fresh) => (fresh, stage_op),
            None => (call, publish_op),
        };
        let receipt = publisher
            .edit(op, BuildOutputs::default())
            .map_err(|err| call.at_head(err))?;
        let can_undo =
            !rotate && (!self.modeling_history_truncated || call.head.recipe_rev.is_some());
        Ok(self.install_model(
            publisher.session.clone(),
            receipt.head,
            Some(prepared),
            can_undo,
            rotate,
        ))
    }

    fn restore_model(
        &mut self,
        call: &ModelingCall,
        request: HistoryRequest,
        target: RevisionTarget,
        can_undo: bool,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let has_recipe = call.summary(target.clone())?["recipe_rev"].is_string();
        let rotate = call.head.commit_seq >= MAX_HISTORY_COMMITS;
        let fresh = rotate.then(ModelingCall::scratch).transpose()?;
        let prepared = if has_recipe {
            let op = call.replace_revision(call.revision(target)?)?;
            let prepared = self.prepare_model(call, op.clone(), None)?;
            if let Some(fresh) = &fresh {
                fresh
                    .edit(op, BuildOutputs::default())
                    .map_err(|err| call.at_head(err))?;
            }
            Some(prepared)
        } else {
            None
        };
        let new_head = fresh
            .as_ref()
            .map(|fresh| fresh.session.head(&fresh.control))
            .transpose()
            .map_err(|err| call.session_error(err))?;
        // Both the restored preview and any replacement history window are ready before CAS.
        let receipt = call.execute(SessionRequest::History(request))?;
        let (session, head) = match (fresh, new_head) {
            (Some(fresh), Some(head)) => (fresh.session, head),
            _ => (call.session.clone(), receipt.head),
        };
        Ok(self.install_model(session, head, prepared, can_undo && !rotate, rotate))
    }

    fn prepare_model(
        &self,
        call: &ModelingCall,
        op: EditOp,
        source: Option<&str>,
    ) -> Result<PreparedModel, ModelingFailure> {
        let stage = ModelingCall::scratch()?;
        let prepare = || {
            let receipt = stage.edit(op, model_outputs())?;
            let checkout =
                String::from_utf8(stage.read(&receipt, BZI)?).map_err(|err| stage.internal(err))?;
            let source = source.map_or(checkout, str::to_owned);
            let preview_glb = stage.read(&receipt, GLB)?;
            let summary = stage.summary(RevisionTarget::Head)?;
            let digest = summary["recipe_digest"]
                .as_str()
                .ok_or_else(|| stage.internal("missing recipe digest"))?;
            let max_bytes = stage.session.budget().max_artifact_bytes as u64;
            let limits = self.modeling_preview_limits.unwrap_or_else(|| {
                ImportLimits::default()
                    .with_max_file_bytes(max_bytes)
                    .with_max_total_bytes(max_bytes)
            });
            let options = ImportOptions::default()
                .with_mode(ImportMode::Lenient)
                .with_limits(limits)
                .with_option(CustomPropertiesOptions::CaptureAll);
            let report = Importer::default()
                .read_bytes_with(GLB, &preview_glb, &options)
                .map_err(|err| stage.internal(err))?;
            Ok(PreparedModel {
                params: params(&source),
                source,
                preview_glb,
                digest: digest.into(),
                report,
                limits,
            })
        };
        prepare().map_err(|err| call.at_head(err))
    }

    fn install_model(
        &mut self,
        session: Session,
        head: SessionHead,
        prepared: Option<PreparedModel>,
        can_undo: bool,
        truncated: bool,
    ) -> ModelingOutcome {
        self.modeling_session = Some(session);
        self.modeling_history_truncated |= truncated;
        let mut outcome = ModelingOutcome {
            head,
            can_undo,
            history_truncated: self.modeling_history_truncated,
            genesis: prepared.is_none(),
            recipe_digest: None,
            source: String::new(),
            params: vec![],
            inspection: None,
            preview_glb: vec![],
        };
        if let Some(model) = prepared {
            outcome.inspection = Some(self.install_scene(
                model.report,
                "bzi",
                "Baozi .bzi 1",
                BZI,
                model.source.len() as u64,
                &model.limits,
            ));
            outcome.recipe_digest = Some(model.digest);
            outcome.source = model.source;
            outcome.params = model.params;
            outcome.preview_glb = model.preview_glb;
        } else if self.format_id == "bzi" {
            self.original_scene = None;
            self.active_scene = None;
            self.format_id.clear();
            self.format_name.clear();
            self.primary_name.clear();
            self.diagnostics.clear();
            self.observations.clear();
            self.budget = None;
        }
        self.modeling_source.clone_from(&outcome.source);
        outcome
    }
}

struct PreparedModel {
    source: String,
    params: Vec<BziParamDto>,
    digest: String,
    preview_glb: Vec<u8>,
    report: ImportReport,
    limits: ImportLimits,
}

fn new_model_session() -> Session {
    Session::new(MemoryStore::new()).with_host(BaoziSessionHost)
}

struct ModelingCall {
    session: Session,
    control: SessionControl,
    head: SessionHead,
    expected: ExpectedHead,
    request_id: String,
}

impl ModelingCall {
    fn new(session: Session) -> Result<Self, ModelingFailure> {
        let control = SessionControl::default();
        let head = session
            .head(&control)
            .map_err(|err| failure(err.code(), err.message, None))?;
        Ok(Self {
            session,
            control,
            expected: head.expected(),
            request_id: format!("workbench-{}", head.commit_seq),
            head,
        })
    }

    fn scratch() -> Result<Self, ModelingFailure> {
        Self::new(new_model_session())
    }

    fn at_head(&self, mut error: ModelingFailure) -> ModelingFailure {
        error.head = Some(Box::new(self.head.clone()));
        error
    }

    fn replace(
        &self,
        source: &str,
        params: BTreeMap<String, ParamValue>,
    ) -> Result<EditOp, ModelingFailure> {
        if source.len() > self.session.budget().model.max_recipe_bytes {
            return Err(self.error(
                "budget_exceeded",
                "Model source exceeds the 4 MiB UTF-8 limit.",
            ));
        }
        let recipe = serde_json::value::to_raw_value(source).map_err(|err| self.invalid(err))?;
        Ok(EditOp::ReplaceRecipe {
            recipe,
            params,
            refresh_assets: false,
        })
    }

    fn replace_revision(&self, revision: RecipeRevision) -> Result<EditOp, ModelingFailure> {
        let template = revision
            .template_bzi_source
            .ok_or_else(|| self.internal("missing BZI template"))?;
        self.replace(&template, revision.param_overrides)
    }

    fn revision(&self, revision: RevisionTarget) -> Result<RecipeRevision, ModelingFailure> {
        let mut receipt = self.execute(SessionRequest::Query(QueryKind::Inspect {
            revision,
            def: None,
        }))?;
        serde_json::from_value(receipt.data["revision"].take()).map_err(|err| self.internal(err))
    }

    fn summary(&self, revision: RevisionTarget) -> Result<serde_json::Value, ModelingFailure> {
        Ok(self
            .execute(SessionRequest::Query(QueryKind::Summary { revision }))?
            .data)
    }

    fn history(&self) -> Result<Vec<HistoryLogEntry>, ModelingFailure> {
        let mut receipt = self.execute(SessionRequest::History(HistoryRequest::Log {
            before: None,
            limit: MAX_HISTORY_COMMITS as usize,
        }))?;
        serde_json::from_value(receipt.data["commits"].take()).map_err(|err| self.internal(err))
    }

    fn error(&self, kind: &str, message: impl std::fmt::Display) -> ModelingFailure {
        failure(kind, message, Some(Box::new(self.head.clone())))
    }

    fn invalid(&self, message: impl std::fmt::Display) -> ModelingFailure {
        self.error(SessionErrorKind::InvalidRequest.code(), message)
    }

    fn internal(&self, message: impl std::fmt::Display) -> ModelingFailure {
        self.error("artifact_readback", message)
    }

    fn session_error(&self, error: SessionError) -> ModelingFailure {
        self.error(error.code(), error.message)
    }

    fn execute(&self, request: SessionRequest) -> Result<SessionReceipt, ModelingFailure> {
        let receipt = self
            .session
            .execute(request, &self.control)
            .map_err(|err| self.session_error(err))?;
        if let Some(gate) = receipt.gate_failures.first() {
            let mut error = self.error(&gate.code, &gate.message);
            error.gate_failures = receipt.gate_failures;
            return Err(error);
        }
        Ok(receipt)
    }

    fn edit(&self, op: EditOp, outputs: BuildOutputs) -> Result<SessionReceipt, ModelingFailure> {
        let mut edit = EditRequest::new(&self.request_id, self.expected.clone(), vec![op]);
        edit.verify.strict = false;
        edit.outputs = outputs;
        let receipt = self.execute(SessionRequest::Edit(edit))?;
        if !receipt.committed {
            return Err(self.internal("edit did not commit"));
        }
        Ok(receipt)
    }

    fn read(&self, receipt: &SessionReceipt, filename: &str) -> Result<Vec<u8>, ModelingFailure> {
        let artifact = receipt
            .artifacts
            .iter()
            .find(|file| file.filename == filename)
            .ok_or_else(|| self.internal(format!("missing artifact {filename}")))?;
        self.session
            .read_artifact_bytes(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                self.session.budget().max_artifact_bytes,
                &self.control,
            )
            .map(|artifact| artifact.bytes)
            .map_err(|err| self.session_error(err))
    }
}

fn model_outputs() -> BuildOutputs {
    BuildOutputs {
        exports: vec![ExportSpec {
            filename: GLB.into(),
            format: Some("glb".into()),
            compress: Some(DeliveryCompression::None),
            ..ExportSpec::default()
        }],
        checkout_recipe: Some(CheckoutRecipeSpec {
            filename: BZI.into(),
            format: CheckoutRecipeFormat::Bzi,
            template: true,
            asset_lock_filename: None,
        }),
        ..BuildOutputs::default()
    }
}

fn failure(
    kind: &str,
    message: impl std::fmt::Display,
    head: Option<Box<SessionHead>>,
) -> ModelingFailure {
    ModelingFailure {
        error_kind: kind.into(),
        message: message.to_string(),
        head,
        diagnostics: vec![],
        gate_failures: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_options_keep_existing_defaults() {
        let expected = RenderSpec {
            filename: "preview.png".into(),
            mode: RenderMode::Clay,
            view: Some(RenderView::Iso),
            size: Some(512),
            show_grid: None,
            show_overlay: None,
            ssao: None,
            show_dimensions: None,
            studio_ibl: None,
            focus_part: None,
            ghost_alpha: None,
            clip_plane: None,
        };
        for input in ["clay", "{}"] {
            assert_eq!(png_render_spec(input).unwrap(), expected);
        }
        for (input, mode) in [
            ("shaded", RenderMode::Shaded),
            ("normals", RenderMode::Normals),
            ("part_id", RenderMode::PartId),
        ] {
            assert_eq!(png_render_spec(input).unwrap().mode, mode);
        }
    }

    #[test]
    fn png_options_forward_render_and_inspection_settings() {
        let render = png_render_spec(
            r#"{
                "mode":"shaded",
                "view":{"orbit":{"azimuth_deg":25.5,"elevation_deg":-10.25}},
                "studioIbl":true,
                "focusPart":"body",
                "ghostAlpha":0.1234567890123456,
                "clipPlane":{"normal":[0,1,0],"offset_m":0.0025}
            }"#,
        )
        .unwrap();
        assert_eq!(render.mode, RenderMode::Shaded);
        assert_eq!(
            render.view,
            Some(RenderView::Orbit {
                azimuth_deg: 25.5,
                elevation_deg: -10.25,
            })
        );
        assert_eq!(render.studio_ibl, Some(true));
        assert_eq!(render.focus_part.as_deref(), Some("body"));
        assert_eq!(render.ghost_alpha, Some(0.1234567890123456_f64));
        assert_eq!(
            render.clip_plane,
            Some(RenderClipPlane {
                normal: [0.0, 1.0, 0.0],
                offset_m: 0.0025,
            })
        );

        let partial =
            png_render_spec(r#"{"view":"front","studioIbl":false,"ghostAlpha":0}"#).unwrap();
        assert_eq!(partial.mode, RenderMode::Clay);
        assert_eq!(partial.view, Some(RenderView::Front));
        assert_eq!(partial.studio_ibl, Some(false));
        assert_eq!(partial.ghost_alpha, Some(0.0));
        assert_eq!(partial.focus_part, None);
        assert_eq!(partial.clip_plane, None);
    }
}
