#![forbid(unsafe_code)]

use baozi_eval::preview::PreviewImage;
use baozi_session::{
    ArtifactRole, BuildRequest, EditRequest, ExpectedHead, MemoryStore, RenderSpec, Session,
    SessionControl, SessionError, SessionErrorKind, SessionHost, SessionRequest, VisualDiffSpec,
    registry,
};
use serde_json::{Value, json};

#[test]
fn orbit_and_clip_plane_require_objects_with_named_fields() {
    for render in [
        r#"{"filename":"test.png","view":{"orbit":[35,20]}}"#,
        r#"{"filename":"test.png","clip_plane":[[1,0,0],0.2]}"#,
    ] {
        let error = serde_json::from_str::<RenderSpec>(render).unwrap_err();
        assert!(
            error.to_string().contains("object with named fields"),
            "{error}"
        );
    }
}

#[test]
fn render_spec_round_trips_shading_with_strict_fields() {
    let render: RenderSpec = serde_json::from_value(json!({
        "filename":"preview.png", "shading":"toon",
    }))
    .unwrap();
    let wire = serde_json::to_value(&render).unwrap();
    assert_eq!(wire["mode"], "shaded");
    assert_eq!(wire["shading"], "toon");
    assert_eq!(serde_json::from_value::<RenderSpec>(wire).unwrap(), render);
    for bad in [
        json!({"shading":"metal"}),
        json!({"unused":true}),
        json!({"mode":null}),
    ] {
        let mut wire = json!({"filename":"preview.png"});
        wire.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(serde_json::from_value::<RenderSpec>(wire).is_err());
    }
}

#[test]
fn visual_comparison_rejects_preview_options_in_json_and_rust_requests() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let reject_json = |render: &Value, message: &str| {
        let diff = json!({"against":"head", "render":render});
        for request in [
            json!({"tool":"build", "visual_diff":diff}),
            json!({"tool":"edit", "request_id":"invalid-diff", "expected_head":"force_latest",
                "ops":[], "outputs":{"visual_diff":diff}}),
        ] {
            let error = session
                .execute_json(&request.to_string(), &control)
                .unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
            assert!(error.message.contains(message), "{request}: {error}");
        }
    };
    for (field, value, message) in [
        ("studio_ibl", json!(false), "studio_ibl"),
        (
            "view",
            json!({"orbit":{"azimuth_deg":15, "elevation_deg":10}}),
            "orbit",
        ),
        ("focus_part", json!("probe"), "focus_part"),
        ("ghost_alpha", json!(0.0), "ghost_alpha"),
        (
            "clip_plane",
            json!({"normal":[1,0,0], "offset_m":0}),
            "clip_plane",
        ),
        ("show_grid", json!(false), "show_grid"),
        ("show_overlay", json!(false), "show_overlay"),
        ("vlm_hud", json!(true), "vlm_hud"),
    ] {
        let mut render = json!({"filename":"diff.png"});
        render[field] = value;
        reject_json(&render, message);

        let diff = VisualDiffSpec {
            against: Default::default(),
            render: serde_json::from_value::<RenderSpec>(render).unwrap(),
        };
        let mut edit = EditRequest::new("invalid-diff", ExpectedHead::ForceLatest, vec![]);
        edit.outputs.visual_diff = Some(diff.clone());
        let mut build = BuildRequest::default();
        build.visual_diff = Some(diff);
        for request in [SessionRequest::Edit(edit), SessionRequest::Build(build)] {
            let error = session.execute(request, &control).unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
            assert!(error.message.contains(message), "{error}");
        }
    }
    for field in [
        "studio_ibl",
        "focus_part",
        "ghost_alpha",
        "clip_plane",
        "show_grid",
        "show_overlay",
    ] {
        let mut render = json!({"filename":"diff.png"});
        render[field] = Value::Null;
        reject_json(&render, field);
    }
    reject_json(
        &json!({"filename":"diff.png", "mode":"depth"}),
        "clay, normals, or albedo",
    );
}

#[test]
fn visual_comparison_keeps_resolution_and_legacy_render_options() {
    let wire = json!({"against":"head", "render":{
        "filename":"diff.png", "mode":"albedo", "view":"front", "size":96,
        "ssao":false, "show_dimensions":false, "vlm_hud":false,
    }});
    let diff: VisualDiffSpec = serde_json::from_str(&wire.to_string()).unwrap();
    assert_eq!(serde_json::to_value(diff).unwrap(), wire);

    let diff: VisualDiffSpec = serde_json::from_str(
        r#"{"against":"head","render":{"filename":"diff.png","ssao":null,"show_dimensions":null}}"#,
    )
    .unwrap();
    assert!(diff.render.ssao.is_none());
    assert!(diff.render.show_dimensions.is_none());
    assert!(diff.render.vlm_hud.is_none());
}

#[test]
fn full_discovery_distinguishes_previews_from_visual_comparisons() {
    let described = registry::describe(Some("build")).unwrap();
    let properties = &described["tools"][0]["schema"]["oneOf"][0]["properties"];
    let preview = &properties["renders"]["items"]["properties"];
    let diff = &properties["visual_diff"]["anyOf"][0]["properties"]["render"];
    assert!(
        preview["mode"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("depth"))
    );
    assert_eq!(
        diff["properties"]["mode"]["enum"],
        json!(["clay", "normals", "albedo"])
    );
    let legacy = &diff["properties"]["view"]["anyOf"][0];
    assert_eq!(
        legacy["enum"],
        json!(["iso", "front", "back", "left", "right", "top", "bottom"])
    );
    let views = &preview["view"]["anyOf"][0]["oneOf"];
    assert_eq!(views[0], *legacy);
    let orbit = &views[1]["properties"]["orbit"];
    assert_eq!(orbit["required"], json!(["azimuth_deg", "elevation_deg"]));
    assert_eq!(orbit["properties"]["azimuth_deg"]["minimum"], -180);
    assert_eq!(orbit["properties"]["elevation_deg"]["maximum"], 90);
    assert_eq!(diff["additionalProperties"], false);
    assert_eq!(diff["properties"]["size"], preview["size"]);
    assert_eq!(preview["vlm_hud"]["anyOf"][0]["type"], "boolean");
    assert_eq!(diff["properties"]["vlm_hud"]["anyOf"][0]["const"], false);
    assert_eq!(
        properties["lint"]["anyOf"][0]["properties"]["strict"]["default"],
        false
    );
    for field in [
        "studio_ibl",
        "focus_part",
        "ghost_alpha",
        "clip_plane",
        "show_grid",
        "show_overlay",
    ] {
        assert!(preview.get(field).is_some(), "{field}");
        assert!(diff["properties"].get(field).is_none(), "{field}");
    }
}

struct RgbaHost;

impl SessionHost for RgbaHost {
    fn encode_png(&self, image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
        // Hash the actual preview pixels without an image codec in the session crate.
        assert_eq!((image.width, image.height), (96, 96));
        Ok(image.rgba.clone())
    }
}

#[test]
fn session_rejects_out_of_range_ghost_alpha_before_replaying_edits() {
    for (valid, distinct, invalid) in [(-0.0, 1e-50, -1e-50), (1.0, 0.99999999, 1.00000001)] {
        let session = Session::new(MemoryStore::new()).with_host(RgbaHost);
        let control = SessionControl::default();
        let mut edit: EditRequest = serde_json::from_str(
            r#"{"request_id":"opacity","expected_head":"force_latest","ops":[
                {"op":"replace_recipe","recipe":{"schema_version":1,
                    "defs":{"box":{"op":"box","size":[1,1,1]}},
                    "roots":[{"source":"box"}]}}
            ],"outputs":{"renders":[{"filename":"view.png","size":96}]}}"#,
        )
        .unwrap();
        edit.outputs.renders[0].ghost_alpha = Some(valid);
        let valid_json = serde_json::to_string(&SessionRequest::Edit(edit.clone())).unwrap();
        let committed = session.execute_json(&valid_json, &control).unwrap();
        assert!(committed.committed, "{:?}", committed.gate_failures);
        let replay = session.execute_json(&valid_json, &control).unwrap();
        assert_eq!(committed.head, replay.head);

        edit.outputs.renders[0].ghost_alpha = Some(distinct);
        let distinct_json = serde_json::to_string(&SessionRequest::Edit(edit.clone())).unwrap();
        let conflict = session.execute_json(&distinct_json, &control).unwrap_err();
        assert_eq!(conflict.kind, SessionErrorKind::IdempotencyConflict);

        edit.outputs.renders[0].ghost_alpha = Some(invalid);
        let mut build = BuildRequest::default();
        build.renders = edit.outputs.renders.clone();
        for request in [SessionRequest::Edit(edit), SessionRequest::Build(build)] {
            let raw = serde_json::to_string(&request).unwrap();
            for error in [
                session.execute_json(&raw, &control).unwrap_err(),
                session.execute(request, &control).unwrap_err(),
            ] {
                assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
                assert!(error.message.contains("ghost_alpha"), "{error}");
            }
        }
        assert_eq!(session.head(&control).unwrap(), committed.head);
    }
}

#[test]
fn session_renders_orbit_studio_focus_ghost_opacity_and_sections_at_rest_and_at_time() {
    let session = Session::new(MemoryStore::new()).with_host(RgbaHost);
    let control = SessionControl::default();
    let run = |request: Value| {
        session
            .execute_json(&request.to_string(), &control)
            .unwrap()
    };
    let apply = run(json!({
        "tool":"edit", "request_id":"scene", "expected_head":"force_latest", "ops":[
            {"op":"replace_recipe", "recipe":{"schema_version":1, "defs":{
                "probe":{"op":"chamfered_box", "size":[0.2,0.12,0.1], "chamfer":0.01},
                "context":{"op":"box", "size":[0.24,0.12,0.06]}
            }, "roots":[
                {"source":"probe", "name":"probe"},
                {"source":"context", "name":"context", "transform":{"translate":[0.09,0.02,0.16]}}
            ], "animations":[{"target":"probe", "timestamps":[0,1],
                "values":{"translation":[[0,0,0],[0.04,0,0]]}}]}}
        ]
    }));
    assert!(apply.committed, "{:?}", apply.gate_failures);
    use baozi_session::{QueryKind, RenderMode, RenderQuery, RenderShading};
    let mut query = RenderQuery::default();
    query.size = Some(96);
    query.mode = Some(RenderMode::ShadedWith(RenderShading::Toon));
    for shading in [None, Some(RenderShading::Toon)] {
        query.shading = shading;
        let request = SessionRequest::Query(QueryKind::Render(query.clone()));
        let wire = json!(request);
        assert_eq!(wire["mode"], "shaded");
        assert_eq!(wire["shading"], "toon");
        let receipt = session.execute(request, &control).unwrap();
        assert_eq!(receipt.data["mode"], "shaded");
        assert_eq!(receipt.data["shading"], "toon");
        assert_eq!(receipt.artifacts, run(wire).artifacts);
    }
    query.shading = Some(RenderShading::Matcap);
    assert_eq!(
        session
            .execute(SessionRequest::Query(QueryKind::Render(query)), &control)
            .unwrap_err()
            .kind,
        SessionErrorKind::InvalidRequest
    );
    let mut base = json!({"filename":"view.png", "mode":"shaded", "view":"front", "size":96,
        "show_overlay":false, "show_grid":false});
    let preview = |render: &Value, pose: &Value| {
        let built = run(json!({"tool":"build", "renders":[render], "pose":pose}));
        assert!(!built.rejected(), "{:?}", built.gate_failures);
        let [png] = built.artifacts.as_slice() else {
            panic!("{:?}", built.artifacts)
        };
        assert_eq!(png.role, ArtifactRole::Preview);
        png.sha256.clone()
    };
    let rest = json!({"kind":"rest"});
    let mut previous = preview(&base, &rest);
    for (field, value) in [
        (
            "view",
            json!({"orbit":{"azimuth_deg":22.5,"elevation_deg":5}}),
        ),
        ("studio_ibl", json!(true)),
        ("focus_part", json!("probe")),
        ("ghost_alpha", json!(0)),
        ("clip_plane", json!({"normal":[1,0,0], "offset_m":0})),
    ] {
        base[field] = value;
        let next = preview(&base, &rest);
        assert_ne!(next, previous, "{field} did not affect the preview");
        previous = next;
    }
    let sampled = preview(&base, &json!({"kind":"at_time", "time_seconds":0.5}));
    assert_ne!(sampled, previous);
}
