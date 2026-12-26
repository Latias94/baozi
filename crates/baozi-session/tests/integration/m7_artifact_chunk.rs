use std::collections::BTreeMap;

use baozi_session::{
    ArtifactRole, BuildAction, BuildRequest, CheckoutRecipeFormat, CheckoutRecipeSpec,
    ContactConfig, EditOp, EditRequest, MemoryStore, QueryRequest, Session, SessionControl,
    SessionErrorKind, SessionRequest, VerifySpec,
};
use serde_json::value::RawValue;

const SAMPLE_BRACKET_BZI: &str = "bzi 1\nparam width: length = 120mm [80mm..200mm]\nbase_plate = box(width, 14mm, 64mm)\ntop_cap = box(40mm, 12mm, 30mm) | translate(0, 22mm, 0)\nroot { source: base_plate, name: \"base_plate\" }\nroot { source: top_cap, name: \"top_cap\" }\n";

fn raw_bzi_json(source: &str) -> Box<RawValue> {
    let encoded = serde_json::to_string(source).unwrap();
    RawValue::from_string(encoded).unwrap()
}

#[test]
fn read_artifact_chunk_matches_query_read_artifact_and_enforces_bounds() {
    let session = Session::new(MemoryStore::new());
    let control = SessionControl::default();
    let head = session.head(&control).unwrap();

    let mut request = EditRequest::new(
        "m7-chunk-init",
        head.expected(),
        vec![EditOp::ReplaceRecipe {
            recipe: raw_bzi_json(SAMPLE_BRACKET_BZI),
            params: BTreeMap::new(),
            refresh_assets: false,
        }],
    );
    request.verify = {
        let mut verify_spec = VerifySpec::default();
        verify_spec.contact_config = {
            let mut contact_config = ContactConfig::default();
            contact_config.enabled = true;
            contact_config.near_gap_threshold_meters = 0.03;
            contact_config.fail_on_unknown = true;
            contact_config
        };
        verify_spec
    };

    let edit = session
        .execute(SessionRequest::Edit(request), &control)
        .unwrap();
    assert!(edit.committed, "{edit:#?}");
    assert!(edit.gate_failures.is_empty(), "{edit:#?}");
    let contacts = &edit.data["lint"]["contacts"];
    assert_eq!(contacts["body_count"], 2, "{contacts:#?}");
    assert_eq!(contacts["budget_incomplete"], false, "{contacts:#?}");
    assert_eq!(contacts["unexamined_pairs"], 0, "{contacts:#?}");
    assert_eq!(
        contacts["status_counts"]["intersecting"], 0,
        "{contacts:#?}"
    );
    assert_eq!(contacts["status_counts"]["unknown"], 0, "{contacts:#?}");
    assert_eq!(contacts["status_counts"]["near_gap"], 1, "{contacts:#?}");

    let checkout = session
        .execute(
            SessionRequest::Build({
                let mut build_request = BuildRequest::default();
                build_request.action = BuildAction::Build;
                build_request.checkout_recipe = Some(CheckoutRecipeSpec {
                    filename: "bracket.bzi".into(),
                    format: CheckoutRecipeFormat::Bzi,
                    template: true,
                    asset_lock_filename: None,
                });
                build_request
            }),
            &control,
        )
        .unwrap();
    let artifact = &checkout.artifacts[0];
    assert_eq!(artifact.role, ArtifactRole::Recipe);

    let reader = session
        .open_artifact_reader(&artifact.artifact_id, &artifact.store_instance_id, &control)
        .unwrap();
    for (offset, limit) in [(artifact.byte_len + 1, 1), (0, 0), (0, 4 * 1024 * 1024 + 1)] {
        assert_eq!(
            reader.read_chunk(offset, Some(limit)).unwrap_err().kind,
            SessionErrorKind::InvalidRequest
        );
    }
    let mut assembled = Vec::new();
    let mut offset = 0u64;
    loop {
        let chunk = session
            .read_artifact_chunk(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                offset,
                Some(64),
                &control,
            )
            .unwrap();
        assert_eq!(reader.read_chunk(offset, Some(64)).unwrap(), chunk);
        assert_eq!(chunk.filename, "bracket.bzi");
        assert_eq!(chunk.role, ArtifactRole::Recipe);
        assert_eq!(chunk.offset, offset);
        assert_eq!(chunk.total_bytes, artifact.byte_len);
        assert_eq!(chunk.sha256, artifact.sha256);
        assembled.extend_from_slice(&chunk.bytes);
        offset += chunk.bytes.len() as u64;
        if chunk.eof {
            break;
        }
    }
    assert_eq!(assembled.as_slice(), SAMPLE_BRACKET_BZI.as_bytes());

    let total_len = usize::try_from(artifact.byte_len).unwrap();
    let whole = session
        .read_artifact_bytes(
            &artifact.artifact_id,
            &artifact.store_instance_id,
            total_len,
            &control,
        )
        .unwrap();
    assert_eq!(whole.filename, "bracket.bzi");
    assert_eq!(whole.role, ArtifactRole::Recipe);
    assert_eq!(whole.offset, 0);
    assert_eq!(whole.total_bytes, artifact.byte_len);
    assert_eq!(whole.sha256, artifact.sha256);
    assert!(whole.eof);
    assert_eq!(whole.bytes, assembled);

    assert_eq!(
        session
            .read_artifact_bytes(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                total_len.saturating_sub(1),
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::BudgetExceeded
    );
    assert_eq!(
        session
            .read_artifact_bytes(
                &artifact.artifact_id,
                "0000000000000000000000000000000000000000000000000000000000000000",
                total_len,
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreInstanceMismatch
    );
    assert_eq!(
        session
            .read_artifact_bytes(
                "0000000000000000000000000000000000000000000000000000000000000000",
                &artifact.store_instance_id,
                total_len,
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::NotFound
    );

    let tail = session
        .read_artifact_chunk(
            &artifact.artifact_id,
            &artifact.store_instance_id,
            artifact.byte_len,
            None,
            &control,
        )
        .unwrap();
    assert!(tail.bytes.is_empty());
    assert!(tail.eof);

    let queried = session
        .execute(
            SessionRequest::Query(QueryRequest::ReadArtifact {
                store_instance_id: artifact.store_instance_id.clone(),
                artifact_id: artifact.artifact_id.clone(),
                offset: 0,
                max_bytes: 256 * 1024,
            }),
            &control,
        )
        .unwrap();
    let q_chunk = queried.artifact_chunk.unwrap();
    assert_eq!(q_chunk.total_bytes, artifact.byte_len);
    assert_eq!(q_chunk.sha256, artifact.sha256);

    assert_eq!(
        session
            .read_artifact_chunk(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                0,
                Some(0),
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::InvalidRequest
    );
    assert_eq!(
        session
            .read_artifact_chunk(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                0,
                Some(4 * 1024 * 1024 + 1),
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::InvalidRequest
    );
    assert_eq!(
        session
            .read_artifact_chunk(
                &artifact.artifact_id,
                &artifact.store_instance_id,
                artifact.byte_len + 1,
                None,
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::InvalidRequest
    );
    assert_eq!(
        session
            .read_artifact_chunk(
                &artifact.artifact_id,
                "0000000000000000000000000000000000000000000000000000000000000000",
                0,
                None,
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::StoreInstanceMismatch
    );
    assert_eq!(
        session
            .read_artifact_chunk(
                "0000000000000000000000000000000000000000000000000000000000000000",
                &artifact.store_instance_id,
                0,
                None,
                &control,
            )
            .unwrap_err()
            .kind,
        SessionErrorKind::NotFound
    );
    session.recover(true, &control).unwrap();
    assert_eq!(reader.read_chunk(0, None).unwrap().bytes, assembled);
    assert!(reader.read_chunk(artifact.byte_len, None).unwrap().eof);
    assert!(
        session
            .open_artifact_reader(&artifact.artifact_id, &artifact.store_instance_id, &control)
            .is_err()
    );
}

#[test]
fn render_spec_accepts_show_grid_and_show_overlay_overrides() {
    let default_render: baozi_session::RenderSpec =
        serde_json::from_str(r#"{"filename":"clay.png","mode":"clay","view":"iso","size":256}"#)
            .unwrap();
    assert_eq!(default_render.show_grid, None);
    assert_eq!(default_render.show_overlay, None);

    let geometry_only: baozi_session::RenderSpec = serde_json::from_str(
        r#"{"filename":"clay.png","mode":"clay","view":"iso","size":256,"show_grid":false,"show_overlay":false}"#,
    )
    .unwrap();
    assert_eq!(geometry_only.show_grid, Some(false));
    assert_eq!(geometry_only.show_overlay, Some(false));

    let bad_diff: Result<baozi_session::VisualDiffSpec, _> = serde_json::from_str(
        r#"{"against":"head","render":{"filename":"diff.png","mode":"clay","show_grid":false}}"#,
    );
    assert!(bad_diff.is_err());
}
