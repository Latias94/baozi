mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef};
use baozi_import::{
    ImportCause, ImportDimension, ImportFailure, ImportOperationControl, ImportProgressPhase,
    ImportProgressUnit, ImportReport, ImportTerminalFailureClass, LedgerCause,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, MetadataOwnerRef, MetadataValueRef, ResourceLimits,
    ScopeAbortCause,
};
use baozi_operation::{
    CancellationOrigin, CancellationSignal, ControlCause, ProgressDecision, ProgressEvent,
};
use common::{
    TestResult, assert_scope_resource_limit, expected_error, expected_report,
    import_bytes_forced_result, import_bytes_forced_result_with_control,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const SCAN_CHUNK_BYTES: usize = 4 * 1024;

#[derive(Clone, Copy)]
enum BinaryVertexProfile {
    PositionsOnly,
    BuiltinStreams,
    BuiltinF64Streams,
    CustomStreams,
    CustomF64Streams,
}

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

fn assert_ledger_limit(failure: &ImportFailure, dimension: ImportDimension, limit: u64) {
    assert!(
        matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(
                    abort.cause(),
                    ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                        dimension: actual_dimension,
                        limit: actual_limit,
                        ..
                    }) if *actual_dimension == dimension && *actual_limit == limit
                )
        ),
        "expected {dimension:?} limit {limit}, got {:?}",
        failure.cause()
    );
}

fn first_cancelled_work_prefix_at_least(
    total_polls: usize,
    target_attempted: u64,
    mut run_cancelled: impl FnMut(usize) -> TestResult<ImportFailure>,
) -> TestResult<(usize, ImportFailure)> {
    let mut low = 1;
    let mut high = total_polls;
    while low < high {
        let middle = low + (high - low) / 2;
        let failure = run_cancelled(middle)?;
        if failure.resource_usage().attempted_work() >= target_attempted {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    let failure = run_cancelled(low)?;
    assert!(failure.resource_usage().attempted_work() >= target_attempted);
    Ok((low, failure))
}

fn short_metadata_document(comment_count: usize, obj_info_count: usize) -> String {
    let mut document = String::from("ply\nformat ascii 1.0\n");
    for index in 0..comment_count.max(obj_info_count) {
        if index < comment_count {
            document.push_str(&format!("comment {}\n", index % 10));
        }
        if index < obj_info_count {
            document.push_str(&format!("obj_info {}\n", index % 10));
        }
    }
    document.push_str(
        "element vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n",
    );
    document
}

fn assert_metadata(
    report: &ImportReport,
    source: &str,
    comment_count: usize,
    obj_info_count: usize,
) {
    let mut expected = vec![
        ("ply:format".to_owned(), "ascii".to_owned()),
        ("ply:source".to_owned(), source.to_owned()),
    ];
    for index in 0..comment_count {
        expected.push((format!("ply:comment_{index}"), (index % 10).to_string()));
    }
    for index in 0..obj_info_count {
        expected.push((format!("ply:obj_info_{index}"), (index % 10).to_string()));
    }
    expected.sort_unstable_by(|left, right| left.0.cmp(&right.0));

    let scene = report.scene();
    let owner = scene
        .meshes()
        .next()
        .expect("metadata fixture retains its logical mesh")
        .metadata_owner();
    assert_eq!(scene.metadata_count(), expected.len());
    for (entry, (key, value)) in scene.metadata_entries().zip(&expected) {
        assert_eq!(entry.owner(), MetadataOwnerRef::Entity(owner));
        assert_eq!(entry.key(), key.as_str());
        assert_eq!(entry.value(), MetadataValueRef::String(value.as_str()));
    }
}

fn assert_metadata_work_growth(
    comments_per_row: usize,
    obj_infos_per_row: usize,
) -> TestResult<()> {
    const SOURCE: &str = "metadata-growth.ply";
    let mut work = [0_u64; 3];
    for (sample, count) in [1_000, 5_000, 20_000].into_iter().enumerate() {
        let comment_count = count * comments_per_row;
        let obj_info_count = count * obj_infos_per_row;
        let document = short_metadata_document(comment_count, obj_info_count);
        if comment_count == 20_000 && obj_info_count == 0 {
            // Preserve the audited reproducer's byte size without pinning its broken work charge.
            assert_eq!(document.len(), 200_106);
        }
        let report = expected_report(import_bytes_forced_result(
            SOURCE,
            document.as_bytes(),
            ResourceLimits::default(),
        )?)?;
        assert!(report.diagnostics().is_empty());
        assert_metadata(&report, SOURCE, comment_count, obj_info_count);
        let usage = report.resource_usage();
        assert!(usage.consumed_work() <= usage.attempted_work());
        work[sample] = usage.attempted_work();
    }

    eprintln!(
        "PLY metadata work (comments/row={comments_per_row}, obj_info/row={obj_infos_per_row}, rows=1000/5000/20000): {work:?}"
    );
    // Allow linear or n log n ordering, while rejecting the old 25x and 16x growth.
    assert!(work[0] > 0 && work[1] > work[0] && work[2] > work[1]);
    assert!(
        work[1] <= work[0] * 8,
        "metadata work grew too fast: {work:?}"
    );
    assert!(
        work[2] <= work[1] * 6,
        "metadata work grew too fast: {work:?}"
    );
    Ok(())
}

fn binary_vertex_document(vertex_count: usize, profile: BinaryVertexProfile) -> Vec<u8> {
    let extra_properties = match profile {
        BinaryVertexProfile::PositionsOnly => {
            // Keep the same scalar-read width without incomplete channels requiring loss authority.
            // Repeated Position components retain this profile's single output stream.
            ["x", "y", "z", "x", "y", "z", "x", "y"]
        }
        BinaryVertexProfile::BuiltinStreams | BinaryVertexProfile::BuiltinF64Streams => {
            ["nx", "ny", "nz", "s", "t", "red", "green", "blue"]
        }
        BinaryVertexProfile::CustomStreams | BinaryVertexProfile::CustomF64Streams => [
            "custom_0", "custom_1", "custom_2", "custom_3", "custom_4", "custom_5", "custom_6",
            "custom_7",
        ],
    };
    let mut bytes = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex {vertex_count}\nproperty float x\nproperty float y\nproperty float z\n"
    )
    .into_bytes();
    let wide_extra_scalars = matches!(
        profile,
        BinaryVertexProfile::BuiltinF64Streams | BinaryVertexProfile::CustomF64Streams
    );
    let scalar = if wide_extra_scalars {
        "double"
    } else {
        "float"
    };
    for property in extra_properties {
        bytes.extend_from_slice(format!("property {scalar} {property}\n").as_bytes());
    }
    bytes.extend_from_slice(b"end_header\n");
    for _ in 0..vertex_count {
        for _ in 0..3 {
            bytes.extend_from_slice(&0.0_f32.to_le_bytes());
        }
        for _ in 0..8 {
            if wide_extra_scalars {
                bytes.extend_from_slice(&0.0_f64.to_le_bytes());
            } else {
                bytes.extend_from_slice(&0.0_f32.to_le_bytes());
            }
        }
    }
    bytes
}

#[test]
fn known_point_columns_fit_without_geometric_spare_capacity() -> TestResult<()> {
    const POWER: usize = 4_096;
    const CONFIDENCE: f32 = -0.0;
    const TEMPERATURE: f64 = 16_777_217.0;
    const SAMPLE_ID: i32 = i32::MIN;
    const FLAGS: u32 = u32::MAX;

    let mut peaks = [0; 2];
    for (index, count) in [POWER, POWER + 1].into_iter().enumerate() {
        let mut bytes = format!(
            "ply\nformat binary_little_endian 1.0\nelement vertex {count}\n\
             property float x\nproperty float y\nproperty float z\n\
             property float nx\nproperty float ny\nproperty float nz\n\
             property float confidence\nproperty double temperature\n\
             property int sample_id\nproperty uint flags\nend_header\n"
        )
        .into_bytes();
        let row = [0.0_f32, -0.0, 2.0, 0.0, 0.0, 1.0];
        for _ in 0..count {
            for value in row {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.extend_from_slice(&CONFIDENCE.to_le_bytes());
            bytes.extend_from_slice(&TEMPERATURE.to_le_bytes());
            bytes.extend_from_slice(&SAMPLE_ID.to_le_bytes());
            bytes.extend_from_slice(&FLAGS.to_le_bytes());
        }
        let mut limits = ResourceLimits::default();
        // Leave room for the custom columns to overlap with their retained Scene allocations.
        limits.max_live_bytes = 320 * 1024;
        let report = expected_report(import_bytes_forced_result("columns.ply", &bytes, limits)?)?;
        peaks[index] = report.resource_usage().peak_staging_bytes();
        let (scene, evidence) = report.into_parts();
        drop(evidence);
        drop(bytes);
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        for (attribute, expected) in [
            (primitive.positions().unwrap(), [0.0_f32, -0.0, 2.0]),
            (
                primitive.normals(AttributeDomain::Vertex).unwrap(),
                [0.0, 0.0, 1.0],
            ),
        ] {
            let AttributeData::DenseF32 { lanes: 3, values } = attribute.data() else {
                panic!("the detached column must retain dense F32 storage");
            };
            assert_eq!(values.len(), count * 3);
            assert_eq!(
                values.as_chunks::<3>().0[count - 1].map(f32::to_bits),
                expected.map(f32::to_bits)
            );
        }

        let custom_data = |name| {
            primitive
                .attribute(AttributeSemanticRef::Custom(name), AttributeDomain::Vertex)
                .expect("retained custom vertex attribute")
                .data()
        };
        let AttributeData::DenseF32 { lanes: 1, values } = custom_data("ply:confidence") else {
            panic!("custom confidence must retain dense F32 storage");
        };
        assert_eq!(values.len(), count);
        assert_eq!(values[count - 1].to_bits(), CONFIDENCE.to_bits());

        let AttributeData::DenseF64 { lanes: 1, values } = custom_data("ply:temperature") else {
            panic!("custom temperature must retain dense F64 storage");
        };
        assert_eq!(values.len(), count);
        assert_eq!(values[count - 1].to_bits(), TEMPERATURE.to_bits());

        let AttributeData::DenseI32 { lanes: 1, values } = custom_data("ply:sample_id") else {
            panic!("custom sample_id must retain dense I32 storage");
        };
        assert_eq!(values.len(), count);
        assert_eq!(values[count - 1], SAMPLE_ID);

        let AttributeData::DenseU32 { lanes: 1, values } = custom_data("ply:flags") else {
            panic!("custom flags must retain dense U32 storage");
        };
        assert_eq!(values.len(), count);
        assert_eq!(values[count - 1], FLAGS);
    }
    // The extra row adds six built-in F32 scalars and one scalar of each custom storage type.
    assert_eq!(peaks[1] - peaks[0], 44);
    Ok(())
}

fn binary_face_document(face_count: usize) -> Vec<u8> {
    let mut bytes = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face {face_count}\nproperty list uchar uint vertex_indices\nend_header\n"
    )
    .into_bytes();
    for position in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for component in position {
            bytes.extend_from_slice(&component.to_le_bytes());
        }
    }
    let mut face_record = Vec::with_capacity(13);
    face_record.push(3);
    for index in [0_u32, 1, 2] {
        face_record.extend_from_slice(&index.to_le_bytes());
    }
    for _ in 0..face_count {
        bytes.extend_from_slice(&face_record);
    }
    bytes
}

fn polls_until_graph_limit(source: &str, bytes: &[u8]) -> TestResult<usize> {
    let mut limits = ResourceLimits::default();
    limits.max_graph_nodes = 0;
    let (control, polls) = controlled_import(None);
    let failure = expected_error(import_bytes_forced_result_with_control(
        source, bytes, limits, control,
    )?)?;

    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                    dimension: ImportDimension::GraphNodes,
                    limit: 0,
                    ..
                })
            )
    ));
    Ok(polls.load(Ordering::SeqCst))
}

#[test]
fn pre_reserved_vertex_and_face_streams_do_not_add_per_item_polls() -> TestResult<()> {
    const SMALL_COUNT: usize = 16;
    const LARGE_COUNT: usize = 32;
    const ADDITIONAL_ITEMS: usize = LARGE_COUNT - SMALL_COUNT;

    let vertex_poll_delta = |profile, label: &str| -> TestResult<usize> {
        let small = binary_vertex_document(SMALL_COUNT, profile);
        let large = binary_vertex_document(LARGE_COUNT, profile);
        let small_polls = polls_until_graph_limit(&format!("{label}-small.ply"), &small)?;
        let large_polls = polls_until_graph_limit(&format!("{label}-large.ply"), &large)?;
        Ok(large_polls
            .checked_sub(small_polls)
            .expect("larger binary fixture must not require fewer polls"))
    };

    let positions_delta = vertex_poll_delta(BinaryVertexProfile::PositionsOnly, "positions-only")?;
    // Row admission and decoding poll at bounded property frontiers.
    // Extra pre-reserved attribute streams must not add per-scalar control calls.
    assert!(positions_delta > 0);
    assert!(positions_delta <= ADDITIONAL_ITEMS * 3);
    assert_eq!(
        vertex_poll_delta(BinaryVertexProfile::BuiltinStreams, "builtin-streams")?,
        positions_delta
    );
    assert_eq!(
        vertex_poll_delta(
            BinaryVertexProfile::BuiltinF64Streams,
            "builtin-f64-streams"
        )?,
        positions_delta
    );
    assert_eq!(
        vertex_poll_delta(BinaryVertexProfile::CustomStreams, "custom-streams")?,
        positions_delta
    );
    assert_eq!(
        vertex_poll_delta(BinaryVertexProfile::CustomF64Streams, "custom-f64-streams")?,
        positions_delta
    );

    let small_faces = binary_face_document(SMALL_COUNT);
    let large_faces = binary_face_document(LARGE_COUNT);
    let small_face_polls = polls_until_graph_limit("faces-small.ply", &small_faces)?;
    let large_face_polls = polls_until_graph_limit("faces-large.ply", &large_faces)?;
    let face_poll_delta = large_face_polls
        .checked_sub(small_face_polls)
        .expect("larger face fixture must not require fewer polls");
    assert!(
        face_poll_delta <= ADDITIONAL_ITEMS * 7,
        "pre-reserved face streams added redundant per-item polls: {face_poll_delta}"
    );
    Ok(())
}

#[test]
fn ascii_comment_copy_cancellation_is_bounded_by_string_chunks() -> TestResult<()> {
    const COMMENT_CHUNKS: usize = 8;
    const COMMENT_BYTES: usize = SCAN_CHUNK_BYTES * COMMENT_CHUNKS;

    let comment = "x".repeat(COMMENT_BYTES);
    let mut document = String::from("ply\nformat ascii 1.0\ncomment ");
    document.push_str(&comment);
    document.push_str(
        "\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 0 0\n",
    );

    let string_limit =
        u64::try_from(COMMENT_BYTES - 1).expect("comment byte limit must fit the resource counter");
    let mut calibration_limits = ResourceLimits::default();
    calibration_limits.max_string_bytes = COMMENT_BYTES - 1;
    let (calibration_control, calibration_polls) = controlled_import(None);
    let calibration_failure = expected_error(import_bytes_forced_result_with_control(
        "comment-copy-calibration.ply",
        document.as_bytes(),
        calibration_limits,
        calibration_control,
    )?)?;

    assert_scope_resource_limit(&calibration_failure, "string-bytes", string_limit);
    let post_failure_poll = calibration_polls.load(Ordering::SeqCst);
    assert!(post_failure_poll > 0);

    // Anchor copy cancellation to the actual string-limit frontier.
    let cancel_on = post_failure_poll
        .checked_add(1)
        .expect("relative cancellation poll must fit usize");
    let (control, polls) = controlled_import(Some(cancel_on));
    let failure = expected_error(import_bytes_forced_result_with_control(
        "comment-copy-cancel.ply",
        document.as_bytes(),
        ResourceLimits::default(),
        control,
    )?)?;

    assert_cancelled(&failure);
    assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
    Ok(())
}

#[test]
fn short_comments_retain_ordered_metadata_with_bounded_work_growth() -> TestResult<()> {
    assert_metadata_work_growth(1, 0)
}

#[test]
fn short_obj_infos_retain_ordered_metadata_with_bounded_work_growth() -> TestResult<()> {
    assert_metadata_work_growth(0, 1)
}

#[test]
fn interleaved_comments_and_obj_infos_retain_ordered_metadata_with_bounded_work_growth()
-> TestResult<()> {
    assert_metadata_work_growth(1, 1)
}

#[test]
fn metadata_obeys_the_attempted_work_budget() -> TestResult<()> {
    const SOURCE: &str = "metadata-work.ply";
    let document = short_metadata_document(1_000, 1_000);
    let baseline = expected_report(import_bytes_forced_result(
        SOURCE,
        document.as_bytes(),
        ResourceLimits::default(),
    )?)?;
    let required = baseline.resource_usage().attempted_work();
    assert!(required > 0);

    let mut exact = ResourceLimits::default();
    exact.max_work_units = required;
    let report = expected_report(import_bytes_forced_result(
        SOURCE,
        document.as_bytes(),
        exact,
    )?)?;
    assert_metadata(&report, SOURCE, 1_000, 1_000);
    let work = report.resource_usage();
    assert_eq!(work.attempted_work(), required);
    assert!(work.consumed_work() <= work.attempted_work());

    let mut one_short = ResourceLimits::default();
    one_short.max_work_units = required - 1;
    let failure = expected_error(import_bytes_forced_result(
        SOURCE,
        document.as_bytes(),
        one_short,
    )?)?;
    // Whole-import exhaustion can belong to the retained-store terminal after parser work.
    if let ImportCause::OperationTerminal(terminal) = failure.cause() {
        assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
    } else {
        assert_ledger_limit(&failure, ImportDimension::WorkUnits, required - 1);
    }
    let work = failure.resource_usage();
    assert!(work.attempted_work() >= required);
    assert!(work.consumed_work() <= work.attempted_work());
    Ok(())
}

#[test]
fn metadata_ordering_cancellation_stops_between_admitted_comparison_batches() -> TestResult<()> {
    const SOURCE: &str = "metadata-sort.ply";
    let document = short_metadata_document(256, 256);

    // Header strings fit; actual metadata text exceeds this preflight cap.
    let mut string_limits = ResourceLimits::default();
    string_limits.max_canonical_string_bytes = 1_024;
    let calibration = expected_error(import_bytes_forced_result(
        SOURCE,
        document.as_bytes(),
        string_limits,
    )?)?;
    assert_scope_resource_limit(&calibration, "max_canonical_string_bytes", 1_024);
    let work_before_metadata = calibration.resource_usage().attempted_work();

    // String preflight precedes metadata append work admission.
    let mut metadata_limits = ResourceLimits::default();
    metadata_limits.max_work_units = work_before_metadata;
    let metadata_admission = expected_error(import_bytes_forced_result(
        SOURCE,
        document.as_bytes(),
        metadata_limits,
    )?)?;
    assert_ledger_limit(
        &metadata_admission,
        ImportDimension::WorkUnits,
        work_before_metadata,
    );
    let work_before_sort = metadata_admission.resource_usage().attempted_work();

    let (control, polls) = controlled_import(None);
    let report = expected_report(import_bytes_forced_result_with_control(
        SOURCE,
        document.as_bytes(),
        ResourceLimits::default(),
        control,
    )?)?;
    assert_metadata(&report, SOURCE, 256, 256);
    assert_eq!(
        work_before_sort,
        work_before_metadata + report.scene().metadata_count() as u64,
        "work-limit calibration must identify metadata append admission"
    );
    let total_polls = polls.load(Ordering::SeqCst);
    assert!(total_polls > 0);
    let mut run_cancelled = |cancel_on| -> TestResult<ImportFailure> {
        let (control, polls) = controlled_import(Some(cancel_on));
        let failure = expected_error(import_bytes_forced_result_with_control(
            SOURCE,
            document.as_bytes(),
            ResourceLimits::default(),
            control,
        )?)?;
        assert_cancelled(&failure);
        assert_eq!(polls.load(Ordering::SeqCst), cancel_on);
        Ok(failure)
    };

    // The work-limit sentinel identifies metadata admission before comparison batches.
    let (prepared_poll, prepared) =
        first_cancelled_work_prefix_at_least(total_polls, work_before_sort, &mut run_cancelled)?;
    assert_eq!(prepared.resource_usage().attempted_work(), work_before_sort);
    let consumed_before_sort = prepared.resource_usage().consumed_work();
    let (comparison_poll, failure) = first_cancelled_work_prefix_at_least(
        total_polls,
        work_before_sort + 1,
        &mut run_cancelled,
    )?;
    assert!(comparison_poll > prepared_poll);
    // Sorting admits a bounded batch before comparing; cancellation never publishes metadata.
    let work = failure.resource_usage();
    assert!(
        (1..=MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS as u64)
            .contains(&(work.attempted_work() - work_before_sort))
    );
    assert_eq!(
        work.consumed_work(),
        consumed_before_sort,
        "parser comparison admission cannot increase observed host work"
    );
    Ok(())
}
