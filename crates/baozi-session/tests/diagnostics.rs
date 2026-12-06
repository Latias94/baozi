use baozi_core::{
    AttributeDomain, LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind, TypedAttribute,
};
use baozi_eval::{
    ContactMatingExemption,
    preview::{PreviewImage, PreviewMode},
};
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, Diagnostic, ImportError, ImportOptions,
    ObservedAsset,
};
use baozi_model::{
    ExternalCleanupControl, ExternalCleanupDiagnostic, ExternalCleanupReport,
    ExternalCleanupSeverity, ExternalCleanupStep, ExternalCleanupStepReport,
    ExternalCleanupStepStatus, ModelError, ModelLedger,
};
use baozi_session::*;
use serde_json::json;

#[test]
fn full_context_keys_resist_embedded_delimiters_and_contacts_are_unordered() {
    let first = DiagnosticSubject::Node {
        node: "bc\0d".into(),
    };
    let second = DiagnosticSubject::Node {
        node: "c\0d".into(),
    };
    let a = DiagnosticId::new("a", &first, 0);
    let b = DiagnosticId::new("ab", &second, 0);
    assert_ne!(a, b);
    assert_ne!(a, DiagnosticId::new("a", &first, 1));
    assert_eq!(a.to_string().len(), 16);
    let endpoint = |path: &str, instance_id| ContactEndpoint {
        node_path_or_id: path.to_owned(),
        instance_id,
        placement_index: 0,
    };
    let a = endpoint("nb:1", Some(1));
    let b = endpoint("nb", Some(2));
    let near = DiagnosticId::new(
        "contact.near_gap",
        &DiagnosticSubject::Contact {
            a: a.clone(),
            b: b.clone(),
        },
        0,
    );
    let intersection = DiagnosticId::new(
        "contact.intersecting",
        &DiagnosticSubject::Contact { a: b, b: a },
        0,
    );
    assert_eq!(near, intersection);
}

#[test]
fn persisted_findings_preserve_measurement_bits_for_exact_deltas() {
    let number = 0.967_668_123_640_407_3_f64;
    let finding = Finding {
        id: "test".into(),
        code: "test.measurement".into(),
        severity: FindingSeverity::Info,
        subject: DiagnosticSubject::Scene,
        occurrence: 0,
        message: "measurement".into(),
        metric: Some(number),
        hint: None,
        witness_a: Some([number, 0.0, -0.0]),
        witness_b: None,
    };
    let encoded = serde_json::to_vec(&finding).unwrap();
    let decoded: Finding = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded.metric.unwrap().to_bits(), number.to_bits());
    assert_eq!(
        decoded.witness_a.unwrap().map(f64::to_bits),
        finding.witness_a.unwrap().map(f64::to_bits)
    );
    assert!(decoded.witness_b.is_none());
}

fn two_boxes(session: &Session, id: &str, x: f64, config: serde_json::Value) -> SessionReceipt {
    let mut request = json!({
        "tool": "edit", "request_id": id, "expected_head": "force_latest", "verify": { "contact_config": config },
        "ops": [{"op": "replace_recipe", "recipe": {
            "schema_version": 1, "defs": {"block": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{"source": "block", "name": "a"}, {"source": "block", "name": "b", "transform": {"translate": [x, 0.2, 0.1]}}],
        }}],
    });
    if id == "crossing" {
        request["ops"][0]["recipe"]["roots"].as_array_mut().unwrap().insert(0, json!({
            "source": "block", "name": "unrelated", "transform": {"translate": [10.0, 0.0, 0.0]},
        }));
    }
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

#[test]
fn near_gap_to_intersection_is_one_changed_finding_and_blocks_commit() {
    let session = Session::new(MemoryStore::new());
    let config = json!({"enabled": true, "fail_on_unknown": false});
    let near = two_boxes(&session, "near", 1.002, config.clone());
    assert!(near.committed, "{:?}", near.gate_failures);
    assert!(near.finding_set_complete);
    let near = near
        .new_findings
        .iter()
        .find(|finding| finding.code == "contact.near_gap")
        .unwrap();
    let crossing = two_boxes(&session, "crossing", 0.8, config);
    assert!(!crossing.committed);
    assert_eq!(crossing.delta_mode, DeltaMode::Delta);
    assert_eq!(crossing.resolved_count, 0);
    let changed = crossing
        .changed_findings
        .iter()
        .find(|finding| finding.code == "contact.intersecting")
        .unwrap();
    assert_eq!(changed.diagnostic_id(), near.diagnostic_id());
    let failure = crossing
        .gate_failures
        .iter()
        .find(|failure| failure.code == "contact.intersecting")
        .unwrap();
    assert_eq!(failure.witness_a, changed.witness_a);
    assert_eq!(failure.witness_b, changed.witness_b);
    assert!(
        !crossing
            .new_findings
            .iter()
            .any(|finding| finding.code == "contact.intersecting")
    );
    assert_eq!(crossing.head.commit_seq, 1);
}

#[test]
fn contact_budget_and_unreported_intersections_always_fail_closed() {
    let session = Session::new(MemoryStore::new());
    let exhausted = two_boxes(
        &session,
        "exhausted",
        0.8,
        json!({
            "enabled": true, "fail_on_unknown": false, "max_candidate_pairs": 0,
        }),
    );
    assert!(!exhausted.committed && !exhausted.finding_set_complete);
    assert_eq!(exhausted.delta_mode, DeltaMode::Partial);
    assert!(
        exhausted
            .gate_failures
            .iter()
            .any(|failure| failure.code == "contact.budget_incomplete")
    );
    let hidden = two_boxes(
        &session,
        "hidden",
        0.8,
        json!({
            "enabled": true, "fail_on_unknown": false, "max_reported_pairs": 0,
        }),
    );
    assert!(!hidden.committed && !hidden.finding_set_complete);
    let gate = hidden
        .gate_failures
        .iter()
        .find(|failure| failure.code == "contact.intersecting")
        .unwrap();
    assert!(gate.witness_a.is_none() && gate.witness_b.is_none());
}

#[test]
fn mating_budget_alone_still_blocks_session_verification() {
    struct MatingMetadata;
    impl SessionHost for MatingMetadata {
        fn condition_scene(
            &self,
            scene: &mut Scene,
            _: &DeliverySpec,
            _: &mut Vec<ContactMatingExemption>,
            _: &SessionControl,
        ) -> Result<HostDiagnostics, SessionError> {
            let mut nodes = scene
                .mesh_instances_iter()
                .map(|(_, instance)| instance.node);
            let target = nodes.next().unwrap();
            let child = nodes.next().unwrap();
            drop(nodes);
            mating::update_metadata(
                scene,
                &[ContactMatingExemption {
                    target_leaf_nodes: vec![target; 4097],
                    child_leaf_nodes: vec![child],
                    reference_node: target,
                    plane_point_local: [0.5, 0.0, 0.0],
                    plane_normal_local: [1.0, 0.0, 0.0],
                    u_axis_local: [0.0, 1.0, 0.0],
                    v_axis_local: [0.0, 0.0, 1.0],
                    footprint_min_uv: [-0.5, -0.5],
                    footprint_max_uv: [0.5, 0.5],
                    expected_gap_meters: 0.002,
                    band_tolerance_meters: 0.0002,
                    label: None,
                }],
            );
            Ok(HostDiagnostics::default())
        }
    }
    let session = Session::new(MemoryStore::new()).with_host(MatingMetadata);
    let rejected = two_boxes(
        &session,
        "mating",
        1.002,
        json!({
            "enabled": true, "fail_on_unknown": false, "max_triangle_checks": 4096,
        }),
    );
    let contacts = &rejected.data["lint"]["contacts"];
    assert_eq!(contacts["mating_budget_exceeded"], true);
    assert_eq!(contacts["status_counts"]["unknown"], 0);
    assert_eq!(contacts["status_counts"]["near_gap"], 1);
    assert_eq!(contacts["budget_incomplete"], false);
    assert_eq!(contacts["unexamined_pairs"], 0);
    assert!(!rejected.committed && !rejected.finding_set_complete);
    assert!(
        rejected
            .gate_failures
            .iter()
            .any(|failure| failure.code == "contact.budget_incomplete")
    );
}

#[test]
fn omitted_warning_threshold_and_pose_failure_preserve_known_gates() {
    struct Truncated;
    impl SessionHost for Truncated {
        fn condition_scene(
            &self,
            _: &mut Scene,
            _: &DeliverySpec,
            _: &mut Vec<ContactMatingExemption>,
            _: &SessionControl,
        ) -> Result<HostDiagnostics, SessionError> {
            Ok(HostDiagnostics {
                diagnostics_truncated: true,
                max_dropped_diagnostic_severity: Some(baozi_import::Severity::Warning),
                ..HostDiagnostics::default()
            })
        }
    }
    let session = Session::new(MemoryStore::new()).with_host(Truncated);
    let control = SessionControl::default();
    let mut edit = json!({"tool":"edit", "request_id": "truncated", "expected_head": "force_latest", "ops": [{"op":"replace_recipe", "recipe":{"schema_version":1}}], "verify":{"strict": false, "fail_on":"warning"}});
    let rejected = session.execute_json(&edit.to_string(), &control).unwrap();
    assert!(
        rejected
            .gate_failures
            .iter()
            .any(|failure| failure.code == "session.host_diagnostic_omitted")
    );
    edit["verify"] =
        json!({"strict": true, "pose":{"kind":"at_time", "clip":{"index":4}, "time_seconds":0.0}});
    let rejected = session.execute_json(&edit.to_string(), &control).unwrap();
    assert!(!rejected.finding_set_complete && !rejected.committed);
    assert!(
        rejected
            .gate_failures
            .iter()
            .any(|failure| failure.code == "session.diagnostics_truncated")
    );
    assert!(
        rejected
            .gate_failures
            .iter()
            .any(|failure| failure.code == "validation_failed")
    );
}

struct DiagnosticHost {
    truncated: bool,
    textures_exhausted: bool,
    emit_warning: bool,
}

impl SessionHost for DiagnosticHost {
    fn condition_scene(
        &self,
        _scene: &mut Scene,
        _delivery: &DeliverySpec,
        _mating: &mut Vec<ContactMatingExemption>,
        _control: &SessionControl,
    ) -> Result<HostDiagnostics, SessionError> {
        Ok(HostDiagnostics {
            diagnostics: if self.emit_warning {
                vec![Diagnostic::warning("example.warning", "always here")]
            } else {
                Vec::new()
            },
            diagnostics_truncated: self.truncated,
            max_dropped_diagnostic_severity: None,
        })
    }

    fn preview_textures(
        &self,
        _scene: &Scene,
        _pose: Option<&baozi_eval::ScenePose>,
        _mode: PreviewMode,
        _max_bytes: usize,
        _control: &SessionControl,
    ) -> Result<HostPreviewTextures, SessionError> {
        Ok(HostPreviewTextures {
            budget_exceeded: self.textures_exhausted,
            ..HostPreviewTextures::default()
        })
    }

    fn encode_png(&self, _image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
        Ok(vec![1, 2, 3])
    }
}

#[test]
fn strict_verification_rejects_producer_truncation_and_preview_texture_budget() {
    for (truncated, textures_exhausted, code) in [
        (true, false, "session.diagnostics_truncated"),
        (false, true, "preview.texture_budget_exhausted"),
    ] {
        let session = Session::new(MemoryStore::new()).with_host(DiagnosticHost {
            truncated,
            textures_exhausted,
            emit_warning: false,
        });
        let receipt = session.execute_json(r#"{
            "tool":"edit","request_id":"strict","expected_head":"force_latest",
            "ops":[{"op":"replace_recipe","recipe":{"schema_version":1}}],
            "outputs":{"renders":[{"filename":"preview.png","mode":"albedo","view":"iso","size":16}]}
        }"#, &SessionControl::default()).unwrap();
        assert!(!receipt.committed && !receipt.finding_set_complete);
        assert!(receipt.artifacts.is_empty());
        assert!(
            receipt
                .gate_failures
                .iter()
                .any(|failure| failure.code == code),
            "{:?}",
            receipt.gate_failures
        );
    }
}

#[test]
fn preexisting_diagnostics_and_profile_changes_still_appear_in_failed_receipts() {
    let session = Session::new(MemoryStore::new()).with_host(DiagnosticHost {
        truncated: false,
        textures_exhausted: false,
        emit_warning: true,
    });
    let initial = two_boxes(&session, "ok", 0.8, json!({}));
    assert!(initial.committed, "{:?}", initial.gate_failures);
    let audit = session
        .execute_json(
            r#"{
        "tool":"edit","request_id":"fail","expected_head":"force_latest",
        "ops":[{"op":"set_name","name":"renamed"}],"verify":{"fail_on":"warning"}
    }"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert!(!audit.committed);
    assert_ne!(audit.audit_profile_key, initial.audit_profile_key);
    assert_eq!(audit.delta_mode, DeltaMode::Full);
    assert!(
        audit
            .gate_failures
            .iter()
            .any(|failure| failure.code == "example.warning")
    );
}

#[test]
fn output_failure_preserves_gates_and_lint_observed_before_rendering() {
    struct FailingPreview;
    impl SessionHost for FailingPreview {
        fn condition_scene(
            &self,
            _: &mut Scene,
            _: &DeliverySpec,
            _: &mut Vec<ContactMatingExemption>,
            _: &SessionControl,
        ) -> Result<HostDiagnostics, SessionError> {
            Ok(HostDiagnostics {
                diagnostics: vec![Diagnostic::warning(
                    "fixture.warning",
                    "Observed before output",
                )],
                diagnostics_truncated: true,
                max_dropped_diagnostic_severity: None,
            })
        }

        fn encode_png(&self, _: &PreviewImage) -> Result<Vec<u8>, SessionError> {
            Err(SessionError::new(
                SessionErrorKind::ExportFailed,
                "fixture could not encode PNG",
            ))
        }
    }
    let session = Session::new(MemoryStore::new()).with_host(FailingPreview);
    let receipt = session
        .execute_json(
            r#"{
        "tool":"edit","request_id":"bad-output","expected_head":"force_latest",
        "ops":[{"op":"replace_recipe","recipe":{"schema_version":1}}],
        "verify":{"fail_on":"warning"},
        "outputs":{"renders":[{"filename":"preview.png","view":"iso","size":16}]}
    }"#,
            &SessionControl::default(),
        )
        .unwrap();
    assert!(!receipt.committed && !receipt.finding_set_complete);
    assert_eq!(receipt.delta_mode, DeltaMode::Partial);
    assert_eq!(receipt.data["lint"]["mesh_count"], 0);
    for code in [
        "session.diagnostics_truncated",
        "fixture.warning",
        "export_failed",
    ] {
        assert!(
            receipt
                .gate_failures
                .iter()
                .any(|failure| failure.code == code)
        );
    }
    assert!(receipt.artifacts.is_empty());
}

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
