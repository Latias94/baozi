use baozi::model::{ExternalCleanupReport, ExternalCleanupSeverity, ExternalCleanupStepStatus};
use baozi::model_cleanup::CLEANUP_ADAPTER_TAG;
use baozi::scene::{LogicalMesh, Node, Primitive, TopologyKind};
use baozi::session::{
    AssetIngest, BaoziSessionHost, DeliverySpec, DeltaMode, DiagnosticSubject, EditOp, EditRequest,
    ExpectedHead, ExportSpec, FindingSeverity, MemoryStore, Session, SessionControl, SessionHost,
    SessionReceipt, SessionRequest, VerifySpec,
};
use baozi::{Scene, SceneSpace};
use serde_json::{json, value::to_raw_value};

use super::triangle;

fn asset(primitives: Vec<Primitive>) -> Vec<u8> {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    scene.add_mesh_instance(node, mesh).unwrap();
    BaoziSessionHost
        .export_scene(
            &scene,
            &ExportSpec::new("source.glb"),
            &DeliverySpec::default(),
            true,
            &SessionControl::default(),
        )
        .unwrap()
        .assets
        .primary
}

fn edit(cleanups: &[&str], bytes: &[u8], strict: bool, fail_on: FindingSeverity) -> EditRequest {
    let mut recipe = json!({
        "schema_version": 1,
        "defs": {
            "block": {"op": "box", "size": [1, 1, 1]},
            "raw": {"op": "external_part", "logical_ref": "source.glb"},
        },
        "roots": [{"source": "block"}],
    });
    for &name in cleanups {
        recipe["defs"][name] = json!({
            "op": "condition_external", "source": "raw",
            "steps": [
                {"step": "fix_infacing_normals"},
                {"step": "simplify", "target_triangles": 2},
            ],
        });
        recipe["roots"]
            .as_array_mut()
            .unwrap()
            .push(json!({"source": name}));
    }
    let mut request = EditRequest::new(
        "cleanup",
        ExpectedHead::ForceLatest,
        vec![EditOp::ReplaceRecipe {
            recipe: to_raw_value(&recipe).unwrap(),
            params: Default::default(),
            refresh_assets: false,
        }],
    );
    request.asset_ingest = Some({
        let mut asset_ingest = AssetIngest::default();
        asset_ingest.files = [("source.glb".into(), bytes.to_vec())].into();
        asset_ingest
    });
    request.verify = {
        let mut verify_spec = VerifySpec::default();
        verify_spec.strict = strict;
        verify_spec.fail_on = fail_on;
        verify_spec
    };
    request
}

fn execute(request: EditRequest) -> SessionReceipt {
    Session::new(MemoryStore::new())
        .with_host(BaoziSessionHost)
        .execute(SessionRequest::Edit(request), &SessionControl::default())
        .unwrap()
}

fn cleanup_subject(
    def_name: &str,
    step_index: usize,
    subject: DiagnosticSubject,
) -> DiagnosticSubject {
    DiagnosticSubject::Cleanup {
        logical_ref: "source.glb".into(),
        def_name: def_name.into(),
        step_index,
        subject: Box::new(subject),
    }
}

#[test]
fn locked_cleanup_reports_source_meshes_and_primitives_and_respects_fail_on() {
    let mut junction = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [4.0_f32, 0., 0.],
            [5., 0., 0.],
            [4., 1., 0.],
            [4., -1., 0.],
            [4., 0., 1.],
        ]
        .into(),
    );
    junction.indices = Some(vec![0, 1, 2, 1, 0, 3, 0, 1, 4]);
    let bytes = asset(vec![triangle(), junction]);
    let request = |strict, fail_on| edit(&["first", "second"], &bytes, strict, fail_on);
    let accepted = execute(request(true, FindingSeverity::Error));
    assert!(accepted.committed, "{:?}", accepted.gate_failures);
    assert!(accepted.finding_set_complete);
    let reports: Vec<ExternalCleanupReport> =
        serde_json::from_value(accepted.data["cleanup"].clone()).unwrap();
    assert_eq!(
        reports
            .iter()
            .map(|report| report.def_name.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    for report in reports {
        assert_eq!(report.logical_ref, "source.glb");
        assert_eq!(report.adapter_tag, CLEANUP_ADAPTER_TAG);
        assert_eq!(report.steps[0].status, ExternalCleanupStepStatus::Skipped);
        assert_eq!(report.steps[1].status, ExternalCleanupStepStatus::Skipped);
        assert_eq!(report.steps[1].triangles_before, 4);
    }

    for (code, step_index, subject) in [
        (
            "fix_normals.skipped_open_shell",
            0,
            DiagnosticSubject::Mesh { mesh: 0 },
        ),
        (
            "simplify_mesh.non_manifold",
            1,
            DiagnosticSubject::Primitive {
                mesh: 0,
                primitive: 1,
            },
        ),
    ] {
        let matches: Vec<_> = accepted
            .new_findings
            .iter()
            .filter(|finding| finding.code == code)
            .collect();
        assert_eq!(matches.len(), 2, "{code}");
        for def_name in ["first", "second"] {
            let subject = cleanup_subject(def_name, step_index, subject.clone());
            let finding = matches
                .iter()
                .find(|finding| finding.subject == subject)
                .unwrap();
            assert_eq!(finding.severity, FindingSeverity::Warning);
            assert_eq!(finding.occurrence, 0);
        }
        assert_ne!(matches[0].diagnostic_id(), matches[1].diagnostic_id());
    }

    for strict in [false, true] {
        let rejected = execute(request(strict, FindingSeverity::Warning));
        assert!(!rejected.committed);
        assert_eq!(rejected.head.commit_seq, 0);
        assert!(
            rejected
                .gate_failures
                .iter()
                .any(|gate| gate.code == "fix_normals.skipped_open_shell")
        );
        assert_eq!(rejected.data["cleanup"], accepted.data["cleanup"]);
    }
}

#[test]
fn dropped_cleanup_warnings_gate_strict_and_lenient_builds() {
    let positions: Vec<_> = (0..1025)
        .flat_map(|index| {
            let x = (index * 2) as f32;
            [[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]]
        })
        .collect();
    let bytes = asset(vec![Primitive::new(
        TopologyKind::Triangles,
        positions.into(),
    )]);
    let request = |strict, fail_on| edit(&["clean"], &bytes, strict, fail_on);
    let lenient = execute(request(false, FindingSeverity::Error));
    assert!(lenient.committed, "{:?}", lenient.gate_failures);
    assert!(!lenient.finding_set_complete);
    assert_eq!(lenient.delta_mode, DeltaMode::Partial);
    let report: ExternalCleanupReport =
        serde_json::from_value(lenient.data["cleanup"][0].clone()).unwrap();
    assert_eq!(report.steps[0].dropped_diagnostics, 1);
    assert_eq!(
        report.steps[0].max_dropped_severity,
        Some(ExternalCleanupSeverity::Warning)
    );
    let omitted = lenient
        .new_findings
        .iter()
        .find(|finding| finding.code == "session.cleanup_diagnostic_omitted")
        .unwrap();
    assert_eq!(omitted.severity, FindingSeverity::Warning);
    assert_eq!(
        omitted.subject,
        cleanup_subject("clean", 0, DiagnosticSubject::Scene)
    );

    let strict = execute(request(true, FindingSeverity::Error));
    assert!(!strict.committed);
    assert!(strict.gate_failures.iter().any(
        |gate| gate.code == "session.diagnostics_truncated" && gate.message.contains("cleanup")
    ));
    let fail_on_warning = execute(request(false, FindingSeverity::Warning));
    assert!(!fail_on_warning.committed);
    assert!(
        fail_on_warning
            .gate_failures
            .iter()
            .any(|gate| gate.finding_id.as_deref() == Some(&omitted.id))
    );
}
