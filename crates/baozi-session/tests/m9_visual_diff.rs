#![forbid(unsafe_code)]

use baozi_session::{
    BuildRequest, EditRequest, ExpectedHead, MemoryStore, RenderSpec, Session, SessionControl,
    SessionErrorKind, SessionRequest, VisualDiffSpec,
};
use serde_json::{Value, json};

#[test]
fn visual_diff_rejects_part_id_and_enabled_preview_effects_on_both_entry_points() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    for (field, value, message) in [
        (
            "mode",
            json!("part_id"),
            "mode must be clay, normals, or albedo",
        ),
        ("ssao", json!(true), "cannot enable ssao or show_dimensions"),
        (
            "show_dimensions",
            json!(true),
            "cannot enable ssao or show_dimensions",
        ),
    ] {
        let mut render = json!({"filename":"change.png"});
        render[field] = value;
        assert!(
            serde_json::from_value::<VisualDiffSpec>(json!({"against":"head", "render":render}))
                .unwrap_err()
                .to_string()
                .contains(message)
        );

        let diff = VisualDiffSpec {
            against: Default::default(),
            render: serde_json::from_value::<RenderSpec>(render).unwrap(),
        };
        let build = BuildRequest {
            visual_diff: Some(diff.clone()),
            ..BuildRequest::default()
        };
        let mut edit = EditRequest::new("invalid-diff", ExpectedHead::ForceLatest, vec![]);
        edit.outputs.visual_diff = Some(diff);
        for request in [SessionRequest::Build(build), SessionRequest::Edit(edit)] {
            let error = session.execute(request, &control).unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::InvalidRequest);
            assert!(error.message.contains(message));
        }
    }

    let diff: VisualDiffSpec = serde_json::from_value(json!({"against":"head", "render":{
        "filename":"change.png", "ssao":false, "show_dimensions":false
    }}))
    .unwrap();
    assert_eq!(diff.render.ssao, Some(false));
    assert_eq!(diff.render.show_dimensions, Some(false));
}

#[test]
fn described_render_schema_lists_preview_fields_and_restricts_comparisons() {
    let description = baozi_session::registry::describe(Some("build")).unwrap();
    let fields = &description["tools"][0]["schema"]["oneOf"][0]["properties"];
    let preview = &fields["renders"]["items"]["properties"];
    let diff = &fields["visual_diff"]["anyOf"][0]["properties"]["render"]["properties"];
    let modes = |fields: &Value| {
        fields["mode"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("part_id"))
    };
    assert!(modes(preview));
    assert!(!modes(diff));
    for option in ["ssao", "show_dimensions"] {
        assert_eq!(preview[option]["anyOf"][0], json!({"type":"boolean"}));
        assert_eq!(diff[option]["anyOf"][0], json!({"const":false}));
    }
}
