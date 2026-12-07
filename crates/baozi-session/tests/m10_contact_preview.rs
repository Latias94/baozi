#![forbid(unsafe_code)]

use baozi_eval::preview::PreviewImage;
use baozi_session::{
    ArtifactRole, MemoryStore, Session, SessionControl, SessionError, SessionHost,
};
use serde_json::{Value, json};

struct RgbaHost;

impl SessionHost for RgbaHost {
    fn encode_png(&self, image: &PreviewImage) -> Result<Vec<u8>, SessionError> {
        Ok(image.rgba.clone())
    }
}

#[test]
fn inspected_contact_artifacts_use_the_prepared_tolerance_at_rest_and_at_time() {
    let session = Session::new(MemoryStore::new()).with_host(RgbaHost);
    let control = SessionControl::default();
    let run = |request: Value| {
        session
            .execute_json(&request.to_string(), &control)
            .unwrap()
    };
    let edit = run(json!({
        "tool":"edit", "request_id":"parts", "expected_head":"force_latest", "ops":[
            {"op":"replace_recipe", "recipe":{"schema_version":1,
                "defs":{"block":{"op":"box", "size":[1,1,1]}},
                "roots":[
                    {"source":"block", "name":"target"},
                    {"source":"block", "name":"neighbor", "transform":{"translate":[1.002,0,0]}}
                ],
                "animations":[{"target":"neighbor", "timestamps":[0,1],
                    "values":{"translation":[[1.002,0,0],[1.003,0,0]]}}]
            }}
        ]
    }));
    assert!(edit.committed, "{:?}", edit.gate_failures);

    for pose in [
        json!({"kind":"rest"}),
        json!({"kind":"at_time", "time_seconds":1}),
    ] {
        let render = |tolerance, filename| {
            let result = run(json!({
                "tool":"build",
                "lint":{"pose":pose, "contact_config":{"enabled":true, "contact_tolerance_meters":tolerance}},
                "renders":[{"filename":filename, "mode":"contact", "view":"front", "size":96,
                    "show_overlay":false, "show_grid":false, "focus_part":"target",
                    "clip_plane":{"normal":[0,1,0], "offset_m":0.25}}]
            }));
            assert!(!result.rejected(), "{:?}", result.gate_failures);
            let [artifact] = result.artifacts.as_slice() else {
                panic!("{:?}", result.artifacts);
            };
            assert_eq!(artifact.role, ArtifactRole::Preview);
            session
                .read_artifact_bytes(
                    &artifact.artifact_id,
                    &artifact.store_instance_id,
                    96 * 96 * 4,
                    &control,
                )
                .unwrap()
                .bytes
        };
        let default = render(0.0001, "near.png");
        assert!(default.as_chunks::<4>().0.contains(&[255, 177, 38, 255]));
        let prepared = render(0.004, "touching.png");
        assert!(prepared.as_chunks::<4>().0.contains(&[30, 205, 170, 255]));
        assert!(!prepared.as_chunks::<4>().0.contains(&[255, 177, 38, 255]));
    }
}
