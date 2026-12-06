use super::*;

const CLEANUP_ASSET: &str = "source.mesh";
const CLEANUP_NOTICE: &str = "fixture.cleanup_notice";
const CLEANUP_OMITTED: &str = "session.cleanup_diagnostic_omitted";

#[derive(Default)]
struct CleanupHost {
    dropped: usize,
    max_dropped: Option<ExternalCleanupSeverity>,
}

impl SessionHost for CleanupHost {
    fn supports_import_format(&self, id: &str) -> bool {
        id == "fixture"
    }

    fn import_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        _: &ImportOptions,
    ) -> Result<HostImport, ImportError> {
        let AssetHandle::Bytes(bytes) = io.open(path).unwrap() else {
            panic!("expected immutable inline source bytes");
        };
        let mut scene = Scene::new();
        scene.space = SceneSpace::GLTF;
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![
                [0.0_f32, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ]
            .into(),
        );
        primitive.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![
                [-0.577_350_26; 3],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
        ));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
        Ok(HostImport {
            scene,
            format_id: "fixture".into(),
            nested_format_ids: Vec::new(),
            observed_assets: vec![ObservedAsset::new(
                path.clone(),
                AssetObservation::loaded(bytes.len() as u64),
            )],
            diagnostics: Vec::new(),
            diagnostics_truncated: false,
            max_dropped_diagnostic_severity: None,
        })
    }

    fn condition_external(
        &self,
        _: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        _: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        control.check()?;
        Ok(ExternalCleanupReport {
            logical_ref: logical_ref.into(),
            def_name: def_name.into(),
            adapter_tag: "fixture/cleanup-v1".into(),
            steps: steps
                .iter()
                .enumerate()
                .map(|(step_index, _)| ExternalCleanupStepReport {
                    step_index,
                    step_name: "remove_degenerates".into(),
                    status: ExternalCleanupStepStatus::NoChange,
                    triangles_before: 4,
                    triangles_after: 4,
                    vertices_before: 4,
                    vertices_after: 4,
                    diagnostics: vec![ExternalCleanupDiagnostic {
                        code: CLEANUP_NOTICE.into(),
                        severity: ExternalCleanupSeverity::Info,
                        message: "Source primitive was retained".into(),
                        source_mesh: Some(0),
                        source_primitive: Some(0),
                    }],
                    dropped_diagnostics: self.dropped,
                    max_dropped_severity: self.max_dropped,
                })
                .collect(),
        })
    }
}

fn cleanup_edit(
    session: &Session,
    cleanups: &[&str],
    step_count: usize,
    verify: serde_json::Value,
) -> SessionReceipt {
    let mut defs = json!({"raw":{"op":"external_part","logical_ref":CLEANUP_ASSET}});
    let steps = vec![json!({"step":"remove_degenerates"}); step_count];
    for &name in cleanups {
        defs[name] = json!({"op":"condition_external","source":"raw","steps":steps});
    }
    let roots: Vec<_> = cleanups
        .iter()
        .enumerate()
        .map(|(index, name)| json!({"source":name,"transform":{"translate":[index * 10,0,0]}}))
        .collect();
    session
        .execute_json(
            &json!({
                "tool":"edit", "request_id":"cleanup", "expected_head":"force_latest", "verify":verify,
                "asset_ingest":{"files":{(CLEANUP_ASSET):[1,2,3]}},
                "ops":[{"op":"replace_recipe", "recipe":{"schema_version":1,"defs":defs,"roots":roots}}],
            })
            .to_string(),
            &SessionControl::default(),
        )
        .unwrap()
}

fn cleanup_subject(
    def_name: &str,
    step_index: usize,
    subject: DiagnosticSubject,
) -> DiagnosticSubject {
    DiagnosticSubject::Cleanup {
        logical_ref: CLEANUP_ASSET.into(),
        def_name: def_name.into(),
        step_index,
        subject: Box::new(subject),
    }
}

#[test]
fn cleanup_fingerprints_survive_removing_another_definition_for_the_same_asset() {
    let session = Session::new(MemoryStore::new()).with_host(CleanupHost::default());
    let initial = cleanup_edit(&session, &["first", "second"], 2, json!({}));
    assert!(initial.committed, "{:?}", initial.gate_failures);
    let deleted = session
        .execute_json(
            r#"{
                "tool":"edit", "request_id":"delete-first", "expected_head":"force_latest",
                "ops":[{"op":"remove_root","target":{"index":0}}, {"op":"remove_def","name":"first"}]
            }"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert!(deleted.committed, "{:?}", deleted.gate_failures);
    assert_eq!(deleted.delta_mode, DeltaMode::Delta);
    assert_eq!(deleted.resolved_count, 2);
    assert!(deleted.new_findings.is_empty() && deleted.changed_findings.is_empty());

    let rebuilt = session
        .execute_json(r#"{"tool":"build"}"#, &SessionControl::default())
        .unwrap();
    let primitive = DiagnosticSubject::Primitive {
        mesh: 0,
        primitive: 0,
    };
    let mut original_ids = Vec::new();
    for def_name in ["first", "second"] {
        for step_index in 0..2 {
            let subject = cleanup_subject(def_name, step_index, primitive.clone());
            let before = initial
                .new_findings
                .iter()
                .find(|finding| finding.code == CLEANUP_NOTICE && finding.subject == subject)
                .unwrap();
            assert_eq!(before.occurrence, 0);
            original_ids.push(&before.id);
            let after = rebuilt
                .new_findings
                .iter()
                .find(|finding| finding.code == CLEANUP_NOTICE && finding.subject == subject);
            assert_eq!(
                after.map(|finding| &finding.id),
                (def_name == "second").then_some(&before.id)
            );
        }
    }
    original_ids.sort_unstable();
    original_ids.dedup();
    assert_eq!(original_ids.len(), 4);
}

#[test]
fn cleanup_omissions_preserve_severity_and_gate_every_strict_truncation() {
    use ExternalCleanupSeverity::{Error, Info, Warning};

    for (dropped, reported, expected) in [
        (0, Some(Error), None),
        (2, Some(Info), Some(Info)),
        (2, Some(Warning), Some(Warning)),
        (2, Some(Error), Some(Error)),
        (2, None, Some(Warning)),
    ] {
        for (strict, fail_on) in [
            (false, FindingSeverity::Info),
            (false, FindingSeverity::Warning),
            (false, FindingSeverity::Error),
            (true, FindingSeverity::Error),
        ] {
            let session = Session::new(MemoryStore::new()).with_host(CleanupHost {
                dropped,
                max_dropped: reported,
            });
            let receipt = cleanup_edit(
                &session,
                &["clean"],
                1,
                json!({"strict":strict,"fail_on":fail_on}),
            );
            let report: ExternalCleanupReport =
                serde_json::from_value(receipt.data["cleanup"][0].clone()).unwrap();
            assert_eq!(cleanup_omission_severity(&report.steps[0]), expected);
            assert_eq!(receipt.finding_set_complete, dropped == 0);
            assert_eq!(
                receipt.delta_mode,
                if dropped == 0 {
                    DeltaMode::Full
                } else {
                    DeltaMode::Partial
                }
            );

            let omitted = receipt
                .new_findings
                .iter()
                .find(|finding| finding.code == CLEANUP_OMITTED);
            let expected = expected.map(FindingSeverity::from);
            assert_eq!(omitted.map(|finding| finding.severity), expected);
            if let Some(omitted) = omitted {
                assert_eq!(
                    omitted.subject,
                    cleanup_subject("clean", 0, DiagnosticSubject::Scene)
                );
                assert!(omitted.message.contains("omitted 2 diagnostics"));
            }
            assert_eq!(
                receipt
                    .gate_failures
                    .iter()
                    .any(|gate| gate.code == CLEANUP_OMITTED),
                expected.is_some_and(|severity| severity >= fail_on),
            );
            assert_eq!(
                receipt
                    .gate_failures
                    .iter()
                    .any(|gate| gate.code == "session.diagnostics_truncated"),
                strict && dropped > 0,
            );
        }
    }
}
