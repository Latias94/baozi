#![forbid(unsafe_code)]

use baozi_core::Scene;
use baozi_export::{ExportMode, Exporter, util::is_portable_sidecar};
use baozi_session::{
    ArtifactRole, DeliverySpec, ExportSpec, HostDiagnostics, HostExport, MemoryStore, Session,
    SessionControl, SessionError, SessionErrorKind, SessionHost, SessionReceipt,
};
use serde_json::{Value, json};

fn run(session: &Session, request: Value) -> SessionReceipt {
    session
        .execute_json(&request.to_string(), &SessionControl::default())
        .unwrap()
}

fn edit(id: &str, op: Value) -> Value {
    json!({"tool":"edit", "request_id":id, "expected_head":"force_latest", "ops":[op]})
}

fn install(recipe: Value, host: impl SessionHost + 'static) -> Session {
    let session = Session::new(MemoryStore::new()).with_host(host);
    let receipt = run(
        &session,
        edit("install", json!({"op":"replace_recipe", "recipe":recipe})),
    );
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    session
}

fn slider(upper_m: f64) -> Value {
    json!({
        "schema_version":1,
        "defs":{
            "box":{"op":"box", "size":[1,1,1]},
            "offset_box":{"op":"transform", "source":"box", "transform":{"translate":[0.15,0,0]}},
            "proxy":{"op":"group", "children":[{"source":"box"}, {"source":"offset_box"}]}
        },
        "roots":[{"source":"box", "name":"base", "rigid_body":{"kind":"static"}, "children":[{
            "source":"box", "name":"carriage", "transform":{"translate":[2,0.2,0]},
            "rigid_body":{"kind":"dynamic", "mass_kg":1}, "collision":"proxy",
            "joint":{"kind":"prismatic", "name":"travel", "axis":[-1,0,0],
                     "limits":{"lower_m":0, "upper_m":upper_m}}
        }]}]
    })
}

#[test]
fn robotics_exports_use_the_authored_link_origin() {
    use baozi_model::csg::CsgControl;
    use baozi_model::external::NoopAssetResolver;
    use baozi_model::{CompileOptions, ModelBudget, Recipe, compile_recipe};

    let mut input = slider(0.25);
    let mut link = input["roots"][0]["children"][0].take();
    link["transform"]["translate"] = json!([0, 0, 0]);
    link["joint"] = json!({"kind":"fixed", "name":"mount"});
    input["roots"][0]["children"][0] = json!({
        "name": "grouping_pivot", "transform": {"translate": [0, 0.027, 0]},
        "children": [link]
    });
    let recipe: Recipe = serde_json::from_value(input).unwrap();
    let scene = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    for (path, origin) in [
        ("robot.urdf", "xyz=\"0 0 0.027\""),
        ("robot.mjcf", "pos=\"0 0 0.027\""),
    ] {
        let (assets, _) = Exporter::default().export_to_memory(path, &scene).unwrap();
        let xml = std::str::from_utf8(&assets.primary).unwrap();
        assert!(xml.contains(origin), "{xml}");
        assert!(xml.contains("name=\"carriage\""), "{xml}");
        assert!(!xml.contains("grouping_pivot"), "{xml}");
    }
}

#[test]
fn collision_refs_are_rewritten_and_protect_definitions_from_removal() {
    let mut recipe = slider(0.25);
    recipe["defs"]["group"] =
        json!({"op":"group", "children":[{"source":"box", "collision":"proxy"}]});
    let session = install(recipe, RoboticsHost);
    let before = session.head(&SessionControl::default()).unwrap();

    for (id, op) in [
        ("remove", json!({"op":"remove_def", "name":"proxy"})),
        (
            "rename_without_rewrite",
            json!({"op":"rename_def", "from":"proxy", "to":"hull"}),
        ),
    ] {
        let receipt = run(&session, edit(id, op));
        assert!(receipt.rejected() && !receipt.committed, "{receipt:?}");
        assert!(
            receipt
                .gate_failures
                .iter()
                .any(|gate| gate.message.contains("proxy"))
        );
        assert_eq!(session.head(&SessionControl::default()).unwrap(), before);
    }

    let receipt = run(
        &session,
        edit(
            "rename",
            json!({"op":"rename_def", "from":"proxy", "to":"hull", "rewrite_refs":true}),
        ),
    );
    assert!(receipt.committed, "{:?}", receipt.gate_failures);
    let inspected = run(&session, json!({"tool":"query", "action":"inspect"}));
    let recipe: Value = serde_json::from_str(
        inspected.data["revision"]["recipe_canonical_json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(recipe["roots"][0]["children"][0]["collision"], "hull");
    assert_eq!(recipe["defs"]["group"]["children"][0]["collision"], "hull");
    assert!(recipe["defs"].get("proxy").is_none());
    assert!(!run(&session, json!({"tool":"build"})).rejected());
}

#[test]
fn sampled_sweep_propagates_to_build_query_and_spatial_summary() {
    for (upper, passed) in [(0.25, true), (1.5, false)] {
        let session = install(slider(upper), RoboticsHost);
        let automatic = run(&session, json!({"tool":"build"}));
        assert_eq!(
            automatic.rejected(),
            !passed,
            "{:?}",
            automatic.gate_failures
        );
        assert_eq!(
            automatic.data["spatial_summary"]["kinematic_sweep_passed"],
            passed
        );
        assert_eq!(automatic.data["kinematic_sweep"]["passed"], passed);

        let verify = json!({"kinematic_sweep":{"samples_per_joint":5}, "fail_on":"error"});
        for request in [
            json!({"tool":"build", "lint":verify}),
            json!({"tool":"query", "action":"lint", "verify":verify}),
        ] {
            let receipt = run(&session, request);
            let report = &receipt.data["kinematic_sweep"];
            assert_eq!(report["passed"], passed, "{receipt:?}");
            assert_eq!(report["incomplete"], false);
            assert_eq!(report["coverage"], "sampled");
            assert_eq!(report["pose_evaluations"], 6);
            assert_eq!(
                receipt.data["spatial_summary"]["kinematic_sweep_passed"],
                passed
            );
            assert_eq!(receipt.rejected(), !passed);
            if !passed {
                assert!(
                    receipt
                        .gate_failures
                        .iter()
                        .any(|gate| gate.code == "kinematic_sweep.intersecting")
                );
                let collisions = report["collisions"].as_array().unwrap();
                assert!(!collisions.is_empty());
                assert!(
                    collisions.iter().all(|hit| hit["pose_label"] != "rest"
                        && hit["is_direct_joint_neighbor"] == true)
                );
            }
        }
    }
}

#[test]
fn sweep_uses_contact_budget_and_session_cancellation() {
    let session = install(slider(0.25), RoboticsHost);
    let request = json!({"tool":"build", "lint":{
        "kinematic_sweep":{}, "contact_config":{"max_bodies":1}
    }})
    .to_string();
    let control = SessionControl::default();
    let receipt = session.execute_json(&request, &control).unwrap();
    assert!(receipt.rejected());
    assert!(!receipt.finding_set_complete);
    assert_eq!(receipt.data["kinematic_sweep"]["incomplete"], true);
    assert_eq!(
        receipt.data["spatial_summary"]["kinematic_sweep_passed"],
        false
    );
    control.cancellation.cancel();
    assert_eq!(
        session.execute_json(&request, &control).unwrap_err().kind,
        SessionErrorKind::Cancelled
    );
}

struct RoboticsHost;

impl SessionHost for RoboticsHost {
    fn export_scene(
        &self,
        scene: &Scene,
        spec: &ExportSpec,
        delivery: &DeliverySpec,
        strict: bool,
        control: &SessionControl,
    ) -> Result<HostExport, SessionError> {
        assert_eq!(delivery.output_format.as_deref(), spec.format_hint());
        let mut exporter = Exporter::default().with_cancellation(control.cancellation.clone());
        if let Some(format) = &spec.format {
            exporter = exporter.with_format_id(format);
        }
        if strict {
            exporter = exporter.with_mode(ExportMode::Strict);
        }
        let (assets, report) = exporter
            .export_to_memory(&spec.filename, scene)
            .map_err(|error| SessionError::new(SessionErrorKind::ExportFailed, error))?;
        Ok(HostExport {
            assets,
            diagnostics: HostDiagnostics::default(),
            loss_occurred: report.loss_occurred(),
        })
    }
}

#[test]
fn robotics_exports_disambiguate_flat_sidecar_artifacts() {
    let session = install(slider(0.25), RoboticsHost);
    let receipt = run(
        &session,
        json!({"tool":"build", "lint":{"strict":false}, "exports":[
            {"filename":"arm.urdf"}, {"filename":"arm.mjcf", "format":"mjcf"}
        ]}),
    );
    assert!(!receipt.rejected(), "{:?}", receipt.gate_failures);
    let control = SessionControl::default();
    let mut documents = Vec::new();
    let mut names = Vec::new();
    for artifact in &receipt.artifacts {
        assert!(is_portable_sidecar(&artifact.filename));
        let bytes = session
            .read_artifact_bytes(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                65536,
                &control,
            )
            .unwrap();
        assert!(bytes.eof);
        match artifact.role {
            ArtifactRole::Export => documents.push(String::from_utf8(bytes.bytes).unwrap()),
            ArtifactRole::Sidecar => {
                assert!(artifact.filename.ends_with(".stl"));
                assert_eq!(bytes.bytes.len(), 84 + 12 * 50);
                names.push(&artifact.filename);
            }
            role => panic!("unexpected artifact: {role:?}"),
        }
    }
    assert_eq!(names.len(), 10);
    assert_eq!(documents.len(), 2);
    assert!(documents[0].contains("<robot "));
    assert!(documents[1].contains("<mujoco "));
    let urdf_names: Vec<_> = names
        .iter()
        .copied()
        .filter(|name| name.starts_with("urdf_"))
        .collect();
    let mjcf_names: Vec<_> = names
        .iter()
        .copied()
        .filter(|name| name.starts_with("mjcf_"))
        .collect();
    assert_eq!(urdf_names.len(), 5);
    assert_eq!(mjcf_names.len(), 5);
    for name in urdf_names {
        assert_eq!(documents[0].matches(&format!("\"{name}\"")).count(), 1);
        assert_eq!(documents[1].matches(&format!("\"{name}\"")).count(), 0);
    }
    for name in mjcf_names {
        assert_eq!(documents[0].matches(&format!("\"{name}\"")).count(), 0);
        assert_eq!(documents[1].matches(&format!("\"{name}\"")).count(), 1);
    }
}

#[test]
fn omitted_sweep_keeps_legacy_intent_and_spatial_keys() {
    let session = Session::new(MemoryStore::new());
    let mut request = edit(
        "legacy",
        json!({"op":"replace_recipe", "recipe":{"schema_version":1}}),
    );
    let committed = run(&session, request.clone());
    assert!(committed.committed);
    request["verify"] = json!({"kinematic_sweep":null});
    let replayed = run(&session, request.clone());
    assert!(replayed.replayed && replayed.committed);
    assert_eq!(replayed.head, committed.head);
    assert_eq!(replayed.build_key, committed.build_key);
    request["verify"]["kinematic_sweep"] = json!({});
    assert_eq!(
        session
            .execute_json(&request.to_string(), &SessionControl::default())
            .unwrap_err()
            .kind,
        SessionErrorKind::IdempotencyConflict
    );

    let build = run(&session, json!({"tool":"build"}));
    assert!(build.data.get("kinematic_sweep").is_none());
    assert_eq!(
        build.data["spatial_summary"],
        json!({
            "bounds_min_m":null, "bounds_max_m":null, "extents_m":null, "aspect_ratio":null,
            "part_count":0, "triangle_count":0,
        })
    );
}
