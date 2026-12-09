use baozi_core::Scene;
use baozi_export::ExportedAssets;
use baozi_session::{
    DeliverySpec, ExportSpec, FindingSeverity, HostDiagnostics, HostExport, MemoryStore, Session,
    SessionControl, SessionError, SessionErrorKind, SessionHost,
};
use serde_json::json;

struct SilentLossHost;

impl SessionHost for SilentLossHost {
    fn export_scene(
        &self,
        _: &Scene,
        spec: &ExportSpec,
        _: &DeliverySpec,
        _: bool,
        _: &SessionControl,
    ) -> Result<HostExport, SessionError> {
        Ok(HostExport {
            assets: ExportedAssets::new(&spec.filename, vec![1, 2, 3], Vec::new()),
            diagnostics: HostDiagnostics::default(),
            loss_occurred: true,
        })
    }
}

#[test]
fn clip_selection_requires_explicit_host_support() {
    let session = Session::new(MemoryStore::new()).with_host(SilentLossHost);
    let control = SessionControl::default();
    let edit = json!({
        "tool":"edit", "request_id":"source", "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe","recipe":"bzi 1\nbody = box(10mm, 10mm, 10mm)\nnode { source: body }"}]
    });
    assert!(
        session
            .execute_json(&edit.to_string(), &control)
            .unwrap()
            .committed
    );
    let build = json!({
        "tool": "build", "exports": [{"filename": "model.usdz", "clip": "action_pose"}],
    });
    let error = session
        .execute_json(&build.to_string(), &control)
        .unwrap_err();
    assert_eq!(error.kind, SessionErrorKind::UnsupportedFeature);
    assert!(error.message.contains("clip selection"));
}

#[test]
fn silent_export_loss_is_recorded_and_obeys_verification_gates() {
    let session = Session::new(MemoryStore::new()).with_host(SilentLossHost);
    let control = SessionControl::default();
    let edit = json!({
        "tool":"edit", "request_id":"source", "expected_head":"force_latest",
        "ops":[{"op":"replace_recipe","recipe":{
            "schema_version":1,"defs":{"block":{"op":"box","size":[1,1,1]}},
            "roots":[{"source":"block"}]
        }}]
    });
    assert!(
        session
            .execute_json(&edit.to_string(), &control)
            .unwrap()
            .committed
    );
    for (strict, fail_on, should_reject) in [
        (false, "error", false),
        (false, "warning", true),
        (true, "error", true),
    ] {
        let build = json!({
            "tool":"build", "exports":[{"filename":"loss.bin"}],
            "lint":{"strict":strict,"fail_on":fail_on},
        });
        let receipt = session.execute_json(&build.to_string(), &control).unwrap();
        assert_eq!(
            receipt.data["exports"],
            json!([{"filename":"loss.bin","loss_occurred":true}])
        );
        assert!(
            receipt
                .new_findings
                .iter()
                .any(|finding| finding.code == "session.export_loss"
                    && finding.severity == FindingSeverity::Warning)
        );
        assert_eq!(
            receipt.rejected(),
            should_reject,
            "{:?}",
            receipt.gate_failures
        );
        assert_eq!(receipt.artifacts.len(), usize::from(!should_reject));
        if should_reject {
            assert!(
                receipt
                    .gate_failures
                    .iter()
                    .any(|gate| gate.code == "session.export_loss")
            );
        }
    }
}
