use baozi_eval::preview::{
    PreviewConfig, PreviewError, PreviewInspection, PreviewMode, PreviewOutput, VisualDiffConfig,
    VisualDiffMode, VisualDiffVerdict, compare_pose_visuals_with_textures,
    compare_scene_visuals_with_textures, preflight_visual_comparison,
    render_contact_preview_with_analysis_and_inspection, render_pose_preview_with_inspection,
    render_preview_with_analysis_and_inspection, render_scene_preview_with_inspection,
    visual_comparison_texture_budget,
};

use crate::audit::{Evaluation, PreparedScene};
use crate::diagnostics::Findings;
use crate::error::{eval_error, invalid};
use crate::history::{find_revision, read_commit_revision};
use crate::materialize::protection::InputProtection;
use crate::{RenderSpec, SessionError, SessionErrorKind, VerifySpec, VisualDiffSpec};

pub(super) struct VisualOutput {
    pub(super) png: Vec<u8>,
    pub(super) report: serde_json::Value,
    pub(super) revision_id: String,
    pub(super) input_protection: InputProtection,
}

impl Evaluation<'_, '_> {
    pub(super) fn preview(
        &self,
        prepared: &mut PreparedScene,
        render: &RenderSpec,
        strict: bool,
    ) -> Result<Vec<u8>, SessionError> {
        let config = render.preview_config().map_err(preview_error)?;
        let inspection = render.preview_inspection();
        let output = self.render_preview(prepared, config, &inspection, strict)?;
        self.host.encode_png(&output.image)
    }

    pub(crate) fn render_preview(
        &self,
        prepared: &mut PreparedScene,
        mut config: PreviewConfig,
        inspection: &PreviewInspection,
        strict: bool,
    ) -> Result<PreviewOutput, SessionError> {
        let scene = &prepared.build.scene;
        let cancel = Some(&self.control.cancellation);
        let pose = prepared.pose.as_ref();
        let output = if config.mode == PreviewMode::Contact {
            let analysis = prepared
                .contacts
                .as_ref()
                .expect("computed for contact preview");
            render_contact_preview_with_analysis_and_inspection(
                scene, pose, &config, analysis, inspection, cancel,
            )
        } else {
            let max_bytes = self
                .budget
                .max_preview_texture_bytes
                .min(config.budget.max_memory_bytes);
            let textures =
                self.host
                    .preview_textures(scene, pose, config.mode, max_bytes, self.control)?;
            check_texture_budget(
                &mut prepared.build.findings,
                textures.budget_exceeded || textures.decoded_bytes > max_bytes,
                strict,
            );
            config.budget.max_memory_bytes = config
                .budget
                .max_memory_bytes
                .saturating_sub(textures.decoded_bytes);
            let analysis = prepared
                .contacts
                .as_ref()
                .filter(|_| config.show_vlm_hud && config.mode != PreviewMode::Depth);
            match (analysis, pose) {
                (Some(analysis), pose) => render_preview_with_analysis_and_inspection(
                    scene,
                    pose,
                    &config,
                    &textures.textures,
                    analysis,
                    inspection,
                    cancel,
                ),
                (None, Some(pose)) => render_pose_preview_with_inspection(
                    scene,
                    pose,
                    &config,
                    &textures.textures,
                    inspection,
                    cancel,
                ),
                (None, None) => render_scene_preview_with_inspection(
                    scene,
                    &config,
                    &textures.textures,
                    inspection,
                    cancel,
                ),
            }
        }
        .map_err(preview_error)?;
        self.control.check()?;
        Ok(output)
    }

    pub(super) fn visual_diff(
        &self,
        candidate: &mut PreparedScene,
        spec: &VisualDiffSpec,
        verify: &VerifySpec,
    ) -> Result<VisualOutput, SessionError> {
        let mode = spec.render.visual_diff_mode()?;
        crate::artifact::check_filename(&spec.render.filename)?;
        let selected = find_revision(self.store, self.head, &spec.against)?;
        let revision_id = selected.revision_id().ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::NotFound,
                "visual comparison requires a baseline recipe",
            )
        })?;
        let (revision, mut input_protection) =
            read_commit_revision(self.store, selected.record.as_ref())?.expect("presence checked");
        let build = self.compile_locked(&revision, verify.strict)?;
        let mut baseline = PreparedScene::new(build, candidate.delivery.clone());
        let preparation = self.prepare_scene(&mut baseline, &verify.pose, verify.strict);
        candidate
            .build
            .findings
            .observe_comparison(&mut baseline.build.findings);
        preparation?;
        let left = &baseline.build.scene;
        let right = &candidate.build.scene;
        let preview_config = spec.render.preview_config().map_err(preview_error)?;
        let mut config = VisualDiffConfig::default();
        config.width = spec.render.size.unwrap_or(512);
        config.height = config.width;
        config.layout = preview_config.layout;
        config.heatmap = true;
        config.mode = mode;
        let cancel = &self.control.cancellation;
        preflight_visual_comparison([left, right], &config, cancel).map_err(eval_error)?;
        let mut max_bytes = self.budget.max_preview_texture_bytes;
        if config.mode == VisualDiffMode::Albedo {
            max_bytes = max_bytes.min(
                visual_comparison_texture_budget(
                    (left, baseline.pose.as_ref()),
                    (right, candidate.pose.as_ref()),
                    &config,
                    cancel,
                )
                .map_err(eval_error)?,
            );
        }
        let left_textures = self.host.preview_textures(
            left,
            baseline.pose.as_ref(),
            preview_config.mode,
            max_bytes,
            self.control,
        )?;
        let remaining = max_bytes.saturating_sub(left_textures.decoded_bytes);
        let right_textures = self.host.preview_textures(
            right,
            candidate.pose.as_ref(),
            preview_config.mode,
            remaining,
            self.control,
        )?;
        let exhausted = left_textures.budget_exceeded
            || right_textures.budget_exceeded
            || left_textures.decoded_bytes > max_bytes
            || right_textures.decoded_bytes > remaining;
        check_texture_budget(&mut candidate.build.findings, exhausted, verify.strict);
        let diff = match (baseline.pose.as_ref(), candidate.pose.as_ref()) {
            (Some(left_pose), Some(right_pose)) => compare_pose_visuals_with_textures(
                (left, left_pose),
                (right, right_pose),
                &config,
                &left_textures.textures,
                &right_textures.textures,
                cancel,
            ),
            _ => compare_scene_visuals_with_textures(
                left,
                right,
                &config,
                &left_textures.textures,
                &right_textures.textures,
                cancel,
            ),
        }
        .map_err(eval_error)?;
        let verdict = match diff.verdict {
            VisualDiffVerdict::Match => "match",
            VisualDiffVerdict::Different => "different",
            _ => "inconclusive",
        };
        let png = self.host.encode_png(
            &diff
                .heatmap
                .ok_or_else(|| invalid("visual comparison did not produce a heatmap"))?,
        )?;
        let details = serde_json::json!({
            "verdict": verdict,
            "equal": diff.equal,
            "baseline_commit": selected.id,
            "failure_reasons": diff.failure_reasons.iter().map(|reason| format!("{reason:?}")).collect::<Vec<_>>(),
        });
        input_protection.merge(baseline.build.input_protection);
        Ok(VisualOutput {
            png,
            report: details,
            revision_id: revision_id.to_owned(),
            input_protection,
        })
    }
}

fn check_texture_budget(findings: &mut Findings, exhausted: bool, strict: bool) {
    if exhausted {
        findings.incomplete();
        let message = "The decoded preview texture budget was exhausted";
        if strict {
            findings.gate("preview.texture_budget_exhausted", message);
        }
        findings.push(
            "preview.texture_budget_exhausted",
            crate::FindingSeverity::Warning,
            crate::DiagnosticSubject::Scene,
            message,
        );
    }
}

fn preview_error(error: PreviewError) -> SessionError {
    let kind = match error {
        PreviewError::Eval(error) => return eval_error(error),
        PreviewError::BudgetExceeded { .. } => SessionErrorKind::BudgetExceeded,
        PreviewError::Cancelled => SessionErrorKind::Cancelled,
        _ => SessionErrorKind::ValidationFailed,
    };
    SessionError::new(kind, error)
}

#[cfg(test)]
mod tests {
    use baozi_eval::EvalError;

    use super::*;

    #[test]
    fn preview_preserves_nested_evaluation_budget_errors() {
        for error in [EvalError::LimitExceeded("geometry"), EvalError::Allocation] {
            assert_eq!(
                preview_error(error.into()).kind,
                SessionErrorKind::BudgetExceeded
            );
        }
    }
}
