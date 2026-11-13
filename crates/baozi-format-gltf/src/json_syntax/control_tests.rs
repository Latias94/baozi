use super::tests::{admission_plan, glb};
use super::{MAX_JSON_NESTING_DEPTH, SCAN_CHUNK_BYTES};
use crate::GltfFailureCode;
use baozi_import::{
    FormatFailureDetailValue, ImportCause, ImportDimension, ImportOperationControl, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationOrigin, CancellationSignal, ControlCause};
use std::error::Error;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

type TestResult = Result<(), Box<dyn Error>>;

struct AdmissionCancellation {
    inspected: Arc<AtomicBool>,
    polls: Arc<AtomicUsize>,
    cancel_on: Option<usize>,
}

impl CancellationSignal for AdmissionCancellation {
    fn is_cancelled(&self) -> bool {
        if self.inspected.load(Ordering::SeqCst) {
            return false;
        }
        let poll = self.polls.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_on.is_some_and(|limit| poll >= limit)
    }
}

#[test]
fn long_decoded_keys_cancel_during_real_admission() -> TestResult {
    let prefix = "a".repeat(SCAN_CHUNK_BYTES * 8);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"vendor":[{{"{prefix}🦀a":0,"{prefix}\uD83E\uDD80b":{{"{prefix}🦀a":1}}}}]}}"#
    );
    for is_glb in [false, true] {
        let bytes = if is_glb {
            glb(json.as_bytes())
        } else {
            json.as_bytes().to_vec()
        };
        let surface_len = if is_glb {
            bytes.len() - 20
        } else {
            bytes.len()
        } as u64;
        let inspected = Arc::new(AtomicBool::new(false));
        let plan = admission_plan(|_, _, _| {}, Arc::clone(&inspected))?;
        let source = AssetPath::new(if is_glb {
            "long-keys.glb"
        } else {
            "long-keys.gltf"
        })?;
        let mut cancel_on = None;
        for _ in 0..2 {
            inspected.store(false, Ordering::SeqCst);
            let polls = Arc::new(AtomicUsize::new(0));
            let failure = plan
                .read_bytes(
                    source.clone(),
                    &bytes,
                    ImportOperationControl::default().with_cancellation(AdmissionCancellation {
                        inspected: Arc::clone(&inspected),
                        polls: Arc::clone(&polls),
                        cancel_on,
                    }),
                )
                .expect_err("the inspection format always stops before scene construction")
                .into_operation_failure()?;
            let decode = failure
                .ledger()
                .dimension(ImportDimension::DecodeWork)
                .unwrap();
            assert_eq!(decode.consumed(), 0);
            assert!(decode.attempted() > 0 && decode.attempted() <= surface_len);
            assert_eq!(failure.ledger().current_live_bytes(), 0);
            assert_eq!(failure.ledger().active_reservations(), 0);
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
            if let Some(cancel_on) = cancel_on {
                assert!(!inspected.load(Ordering::SeqCst));
                assert!(decode.attempted() > SCAN_CHUNK_BYTES as u64);
                assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
                assert!(matches!(
                    failure.cause(),
                    ImportCause::Scope(abort)
                        if matches!(abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled {
                            origin: CancellationOrigin::Signal,
                        }))
                ));
            } else {
                assert!(inspected.load(Ordering::SeqCst));
                assert_eq!(decode.attempted(), surface_len);
                let count = polls.load(Ordering::SeqCst);
                assert!(count > 2);
                cancel_on = Some(count / 2);
            }
        }
    }
    Ok(())
}

#[test]
fn opaque_descendants_keep_original_admission_errors() -> TestResult {
    let depth = format!(
        r#"{{"asset":{{"version":"2.0"}},"vendor":[{}0{}]}}"#,
        "[".repeat(MAX_JSON_NESTING_DEPTH),
        "]".repeat(MAX_JSON_NESTING_DEPTH),
    );
    for (json, expected) in [
        (
            br#"{"asset":{"version":"2.0"},"vendor":[{"a":1,"\u0061":2}]}"#.to_vec(),
            Some((
                GltfFailureCode::InvalidDocument,
                "json-object-key",
                br#""\u0061""#.as_slice(),
            )),
        ),
        (
            b"{\"asset\":{\"version\":\"2.0\"},\"extras\":[{\"text\":\"\xff\"}]}".to_vec(),
            Some((
                GltfFailureCode::InvalidUtf8,
                "json-document",
                b"\xff".as_slice(),
            )),
        ),
        (
            br#"{"asset":{"version":"2.0"},"extensions":{"VENDOR_data":[{"value":01}]}}"#.to_vec(),
            Some((
                GltfFailureCode::InvalidDocument,
                "json-number",
                b"1".as_slice(),
            )),
        ),
        (depth.into_bytes(), None),
    ] {
        for is_glb in [false, true] {
            let bytes = if is_glb { glb(&json) } else { json.clone() };
            let inspected = Arc::new(AtomicBool::new(false));
            let plan = admission_plan(|_, _, _| {}, Arc::clone(&inspected))?;
            let failure = plan
                .read_bytes(
                    AssetPath::new(if is_glb {
                        "opaque-error.glb"
                    } else {
                        "opaque-error.gltf"
                    })?,
                    &bytes,
                    ImportOperationControl::default(),
                )
                .expect_err("malformed opaque descendants must fail admission")
                .into_operation_failure()?;
            assert!(!inspected.load(Ordering::SeqCst));
            assert_eq!(failure.ledger().current_live_bytes(), 0);
            assert_eq!(failure.ledger().active_reservations(), 0);
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
            if let Some((code, subject, marker)) = expected {
                let ImportCause::Format(envelope) = failure.cause() else {
                    panic!("expected an opaque syntax error, got {:?}", failure.cause());
                };
                assert_eq!(envelope.code(), code.as_str());
                assert!(envelope.details().iter().any(|detail| {
                    detail.key() == "subject"
                        && matches!(detail.value(), FormatFailureDetailValue::String(value)
                            if value.as_str() == subject)
                }));
                let offset = json
                    .windows(marker.len())
                    .rposition(|bytes| bytes == marker)
                    .unwrap();
                for (key, expected) in [
                    ("byte_offset", offset + if is_glb { 20 } else { 0 }),
                    ("byte_length", marker.len()),
                ] {
                    assert!(envelope.details().iter().any(|detail| {
                        detail.key() == key
                            && matches!(detail.value(), FormatFailureDetailValue::Unsigned(value)
                                if value == expected as u64)
                    }));
                }
            } else {
                assert!(matches!(
                    failure.cause(),
                    ImportCause::Scope(abort)
                        if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource, limit }
                            if *resource == "gltf-json-nesting-depth" && *limit == MAX_JSON_NESTING_DEPTH as u64)
                ));
            }
        }
    }
    Ok(())
}
