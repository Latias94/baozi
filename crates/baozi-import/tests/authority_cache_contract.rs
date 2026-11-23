mod support;

use baozi_core::FormatId;
use baozi_import::authoring::{ImageAuthoring, Presence, SceneAuthoringBatch};
use baozi_import::{
    AuthorizedDependency, CapabilityStatus, CauseOwner, CompiledOptions,
    DependencyCacheDisposition, DependencyPolicyError, DependencyReference, DependencyRequirement,
    DependencyResolver, DependencyRoleId, DetectionOutcome, DetectionResult, DetectionScope,
    Format, FormatCapability, FormatDescriptor, FormatEncoding, ImportCause, ImportConfigOverlay,
    ImportFailure, ImportLossKind, ImportOperationControl, ImportPlan, ImportReport, ImportRequest,
    ImportRequestLayer, ImportResult, LossPolicy, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, ResourceIdentityStability, ResourceLimitsOverlay,
    ResourceReference, ResourceRequestOutcome, ResourceUnavailableClass, ScopeAbortCause,
};
use baozi_io::{AssetIo, AssetOpenError, AssetPath, AuthorityDomain, MemoryAssetIo, OpenedAsset};
use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const RESOURCE_LABEL_WORK_LIMIT: u64 = 600_000;

#[derive(Debug)]
struct CountingMemoryIo {
    inner: MemoryAssetIo,
    opens: AtomicUsize,
}

impl CountingMemoryIo {
    fn empty() -> Self {
        Self {
            inner: MemoryAssetIo::new(),
            opens: AtomicUsize::new(0),
        }
    }

    fn with_asset(path: AssetPath, bytes: &'static [u8]) -> Self {
        let backend = Self::empty();
        backend
            .inner
            .try_insert(path, Arc::from(bytes))
            .expect("test dependency insertion must succeed");
        backend
    }

    fn open_count(&self) -> usize {
        self.opens.load(Ordering::Acquire)
    }
}

impl AssetIo for CountingMemoryIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.inner.authority_domain()
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        self.opens.fetch_add(1, Ordering::AcqRel);
        self.inner.open(path)
    }
}

struct PassThroughResolver;

impl DependencyResolver for PassThroughResolver {
    fn authorize<'a>(
        &'a self,
        primary: &'a dyn AssetIo,
        primary_authority: &AuthorityDomain,
        _primary_path: &AssetPath,
        _role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        let path = reference
            .normalized()
            .try_clone()
            .map_err(|_| DependencyPolicyError::AllocationFailed)?;
        Ok(AuthorizedDependency::new(
            primary,
            primary_authority.clone(),
            path,
        ))
    }
}

struct ResolverRoute {
    role: DependencyRoleId,
    backend: usize,
}

struct RoutingResolver {
    backends: Vec<CountingMemoryIo>,
    routes: Vec<ResolverRoute>,
    denied_raw_reference: Option<&'static str>,
    calls: AtomicUsize,
}

impl RoutingResolver {
    fn new(
        backends: Vec<CountingMemoryIo>,
        routes: Vec<ResolverRoute>,
        denied_raw_reference: Option<&'static str>,
    ) -> Self {
        Self {
            backends,
            routes,
            denied_raw_reference,
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    fn backend_open_count(&self, index: usize) -> usize {
        self.backends
            .get(index)
            .expect("test resolver backend index must exist")
            .open_count()
    }
}

impl DependencyResolver for RoutingResolver {
    fn authorize<'a>(
        &'a self,
        _primary: &'a dyn AssetIo,
        _primary_authority: &AuthorityDomain,
        _primary_path: &AssetPath,
        role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        let path = reference
            .normalized()
            .try_clone()
            .map_err(|_| DependencyPolicyError::AllocationFailed)?;
        if self.denied_raw_reference == Some(reference.raw()) {
            return Err(DependencyPolicyError::Denied { path });
        }

        let route = self.routes.iter().find(|route| &route.role == role).ok_or(
            DependencyPolicyError::ResolverContract {
                code: "test-role-not-routed",
            },
        )?;
        let backend =
            self.backends
                .get(route.backend)
                .ok_or(DependencyPolicyError::ResolverContract {
                    code: "test-backend-not-routed",
                })?;
        Ok(AuthorizedDependency::new(
            backend,
            backend.authority_domain(),
            path,
        ))
    }
}

struct AlternatingNamespaceResolver {
    backends: [CountingMemoryIo; 2],
    calls: AtomicUsize,
}

struct MisboundAuthorityResolver {
    backends: [CountingMemoryIo; 2],
    claimed_authority: AuthorityDomain,
    calls: AtomicUsize,
}

#[repr(C)]
struct AddressAliasedPrimaryIo {
    backend: CountingMemoryIo,
    authority: AuthorityDomain,
    primary_source: AssetPath,
}

impl AddressAliasedPrimaryIo {
    fn new(source: AssetPath, dependency: AssetPath) -> Self {
        Self {
            backend: CountingMemoryIo::with_asset(dependency, b"dependency"),
            authority: AuthorityDomain::new(),
            primary_source: source,
        }
    }
}

impl AssetIo for AddressAliasedPrimaryIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.authority.clone()
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        if path == &self.primary_source {
            return Ok(OpenedAsset::new(
                self.authority.clone(),
                path.clone(),
                std::io::Cursor::new(b"primary".to_vec()),
                None,
            ));
        }
        self.backend.open(path)
    }
}

struct AddressAliasResolver<'backend> {
    backend: &'backend CountingMemoryIo,
    claimed_authority: AuthorityDomain,
}

impl DependencyResolver for AddressAliasResolver<'_> {
    fn authorize<'a>(
        &'a self,
        _primary: &'a dyn AssetIo,
        _primary_authority: &AuthorityDomain,
        _primary_path: &AssetPath,
        _role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        let path = reference
            .normalized()
            .try_clone()
            .map_err(|_| DependencyPolicyError::AllocationFailed)?;
        Ok(AuthorizedDependency::new(
            self.backend,
            self.claimed_authority.clone(),
            path,
        ))
    }
}

impl MisboundAuthorityResolver {
    fn new(first: CountingMemoryIo, second: CountingMemoryIo) -> Self {
        let claimed_authority = first.authority_domain();
        Self {
            backends: [first, second],
            claimed_authority,
            calls: AtomicUsize::new(0),
        }
    }

    fn backend_open_count(&self, index: usize) -> usize {
        self.backends
            .get(index)
            .expect("test resolver backend index must exist")
            .open_count()
    }
}

impl DependencyResolver for MisboundAuthorityResolver {
    fn authorize<'a>(
        &'a self,
        _primary: &'a dyn AssetIo,
        _primary_authority: &AuthorityDomain,
        _primary_path: &AssetPath,
        _role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        let index = self.calls.fetch_add(1, Ordering::AcqRel);
        let backend = self
            .backends
            .get(index)
            .ok_or(DependencyPolicyError::ResolverContract {
                code: "test-misbound-resolver-exhausted",
            })?;
        let path = reference
            .normalized()
            .try_clone()
            .map_err(|_| DependencyPolicyError::AllocationFailed)?;
        Ok(AuthorizedDependency::new(
            backend,
            self.claimed_authority.clone(),
            path,
        ))
    }
}

impl AlternatingNamespaceResolver {
    fn new(first: CountingMemoryIo, second: CountingMemoryIo) -> Self {
        Self {
            backends: [first, second],
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }

    fn backend_open_count(&self, index: usize) -> usize {
        self.backends
            .get(index)
            .expect("test resolver backend index must exist")
            .open_count()
    }
}

impl DependencyResolver for AlternatingNamespaceResolver {
    fn authorize<'a>(
        &'a self,
        _primary: &'a dyn AssetIo,
        _primary_authority: &AuthorityDomain,
        _primary_path: &AssetPath,
        _role: &DependencyRoleId,
        reference: DependencyReference<'_>,
    ) -> Result<AuthorizedDependency<'a>, DependencyPolicyError> {
        let index = self.calls.fetch_add(1, Ordering::AcqRel);
        let backend = &self.backends[index % self.backends.len()];
        let path = reference
            .normalized()
            .try_clone()
            .map_err(|_| DependencyPolicyError::AllocationFailed)?;
        Ok(AuthorizedDependency::new(
            backend,
            backend.authority_domain(),
            path,
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SnapshotObservation {
    bytes: Vec<u8>,
    cache_disposition: DependencyCacheDisposition,
}

#[derive(Clone)]
struct DependencyStep {
    role: DependencyRoleId,
    requirement: DependencyRequirement,
    raw_reference: Cow<'static, str>,
}

#[derive(Clone)]
struct DependencySequenceImporter {
    id: &'static str,
    extension: &'static str,
    roles: Vec<(DependencyRoleId, DependencyRequirement)>,
    steps: Vec<DependencyStep>,
    observations: Arc<Mutex<Vec<SnapshotObservation>>>,
    publish_images: bool,
}

impl DependencySequenceImporter {
    fn new(
        id: &'static str,
        extension: &'static str,
        roles: Vec<(DependencyRoleId, DependencyRequirement)>,
        steps: Vec<DependencyStep>,
    ) -> Self {
        Self {
            id,
            extension,
            roles,
            steps,
            observations: Arc::new(Mutex::new(Vec::new())),
            publish_images: false,
        }
    }

    fn observation_log(&self) -> Arc<Mutex<Vec<SnapshotObservation>>> {
        Arc::clone(&self.observations)
    }
}

impl Format for DependencySequenceImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new(self.id).expect("test format id must be valid"),
            "Authority Cache Contract",
        )
        .extensions([self.extension])
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .dependency_roles(self.roles.iter().cloned())
        .build()
        .expect("test descriptor must be valid")
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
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
        let mut images = context.vec("authority-cache-images");
        for step in &self.steps {
            let observation = match step.requirement {
                DependencyRequirement::Required => {
                    let snapshot = support::required_root_dependency(
                        context,
                        &step.role,
                        &step.raw_reference,
                    )?;
                    if self.publish_images {
                        let resource = context.resource(&snapshot)?;
                        context.push(
                            &mut images,
                            ImageAuthoring::session_resource(resource, Presence::Absent),
                        )?;
                    }
                    SnapshotObservation {
                        bytes: snapshot.bytes().to_vec(),
                        cache_disposition: snapshot.cache_disposition(),
                    }
                }
                DependencyRequirement::Optional => {
                    let outcome =
                        support::root_dependency(context, &step.role, &step.raw_reference)?;
                    let Some(snapshot) = outcome.snapshot() else {
                        continue;
                    };
                    SnapshotObservation {
                        bytes: snapshot.bytes().to_vec(),
                        cache_disposition: snapshot.cache_disposition(),
                    }
                }
            };
            self.observations
                .lock()
                .expect("observation mutex must remain usable")
                .push(observation);
        }
        if self.publish_images {
            return context.submit(
                SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[]).with_appearance(
                    images.as_slice(),
                    &[],
                    &[],
                    &[],
                    &[],
                ),
            );
        }
        support::submit_minimal_scene(context)
    }
}

fn role(value: &str) -> DependencyRoleId {
    DependencyRoleId::new(value).expect("test dependency role must be valid")
}

fn required(
    role: &DependencyRoleId,
    raw_reference: impl Into<Cow<'static, str>>,
) -> DependencyStep {
    DependencyStep {
        role: role.clone(),
        requirement: DependencyRequirement::Required,
        raw_reference: raw_reference.into(),
    }
}

fn optional(role: &DependencyRoleId, raw_reference: &'static str) -> DependencyStep {
    DependencyStep {
        role: role.clone(),
        requirement: DependencyRequirement::Optional,
        raw_reference: raw_reference.into(),
    }
}

fn prepared_request(importer: impl Format, config: ImportConfigOverlay) -> ImportPlan {
    let mut builder = RegistryBuilder::new();
    builder
        .register(importer)
        .expect("test importer registration must succeed");
    let snapshot = builder
        .freeze(RegistryBuildLimits::default())
        .expect("test registry freeze must succeed");
    snapshot
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(config),
            ),
            OptionCompileLimits::default(),
        )
        .expect("test request compilation must succeed")
}

fn primary_io(source: &AssetPath) -> MemoryAssetIo {
    let io = MemoryAssetIo::new();
    io.try_insert(source.clone(), Arc::from(&b"primary"[..]))
        .expect("test primary insertion must succeed");
    io
}

#[allow(
    clippy::result_large_err,
    reason = "authority cache assertions inspect complete bounded import failure evidence"
)]
fn operation_result<T>(result: ImportResult<T>) -> Result<T, ImportFailure> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match error.into_operation_failure() {
            Ok(failure) => Err(failure),
            Err(source) => {
                panic!("import test setup failed before a session was created: {source}")
            }
        },
    }
}

#[allow(
    clippy::result_large_err,
    reason = "authority cache assertions inspect complete bounded import failure evidence"
)]
fn import_with_resolver(
    request: &ImportPlan,
    io: &dyn AssetIo,
    source: AssetPath,
    resolver: &dyn DependencyResolver,
) -> Result<ImportReport, ImportFailure> {
    operation_result(request.read_asset_with_resolver(
        io,
        source,
        resolver,
        ImportOperationControl::default(),
    ))
}

fn observations(log: &Arc<Mutex<Vec<SnapshotObservation>>>) -> Vec<SnapshotObservation> {
    log.lock()
        .expect("observation mutex must remain usable")
        .clone()
}

fn resource_label_config() -> ImportConfigOverlay {
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_work_units = Some(RESOURCE_LABEL_WORK_LIMIT);
    ImportConfigOverlay::default().with_resource_limits(limits)
}

#[test]
fn authoring_resource_labels_fit_work_budget_for_512_dependencies() {
    const COUNT: usize = 512;
    let source = AssetPath::new("models/asset.resource-work").unwrap();
    let primary = CountingMemoryIo::with_asset(source.clone(), b"primary");
    let image_role = role("image.required");
    let tile = |index| format!("textures/tile-{index:04}.png");
    let steps = (0..COUNT)
        .rev()
        .map(|index| {
            let reference = tile(index);
            let path = source.resolve_from_file(&reference).unwrap();
            primary
                .inner
                .try_insert(path, Arc::from(&b"image"[..]))
                .unwrap();
            required(&image_role, reference)
        })
        .collect();
    let mut importer = DependencySequenceImporter::new(
        "dev.baozi.test.resource-work",
        "resource-work",
        vec![(image_role, DependencyRequirement::Required)],
        steps,
    );
    importer.publish_images = true;
    let request = prepared_request(importer, resource_label_config());

    let pass_through = PassThroughResolver;
    for resolver in [None, Some(&pass_through as &dyn DependencyResolver)] {
        let opens_before = primary.open_count();
        let report = match resolver {
            None => operation_result(request.read_asset(
                &primary,
                source.clone(),
                ImportOperationControl::default(),
            )),
            Some(resolver) => import_with_resolver(&request, &primary, source.clone(), resolver),
        }
        .unwrap_or_else(|failure| {
            let resolver = if resolver.is_some() {
                "pass-through"
            } else {
                "default"
            };
            panic!("512 resource labels must fit the {resolver} import work budget: {failure:?}");
        });

        assert_eq!(primary.open_count() - opens_before, COUNT + 1);
        assert_eq!(report.resources().acquired().len(), COUNT + 1);
        assert_eq!(report.resources().requests().len(), COUNT);
        assert_eq!(report.scene().images().len(), COUNT);
        assert!(report.resource_usage().attempted_work() <= RESOURCE_LABEL_WORK_LIMIT);
        let mut resources = report.scene().profile_resources();
        assert_eq!(resources.len(), COUNT + 1);
        assert_eq!(resources.next().unwrap().identity(), source.as_str());
        for (index, resource) in (0..COUNT).rev().zip(resources) {
            assert_eq!(resource.identity(), format!("models/{}", tile(index)));
        }
    }
}

#[test]
fn same_logical_path_in_distinct_authority_domains_has_distinct_snapshots() {
    let source = AssetPath::new("models/asset.authority-domains").unwrap();
    for (reference, label) in [
        ("shared.bin", "models/shared.bin"),
        ("asset.authority-domains", "session/resource/1"),
    ] {
        assert_distinct_authority_resources(&source, reference, label);
    }
}

fn assert_distinct_authority_resources(source: &AssetPath, reference: &'static str, label: &str) {
    let dependency_path = source.resolve_from_file(reference).unwrap();
    let buffer_role = role("buffer.required");
    let mut importer = DependencySequenceImporter::new(
        "dev.baozi.test.authority-domains",
        "authority-domains",
        vec![(buffer_role.clone(), DependencyRequirement::Required)],
        vec![
            required(&buffer_role, reference),
            // Grow the label index before the second authority resolves the first path.
            required(&buffer_role, "index-a.bin"),
            required(&buffer_role, "index-b.bin"),
            required(&buffer_role, reference),
            required(&buffer_role, format!("./{reference}")),
            required(&buffer_role, format!("./{reference}")),
        ],
    );
    importer.publish_images = true;
    let observation_log = importer.observation_log();
    let request = prepared_request(importer, resource_label_config());
    let resolver = AlternatingNamespaceResolver::new(
        CountingMemoryIo::with_asset(dependency_path.clone(), b"authority-a"),
        CountingMemoryIo::with_asset(dependency_path, b"authority-b"),
    );
    for (backend, reference) in [(1, "index-a.bin"), (0, "index-b.bin")] {
        resolver.backends[backend]
            .inner
            .try_insert(
                source.resolve_from_file(reference).unwrap(),
                Arc::from(&b"index-entry"[..]),
            )
            .unwrap();
    }
    assert_ne!(
        resolver.backends[0].authority_domain(),
        resolver.backends[1].authority_domain(),
        "the fixture must exercise distinct authority domains"
    );
    let primary = primary_io(source);

    let report = import_with_resolver(&request, &primary, source.clone(), &resolver)
        .expect("distinct authority domains must both resolve");

    assert_eq!(
        observations(&observation_log)
            .iter()
            .map(|snapshot| snapshot.cache_disposition)
            .collect::<Vec<_>>(),
        [
            DependencyCacheDisposition::Fresh,
            DependencyCacheDisposition::Fresh,
            DependencyCacheDisposition::Fresh,
            DependencyCacheDisposition::Fresh,
            DependencyCacheDisposition::Reused,
            DependencyCacheDisposition::Reused,
        ]
    );
    assert_eq!(resolver.call_count(), 6);
    assert_eq!(resolver.backend_open_count(0), 2);
    assert_eq!(resolver.backend_open_count(1), 2);
    let observations = report.resources();
    assert_eq!(observations.acquired().len(), 5);
    assert_eq!(observations.requests().len(), 6);
    assert_eq!(
        observations
            .requests()
            .filter(|request| matches!(request.outcome(), ResourceRequestOutcome::Available { .. }))
            .count(),
        6
    );
    assert!(observations.acquired().all(|class| matches!(
        class.identity().stability(),
        ResourceIdentityStability::SessionOpaque(_)
    )));
    let scene = report.scene();
    assert_eq!(
        scene
            .profile_resources()
            .map(|resource| resource.identity())
            .collect::<Vec<_>>(),
        [
            source.as_str(),
            label,
            "models/index-a.bin",
            "models/index-b.bin",
            "session/resource/4",
        ],
    );
    assert_eq!(
        scene
            .images()
            .map(|image| image.encoded_bytes())
            .collect::<Vec<_>>(),
        [
            b"authority-a",
            b"index-entry",
            b"index-entry",
            b"authority-b",
            b"authority-a",
            b"authority-b",
        ],
    );
}

#[test]
fn cache_hit_rejects_backend_that_claims_another_authority_domain() {
    let source = AssetPath::new("models/asset.misbound-authority").unwrap();
    let dependency_path = source.resolve_from_file("shared.bin").unwrap();
    let buffer_role = role("buffer.required");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.misbound-authority",
        "misbound-authority",
        vec![(buffer_role.clone(), DependencyRequirement::Required)],
        vec![
            required(&buffer_role, "shared.bin"),
            required(&buffer_role, "shared.bin"),
        ],
    );
    let observation_log = importer.observation_log();
    let request = prepared_request(importer, ImportConfigOverlay::default());
    let resolver = MisboundAuthorityResolver::new(
        CountingMemoryIo::with_asset(dependency_path.clone(), b"authority-a"),
        CountingMemoryIo::with_asset(dependency_path, b"authority-b"),
    );
    assert_ne!(
        resolver.backends[0].authority_domain(),
        resolver.backends[1].authority_domain(),
        "the fixture must exercise a backend-authority mismatch"
    );
    let primary = primary_io(&source);

    let failure = import_with_resolver(&request, &primary, source, &resolver)
        .expect_err("a cache hit must still validate the authorized backend authority");

    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::TrustedExtension {
                    boundary: baozi_import::TrustedExtensionBoundary::AssetIo,
                    code: "authorized-backend-authority-mismatch",
                }
            )
    ));
    assert_eq!(
        observations(&observation_log),
        [SnapshotObservation {
            bytes: b"authority-a".to_vec(),
            cache_disposition: DependencyCacheDisposition::Fresh,
        }]
    );
    assert_eq!(resolver.backend_open_count(0), 1);
    assert_eq!(
        resolver.backend_open_count(1),
        0,
        "the misbound backend must be rejected before open or cache reuse"
    );
}

#[test]
fn primary_identity_includes_the_asset_io_vtable() {
    let source = AssetPath::new("models/asset.address-alias").unwrap();
    let dependency_path = source.resolve_from_file("shared.bin").unwrap();
    let buffer_role = role("buffer.required");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.address-alias",
        "address-alias",
        vec![(buffer_role.clone(), DependencyRequirement::Required)],
        vec![required(&buffer_role, "shared.bin")],
    );
    let request = prepared_request(importer, ImportConfigOverlay::default());
    let primary = AddressAliasedPrimaryIo::new(source.clone(), dependency_path);
    let primary_io: &dyn AssetIo = &primary;
    let aliased_backend_io: &dyn AssetIo = &primary.backend;
    assert!(
        std::ptr::addr_eq(primary_io, aliased_backend_io),
        "repr(C) fixture must share its data address with the first field"
    );
    assert!(
        !std::ptr::eq(primary_io, aliased_backend_io),
        "different AssetIo implementations must retain distinct vtable identity"
    );
    assert_ne!(
        primary.authority_domain(),
        primary.backend.authority_domain(),
        "the fixture must expose distinct authority domains"
    );
    let resolver = AddressAliasResolver {
        backend: &primary.backend,
        claimed_authority: primary.authority_domain(),
    };

    let failure = import_with_resolver(&request, &primary, source, &resolver)
        .expect_err("an address-alias backend must not inherit primary authority");

    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::TrustedExtension {
                    boundary: baozi_import::TrustedExtensionBoundary::AssetIo,
                    code: "authorized-backend-authority-mismatch",
                }
            )
    ));
    assert_eq!(
        primary.backend.open_count(),
        0,
        "authority mismatch must be rejected before dependency IO"
    );
}

#[test]
fn distinct_resolver_namespaces_do_not_share_snapshots_between_sessions() {
    let source = AssetPath::new("models/asset.resolver-namespaces").unwrap();
    let dependency_path = source.resolve_from_file("shared.bin").unwrap();
    let buffer_role = role("buffer.required");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.resolver-namespaces",
        "resolver-namespaces",
        vec![(buffer_role.clone(), DependencyRequirement::Required)],
        vec![required(&buffer_role, "shared.bin")],
    );
    let observation_log = importer.observation_log();
    let request = prepared_request(importer, ImportConfigOverlay::default());
    let first_resolver = RoutingResolver::new(
        vec![CountingMemoryIo::with_asset(
            dependency_path.clone(),
            b"first-namespace",
        )],
        vec![ResolverRoute {
            role: buffer_role.clone(),
            backend: 0,
        }],
        None,
    );
    let second_resolver = RoutingResolver::new(
        vec![CountingMemoryIo::with_asset(
            dependency_path,
            b"second-namespace",
        )],
        vec![ResolverRoute {
            role: buffer_role,
            backend: 0,
        }],
        None,
    );
    assert_ne!(
        first_resolver.backends[0].authority_domain(),
        second_resolver.backends[0].authority_domain(),
        "the fixture must exercise distinct resolver namespaces"
    );
    let primary = primary_io(&source);

    let first_report = import_with_resolver(&request, &primary, source.clone(), &first_resolver)
        .expect("first resolver namespace must import");
    let second_report = import_with_resolver(&request, &primary, source, &second_resolver)
        .expect("second resolver namespace must import");

    assert_eq!(
        observations(&observation_log),
        [
            SnapshotObservation {
                bytes: b"first-namespace".to_vec(),
                cache_disposition: DependencyCacheDisposition::Fresh,
            },
            SnapshotObservation {
                bytes: b"second-namespace".to_vec(),
                cache_disposition: DependencyCacheDisposition::Fresh,
            },
        ]
    );
    assert_eq!(first_resolver.call_count(), 1);
    assert_eq!(second_resolver.call_count(), 1);
    assert_eq!(first_resolver.backend_open_count(0), 1);
    assert_eq!(second_resolver.backend_open_count(0), 1);
    assert_eq!(first_report.resources().requests().len(), 1);
    assert_eq!(second_report.resources().requests().len(), 1);
}

#[test]
fn denied_alias_is_authorized_before_an_allowed_cache_entry_can_be_reused() {
    let source = AssetPath::new("models/asset.denied-alias").unwrap();
    let dependency_path = source.resolve_from_file("shared.bin").unwrap();
    let buffer_role = role("material.optional");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.denied-alias",
        "denied-alias",
        vec![(buffer_role.clone(), DependencyRequirement::Optional)],
        vec![
            optional(&buffer_role, "shared.bin"),
            optional(&buffer_role, "./shared.bin"),
        ],
    );
    let observation_log = importer.observation_log();
    let request = prepared_request(
        importer,
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::OptionalDependencyUnavailable),
        ),
    );
    let resolver = RoutingResolver::new(
        vec![CountingMemoryIo::with_asset(
            dependency_path.clone(),
            b"allowed",
        )],
        vec![ResolverRoute {
            role: buffer_role,
            backend: 0,
        }],
        Some("./shared.bin"),
    );
    let primary = primary_io(&source);

    let report = import_with_resolver(&request, &primary, source, &resolver)
        .expect("an explicitly allowed optional loss must remain observable");

    assert_eq!(
        observations(&observation_log),
        [SnapshotObservation {
            bytes: b"allowed".to_vec(),
            cache_disposition: DependencyCacheDisposition::Fresh,
        }]
    );
    assert_eq!(report.optional_dependency_evidence().len(), 1);
    let denial = &report.optional_dependency_evidence()[0];
    assert!(denial.identity().is_none());
    assert_eq!(denial.normalized_path(), &dependency_path);
    assert_eq!(denial.owner(), &CauseOwner::DependencyPolicy);
    assert_eq!(
        denial.cache_disposition(),
        DependencyCacheDisposition::Fresh
    );
    assert_eq!(
        resolver.call_count(),
        2,
        "both aliases require authorization"
    );
    assert_eq!(resolver.backend_open_count(0), 1);
    assert_eq!(report.resources().requests().len(), 2);
}

#[test]
fn normalization_rejection_redacts_unsafe_text_for_required_and_optional_requests() {
    for reference in [
        "/outside.bin",
        "/Users/private/secret-model.bin",
        "https://private-user:private-password@private-host/model.bin?private-token=secret",
    ] {
        for requirement in [
            DependencyRequirement::Required,
            DependencyRequirement::Optional,
        ] {
            let source = AssetPath::new("models/asset.invalid-reference").unwrap();
            let role = role("material.reference");
            let step = if requirement == DependencyRequirement::Required {
                required(&role, reference)
            } else {
                optional(&role, reference)
            };
            let importer = DependencySequenceImporter::new(
                "dev.baozi.test.invalid-reference",
                "invalid-reference",
                vec![(role, requirement)],
                vec![step],
            );
            let request = prepared_request(
                importer,
                ImportConfigOverlay::default().with_loss_policy(
                    LossPolicy::preserve_or_fail()
                        .allow(ImportLossKind::OptionalDependencyUnavailable),
                ),
            );
            let resolver = RoutingResolver::new(Vec::new(), Vec::new(), None);
            let primary = primary_io(&source);
            let result = import_with_resolver(&request, &primary, source, &resolver);
            assert_eq!(
                resolver.call_count(),
                0,
                "normalization must reject before authorization"
            );
            if requirement == DependencyRequirement::Required {
                let failure = result.unwrap_err();
                let context = failure.cause().dependency_context().unwrap();
                assert_eq!(context.requested_reference(), None);
                assert!(context.requested_reference_is_redacted());
                assert_eq!(context.requested_reference_bytes(), reference.len());
                let debug = format!("{failure:?}");
                assert!(!debug.contains(reference));
                assert!(!debug.contains("private-password"));
                assert!(!failure.to_string().contains(reference));
                continue;
            }
            let report = result.unwrap();
            assert_eq!(report.optional_dependency_evidence().len(), 1);
            assert!(
                report.optional_dependency_evidence()[0]
                    .identity()
                    .is_none()
            );
            let observed = report.resources();
            assert_eq!(observed.acquired().len(), 1);
            assert_eq!(observed.requests().len(), 1);
            let relation = observed.requests().next().unwrap();
            assert!(relation.target().is_none());
            assert!(
                matches!(relation.reference(), ResourceReference::Rejected { class: ResourceUnavailableClass::Reference, code } if code.as_str() == "path-rejected")
            );
            assert!(
                matches!(relation.outcome(), ResourceRequestOutcome::Unavailable { class: ResourceUnavailableClass::Reference, code, identity_evidence: None } if code.as_str() == "path-rejected")
            );
            assert_eq!(relation.authored_reference().spelling(), None);
            assert!(relation.authored_reference().redacted());
            assert_eq!(relation.authored_reference().byte_length(), reference.len());
            assert!(!relation.authored_reference().truncated());
            for debug in [
                format!("{observed:?}"),
                format!("{report:?}"),
                format!("{relation:?}"),
                format!("{:?}", relation.outcome()),
            ] {
                assert!(!debug.contains(reference));
                assert!(!debug.contains("private-password"));
            }
        }
    }
}

#[test]
fn requiredness_and_loss_disposition_share_one_physical_failure_but_authorize_each_reference() {
    let source = AssetPath::new("models/asset.requiredness").unwrap();
    let dependency_path = source.resolve_from_file("shared.bin").unwrap();
    let optional_role = role("material.optional");
    let required_role = role("buffer.required");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.requiredness",
        "requiredness",
        vec![
            (optional_role.clone(), DependencyRequirement::Optional),
            (required_role.clone(), DependencyRequirement::Required),
        ],
        vec![
            optional(&optional_role, "shared.bin"),
            required(&required_role, "./shared.bin"),
        ],
    );
    let request = prepared_request(
        importer,
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::OptionalDependencyUnavailable),
        ),
    );
    let resolver = RoutingResolver::new(
        vec![CountingMemoryIo::empty()],
        vec![
            ResolverRoute {
                role: optional_role,
                backend: 0,
            },
            ResolverRoute {
                role: required_role,
                backend: 0,
            },
        ],
        None,
    );
    let primary = primary_io(&source);

    let failure = import_with_resolver(&request, &primary, source, &resolver)
        .expect_err("the required reference must promote the cached physical failure");

    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::AssetOpen(_))
    ));
    assert_eq!(
        resolver.call_count(),
        2,
        "each logical reference is authorized"
    );
    assert_eq!(
        resolver.backend_open_count(0),
        1,
        "requiredness and loss disposition must not split the physical cache key"
    );
    assert_eq!(failure.optional_dependency_evidence().len(), 1);
    let optional_failure = &failure.optional_dependency_evidence()[0];
    assert!(optional_failure.identity().is_some());
    assert_eq!(optional_failure.normalized_path(), &dependency_path);
    assert_eq!(optional_failure.owner(), &CauseOwner::Io);
    assert_eq!(
        optional_failure.cache_disposition(),
        DependencyCacheDisposition::Fresh
    );
}

#[test]
fn equal_labels_and_bytes_acquired_under_distinct_authorities_keep_distinct_rows() {
    let source = AssetPath::new("models/asset.equal-authorities").unwrap();
    let path = source.resolve_from_file("shared.bin").unwrap();
    let buffer_role = role("buffer.required");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.equal-authorities",
        "equal-authorities",
        vec![(buffer_role.clone(), DependencyRequirement::Required)],
        vec![
            required(&buffer_role, "shared.bin"),
            required(&buffer_role, "./shared.bin"),
        ],
    );
    let request = prepared_request(importer, ImportConfigOverlay::default());
    let resolver = AlternatingNamespaceResolver::new(
        CountingMemoryIo::with_asset(path.clone(), b"same"),
        CountingMemoryIo::with_asset(path, b"same"),
    );
    let primary = primary_io(&source);
    let report = import_with_resolver(&request, &primary, source, &resolver).unwrap();
    let resources = report.resources();
    assert_eq!(resources.acquired().len(), 3);
    assert_eq!(resources.requests().len(), 2);
    let targets: Vec<_> = resources
        .requests()
        .map(|request| {
            assert!(std::ptr::eq(request.origin(), resources.primary()));
            let ResourceRequestOutcome::Available { target } = request.outcome() else {
                panic!("available request")
            };
            assert!(std::ptr::eq(request.target().unwrap(), target));
            target
        })
        .collect();
    assert!(!std::ptr::eq(targets[0], targets[1]));
    let first = targets[0];
    let second = targets[1];
    assert_eq!(first.identity(), second.identity());
    assert_eq!(first.byte_length(), second.byte_length());
    assert_eq!(first.byte_length(), 4);
    assert_eq!(second.byte_length(), 4);
    assert_eq!(
        resources
            .requests()
            .next()
            .unwrap()
            .authored_reference()
            .spelling(),
        Some("shared.bin")
    );
    assert_eq!(
        resources
            .requests()
            .nth(1)
            .unwrap()
            .authored_reference()
            .spelling(),
        Some("./shared.bin")
    );
    assert_eq!(resolver.call_count(), 2);
    assert_eq!(resolver.backend_open_count(0), 1);
    assert_eq!(resolver.backend_open_count(1), 1);
}

#[test]
fn fresh_session_observes_availability_changes_without_reusing_a_prior_failure() {
    let source = AssetPath::new("models/asset.changed-availability").unwrap();
    let path = source.resolve_from_file("shared.bin").unwrap();
    let optional_role = role("material.optional");
    let importer = DependencySequenceImporter::new(
        "dev.baozi.test.changed-availability",
        "changed-availability",
        vec![(optional_role.clone(), DependencyRequirement::Optional)],
        vec![
            optional(&optional_role, "shared.bin"),
            optional(&optional_role, "./shared.bin"),
        ],
    );
    let request = prepared_request(
        importer,
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::OptionalDependencyUnavailable),
        ),
    );
    let resolver = RoutingResolver::new(
        vec![CountingMemoryIo::empty()],
        vec![ResolverRoute {
            role: optional_role,
            backend: 0,
        }],
        None,
    );
    let primary = primary_io(&source);
    let missing = import_with_resolver(&request, &primary, source.clone(), &resolver).unwrap();
    assert_eq!(missing.resources().acquired().len(), 1);
    assert_eq!(missing.resources().requests().len(), 2);
    assert_eq!(resolver.backend_open_count(0), 1);
    for request in missing.resources().requests() {
        assert!(request.target().is_none());
        assert!(
            matches!(request.outcome(), ResourceRequestOutcome::Unavailable { code, .. } if code.as_str() == "missing")
        );
    }
    resolver.backends[0]
        .inner
        .try_insert(path, Arc::from(&b"now available"[..]))
        .unwrap();
    let available = import_with_resolver(&request, &primary, source, &resolver).unwrap();
    assert_eq!(available.resources().acquired().len(), 2);
    assert_eq!(available.resources().requests().len(), 2);
    assert_eq!(resolver.backend_open_count(0), 2);
    for request in available.resources().requests() {
        assert!(matches!(
            request.outcome(),
            ResourceRequestOutcome::Available { .. }
        ));
    }
    assert_eq!(missing.resources().acquired().len(), 1);
}
