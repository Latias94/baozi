mod common;

use baozi_import::{
    ImportCause, ImportDimension, ImportFailure, ImportOperationControl, ImportProgressPhase,
    ImportProgressUnit, LedgerCause, ResourceLimits, ScopeAbortCause,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, ProgressDecision, ProgressEvent,
};
use common::{
    BinaryFacet, ascii_triangle, binary_stl, import_bytes_forced_with_limits,
    import_bytes_forced_with_limits_and_control,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const SCAN_CHUNK_BYTES: usize = 4 * 1024;

#[derive(Clone)]
struct ArmedPollCancellation {
    armed: Arc<AtomicBool>,
    polls: Arc<AtomicUsize>,
    cancel_on: Option<usize>,
}

impl CancellationSignal for ArmedPollCancellation {
    fn is_cancelled(&self) -> bool {
        if !self.armed.load(Ordering::SeqCst) {
            return false;
        }
        let poll = self.polls.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_on.is_some_and(|cancel_on| poll >= cancel_on)
    }
}

fn controlled_import(cancel_on: Option<usize>) -> (ImportOperationControl, Arc<AtomicUsize>) {
    let armed = Arc::new(AtomicBool::new(false));
    let polls = Arc::new(AtomicUsize::new(0));
    let signal = ArmedPollCancellation {
        armed: Arc::clone(&armed),
        polls: Arc::clone(&polls),
        cancel_on,
    };
    let control = ImportOperationControl::default()
        .with_cancellation(signal)
        .with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Detect {
                    armed.store(true, Ordering::SeqCst);
                }
                ProgressDecision::Continue
            },
        );
    (control, polls)
}

fn assert_cancelled(failure: &ImportFailure) {
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                })
            )
    ));
}

fn assert_resource_limit(failure: &ImportFailure, resource: &'static str, limit: u64) {
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!(
            "expected scope-owned resource failure, got {:?}",
            failure.cause()
        );
    };
    let ScopeAbortCause::ResourceLimit {
        resource: actual_resource,
        limit: actual_limit,
    } = abort.cause()
    else {
        panic!("expected resource limit failure, got {:?}", abort.cause());
    };
    assert_eq!(*actual_resource, resource);
    assert_eq!(*actual_limit, limit);
}

fn assert_ledger_limit(failure: &ImportFailure, dimension: ImportDimension, limit: u64) {
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!(
            "expected scope-owned ledger failure, got {:?}",
            failure.cause()
        );
    };
    let ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
        dimension: actual_dimension,
        limit: actual_limit,
        ..
    }) = abort.cause()
    else {
        panic!("expected ledger limit failure, got {:?}", abort.cause());
    };
    assert_eq!(*actual_dimension, dimension);
    assert_eq!(*actual_limit, limit);
}

fn limit_value(failure: &ImportFailure, expected_dimension: ImportDimension) -> u64 {
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("expected a scope limit: {failure:?}");
    };
    let ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
        dimension, value, ..
    }) = abort.cause()
    else {
        panic!("expected a detailed ledger limit: {failure:?}");
    };
    assert_eq!(*dimension, expected_dimension);
    *value
}

fn cancelled_failure(source: &str, bytes: &[u8], cancel_on: usize) -> ImportFailure {
    let (control, polls) = controlled_import(Some(cancel_on));
    let failure = import_bytes_forced_with_limits_and_control(
        source,
        bytes,
        ResourceLimits::default(),
        control,
    )
    .expect_err("the selected public checkpoint must observe cancellation");
    assert_cancelled(&failure);
    assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
    failure
}

#[test]
fn ascii_decoded_length_budget_is_exact_without_line_index_storage() {
    let document = ascii_triangle("decoded-budget");
    let decoded_bytes = document.len() as u64;

    let mut exact = ResourceLimits::default();
    exact.max_decoded_utf8_bytes = decoded_bytes;
    exact.max_line_index_bytes = 0;
    let _report = import_bytes_forced_with_limits("decoded-exact.stl", document.as_bytes(), exact)
        .expect("the exact decoded-text byte limit must admit ASCII STL");

    let limit = decoded_bytes - 1;
    let mut below = ResourceLimits::default();
    below.max_decoded_utf8_bytes = limit;
    below.max_line_index_bytes = 0;
    let failure =
        import_bytes_forced_with_limits("decoded-over-limit.stl", document.as_bytes(), below)
            .expect_err("one byte below the decoded ASCII length must fail before parsing");
    assert_resource_limit(&failure, "stl-decoded-text", limit);
}

#[test]
fn ascii_text_qualification_checks_the_complete_source_before_records() {
    let mut document = ascii_triangle("whole-source").into_bytes();
    let invalid_offset = document.len() as u64;
    document.push(u8::MAX);
    let mut limits = ResourceLimits::default();
    limits.max_records = 0;
    let failure = import_bytes_forced_with_limits("whole-source.stl", &document, limits)
        .expect_err("invalid UTF-8 in the suffix must win before the first record");
    let envelope = common::expected_stl_failure(&failure);
    assert_eq!(envelope.code(), "stl.invalid_utf8");
    assert_eq!(
        common::stl_unsigned_detail(envelope, "byte_offset"),
        Some(invalid_offset)
    );
}

#[test]
fn crlf_line_limit_counts_content_bytes_without_the_newline() {
    let lf_document = ascii_triangle("part one line limit");
    let max_content_bytes = lf_document
        .lines()
        .map(str::len)
        .max()
        .expect("the ASCII STL fixture has lines");
    let document = lf_document.replace('\n', "\r\n");
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = max_content_bytes;

    import_bytes_forced_with_limits("crlf-line-limit.stl", document.as_bytes(), limits)
        .expect("CRLF bytes must not reduce the admitted line-content budget");

    let mut below = ResourceLimits::default();
    below.max_line_bytes = max_content_bytes - 1;
    let failure =
        import_bytes_forced_with_limits("crlf-line-over-limit.stl", document.as_bytes(), below)
            .expect_err("one byte below the longest CRLF line content must fail");
    assert_resource_limit(
        &failure,
        "line-bytes",
        u64::try_from(max_content_bytes - 1).expect("test line length must fit in u64"),
    );
}

#[test]
fn multiword_solid_names_keep_full_string_and_per_word_token_limits() {
    let name = "part one segment middle";
    let document = ascii_triangle(name);
    let mut limits = ResourceLimits::default();
    limits.max_string_bytes = name.len();
    limits.max_token_bytes = "endsolid".len();
    limits.max_tokens = document.split_ascii_whitespace().count() as u64;

    let _report =
        import_bytes_forced_with_limits("name-limits.stl", document.as_bytes(), limits.clone())
            .expect("the whole name may exceed the per-word limit within its string budget");

    let mut below_string = limits.clone();
    below_string.max_string_bytes -= 1;
    let failure =
        import_bytes_forced_with_limits("name-string-limit.stl", document.as_bytes(), below_string)
            .expect_err("the full multiword name must fit the string budget before copying");
    assert_resource_limit(&failure, "string-bytes", name.len() as u64 - 1);

    let mut below_tokens = limits.clone();
    below_tokens.max_tokens -= 1;
    let failure = import_bytes_forced_with_limits(
        "name-token-count-limit.stl",
        document.as_bytes(),
        below_tokens,
    )
    .expect_err("every word of the closing solid name must still admit a token");
    assert_ledger_limit(&failure, ImportDimension::Tokens, limits.max_tokens - 1);
    assert_eq!(
        limit_value(&failure, ImportDimension::Tokens),
        limits.max_tokens
    );

    let oversized_end = document.replace(
        &format!("endsolid {name}"),
        &format!("endsolid {name} oversized"),
    );
    let mut end_limits = limits;
    end_limits.max_tokens += 1;
    let failure = import_bytes_forced_with_limits(
        "end-name-token-limit.stl",
        oversized_end.as_bytes(),
        end_limits,
    )
    .expect_err("closing names must enforce each token's byte limit before name comparison");
    assert_resource_limit(&failure, "token-bytes", "endsolid".len() as u64);
}

#[test]
fn binary_stl_does_not_consume_decoded_text_budget() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let mut limits = ResourceLimits::default();
    limits.max_decoded_utf8_bytes = 0;

    let _report = import_bytes_forced_with_limits("binary-no-text.stl", &bytes, limits)
        .expect("binary STL must not require decoded-text storage");
}

#[test]
fn binary_stl_does_not_consume_line_index_budget() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let mut limits = ResourceLimits::default();
    limits.max_line_index_bytes = 0;

    let _report = import_bytes_forced_with_limits("binary-no-line-index.stl", &bytes, limits)
        .expect("binary STL must not require text line-index storage");
}

#[test]
fn ascii_profile_cancellation_is_bounded_by_scan_chunks() {
    const PREFIX_CHUNKS: usize = 8;

    let mut document = ascii_triangle("profile").into_bytes();
    document.resize(document.len() + SCAN_CHUNK_BYTES * PREFIX_CHUNKS, b' ');
    document.push(b'\n');
    let (calibration_control, calibration_polls) = controlled_import(None);
    let _report = import_bytes_forced_with_limits_and_control(
        "profile-calibration.stl",
        &document,
        ResourceLimits::default(),
        calibration_control,
    )
    .expect("the valid long ASCII fixture must complete without cancellation");
    let total_polls = calibration_polls.load(Ordering::SeqCst);
    assert!(total_polls > 0);

    let mut boundaries = Vec::new();
    for offset in [SCAN_CHUNK_BYTES, document.len() - SCAN_CHUNK_BYTES] {
        let mut malformed = document.clone();
        malformed[offset] = u8::MAX;
        let (control, polls) = controlled_import(None);
        let failure = import_bytes_forced_with_limits_and_control(
            "profile-boundary.stl",
            &malformed,
            ResourceLimits::default(),
            control,
        )
        .expect_err("invalid UTF-8 must stop the actual scan");
        let envelope = common::expected_stl_failure(&failure);
        assert_eq!(envelope.code(), "stl.invalid_utf8");
        boundaries.push(polls.load(Ordering::SeqCst));
    }
    let cancel_on = boundaries[0] + (boundaries[1] - boundaries[0]) / 2;
    assert!(boundaries[0] < cancel_on && cancel_on < boundaries[1]);
    assert!(cancel_on < total_polls);
    cancelled_failure("profile-cancel.stl", &document, cancel_on);
    let mut malformed = document;
    *malformed
        .last_mut()
        .expect("the ASCII cancellation fixture is non-empty") = 0;
    cancelled_failure("profile-malformed-cancel.stl", &malformed, cancel_on);
}

#[test]
fn ascii_solid_name_copy_cancellation_precedes_geometry_admission() {
    let name = "x".repeat(SCAN_CHUNK_BYTES * 8);
    let document = ascii_triangle(&name);
    let mut limits = ResourceLimits::default();
    limits.max_string_bytes = name.len() - 1;
    let (control, polls) = controlled_import(None);
    let failure = import_bytes_forced_with_limits_and_control(
        "name-copy.stl",
        document.as_bytes(),
        limits,
        control,
    )
    .expect_err("the name byte budget must stop before copying");
    assert_resource_limit(&failure, "string-bytes", name.len() as u64 - 1);
    let cancel_on = polls.load(Ordering::SeqCst) + 1;
    let (control, polls) = controlled_import(Some(cancel_on));
    let mut limits = ResourceLimits::default();
    limits.max_faces = 0;
    let failure = import_bytes_forced_with_limits_and_control(
        "name-copy.stl",
        document.as_bytes(),
        limits,
        control,
    )
    .expect_err("name cancellation must win over the first face admission");
    assert_cancelled(&failure);
    assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
}

#[test]
fn ascii_solid_name_comparison_cancellation_is_between_real_mismatch_boundaries() {
    const NAME_CHUNKS: usize = 8;

    let name = format!("{} part one", "x".repeat(SCAN_CHUNK_BYTES * NAME_CHUNKS));
    let document = ascii_triangle(&name);
    let mut boundaries = Vec::new();
    for offset in [0, name.len() - 1] {
        let mut closing = name.as_bytes().to_vec();
        closing[offset] = b'y';
        let closing = String::from_utf8(closing).unwrap();
        let malformed =
            document.replace(&format!("endsolid {name}"), &format!("endsolid {closing}"));
        let (control, polls) = controlled_import(None);
        let failure = import_bytes_forced_with_limits_and_control(
            "name-mismatch.stl",
            malformed.as_bytes(),
            ResourceLimits::default(),
            control,
        )
        .expect_err("different closing names must fail in the actual comparison");
        let envelope = common::expected_stl_failure(&failure);
        assert_eq!(envelope.code(), "stl.invalid_structure");
        assert_eq!(
            common::stl_string_detail(envelope, "reason"),
            Some("name-mismatch")
        );
        boundaries.push((polls.load(Ordering::SeqCst), malformed));
    }
    let cancel_on = boundaries[0].0 + (boundaries[1].0 - boundaries[0].0) / 2;
    assert!(boundaries[0].0 < cancel_on && cancel_on < boundaries[1].0);
    cancelled_failure("name-comparison-cancel.stl", document.as_bytes(), cancel_on);
    cancelled_failure(
        "name-mismatch-cancel.stl",
        boundaries[1].1.as_bytes(),
        cancel_on,
    );
}
