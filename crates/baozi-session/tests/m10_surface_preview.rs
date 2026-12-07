#![forbid(unsafe_code)]

use baozi_eval::preview::PreviewImage;
use baozi_session::{
    ArtifactRole, BuildRequest, EditRequest, ExpectedHead, MemoryStore, RenderSpec, RenderView,
    Session, SessionControl, SessionError, SessionErrorKind, SessionHost, SessionRequest,
    VisualDiffSpec, registry,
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
fn visual_comparison_rejects_pass_two_options_in_json_and_rust_requests() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    for (field, value, message) in [
        ("studio_ibl", json!(true), "studio_ibl"),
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
    ] {
        let mut render = json!({"filename":"diff.png"});
        render[field] = value;
        let error =
            serde_json::from_value::<VisualDiffSpec>(json!({"against":"head", "render":render}))
                .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");

        let diff = VisualDiffSpec {
            against: Default::default(),
            render: serde_json::from_value::<RenderSpec>(render).unwrap(),
        };
        let mut edit = EditRequest::new("invalid-diff", ExpectedHead::ForceLatest, vec![]);
        edit.outputs.visual_diff = Some(diff.clone());
        let build = BuildRequest {
            visual_diff: Some(diff),
            ..Default::default()
        };
        for request in [SessionRequest::Edit(edit), SessionRequest::Build(build)] {
            let error = session.execute(request, &control).unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
            assert!(error.message.contains(message), "{error}");
        }
    }
    let diff: VisualDiffSpec = serde_json::from_value(json!({"against":"head", "render":{
        "filename":"diff.png", "view":"front", "studio_ibl":false,
        "focus_part":null, "ghost_alpha":null, "clip_plane":null,
    }}))
    .unwrap();
    assert_eq!(diff.render.view, Some(RenderView::Front));
    assert_eq!(diff.render.studio_ibl, Some(false));
}

#[test]
fn full_discovery_distinguishes_previews_from_visual_comparisons() {
    let described = registry::describe(Some("build")).unwrap();
    let properties = &described["tools"][0]["schema"]["oneOf"][0]["properties"];
    let preview = &properties["renders"]["items"]["properties"];
    let diff = &properties["visual_diff"]["anyOf"][0]["properties"]["render"];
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
    assert_eq!(preview["studio_ibl"]["anyOf"][0], json!({"type":"boolean"}));
    assert_eq!(
        diff["properties"]["studio_ibl"]["anyOf"][0],
        json!({"const":false})
    );
    assert_eq!(diff["additionalProperties"], false);
    for field in ["focus_part", "ghost_alpha", "clip_plane"] {
        assert!(preview.get(field).is_some(), "{field}");
        assert_eq!(diff["properties"][field], json!({"type":"null"}), "{field}");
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
