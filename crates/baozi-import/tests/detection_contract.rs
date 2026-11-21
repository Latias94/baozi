#![allow(
    clippy::result_large_err,
    reason = "detection failures retain complete bounded terminal evidence by value"
)]

mod support;

use baozi_core::FormatId;
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionEvidence, DetectionFailure, DetectionInconclusive,
    DetectionOptions, DetectionOutcome, DetectionResult, DetectionScope, Format, FormatCapability,
    FormatDescriptor, FormatEncoding, FormatFailureEvidenceProducer, FormatSelection, ImportCause,
    ImportConfigOverlay, ImportFailure, ImportOperationControl, ImportPhase, ImportPlan,
    ImportProgressPhase, ImportProgressUnit, ImportRequest, ImportRequestLayer, ImportRunError,
    ImportTerminalCause, ImportTerminalFailureClass, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, SceneValidationError,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationToken, ProgressDecision, ProgressEvent};
use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const PREFERRED_ID: &str = "dev.baozi.detect.preferred";
const EXTENSION_ID: &str = "dev.baozi.detect.extension";
const FAULT_ID: &str = "dev.baozi.detect.fault";
const INCONCLUSIVE_ID: &str = "dev.baozi.detect.inconclusive";
const NO_MATCH_ID: &str = "dev.baozi.detect.nomatch";

#[derive(Debug, Clone, Copy)]
enum DetectorBehavior {
    Match(ReadConfidence),
    Prefix(&'static [u8]),
    Fault(&'static str),
    Inconclusive,
    NoMatch,
}

impl DetectorBehavior {
    fn outcome(self, probe: &baozi_import::Probe<'_>) -> DetectionOutcome {
        match self {
            Self::Match(confidence) => DetectionOutcome::Match(confidence),
            Self::Prefix(prefix) if probe.bytes().starts_with(prefix) => {
                DetectionOutcome::Match(ReadConfidence::Certain)
            }
            Self::Prefix(prefix) if !probe.is_complete() && prefix.starts_with(probe.bytes()) => {
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted)
            }
            Self::Prefix(_) | Self::NoMatch => DetectionOutcome::NoMatch,
            Self::Fault(detail) => DetectionOutcome::fault(detail),
            Self::Inconclusive => {
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted)
            }
        }
    }
}

#[derive(Debug, Clone)]
enum ParseBehavior {
    Success,
    FormatFailure,
    RejectedScene,
    Cancel(CancellationToken),
}

#[derive(Debug, Clone)]
struct TestImporter {
    id: &'static str,
    extension: &'static str,
    extension_alias: Option<&'static str>,
    detector: DetectorBehavior,
    detector_calls: Option<Arc<AtomicUsize>>,
    parser: ParseBehavior,
}

impl TestImporter {
    fn successful(id: &'static str, extension: &'static str, detector: DetectorBehavior) -> Self {
        Self {
            id,
            extension,
            extension_alias: None,
            detector,
            detector_calls: None,
            parser: ParseBehavior::Success,
        }
    }

    fn with_extension_alias(mut self, alias: &'static str) -> Self {
        self.extension_alias = Some(alias);
        self
    }

    fn with_detector_calls(mut self, calls: Arc<AtomicUsize>) -> Self {
        self.detector_calls = Some(calls);
        self
    }

    fn with_parser(mut self, parser: ParseBehavior) -> Self {
        self.parser = parser;
        self
    }
}

impl Format for TestImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new(self.id).expect("qualified test format id"),
            "Detection Contract Test",
        )
        .extensions(std::iter::once(self.extension).chain(self.extension_alias))
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .build()
        .expect("valid test descriptor")
    }

    fn detect(
        &self,
        probe: &baozi_import::Probe<'_>,
        _hint: &ReadHint,
        scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        if let Some(calls) = &self.detector_calls {
            calls.fetch_add(1, Ordering::Relaxed);
        }
        if probe.bytes().is_empty() {
            Ok(self.detector.outcome(probe))
        } else {
            scope.with_work(probe.bytes().len() as u64, || {
                Ok(self.detector.outcome(probe))
            })
        }
    }

    fn parse(&self, _options: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        match &self.parser {
            ParseBehavior::Success => support::submit_minimal_scene(scope),
            ParseBehavior::FormatFailure => Err(scope.format_failure(TestFormatCause)),
            ParseBehavior::RejectedScene => support::submit_invalid_parent_scene(scope),
            ParseBehavior::Cancel(token) => {
                token.cancel();
                scope.poll()?;
                support::submit_minimal_scene(scope)
            }
        }
    }
}

#[derive(Debug)]
struct TestFormatCause;

impl fmt::Display for TestFormatCause {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("injected parser failure")
    }
}

impl Error for TestFormatCause {}

impl FormatFailureEvidenceProducer for TestFormatCause {
    fn code(&self) -> &'static str {
        "test.detection.parser_failure"
    }
}

fn format_id(value: &str) -> FormatId {
    FormatId::new(value).expect("qualified test format id")
}

fn compile_request(
    importers: impl IntoIterator<Item = TestImporter>,
    config: ImportConfigOverlay,
) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    for importer in importers {
        registry
            .register(importer)
            .expect("unique valid test importer");
    }
    let snapshot = registry
        .freeze(RegistryBuildLimits::default())
        .expect("valid frozen test registry");
    snapshot
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(config),
            ),
            OptionCompileLimits::default(),
        )
        .expect("valid test request")
}

fn operation_failure(error: ImportRunError) -> ImportFailure {
    error
        .into_operation_failure()
        .expect("detection contract import must initialize")
}

fn assert_evidence(actual: &[DetectionEvidence], expected: &[(&str, DetectionOutcome)]) {
    assert_eq!(
        actual
            .iter()
            .map(|evidence| (evidence.format().as_str(), evidence.outcome().clone()))
            .collect::<Vec<_>>(),
        expected
    );
}

fn observe_detection_progress(
    calls: &[Arc<AtomicUsize>],
    total: Option<u64>,
) -> (ImportOperationControl, Arc<AtomicUsize>) {
    let events = Arc::new(AtomicUsize::new(0));
    let observed_events = Arc::clone(&events);
    let observed_calls = calls.to_vec();
    let control = ImportOperationControl::default().with_progress_observer(
        move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Detect {
                let completed = observed_events.fetch_add(1, Ordering::Relaxed) + 1;
                let actual_calls: usize = observed_calls
                    .iter()
                    .map(|counter| counter.load(Ordering::Relaxed))
                    .sum();
                assert_eq!(event.unit(), ImportProgressUnit::Candidates);
                assert_eq!(event.completed(), completed as u64);
                assert_eq!(event.completed(), actual_calls as u64);
                assert_eq!(event.total(), total);
            }
            ProgressDecision::Continue
        },
    );
    (control, events)
}

fn for_each_permutation<T>(values: &mut [T], fixed: usize, visitor: &mut impl FnMut(&[T])) {
    if fixed == values.len() {
        visitor(values);
        return;
    }

    for swap_index in fixed..values.len() {
        values.swap(fixed, swap_index);
        for_each_permutation(values, fixed + 1, visitor);
        values.swap(fixed, swap_index);
    }
}

#[test]
fn preferred_confirmation_precedes_extension_confidence_and_is_registration_independent() {
    let cases = [
        (ReadConfidence::Maybe, ReadConfidence::Maybe, PREFERRED_ID),
        (ReadConfidence::Maybe, ReadConfidence::Likely, EXTENSION_ID),
        (ReadConfidence::Maybe, ReadConfidence::Certain, EXTENSION_ID),
        (ReadConfidence::Likely, ReadConfidence::Maybe, PREFERRED_ID),
        (ReadConfidence::Likely, ReadConfidence::Likely, PREFERRED_ID),
        (
            ReadConfidence::Likely,
            ReadConfidence::Certain,
            PREFERRED_ID,
        ),
        (ReadConfidence::Certain, ReadConfidence::Maybe, PREFERRED_ID),
        (
            ReadConfidence::Certain,
            ReadConfidence::Likely,
            PREFERRED_ID,
        ),
        (
            ReadConfidence::Certain,
            ReadConfidence::Certain,
            PREFERRED_ID,
        ),
    ];

    for (preferred_confidence, extension_confidence, expected_format) in cases {
        let calls: [Arc<AtomicUsize>; 5] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
        let mut importers = [
            TestImporter::successful(
                PREFERRED_ID,
                "preferred",
                DetectorBehavior::Match(preferred_confidence),
            )
            .with_detector_calls(Arc::clone(&calls[0])),
            TestImporter::successful(
                EXTENSION_ID,
                "mesh",
                DetectorBehavior::Match(extension_confidence),
            )
            .with_detector_calls(Arc::clone(&calls[1])),
            TestImporter::successful(FAULT_ID, "fault", DetectorBehavior::Fault("detector fault"))
                .with_detector_calls(Arc::clone(&calls[2])),
            TestImporter::successful(
                INCONCLUSIVE_ID,
                "inconclusive",
                DetectorBehavior::Inconclusive,
            )
            .with_detector_calls(Arc::clone(&calls[3])),
            TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch)
                .with_detector_calls(Arc::clone(&calls[4])),
        ];
        let mut permutations = 0_usize;
        for_each_permutation(&mut importers, 0, &mut |registration_order| {
            permutations += 1;
            for counter in &calls {
                counter.store(0, Ordering::Relaxed);
            }
            let request = compile_request(
                registration_order.iter().cloned(),
                ImportConfigOverlay::default()
                    .with_format_selection(FormatSelection::Preferred(format_id(PREFERRED_ID))),
            );
            let (control, detection_events) = observe_detection_progress(&calls, None);
            let report = request
                .read_bytes(
                    AssetPath::new("asset.mesh").expect("valid source"),
                    b"primary",
                    control,
                )
                .expect("confirmation or content fallback must select one candidate");

            assert_eq!(report.format().id().as_str(), expected_format);
            let preferred_confirmed = preferred_confidence >= ReadConfidence::Likely;
            let extension_confirmed = extension_confidence >= ReadConfidence::Likely;
            let extension_calls = usize::from(!preferred_confirmed);
            let fallback_calls = usize::from(!preferred_confirmed && !extension_confirmed);
            assert_eq!(
                calls
                    .each_ref()
                    .map(|counter| counter.load(Ordering::Relaxed)),
                [
                    1,
                    extension_calls,
                    fallback_calls,
                    fallback_calls,
                    fallback_calls
                ],
                "actual detector calls for preferred {preferred_confidence:?} and extension {extension_confidence:?}"
            );
            assert_eq!(
                detection_events.load(Ordering::Relaxed),
                1 + extension_calls + 3 * fallback_calls
            );
            let expected_confidence = if expected_format == EXTENSION_ID {
                extension_confidence
            } else {
                preferred_confidence
            };
            assert_evidence(
                std::slice::from_ref(report.selected_detection()),
                &[(
                    expected_format,
                    DetectionOutcome::Match(expected_confidence),
                )],
            );
        });
        assert_eq!(permutations, 120, "every 5! registration order must run");
    }
}

#[test]
fn forced_selection_only_consults_the_forced_detector_and_classifies_every_outcome() {
    let forced_id = "dev.baozi.detect.forced";
    let cases = [
        DetectorBehavior::Match(ReadConfidence::Maybe),
        DetectorBehavior::Inconclusive,
        DetectorBehavior::NoMatch,
        DetectorBehavior::Fault("forced detector fault"),
    ];

    for behavior in cases {
        let forced_calls = Arc::new(AtomicUsize::new(0));
        let unrelated_calls = Arc::new(AtomicUsize::new(0));
        let request = compile_request(
            [
                TestImporter::successful(
                    "dev.baozi.detect.distractor",
                    "forced",
                    DetectorBehavior::Match(ReadConfidence::Certain),
                )
                .with_detector_calls(Arc::clone(&unrelated_calls)),
                TestImporter::successful(forced_id, "forced", behavior)
                    .with_detector_calls(Arc::clone(&forced_calls)),
                TestImporter::successful(FAULT_ID, "fault", DetectorBehavior::Fault("fault"))
                    .with_detector_calls(Arc::clone(&unrelated_calls)),
                TestImporter::successful(
                    INCONCLUSIVE_ID,
                    "inconclusive",
                    DetectorBehavior::Inconclusive,
                )
                .with_detector_calls(Arc::clone(&unrelated_calls)),
                TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch)
                    .with_detector_calls(Arc::clone(&unrelated_calls)),
            ],
            ImportConfigOverlay::default()
                .with_format_selection(FormatSelection::Forced(format_id(forced_id))),
        );
        let (control, detection_events) = observe_detection_progress(
            &[Arc::clone(&forced_calls), Arc::clone(&unrelated_calls)],
            Some(1),
        );
        let result = request.read_bytes(
            AssetPath::new("asset.forced").expect("valid source"),
            b"primary",
            control,
        );
        assert_eq!(forced_calls.load(Ordering::Relaxed), 1);
        assert_eq!(unrelated_calls.load(Ordering::Relaxed), 0);
        assert_eq!(detection_events.load(Ordering::Relaxed), 1);

        match behavior {
            DetectorBehavior::Match(confidence) => {
                let report = result.expect("a forced match must parse");
                assert_eq!(report.format().id().as_str(), forced_id);
                assert_evidence(
                    std::slice::from_ref(report.selected_detection()),
                    &[(forced_id, DetectionOutcome::Match(confidence))],
                );
            }
            DetectorBehavior::Inconclusive => {
                let report = result.expect("forced inconclusive evidence defers to the parser");
                assert_eq!(report.format().id().as_str(), forced_id);
                assert_evidence(
                    std::slice::from_ref(report.selected_detection()),
                    &[(
                        forced_id,
                        DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
                    )],
                );
            }
            DetectorBehavior::NoMatch => {
                let failure = operation_failure(result.expect_err("forced contradiction"));
                assert!(matches!(
                    failure.cause(),
                    ImportCause::Detection(DetectionFailure::ForcedFormatContradiction {
                        format
                    }) if format.as_str() == forced_id
                ));
                assert_evidence(
                    failure.detection_evidence(),
                    &[(forced_id, DetectionOutcome::NoMatch)],
                );
            }
            DetectorBehavior::Fault(detail) => {
                let failure = operation_failure(result.expect_err("forced detector fault"));
                assert!(matches!(
                    failure.cause(),
                    ImportCause::Detection(DetectionFailure::ForcedDetectorFault { format })
                        if format.as_str() == forced_id
                ));
                assert_evidence(
                    failure.detection_evidence(),
                    &[(forced_id, DetectionOutcome::fault(detail))],
                );
            }
            DetectorBehavior::Prefix(_) => unreachable!("prefix behavior is not in this table"),
        }
    }
}

#[test]
fn extension_confirmation_consults_the_whole_cohort_and_skips_unrelated_detectors() {
    let weaker_id = "dev.baozi.detect.extension.weaker";

    for (confidence, weaker_confidence) in [
        (ReadConfidence::Likely, ReadConfidence::Maybe),
        (ReadConfidence::Certain, ReadConfidence::Likely),
    ] {
        let calls: [Arc<AtomicUsize>; 4] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
        let request = compile_request(
            [
                TestImporter::successful(
                    PREFERRED_ID,
                    "preferred",
                    DetectorBehavior::Match(ReadConfidence::Certain),
                )
                .with_detector_calls(Arc::clone(&calls[0])),
                TestImporter::successful(
                    FAULT_ID,
                    "fault",
                    DetectorBehavior::Fault("unrelated detector fault"),
                )
                .with_detector_calls(Arc::clone(&calls[1])),
                TestImporter::successful(
                    weaker_id,
                    "mesh",
                    DetectorBehavior::Match(weaker_confidence),
                )
                .with_detector_calls(Arc::clone(&calls[2])),
                TestImporter::successful(EXTENSION_ID, "mesh", DetectorBehavior::Match(confidence))
                    .with_detector_calls(Arc::clone(&calls[3])),
            ],
            ImportConfigOverlay::default(),
        );
        let (control, detection_events) = observe_detection_progress(&calls, None);
        let report = request
            .read_bytes(
                AssetPath::new("asset.MeSh").expect("valid source"),
                b"primary",
                control,
            )
            .expect("the unique strongest confirmed extension candidate must win");

        assert_eq!(report.format().id().as_str(), EXTENSION_ID);
        assert_evidence(
            std::slice::from_ref(report.selected_detection()),
            &[(EXTENSION_ID, DetectionOutcome::Match(confidence))],
        );
        assert_eq!(
            calls
                .each_ref()
                .map(|counter| counter.load(Ordering::Relaxed)),
            [0, 0, 1, 1]
        );
        assert_eq!(detection_events.load(Ordering::Relaxed), 2);
    }
}

#[test]
fn weak_preference_and_wrong_or_weak_extension_fall_back_to_content_once_per_detector() {
    let content_id = "dev.baozi.detect.content";
    let cases = [
        (
            FormatSelection::Automatic,
            DetectorBehavior::NoMatch,
            DetectorBehavior::Match(ReadConfidence::Maybe),
        ),
        (
            FormatSelection::Automatic,
            DetectorBehavior::NoMatch,
            DetectorBehavior::Prefix(b"other"),
        ),
        (
            FormatSelection::Preferred(format_id(PREFERRED_ID)),
            DetectorBehavior::Match(ReadConfidence::Maybe),
            DetectorBehavior::Match(ReadConfidence::Maybe),
        ),
        (
            FormatSelection::Preferred(format_id(PREFERRED_ID)),
            DetectorBehavior::NoMatch,
            DetectorBehavior::Prefix(b"other"),
        ),
        (
            FormatSelection::Preferred(format_id(PREFERRED_ID)),
            DetectorBehavior::Fault("preferred detector fault"),
            DetectorBehavior::Match(ReadConfidence::Maybe),
        ),
        (
            FormatSelection::Preferred(format_id(PREFERRED_ID)),
            DetectorBehavior::Inconclusive,
            DetectorBehavior::Match(ReadConfidence::Maybe),
        ),
    ];

    for (selection, preferred, extension) in cases {
        let calls: [Arc<AtomicUsize>; 5] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
        let request = compile_request(
            [
                TestImporter::successful(PREFERRED_ID, "mesh", preferred)
                    .with_detector_calls(Arc::clone(&calls[0])),
                TestImporter::successful(EXTENSION_ID, "mesh", extension)
                    .with_detector_calls(Arc::clone(&calls[1])),
                TestImporter::successful(content_id, "content", DetectorBehavior::Prefix(b"baozi"))
                    .with_detector_calls(Arc::clone(&calls[2])),
                TestImporter::successful(
                    FAULT_ID,
                    "fault",
                    DetectorBehavior::Fault("fallback detector fault"),
                )
                .with_detector_calls(Arc::clone(&calls[3])),
                TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch)
                    .with_detector_calls(Arc::clone(&calls[4])),
            ],
            ImportConfigOverlay::default().with_format_selection(selection),
        );
        let (control, detection_events) = observe_detection_progress(&calls, None);
        let report = request
            .read_bytes(
                AssetPath::new("asset.mesh").expect("valid source"),
                b"baozi payload",
                control,
            )
            .expect("weak or incorrect hints must allow a strong content match");

        assert_eq!(report.format().id().as_str(), content_id);
        assert_evidence(
            std::slice::from_ref(report.selected_detection()),
            &[(content_id, DetectionOutcome::Match(ReadConfidence::Certain))],
        );
        assert_eq!(
            calls
                .each_ref()
                .map(|counter| counter.load(Ordering::Relaxed)),
            [1, 1, 1, 1, 1]
        );
        assert_eq!(detection_events.load(Ordering::Relaxed), 5);
    }
}

#[test]
fn unhinted_selection_consults_every_detector_before_choosing_the_strongest_match() {
    let selected_id = "dev.baozi.detect.automatic";
    let calls: [Arc<AtomicUsize>; 5] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
    let request = compile_request(
        [
            TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch)
                .with_detector_calls(Arc::clone(&calls[0])),
            TestImporter::successful(
                INCONCLUSIVE_ID,
                "inconclusive",
                DetectorBehavior::Inconclusive,
            )
            .with_detector_calls(Arc::clone(&calls[1])),
            TestImporter::successful(FAULT_ID, "fault", DetectorBehavior::Fault("detector fault"))
                .with_detector_calls(Arc::clone(&calls[2])),
            TestImporter::successful(
                "dev.baozi.detect.weaker",
                "weaker",
                DetectorBehavior::Match(ReadConfidence::Likely),
            )
            .with_detector_calls(Arc::clone(&calls[3])),
            TestImporter::successful(
                selected_id,
                "automatic",
                DetectorBehavior::Match(ReadConfidence::Certain),
            )
            .with_detector_calls(Arc::clone(&calls[4])),
        ],
        ImportConfigOverlay::default(),
    );
    let (control, detection_events) = observe_detection_progress(&calls, None);
    let report = request
        .read_bytes(
            AssetPath::new("asset.unhinted").expect("valid source"),
            b"primary",
            control,
        )
        .expect("the unique strongest automatic match must win");

    assert_eq!(report.format().id().as_str(), selected_id);
    assert_eq!(
        calls
            .each_ref()
            .map(|counter| counter.load(Ordering::Relaxed)),
        [1, 1, 1, 1, 1]
    );
    assert_eq!(detection_events.load(Ordering::Relaxed), 5);
    assert_evidence(
        std::slice::from_ref(report.selected_detection()),
        &[(
            selected_id,
            DetectionOutcome::Match(ReadConfidence::Certain),
        )],
    );
}

#[test]
fn automatic_no_selection_distinguishes_clean_absence_from_degraded_evidence() {
    let clean_request = compile_request(
        [
            TestImporter::successful(
                "dev.baozi.detect.clean.alpha",
                "alpha",
                DetectorBehavior::NoMatch,
            ),
            TestImporter::successful(
                "dev.baozi.detect.clean.zeta",
                "zeta",
                DetectorBehavior::NoMatch,
            ),
        ],
        ImportConfigOverlay::default(),
    );
    let clean = operation_failure(
        clean_request
            .read_bytes(
                AssetPath::new("asset.unknown").expect("valid source"),
                b"primary",
                ImportOperationControl::default(),
            )
            .expect_err("clean no-match evidence is unsupported format"),
    );
    assert!(matches!(clean.cause(), ImportCause::UnsupportedFormat));
    assert_evidence(
        clean.detection_evidence(),
        &[
            ("dev.baozi.detect.clean.alpha", DetectionOutcome::NoMatch),
            ("dev.baozi.detect.clean.zeta", DetectionOutcome::NoMatch),
        ],
    );

    let degraded_request = compile_request(
        [
            TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch),
            TestImporter::successful(FAULT_ID, "fault", DetectorBehavior::Fault("detector fault")),
            TestImporter::successful(
                INCONCLUSIVE_ID,
                "inconclusive",
                DetectorBehavior::Inconclusive,
            ),
        ],
        ImportConfigOverlay::default(),
    );
    let degraded = operation_failure(
        degraded_request
            .read_bytes(
                AssetPath::new("asset.unknown").expect("valid source"),
                b"primary",
                ImportOperationControl::default(),
            )
            .expect_err("fault and inconclusive evidence must not become unsupported format"),
    );
    assert!(matches!(
        degraded.cause(),
        ImportCause::Detection(DetectionFailure::NoSelection {
            had_match: false,
            had_inconclusive: true,
            had_fault: true,
        })
    ));
    assert_evidence(
        degraded.detection_evidence(),
        &[
            (FAULT_ID, DetectionOutcome::fault("detector fault")),
            (
                INCONCLUSIVE_ID,
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
            ),
            (NO_MATCH_ID, DetectionOutcome::NoMatch),
        ],
    );

    let unhinted_maybe_request = compile_request(
        [TestImporter::successful(
            "dev.baozi.detect.maybe",
            "maybe",
            DetectorBehavior::Match(ReadConfidence::Maybe),
        )],
        ImportConfigOverlay::default(),
    );
    let unhinted_maybe = operation_failure(
        unhinted_maybe_request
            .read_bytes(
                AssetPath::new("asset.unknown").expect("valid source"),
                b"primary",
                ImportOperationControl::default(),
            )
            .expect_err("an unhinted maybe match is not selectable automatically"),
    );
    assert!(matches!(
        unhinted_maybe.cause(),
        ImportCause::Detection(DetectionFailure::NoSelection {
            had_match: true,
            had_inconclusive: false,
            had_fault: false,
        })
    ));
}

#[test]
fn automatic_ambiguity_and_evidence_are_registration_independent() {
    let alpha_id = "dev.baozi.detect.ambiguous.alpha";
    let zeta_id = "dev.baozi.detect.ambiguous.zeta";
    let mut importers = [
        TestImporter::successful(
            zeta_id,
            "zeta",
            DetectorBehavior::Match(ReadConfidence::Likely),
        ),
        TestImporter::successful(
            alpha_id,
            "alpha",
            DetectorBehavior::Match(ReadConfidence::Likely),
        ),
        TestImporter::successful(FAULT_ID, "fault", DetectorBehavior::Fault("detector fault")),
        TestImporter::successful(
            INCONCLUSIVE_ID,
            "inconclusive",
            DetectorBehavior::Inconclusive,
        ),
        TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch),
    ];
    let mut permutations = 0_usize;
    for_each_permutation(&mut importers, 0, &mut |registration_order| {
        permutations += 1;
        let request = compile_request(
            registration_order.iter().cloned(),
            ImportConfigOverlay::default(),
        );
        let failure = operation_failure(
            request
                .read_bytes(
                    AssetPath::new("asset.unhinted").expect("valid source"),
                    b"primary",
                    ImportOperationControl::default(),
                )
                .expect_err("equal strong unhinted candidates are ambiguous"),
        );

        let ImportCause::Detection(DetectionFailure::Ambiguous { candidates }) = failure.cause()
        else {
            panic!("expected structured ambiguity");
        };
        assert_eq!(
            candidates.iter().map(FormatId::as_str).collect::<Vec<_>>(),
            [alpha_id, zeta_id]
        );
        assert_evidence(
            failure.detection_evidence(),
            &[
                (alpha_id, DetectionOutcome::Match(ReadConfidence::Likely)),
                (zeta_id, DetectionOutcome::Match(ReadConfidence::Likely)),
                (FAULT_ID, DetectionOutcome::fault("detector fault")),
                (
                    INCONCLUSIVE_ID,
                    DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
                ),
                (NO_MATCH_ID, DetectionOutcome::NoMatch),
            ],
        );
    });
    assert_eq!(permutations, 120, "every 5! registration order must run");
}

#[test]
fn shared_extension_strong_ties_ignore_unrelated_matches_and_registration_order() {
    let alpha_id = "dev.baozi.detect.ambiguous.alpha";
    let zeta_id = "dev.baozi.detect.ambiguous.zeta";
    let unrelated_id = "dev.baozi.detect.ambiguous.unrelated";

    for confidence in [ReadConfidence::Likely, ReadConfidence::Certain] {
        let calls: [Arc<AtomicUsize>; 3] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
        let mut importers = [
            TestImporter::successful(zeta_id, "mesh", DetectorBehavior::Match(confidence))
                .with_detector_calls(Arc::clone(&calls[0])),
            TestImporter::successful(alpha_id, "alpha", DetectorBehavior::Match(confidence))
                .with_extension_alias("mesh")
                .with_detector_calls(Arc::clone(&calls[1])),
            TestImporter::successful(
                unrelated_id,
                "mesh-other",
                DetectorBehavior::Match(ReadConfidence::Certain),
            )
            .with_detector_calls(Arc::clone(&calls[2])),
        ];
        let mut permutations = 0_usize;
        for_each_permutation(&mut importers, 0, &mut |registration_order| {
            permutations += 1;
            for counter in &calls {
                counter.store(0, Ordering::Relaxed);
            }
            let request = compile_request(
                registration_order.iter().cloned(),
                ImportConfigOverlay::default(),
            );
            let failure = operation_failure(
                request
                    .read_bytes(
                        AssetPath::new("asset.MeSh").expect("valid source"),
                        b"primary",
                        ImportOperationControl::default(),
                    )
                    .expect_err(
                        "an unrelated stronger match cannot resolve a shared-extension tie",
                    ),
            );

            let ImportCause::Detection(DetectionFailure::Ambiguous { candidates }) =
                failure.cause()
            else {
                panic!("expected shared-extension ambiguity");
            };
            assert_eq!(
                candidates.iter().map(FormatId::as_str).collect::<Vec<_>>(),
                [alpha_id, zeta_id]
            );
            assert_evidence(
                failure.detection_evidence(),
                &[
                    (alpha_id, DetectionOutcome::Match(confidence)),
                    (zeta_id, DetectionOutcome::Match(confidence)),
                ],
            );
            assert_eq!(
                calls
                    .each_ref()
                    .map(|counter| counter.load(Ordering::Relaxed)),
                [1, 1, 0]
            );
            assert!(failure.selected_format().is_none());
            assert_eq!(failure.last_completed().phase(), ImportPhase::PrimaryBound);
        });
        assert_eq!(permutations, 6, "every 3! registration order must run");
    }
}

#[test]
fn weak_shared_extension_ambiguity_excludes_unhinted_maybe_candidates() {
    let alpha_id = "dev.baozi.detect.weak.alpha";
    let zeta_id = "dev.baozi.detect.weak.zeta";
    let unrelated_id = "dev.baozi.detect.weak.unhinted";
    let request = compile_request(
        [
            TestImporter::successful(
                alpha_id,
                "mesh",
                DetectorBehavior::Match(ReadConfidence::Maybe),
            ),
            TestImporter::successful(
                zeta_id,
                "mesh",
                DetectorBehavior::Match(ReadConfidence::Maybe),
            ),
            TestImporter::successful(
                unrelated_id,
                "other",
                DetectorBehavior::Match(ReadConfidence::Maybe),
            ),
        ],
        ImportConfigOverlay::default(),
    );
    let failure = operation_failure(
        request
            .read_bytes(
                AssetPath::new("asset.mesh").unwrap(),
                b"primary",
                ImportOperationControl::default(),
            )
            .expect_err("only hinted Maybe candidates are eligible for ambiguity"),
    );
    let ImportCause::Detection(DetectionFailure::Ambiguous { candidates }) = failure.cause() else {
        panic!("expected weak extension ambiguity");
    };
    assert_eq!(
        candidates.iter().map(FormatId::as_str).collect::<Vec<_>>(),
        [alpha_id, zeta_id]
    );
    assert_evidence(
        failure.detection_evidence(),
        &[
            (alpha_id, DetectionOutcome::Match(ReadConfidence::Maybe)),
            (zeta_id, DetectionOutcome::Match(ReadConfidence::Maybe)),
            (unrelated_id, DetectionOutcome::Match(ReadConfidence::Maybe)),
        ],
    );
    assert!(failure.selected_format().is_none());
}

#[test]
fn detection_progress_cancellation_retains_only_the_completed_call_before_selection() {
    for selection in [
        FormatSelection::Automatic,
        FormatSelection::Preferred(format_id(PREFERRED_ID)),
    ] {
        let calls: [Arc<AtomicUsize>; 3] = std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
        let preferred_first = matches!(&selection, FormatSelection::Preferred(_));
        let request = compile_request(
            [
                TestImporter::successful(
                    PREFERRED_ID,
                    "preferred",
                    DetectorBehavior::Match(ReadConfidence::Maybe),
                )
                .with_detector_calls(Arc::clone(&calls[0])),
                TestImporter::successful(
                    EXTENSION_ID,
                    "mesh",
                    DetectorBehavior::Match(ReadConfidence::Certain),
                )
                .with_detector_calls(Arc::clone(&calls[1])),
                TestImporter::successful(
                    FAULT_ID,
                    "fault",
                    DetectorBehavior::Fault("uncalled detector fault"),
                )
                .with_detector_calls(Arc::clone(&calls[2])),
            ],
            ImportConfigOverlay::default().with_format_selection(selection),
        );
        let detection_events = Arc::new(AtomicUsize::new(0));
        let observed_events = Arc::clone(&detection_events);
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Detect {
                    assert_eq!(event.unit(), ImportProgressUnit::Candidates);
                    assert_eq!(event.completed(), 1);
                    assert_eq!(event.total(), None);
                    observed_events.fetch_add(1, Ordering::Relaxed);
                    ProgressDecision::Cancel
                } else {
                    ProgressDecision::Continue
                }
            },
        );
        let failure = operation_failure(
            request
                .read_bytes(
                    AssetPath::new("asset.mesh").expect("valid source"),
                    b"primary",
                    control,
                )
                .expect_err("detection progress cancellation must stop the next real call"),
        );

        let (first_id, confidence, expected_calls) = if preferred_first {
            (PREFERRED_ID, ReadConfidence::Maybe, [1, 0, 0])
        } else {
            (EXTENSION_ID, ReadConfidence::Certain, [0, 1, 0])
        };
        assert!(matches!(failure.cause(), ImportCause::Scope(_)));
        assert_evidence(
            failure.detection_evidence(),
            &[(first_id, DetectionOutcome::Match(confidence))],
        );
        assert_eq!(
            calls
                .each_ref()
                .map(|counter| counter.load(Ordering::Relaxed)),
            expected_calls
        );
        assert_eq!(detection_events.load(Ordering::Relaxed), 1);
        assert!(failure.selected_format().is_none());
        assert_eq!(failure.last_completed().phase(), ImportPhase::PrimaryBound);
        assert!(matches!(
            failure.resource_usage().terminal_cause(),
            ImportTerminalCause::Failure(_)
        ));
    }
}

#[test]
fn probe_budget_boundary_preserves_typed_inconclusive_evidence() {
    let prefix_id = "dev.baozi.detect.prefix";
    for budget in [0_u64, 4] {
        let request = compile_request(
            [TestImporter::successful(
                prefix_id,
                "prefix",
                DetectorBehavior::Prefix(b"baozi"),
            )],
            ImportConfigOverlay::default().with_detection_options(
                DetectionOptions::new(budget).expect("bounded detector budget"),
            ),
        );
        let failure = operation_failure(
            request
                .read_bytes(
                    AssetPath::new("asset.unknown").expect("valid source"),
                    b"baozi payload",
                    ImportOperationControl::default(),
                )
                .expect_err("an exhausted signature probe remains inconclusive"),
        );
        assert!(matches!(
            failure.cause(),
            ImportCause::Detection(DetectionFailure::NoSelection {
                had_match: false,
                had_inconclusive: true,
                had_fault: false,
            })
        ));
        assert_evidence(
            failure.detection_evidence(),
            &[(
                prefix_id,
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
            )],
        );
    }

    for budget in [5_u64, 6] {
        let request = compile_request(
            [TestImporter::successful(
                prefix_id,
                "prefix",
                DetectorBehavior::Prefix(b"baozi"),
            )],
            ImportConfigOverlay::default().with_detection_options(
                DetectionOptions::new(budget).expect("bounded detector budget"),
            ),
        );
        let report = request
            .read_bytes(
                AssetPath::new("asset.unknown").expect("valid source"),
                b"baozi payload",
                ImportOperationControl::default(),
            )
            .expect("an exact or larger probe reveals the signature");
        assert_eq!(report.format().id().as_str(), prefix_id);
        assert_evidence(
            std::slice::from_ref(report.selected_detection()),
            &[(prefix_id, DetectionOutcome::Match(ReadConfidence::Certain))],
        );
    }
}

#[derive(Debug, Clone, Copy)]
enum TerminalCase {
    Parse,
    AuthoringRejection,
    Cancellation,
    Publication,
}

#[test]
fn actual_detection_call_order_survives_post_selection_failures_without_publication() {
    let selected_id = "dev.baozi.detect.terminal.selected";
    let contender_id = "dev.baozi.detect.terminal.contender";
    let full_evidence = vec![
        (FAULT_ID, DetectionOutcome::fault("detector fault")),
        (
            INCONCLUSIVE_ID,
            DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
        ),
        (NO_MATCH_ID, DetectionOutcome::NoMatch),
        (
            contender_id,
            DetectionOutcome::Match(ReadConfidence::Likely),
        ),
        (
            selected_id,
            DetectionOutcome::Match(ReadConfidence::Certain),
        ),
    ];

    for (source, selection, expected_evidence, expected_calls) in [
        (
            "asset.unhinted",
            FormatSelection::Automatic,
            full_evidence,
            [1, 1, 1, 1, 1],
        ),
        (
            "asset.selected",
            FormatSelection::Automatic,
            vec![(
                selected_id,
                DetectionOutcome::Match(ReadConfidence::Certain),
            )],
            [1, 0, 0, 0, 0],
        ),
        (
            "asset.unhinted",
            FormatSelection::Preferred(format_id(selected_id)),
            vec![(
                selected_id,
                DetectionOutcome::Match(ReadConfidence::Certain),
            )],
            [1, 0, 0, 0, 0],
        ),
        (
            "asset.unhinted",
            FormatSelection::Preferred(format_id(NO_MATCH_ID)),
            vec![
                (NO_MATCH_ID, DetectionOutcome::NoMatch),
                (FAULT_ID, DetectionOutcome::fault("detector fault")),
                (
                    INCONCLUSIVE_ID,
                    DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
                ),
                (
                    contender_id,
                    DetectionOutcome::Match(ReadConfidence::Likely),
                ),
                (
                    selected_id,
                    DetectionOutcome::Match(ReadConfidence::Certain),
                ),
            ],
            [1, 1, 1, 1, 1],
        ),
    ] {
        for terminal_case in [
            TerminalCase::Parse,
            TerminalCase::AuthoringRejection,
            TerminalCase::Cancellation,
            TerminalCase::Publication,
        ] {
            let cancellation = CancellationToken::new();
            let parser = match terminal_case {
                TerminalCase::Parse => ParseBehavior::FormatFailure,
                TerminalCase::AuthoringRejection => ParseBehavior::RejectedScene,
                TerminalCase::Cancellation => ParseBehavior::Cancel(cancellation.clone()),
                TerminalCase::Publication => ParseBehavior::Success,
            };
            let calls: [Arc<AtomicUsize>; 5] =
                std::array::from_fn(|_| Arc::new(AtomicUsize::new(0)));
            let request = compile_request(
                [
                    TestImporter::successful(
                        selected_id,
                        "selected",
                        DetectorBehavior::Match(ReadConfidence::Certain),
                    )
                    .with_detector_calls(Arc::clone(&calls[0]))
                    .with_parser(parser),
                    TestImporter::successful(NO_MATCH_ID, "nomatch", DetectorBehavior::NoMatch)
                        .with_detector_calls(Arc::clone(&calls[1])),
                    TestImporter::successful(
                        INCONCLUSIVE_ID,
                        "inconclusive",
                        DetectorBehavior::Inconclusive,
                    )
                    .with_detector_calls(Arc::clone(&calls[2])),
                    TestImporter::successful(
                        FAULT_ID,
                        "fault",
                        DetectorBehavior::Fault("detector fault"),
                    )
                    .with_detector_calls(Arc::clone(&calls[3])),
                    TestImporter::successful(
                        contender_id,
                        "contender",
                        DetectorBehavior::Match(ReadConfidence::Likely),
                    )
                    .with_detector_calls(Arc::clone(&calls[4])),
                ],
                ImportConfigOverlay::default().with_format_selection(selection.clone()),
            );
            let control = match terminal_case {
                TerminalCase::Cancellation => {
                    ImportOperationControl::default().with_cancellation(cancellation)
                }
                TerminalCase::Publication => ImportOperationControl::default()
                    .with_progress_observer(
                        |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                            if event.phase() == ImportProgressPhase::Finalize {
                                ProgressDecision::Cancel
                            } else {
                                ProgressDecision::Continue
                            }
                        },
                    ),
                TerminalCase::Parse | TerminalCase::AuthoringRejection => {
                    ImportOperationControl::default()
                }
            };
            let failure = operation_failure(
                request
                    .read_bytes(
                        AssetPath::new(source).expect("valid source"),
                        b"primary",
                        control,
                    )
                    .expect_err(
                        "the injected post-selection terminal branch must not publish a Scene",
                    ),
            );

            assert_eq!(
                failure.selected_format().map(FormatId::as_str),
                Some(selected_id),
                "selected format for {selection:?}, {source} and {terminal_case:?}"
            );
            assert_evidence(failure.detection_evidence(), &expected_evidence);
            assert_eq!(
                calls
                    .each_ref()
                    .map(|counter| counter.load(Ordering::Relaxed)),
                expected_calls,
                "actual detector calls for {selection:?}, {source} and {terminal_case:?}"
            );
            let ImportTerminalCause::Failure(terminal) = failure.resource_usage().terminal_cause()
            else {
                panic!("a failed selected import must not publish a canonical Scene");
            };

            let expected_phase = match terminal_case {
                TerminalCase::Parse
                | TerminalCase::AuthoringRejection
                | TerminalCase::Cancellation => ImportPhase::SelectionCompleted,
                TerminalCase::Publication => ImportPhase::Validated,
            };
            assert_eq!(failure.last_completed().phase(), expected_phase);
            match terminal_case {
                TerminalCase::Parse => {
                    let ImportCause::Format(envelope) = failure.cause() else {
                        panic!("expected format-owned parser failure");
                    };
                    assert_eq!(envelope.code(), "test.detection.parser_failure");
                }
                TerminalCase::AuthoringRejection => {
                    assert!(matches!(
                        failure.cause(),
                        ImportCause::SceneValidation(SceneValidationError::ParentOutOfRange {
                            node: 1,
                            parent: 2,
                            node_count: 2,
                        })
                    ));
                    assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
                }
                TerminalCase::Cancellation | TerminalCase::Publication => {
                    assert!(matches!(failure.cause(), ImportCause::Scope(_)));
                }
            }
        }
    }
}
