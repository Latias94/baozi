use super::*;

mod directory;
mod populations;
use baozi_import::{
    CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor,
    ImportCause, ImportConfigOverlay, ImportDimension, ImportFailure, ImportLossKind,
    ImportOperationControl, ImportRequest, ImportRequestLayer, ImportTerminalFailureClass,
    LossPolicy, MetadataOwnerRef, MetadataValueRef, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, Probe, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, ResourceLimits, ResourceLimitsOverlay,
    SceneSnapshotLimits, ScopeAbortCause, SourceObjectLocatorRef,
};
use baozi_io::{AssetPath, MemoryAssetIo};
use baozi_operation::{CancellationToken, ControlCause};
use base64::Engine as _;
use std::{
    cell::RefCell,
    marker::PhantomData,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering as AtomicOrdering},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ComparisonSite {
    Direct,
    ExtrasSort,
    RunSort,
    RunDedup,
    DirectoryInit,
    DirectoryRegister,
    OrdinalTransfer,
    SourceDependencies,
}

struct CompletionProbe {
    site: ComparisonSite,
    completed: [usize; 8],
    directory_covered: usize,
    directory_queries: usize,
    directory_query_work: u64,
    cancel_on: Option<(ComparisonSite, usize, CancellationToken)>,
    panic_on: Option<(ComparisonSite, usize)>,
    cancel_before_directory_publication: Option<CancellationToken>,
}

thread_local! {
    static COMPLETION_PROBE: RefCell<Option<CompletionProbe>> = const { RefCell::new(None) };
}

// Keep the test-only hook scoped to the invoking import thread, including unwind cleanup.
struct CompletionGuard(PhantomData<Rc<()>>);

impl CompletionGuard {
    fn new(cancel_on: Option<(ComparisonSite, usize, CancellationToken)>) -> Self {
        COMPLETION_PROBE.with(|slot| {
            let mut slot = slot.borrow_mut();
            assert!(slot.is_none());
            *slot = Some(CompletionProbe {
                site: ComparisonSite::Direct,
                completed: [0; 8],
                directory_covered: 0,
                directory_queries: 0,
                directory_query_work: 0,
                cancel_on,
                panic_on: None,
                cancel_before_directory_publication: None,
            });
        });
        Self(PhantomData)
    }

    fn finish(self) -> CompletionProbe {
        COMPLETION_PROBE.with(|slot| slot.borrow_mut().take().unwrap())
    }
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        let probe = COMPLETION_PROBE.with(|slot| slot.borrow_mut().take());
        drop(probe);
    }
}

pub(super) fn comparison_scope(site: ComparisonSite) {
    COMPLETION_PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.site = site;
        }
    });
}

pub(super) fn comparison_completed() {
    let site = COMPLETION_PROBE.with(|slot| slot.borrow().as_ref().map(|probe| probe.site));
    if let Some(site) = site {
        completed_at(site);
    }
}

pub(super) fn ordinal_transferred() {
    completed_at(ComparisonSite::OrdinalTransfer);
}

pub(super) fn dependencies_associated() {
    completed_at(ComparisonSite::SourceDependencies);
}

pub(super) fn directory_initialized() {
    completed_at(ComparisonSite::DirectoryInit);
}

pub(super) fn directory_registered() {
    completed_at(ComparisonSite::DirectoryRegister);
}

pub(super) fn before_directory_publication() {
    let token = COMPLETION_PROBE.with(|slot| {
        slot.borrow_mut()
            .as_mut()
            .and_then(|probe| probe.cancel_before_directory_publication.take())
    });
    if let Some(token) = token {
        token.cancel();
    }
}

pub(super) fn directory_range_covered() {
    COMPLETION_PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.directory_covered += 1;
        }
    });
}

pub(super) fn directory_query_completed(query_work: u64) {
    COMPLETION_PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.directory_queries += 1;
            probe.directory_query_work += query_work;
        }
    });
}

fn completed_at(completed_site: ComparisonSite) {
    let (token, panic) = COMPLETION_PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(probe) = slot.as_mut() else {
            return (None, false);
        };
        probe.completed[completed_site as usize] += 1;
        let completed = probe.completed[completed_site as usize];
        let token = if probe
            .cancel_on
            .as_ref()
            .is_some_and(|(site, count, _)| *site == completed_site && *count == completed)
        {
            probe.cancel_on.take().map(|(_, _, token)| token)
        } else {
            None
        };
        (token, probe.panic_on == Some((completed_site, completed)))
    });
    if let Some(token) = token {
        token.cancel();
    }
    assert!(
        !panic,
        "interrupt directory construction before publication"
    );
}

type ComparisonAction = for<'session> fn(
    &mut ParseContext<'session, '_>,
    &AtomicUsize,
    &CancellationToken,
) -> Result<()>;

const PROBE_STOP: &str = "profile-comparison-probe-stop";

struct ComparisonProbe {
    action: ComparisonAction,
    physical: Arc<AtomicUsize>,
    token: CancellationToken,
}

impl Format for ComparisonProbe {
    type Options = NoFormatOptions;

    fn descriptor(&self) -> FormatDescriptor {
        crate::format_descriptor()
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> std::result::Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn detect(
        &self,
        _: &Probe<'_>,
        _: &ReadHint,
        _: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        match (self.action)(context, &self.physical, &self.token) {
            Ok(()) => Err(context.format_failure(GltfFailure::internal(PROBE_STOP))),
            Err(ContentError::Scope(failure)) => Err(failure),
            Err(ContentError::Format(failure)) => Err(context.format_failure(failure)),
        }
    }
}

struct Observation {
    failure: ImportFailure,
    physical: usize,
    completed: [usize; 8],
    directory_covered: usize,
    directory_queries: usize,
    directory_query_work: u64,
}

impl Observation {
    fn comparisons(&self) -> u64 {
        [
            ComparisonSite::Direct,
            ComparisonSite::ExtrasSort,
            ComparisonSite::RunSort,
            ComparisonSite::RunDedup,
        ]
        .into_iter()
        .map(|site| self.completed[site as usize] as u64)
        .sum()
    }
}

fn run(
    action: ComparisonAction,
    max_work: Option<u64>,
    cancel_on: Option<(ComparisonSite, usize)>,
    primary: &[u8],
) -> Observation {
    let mut limits = ResourceLimits::default();
    if let Some(max_work) = max_work {
        limits.max_work_units = max_work;
    }
    run_with_assets(action, limits, cancel_on, primary, &[])
}

fn run_with_assets(
    action: ComparisonAction,
    limits: ResourceLimits,
    cancel_on: Option<(ComparisonSite, usize)>,
    primary: &[u8],
    assets: &[(&str, &[u8])],
) -> Observation {
    let physical = Arc::new(AtomicUsize::new(0));
    let token = CancellationToken::new();
    let guard = CompletionGuard::new(cancel_on.map(|(site, count)| (site, count, token.clone())));
    let mut registry = RegistryBuilder::new();
    registry
        .register(ComparisonProbe {
            action,
            physical: Arc::clone(&physical),
            token: token.clone(),
        })
        .unwrap();
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default()
            .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
            .with_loss_policy(
                LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
            ),
    ));
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    let io = MemoryAssetIo::new();
    let path = AssetPath::new("profile.gltf").unwrap();
    io.try_insert(path.clone(), Arc::<[u8]>::from(primary))
        .unwrap();
    for &(path, bytes) in assets {
        io.try_insert(AssetPath::new(path).unwrap(), Arc::<[u8]>::from(bytes))
            .unwrap();
    }
    let failure = plan
        .read_asset(
            &io,
            path,
            ImportOperationControl::default().with_cancellation(token),
        )
        .expect_err("the probe stops before submission and retains the real parser ledger")
        .into_operation_failure()
        .unwrap();
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    let population = guard.finish();
    Observation {
        failure,
        physical: physical.load(AtomicOrdering::Relaxed),
        completed: population.completed,
        directory_covered: population.directory_covered,
        directory_queries: population.directory_queries,
        directory_query_work: population.directory_query_work,
    }
}

fn counts(failure: &ImportFailure) -> (u64, u64) {
    let row = failure
        .ledger()
        .dimension(ImportDimension::WorkUnits)
        .unwrap();
    (row.attempted(), row.consumed())
}

fn assert_cancelled(failure: &ImportFailure) {
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled { .. }))));
}

fn assert_ledger_denial(failure: &ImportFailure) {
    match failure.cause() {
        ImportCause::Scope(abort) => {
            assert!(matches!(abort.cause(), ScopeAbortCause::Ledger(_)));
        }
        ImportCause::OperationTerminal(terminal) => {
            assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
        }
        cause => panic!("expected work admission failure, got {cause:?}"),
    }
}

fn baseline() -> u64 {
    let observation = run(|_, _, _| Ok(()), None, None, b"{}");
    assert!(matches!(
        observation.failure.cause(),
        ImportCause::Format(_)
    ));
    let (attempted, consumed) = counts(&observation.failure);
    assert!(consumed <= attempted);
    attempted
}

fn non_format_baseline() -> u64 {
    let observation = run(
        |ctx, _, token| {
            token.cancel();
            ctx.poll()?;
            Ok(())
        },
        None,
        None,
        b"{}",
    );
    assert_cancelled(&observation.failure);
    let (attempted, consumed) = counts(&observation.failure);
    assert!(consumed <= attempted);
    // Ledger/control stops do not construct the terminal format evidence in baseline().
    attempted
}

fn panic_baseline() -> u64 {
    let observation = run(
        |_, _, _| panic!("interrupt a comparison after admission but before normal return"),
        None,
        None,
        b"{}",
    );
    assert!(matches!(
        observation.failure.cause(),
        ImportCause::TrustedExtension {
            code: "importer-panicked",
            ..
        }
    ));
    let (attempted, consumed) = counts(&observation.failure);
    assert!(consumed <= attempted);
    attempted
}

fn ordinal_run<'session>(
    ctx: &mut ParseContext<'session, '_>,
    ordinals: &[usize],
) -> Result<OwnerSourceRun<'session>> {
    let mut run = OwnerSourceRun::new(ctx)?;
    for &ordinal in ordinals {
        ctx.push(&mut run.ordinals, SelectedEntryOrdinal(ordinal))?;
    }
    run.owner = (!ordinals.is_empty()).then_some(ProfileOwner::Scene);
    Ok(run)
}

fn relation(profile: &SelectedSourceProfile<'_>) -> Vec<(ProfileOwner, SourceEntityId)> {
    assert!(profile.finished);
    profile
        .directory
        .as_ref()
        .expect("a finished profile publishes its directory")
        .ranges
        .as_slice()
        .iter()
        .filter(|&&index| index != usize::MAX)
        .map(|&index| &profile.owners.as_slice()[index])
        .flat_map(|range| {
            profile.ordinals.as_slice()[range.start..range.start + range.length]
                .iter()
                .map(move |ordinal| (range.owner, profile.entries()[ordinal.0].id))
        })
        .collect()
}

fn owner_identities(
    ctx: &mut ParseContext<'_, '_>,
    profile: &SelectedSourceProfile<'_>,
    owner: ProfileOwner,
) -> Result<Vec<SourceEntityId>> {
    profile
        .for_owner(ctx, owner)?
        .iter()
        .map(|&ordinal| profile.source(ctx, ordinal).map(|source| source.id))
        .collect()
}

fn numeric_comparisons(
    ctx: &mut ParseContext<'_, '_>,
    physical: &AtomicUsize,
    _: &CancellationToken,
) -> Result<()> {
    let _storage = ordinal_run(ctx, &[0; 16])?;

    {
        let mut work = ProfileComparisonWork::new(ctx);
        for value in 0..8 {
            work.compare(|| {
                physical.fetch_add(1, AtomicOrdering::Relaxed);
                value.cmp(&3)
            })?;
        }
        Ok(())
    }
}

#[test]
fn denied_current_comparison_never_runs_and_records_only_the_actual_prefix() {
    let before = non_format_baseline();
    for allowed in [0, 3] {
        let observation = run(numeric_comparisons, Some(before + allowed), None, b"{}");
        assert_ledger_denial(&observation.failure);
        assert_eq!(observation.physical as u64, allowed);
        assert_eq!(observation.comparisons(), allowed);
        assert_eq!(counts(&observation.failure).0, before + allowed + 1);
    }
    let actual_sort = run(order_long_run, Some(before + 3), None, b"{}");
    assert_ledger_denial(&actual_sort.failure);
    assert_eq!(actual_sort.completed[ComparisonSite::RunSort as usize], 3);
    assert_eq!(actual_sort.completed[ComparisonSite::RunDedup as usize], 0);
    assert_eq!(counts(&actual_sort.failure).0, before + 4);
}

#[test]
fn known_error_closes_idle_scope_and_unwind_does_not_complete_the_interrupted_comparison() {
    let _format_before = baseline();
    let ordinary = run(
        |ctx, physical, _| {
            let _storage = ordinal_run(ctx, &[0; 16])?;

            {
                let mut work = ProfileComparisonWork::new(ctx);
                for _ in 0..3 {
                    work.compare(|| physical.fetch_add(1, AtomicOrdering::Relaxed))?;
                }

                Err(ContentError::Format(GltfFailure::internal(PROBE_STOP)))
            }
        },
        None,
        None,
        b"{}",
    );
    assert!(matches!(ordinary.failure.cause(), ImportCause::Format(_)));
    assert_eq!(ordinary.physical, 3);
    assert_eq!(ordinary.comparisons(), 3);

    let interrupted = run(
        |ctx, physical, _| {
            let _storage = ordinal_run(ctx, &[0; 16])?;

            {
                let mut work = ProfileComparisonWork::new(ctx);
                for _ in 0..3 {
                    work.compare(|| physical.fetch_add(1, AtomicOrdering::Relaxed))?;
                }
                work.compare::<()>(|| {
                    physical.fetch_add(1, AtomicOrdering::Relaxed);
                    panic!("interrupt a comparison after admission but before normal return");
                })?;
                Ok(())
            }
        },
        None,
        None,
        b"{}",
    );
    assert!(matches!(
        interrupted.failure.cause(),
        ImportCause::TrustedExtension {
            code: "importer-panicked",
            ..
        }
    ));
    assert_eq!(interrupted.physical, 4);
    assert_eq!(interrupted.comparisons(), 3);
    let _before = panic_baseline();
}

#[test]
fn completed_runs_preserve_the_literal_relation_and_reuse_charged_scratch() {
    let observation = run(
        |ctx, physical, _| {
            let map = GltfSourceMap::from_primary_for_test(ctx)?;
            let mut selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
            let mut ordinary = OwnerSourceRun::new(ctx)?;
            let suspended = OwnerSourceRun::new(ctx)?;
            let primitive_a = entity(SourceEntityKind::Primitive, Some(0), 1);
            let primitive_b = entity(SourceEntityKind::Primitive, Some(1), 0);
            let buffer = entity(SourceEntityKind::Buffer, None, 2);
            let view = entity(SourceEntityKind::BufferView, None, 1);
            let accessor = entity(SourceEntityKind::Accessor, None, 1);
            let expected = [
                (ProfileOwner::Scene, DOCUMENT),
                (ProfileOwner::SyntheticRoot, DOCUMENT),
                (ProfileOwner::Attribute(0), primitive_a),
                (ProfileOwner::Attribute(0), primitive_b),
                (ProfileOwner::Attribute(0), buffer),
                (ProfileOwner::Attribute(0), view),
                (ProfileOwner::Attribute(0), accessor),
                (ProfileOwner::Attribute(1), accessor),
            ];
            for (owner, candidates) in [
                (ProfileOwner::Attribute(1), &[accessor, accessor][..]),
                (ProfileOwner::Attribute(0), &[accessor, view, buffer, primitive_b, primitive_a, view, primitive_a][..]),
                (ProfileOwner::SyntheticRoot, &[DOCUMENT][..]),
                (ProfileOwner::Scene, &[DOCUMENT][..]),
            ] {
                for &source in candidates {
                    selected.link(ctx, &mut ordinary, owner, source)?;
                }
                let capacity = ordinary.ordinals.capacity();
                selected.complete_owner(ctx, &mut ordinary, owner)?;
                assert_eq!(ordinary.ordinals.capacity(), capacity);
                assert!(ordinary.ordinals.is_empty());
                assert_eq!(ordinary.owner, None);
            }
            assert!(!selected.finished);
            assert!(selected.directory.is_none());
            selected.finish(ctx, &ordinary, &suspended)?;
            assert_eq!(
                selected.owners.as_slice().iter().map(|range| range.owner).collect::<Vec<_>>(),
                [ProfileOwner::Attribute(1), ProfileOwner::Attribute(0), ProfileOwner::SyntheticRoot, ProfileOwner::Scene],
            );
            assert_eq!(selected.directory.as_ref().unwrap().ranges.as_slice(), &[3, 2, 1, 0]);
            assert_eq!(relation(&selected), expected);
            assert_eq!(selected.link_count(), expected.len());
            assert_eq!(selected.owners.len(), 4);
            assert_eq!(
                owner_identities(ctx, &selected, ProfileOwner::Attribute(0))?,
                [primitive_a, primitive_b, buffer, view, accessor]
            );
            assert_eq!(
                owner_identities(ctx, &selected, ProfileOwner::Scene)?,
                [DOCUMENT]
            );
            physical.store(1, AtomicOrdering::Relaxed);
            Ok(())
        },
        None,
        None,
        br#"{"meshes":[{"primitives":[{},{}]},{"primitives":[{}]}],"buffers":[{},{},{}],"bufferViews":[{},{}],"accessors":[{},{}]}"#,
    );
    assert!(matches!(
        observation.failure.cause(),
        ImportCause::Format(_)
    ));
    assert_eq!(observation.physical, 1);
    assert_eq!(
        observation.completed[ComparisonSite::OrdinalTransfer as usize],
        8
    );
    assert!(observation.completed[ComparisonSite::RunSort as usize] > 0);
    assert_eq!(
        observation.completed[ComparisonSite::DirectoryInit as usize],
        4
    );
    assert_eq!(
        observation.completed[ComparisonSite::DirectoryRegister as usize],
        4
    );
    let (attempted, consumed) = counts(&observation.failure);
    assert!(consumed <= attempted);
}

fn order_long_run(
    ctx: &mut ParseContext<'_, '_>,
    _: &AtomicUsize,
    _: &CancellationToken,
) -> Result<()> {
    let mut run = ordinal_run(ctx, &[0; 130])?;
    let capacity = run.ordinals.capacity();
    let result = run.order(ctx);
    assert!(result.is_err());
    assert_eq!(
        run.ordinals.len(),
        130,
        "cancelled dedup must not truncate its suffix"
    );
    assert_eq!(run.ordinals.capacity(), capacity);
    result
}

fn order_short_run(
    ctx: &mut ParseContext<'_, '_>,
    _: &AtomicUsize,
    _: &CancellationToken,
) -> Result<()> {
    let mut run = ordinal_run(ctx, &[0; 2])?;
    let capacity = run.ordinals.capacity();
    let result = run.order(ctx);
    assert!(result.is_err());
    assert_eq!(
        run.ordinals.len(),
        2,
        "scope-exit cancellation precedes truncation"
    );
    assert_eq!(run.ordinals.capacity(), capacity);
    result
}

#[test]
fn actual_sort_and_dedup_cancel_within_64_comparisons_and_at_short_scope_exits() {
    let before = non_format_baseline();
    for (action, at_poll) in [
        (order_long_run as ComparisonAction, 64),
        (order_short_run as ComparisonAction, 1),
    ] {
        for site in [ComparisonSite::RunSort, ComparisonSite::RunDedup] {
            let observation = run(action, None, Some((site, 1)), b"{}");
            assert_cancelled(&observation.failure);
            assert!((1..=at_poll).contains(&observation.completed[site as usize]));
            if site == ComparisonSite::RunSort {
                assert_eq!(observation.completed[ComparisonSite::RunDedup as usize], 0);
            }
            let _expected = before + observation.comparisons();
        }
    }
}

#[test]
fn empty_singleton_order_has_no_comparison_work_and_still_observes_entry_cancellation() {
    let before = baseline();
    let observation = run(
        |ctx, _, _| {
            for input in [&[][..], &[0][..]] {
                let mut run = ordinal_run(ctx, input)?;
                let capacity = run.ordinals.capacity();
                run.order(ctx)?;
                assert_eq!(run.ordinals.len(), input.len());
                assert_eq!(run.ordinals.capacity(), capacity);
            }
            Ok(())
        },
        None,
        None,
        b"{}",
    );
    assert!(matches!(
        observation.failure.cause(),
        ImportCause::Format(_)
    ));
    assert_eq!(observation.comparisons(), 0);
    assert_eq!(counts(&observation.failure).0, before);

    fn cancel_empty(
        ctx: &mut ParseContext<'_, '_>,
        _: &AtomicUsize,
        token: &CancellationToken,
    ) -> Result<()> {
        let mut run = ordinal_run(ctx, &[])?;
        token.cancel();
        run.order(ctx)
    }
    fn cancel_singleton(
        ctx: &mut ParseContext<'_, '_>,
        _: &AtomicUsize,
        token: &CancellationToken,
    ) -> Result<()> {
        let mut run = ordinal_run(ctx, &[0])?;
        token.cancel();
        run.order(ctx)
    }
    let before = non_format_baseline();
    for action in [cancel_empty as ComparisonAction, cancel_singleton] {
        let observation = run(action, None, None, b"{}");
        assert_cancelled(&observation.failure);
        assert_eq!(observation.comparisons(), 0);
        assert_eq!(counts(&observation.failure).0, before);
    }
}

#[test]
fn duplicate_completed_owners_and_unfinished_runs_never_authorize_lookup() {
    // A rejected parser child closes its execution channel. Each independent fault
    // needs a fresh import, and its original error must reach the format boundary.
    for (case, registrations) in [
        ("unfinished", 0),
        ("unfinished-lookup", 0),
        ("duplicate", 2),
    ] {
        let primary = serde_json::to_vec(&serde_json::json!({"case": case})).unwrap();
        let observation = run(
            |ctx, physical, _| {
                let case: serde_json::Value = serde_json::from_slice(ctx.primary_bytes()).unwrap();
                let map = GltfSourceMap::from_primary_for_test(ctx)?;
                let mut selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
                let mut ordinary = OwnerSourceRun::new(ctx)?;
                let mut suspended = OwnerSourceRun::new(ctx)?;
                selected.link(ctx, &mut suspended, ProfileOwner::Sampler(0), DOCUMENT)?;
                let error = match case["case"].as_str().unwrap() {
                    "unfinished" => selected
                        .finish(ctx, &ordinary, &suspended)
                        .expect_err("a suspended owner prevents finalization"),
                    "unfinished-lookup" => {
                        selected.link(ctx, &mut ordinary, ProfileOwner::Scene, DOCUMENT)?;
                        selected.complete_owner(ctx, &mut ordinary, ProfileOwner::Scene)?;
                        selected
                            .for_owner(ctx, ProfileOwner::Scene)
                            .expect_err("an unfinished directory never authorizes lookup")
                    }
                    "duplicate" => {
                        selected.complete_owner(ctx, &mut suspended, ProfileOwner::Sampler(0))?;
                        for _ in 0..2 {
                            selected.link(ctx, &mut ordinary, ProfileOwner::Scene, DOCUMENT)?;
                            selected.complete_owner(ctx, &mut ordinary, ProfileOwner::Scene)?;
                        }
                        let original_ranges = selected
                            .owners
                            .as_slice()
                            .iter()
                            .map(|range| (range.owner, range.start, range.length))
                            .collect::<Vec<_>>();
                        let original_ordinals = selected.ordinals.as_slice().to_vec();
                        let error = selected
                            .finish(ctx, &ordinary, &suspended)
                            .expect_err("a completed owner may not recur");
                        assert_eq!(
                            selected
                                .owners
                                .as_slice()
                                .iter()
                                .map(|range| (range.owner, range.start, range.length))
                                .collect::<Vec<_>>(),
                            original_ranges
                        );
                        assert_eq!(selected.ordinals.as_slice(), original_ordinals.as_slice());
                        error
                    }
                    _ => panic!("known owner-rejection fixture"),
                };
                assert!(!selected.finished);
                assert!(selected.directory.is_none());
                if case["case"] == "duplicate" {
                    assert_eq!(error.to_string(), "glTF source owner was completed twice");
                }
                physical.store(1, AtomicOrdering::Relaxed);
                Err(error)
            },
            None,
            None,
            &primary,
        );
        assert!(
            matches!(observation.failure.cause(), ImportCause::Format(_)),
            "{case}: {:?}",
            observation.failure.cause(),
        );
        assert_eq!(observation.physical, 1, "{case}");
        assert_eq!(
            observation.completed[ComparisonSite::DirectoryInit as usize],
            if case == "duplicate" { 2 } else { 0 },
            "{case}",
        );
        assert_eq!(
            observation.completed[ComparisonSite::DirectoryRegister as usize],
            registrations,
            "{case}",
        );
    }
}

#[test]
fn invalid_ranges_uncovered_transfers_and_unadmitted_ordinals_are_rejected() {
    for case in [
        "empty-range",
        "gap-range",
        "oversized-range",
        "overflow-range",
        "uncovered-ordinals",
        "overlapping-ranges",
        "invalid-transfer",
        "invalid-source",
        "invalid-translation",
        "usize-source-index-overflow",
        "u32-source-index-overflow",
    ] {
        let primary = serde_json::to_vec(&serde_json::json!({
            "case": case,
            "nodes": [{}, {}],
        }))
        .unwrap();
        let observation = run(
            |ctx, physical, _| {
                let case: serde_json::Value = serde_json::from_slice(ctx.primary_bytes()).unwrap();
                let case = case["case"].as_str().unwrap();
                let map = GltfSourceMap::from_primary_for_test(ctx)?;
                let mut selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
                let ordinary = OwnerSourceRun::new(ctx)?;
                let suspended = OwnerSourceRun::new(ctx)?;
                let error = match case {
                    "empty-range" | "gap-range" | "oversized-range" | "overflow-range" => {
                        let (start, length) = match case {
                            "empty-range" => (0, 0),
                            "gap-range" => (1, 1),
                            "oversized-range" => (0, 2),
                            _ => (usize::MAX, 1),
                        };
                        ctx.push(&mut selected.ordinals, SelectedEntryOrdinal(0))?;
                        ctx.push(
                            &mut selected.owners,
                            OwnerSourceRange {
                                owner: ProfileOwner::Scene,
                                start,
                                length,
                            },
                        )?;
                        selected
                            .finish(ctx, &ordinary, &suspended)
                            .expect_err("invalid retained owner range")
                    }
                    "uncovered-ordinals" => {
                        ctx.push(&mut selected.ordinals, SelectedEntryOrdinal(0))?;
                        selected
                            .finish(ctx, &ordinary, &suspended)
                            .expect_err("every retained ordinal belongs to a completed owner")
                    }
                    "overlapping-ranges" => {
                        ctx.extend(&mut selected.ordinals, &[SelectedEntryOrdinal(0); 2])?;
                        for owner in [ProfileOwner::Scene, ProfileOwner::SyntheticRoot] {
                            ctx.push(
                                &mut selected.owners,
                                OwnerSourceRange {
                                    owner,
                                    start: 0,
                                    length: 1,
                                },
                            )?;
                        }
                        selected
                            .finish(ctx, &ordinary, &suspended)
                            .expect_err("retained owner ranges may not overlap")
                    }
                    "invalid-transfer" => {
                        let mut invalid = ordinal_run(ctx, &[usize::MAX])?;
                        let error = selected
                            .complete_owner(ctx, &mut invalid, ProfileOwner::Scene)
                            .expect_err("only admitted ordinals can transfer");
                        assert!(selected.ordinals.is_empty());
                        assert!(selected.owners.is_empty());
                        error
                    }
                    "invalid-source" => selected
                        .source(ctx, SelectedEntryOrdinal(usize::MAX))
                        .map(|_| ())
                        .expect_err("only admitted ordinals resolve to sources"),
                    "invalid-translation" => selected
                        .ordinal_source_index(ctx, 1, SelectedEntryOrdinal(usize::MAX))
                        .expect_err("only admitted ordinals translate"),
                    "usize-source-index-overflow" | "u32-source-index-overflow" => {
                        let ordinal = selected
                            .required_ordinal(ctx, entity(SourceEntityKind::Node, None, 1))?;
                        let resource_count = if case == "usize-source-index-overflow" {
                            usize::MAX
                        } else {
                            u32::MAX as usize
                        };
                        selected
                            .ordinal_source_index(ctx, resource_count, ordinal)
                            .expect_err("translated source indices stay representable")
                    }
                    _ => panic!("known owner-range rejection fixture"),
                };
                assert!(!selected.finished);
                physical.store(1, AtomicOrdering::Relaxed);
                Err(error)
            },
            None,
            None,
            &primary,
        );
        assert!(
            matches!(observation.failure.cause(), ImportCause::Format(_)),
            "{case}: {:?}",
            observation.failure.cause(),
        );
        assert_eq!(observation.physical, 1, "{case}");
        assert_eq!(
            observation.completed[ComparisonSite::OrdinalTransfer as usize],
            0,
            "{case}",
        );
    }
}

fn pending_nodes<'session>(
    ctx: &mut ParseContext<'session, '_>,
) -> Result<(SelectedSourceProfile<'session>, OwnerSourceRun<'session>)> {
    let map = GltfSourceMap::from_primary_for_test(ctx)?;
    let selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
    let mut pending = OwnerSourceRun::new(ctx)?;
    for source in selected
        .entries()
        .iter()
        .filter(|source| source.id != DOCUMENT)
    {
        selected.link(ctx, &mut pending, ProfileOwner::Scene, source.id)?;
    }
    Ok((selected, pending))
}

fn transfer_nodes(
    ctx: &mut ParseContext<'_, '_>,
    _: &AtomicUsize,
    _: &CancellationToken,
) -> Result<()> {
    let (mut selected, mut pending) = pending_nodes(ctx)?;
    let length = pending.ordinals.len();
    let capacity = pending.ordinals.capacity();
    let result = selected.complete_owner(ctx, &mut pending, ProfileOwner::Scene);
    assert!(result.is_err());
    assert!((1..=length.min(64)).contains(&selected.ordinals.len()));
    assert!(selected.owners.is_empty());
    assert!(!selected.finished);
    assert_eq!(pending.ordinals.len(), length);
    assert_eq!(pending.ordinals.capacity(), capacity);
    result
}

#[test]
fn ordinal_transfer_cancellation_retains_only_its_actual_prefix_without_a_descriptor() {
    for length in [1, 130] {
        let primary = serde_json::to_vec(
            &serde_json::json!({ "nodes": vec![serde_json::json!({}); length] }),
        )
        .unwrap();
        let setup = run(
            |ctx, _, token| {
                let _pending = pending_nodes(ctx)?;
                token.cancel();
                ctx.poll()?;
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert_cancelled(&setup.failure);
        let observation = run(
            transfer_nodes,
            None,
            Some((ComparisonSite::OrdinalTransfer, 1)),
            &primary,
        );
        assert_cancelled(&observation.failure);
        let transferred = observation.completed[ComparisonSite::OrdinalTransfer as usize] as u64;
        assert!((1..=length.min(64) as u64).contains(&transferred));
        assert_eq!(
            observation.completed[ComparisonSite::OrdinalTransfer as usize] as u64,
            transferred
        );
        let _expected = counts(&setup.failure).0 + 2 + observation.comparisons() + transferred;

        if length > 64 {
            let limit = counts(&setup.failure).0 + 2 + observation.comparisons() + 3;
            let denied = run(
                |ctx, physical, token| {
                    let (mut selected, mut pending) = pending_nodes(ctx)?;
                    let error = selected
                        .complete_owner(ctx, &mut pending, ProfileOwner::Scene)
                        .expect_err("the next transfer must be denied before it runs");
                    physical.store(selected.ordinals.len(), AtomicOrdering::Relaxed);
                    assert!(selected.owners.is_empty());
                    assert!(!selected.finished);
                    token.cancel();
                    assert_eq!(ctx.poll().unwrap_err().to_string(), error.to_string());
                    Err(error)
                },
                Some(limit),
                None,
                &primary,
            );
            assert_ledger_denial(&denied.failure);
            assert_eq!(denied.physical, 3);
            assert_eq!(
                denied.completed[ComparisonSite::OrdinalTransfer as usize],
                3
            );
        }
    }
}

fn wide_reserved_document_run<'session>(
    ctx: &mut ParseContext<'session, '_>,
) -> Result<(SelectedSourceProfile<'session>, OwnerSourceRun<'session>)> {
    let map = GltfSourceMap::from_primary_for_test(ctx)?;
    let selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
    drop(map);
    let mut pending = OwnerSourceRun::new(ctx)?;
    ctx.reserve(&mut pending.ordinals, 16 * 1024)?;
    selected.link(ctx, &mut pending, ProfileOwner::Scene, DOCUMENT)?;
    assert_eq!(pending.ordinals.len(), 1);
    assert!(pending.ordinals.capacity() >= 16 * 1024);
    assert_eq!(selected.ordinals.capacity(), 0);
    assert_eq!(selected.owners.capacity(), 0);
    Ok((selected, pending))
}

#[test]
fn directory_storage_denial_follows_ordinal_reservation_before_any_transfer() {
    let reserved = run(
        |ctx, physical, token| {
            let (mut selected, _pending) = wide_reserved_document_run(ctx)?;
            ctx.reserve(&mut selected.ordinals, 1)?;
            physical.store(
                selected.ordinals.capacity() * std::mem::size_of::<SelectedEntryOrdinal>(),
                AtomicOrdering::Relaxed,
            );
            token.cancel();
            ctx.poll()?;
            Ok(())
        },
        None,
        None,
        b"{}",
    );
    assert_cancelled(&reserved.failure);
    assert!(reserved.physical > 0);
    assert_eq!(
        reserved.completed[ComparisonSite::OrdinalTransfer as usize],
        0
    );
    let limit = reserved.failure.ledger().peak_live_bytes();
    let scratch_baseline = reserved
        .failure
        .ledger()
        .dimension(ImportDimension::ScratchBytes)
        .unwrap()
        .peak_live_bytes();
    let primary_bytes = reserved
        .failure
        .ledger()
        .dimension(ImportDimension::PrimaryBytes)
        .unwrap()
        .peak_live_bytes();
    assert_eq!(limit, scratch_baseline + primary_bytes);

    let completed = run(
        |ctx, physical, token| {
            let (mut selected, mut pending) = wide_reserved_document_run(ctx)?;
            let capacity = pending.ordinals.capacity();
            selected.complete_owner(ctx, &mut pending, ProfileOwner::Scene)?;
            assert_eq!(selected.ordinals.as_slice(), &[SelectedEntryOrdinal(0)]);
            assert_eq!(selected.owners.len(), 1);
            assert!(!selected.finished);
            assert!(pending.ordinals.is_empty());
            assert_eq!(pending.ordinals.capacity(), capacity);
            physical.store(
                selected.owners.capacity() * std::mem::size_of::<OwnerSourceRange>(),
                AtomicOrdering::Relaxed,
            );
            token.cancel();
            ctx.poll()?;
            Ok(())
        },
        None,
        None,
        b"{}",
    );
    assert_cancelled(&completed.failure);
    assert_eq!(
        completed.completed[ComparisonSite::OrdinalTransfer as usize],
        1
    );
    assert!(completed.physical > 0);
    assert_eq!(
        completed.failure.ledger().peak_live_bytes(),
        limit + completed.physical as u64,
        "the measured frontier adds only the directory's actual retained capacity",
    );

    let mut limits = ResourceLimits::default();
    limits.max_live_bytes = limit;
    let denied = run_with_assets(
        |ctx, physical, token| {
            let (mut selected, mut pending) = wide_reserved_document_run(ctx)?;
            let capacity = pending.ordinals.capacity();
            let error = selected
                .complete_owner(ctx, &mut pending, ProfileOwner::Scene)
                .expect_err("directory storage must be denied after ordinal storage is admitted");
            assert!(matches!(error, ContentError::Scope(_)));
            assert!(selected.ordinals.capacity() > 0);
            assert!(selected.ordinals.is_empty());
            assert_eq!(selected.owners.capacity(), 0);
            assert!(selected.owners.is_empty());
            assert!(!selected.finished);
            assert_eq!(pending.owner, Some(ProfileOwner::Scene));
            assert_eq!(pending.ordinals.as_slice(), &[SelectedEntryOrdinal(0)]);
            assert_eq!(pending.ordinals.capacity(), capacity);
            physical.store(1, AtomicOrdering::Relaxed);
            token.cancel();
            Err(ctx
                .poll()
                .expect_err("the first storage denial must remain terminal")
                .into())
        },
        limits,
        None,
        b"{}",
        &[],
    );
    assert_eq!(denied.physical, 1);
    assert_eq!(
        denied.completed[ComparisonSite::OrdinalTransfer as usize],
        0
    );
    assert_eq!(denied.failure.ledger().peak_live_bytes(), limit);
    let ImportCause::Scope(abort) = denied.failure.cause() else {
        panic!("the storage denial must survive the later cancellation poll");
    };
    assert!(
        matches!(
            abort.cause(),
            ScopeAbortCause::Ledger(baozi_operation::LedgerCause::LimitExceeded {
                class: baozi_operation::CounterClass::Live,
                dimension: ImportDimension::ScratchBytes,
                value,
                limit: denied_limit,
            }) if *denied_limit == limit && *value == scratch_baseline + completed.physical as u64
        ),
        "cause={:?}, baseline={limit}, directory={}",
        abort.cause(),
        completed.physical,
    );
}

#[test]
fn empty_directory_finalization_observes_entry_cancellation() {
    let observation = run(
        |ctx, _, token| {
            let map = GltfSourceMap::from_primary_for_test(ctx)?;
            let mut selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
            let ordinary = OwnerSourceRun::new(ctx)?;
            let suspended = OwnerSourceRun::new(ctx)?;
            token.cancel();
            let result = selected.finish(ctx, &ordinary, &suspended);
            assert!(result.is_err());
            assert!(!selected.finished);
            result
        },
        None,
        None,
        b"{}",
    );
    assert_cancelled(&observation.failure);
    assert_eq!(observation.comparisons(), 0);
}

fn completed_nodes<'session>(
    ctx: &mut ParseContext<'session, '_>,
) -> Result<(
    SelectedSourceProfile<'session>,
    OwnerSourceRun<'session>,
    OwnerSourceRun<'session>,
)> {
    let map = GltfSourceMap::from_primary_for_test(ctx)?;
    let mut selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
    let mut ordinary = OwnerSourceRun::new(ctx)?;
    let suspended = OwnerSourceRun::new(ctx)?;
    for index in (1..selected.entries.len()).rev() {
        let source = selected.entries()[index].id;
        let owner = ProfileOwner::Node(baozi_import::authoring::NodeLocalId::new(
            source.source_index as u32,
        ));
        selected.link(ctx, &mut ordinary, owner, source)?;
        selected.complete_owner(ctx, &mut ordinary, owner)?;
    }
    Ok((selected, ordinary, suspended))
}

#[test]
fn directory_initialization_and_registration_observe_bounded_and_short_scope_cancellation() {
    for length in [2, 130] {
        let primary = serde_json::to_vec(
            &serde_json::json!({ "nodes": vec![serde_json::json!({}); length] }),
        )
        .unwrap();
        let setup = run(
            |ctx, _, token| {
                let _completed = completed_nodes(ctx)?;
                token.cancel();
                ctx.poll()?;
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert_cancelled(&setup.failure);
        for (site, cancel_after) in [
            (ComparisonSite::DirectoryInit, 1),
            (ComparisonSite::DirectoryInit, 64),
            (ComparisonSite::DirectoryInit, 65),
            (ComparisonSite::DirectoryInit, length),
            (ComparisonSite::DirectoryRegister, 1),
            (ComparisonSite::DirectoryRegister, 64),
            (ComparisonSite::DirectoryRegister, 65),
            (ComparisonSite::DirectoryRegister, length),
        ] {
            if cancel_after > length {
                continue;
            }
            let observation = run(
                |ctx, _, _| {
                    let (mut selected, ordinary, suspended) = completed_nodes(ctx)?;
                    let result = selected.finish(ctx, &ordinary, &suspended);
                    assert!(result.is_err());
                    assert!(!selected.finished);
                    assert!(selected.directory.is_none());
                    assert_eq!(selected.owners.len(), selected.ordinals.len());
                    result
                },
                None,
                Some((site, cancel_after)),
                &primary,
            );
            assert_cancelled(&observation.failure);
            assert!(
                (cancel_after..=length.min(cancel_after + 63))
                    .contains(&observation.completed[site as usize])
            );
            let initialized = observation.completed[ComparisonSite::DirectoryInit as usize];
            let registered = observation.completed[ComparisonSite::DirectoryRegister as usize];
            assert_eq!(observation.directory_covered, length);
            assert_eq!(observation.comparisons(), 0);
            if site == ComparisonSite::DirectoryInit {
                assert_eq!(registered, 0);
            } else {
                assert_eq!(initialized, length);
            }
            let _expected = counts(&setup.failure).0
                + length as u64
                + 2
                + initialized as u64
                + registered as u64;
        }
    }
}

#[test]
fn selected_dependency_membership_precedes_typed_dereferences() {
    let observation = run(
        |ctx, physical, _| {
            let surfaces = crate::admission::admit(ctx)?;
            let document = crate::document::Document::decode(ctx, surfaces)?;
            for missing in [SourceEntityKind::BufferView, SourceEntityKind::Buffer] {
                let mut selected = SelectedSourceProfile::from_source_map(
                    ctx,
                    document.source_map(),
                    |id| id.kind != missing,
                )?;
                let error = selected.associate_dependencies(ctx, document.tables(), 1)
                    .expect_err("a dependency must belong to the selected inventory");
                assert_eq!(error.to_string(), "selected glTF owner has no admitted source identity");
                assert!(selected.entries().iter().all(|source| source.dependencies().is_empty()));
            }
            let mut selected = SelectedSourceProfile::from_source_map(
                ctx, document.source_map(), |_| true,
            )?;
            selected.associate_dependencies(ctx, document.tables(), 3)?;
            let buffer = entity(SourceEntityKind::Buffer, None, 0);
            let view = entity(SourceEntityKind::BufferView, None, 0);
            let accessor = entity(SourceEntityKind::Accessor, None, 0);
            assert!(selected.required(ctx, buffer)?.dependencies().is_empty());
            assert_eq!(selected.required(ctx, view)?.dependencies(), &[ProvenanceLocalId::new(3)]);
            assert_eq!(selected.required(ctx, accessor)?.dependencies(), &[ProvenanceLocalId::new(4)]);
            physical.store(1, AtomicOrdering::Relaxed);
            Ok(())
        },
        None,
        None,
        br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}],"bufferViews":[{"buffer":0,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}]}"#,
    );
    assert_eq!(observation.physical, 1);
}

#[test]
fn dependency_association_does_not_visit_unselected_declarations() {
    let observation = run(
        |ctx, physical, _| {
            let surfaces = crate::admission::admit(ctx)?;
            let document = crate::document::Document::decode(ctx, surfaces)?;
            let mut selected = SelectedSourceProfile::from_source_map(
                ctx, document.source_map(), |id| id == DOCUMENT,
            )?;
            selected.associate_dependencies(ctx, document.tables(), 1)?;
            assert_eq!(selected.entries().len(), 1);
            assert!(selected.entries()[0].dependencies().is_empty());
            physical.store(1, AtomicOrdering::Relaxed);
            Ok(())
        },
        None,
        None,
        br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}],"bufferViews":[{"buffer":0,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}]}"#,
    );
    assert_eq!(observation.physical, 1);
    assert_eq!(
        observation.completed[ComparisonSite::SourceDependencies as usize],
        0
    );
}

#[test]
fn dependency_admission_and_cancellation_never_publish_an_owner_directory() {
    for view_count in [1_usize, 130] {
        let primary = serde_json::to_vec(&serde_json::json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": 12}],
            "bufferViews": vec![serde_json::json!({"buffer": 0, "byteLength": 12}); view_count],
        }))
        .unwrap();
        let setup = run(
            |ctx, _, token| {
                let surfaces = crate::admission::admit(ctx)?;
                let document = crate::document::Document::decode(ctx, surfaces)?;
                let _selected =
                    SelectedSourceProfile::from_source_map(ctx, document.source_map(), |_| true)?;
                token.cancel();
                ctx.poll()?;
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert_cancelled(&setup.failure);
        let lookup_work = u64::from(usize::BITS - (view_count + 2).leading_zeros()) + 1;
        for allowance in [0, 3 + lookup_work + 2] {
            let denied = run(
                |ctx, physical, token| {
                    let surfaces = crate::admission::admit(ctx)?;
                    let document = crate::document::Document::decode(ctx, surfaces)?;
                    let mut selected =
                        SelectedSourceProfile::from_source_map(ctx, document.source_map(), |_| {
                            true
                        })?;
                    let error = selected
                        .associate_dependencies(ctx, document.tables(), 1)
                        .expect_err("the pending dependency read or row commit must be denied");
                    assert!(
                        selected
                            .entries()
                            .iter()
                            .all(|source| source.dependencies().is_empty())
                    );
                    assert!(!selected.finished);
                    assert!(selected.directory.is_none());
                    token.cancel();
                    assert_eq!(ctx.poll().unwrap_err().to_string(), error.to_string());
                    physical.store(1, AtomicOrdering::Relaxed);
                    Err(error)
                },
                Some(counts(&setup.failure).0 + allowance),
                None,
                &primary,
            );
            assert_ledger_denial(&denied.failure);
            assert_eq!(denied.physical, 1);
            assert_eq!(
                denied.completed[ComparisonSite::SourceDependencies as usize],
                0
            );
        }

        let cancelled = run(
            |ctx, physical, _| {
                let surfaces = crate::admission::admit(ctx)?;
                let document = crate::document::Document::decode(ctx, surfaces)?;
                let mut selected =
                    SelectedSourceProfile::from_source_map(ctx, document.source_map(), |_| true)?;
                let error = selected
                    .associate_dependencies(ctx, document.tables(), 1)
                    .expect_err("cancellation must stop association before owner publication");
                assert!(!selected.finished);
                assert!(selected.directory.is_none());
                let completed = selected
                    .entries()
                    .iter()
                    .filter(|source| !source.dependencies().is_empty())
                    .count();
                assert!((1..=64).contains(&completed));
                physical.store(completed, AtomicOrdering::Relaxed);
                Err(error)
            },
            None,
            Some((ComparisonSite::SourceDependencies, 1)),
            &primary,
        );
        assert_cancelled(&cancelled.failure);
        assert_eq!(
            cancelled.physical,
            cancelled.completed[ComparisonSite::SourceDependencies as usize]
        );
    }
}

fn effective_sources(
    scene: &baozi_core::ValidatedScene,
    owner: baozi_core::EntityMetadataOwner,
) -> Vec<baozi_core::SourceIdentityRef<'_>> {
    let mut pending = scene.owner_provenance(owner).unwrap().collect::<Vec<_>>();
    let mut visited = Vec::new();
    let mut sources = Vec::new();
    while let Some(node) = pending.pop() {
        if visited.contains(&node.id()) {
            continue;
        }
        visited.push(node.id());
        if let baozi_core::ProvenanceKindRef::Source(source) = node.kind() {
            sources.push(source);
        }
        pending.extend(node.parents());
    }
    sources.sort_unstable_by_key(|source| source.index());
    sources
}

#[test]
fn shared_primitive_relations_keep_only_direct_uses_and_complete_owner_order() {
    for (count, expected_links) in [(1, 21), (8, 98), (32, 362)] {
        let mut binary = [
            0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0,
            0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
        ]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
        for index in [0_u16, 1, 2] {
            binary.extend_from_slice(&index.to_le_bytes());
        }
        let primary = serde_json::to_vec(&serde_json::json!({
            "asset": {"version": "2.0"}, "scene": 0,
            "scenes": [{"nodes": [0, 1]}], "nodes": [{"mesh": 0}, {"mesh": 0}],
            "meshes": [{"primitives": vec![serde_json::json!({"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 3}); count]}],
            "buffers": [{"byteLength": 102, "uri": format!("data:application/octet-stream;base64,{}", base64::engine::general_purpose::STANDARD.encode(binary))}],
            "bufferViews": [
                {"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 36},
                {"buffer": 0, "byteOffset": 72, "byteLength": 24}, {"buffer": 0, "byteOffset": 96, "byteLength": 6}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
                {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ]
        })).unwrap();
        let observation = run(
            |ctx, physical, _| {
                use baozi_import::authoring::NodeLocalId;
                let model =
                    super::super::read_normalized_gltf(ctx, &crate::GltfImportOptions::default())?;
                let profile = &model.sources;
                assert_eq!(model.geometry.logical_meshes.len(), 1);
                assert_eq!(model.nodes.mesh_instances.len(), 2);
                let primitives = model.geometry.logical_meshes.as_slice()[0]
                    .primitives
                    .as_slice();
                let mut expected = vec![
                    (
                        ProfileOwner::Scene,
                        entity(SourceEntityKind::Scene, None, 0),
                    ),
                    (
                        ProfileOwner::SyntheticRoot,
                        entity(SourceEntityKind::Scene, None, 0),
                    ),
                    (
                        ProfileOwner::Node(NodeLocalId::new(0)),
                        entity(SourceEntityKind::Node, None, 0),
                    ),
                    (
                        ProfileOwner::Node(NodeLocalId::new(1)),
                        entity(SourceEntityKind::Node, None, 1),
                    ),
                    (ProfileOwner::Material(0), DOCUMENT),
                    (
                        ProfileOwner::LogicalMesh(0),
                        entity(SourceEntityKind::Mesh, None, 0),
                    ),
                ];
                for (index, primitive) in primitives.iter().enumerate() {
                    assert_eq!(primitive.attributes.len(), 3);
                    let owner = ProfileOwner::Primitive(index as u32);
                    expected.extend([
                        (owner, entity(SourceEntityKind::Primitive, Some(0), index)),
                        (owner, entity(SourceEntityKind::Accessor, None, 0)),
                        (owner, entity(SourceEntityKind::Accessor, None, 1)),
                        (owner, entity(SourceEntityKind::Accessor, None, 2)),
                        (owner, entity(SourceEntityKind::Accessor, None, 3)),
                    ]);
                }
                for index in 0..primitives.len() {
                    for semantic in 0..3 {
                        let owner = ProfileOwner::Attribute((index * 3 + semantic) as u32);
                        expected.extend([
                            (owner, entity(SourceEntityKind::Primitive, Some(0), index)),
                            (owner, entity(SourceEntityKind::Accessor, None, semantic)),
                        ]);
                    }
                }
                expected.extend([
                    (
                        ProfileOwner::MeshInstance(0),
                        entity(SourceEntityKind::Node, None, 0),
                    ),
                    (
                        ProfileOwner::MeshInstance(0),
                        entity(SourceEntityKind::Mesh, None, 0),
                    ),
                    (
                        ProfileOwner::MeshInstance(1),
                        entity(SourceEntityKind::Node, None, 1),
                    ),
                    (
                        ProfileOwner::MeshInstance(1),
                        entity(SourceEntityKind::Mesh, None, 0),
                    ),
                ]);
                assert_eq!(relation(profile), expected);
                let translated = profile
                    .for_owner(ctx, ProfileOwner::Primitive(0))?
                    .iter()
                    .map(|&ordinal| profile.ordinal_source_index(ctx, 1, ordinal))
                    .collect::<Result<Vec<_>>>()?;
                let count = primitives.len() as u32;
                assert_eq!(
                    translated,
                    [5, count + 10, count + 11, count + 12, count + 13]
                );
                physical.store(profile.link_count(), AtomicOrdering::Relaxed);
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert_eq!(observation.physical, expected_links);
        assert_eq!(
            observation.completed[ComparisonSite::OrdinalTransfer as usize],
            expected_links
        );
    }
}

#[test]
fn shared_and_unique_accessors_keep_literal_effective_sources_without_sibling_leakage() {
    for shared in [true, false] {
        for count in [1, 8] {
            let blocks = if shared { 1 } else { count };
            let mut binary = Vec::new();
            let mut views = Vec::new();
            let mut accessors = Vec::new();
            for block in 0..blocks {
                let offset = block * 104;
                for value in [
                    0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
                    0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
                ] {
                    binary.extend_from_slice(&value.to_le_bytes());
                }
                for index in [0_u16, 1, 2] {
                    binary.extend_from_slice(&index.to_le_bytes());
                }
                binary.extend_from_slice(&[0; 2]);
                views.extend([
                    serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": 36}),
                    serde_json::json!({"buffer": 0, "byteOffset": offset + 36, "byteLength": 36}),
                    serde_json::json!({"buffer": 0, "byteOffset": offset + 72, "byteLength": 24}),
                    serde_json::json!({"buffer": 0, "byteOffset": offset + 96, "byteLength": 6}),
                ]);
                accessors.extend([
                    serde_json::json!({"bufferView": block * 4, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}),
                    serde_json::json!({"bufferView": block * 4 + 1, "componentType": 5126, "count": 3, "type": "VEC3"}),
                    serde_json::json!({"bufferView": block * 4 + 2, "componentType": 5126, "count": 3, "type": "VEC2"}),
                    serde_json::json!({"bufferView": block * 4 + 3, "componentType": 5123, "count": 3, "type": "SCALAR"}),
                ]);
            }
            let primitives = (0..count).map(|index| {
                let base = if shared { 0 } else { index * 4 };
                serde_json::json!({"attributes": {"POSITION": base, "NORMAL": base + 1, "TEXCOORD_0": base + 2}, "indices": base + 3})
            }).collect::<Vec<_>>();
            let primary = serde_json::to_vec(&serde_json::json!({
                "asset": {"version": "2.0"}, "scene": 0,
                "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
                "meshes": [{"primitives": primitives}],
                "buffers": [{"byteLength": binary.len(), "uri": format!("data:application/octet-stream;base64,{}", base64::engine::general_purpose::STANDARD.encode(&binary))}],
                "bufferViews": views, "accessors": accessors,
            })).unwrap();
            let mut registry = RegistryBuilder::new();
            registry.register(crate::GltfImporter).unwrap();
            let plan = registry
                .freeze(RegistryBuildLimits::default())
                .unwrap()
                .plan(&ImportRequest::new(), OptionCompileLimits::default())
                .unwrap();
            let (scene, evidence) = plan
                .read_bytes(
                    AssetPath::new("accessor-sharing.gltf").unwrap(),
                    &primary,
                    ImportOperationControl::default(),
                )
                .unwrap()
                .into_parts();
            drop((evidence, primary, binary));
            let mesh = scene.meshes().next().unwrap();
            let mut accessor_ids = Vec::new();
            for (index, primitive) in mesh.primitives().enumerate() {
                let base = if shared { 0 } else { index * 4 };
                assert_eq!(
                    scene
                        .owner_provenance(primitive.metadata_owner())
                        .unwrap()
                        .len(),
                    6
                );
                let position = primitive.positions().unwrap();
                let direct = scene
                    .owner_provenance(position.metadata_owner())
                    .unwrap()
                    .collect::<Vec<_>>();
                assert_eq!(direct.len(), 3);
                let primitive_source = direct
                    .iter()
                    .copied()
                    .find(|node| {
                        matches!(node.kind(), baozi_core::ProvenanceKindRef::Source(source)
                        if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                            if locator.kind() == SourceObjectKind::Primitive))
                    })
                    .unwrap();
                assert_eq!(primitive_source.parents().len(), 0);
                let accessor = direct
                    .iter()
                    .copied()
                    .find(|node| {
                        matches!(node.kind(), baozi_core::ProvenanceKindRef::Source(source)
                        if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                            if locator.kind() == SourceObjectKind::Accessor))
                    })
                    .unwrap();
                accessor_ids.push(accessor.id());
                assert_eq!(accessor.depth(), 3);
                assert_eq!(accessor.parents().len(), 1);
                let view = accessor.parents().next().unwrap();
                assert_eq!(view.depth(), 2);
                assert_eq!(view.parents().len(), 1);
                let buffer = view.parents().next().unwrap();
                assert_eq!(buffer.depth(), 1);
                assert_eq!(buffer.parents().len(), 0);
                for owner in [primitive.metadata_owner(), position.metadata_owner()] {
                    let actual = effective_sources(&scene, owner)
                        .into_iter()
                        .map(|source| {
                            let SourceObjectLocatorRef::Structural(locator) = source.locator()
                            else {
                                panic!("embedded declarations retain structural locators");
                            };
                            (locator.kind(), locator.index())
                        })
                        .collect::<Vec<_>>();
                    let width = if owner == primitive.metadata_owner() {
                        4
                    } else {
                        1
                    };
                    let mut expected = vec![
                        (SourceObjectKind::Document, 0),
                        (SourceObjectKind::Primitive, index as u64),
                        (SourceObjectKind::Buffer, 0),
                    ];
                    expected.extend(
                        (base..base + width)
                            .map(|index| (SourceObjectKind::BufferView, index as u64)),
                    );
                    expected.extend(
                        (base..base + width)
                            .map(|index| (SourceObjectKind::Accessor, index as u64)),
                    );
                    assert_eq!(actual, expected);
                }
            }
            for (index, id) in accessor_ids.iter().enumerate() {
                assert_eq!(*id == accessor_ids[0], shared || index == 0);
            }
            let snapshot = scene
                .capture_snapshot(
                    SceneSnapshotLimits::try_new(128 * 1024, 4096, 1_000_000).unwrap(),
                )
                .unwrap();
            assert_eq!(snapshot.profile_source_count(), 5 + count + 8 * blocks);
            assert_eq!(snapshot.profile_operation_count(), 2);
            assert_eq!(snapshot.profile_evidence_count(), 2);
            assert_eq!(
                snapshot.profile_parent_reference_count(),
                3 + 8 * blocks as u64
            );
            let material = scene.materials().next().unwrap();
            let generated = scene
                .owner_provenance(material.metadata_owner())
                .unwrap()
                .next()
                .unwrap();
            let baozi_core::ProvenanceKindRef::Operation(operation) = generated.kind() else {
                panic!("implicit materials retain their actual Generated operation");
            };
            assert_eq!(
                operation.kind(),
                baozi_core::ProvenanceOperationKindRef::Generated
            );
            assert_eq!(generated.parents().len(), 1);
            let evidence = operation.evidence().collect::<Vec<_>>();
            assert_eq!(evidence.len(), 1);
            assert_eq!(evidence[0].code(), "org.baozi.gltf:implicit-material-v1");
            assert_eq!(evidence[0].occurrence_count(), 1);
            assert_eq!(evidence[0].digest(), Some(operation.options_digest()));
            assert_eq!(
                operation
                    .options_digest()
                    .1
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
                "3c082ebaccc8045af9cd085d8d85fe17b6a2bd8e0578dbfa299d5ff1037467ed"
            );
        }
    }
}

#[test]
fn sparse_dependencies_are_sorted_distinct_and_implicit_zero_stays_a_leaf() {
    let observation = run(
        |ctx, physical, _| {
            let surfaces = crate::admission::admit(ctx)?;
            let document = crate::document::Document::decode(ctx, surfaces)?;
            let mut selected = SelectedSourceProfile::from_source_map(ctx, document.source_map(), |_| true)?;
            selected.associate_dependencies(ctx, document.tables(), 4)?;
            for (index, expected) in [
                (0, vec![ProvenanceLocalId::new(5), ProvenanceLocalId::new(7)]),
                (1, vec![]),
                (2, vec![ProvenanceLocalId::new(5), ProvenanceLocalId::new(6), ProvenanceLocalId::new(7)]),
            ] {
                assert_eq!(selected.required(ctx, entity(SourceEntityKind::Accessor, None, index))?.dependencies(), expected);
            }
            physical.store(1, AtomicOrdering::Relaxed);
            Ok(())
        },
        None, None,
        br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteLength":36},{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":2,"componentType":5126,"count":1,"type":"VEC3","sparse":{"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":2}}},{"componentType":5126,"count":1,"type":"VEC3"},{"bufferView":2,"componentType":5126,"count":1,"type":"VEC3","sparse":{"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}}}]}"#,
    );
    assert_eq!(observation.physical, 1);
}

#[test]
fn sparse_owner_relations_preserve_embedded_buffer_identities_through_authoring() {
    let mut binary = vec![0; 36];
    binary.extend_from_slice(&[1, 2, 0, 0]);
    for value in [1.0_f32, 0.0, 0.0, 0.0, 1.0, 0.0] {
        binary.extend_from_slice(&value.to_le_bytes());
    }
    let buffer = serde_json::json!({
        "byteLength": 64,
        "uri": format!(
            "data:application/octet-stream;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&binary),
        ),
    });
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter).unwrap();
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&ImportRequest::new(), OptionCompileLimits::default())
        .unwrap();
    for (buffer_count, expected_sources) in [
        (1, &[0, 4, 5, 6, 7, 8, 9][..]),
        (3, &[0, 4, 5, 6, 7, 8, 9, 10, 11][..]),
    ] {
        let primary = serde_json::to_vec(&serde_json::json!({
            "asset": {"version": "2.0"}, "scene": 0,
            "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
            "buffers": vec![buffer.clone(); buffer_count],
            "bufferViews": [
                {"buffer": 0, "byteLength": 36},
                {"buffer": if buffer_count == 1 { 0 } else { 1 }, "byteOffset": 36, "byteLength": 2},
                {"buffer": if buffer_count == 1 { 0 } else { 2 }, "byteOffset": 40, "byteLength": 24},
            ],
            "accessors": [{
                "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 0],
                "sparse": {
                    "count": 2,
                    "indices": {"bufferView": 1, "componentType": 5121},
                    "values": {"bufferView": 2},
                },
            }],
        }))
        .unwrap();
        let observation = run(
            |ctx, physical, _| {
                let expected = vec![
                    entity(SourceEntityKind::Primitive, Some(0), 0),
                    entity(SourceEntityKind::Accessor, None, 0),
                ];
                let model =
                    super::super::read_normalized_gltf(ctx, &crate::GltfImportOptions::default())?;
                assert_eq!(model.buffers.external_resource_count(), 0);
                assert_eq!(model.geometry.logical_meshes.len(), 1);
                let primitives = model.geometry.logical_meshes.as_slice()[0]
                    .primitives
                    .as_slice();
                assert_eq!(primitives.len(), 1);
                assert_eq!(model.geometry.primitive_provenance.as_slice(), &[0]);
                let attributes = primitives[0].attributes.as_slice();
                assert_eq!(attributes.len(), 1);
                assert_eq!(attributes[0].provenance.as_slice(), &[0]);
                let super::super::model::AttributeValues::F32(values) = &attributes[0].values
                else {
                    panic!("POSITION retains F32 values");
                };
                assert_eq!(
                    values.as_slice(),
                    &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                );
                for owner in [ProfileOwner::Primitive(0), ProfileOwner::Attribute(0)] {
                    assert_eq!(owner_identities(ctx, &model.sources, owner)?, expected);
                }
                physical.store(expected.len(), AtomicOrdering::Relaxed);
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert_eq!(observation.physical, 2);
        assert!(matches!(
            observation.failure.cause(),
            ImportCause::Format(_)
        ));

        let report = plan
            .read_bytes(
                AssetPath::new("sparse-owner.gltf").unwrap(),
                &primary,
                ImportOperationControl::default(),
            )
            .unwrap();
        let (scene, evidence) = report.into_parts();
        drop(evidence);
        drop(primary);
        let mesh = scene.meshes().next().unwrap();
        let primitive = mesh.primitives().next().unwrap();
        let position = primitive.positions().unwrap();
        for owner in [primitive.metadata_owner(), position.metadata_owner()] {
            assert_eq!(scene.owner_provenance(owner).unwrap().len(), 3);
            let translated = effective_sources(&scene, owner)
                .into_iter()
                .map(|source| {
                    assert_eq!(source.resource().index(), 0);
                    source.index()
                })
                .collect::<Vec<_>>();
            assert_eq!(translated, expected_sources);
        }
    }
}

#[test]
fn actual_suspended_owners_keep_default_sampler_revisits_and_clip_input_only_declarations() {
    let geometry = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect::<Vec<_>>();
    let input = [0.0_f32, 1.0, 0.0, 3.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let output = [1.0_f32, 2.0, 3.0, 4.0, 5.0, 6.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let primary = serde_json::to_vec(&serde_json::json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [2]}, {"nodes": [3]}],
        "nodes": [{"mesh": 0}, {}, {"children": [0, 1]}, {}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicRoughnessTexture": {"index": 1}}, "emissiveTexture": {"index": 2}}],
        "images": [{"uri": "data:image/png;base64,AA=="}], "samplers": [{}],
        "textures": [{"source": 0}, {"source": 0, "sampler": 0}, {"source": 0}],
        "buffers": [
            {"byteLength": 60, "uri": format!("data:application/octet-stream;base64,{}", base64::engine::general_purpose::STANDARD.encode(geometry))},
            {"byteLength": 16, "uri": "input.bin"}, {"byteLength": 24, "uri": "output.bin"},
            {"byteLength": 32, "uri": "ignored.bin"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24},
            {"buffer": 1, "byteLength": 8}, {"buffer": 2, "byteLength": 24},
            {"buffer": 1, "byteOffset": 8, "byteLength": 8},
            {"buffer": 3, "byteLength": 8}, {"buffer": 3, "byteOffset": 8, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"},
            {"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [3]},
            {"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [9]},
            {"bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "animations": [
            {"samplers": [{"input": 4, "output": 3}], "channels": [{"sampler": 0, "target": {"node": 3, "path": "translation"}}]},
            {"samplers": [{"input": 2, "output": 3}, {"input": 4, "output": 3}, {"input": 5, "output": 6}], "channels": [
                {"sampler": 2, "target": {"path": "translation"}},
                {"sampler": 1, "target": {"node": 3, "path": "translation"}},
                {"sampler": 0, "target": {"node": 0, "path": "translation"}},
                {"sampler": 0, "target": {"node": 1, "path": "scale"}}
            ]},
            {"samplers": [{"input": 2, "output": 3}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}
        ]
    })).unwrap();
    let observation = run_with_assets(
        |ctx, physical, _| {
            let model =
                super::super::read_normalized_gltf(ctx, &crate::GltfImportOptions::default())?;
            let profile = &model.sources;
            for (owner, source_index) in [(0, 2), (1, 0), (2, 1)] {
                assert_eq!(
                    owner_identities(
                        ctx,
                        profile,
                        ProfileOwner::Node(baozi_import::authoring::NodeLocalId::new(owner))
                    )?,
                    [entity(SourceEntityKind::Node, None, source_index)]
                );
            }
            assert_eq!(
                owner_identities(ctx, profile, ProfileOwner::Sampler(0))?,
                [entity(SourceEntityKind::Sampler, None, 0)]
            );
            assert_eq!(
                owner_identities(ctx, profile, ProfileOwner::Sampler(1))?,
                [
                    entity(SourceEntityKind::Texture, None, 0),
                    entity(SourceEntityKind::Texture, None, 2)
                ]
            );
            assert_eq!(
                owner_identities(ctx, profile, ProfileOwner::AnimationClip(0))?,
                [
                    entity(SourceEntityKind::Accessor, None, 2),
                    entity(SourceEntityKind::Accessor, None, 4),
                    entity(SourceEntityKind::Animation, None, 1),
                    entity(SourceEntityKind::AnimationSampler, Some(1), 0),
                    entity(SourceEntityKind::AnimationSampler, Some(1), 1),
                ]
            );
            assert_eq!(
                owner_identities(ctx, profile, ProfileOwner::AnimationClip(1))?,
                [
                    entity(SourceEntityKind::Accessor, None, 2),
                    entity(SourceEntityKind::Animation, None, 2),
                    entity(SourceEntityKind::AnimationSampler, Some(2), 0),
                ]
            );
            for (canonical, animation, channel) in [(0, 1, 2), (1, 1, 3), (2, 2, 0)] {
                assert_eq!(
                    owner_identities(ctx, profile, ProfileOwner::AnimationChannel(canonical))?,
                    [
                        entity(SourceEntityKind::Accessor, None, 2),
                        entity(SourceEntityKind::Accessor, None, 3),
                        entity(SourceEntityKind::AnimationChannel, Some(animation), channel),
                        entity(SourceEntityKind::AnimationSampler, Some(animation), 0),
                    ]
                );
            }
            assert_eq!(model.animations.clip_count(), 2);
            assert_eq!(model.animations.channel_count(), 3);
            assert_eq!(model.animations.clip_provenance(0), Some(&[1, 2][..]));
            assert_eq!(model.animations.clip_provenance(1), Some(&[1, 2][..]));
            for id in [
                entity(SourceEntityKind::Animation, None, 0),
                entity(SourceEntityKind::Buffer, None, 3),
                entity(SourceEntityKind::AnimationSampler, Some(1), 2),
            ] {
                assert!(profile.required(ctx, id).is_err());
            }
            physical.store(1, AtomicOrdering::Relaxed);
            Ok(())
        },
        ResourceLimits::default(),
        None,
        &primary,
        &[("input.bin", &input), ("output.bin", &output)],
    );
    assert_eq!(observation.physical, 1);

    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter).unwrap();
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
        ),
    ));
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    let io = MemoryAssetIo::new();
    for (path, bytes) in [
        ("animation-source-roles.gltf", primary.as_slice()),
        ("input.bin", input.as_slice()),
        ("output.bin", output.as_slice()),
    ] {
        io.try_insert(AssetPath::new(path).unwrap(), Arc::<[u8]>::from(bytes))
            .unwrap();
    }
    let (scene, evidence) = plan
        .read_asset(
            &io,
            AssetPath::new("animation-source-roles.gltf").unwrap(),
            ImportOperationControl::default(),
        )
        .unwrap()
        .into_parts();
    drop((evidence, io, primary, input, output));
    assert_eq!(
        scene
            .profile_resources()
            .map(|resource| resource.identity())
            .collect::<Vec<_>>(),
        ["animation-source-roles.gltf", "input.bin", "output.bin"]
    );
    let coordinates = |source: baozi_core::SourceIdentityRef<'_>| match source.locator() {
        SourceObjectLocatorRef::Structural(locator) => {
            Some((locator.kind(), locator.parent_index(), locator.index()))
        }
        _ => None,
    };
    for (index, clip) in scene.animation_clips().enumerate() {
        let animation = index as u64 + 1;
        let mut expected = vec![
            (SourceObjectKind::Document, None, 0),
            (SourceObjectKind::Buffer, None, 1),
            (SourceObjectKind::BufferView, None, 2),
        ];
        if index == 0 {
            expected.push((SourceObjectKind::BufferView, None, 4));
        }
        expected.push((SourceObjectKind::Accessor, None, 2));
        if index == 0 {
            expected.push((SourceObjectKind::Accessor, None, 4));
        }
        expected.extend([
            (SourceObjectKind::Animation, None, animation),
            (SourceObjectKind::AnimationSampler, Some(animation), 0),
        ]);
        if index == 0 {
            expected.push((SourceObjectKind::AnimationSampler, Some(animation), 1));
        }
        let clip_sources = effective_sources(&scene, clip.metadata_owner());
        let mut resources = clip_sources
            .iter()
            .map(|source| source.resource().index())
            .collect::<Vec<_>>();
        resources.sort_unstable();
        resources.dedup();
        assert_eq!(resources, [0, 1, 2]);
        assert_eq!(
            clip_sources
                .into_iter()
                .filter_map(coordinates)
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(clip.duration(), if index == 0 { 3.0 } else { 1.0 });
        for (channel_index, channel) in clip.channels().enumerate() {
            let source_channel = if index == 0 {
                channel_index as u64 + 2
            } else {
                0
            };
            assert_eq!(
                effective_sources(&scene, channel.metadata_owner())
                    .into_iter()
                    .filter_map(coordinates)
                    .collect::<Vec<_>>(),
                vec![
                    (SourceObjectKind::Document, None, 0),
                    (SourceObjectKind::Buffer, None, 1),
                    (SourceObjectKind::Buffer, None, 2),
                    (SourceObjectKind::BufferView, None, 2),
                    (SourceObjectKind::BufferView, None, 3),
                    (SourceObjectKind::Accessor, None, 2),
                    (SourceObjectKind::Accessor, None, 3),
                    (
                        SourceObjectKind::AnimationChannel,
                        Some(animation),
                        source_channel
                    ),
                    (SourceObjectKind::AnimationSampler, Some(animation), 0),
                ]
            );
        }
    }
    let default_sampler = scene.samplers().nth(1).unwrap();
    let generated = scene
        .owner_provenance(default_sampler.metadata_owner())
        .unwrap()
        .next()
        .unwrap();
    let baozi_core::ProvenanceKindRef::Operation(operation) = generated.kind() else {
        panic!("the actual implicit sampler retains its Default operation");
    };
    assert_eq!(
        operation.kind(),
        baozi_core::ProvenanceOperationKindRef::Default
    );
    assert_eq!(generated.parents().len(), 3);
    assert_eq!(
        effective_sources(&scene, default_sampler.metadata_owner())
            .into_iter()
            .filter_map(coordinates)
            .collect::<Vec<_>>(),
        vec![
            (SourceObjectKind::Document, None, 0),
            (SourceObjectKind::Texture, None, 0),
            (SourceObjectKind::Texture, None, 2),
        ]
    );
    for node in scene.provenance_nodes() {
        if let baozi_core::ProvenanceKindRef::Source(source) = node.kind()
            && matches!(
                coordinates(source),
                Some((
                    SourceObjectKind::Primitive
                        | SourceObjectKind::Sampler
                        | SourceObjectKind::AnimationSampler,
                    _,
                    _,
                ))
            )
        {
            assert_eq!(node.parents().len(), 0);
        }
    }
}

const DOCUMENT_EXTRAS: &str = r#"{ "标签" : [-0, 184467440737095516160, "\u0061"] }"#;
const SCENE_ROW: &str = r#"{"nodes":[0],"extras":[]}"#;
const NODE_ROW: &str = r#"{"name":"节点","camera":0,"extr\u0061s":false}"#;
const CAMERA_ROW: &str = r#"{"type":"perspective","extras":true,"perspective":{"yfov":1,"znear":0.1,"extras":{"nested":-0.00}}}"#;
const PROFILE_JSON: &str = r#"{"asset":{"version":"2.0","extras":null},"extras":{ "标签" : [-0, 184467440737095516160, "\u0061"] },"scene":0,"scenes":[{"nodes":[0],"extras":[]}],"nodes":[{"name":"节点","camera":0,"extr\u0061s":false},{"extras":"unselected"}],"cameras":[{"type":"perspective","extras":true,"perspective":{"yfov":1,"znear":0.1,"extras":{"nested":-0.00}}}]}"#;

const EXPECTED_EXTRAS: [(usize, &str, &str); 6] = [
    (0, "org.baozi.gltf:asset-extras", "null"),
    (0, "org.baozi.gltf:extras", DOCUMENT_EXTRAS),
    (1, "org.baozi.gltf:extras", "[]"),
    (2, "org.baozi.gltf:extras", "false"),
    (3, "org.baozi.gltf:extras", "true"),
    (
        3,
        "org.baozi.gltf:perspective-extras",
        r#"{"nested":-0.00}"#,
    ),
];

fn glb(json: &[u8]) -> Vec<u8> {
    let mut padded = json.to_vec();
    while !padded.len().is_multiple_of(4) {
        padded.push(b' ');
    }
    let mut output = Vec::new();
    output.extend_from_slice(b"glTF");
    output.extend_from_slice(&2_u32.to_le_bytes());
    output.extend_from_slice(&(20_u32 + padded.len() as u32).to_le_bytes());
    output.extend_from_slice(&(padded.len() as u32).to_le_bytes());
    output.extend_from_slice(b"JSON");
    output.extend_from_slice(&padded);
    output
}

fn json_base(bytes: &[u8]) -> usize {
    if bytes.starts_with(b"glTF") { 20 } else { 0 }
}

#[test]
fn absent_and_single_null_extras_skip_comparisons_without_losing_presence() {
    const ABSENT: &[u8] = br#"{"asset":{"version":"2.0"}}"#;
    const NULL: &[u8] = br#"{"asset":{"version":"2.0"},"extras":null}"#;
    for primary in [ABSENT, NULL] {
        let observation = run(
            |ctx, _, _| {
                let absent = ctx.primary_bytes() == ABSENT;
                let map = GltfSourceMap::from_primary_for_test(ctx)?;
                let selected = SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
                if absent {
                    assert!(selected.extras().is_empty());
                } else {
                    assert_eq!(selected.extras().len(), 1);
                    assert_eq!(selected.extras()[0].source, DOCUMENT);
                    assert_eq!(selected.extras()[0].key.as_str(), "org.baozi.gltf:extras");
                    assert_eq!(selected.extras()[0].bytes(ctx)?, b"null");
                }
                Ok(())
            },
            None,
            None,
            primary,
        );
        assert!(matches!(
            observation.failure.cause(),
            ImportCause::Format(_)
        ));
        assert_eq!(observation.comparisons(), 0);
    }
}

#[test]
fn actual_extras_sort_retains_literal_source_keys_ranges_bytes_and_resource_indices() {
    for primary in [
        PROFILE_JSON.as_bytes().to_vec(),
        glb(PROFILE_JSON.as_bytes()),
    ] {
        let observation = run(
            |ctx, _, _| {
                let base = json_base(ctx.primary_bytes());
                let map = GltfSourceMap::from_primary_for_test(ctx)?;
                let selected = SelectedSourceProfile::from_source_map(ctx, &map, |id| {
                    id != entity(SourceEntityKind::Node, None, 1)
                })?;
                let ids = [
                    DOCUMENT,
                    entity(SourceEntityKind::Scene, None, 0),
                    entity(SourceEntityKind::Node, None, 0),
                    entity(SourceEntityKind::Camera, None, 0),
                ];
                assert_eq!(
                    selected
                        .entries()
                        .iter()
                        .map(|source| source.id)
                        .collect::<Vec<_>>(),
                    ids
                );
                for (index, (kind, raw)) in [
                    (SourceObjectKind::Document, PROFILE_JSON),
                    (SourceObjectKind::Scene, SCENE_ROW),
                    (SourceObjectKind::Node, NODE_ROW),
                    (SourceObjectKind::Camera, CAMERA_ROW),
                ]
                .into_iter()
                .enumerate()
                {
                    let offset = base + PROFILE_JSON.find(raw).unwrap();
                    let SourceObjectLocator::Structural(locator) =
                        &selected.entries()[index].locator
                    else {
                        panic!("selected glTF declaration must have a structural locator");
                    };
                    assert_eq!(locator.kind(), kind);
                    assert_eq!(locator.parent_index(), None);
                    assert_eq!(locator.index(), 0);
                    assert_eq!(locator.byte_offset(), offset as u64);
                    assert_eq!(locator.byte_length(), raw.len() as u64);
                    assert_eq!(
                        selected.source_index(ctx, 3, ids[index])?,
                        if index == 0 { 0 } else { index as u32 + 2 }
                    );
                }
                assert_eq!(selected.extras().len(), 6);
                for (extra, (index, key, raw)) in selected.extras().iter().zip(EXPECTED_EXTRAS) {
                    assert_eq!(extra.source, ids[index]);
                    assert_eq!(extra.key.as_str(), key);
                    assert_eq!(
                        extra.range.byte_offset,
                        (base + PROFILE_JSON.find(raw).unwrap()) as u64
                    );
                    assert_eq!(extra.range.byte_length, raw.len() as u64);
                    assert_eq!(extra.bytes(ctx)?, raw.as_bytes());
                }
                Ok(())
            },
            None,
            None,
            &primary,
        );
        assert!(matches!(
            observation.failure.cause(),
            ImportCause::Format(_)
        ));
        assert!(observation.completed[ComparisonSite::ExtrasSort as usize] > 0);
    }
}

#[test]
fn extras_sort_cancellation_is_observed_before_profile_success() {
    let observation = run(
        |ctx, _, _| {
            let map = GltfSourceMap::from_primary_for_test(ctx)?;
            SelectedSourceProfile::from_source_map(ctx, &map, |_| true)?;
            panic!("the short extras sort must stop at its scope-exit poll");
        },
        None,
        Some((ComparisonSite::ExtrasSort, 1)),
        PROFILE_JSON.as_bytes(),
    );
    assert_cancelled(&observation.failure);
    assert!((1..64).contains(&observation.completed[ComparisonSite::ExtrasSort as usize]));
}

#[test]
fn public_import_preserves_literal_profiles_and_extras_after_report_drop_for_json_and_glb() {
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter).unwrap();
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&ImportRequest::new(), OptionCompileLimits::default())
        .unwrap();
    for primary in [
        PROFILE_JSON.as_bytes().to_vec(),
        glb(PROFILE_JSON.as_bytes()),
    ] {
        let base = json_base(&primary);
        let report = plan
            .read_bytes(
                AssetPath::new("literal-profile.gltf").unwrap(),
                &primary,
                ImportOperationControl::default(),
            )
            .unwrap();
        assert!(report.evidence().matches_scene(report.scene()));
        assert!(report.loss_evidence().is_empty());
        let scene = report.scene();
        let snapshot = scene
            .capture_snapshot(SceneSnapshotLimits::try_new(32 * 1024, 128, 1_000_000).unwrap())
            .unwrap();
        assert_eq!(snapshot.profile_resource_count(), 1);
        assert_eq!(snapshot.profile_source_count(), 4);
        assert_eq!(snapshot.profile_provenance_node_count(), 5);
        assert_eq!(snapshot.profile_operation_count(), 1);
        assert_eq!(snapshot.profile_evidence_count(), 1);
        assert_eq!(snapshot.profile_parent_reference_count(), 2);
        assert_eq!(snapshot.profile_metadata_entry_count(), 6);
        let sources = scene.source_identities().collect::<Vec<_>>();
        for (source, (kind, raw)) in sources.iter().zip([
            (SourceObjectKind::Document, PROFILE_JSON),
            (SourceObjectKind::Scene, SCENE_ROW),
            (SourceObjectKind::Node, NODE_ROW),
            (SourceObjectKind::Camera, CAMERA_ROW),
        ]) {
            let SourceObjectLocatorRef::Structural(locator) = source.locator() else {
                panic!("selected glTF declaration must have a structural locator");
            };
            let offset = base + PROFILE_JSON.find(raw).unwrap();
            assert_eq!(locator.kind(), kind);
            assert_eq!(locator.parent_index(), None);
            assert_eq!(locator.index(), 0);
            assert_eq!(
                locator.byte_range(),
                offset as u64..(offset + raw.len()) as u64
            );
        }
        let detached = scene
            .metadata_entries()
            .map(|entry| {
                let MetadataOwnerRef::SourceObject(source) = entry.owner() else {
                    panic!("source extras have source-object owners");
                };
                let MetadataValueRef::Bytes {
                    media_type,
                    payload,
                } = entry.value()
                else {
                    panic!("source extras retain raw JSON bytes");
                };
                assert_eq!(media_type, "application/json");
                (source.index(), entry.key().to_owned(), payload.to_vec())
            })
            .collect::<Vec<_>>();
        drop(sources);
        drop(report);
        assert_eq!(detached.len(), EXPECTED_EXTRAS.len());
        for ((owner, key, bytes), (expected_owner, expected_key, raw)) in
            detached.iter().zip(EXPECTED_EXTRAS)
        {
            assert_eq!(*owner, expected_owner);
            assert_eq!(key, expected_key);
            assert_eq!(bytes, raw.as_bytes());
        }
    }
}
