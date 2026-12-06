#![forbid(unsafe_code)]
//! Session-backed `.bzi 1` authoring for the workbench.

use std::collections::BTreeMap;

use baozi::model::recipe::ParamValue;
use baozi::model::recipe::text::{TextParseBudget, format_source_bzi};
use baozi::session::{
    BaoziSessionHost, BuildOutputs, BuildRequest, CheckoutRecipeFormat, CheckoutRecipeSpec,
    DeliveryCompression, EditOp, EditRequest, ExpectedHead, ExportSpec, GateFailure,
    HistoryRequest, MemoryStore, QueryKind, RenderMode, RenderSpec, RenderView, RevisionTarget,
    Session, SessionBudget, SessionControl, SessionError, SessionErrorKind, SessionHead,
    SessionReceipt, SessionRequest,
};
use baozi::{CustomPropertiesOptions, ImportLimits, ImportMode, ImportOptions, Importer};
use serde::Serialize;
use serde_json::value::RawValue;

mod diagnostics;
pub use diagnostics::{BziDiagnosticDto, BziParamDto, CheckBziDto};
use diagnostics::{check, params, with_diagnostics};

use super::{WorkbenchSession, inspect::SceneInspectionDto};

const GLB: &str = "preview.glb";
const BZI: &str = "model.bzi";
const PNG: &str = "preview.png";

#[derive(Debug, Serialize)]
pub struct ModelingOutcome {
    pub head: SessionHead,
    pub recipe_digest: Option<String>,
    pub source: String,
    pub params: Vec<BziParamDto>,
    pub can_undo: bool,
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
        let recipe = serde_json::value::to_raw_value(source).map_err(|err| call.invalid(err))?;
        let op = EditOp::ReplaceRecipe {
            recipe,
            params: BTreeMap::new(),
            refresh_assets: false,
        };
        let receipt = call
            .edit(op, false)
            .map_err(|err| with_diagnostics(err, source, &BTreeMap::new()))?;
        self.finish_model(&call, receipt, Some(source.to_owned()))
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
        let op = EditOp::SetParam { name, value };
        let receipt = call
            .edit(op, true)
            .map_err(|err| with_diagnostics(err, &self.modeling_source, &overrides))?;
        self.finish_model(&call, receipt, None)
    }

    pub fn undo_bzi(
        &mut self,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        let request = HistoryRequest::Undo {
            request_id: call.request_id.clone(),
            expected_head: call.expected.clone(),
            message: None,
        };
        self.restore_model(&call, request)
    }

    pub fn rollback_bzi(
        &mut self,
        target_commit: &str,
        expected_head_json: Option<&str>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let call = self.modeling_call(expected_head_json)?;
        let request = HistoryRequest::Rollback {
            request_id: call.request_id.clone(),
            expected_head: call.expected.clone(),
            target: RevisionTarget::Commit(target_commit.into()),
            message: None,
        };
        self.restore_model(&call, request)
    }

    pub fn render_bzi_preview_png(&mut self, style: &str) -> Result<Vec<u8>, String> {
        let mode = match style {
            "clay" => RenderMode::Clay,
            "shaded" => RenderMode::Shaded,
            "normals" => RenderMode::Normals,
            _ => return Err(format!("unknown preview style {style:?}")),
        };
        let call = self.modeling_call(None).map_err(|err| err.message)?;
        let receipt = call
            .execute(SessionRequest::Build(BuildRequest {
                renders: vec![RenderSpec {
                    filename: PNG.into(),
                    mode,
                    view: Some(RenderView::Iso),
                    size: Some(512),
                }],
                ..BuildRequest::default()
            }))
            .map_err(|err| err.message)?;
        call.read(&receipt, PNG).map_err(|err| err.message)
    }

    pub fn reset_bzi_session(&mut self) {
        self.modeling_session = None;
        self.modeling_source.clear();
    }

    fn modeling_call(
        &mut self,
        expected_json: Option<&str>,
    ) -> Result<ModelingCall, ModelingFailure> {
        let session = self
            .modeling_session
            .get_or_insert_with(|| Session::new(MemoryStore::new()).with_host(BaoziSessionHost))
            .clone();
        let control = SessionControl::default();
        let head = session
            .head(&control)
            .map_err(|err| failure(err.code(), err.message, None))?;
        let request_id = format!("workbench-{}", head.commit_seq);
        let mut call = ModelingCall {
            session,
            control,
            expected: head.expected(),
            head,
            request_id,
        };
        if let Some(json) = expected_json {
            call.expected = if let Ok(head) = serde_json::from_str::<SessionHead>(json) {
                head.expected()
            } else {
                let exact = serde_json::from_str(json).map_err(|err| call.invalid(err))?;
                if !matches!(exact, ExpectedHead::Exact { .. }) {
                    return Err(call.invalid("modeling requires an exact head token"));
                }
                exact
            };
        }
        Ok(call)
    }

    fn restore_model(
        &mut self,
        call: &ModelingCall,
        request: HistoryRequest,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let history = call.execute(SessionRequest::History(request))?;
        if history.head.recipe_rev.is_none() {
            self.modeling_source.clear();
            if self.format_id == "bzi" {
                self.original_scene = None;
                self.active_scene = None;
                self.format_id.clear();
                self.format_name.clear();
                self.primary_name.clear();
                self.diagnostics.clear();
                self.observations.clear();
                self.budget = None;
            }
            return Ok(ModelingOutcome {
                can_undo: call.can_undo()?,
                head: history.head,
                recipe_digest: None,
                source: String::new(),
                params: vec![],
                genesis: true,
                inspection: None,
                preview_glb: vec![],
            });
        }
        let outputs = model_outputs(true);
        let receipt = call.execute(SessionRequest::Build(BuildRequest {
            exports: outputs.exports,
            checkout_recipe: outputs.checkout_recipe,
            ..BuildRequest::default()
        }))?;
        self.finish_model(call, receipt, None)
    }

    fn finish_model(
        &mut self,
        call: &ModelingCall,
        receipt: SessionReceipt,
        source: Option<String>,
    ) -> Result<ModelingOutcome, ModelingFailure> {
        let source = match source {
            Some(source) => source,
            None => {
                String::from_utf8(call.read(&receipt, BZI)?).map_err(|err| call.internal(err))?
            }
        };
        let preview_glb = call.read(&receipt, GLB)?;
        let summary = call.execute(SessionRequest::Query(QueryKind::Summary {
            revision: RevisionTarget::Head,
        }))?;
        let digest = summary.data["recipe_digest"]
            .as_str()
            .ok_or_else(|| call.internal("missing recipe digest"))?;
        let can_undo = call.can_undo()?;
        let max_bytes = call.session.budget().max_artifact_bytes as u64;
        let limits = ImportLimits::default()
            .with_max_file_bytes(max_bytes)
            .with_max_total_bytes(max_bytes);
        let options = ImportOptions::default()
            .with_mode(ImportMode::Lenient)
            .with_limits(limits)
            .with_option(CustomPropertiesOptions::CaptureAll);
        let report = Importer::default()
            .read_bytes_with(GLB, &preview_glb, &options)
            .map_err(|err| call.internal(err))?;
        let inspection = self.install_scene(
            report,
            "bzi",
            "Baozi .bzi 1",
            BZI,
            source.len() as u64,
            &limits,
        );
        self.modeling_source.clone_from(&source);
        Ok(ModelingOutcome {
            head: receipt.head,
            recipe_digest: Some(digest.into()),
            params: params(&source),
            source,
            can_undo,
            genesis: false,
            inspection: Some(inspection),
            preview_glb,
        })
    }
}

struct ModelingCall {
    session: Session,
    control: SessionControl,
    head: SessionHead,
    expected: ExpectedHead,
    request_id: String,
}

impl ModelingCall {
    fn error(&self, kind: &str, message: impl std::fmt::Display) -> ModelingFailure {
        let head = self
            .session
            .head(&self.control)
            .unwrap_or_else(|_| self.head.clone());
        failure(kind, message, Some(Box::new(head)))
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

    fn edit(&self, op: EditOp, checkout: bool) -> Result<SessionReceipt, ModelingFailure> {
        let mut edit = EditRequest::new(&self.request_id, self.expected.clone(), vec![op]);
        edit.verify.strict = false;
        edit.outputs = model_outputs(checkout);
        let receipt = self.execute(SessionRequest::Edit(edit))?;
        if !receipt.committed {
            return Err(self.internal("edit did not commit"));
        }
        Ok(receipt)
    }

    fn can_undo(&self) -> Result<bool, ModelingFailure> {
        Ok(!self
            .execute(SessionRequest::History(HistoryRequest::Status {}))?
            .data["undo_target"]
            .is_null())
    }

    fn read(&self, receipt: &SessionReceipt, filename: &str) -> Result<Vec<u8>, ModelingFailure> {
        let artifact = receipt
            .artifacts
            .iter()
            .find(|file| file.filename == filename)
            .ok_or_else(|| self.internal(format!("missing artifact {filename}")))?;
        let mut bytes = Vec::new();
        loop {
            let chunk = self
                .session
                .read_artifact_chunk(
                    &artifact.artifact_id,
                    &artifact.store_instance_id,
                    bytes.len() as u64,
                    Some(4 * 1024 * 1024),
                    &self.control,
                )
                .map_err(|err| self.session_error(err))?;
            bytes.extend_from_slice(&chunk.bytes);
            if chunk.eof {
                return Ok(bytes);
            }
            if chunk.bytes.is_empty() {
                return Err(self.internal(format!("empty chunk before end of {filename}")));
            }
        }
    }
}

fn model_outputs(checkout: bool) -> BuildOutputs {
    BuildOutputs {
        exports: vec![ExportSpec {
            filename: GLB.into(),
            format: Some("glb".into()),
            compress: Some(DeliveryCompression::None),
            ..ExportSpec::default()
        }],
        checkout_recipe: checkout.then(|| CheckoutRecipeSpec {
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
