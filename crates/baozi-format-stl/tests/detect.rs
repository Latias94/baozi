mod common;

use baozi_format_stl::{FORMAT_ID, StlImporter};
use baozi_import::authoring::FormatId;
use baozi_import::{
    DetectionOptions, DetectionOutcome, FormatSelection, ImportCause, ImportConfigOverlay,
    ImportOperationControl, ImportReport, ImportRequest, ImportRequestLayer, ImportResult,
    OptionCompileLimits, ReadConfidence, RegistryBuildLimits, RegistryBuilder,
};
use baozi_io::{AssetPath, MemoryAssetIo};
use common::{
    BinaryFacet, TestImportOutcome, ascii_triangle, binary_stl, expected_stl_failure,
    scene_snapshot, snapshot_line, stl_unsigned_detail,
};
use std::sync::Arc;

fn detect(source: &str, bytes: Vec<u8>, max_probe_bytes: u64) -> TestImportOutcome<ReadConfidence> {
    TestImportOutcome::new(
        read_with_probe(source, bytes, max_probe_bytes, false).map(|report| {
            match report.selected_detection().outcome() {
                DetectionOutcome::Match(confidence) => *confidence,
                outcome => panic!("expected matching detector outcome, got {outcome:?}"),
            }
        }),
    )
}

#[expect(
    clippy::result_large_err,
    reason = "preserve the public import error in this test helper"
)]
fn read_with_probe(
    source: &str,
    bytes: Vec<u8>,
    max_probe_bytes: u64,
    forced: bool,
) -> ImportResult<ImportReport> {
    let mut builder = RegistryBuilder::new();
    builder.register(StlImporter).expect("valid STL importer");
    let snapshot = builder
        .freeze(RegistryBuildLimits::default())
        .expect("valid registry");
    let mut config = ImportConfigOverlay::default().with_detection_options(
        DetectionOptions::new(max_probe_bytes).expect("test probe is within cancellation bound"),
    );
    if forced {
        config = config.with_format_selection(FormatSelection::Forced(
            FormatId::new(FORMAT_ID).expect("static STL format id is valid"),
        ));
    }
    let request = snapshot
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(config),
            ),
            OptionCompileLimits::default(),
        )
        .expect("request compiles");
    let path = AssetPath::new(source).expect("valid path");
    let io = MemoryAssetIo::new();
    io.try_insert(path.clone(), Arc::<[u8]>::from(bytes))
        .expect("test asset insertion must succeed");
    request.read_asset(&io, path, ImportOperationControl::default())
}

fn assert_automatic_matches_forced(source: &str, bytes: &[u8], max_probe_bytes: u64) {
    let automatic = TestImportOutcome::new(read_with_probe(
        source,
        bytes.to_vec(),
        max_probe_bytes,
        false,
    ))
    .expect("automatic selection must admit the CRLF boundary");
    let forced = TestImportOutcome::new(read_with_probe(
        source,
        bytes.to_vec(),
        max_probe_bytes,
        true,
    ))
    .expect("forced STL must admit the same document");
    for report in [&automatic, &forced] {
        assert_eq!(
            report.selected_detection().outcome(),
            &DetectionOutcome::Match(ReadConfidence::Likely)
        );
        assert!(report.diagnostics().is_empty());
        assert_eq!(
            report.resources().primary().byte_length(),
            bytes.len() as u64
        );
    }
    let automatic = scene_snapshot(&automatic).expect("automatic STL snapshot");
    let forced = scene_snapshot(&forced).expect("forced STL snapshot");
    assert_eq!(automatic.preview(), forced.preview());
    assert!(snapshot_line(&automatic, "primitive[0]").contains("vertices=3 corners=3 faces=1"));
    assert!(snapshot_line(&automatic, "attribute[0]").contains("domain=vertex scalar=f32 lanes=3"));
    assert!(snapshot_line(&automatic, "attribute[1]").contains("domain=face scalar=f32 lanes=3"));
}

#[test]
fn binary_exact_size_is_certain() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    assert_eq!(
        detect("triangle.stl", bytes, 4096).expect("binary STL is detected"),
        ReadConfidence::Certain
    );
}

#[test]
fn binary_header_starting_with_solid_is_still_binary() {
    let bytes = binary_stl(b"solid binary header", &[BinaryFacet::unit_triangle()]);
    assert_eq!(
        detect("solid-header.stl", bytes, 4096).expect("size evidence wins"),
        ReadConfidence::Certain
    );
}

#[test]
fn ascii_solid_after_ascii_whitespace_is_likely() {
    let bytes = format!("\n\t{}", ascii_triangle("triangle"));
    assert_eq!(
        detect("triangle.stl", bytes.into_bytes(), 4096).expect("ASCII STL is detected"),
        ReadConfidence::Likely
    );
}

#[test]
fn incomplete_ascii_keyword_remains_inconclusive() {
    let bytes = ascii_triangle("triangle").into_bytes();
    let error =
        detect("triangle.mesh", bytes.clone(), 5).expect_err("partial keyword must not match");
    let ImportCause::Detection(_) = error.cause() else {
        panic!("expected detection failure")
    };

    assert_eq!(
        detect("triangle.mesh", bytes, 6).expect("keyword boundary is sufficient"),
        ReadConfidence::Likely
    );
}

#[test]
fn ascii_crlf_probe_at_eight_and_nine_bytes_matches_forced_import() {
    let bytes = ascii_triangle("x").replace('\n', "\r\n").into_bytes();
    assert_eq!(&bytes[..9], b"solid x\r\n");
    for max_probe_bytes in [8, 9] {
        assert_automatic_matches_forced("short-crlf.mesh", &bytes, max_probe_bytes);
    }
}

#[test]
fn ascii_crlf_probe_at_4096_bytes_matches_forced_import() {
    let triangle = ascii_triangle("x").replace('\n', "\r\n");
    let mut bytes = b"solid x".to_vec();
    bytes.resize(4095, b' ');
    bytes.extend_from_slice(&triangle.as_bytes()[b"solid x".len()..]);
    assert_eq!(&bytes[4095..4097], b"\r\n");

    assert_automatic_matches_forced("default-probe-crlf.stl", &bytes, 4096);
}

#[test]
fn complete_ascii_probe_still_rejects_a_trailing_bare_carriage_return() {
    let mut bytes = ascii_triangle("x").into_bytes();
    bytes.push(b'\r');
    let failure = detect("complete-bare-cr.stl", bytes, 4096)
        .expect_err("a complete probe must not defer its trailing bare CR");
    assert!(matches!(failure.cause(), ImportCause::Format(_)));
    let [evidence] = failure.detection_evidence() else {
        panic!("the rejected document must retain STL detection evidence");
    };
    assert_eq!(
        evidence.outcome(),
        &DetectionOutcome::Match(ReadConfidence::Maybe)
    );
}

#[test]
fn incomplete_probe_defers_a_carriage_return_to_formal_validation() {
    let bytes = ascii_triangle("x").replacen('\n', "\r", 1).into_bytes();
    assert_eq!(&bytes[..8], b"solid x\r");
    for forced in [false, true] {
        let failure = TestImportOutcome::new(read_with_probe(
            "incomplete-bare-cr.mesh",
            bytes.clone(),
            8,
            forced,
        ))
        .expect_err("formal parsing must reject a CR that is not followed by LF");
        let envelope = expected_stl_failure(&failure);
        assert_eq!(envelope.code(), "stl.invalid_control");
        assert_eq!(stl_unsigned_detail(envelope, "byte_offset"), Some(7));
        let [evidence] = failure.detection_evidence() else {
            panic!("the rejected document must retain STL detection evidence");
        };
        assert_eq!(
            evidence.outcome(),
            &DetectionOutcome::Match(ReadConfidence::Likely)
        );
    }
}

#[test]
fn random_bytes_are_not_stl() {
    let failure = detect("triangle.mesh", b"baozi is not an stl".to_vec(), 4096)
        .expect_err("random bytes must not match STL");
    assert!(matches!(failure.cause(), ImportCause::UnsupportedFormat));
}

#[test]
fn empty_probe_preserves_extension_fallback_without_a_scope_contract_failure() {
    let unsupported =
        detect("empty.mesh", Vec::new(), 4096).expect_err("empty non-STL input must not match");
    assert!(matches!(
        unsupported.cause(),
        ImportCause::UnsupportedFormat
    ));

    let failure = detect("empty.stl", Vec::new(), 4096)
        .expect_err("the extension fallback selects STL before the empty document fails parsing");
    assert!(matches!(failure.cause(), ImportCause::Format(_)));
    let [evidence] = failure.detection_evidence() else {
        panic!("empty STL input must retain one detector outcome");
    };
    assert!(matches!(
        evidence.outcome(),
        DetectionOutcome::Match(ReadConfidence::Maybe)
    ));
}

#[test]
fn short_binary_probe_is_inconclusive() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let error = detect("triangle.stl", bytes, 83).expect_err("facet count is outside probe");
    assert!(matches!(error.cause(), ImportCause::Detection(_)));
}
