mod common;

use baozi_format_obj::{ObjImportOptions, ObjTextDecodingMode};
use baozi_import::{
    ConformancePolicy, FormatFailureDetailValue, ImportCause, ImportDimension,
    ImportOperationControl, ImportProgressPhase, ImportProgressUnit, ImportTerminalCause,
    ImportTerminalFailureClass, ResourceLimits, ScopeAbortCause,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, ProgressDecision, ProgressEvent,
};
use common::{
    TestResult, expected_failure, expected_success, import_assets_result,
    import_assets_result_with_control, import_assets_result_with_text_policy_and_control,
    import_bytes_result, scene_snapshot, snapshot_line_containing,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const SCAN_CHUNK_BYTES: usize = 4 * 1024;
const SORT_COMPARISON_CHUNK: u64 = 64;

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
    controlled_import_from_phase(ImportProgressPhase::Detect, cancel_on)
}

fn controlled_import_from_phase(
    arm_phase: ImportProgressPhase,
    cancel_on: Option<usize>,
) -> (ImportOperationControl, Arc<AtomicUsize>) {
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
                if event.phase() == arm_phase {
                    armed.store(true, Ordering::SeqCst);
                }
                ProgressDecision::Continue
            },
        );
    (control, polls)
}

fn assert_cancelled(failure: &baozi_import::ImportFailure) {
    assert!(
        matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(
                    abort.cause(),
                    ScopeAbortCause::Control(ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal,
                    })
                )
        ),
        "expected signal cancellation, got {:?}",
        failure.cause()
    );
}

fn work_attempted(failure: &baozi_import::ImportFailure, dimension: ImportDimension) -> u64 {
    failure
        .ledger()
        .dimension(dimension)
        .expect("tested work dimension is configured")
        .attempted()
}

fn first_cancelled_dimension_prefix_at_least(
    total_polls: usize,
    dimension: ImportDimension,
    target_attempted: u64,
    mut run_cancelled: impl FnMut(usize) -> TestResult<baozi_import::ImportFailure>,
) -> TestResult<(usize, baozi_import::ImportFailure)> {
    let mut low = 1usize;
    let mut high = total_polls;
    while low < high {
        let middle = low + (high - low) / 2;
        let failure = run_cancelled(middle)?;
        if work_attempted(&failure, dimension) >= target_attempted {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    let failure = run_cancelled(low)?;
    assert!(work_attempted(&failure, dimension) >= target_attempted);
    Ok((low, failure))
}

fn format_byte_offset(failure: &baozi_import::ImportFailure) -> Option<u64> {
    let ImportCause::Format(envelope) = failure.cause() else {
        return None;
    };
    envelope
        .details()
        .iter()
        .find(|detail| detail.key() == "byte_offset")
        .and_then(|detail| match detail.value() {
            FormatFailureDetailValue::Unsigned(value) => Some(value),
            _ => None,
        })
}

fn import_atomic_frontier_document(
    document: &[u8],
    limits: ResourceLimits,
    replace_invalid_utf8: bool,
    control: ImportOperationControl,
) -> TestResult<Result<baozi_import::ImportReport, baozi_import::ImportFailure>> {
    if replace_invalid_utf8 {
        let options = ObjImportOptions::default()
            .with_text_decoding_mode(ObjTextDecodingMode::ReplaceInvalidUtf8);
        return import_assets_result_with_text_policy_and_control(
            "cross-boundary-cancel.obj",
            [("cross-boundary-cancel.obj", document)],
            limits,
            false,
            Some(options),
            ConformancePolicy::AllowDeclaredRecovery,
            true,
            control,
        );
    }
    import_assets_result_with_control(
        "cross-boundary-cancel.obj",
        [("cross-boundary-cancel.obj", document)],
        limits,
        false,
        control,
    )
}

fn reverse_material_library(material_count: usize) -> String {
    let mut library = String::new();
    for material in (0..material_count).rev() {
        library.push_str(&format!("newmtl material-{material:04}\n"));
    }
    library
}

fn corner_projection_document(position_count: usize) -> String {
    let mut document = String::new();
    for position in 0..position_count {
        document.push_str(&format!("v {position} 0 0\n"));
    }
    for texcoord in 0..position_count {
        document.push_str(&format!("vt {texcoord} 0\n"));
    }
    document.push_str("vn 0 0 1\nf");
    for reference in (1..=position_count).rev() {
        document.push_str(&format!(" {reference}/{reference}/1"));
    }
    document.push('\n');
    document
}

fn segmented_corner_projection_document(source_count: usize, segment_count: usize) -> String {
    assert!(source_count >= 3);
    let mut document = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for source in 0..source_count {
        document.push_str(&format!("vt {source} 0\n"));
        document.push_str(&format!("vn 0 0 {}\n", source + 1));
    }
    for segment in 0..segment_count {
        document.push_str(&format!("o segment-{segment}\n"));
        document.push_str("f 1/1/1 2/2/2 3/3/3\n");
    }
    document
}

fn sparse_corner_projection_document(source_count: usize, projected: bool) -> String {
    assert!(source_count >= 3);
    let mut document = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for source in 0..source_count {
        document.push_str(&format!("vt {source} 0\n"));
        document.push_str(&format!("vn 0 0 {}\n", source + 1));
    }
    if projected {
        document.push_str("f 1/1/1 2/2/2 3/3/3\n");
    } else {
        document.push_str("f 1 2 3\n");
    }
    document
}

fn smoothing_backfill_document(prior_face_count: usize) -> String {
    let mut document = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for _ in 0..prior_face_count {
        document.push_str("f 1 2 3\n");
    }
    document.push_str("s 7\nf 1 3 2\n");
    document
}

fn assert_scope_limit(failure: &baozi_import::ImportFailure, resource: &'static str, limit: u64) {
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::ResourceLimit {
                    resource: actual,
                    limit: actual_limit,
                } if *actual == resource && *actual_limit == limit
            )
    ));
}

fn assert_ledger_limit(failure: &baozi_import::ImportFailure, dimension: ImportDimension) {
    match failure.cause() {
        ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Ledger(_)) => {}
        ImportCause::OperationTerminal(terminal) => {
            assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
            assert_eq!(
                failure.ledger().terminal_cause(),
                ImportTerminalCause::Failure(*terminal)
            );
        }
        cause => panic!("expected ledger failure, got {cause:?}"),
    }
    let snapshot = failure
        .ledger()
        .dimension(dimension)
        .expect("tested import dimension is configured");
    assert!(snapshot.attempted() > snapshot.consumed());
}

fn assert_attribute_stream_boundaries(
    source: &str,
    bytes: &[u8],
    expected_streams: usize,
) -> TestResult<()> {
    let one_short = expected_streams
        .checked_sub(1)
        .expect("every canonical mesh retains a position stream");
    let expected_work = u64::try_from(expected_streams)
        .expect("test attribute stream count must fit the ledger amount type");
    let one_short_work = u64::try_from(one_short)
        .expect("test attribute stream limit must fit the ledger amount type");

    let mut exact = ResourceLimits::default();
    exact.max_vertex_attribute_streams_per_mesh = expected_streams;
    exact.max_total_vertex_attribute_streams = expected_streams;
    let report = expected_success(import_bytes_result(source, bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    assert_eq!(scene_snapshot(&report)?.attribute_count(), expected_streams);
    let streams = report
        .ledger()
        .dimension(ImportDimension::AttributeStreams)
        .expect("attribute stream evidence remains queryable");
    assert_eq!(streams.attempted(), expected_work);
    assert_eq!(streams.consumed(), 0);

    let mut per_mesh_excess = ResourceLimits::default();
    per_mesh_excess.max_vertex_attribute_streams_per_mesh = one_short;
    per_mesh_excess.max_total_vertex_attribute_streams = expected_streams;
    let failure = expected_failure(import_bytes_result(source, bytes, per_mesh_excess)?);
    assert_scope_limit(
        &failure,
        "max_vertex_attribute_streams_per_mesh",
        one_short_work,
    );

    let mut total_excess = ResourceLimits::default();
    total_excess.max_vertex_attribute_streams_per_mesh = expected_streams;
    total_excess.max_total_vertex_attribute_streams = one_short;
    let failure = expected_failure(import_bytes_result(source, bytes, total_excess)?);
    assert_ledger_limit(&failure, ImportDimension::AttributeStreams);
    Ok(())
}

fn assert_live_limit(failure: &baozi_import::ImportFailure, limit: u64) {
    match failure.cause() {
        ImportCause::Scope(abort) => match abort.cause() {
            ScopeAbortCause::Ledger(cause) => {
                assert!(cause.to_string().ends_with(&format!("above limit {limit}")));
            }
            cause => panic!("expected ledger failure, got {cause:?}"),
        },
        ImportCause::OperationTerminal(terminal) => {
            assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
            assert_eq!(
                failure.ledger().terminal_cause(),
                ImportTerminalCause::Failure(*terminal)
            );
            assert!(failure.ledger().peak_live_bytes() <= limit);
        }
        cause => panic!("expected ledger failure, got {cause:?}"),
    }
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn primary_utf8_and_line_scans_poll_within_fixed_byte_chunks() -> TestResult<()> {
    let mut document = String::from("#");
    document.push_str(&"x".repeat(SCAN_CHUNK_BYTES - 2));
    document.push('\u{e9}');
    document.push_str(&"x".repeat(SCAN_CHUNK_BYTES * 8 - document.len()));
    assert_eq!(document.len(), SCAN_CHUNK_BYTES * 8);
    let line_bytes = document.len();
    let expected_scan_polls =
        document.len().div_ceil(SCAN_CHUNK_BYTES) + line_bytes.div_ceil(SCAN_CHUNK_BYTES);
    let expected_decode_work = document
        .len()
        .checked_add(line_bytes)
        .expect("small fixture scan work fits usize") as u64;
    let mut limits = ResourceLimits::default();
    limits.max_records = 0;
    let (control, polls) = controlled_import(None);

    let failure = expected_failure(import_assets_result_with_control(
        "long-comment.obj",
        [("long-comment.obj", document.as_bytes())],
        limits,
        false,
        control,
    )?);

    assert_ledger_limit(&failure, ImportDimension::Records);
    assert_eq!(
        work_attempted(&failure, ImportDimension::DecodeWork),
        expected_decode_work
    );
    assert!(
        polls.load(Ordering::SeqCst) >= expected_scan_polls,
        "UTF-8 and line scanning must poll at least once per {SCAN_CHUNK_BYTES}-byte chunk"
    );
    Ok(())
}

#[test]
fn primary_ascii_decode_adds_only_chunk_bounded_polls() -> TestResult<()> {
    let short_document = String::from("#");
    let mut long_document = String::from("#");
    long_document.push_str(&"x".repeat(SCAN_CHUNK_BYTES * 8 - 1));
    let extra_chunks = long_document.len().div_ceil(SCAN_CHUNK_BYTES)
        - short_document.len().div_ceil(SCAN_CHUNK_BYTES);
    let mut limits = ResourceLimits::default();
    limits.max_records = 0;

    let (short_control, short_polls) = controlled_import(None);
    let short_failure = expected_failure(import_assets_result_with_control(
        "short-ascii.obj",
        [("short-ascii.obj", short_document.as_bytes())],
        limits.clone(),
        false,
        short_control,
    )?);
    let (long_control, long_polls) = controlled_import(None);
    let long_failure = expected_failure(import_assets_result_with_control(
        "long-ascii.obj",
        [("long-ascii.obj", long_document.as_bytes())],
        limits.clone(),
        false,
        long_control,
    )?);

    assert_ledger_limit(&short_failure, ImportDimension::Records);
    assert_ledger_limit(&long_failure, ImportDimension::Records);
    let short_poll_count = short_polls.load(Ordering::SeqCst);
    let actual_extra_polls = long_polls.load(Ordering::SeqCst) - short_poll_count;
    assert!(
        actual_extra_polls >= extra_chunks * 2,
        "long ASCII decode added {actual_extra_polls} polls, expected at least {} chunk-boundary polls",
        extra_chunks * 2
    );
    // Planning, decoding and line indexing each admit bounded chunks. Keep a linear ceiling
    // without fixing the host's internal service-entry poll count.
    assert!(
        actual_extra_polls <= extra_chunks * 8 + 4,
        "long ASCII decode added {actual_extra_polls} polls for {extra_chunks} extra chunks"
    );

    let (cancel_control, _) = controlled_import(Some(short_poll_count + 1));
    let cancelled = expected_failure(import_assets_result_with_control(
        "cancelled-long-ascii.obj",
        [("cancelled-long-ascii.obj", long_document.as_bytes())],
        limits,
        false,
        cancel_control,
    )?);
    assert_cancelled(&cancelled);
    Ok(())
}

#[test]
fn decode_admits_bounded_raw_ranges_before_records_cross_the_four_kib_frontier() -> TestResult<()> {
    let mut prefix = String::from("#\u{e9}\u{1f642}");
    prefix.push_str(&"#".repeat(SCAN_CHUNK_BYTES - 1 - prefix.len()));
    assert_eq!(prefix.len(), SCAN_CHUNK_BYTES - 1);
    assert!(prefix.chars().count() < prefix.len());
    let mut utf8 = prefix.as_bytes().to_vec();
    utf8.extend_from_slice("\u{1f642}".as_bytes());
    let mut crlf = prefix.as_bytes().to_vec();
    crlf.extend_from_slice(b"\r\n");
    let mut replacement = prefix.as_bytes().to_vec();
    replacement.extend_from_slice(&[0xe2, 0x82, b'A']);

    for (label, document, replace_invalid_utf8) in [
        ("utf8", utf8, false),
        ("crlf", crlf, false),
        ("replacement", replacement, true),
    ] {
        let mut limits = ResourceLimits::default();
        limits.max_records = 0;
        let (calibration_control, calibration_polls) = controlled_import(None);
        let calibration = expected_failure(import_atomic_frontier_document(
            document.as_slice(),
            limits.clone(),
            replace_invalid_utf8,
            calibration_control,
        )?);
        assert_ledger_limit(&calibration, ImportDimension::Records);
        let raw_bytes = u64::try_from(document.len())?;
        let decode = calibration
            .ledger()
            .dimension(ImportDimension::DecodeWork)
            .unwrap();
        assert_eq!(decode.attempted(), raw_bytes * 2, "{label}");
        assert_eq!(decode.consumed(), 0, "{label}");
        let total_polls = calibration_polls.load(Ordering::SeqCst);
        assert!(total_polls > 0);

        for (pass, previous_work) in [("planning", 0), ("build", raw_bytes)] {
            for (checkpoint, expected_prefix) in [
                ("frontier", previous_work + SCAN_CHUNK_BYTES as u64),
                ("final", previous_work + raw_bytes),
            ] {
                // Calibration can include polls after the Records failure is latched. Those
                // are search sentinels; the selected work boundary must still cancel.
                let (_, failure) = first_cancelled_dimension_prefix_at_least(
                    total_polls,
                    ImportDimension::DecodeWork,
                    expected_prefix,
                    |cancel_on| {
                        let (control, _) = controlled_import(Some(cancel_on));
                        Ok(expected_failure(import_atomic_frontier_document(
                            document.as_slice(),
                            limits.clone(),
                            replace_invalid_utf8,
                            control,
                        )?))
                    },
                )?;

                assert_cancelled(&failure);
                let decode = failure
                    .ledger()
                    .dimension(ImportDimension::DecodeWork)
                    .unwrap();
                assert_eq!(decode.attempted(), expected_prefix);
                assert_eq!(
                    decode.consumed(),
                    0,
                    "{label} {pass} {checkpoint} must retain the admitted raw-byte range"
                );
                for dimension in [ImportDimension::Records, ImportDimension::Tokens] {
                    let snapshot = failure.ledger().dimension(dimension).unwrap();
                    assert_eq!(snapshot.attempted(), 0, "{label} {pass} {checkpoint}");
                    assert_eq!(snapshot.consumed(), 0, "{label} {pass} {checkpoint}");
                }
                assert_eq!(failure.ledger().current_live_bytes(), 0);
                assert_eq!(failure.ledger().active_reservations(), 0);
                assert_eq!(failure.ledger().committed_scene_publications(), 0);
            }
        }
    }
    Ok(())
}

#[test]
fn chunked_utf8_validation_reports_the_global_byte_offset() -> TestResult<()> {
    let invalid_offset = SCAN_CHUNK_BYTES + 17;
    let mut document = vec![b'#'; invalid_offset + 1];
    document[invalid_offset] = u8::MAX;

    let failure = expected_failure(import_bytes_result(
        "chunked-invalid-utf8.obj",
        &document,
        ResourceLimits::default(),
    )?);

    assert_eq!(format_byte_offset(&failure), Some(invalid_offset as u64));
    Ok(())
}

#[test]
fn mtl_utf8_and_line_scans_charge_each_fixed_byte_chunk() -> TestResult<()> {
    let obj = b"mtllib materials.mtl\nusemtl material-0000\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let short_mtl = String::from("#");
    let mut long_mtl = String::from("#");
    long_mtl.push_str(&"x".repeat(SCAN_CHUNK_BYTES - 2));
    long_mtl.push('\u{e9}');
    long_mtl.push_str(&"x".repeat(SCAN_CHUNK_BYTES * 8 - long_mtl.len()));
    let mut limits = ResourceLimits::default();
    limits.max_records = 6;

    let (short_control, short_polls) = controlled_import(None);
    let short_failure = expected_failure(import_assets_result_with_control(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("materials.mtl", short_mtl.as_bytes()),
        ],
        limits.clone(),
        true,
        short_control,
    )?);
    let (long_control, long_polls) = controlled_import(None);
    let long_failure = expected_failure(import_assets_result_with_control(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("materials.mtl", long_mtl.as_bytes()),
        ],
        limits,
        true,
        long_control,
    )?);

    assert_ledger_limit(&short_failure, ImportDimension::Records);
    assert_ledger_limit(&long_failure, ImportDimension::Records);
    let extra_bytes = long_mtl.len() - short_mtl.len();
    assert_eq!(
        work_attempted(&long_failure, ImportDimension::DecodeWork)
            - work_attempted(&short_failure, ImportDimension::DecodeWork),
        (extra_bytes * 2) as u64
    );
    let extra_scan_chunks =
        long_mtl.len().div_ceil(SCAN_CHUNK_BYTES) - short_mtl.len().div_ceil(SCAN_CHUNK_BYTES);
    assert!(
        long_polls.load(Ordering::SeqCst) - short_polls.load(Ordering::SeqCst)
            >= extra_scan_chunks * 2
    );
    Ok(())
}

#[test]
fn reused_obj_scan_keeps_later_comment_chunk_admission_and_cancellation_prefixes() -> TestResult<()>
{
    let document = format!(
        "{}o held\nv 0 0 0\n{}#{}\ng skipped",
        " ".repeat(8_192),
        " ".repeat(4_096),
        "x".repeat(4_096),
    );
    assert_eq!(document.len(), 16_410);
    // Planning/building consume 32_820 bytes; the first two record scans and their token
    // bytes add 8_214. The comment's second chunk must be admitted before seeing '#'.
    let mut limited = ResourceLimits::default();
    limited.max_decode_work = 49_225;
    let rejected = expected_failure(import_bytes_result(
        "reused-comment.obj",
        document.as_bytes(),
        limited,
    )?);
    assert_ledger_limit(&rejected, ImportDimension::DecodeWork);
    let decode = rejected
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .unwrap();
    assert_eq!(decode.attempted(), 49_226);
    assert_eq!(decode.consumed(), 0);

    let mut limits = ResourceLimits::default();
    limits.max_records = 3;
    let (control, polls) = controlled_import(None);
    let calibration = expected_failure(import_assets_result_with_control(
        "reused-comment.obj",
        [("reused-comment.obj", document.as_bytes())],
        limits.clone(),
        false,
        control,
    )?);
    assert_ledger_limit(&calibration, ImportDimension::Records);
    let decode = calibration
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .unwrap();
    assert_eq!(decode.attempted(), 49_226);
    assert_eq!(decode.consumed(), 0);
    let total_polls = polls.load(Ordering::SeqCst);
    let (boundary_poll, cancelled) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::DecodeWork,
        45_130,
        |cancel_on| {
            let (control, polls) = controlled_import(Some(cancel_on));
            let failure = expected_failure(import_assets_result_with_control(
                "reused-comment.obj",
                [("reused-comment.obj", document.as_bytes())],
                limits.clone(),
                false,
                control,
            )?);
            if matches!(
                failure.ledger().terminal_cause(),
                ImportTerminalCause::Failure(terminal)
                    if terminal.class() == ImportTerminalFailureClass::Ledger
            ) {
                // A late probe can hit the Records hard limit before cancellation is
                // observed. Its primary ledger cause survives supplemental control.
                assert_ledger_limit(&failure, ImportDimension::Records);
                let records = failure
                    .ledger()
                    .dimension(ImportDimension::Records)
                    .unwrap();
                assert_eq!(records.attempted(), 4);
                assert_eq!(records.consumed(), 0);
                let decode = failure
                    .ledger()
                    .dimension(ImportDimension::DecodeWork)
                    .unwrap();
                assert_eq!(decode.attempted(), 49_226);
                assert_eq!(decode.consumed(), 0);
                assert!(matches!(
                    failure.terminal_control_cause(),
                    None | Some(ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal,
                    })
                ));
            } else {
                assert_cancelled(&failure);
                assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
            }
            Ok(failure)
        },
    )?;
    assert_cancelled(&cancelled);
    assert!(boundary_poll < total_polls);
    let decode = cancelled
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .unwrap();
    assert_eq!(decode.attempted(), 45_130);
    assert_eq!(decode.consumed(), 0);
    assert_eq!(
        cancelled
            .ledger()
            .dimension(ImportDimension::Records)
            .unwrap()
            .attempted(),
        3
    );
    for failure in [&rejected, &calibration, &cancelled] {
        assert_eq!(
            work_attempted(failure, ImportDimension::Records),
            if std::ptr::eq(failure, &calibration) {
                4
            } else {
                3
            }
        );
        let tokens = failure.ledger().dimension(ImportDimension::Tokens).unwrap();
        assert_eq!(tokens.attempted(), 6);
        assert_eq!(tokens.consumed(), 0);
        assert_eq!(work_attempted(failure, ImportDimension::Vertices), 1);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
    }
    Ok(())
}

#[test]
fn reused_obj_scan_finishes_later_record_chunks_before_token_rejection() -> TestResult<()> {
    let padding = " ".repeat(8_192);
    let document = format!("{padding}o held\nv 0 0 0\n{padding}v 1 0 0\nv 0 1 0\nf 1 2 3");
    assert_eq!(document.len(), 16_422);
    let mut limits = ResourceLimits::default();
    limits.max_tokens = 7;
    let failure = expected_failure(import_bytes_result(
        "reused-token.obj",
        document.as_bytes(),
        limits,
    )?);
    assert_ledger_limit(&failure, ImportDimension::Tokens);
    // Text scanning reaches the third record, but its whole token batch is rejected before
    // token storage or vertex processing. Attempted parser work does not claim completion.
    for (dimension, attempted) in [
        (ImportDimension::DecodeWork, 49_257),
        (ImportDimension::Tokens, 10),
        (ImportDimension::Records, 3),
        (ImportDimension::Vertices, 1),
    ] {
        let snapshot = failure.ledger().dimension(dimension).unwrap();
        assert_eq!(snapshot.attempted(), attempted, "{dimension:?}");
        assert_eq!(snapshot.consumed(), 0, "{dimension:?}");
    }
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    Ok(())
}

#[test]
fn reused_mtl_scan_preserves_later_token_rejection_prefix_and_releases_storage() -> TestResult<()> {
    let obj = b"mtllib palette.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mtl = format!("newmtl {}\nKd 0.25 0.5 1\nnewmtl b", "a".repeat(4_100));
    assert_eq!(mtl.len(), 4_130);
    let mut limits = ResourceLimits::default();
    limits.max_tokens = 25;
    let failure = expected_failure(import_assets_result(
        "reused-mtl.obj",
        [
            ("reused-mtl.obj", obj.as_slice()),
            ("palette.mtl", mtl.as_bytes()),
        ],
        limits,
        false,
    )?);
    assert_ledger_limit(&failure, ImportDimension::Tokens);
    // OBJ text/scans/tokens consume 181 bytes of DecodeWork. MTL adds 8_260 from
    // text passes, 4_128 from line scans and 4_122 from the first seven MTL tokens.
    for (dimension, attempted, _consumed) in [
        (ImportDimension::DecodeWork, 16_691, 16_691),
        (ImportDimension::Tokens, 26, 25),
        (ImportDimension::Records, 8, 8),
        (ImportDimension::Vertices, 3, 3),
        (ImportDimension::Faces, 1, 1),
    ] {
        let snapshot = failure.ledger().dimension(dimension).unwrap();
        assert_eq!(snapshot.attempted(), attempted, "{dimension:?}");
        assert_eq!(snapshot.consumed(), 0, "{dimension:?}");
    }
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    Ok(())
}

#[test]
fn mtl_rejects_later_token_bytes_before_numeric_interpretation() -> TestResult<()> {
    let obj = b"mtllib first.mtl palette.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let first_mtl = b"newmtl blue\nKd 0 0 1\n";
    let mtl = "newmtl red\n# \u{1f642}\n\u{2003}Kd nope 1234567890123 0\n";
    let mut limits = ResourceLimits::default();
    limits.max_token_bytes = 12;
    let failure = expected_failure(import_assets_result(
        "reused-mtl-bytes.obj",
        [
            ("reused-mtl-bytes.obj", obj.as_slice()),
            ("first.mtl", first_mtl.as_slice()),
            ("palette.mtl", mtl.as_bytes()),
        ],
        limits,
        false,
    )?);

    assert_scope_limit(&failure, "token-bytes", 12);
    // Token admission rejects the oversized token before numeric interpretation. The earlier
    // invalid number must not emit a warning or skip this byte limit.
    assert!(failure.diagnostics().is_empty());
    for (dimension, attempted, _consumed) in [
        (ImportDimension::DecodeWork, 443, 443),
        (ImportDimension::Tokens, 29, 29),
        (ImportDimension::Records, 10, 10),
        (ImportDimension::Vertices, 3, 3),
        (ImportDimension::Faces, 1, 1),
    ] {
        let snapshot = failure.ledger().dimension(dimension).unwrap();
        assert_eq!(snapshot.attempted(), attempted, "{dimension:?}");
        assert_eq!(snapshot.consumed(), 0, "{dimension:?}");
    }
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    Ok(())
}

#[test]
fn document_token_scratch_preserves_later_recovery_and_exact_live_limits() -> TestResult<()> {
    let material_obj = "mtllib palette.mtl\nusemtl recovered\u{fffd}\n\
v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    for material_document in [false, true] {
        let mut document = format!("unknown {}# ignored ", "x ".repeat(256)).into_bytes();
        document.extend_from_slice(b"\x80\n\n# ignored \x80\n");
        document.extend_from_slice(if material_document {
            b"newmtl recovered"
        } else {
            b"o recovered"
        });
        let semantic_offset = u64::try_from(document.len())?;
        document.push(0xff);
        document.extend_from_slice(if material_document {
            b"\nKd 0.25 0.5 1\n"
        } else {
            b"\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"
        });
        let (obj, mtl, recovery_source) = if material_document {
            (material_obj.as_bytes(), document.as_slice(), "palette.mtl")
        } else {
            (document.as_slice(), &[][..], "token-scratch.obj")
        };
        let run = |limits| {
            import_assets_result_with_text_policy_and_control(
                "token-scratch.obj",
                [("token-scratch.obj", obj), ("palette.mtl", mtl)],
                limits,
                false,
                Some(
                    ObjImportOptions::default()
                        .with_text_decoding_mode(ObjTextDecodingMode::ReplaceInvalidUtf8),
                ),
                ConformancePolicy::AllowDeclaredRecovery,
                true,
                ImportOperationControl::default(),
            )
        };
        let baseline = expected_success(run(ResourceLimits::default())?);
        let exact_peak = baseline.ledger().peak_live_bytes();
        assert!(exact_peak > 0);
        let mut exact = ResourceLimits::default();
        exact.max_live_bytes = exact_peak;
        let exact_report = expected_success(run(exact)?);
        assert_eq!(exact_report.ledger().peak_live_bytes(), exact_peak);
        let expected_codes = [
            if material_document {
                "obj.mtl_unknown_statement"
            } else {
                "obj.unknown_statement"
            },
            "obj.invalid_utf8_replaced",
        ];

        for report in [&baseline, &exact_report] {
            assert_eq!(report.loss_evidence().len(), 1);
            let range = report.loss_evidence()[0].raw_range().unwrap();
            assert_eq!(
                (range.start(), range.end()),
                (semantic_offset, semantic_offset + 1)
            );
            assert_eq!(report.diagnostics().len(), 2);
            assert!(
                report
                    .diagnostics()
                    .iter()
                    .map(|diagnostic| diagnostic.code().as_str())
                    .eq(expected_codes)
            );
            assert!(
                report
                    .diagnostics()
                    .iter()
                    .all(|diagnostic| diagnostic.source().as_str() == recovery_source)
            );
            let diagnostic = &report.diagnostics()[1];
            assert_eq!(diagnostic.byte_range(), Some(range));
            let scene = report.scene();
            assert_eq!(scene.mesh_count(), 1);
            let mesh = scene.meshes().next().unwrap();
            if material_document {
                let material = mesh
                    .primitives()
                    .next()
                    .unwrap()
                    .authored_material()
                    .unwrap();
                assert_eq!(material.name(), Some("recovered\u{fffd}"));
            } else {
                assert_eq!(mesh.name(), Some("recovered\u{fffd}"));
            }
            assert_eq!(report.ledger().current_live_bytes(), 0);
            assert_eq!(report.ledger().active_reservations(), 0);
        }

        let mut excess = ResourceLimits::default();
        excess.max_live_bytes = exact_peak - 1;
        let failure = expected_failure(run(excess)?);
        assert_live_limit(&failure, exact_peak - 1);
        assert_eq!(failure.ledger().active_reservations(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);

        let token_count = baseline
            .ledger()
            .dimension(ImportDimension::Tokens)
            .unwrap()
            .attempted();
        let expected_tokens = if material_document { 283 } else { 275 };
        assert_eq!(token_count, expected_tokens);
        let mut token_limit = ResourceLimits::default();
        token_limit.max_tokens = token_count - 1;
        let failure = expected_failure(run(token_limit)?);
        assert_ledger_limit(&failure, ImportDimension::Tokens);
        for (dimension, attempted, _consumed) in [
            (
                ImportDimension::Tokens,
                expected_tokens,
                expected_tokens - 1,
            ),
            (
                ImportDimension::Records,
                if material_document { 11 } else { 8 },
                if material_document { 11 } else { 8 },
            ),
            (ImportDimension::Vertices, 3, 3),
            (
                ImportDimension::Faces,
                u64::from(material_document),
                u64::from(material_document),
            ),
        ] {
            let snapshot = failure.ledger().dimension(dimension).unwrap();
            assert_eq!(snapshot.attempted(), attempted, "{dimension:?}");
            assert_eq!(snapshot.consumed(), 0, "{dimension:?}");
        }
        assert_eq!(failure.loss_evidence().len(), 1);
        let range = failure.loss_evidence()[0].raw_range().unwrap();
        assert_eq!(
            (range.start(), range.end()),
            (semantic_offset, semantic_offset + 1)
        );
        assert!(
            failure
                .diagnostics()
                .iter()
                .map(|diagnostic| diagnostic.code().as_str())
                .eq(expected_codes)
        );
        assert!(
            failure
                .diagnostics()
                .iter()
                .all(|diagnostic| diagnostic.source().as_str() == recovery_source)
        );
        assert_eq!(failure.diagnostics()[1].byte_range(), Some(range));
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
    }
    Ok(())
}

#[test]
fn repeated_texture_replacement_does_not_accumulate_live_reservations() -> TestResult<()> {
    const REPLACEMENTS: usize = 64;
    const MAP_LINE: &str = "map_Kd textures/diffuse.png\n";
    const TEXTURE_BYTES: &[u8] = b"snapshotted-diffuse-texture";
    let obj = b"mtllib materials.mtl\nusemtl material\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mut repeated = String::from("newmtl material\n");
    repeated.push_str(&MAP_LINE.repeat(REPLACEMENTS));
    let mut padded = String::from("newmtl material\n");
    padded.push_str(&MAP_LINE.repeat(2));
    let padding_bytes = repeated
        .len()
        .checked_sub(padded.len())
        .expect("repeated fixture is longer than its control");
    padded.push('#');
    padded.push_str(&"x".repeat(padding_bytes - 2));
    padded.push('\n');
    assert_eq!(repeated.len(), padded.len());

    let repeated = expected_success(import_assets_result(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("materials.mtl", repeated.as_bytes()),
            ("textures/diffuse.png", TEXTURE_BYTES),
        ],
        ResourceLimits::default(),
        true,
    )?);
    let padded = expected_success(import_assets_result(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("materials.mtl", padded.as_bytes()),
            ("textures/diffuse.png", TEXTURE_BYTES),
        ],
        ResourceLimits::default(),
        true,
    )?);

    assert_eq!(
        repeated.ledger().peak_live_bytes(),
        padded.ledger().peak_live_bytes()
    );
    for report in [&repeated, &padded] {
        let snapshot = scene_snapshot(report)?;
        assert_eq!(snapshot.image_count(), 1);
        assert_eq!(snapshot.sampler_count(), 1);
        assert_eq!(snapshot.texture_count(), 1);
        assert_eq!(snapshot.material_binding_count(), 1);
    }
    Ok(())
}

#[test]
fn owned_string_chunks_obey_admission_and_cancellation_before_the_next_record() -> TestResult<()> {
    let mut long_name = "x".repeat(SCAN_CHUNK_BYTES - 1);
    long_name.push('\u{1f642}');
    long_name.push_str(&"x".repeat(SCAN_CHUNK_BYTES * 8 - long_name.len()));
    assert!(!long_name.is_char_boundary(SCAN_CHUNK_BYTES));

    for name in ["x", long_name.as_str()] {
        let document = format!("o {name}\nv 0 0 0\n");
        let name_bytes = u64::try_from(name.len())?;
        let mut limits = ResourceLimits::default();
        limits.max_records = 1;
        limits.max_string_bytes = name.len();
        limits.max_canonical_string_bytes = name.len();
        let (control, polls) = controlled_import(None);
        let calibration = expected_failure(import_assets_result_with_control(
            "name.obj",
            [("name.obj", document.as_bytes())],
            limits.clone(),
            false,
            control,
        )?);
        assert_ledger_limit(&calibration, ImportDimension::Records);
        let (last_chunk_poll, cancelled) = first_cancelled_dimension_prefix_at_least(
            polls.load(Ordering::SeqCst),
            ImportDimension::CanonicalStringBytes,
            name_bytes,
            |cancel_on| {
                let (control, _) = controlled_import(Some(cancel_on));
                Ok(expected_failure(import_assets_result_with_control(
                    "name.obj",
                    [("name.obj", document.as_bytes())],
                    limits.clone(),
                    false,
                    control,
                )?))
            },
        )?;
        assert_cancelled(&cancelled);
        assert!(last_chunk_poll > 1);
        let (control, _) = controlled_import(Some(last_chunk_poll - 1));
        let before_admission = expected_failure(import_assets_result_with_control(
            "name.obj",
            [("name.obj", document.as_bytes())],
            limits.clone(),
            false,
            control,
        )?);
        assert_cancelled(&before_admission);
        let previous = work_attempted(&before_admission, ImportDimension::CanonicalStringBytes);
        assert!(previous < name_bytes);
        assert!(name_bytes - previous <= SCAN_CHUNK_BYTES as u64);

        limits.max_canonical_string_bytes -= 1;
        let rejected = expected_failure(import_bytes_result(
            "name.obj",
            document.as_bytes(),
            limits,
        )?);
        assert_ledger_limit(&rejected, ImportDimension::CanonicalStringBytes);
        assert_eq!(
            work_attempted(&rejected, ImportDimension::CanonicalStringBytes),
            name_bytes
        );
        for failure in [&calibration, &cancelled, &before_admission, &rejected] {
            assert_eq!(work_attempted(failure, ImportDimension::Vertices), 0);
            assert_eq!(
                work_attempted(failure, ImportDimension::Records),
                if std::ptr::eq(failure, &calibration) {
                    2
                } else {
                    1
                }
            );
            assert_eq!(failure.ledger().current_live_bytes(), 0);
            assert_eq!(failure.ledger().active_reservations(), 0);
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
        }
    }
    Ok(())
}

#[test]
fn material_sort_cancellation_is_bounded_by_comparison_chunks() -> TestResult<()> {
    const MATERIAL_COUNT: usize = 512;
    let obj = b"mtllib materials.mtl\nusemtl material-0000\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mtl = reverse_material_library(MATERIAL_COUNT);
    let assets = || {
        [
            ("model.obj", obj.as_slice()),
            ("materials.mtl", mtl.as_bytes()),
        ]
    };

    let (calibration_control, calibration_polls) = controlled_import(None);
    let _report = expected_success(import_assets_result_with_control(
        "model.obj",
        assets(),
        ResourceLimits::default(),
        true,
        calibration_control,
    )?);
    let total_polls = calibration_polls.load(Ordering::SeqCst);
    assert!(total_polls > 0);

    let mut run_cancelled = |cancel_on| -> TestResult<baozi_import::ImportFailure> {
        let (control, polls) = controlled_import(Some(cancel_on));
        let failure = expected_failure(import_assets_result_with_control(
            "model.obj",
            assets(),
            ResourceLimits::default(),
            true,
            control,
        )?);
        assert_cancelled(&failure);
        assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
        Ok(failure)
    };
    let parsed_tokens = (std::str::from_utf8(obj)?.split_ascii_whitespace().count()
        + mtl.split_ascii_whitespace().count()) as u64;
    // All source tokens precede material sorting. This prefix includes acquisition and hashing
    // without assuming their WorkUnits amount or their cancellation checkpoint count.
    let (parsed_poll, parsed) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::Tokens,
        parsed_tokens,
        &mut run_cancelled,
    )?;
    assert_eq!(
        work_attempted(&parsed, ImportDimension::Tokens),
        parsed_tokens
    );
    let work_before_sort = work_attempted(&parsed, ImportDimension::WorkUnits);
    assert_eq!(
        parsed
            .ledger()
            .dimension(ImportDimension::WorkUnits)
            .unwrap()
            .attempted(),
        work_before_sort,
        "the source-token prefix must precede comparison work admission"
    );

    let (comparison_poll, failure) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::WorkUnits,
        work_before_sort + SORT_COMPARISON_CHUNK,
        &mut run_cancelled,
    )?;
    assert!(comparison_poll > parsed_poll);
    let work = failure
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .unwrap();
    let admitted = work.attempted() - work_before_sort;
    assert!((SORT_COMPARISON_CHUNK..2 * SORT_COMPARISON_CHUNK).contains(&admitted));
    assert!(work.attempted() >= work.consumed());
    assert_eq!(
        work_attempted(&failure, ImportDimension::Tokens),
        parsed_tokens
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);

    // Service entry can poll more than once without admitting work. Find the next admitted
    // comparison boundary rather than depending on the host's internal poll count.
    let (next_poll, next) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::WorkUnits,
        work_before_sort + admitted + 1,
        &mut run_cancelled,
    )?;
    assert!(next_poll > comparison_poll);
    let work = next.ledger().dimension(ImportDimension::WorkUnits).unwrap();
    let next_admitted = work.attempted() - work_before_sort;
    assert!(next_admitted > admitted);
    assert!(next_admitted - admitted <= SORT_COMPARISON_CHUNK);
    assert!(work.attempted() >= work.consumed());
    assert_eq!(next.ledger().current_live_bytes(), 0);
    assert_eq!(next.ledger().active_reservations(), 0);
    Ok(())
}

#[test]
fn corner_projection_cancellation_releases_all_import_storage() -> TestResult<()> {
    const POSITION_COUNT: usize = 512;
    let document = corner_projection_document(POSITION_COUNT);

    let (calibration_control, calibration_polls) = controlled_import(None);
    let _report = expected_success(import_assets_result_with_control(
        "corner-projection.obj",
        [("corner-projection.obj", document.as_bytes())],
        ResourceLimits::default(),
        false,
        calibration_control,
    )?);
    let total_polls = calibration_polls.load(Ordering::SeqCst);
    assert!(total_polls > 0);

    let target_vertices = u64::try_from(POSITION_COUNT * 2)
        .expect("test vertex prefix must fit the ledger amount type");
    let (_, failure) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::Vertices,
        target_vertices,
        |cancel_on| {
            let (control, polls) = controlled_import(Some(cancel_on));
            let failure = expected_failure(import_assets_result_with_control(
                "corner-projection.obj",
                [("corner-projection.obj", document.as_bytes())],
                ResourceLimits::default(),
                false,
                control,
            )?);
            assert_cancelled(&failure);
            assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
            Ok(failure)
        },
    )?;

    assert!(work_attempted(&failure, ImportDimension::Vertices) >= target_vertices);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    Ok(())
}

#[test]
fn corner_projection_work_does_not_revalidate_global_sources_per_segment() -> TestResult<()> {
    const SMALL_SOURCE_COUNT: usize = 16;
    const LARGE_SOURCE_COUNT: usize = 64;
    const FEW_SEGMENTS: usize = 4;
    const MANY_SEGMENTS: usize = 32;

    let measure = |source_count, segment_count| -> TestResult<u64> {
        let document = segmented_corner_projection_document(source_count, segment_count);
        let report = expected_success(import_bytes_result(
            "segmented-corner-projection.obj",
            document.as_bytes(),
            ResourceLimits::default(),
        )?);
        Ok(report
            .ledger()
            .dimension(ImportDimension::WorkUnits)
            .expect("work evidence remains queryable")
            .attempted())
    };

    let few_small = measure(SMALL_SOURCE_COUNT, FEW_SEGMENTS)?;
    let few_large = measure(LARGE_SOURCE_COUNT, FEW_SEGMENTS)?;
    let many_small = measure(SMALL_SOURCE_COUNT, MANY_SEGMENTS)?;
    let many_large = measure(LARGE_SOURCE_COUNT, MANY_SEGMENTS)?;
    let few_source_growth = few_large
        .checked_sub(few_small)
        .expect("more source rows must not reduce measured work");
    let many_source_growth = many_large
        .checked_sub(many_small)
        .expect("more source rows must not reduce measured work");

    assert!(
        many_source_growth <= few_source_growth.saturating_add(1),
        "global source growth was revalidated per segment: few={few_source_growth}, many={many_source_growth}"
    );
    Ok(())
}

#[test]
fn corner_projection_scratch_does_not_scale_with_unreferenced_sources() -> TestResult<()> {
    const SMALL_SOURCE_COUNT: usize = 16;
    const LARGE_SOURCE_COUNT: usize = 4_096;
    const ALLOCATOR_TOLERANCE: u64 = 8 * 1024;

    let measure = |source_count, projected| -> TestResult<u64> {
        let document = sparse_corner_projection_document(source_count, projected);
        let report = expected_success(import_bytes_result(
            "sparse-corner-projection.obj",
            document.as_bytes(),
            ResourceLimits::default(),
        )?);
        Ok(report
            .ledger()
            .dimension(ImportDimension::ScratchBytes)
            .expect("scratch evidence remains queryable")
            .peak_live_bytes())
    };

    let small_delta =
        measure(SMALL_SOURCE_COUNT, true)?.saturating_sub(measure(SMALL_SOURCE_COUNT, false)?);
    let large_delta =
        measure(LARGE_SOURCE_COUNT, true)?.saturating_sub(measure(LARGE_SOURCE_COUNT, false)?);

    assert!(
        large_delta <= small_delta.saturating_add(ALLOCATOR_TOLERANCE),
        "unreferenced source rows inflated projection scratch: small={small_delta}, large={large_delta}"
    );
    Ok(())
}

#[test]
fn corner_projection_obeys_the_exact_work_budget() -> TestResult<()> {
    let document = corner_projection_document(128);
    let baseline = expected_success(import_bytes_result(
        "corner-work.obj",
        document.as_bytes(),
        ResourceLimits::default(),
    )?);
    let required = baseline
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .expect("work evidence remains queryable")
        .attempted();
    assert!(required > 0);

    let mut exact = ResourceLimits::default();
    exact.max_work_units = required;
    let report = expected_success(import_bytes_result(
        "corner-work.obj",
        document.as_bytes(),
        exact,
    )?);
    assert_eq!(
        report
            .ledger()
            .dimension(ImportDimension::WorkUnits)
            .expect("work evidence remains queryable")
            .attempted(),
        required
    );

    let mut one_short = ResourceLimits::default();
    one_short.max_work_units = required - 1;
    let failure = expected_failure(import_bytes_result(
        "corner-work.obj",
        document.as_bytes(),
        one_short,
    )?);
    assert_ledger_limit(&failure, ImportDimension::WorkUnits);
    Ok(())
}

#[test]
fn smoothing_backfill_cancellation_is_bounded_by_cell_chunks() -> TestResult<()> {
    const PRIOR_FACE_COUNT: usize = 512;
    const BACKFILL_CHUNK: u64 = 64;
    let document = smoothing_backfill_document(PRIOR_FACE_COUNT);
    let (control, polls) = controlled_import(None);
    let report = expected_success(import_assets_result_with_control(
        "smoothing-backfill.obj",
        [("smoothing-backfill.obj", document.as_bytes())],
        ResourceLimits::default(),
        false,
        control,
    )?);
    let total_polls = polls.load(Ordering::SeqCst);
    let mut run_cancelled = |cancel_on| -> TestResult<baozi_import::ImportFailure> {
        let (control, _) = controlled_import(Some(cancel_on));
        let failure = expected_failure(import_assets_result_with_control(
            "smoothing-backfill.obj",
            [("smoothing-backfill.obj", document.as_bytes())],
            ResourceLimits::default(),
            false,
            control,
        )?);
        assert_cancelled(&failure);
        Ok(failure)
    };
    // Attribute storage is admitted as a whole before allocating the backfill buffer.
    let (_, before_backfill) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::AttributeCells,
        (PRIOR_FACE_COUNT + 1) as u64,
        &mut run_cancelled,
    )?;
    let work_before = work_attempted(&before_backfill, ImportDimension::WorkUnits);
    let (_, failure) = first_cancelled_dimension_prefix_at_least(
        total_polls,
        ImportDimension::WorkUnits,
        work_before + BACKFILL_CHUNK,
        &mut run_cancelled,
    )?;
    assert_eq!(
        work_attempted(&failure, ImportDimension::WorkUnits),
        work_before + BACKFILL_CHUNK
    );
    assert_eq!(
        work_attempted(&failure, ImportDimension::AttributeCells),
        (PRIOR_FACE_COUNT + 1) as u64
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert_eq!(report.scene().mesh_count(), 1);
    Ok(())
}

#[test]
fn primary_asset_byte_limit_is_enforced() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_primary_asset_bytes = 4;
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let failure = expected_failure(import_bytes_result("primary-limit.obj", bytes, limits)?);

    assert_ledger_limit(&failure, ImportDimension::PrimaryBytes);
    Ok(())
}

#[test]
fn line_byte_limit_is_enforced() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = 3;
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let failure = expected_failure(import_bytes_result("line-limit.obj", bytes, limits)?);

    assert_scope_limit(&failure, "line-bytes", 3);
    Ok(())
}

#[test]
fn token_byte_limit_is_enforced() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_token_bytes = 1;
    let bytes = b"v 10 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let failure = expected_failure(import_bytes_result("token-limit.obj", bytes, limits)?);

    assert_scope_limit(&failure, "token-bytes", 1);
    Ok(())
}

#[test]
fn smoothing_numeric_literal_byte_limit_is_enforced() -> TestResult<()> {
    let oversized_group = "1".repeat(129);
    let document = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\ns {oversized_group}\nf 1 2 3\n");

    let failure = expected_failure(import_bytes_result(
        "smoothing-number-limit.obj",
        document.as_bytes(),
        ResourceLimits::default(),
    )?);

    assert_scope_limit(&failure, "obj-number-bytes", 128);
    Ok(())
}

#[test]
fn string_byte_limit_is_enforced_for_obj_names() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_string_bytes = 2;
    let bytes = b"g abc\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let failure = expected_failure(import_bytes_result("string-limit.obj", bytes, limits)?);

    assert_scope_limit(&failure, "string-bytes", 2);
    Ok(())
}

#[test]
fn repeating_the_current_state_name_does_not_raise_live_peak() -> TestResult<()> {
    let repeated = b"o reused\no reused\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let padded = b"o reused\n# reused\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    assert_eq!(repeated.len(), padded.len());

    let repeated = expected_success(import_bytes_result(
        "state-name.obj",
        repeated,
        ResourceLimits::default(),
    )?);
    let padded = expected_success(import_bytes_result(
        "state-name.obj",
        padded,
        ResourceLimits::default(),
    )?);

    assert_eq!(
        repeated.ledger().peak_live_bytes(),
        padded.ledger().peak_live_bytes()
    );
    Ok(())
}

#[test]
fn state_name_allocation_respects_the_exact_live_limit() -> TestResult<()> {
    let document = format!("o {}\n", "x".repeat(4_096));
    let baseline = expected_failure(import_bytes_result(
        "state-live.obj",
        document.as_bytes(),
        ResourceLimits::default(),
    )?);
    let exact_peak = baseline.ledger().peak_live_bytes();
    assert!(exact_peak > document.len() as u64);
    assert_eq!(baseline.ledger().current_live_bytes(), 0);

    let limit = exact_peak - 1;
    let mut limits = ResourceLimits::default();
    limits.max_live_bytes = limit;
    let failure = expected_failure(import_bytes_result(
        "state-live.obj",
        document.as_bytes(),
        limits,
    )?);

    assert_live_limit(&failure, limit);
    Ok(())
}

#[test]
fn generated_vertex_limit_is_aggregate_across_segments() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\no left\nf 1 2 3\no right\nf 1 2 3\n";

    let mut exact = ResourceLimits::default();
    exact.max_vertices = 9;
    let report = expected_success(import_bytes_result("vertices-exact.obj", bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.logical_mesh_count(), 2);
    assert_eq!(snapshot.f32_scalar_count(), 18);

    let mut excess = ResourceLimits::default();
    excess.max_vertices = 8;
    let failure = expected_failure(import_bytes_result("vertices-excess.obj", bytes, excess)?);
    assert_ledger_limit(&failure, ImportDimension::Vertices);
    assert!(failure.diagnostics().is_empty());
    Ok(())
}

#[test]
fn corner_attribute_seams_do_not_consume_tuple_expanded_vertices() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvt 1 1\nvn 0 0 1\nvn 0 0 -1\nf 1/1/1 2/2/1 3/3/1\nf 1/4/2 3/3/2 2/2/2\n";

    let mut exact = ResourceLimits::default();
    exact.max_vertices = 6;
    let report = expected_success(import_bytes_result("corner-seams-exact.obj", bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    let snapshot = scene_snapshot(&report)?;
    assert!(
        snapshot_line_containing(&snapshot, "primitive[0]")
            .contains("vertices=3 corners=6 faces=2")
    );
    let vertices = report
        .ledger()
        .dimension(ImportDimension::Vertices)
        .expect("vertex evidence remains queryable");
    assert_eq!(vertices.attempted(), 6);
    assert_eq!(vertices.consumed(), 0);

    let mut excess = ResourceLimits::default();
    excess.max_vertices = 5;
    let failure = expected_failure(import_bytes_result(
        "corner-seams-excess.obj",
        bytes,
        excess,
    )?);
    assert_ledger_limit(&failure, ImportDimension::Vertices);
    let vertices = failure
        .ledger()
        .dimension(ImportDimension::Vertices)
        .expect("vertex evidence remains queryable");
    assert_eq!(vertices.attempted(), 6);
    assert_eq!(vertices.consumed(), 0);
    assert!(failure.diagnostics().is_empty());
    Ok(())
}

#[test]
fn face_limit_is_enforced() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_faces = 0;
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let failure = expected_failure(import_bytes_result("face-limit.obj", bytes, limits)?);

    assert_ledger_limit(&failure, ImportDimension::Faces);
    Ok(())
}

#[test]
fn topology_cell_limit_is_enforced_before_face_storage() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let mut exact = ResourceLimits::default();
    exact.max_total_topology_cells = 6;
    let report = expected_success(import_bytes_result("topology-exact.obj", bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    assert_eq!(scene_snapshot(&report)?.primitive_index_count(), 3);

    let mut excess = ResourceLimits::default();
    excess.max_total_topology_cells = 5;
    let failure = expected_failure(import_bytes_result("topology-excess.obj", bytes, excess)?);
    assert_ledger_limit(&failure, ImportDimension::TopologyCells);
    Ok(())
}

#[test]
fn topology_cell_limit_includes_polygon_face_counts_at_the_exact_boundary() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3\nf 1 2 3 4\n";

    let mut exact = ResourceLimits::default();
    exact.max_total_topology_cells = 15;
    let report = expected_success(import_bytes_result(
        "polygon-topology-exact.obj",
        bytes,
        exact,
    )?);
    assert!(report.diagnostics().is_empty());
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.primitive_index_count(), 7);
    assert_eq!(snapshot.polygon_boundary_count(), 1);
    assert!(
        snapshot
            .preview()
            .contains("polygon_boundaries(present,total=1)=[4]")
    );

    let mut excess = ResourceLimits::default();
    excess.max_total_topology_cells = 14;
    let failure = expected_failure(import_bytes_result(
        "polygon-topology-excess.obj",
        bytes,
        excess,
    )?);
    assert_ledger_limit(&failure, ImportDimension::TopologyCells);
    Ok(())
}

#[test]
fn corner_attribute_cells_are_charged_at_the_exact_boundary() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 2/2/1 3/3/1\n";

    let mut exact = ResourceLimits::default();
    exact.max_total_vertex_attribute_cells = 16;
    let report = expected_success(import_bytes_result("attribute-exact.obj", bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.attribute_count(), 3);
    assert!(snapshot_line_containing(&snapshot, "semantic=texcoord").contains("elements=6"));
    assert!(snapshot_line_containing(&snapshot, "semantic=normal").contains("elements=6"));
    let cells = report
        .ledger()
        .dimension(ImportDimension::AttributeCells)
        .expect("attribute cell evidence remains queryable");
    assert_eq!(cells.attempted(), 16);
    assert_eq!(cells.consumed(), 0);

    let mut excess = ResourceLimits::default();
    excess.max_total_vertex_attribute_cells = 15;
    let failure = expected_failure(import_bytes_result("attribute-excess.obj", bytes, excess)?);
    assert_ledger_limit(&failure, ImportDimension::AttributeCells);
    Ok(())
}

#[test]
fn corner_attribute_cell_limit_precedes_projection_allocation() -> TestResult<()> {
    const CORNER_COUNT: usize = 80;
    const SOURCE_CELL_COUNT: usize = CORNER_COUNT + 1;
    let document = corner_projection_document(CORNER_COUNT);
    let mut limits = ResourceLimits::default();
    limits.max_total_vertex_attribute_cells = SOURCE_CELL_COUNT;

    let failure = expected_failure(import_bytes_result(
        "corner-cell-admission.obj",
        document.as_bytes(),
        limits,
    )?);

    assert_ledger_limit(&failure, ImportDimension::AttributeCells);
    let cells = failure
        .ledger()
        .dimension(ImportDimension::AttributeCells)
        .expect("attribute cell evidence remains queryable");
    assert_eq!(
        cells.attempted(),
        (SOURCE_CELL_COUNT + CORNER_COUNT * 2) as u64
    );
    assert_eq!(cells.consumed(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    Ok(())
}

#[test]
fn smoothing_attribute_cells_are_charged_at_the_exact_boundary() -> TestResult<()> {
    let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\ns 7\nf 1 3 2\n";

    let mut exact = ResourceLimits::default();
    exact.max_total_vertex_attribute_cells = 2;
    let report = expected_success(import_bytes_result("smoothing-exact.obj", bytes, exact)?);
    assert!(report.diagnostics().is_empty());
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.attribute_count(), 2);
    assert!(
        snapshot_line_containing(&snapshot, "semantic=smoothing_group")
            .contains("values(present,total=2)=[0,7]")
    );

    let mut excess = ResourceLimits::default();
    excess.max_total_vertex_attribute_cells = 1;
    let failure = expected_failure(import_bytes_result("smoothing-excess.obj", bytes, excess)?);
    assert_ledger_limit(&failure, ImportDimension::AttributeCells);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert!(failure.diagnostics().is_empty());
    assert!(failure.loss_evidence().is_empty());
    let canonical_output = failure
        .ledger()
        .dimension(ImportDimension::CanonicalOutputBytes)
        .expect("canonical output evidence remains queryable");
    assert_eq!(canonical_output.current_live_bytes(), 0);
    assert_eq!(canonical_output.committed(), 0);
    assert_eq!(canonical_output.published_outcome_evidence(), 0);
    Ok(())
}

#[test]
fn canonical_attribute_streams_are_charged_for_retained_channels() -> TestResult<()> {
    let cases: [(&str, &[u8], usize); 4] = [
        (
            "position-only.obj",
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            1,
        ),
        (
            "complete-corner-channels.obj",
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n",
            3,
        ),
        (
            "complete-corner-channels-with-smoothing.obj",
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\ns 7\nf 1/1/1 2/2/1 3/3/1\n",
            4,
        ),
        (
            "effective-color-and-source-presence.obj",
            b"v 0 0 0 1 0 0\nv 1 0 0\nv 0 1 0 0 0 1 0.5\nf 1 2 3\n",
            3,
        ),
    ];

    for (source, bytes, expected) in cases {
        assert_attribute_stream_boundaries(source, bytes, expected)?;
    }
    Ok(())
}

#[test]
fn smoothing_stream_limit_precedes_attribute_cell_admission() -> TestResult<()> {
    let smoothing_only = b"v 0 0 0\nv 1 0 0\nv 0 1 0\ns 7\nf 1 2 3\n";
    let mut smoothing_stream_excess = ResourceLimits::default();
    smoothing_stream_excess.max_total_vertex_attribute_streams = 1;
    let failure = expected_failure(import_bytes_result(
        "smoothing-stream-precedes-cells.obj",
        smoothing_only,
        smoothing_stream_excess,
    )?);
    assert_ledger_limit(&failure, ImportDimension::AttributeStreams);
    let cells = failure
        .ledger()
        .dimension(ImportDimension::AttributeCells)
        .expect("attribute cell evidence remains queryable");
    assert_eq!(cells.attempted(), 0);
    assert_eq!(cells.consumed(), 0);
    Ok(())
}

#[test]
fn smoothing_budgets_are_aggregate_across_segments() -> TestResult<()> {
    let bytes = b"o first\nv 0 0 0\nv 1 0 0\nv 0 1 0\ns 7\nf 1 2 3\no second\nf 1 3 2\n";

    let mut exact = ResourceLimits::default();
    exact.max_total_vertex_attribute_cells = 2;
    exact.max_vertex_attribute_streams_per_mesh = 2;
    exact.max_total_vertex_attribute_streams = 4;
    let report = expected_success(import_bytes_result(
        "smoothing-segments-exact.obj",
        bytes,
        exact,
    )?);
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.logical_mesh_count(), 2);
    assert_eq!(snapshot.attribute_count(), 4);
    let smoothing_attributes = snapshot
        .preview()
        .lines()
        .filter(|line| line.contains("semantic=smoothing_group"))
        .collect::<Vec<_>>();
    assert_eq!(smoothing_attributes.len(), 2);
    assert!(
        smoothing_attributes
            .iter()
            .all(|line| line.contains("values(present,total=1)=[7]"))
    );
    let cells = report
        .ledger()
        .dimension(ImportDimension::AttributeCells)
        .expect("attribute cell evidence remains queryable");
    assert_eq!(cells.attempted(), 2);
    assert_eq!(cells.consumed(), 0);
    let streams = report
        .ledger()
        .dimension(ImportDimension::AttributeStreams)
        .expect("attribute stream evidence remains queryable");
    assert_eq!(streams.attempted(), 4);
    assert_eq!(streams.consumed(), 0);

    let mut cell_excess = ResourceLimits::default();
    cell_excess.max_total_vertex_attribute_cells = 1;
    let failure = expected_failure(import_bytes_result(
        "smoothing-segments-cell-excess.obj",
        bytes,
        cell_excess,
    )?);
    assert_ledger_limit(&failure, ImportDimension::AttributeCells);

    let mut stream_excess = ResourceLimits::default();
    stream_excess.max_vertex_attribute_streams_per_mesh = 2;
    stream_excess.max_total_vertex_attribute_streams = 3;
    let failure = expected_failure(import_bytes_result(
        "smoothing-segments-stream-excess.obj",
        bytes,
        stream_excess,
    )?);
    assert_ledger_limit(&failure, ImportDimension::AttributeStreams);
    Ok(())
}

#[test]
fn mesh_limit_is_enforced_after_source_object_split() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_meshes = 1;
    let bytes = b"o left\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\no right\nv 2 0 0\nv 3 0 0\nv 2 1 0\nf 4 5 6\n";

    let failure = expected_failure(import_bytes_result("mesh-limit.obj", bytes, limits)?);

    assert_ledger_limit(&failure, ImportDimension::Meshes);
    Ok(())
}

#[test]
fn mixed_primitives_share_one_mesh_budget_and_retain_all_topology_cells() -> TestResult<()> {
    let bytes = b"o mixed\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\np -1\nl 1 2\nl 3 4\nf 1 2 3\n";
    let mut exact = ResourceLimits::default();
    exact.max_meshes = 1;
    exact.max_primitives = 3;
    exact.max_vertices = 12;
    exact.max_faces = 1;
    exact.max_total_topology_cells = 16;
    let report = expected_success(import_bytes_result(
        "mixed-budget.obj",
        bytes,
        exact.clone(),
    )?);
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().primitive_count(), 3);
    assert!(report.loss_evidence().is_empty());
    for (dimension, amount) in [
        (ImportDimension::Meshes, 1),
        (ImportDimension::Primitives, 3),
        (ImportDimension::Vertices, 12),
        (ImportDimension::TopologyCells, 16),
    ] {
        assert_eq!(
            report.ledger().dimension(dimension).unwrap().attempted(),
            amount
        );
    }
    for dimension in [
        ImportDimension::Primitives,
        ImportDimension::Vertices,
        ImportDimension::TopologyCells,
    ] {
        let mut excess = exact.clone();
        match dimension {
            ImportDimension::Primitives => excess.max_primitives -= 1,
            ImportDimension::Vertices => excess.max_vertices -= 1,
            ImportDimension::TopologyCells => excess.max_total_topology_cells -= 1,
            _ => unreachable!(),
        }
        let failure = expected_failure(import_bytes_result("mixed-budget.obj", bytes, excess)?);
        assert_ledger_limit(&failure, dimension);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
    }
    Ok(())
}

#[test]
fn effective_colors_and_presence_have_an_exact_attribute_cell_budget() -> TestResult<()> {
    let bytes = b"v 0 0 0 1 0 0\nv 1 0 0\nv 0 1 0 0 0 1 0.5\nf 1 2 3\n";
    let mut exact = ResourceLimits::default();
    exact.max_total_vertex_attribute_cells = 8;
    let report = expected_success(import_bytes_result(
        "color-cells.obj",
        bytes,
        exact.clone(),
    )?);
    assert_eq!(report.scene().attribute_count(), 3);
    assert_eq!(
        report
            .ledger()
            .dimension(ImportDimension::AttributeCells)
            .unwrap()
            .attempted(),
        8
    );
    exact.max_total_vertex_attribute_cells = 7;
    let failure = expected_failure(import_bytes_result("color-cells.obj", bytes, exact)?);
    assert_ledger_limit(&failure, ImportDimension::AttributeCells);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    Ok(())
}

#[test]
fn canonical_string_budget_includes_group_ranges_without_inventing_meshes() -> TestResult<()> {
    // Keep the string frontier above the independent metadata envelope, which includes U64s.
    const NAME_BYTES: usize = 64;
    const SEGMENT_COUNT: usize = 8;
    const SOURCE: &str = "canonical-strings.obj";

    let object = "x".repeat(NAME_BYTES);
    let mut document = format!("o {object}\nv 0 0 0\nv 1 0 0\nv 0 1 0\n");
    for segment in 0..SEGMENT_COUNT {
        let group = if segment.is_multiple_of(2) { "a" } else { "b" };
        document.push_str(&format!("g {group}\nf 1 2 3\n"));
    }
    let parsed_name_bytes = NAME_BYTES + SEGMENT_COUNT;
    let group_bytes = "a".len();
    let group_metadata_bytes = (0..SEGMENT_COUNT)
        .map(|index| {
            format!("obj:group{index}_names").len()
                + group_bytes
                + format!("obj:group{index}_start").len()
                + format!("obj:group{index}_count").len()
        })
        .sum::<usize>();
    let exact_bytes = parsed_name_bytes
        + group_metadata_bytes
        + ("obj:object".len() + NAME_BYTES)
        + "obj:ordinal".len()
        + 2 * NAME_BYTES
        + SOURCE.len()
        + 2 * baozi_format_obj::FORMAT_ID.len();

    let mut exact = ResourceLimits::default();
    exact.max_string_bytes = NAME_BYTES;
    exact.max_canonical_string_bytes = exact_bytes;
    let report = expected_success(import_bytes_result(SOURCE, document.as_bytes(), exact)?);
    let canonical_strings = report
        .ledger()
        .dimension(ImportDimension::CanonicalStringBytes)
        .expect("canonical string evidence");
    assert_eq!(canonical_strings.attempted(), exact_bytes as u64);
    assert_eq!(
        canonical_strings.consumed(),
        (exact_bytes - parsed_name_bytes) as u64
    );
    assert_eq!(scene_snapshot(&report)?.logical_mesh_count(), 1);

    let mut excess = ResourceLimits::default();
    excess.max_string_bytes = NAME_BYTES;
    excess.max_canonical_string_bytes = exact_bytes - 1;
    let failure = expected_failure(import_bytes_result(SOURCE, document.as_bytes(), excess)?);
    assert_ledger_limit(&failure, ImportDimension::CanonicalStringBytes);
    Ok(())
}

#[test]
fn live_byte_limit_is_exact_across_normalization_and_scene_handoff() -> TestResult<()> {
    let bytes = b"o bounded\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\n";

    let baseline = expected_success(import_bytes_result(
        "live-limit.obj",
        bytes,
        ResourceLimits::default(),
    )?);
    let exact_peak = baseline.ledger().peak_live_bytes();
    assert!(exact_peak > bytes.len() as u64);
    assert_eq!(baseline.ledger().current_live_bytes(), 0);

    let mut exact = ResourceLimits::default();
    exact.max_live_bytes = exact_peak;
    let exact_report = expected_success(import_bytes_result("live-limit.obj", bytes, exact)?);
    assert_eq!(exact_report.ledger().peak_live_bytes(), exact_peak);

    let excess_limit = exact_peak - 1;
    let mut excess = ResourceLimits::default();
    excess.max_live_bytes = excess_limit;
    let failure = expected_failure(import_bytes_result("live-limit.obj", bytes, excess)?);
    assert_live_limit(&failure, excess_limit);
    Ok(())
}

#[test]
fn diagnostic_limit_caps_unsupported_statement_warnings() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_diagnostics = 1;
    let bytes =
        b"curv 0 1 1 2\nsurf 0 1 0 1 1 2 3 4\nparm u 0 1\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";

    let report = expected_success(import_bytes_result("diagnostic-limit.obj", bytes, limits)?);

    assert_eq!(scene_snapshot(&report)?.logical_mesh_count(), 1);
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "obj.unsupported_statement"
    );
    assert_eq!(report.diagnostic_summary().attempted_count(), 3);
    assert_eq!(report.diagnostic_summary().dropped_count(), 2);
    Ok(())
}

#[test]
fn texture_path_string_limit_warns_and_skips_texture() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_string_bytes = 16;
    let obj = b"mtllib material.mtl\nusemtl red\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let mtl = b"newmtl red\nmap_Kd textures/very-long-texture-name.png\n";

    let report = expected_success(import_assets_result(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("material.mtl", mtl.as_slice()),
        ],
        limits,
        true,
    )?);

    assert_eq!(scene_snapshot(&report)?.texture_count(), 0);
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "obj.mtl_texture_path_limit"
    );
    Ok(())
}

#[test]
fn texture_path_larger_than_one_chunk_is_normalized_by_the_dependency_host() -> TestResult<()> {
    let mut limits = ResourceLimits::default();
    limits.max_path_length = SCAN_CHUNK_BYTES * 2;
    let obj = b"mtllib material.mtl\nusemtl red\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let texture_path = format!("textures/{}.png", "x".repeat(SCAN_CHUNK_BYTES));
    let mtl = format!("newmtl red\nmap_Kd {texture_path}\n");

    let report = expected_success(import_assets_result(
        "model.obj",
        [
            ("model.obj", obj.as_slice()),
            ("material.mtl", mtl.as_bytes()),
        ],
        limits,
        true,
    )?);

    assert_eq!(scene_snapshot(&report)?.texture_count(), 0);
    assert_eq!(report.diagnostics().len(), 2);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "import.optional_dependency_unavailable"
    );
    assert_eq!(
        report.diagnostics()[1].code().as_str(),
        "obj.mtl_texture_unavailable"
    );
    Ok(())
}
