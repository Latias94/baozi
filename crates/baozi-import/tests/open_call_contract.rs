mod support;

use std::io::Cursor;
use std::sync::Mutex;

use baozi_core::FormatId;
use baozi_import::{
    CompiledOptions, DependencyRequirement, DependencyRoleId, DetectionOutcome, DetectionResult,
    DetectionScope, Format, FormatDescriptor, FormatEncoding, ImportCause, ImportConfigOverlay,
    ImportDimension, ImportFailure, ImportOperationControl, ImportPlan, ImportReport,
    ImportRequest, NoFormatOptions, OptionCompileError, OptionCompileLimits, ParseContext,
    ParseResult, Probe, ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope,
    RegistryBuilder, ResourceLimitsOverlay, ScopeAbortCause, TrustedExtensionBoundary,
};
use baozi_io::{
    AssetIo, AssetLength, AssetOpenError, AssetOpenErrorKind, AssetOpenStage, AssetPath,
    AuthorityDomain, OpenedAsset,
};
use baozi_operation::{CancellationToken, ControlCause, CounterClass, LedgerCause};

const PRIMARY: &str = "primary.open-work";
const DEPENDENCY: &str = "sidecar.bin";

struct TestImporter {
    dependency: bool,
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
        let builder = FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.open-work").unwrap(),
            "Open Work Contract",
        )
        .extensions(["open-work"])
        .encoding(FormatEncoding::Binary);
        let builder = if self.dependency {
            builder.dependency_roles([(
                DependencyRoleId::new("test.sidecar").unwrap(),
                DependencyRequirement::Required,
            )])
        } else {
            builder
        };
        builder.build().unwrap()
    }

    fn detect(
        &self,
        _probe: &Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        if self.dependency {
            let role = DependencyRoleId::new("test.sidecar").unwrap();
            // Both references authorize; the physical cache must open only once.
            for _ in 0..2 {
                let dependency = support::required_root_dependency(context, &role, DEPENDENCY)?;
                assert_eq!(dependency.bytes(), b"payload");
            }
        }
        support::submit_minimal_scene(context)
    }
}

enum Behavior {
    Return,
    OpenError,
    OpenPanic,
    WrongIdentity,
}

struct TestIo {
    domain: AuthorityDomain,
    selected_path: &'static str,
    behavior: Behavior,
    calls: Mutex<Vec<(&'static str, String)>>,
}

impl TestIo {
    fn new(dependency: bool, behavior: Behavior) -> Self {
        Self {
            domain: AuthorityDomain::new(),
            selected_path: if dependency { DEPENDENCY } else { PRIMARY },
            behavior,
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls_for(&self, action: &str, path: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(kind, requested)| *kind == action && requested == path)
            .count()
    }
}

impl AssetIo for TestIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.domain.clone()
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        self.calls.lock().unwrap().push(("open", path.to_string()));
        let mut domain = self.domain.clone();
        if path.as_str() == self.selected_path {
            match self.behavior {
                Behavior::OpenError => {
                    return Err(AssetOpenError::new(
                        AssetOpenStage::Open,
                        AssetOpenErrorKind::NotFound,
                    ));
                }
                Behavior::OpenPanic => panic!("open panic"),
                Behavior::WrongIdentity => domain = AuthorityDomain::new(),
                _ => {}
            }
        }
        Ok(OpenedAsset::new(
            domain,
            path.clone(),
            Cursor::new(b"payload"),
            Some(AssetLength::Exact(7)),
        ))
    }
}

fn request(dependency: bool) -> ImportPlan {
    request_with_limits(dependency, ResourceLimitsOverlay::default())
}

fn request_with_limits(dependency: bool, limits: ResourceLimitsOverlay) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry.register(TestImporter { dependency }).unwrap();
    registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(
            &ImportRequest::new().with_caller_layer(baozi_import::ImportRequestLayer::new(
                ImportConfigOverlay::default().with_resource_limits(limits),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap()
}

#[allow(
    clippy::result_large_err,
    reason = "contract tests inspect complete terminal evidence without changing its owner"
)]
fn run(
    dependency: bool,
    io: &TestIo,
    control: ImportOperationControl,
) -> Result<ImportReport, ImportFailure> {
    request(dependency)
        .read_asset(io, AssetPath::new(PRIMARY).unwrap(), control)
        .map_err(|error| error.into_operation_failure().unwrap())
}

fn extension_code(failure: &ImportFailure) -> &'static str {
    match failure.cause() {
        ImportCause::TrustedExtension {
            boundary: TrustedExtensionBoundary::AssetIo,
            code,
        } => code,
        ImportCause::Scope(abort) => match abort.cause() {
            ScopeAbortCause::TrustedExtension {
                boundary: TrustedExtensionBoundary::AssetIo,
                code,
            } => code,
            cause => panic!("unexpected scope failure: {cause:?}"),
        },
        cause => panic!("unexpected import failure: {cause:?}"),
    }
}

#[test]
fn primary_and_dependency_cache_hits_do_not_repeat_backend_calls() {
    for dependency in [false, true] {
        let io = TestIo::new(dependency, Behavior::Return);
        let report = run(dependency, &io, ImportOperationControl::default()).unwrap();
        assert_eq!(io.calls_for("open", PRIMARY), 1);
        assert_eq!(io.calls_for("open", DEPENDENCY), usize::from(dependency));
        assert!(report.resource_usage().consumed_work() > 0);
    }
}

#[test]
fn open_attempt_limit_is_admitted_before_either_backend_entry() {
    for dependency in [false, true] {
        let io = TestIo::new(dependency, Behavior::Return);
        let mut limits = ResourceLimitsOverlay::default();
        limits.max_open_assets = Some(u64::from(dependency));
        let failure = request_with_limits(dependency, limits)
            .read_asset(
                &io,
                AssetPath::new(PRIMARY).unwrap(),
                ImportOperationControl::default(),
            )
            .unwrap_err()
            .into_operation_failure()
            .unwrap();
        assert_eq!(io.calls_for("open", io.selected_path), 0);
        let ImportCause::Scope(abort) = failure.cause() else {
            panic!("expected open-attempt admission failure");
        };
        assert!(matches!(
            abort.cause(),
            ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                class: CounterClass::Attempted,
                dimension: ImportDimension::AssetOpen,
                ..
            })
        ));
        assert_eq!(io.calls_for("open", PRIMARY), usize::from(dependency));
    }
}

#[test]
fn normal_open_errors_complete_work_and_panics_leave_only_attempted_work() {
    for dependency in [false, true] {
        let returned = TestIo::new(dependency, Behavior::OpenError);
        let panicked = TestIo::new(dependency, Behavior::OpenPanic);
        let returned = run(dependency, &returned, ImportOperationControl::default()).unwrap_err();
        let panicked = run(dependency, &panicked, ImportOperationControl::default()).unwrap_err();
        let ImportCause::Scope(abort) = returned.cause() else {
            panic!("expected original open error");
        };
        assert!(matches!(abort.cause(), ScopeAbortCause::AssetOpen(cause)
            if cause.kind() == AssetOpenErrorKind::NotFound));
        assert_eq!(
            extension_code(&panicked),
            if dependency {
                "asset-open-panicked"
            } else {
                "primary-open-panicked"
            }
        );
        for (failure, completed) in [(&returned, true), (&panicked, false)] {
            let work = failure.resource_usage();
            if completed {
                assert_eq!(work.attempted_work(), work.consumed_work());
            } else {
                assert_eq!(work.attempted_work() - work.consumed_work(), 1);
            }
        }
    }
}

#[test]
fn cancellation_before_entry_precedes_open() {
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let io = TestIo::new(false, Behavior::Return);
    let failure = run(
        false,
        &io,
        ImportOperationControl::default().with_cancellation(cancellation),
    )
    .unwrap_err();
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("expected cancellation");
    };
    assert!(matches!(
        abort.cause(),
        ScopeAbortCause::Control(ControlCause::Cancelled { .. })
    ));
    assert_eq!(io.calls_for("open", io.selected_path), 0);
}

#[test]
fn returned_object_identity_is_checked_after_completing_the_open_call() {
    for dependency in [false, true] {
        let io = TestIo::new(dependency, Behavior::WrongIdentity);
        let failure = run(dependency, &io, ImportOperationControl::default()).unwrap_err();
        assert_eq!(
            extension_code(&failure),
            if dependency {
                "opened-object-identity-mismatch"
            } else {
                "primary-open-identity-mismatch"
            }
        );
        let work = failure.resource_usage();
        assert_eq!(work.attempted_work(), work.consumed_work());
        assert_eq!(io.calls_for("open", io.selected_path), 1);
    }
}
