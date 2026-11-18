#![allow(
    clippy::result_large_err,
    reason = "resource handoff tests retain complete terminal failure evidence"
)]

use std::num::NonZeroU64;
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicUsize, Ordering},
};

use baozi_core::{
    DigestAlgorithm, NamespacedName, ProfileResourceStabilityRef, ProfileSessionOpaqueReason,
    SceneSnapshotLimits, SceneValidationError, SourceObjectLocatorRef,
};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, ContentDigest, DeformationAuthoringBatch,
    ExtensionValueRef, FormatId, GeometryAuthoringBatch, ImageAuthoring, MetadataAuthoringBatch,
    MetadataAuthoringEntry, NodeAuthoringBatch, ObservedResourceAuthoring, Presence,
    ProfileAuthoringBatch, ProfileOwner, ResourceIdentity, ResourceIdentityLocalId,
    SceneAuthoringBatch, SceneSpace, SessionOpaqueReason, SourceIdentityAuthoring,
    SourceIdentityLocalId, SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring,
    SpatialAuthoringBatch, StaticSceneBuilder,
};
use baozi_import::{
    CauseOwner, CompiledOptions, DependencyCacheDisposition, DependencyRequirement,
    DependencyRoleId, DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor,
    FormatEncoding, ImportCause, ImportConfigOverlay, ImportDimension, ImportOperationControl,
    ImportProgressPhase, ImportProgressUnit, ImportReport, ImportRequest, ImportRequestLayer,
    ImportResult, NoFormatOptions, OptionCompileError, OptionCompileLimits, ParseContext,
    ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope,
    RegistryBuilder, ResourceLimitsOverlay, ScopeAbortCause,
};
use baozi_io::{
    AssetIo, AssetOpenError, AssetOpenWorkError, AssetPath, AuthorityDomain,
    ImmutableMemoryAssetIo, MemoryAssetIo, OpenedAsset,
};
use baozi_operation::{
    CancellationToken, ControlCause, CounterClass, LedgerCause, ProgressDecision, ProgressEvent,
};

const FORMAT: &str = "dev.baozi.test.acquired-resources";
const PRIMARY: &str = "models/asset.resources";
const MATERIAL: &str = "models/materials/library.side";
const TEXTURE: &str = "models/textures/color.bin";
const PRIMARY_BYTES: &[u8] = b"materials/library.side";
const MATERIAL_BYTES: &[u8] = b"../textures/color.bin";
const IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nowned-encoded-payload";
const REPLACEMENT_IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nreplacement-encoded-payload";
const IMAGE_DIGEST: [u8; 32] = [
    0x93, 0x9b, 0x02, 0x83, 0xb9, 0x85, 0x1b, 0x83, 0xb0, 0xb3, 0xd8, 0x0f, 0x13, 0x28, 0x6c, 0x56,
    0xea, 0xee, 0x9e, 0xb6, 0xfe, 0x9c, 0x19, 0xef, 0xbc, 0x87, 0x04, 0xe9, 0x5a, 0xd6, 0xb5, 0x31,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Default,
    BulkInput,
    RepeatedRegistration,
    FineImage,
    InvalidMetadataSource,
    InvalidIdentities,
    MixedResources,
    RequiredFailure,
    Cancellation,
    SubmitThenFail,
}

type InputBacking = (String, usize, Weak<[u8]>);

#[derive(Default)]
struct Observation {
    opens: Mutex<Vec<String>>,
    backings: Mutex<Vec<InputBacking>>,
    dependency_progress: Mutex<Vec<(u64, Option<u64>)>>,
    io_drops: AtomicUsize,
    format_drops: AtomicUsize,
    submitted: AtomicUsize,
}

impl Observation {
    fn record_backing(&self, path: &AssetPath, bytes: &Arc<[u8]>) {
        self.backings.lock().unwrap().push((
            path.to_string(),
            bytes.as_ptr() as usize,
            Arc::downgrade(bytes),
        ));
    }

    fn assert_backing(&self, path: &AssetPath, bytes: &[u8]) {
        let backings = self.backings.lock().unwrap();
        let (_, address, backing) = backings
            .iter()
            .find(|(candidate, _, _)| candidate == path.as_str())
            .expect("the fixture records the original provider Arc");
        let backing = backing
            .upgrade()
            .expect("the acquired owner retains its Arc");
        assert_eq!(bytes, backing.as_ref());
        assert_eq!(bytes.as_ptr() as usize, *address);
        assert!(std::ptr::eq(bytes, backing.as_ref()));
    }
}

struct LoggedIo {
    inner: Arc<dyn AssetIo>,
    observation: Arc<Observation>,
}

impl AssetIo for LoggedIo {
    fn authority_domain(&self) -> AuthorityDomain {
        self.inner.authority_domain()
    }

    fn open_work_bound(&self, path: &AssetPath) -> Result<NonZeroU64, AssetOpenWorkError> {
        self.inner
            .open_work_bound(path)?
            .checked_add(path.as_str().len() as u64 + 8)
            .ok_or(AssetOpenWorkError::Overflow)
    }

    fn open(&self, path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
        self.observation
            .opens
            .lock()
            .unwrap()
            .push(path.to_string());
        self.inner.open(path)
    }
}

impl Drop for LoggedIo {
    fn drop(&mut self) {
        self.observation.io_drops.fetch_add(1, Ordering::SeqCst);
    }
}

struct ResourceImporter {
    mode: Mode,
    observation: Arc<Observation>,
    cancellation: CancellationToken,
    replacement_io: Option<Arc<MemoryAssetIo>>,
}

impl Drop for ResourceImporter {
    fn drop(&mut self) {
        self.observation.format_drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn role(name: &str) -> DependencyRoleId {
    DependencyRoleId::new(name).unwrap()
}

impl Format for ResourceImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new(FORMAT).unwrap(),
            "Acquired image resource fixture",
        )
        .extensions(["resources"])
        .encoding(FormatEncoding::Binary)
        .dependency_roles([
            (role("material.library"), DependencyRequirement::Required),
            (role("texture.image"), DependencyRequirement::Required),
        ])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _: &baozi_import::Probe<'_>,
        _: &ReadHint,
        _: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        self.observation
            .assert_backing(context.source(), context.primary_bytes());
        let reference = std::str::from_utf8(context.primary_bytes()).unwrap();
        let primary_origin = context.root_origin();
        let material = context.dependency(&primary_origin, &role("material.library"), reference)?;
        let material = context.into_available_dependency(material)?;
        assert_eq!(
            material.cache_disposition(),
            DependencyCacheDisposition::Fresh
        );
        self.observation
            .assert_backing(material.identity().path(), material.bytes());
        assert_eq!(
            context.resource(&material)?,
            ResourceIdentityLocalId::new(1)
        );
        if let Some(io) = &self.replacement_io {
            io.try_insert(
                material.identity().path().clone(),
                Arc::<[u8]>::from(MATERIAL_BYTES),
            )
            .unwrap();
        }
        let repeated = context.dependency(&primary_origin, &role("material.library"), reference)?;
        let repeated = context.into_available_dependency(repeated)?;
        assert_eq!(
            repeated.cache_disposition(),
            DependencyCacheDisposition::Reused
        );
        assert!(std::ptr::eq(material.bytes(), repeated.bytes()));
        assert_eq!(
            context.resource(&repeated)?,
            ResourceIdentityLocalId::new(1)
        );
        drop(repeated);

        let mut images = context.vec("fixture-images");
        context.push(
            &mut images,
            ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent),
        )?;
        let references = std::str::from_utf8(material.bytes()).unwrap();
        for (index, reference) in references.lines().enumerate() {
            let texture =
                context.dependency(&material.origin(), &role("texture.image"), reference)?;
            let texture = context.into_available_dependency(texture)?;
            assert_eq!(
                texture.cache_disposition(),
                DependencyCacheDisposition::Fresh
            );
            self.observation
                .assert_backing(texture.identity().path(), texture.bytes());
            let id = context.resource(&texture)?;
            assert_eq!(id, ResourceIdentityLocalId::new(index as u32 + 2));
            if let Some(io) = &self.replacement_io {
                io.try_insert(
                    texture.identity().path().clone(),
                    Arc::<[u8]>::from(REPLACEMENT_IMAGE),
                )
                .unwrap();
            }
            let repeated =
                context.dependency(&material.origin(), &role("texture.image"), reference)?;
            let repeated = context.into_available_dependency(repeated)?;
            assert_eq!(
                repeated.cache_disposition(),
                DependencyCacheDisposition::Reused
            );
            assert!(std::ptr::eq(texture.bytes(), repeated.bytes()));
            assert_eq!(context.resource(&repeated)?, id);
            self.observation
                .assert_backing(repeated.identity().path(), repeated.bytes());
            if self.mode == Mode::RepeatedRegistration {
                for _ in 0..32 {
                    assert_eq!(context.resource(&texture)?, id);
                }
            }
            if self.mode == Mode::RequiredFailure {
                let failure =
                    context.dependency(&material.origin(), &role("texture.image"), "missing.bin");
                assert!(failure.is_err());
                drop(failure);
                assert!(context.resource(&texture).is_err());
                assert!(
                    context
                        .submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))
                        .is_err()
                );
                return Ok(());
            }
            if self.mode == Mode::Cancellation {
                self.cancellation.cancel();
                assert!(context.resource(&texture).is_err());
                assert!(
                    context
                        .submit(StaticSceneBuilder::new(Presence::Present(&[]), &[]))
                        .is_err()
                );
                return Ok(());
            }
            context.push(
                &mut images,
                ImageAuthoring::session_resource(id, Presence::Absent),
            )?;
        }
        drop(material);
        if self.mode == Mode::InvalidMetadataSource {
            let key = NamespacedName::new("fixture:temperature").unwrap();
            let entries = [MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(0),
                &key,
                ExtensionValueRef::U64(23),
            )];
            return context.submit(
                StaticSceneBuilder::new(Presence::Present(&[]), &[])
                    .with_appearance(images.as_slice(), &[], &[], &[], &[])
                    .with_profile(ProfileAuthoringBatch::new(
                        &[],
                        &[],
                        MetadataAuthoringBatch::new(&entries),
                    )),
            );
        }
        let format = FormatId::new(FORMAT).unwrap();
        let fine_locator = SourceObjectLocator::indexed(SourceObjectKind::Image, 17);
        let fine_sources =
            [
                SourceIdentityAuthoring::new(
                    ResourceIdentityLocalId::new(2),
                    &format,
                    &fine_locator,
                )
                .with_content_digest(ContentDigest::sha256(IMAGE_DIGEST)),
            ];
        let fine_origins = [SourceOriginAuthoring::new(
            ProfileOwner::Image(1),
            SourceIdentityLocalId::new(0),
        )];
        let explicit_identity = ResourceIdentity::new("explicit/resource.bin").unwrap();
        let explicit_resources = [ObservedResourceAuthoring::session_opaque(
            &explicit_identity,
            SessionOpaqueReason::CallerLabel,
        )];
        let fine = self.mode == Mode::FineImage;
        let fine_key = NamespacedName::new("fixture:temperature").unwrap();
        let fine_metadata = [MetadataAuthoringEntry::for_source(
            SourceIdentityLocalId::new(0),
            &fine_key,
            ExtensionValueRef::U64(23),
        )];
        let profile = ProfileAuthoringBatch::new(
            if self.mode == Mode::MixedResources {
                &explicit_resources
            } else {
                &[]
            },
            if fine { &fine_sources } else { &[] },
            MetadataAuthoringBatch::new(if fine { &fine_metadata } else { &[] }),
        )
        .with_source_origins(if fine { &fine_origins } else { &[] });
        if self.mode == Mode::BulkInput {
            context.submit_complete(SceneAuthoringBatch::new(
                SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
                NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
                AppearanceAuthoringBatch::new(images.as_slice(), &[], &[], &[], &[]),
                GeometryAuthoringBatch::empty(),
                DeformationAuthoringBatch::empty(),
                AnimationAuthoringBatch::empty(),
                profile,
            ))?;
        } else {
            context.submit(
                StaticSceneBuilder::new(Presence::Present(&[]), &[])
                    .with_appearance(images.as_slice(), &[], &[], &[], &[])
                    .with_profile(profile),
            )?;
        }
        self.observation.submitted.fetch_add(1, Ordering::SeqCst);
        if self.mode == Mode::SubmitThenFail {
            return Err(context.resource_limit_exceeded("fixture-after-resource-submit", 0));
        }
        Ok(())
    }
}

fn run(mode: Mode) -> (ImportResult<ImportReport>, Arc<Observation>) {
    run_with_limits(mode, ResourceLimitsOverlay::default())
}

fn run_with_limits(
    mode: Mode,
    limits: ResourceLimitsOverlay,
) -> (ImportResult<ImportReport>, Arc<Observation>) {
    let observation = Arc::new(Observation::default());
    let material: Arc<[u8]> = if mode == Mode::InvalidIdentities {
        format!(
            "../textures/image#name.bin\n../textures/{}.bin",
            "t".repeat(520)
        )
        .into_bytes()
        .into()
    } else {
        Arc::from(MATERIAL_BYTES)
    };
    let mut entries = vec![
        (
            AssetPath::new(PRIMARY).unwrap(),
            Arc::<[u8]>::from(PRIMARY_BYTES),
        ),
        (AssetPath::new(MATERIAL).unwrap(), Arc::clone(&material)),
    ];
    let image: Arc<[u8]> = Arc::from(IMAGE);
    for reference in std::str::from_utf8(&material).unwrap().lines() {
        let local = reference.strip_prefix("../textures/").unwrap();
        entries.push((
            AssetPath::new(format!("models/textures/{local}")).unwrap(),
            Arc::clone(&image),
        ));
        // Resolving against the primary document would select this valid but wrong payload.
        entries.push((
            AssetPath::new(format!("textures/{local}")).unwrap(),
            Arc::from(b"decoy".as_slice()),
        ));
    }
    for (path, bytes) in &entries {
        observation.record_backing(path, bytes);
    }
    drop(material);
    drop(image);
    let io = LoggedIo {
        inner: Arc::new(ImmutableMemoryAssetIo::try_from_entries(entries).unwrap()),
        observation: Arc::clone(&observation),
    };
    let result = read_resources(&io, mode, limits, None);
    drop(io);
    assert_eq!(observation.io_drops.load(Ordering::SeqCst), 1);
    assert_eq!(observation.format_drops.load(Ordering::SeqCst), 1);
    (result, observation)
}

fn read_resources(
    io: &LoggedIo,
    mode: Mode,
    limits: ResourceLimitsOverlay,
    replacement_io: Option<Arc<MemoryAssetIo>>,
) -> ImportResult<ImportReport> {
    let observation = &io.observation;
    let cancellation = CancellationToken::new();
    let mut builder = RegistryBuilder::new();
    builder
        .register(ResourceImporter {
            mode,
            observation: Arc::clone(observation),
            cancellation: cancellation.clone(),
            replacement_io,
        })
        .unwrap();
    let registry = builder.freeze(RegistryBuildLimits::default()).unwrap();
    drop(builder);
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_resource_limits(limits),
    ));
    let plan = registry
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    let progress = Arc::clone(observation);
    let result = plan.read_asset(
        io,
        AssetPath::new(PRIMARY).unwrap(),
        ImportOperationControl::default()
            .with_cancellation(cancellation)
            .with_progress_observer(
                move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                    if event.phase() == ImportProgressPhase::AcquireDependency {
                        assert_eq!(event.unit(), ImportProgressUnit::Bytes);
                        progress
                            .dependency_progress
                            .lock()
                            .unwrap()
                            .push((event.completed(), event.total()));
                    }
                    ProgressDecision::Continue
                },
            ),
    );
    drop(plan);
    drop(registry);
    result
}

#[test]
fn nested_acquired_images_keep_real_origins_cached_bytes_and_owned_lifetimes() {
    let (report, observation) = run(Mode::Default);
    let report = report.unwrap();
    assert_eq!(
        *observation.opens.lock().unwrap(),
        [PRIMARY, MATERIAL, TEXTURE]
    );
    assert_eq!(
        *observation.dependency_progress.lock().unwrap(),
        [
            (MATERIAL_BYTES.len() as u64, None),
            ((MATERIAL_BYTES.len() + IMAGE.len()) as u64, None),
        ]
    );
    assert!(
        observation
            .backings
            .lock()
            .unwrap()
            .iter()
            .all(|(_, _, bytes)| bytes.upgrade().is_none()),
        "Scene and evidence must not retain any provider input Arc"
    );
    let observed = report.resources();
    assert_eq!(observed.acquired().len(), 3);
    assert_eq!(observed.requests().len(), 4);
    let material = observed
        .acquired()
        .iter()
        .find(|row| row.identity().value().as_str() == MATERIAL)
        .unwrap();
    let texture = observed
        .acquired()
        .iter()
        .find(|row| row.identity().value().as_str() == TEXTURE)
        .unwrap();
    for request in observed.requests().take(2) {
        assert!(std::ptr::eq(request.origin(), observed.primary()));
        assert!(std::ptr::eq(request.target().unwrap(), material));
        assert!(
            matches!(request.outcome(), baozi_import::ResourceRequestOutcome::Available { target } if std::ptr::eq(target, material))
        );
        assert_eq!(request.role().as_str(), "material.library");
    }
    for request in observed.requests().skip(2) {
        assert!(std::ptr::eq(request.origin(), material));
        assert!(std::ptr::eq(request.target().unwrap(), texture));
        assert!(
            matches!(request.outcome(), baozi_import::ResourceRequestOutcome::Available { target } if std::ptr::eq(target, texture))
        );
        assert_eq!(request.role().as_str(), "texture.image");
    }
    assert_eq!(texture.byte_length(), IMAGE.len() as u64);
    assert_eq!(report.scene().profile_resource_count(), 3);
    assert_eq!(report.scene().source_identity_count(), 0);
    let resources: Vec<_> = report
        .scene()
        .profile_resources()
        .map(|r| r.identity())
        .collect();
    assert_eq!(resources, [PRIMARY, MATERIAL, TEXTURE]);
    for (index, image) in report.scene().images().enumerate() {
        assert_eq!(
            image.encoded_bytes(),
            if index == 0 { PRIMARY_BYTES } else { IMAGE }
        );
        let backings = observation.backings.lock().unwrap();
        let (_, input_address, _) = backings
            .iter()
            .find(|(path, _, _)| path == if index == 0 { PRIMARY } else { TEXTURE })
            .unwrap();
        assert_ne!(image.encoded_bytes().as_ptr() as usize, *input_address);
        assert!(
            report
                .scene()
                .source_origin(image.metadata_owner())
                .unwrap()
                .is_none()
        );
        let resource = if index == 0 {
            observed.primary()
        } else {
            texture
        };
        assert_eq!(resource.byte_length(), image.encoded_bytes().len() as u64);
    }
    let (scene, evidence) = report.into_parts();
    drop(evidence);
    drop(observation);
    let bytes = scene.images().nth(1).unwrap().encoded_bytes().to_vec();
    drop(scene);
    assert_eq!(bytes, IMAGE);
}

#[test]
fn nested_shared_cache_survives_provider_replacement_and_scenes_own_their_bytes() {
    let memory = Arc::new(MemoryAssetIo::new());
    let first_observation = Arc::new(Observation::default());
    for (path, bytes) in [
        (PRIMARY, PRIMARY_BYTES),
        (MATERIAL, MATERIAL_BYTES),
        (TEXTURE, IMAGE),
    ] {
        let path = AssetPath::new(path).unwrap();
        let bytes: Arc<[u8]> = Arc::from(bytes);
        first_observation.record_backing(&path, &bytes);
        memory.try_insert(path, bytes).unwrap();
    }
    let first_io = LoggedIo {
        inner: memory.clone(),
        observation: Arc::clone(&first_observation),
    };
    let first = read_resources(
        &first_io,
        Mode::Default,
        ResourceLimitsOverlay::default(),
        Some(Arc::clone(&memory)),
    )
    .unwrap();
    drop(first_io);

    let second_observation = Arc::new(Observation::default());
    for path in [PRIMARY, MATERIAL, TEXTURE] {
        let path = AssetPath::new(path).unwrap();
        let opened = memory.open(&path).unwrap();
        let bytes = opened.shared_bytes().unwrap();
        second_observation.record_backing(&path, bytes);
        if path.as_str() != PRIMARY {
            let backings = first_observation.backings.lock().unwrap();
            let (_, original_address, original) = backings
                .iter()
                .find(|(candidate, _, _)| candidate == path.as_str())
                .unwrap();
            assert_ne!(bytes.as_ptr() as usize, *original_address);
            assert!(original.upgrade().is_none());
        }
    }
    let second_io = LoggedIo {
        inner: memory.clone(),
        observation: Arc::clone(&second_observation),
    };
    let second = read_resources(
        &second_io,
        Mode::Default,
        ResourceLimitsOverlay::default(),
        None,
    )
    .unwrap();
    drop(second_io);
    drop(memory);

    for observation in [&first_observation, &second_observation] {
        assert_eq!(
            *observation.opens.lock().unwrap(),
            [PRIMARY, MATERIAL, TEXTURE]
        );
        assert_eq!(observation.io_drops.load(Ordering::SeqCst), 1);
        assert_eq!(observation.format_drops.load(Ordering::SeqCst), 1);
        assert!(
            observation
                .backings
                .lock()
                .unwrap()
                .iter()
                .all(|(_, _, bytes)| bytes.upgrade().is_none())
        );
    }
    let limits = SceneSnapshotLimits::try_new(64 * 1024, 256, 100_000).unwrap();
    let first_snapshot = first.scene().capture_snapshot(limits).unwrap();
    let second_snapshot = second.scene().capture_snapshot(limits).unwrap();
    assert_ne!(first_snapshot.digest(), second_snapshot.digest());
    let (first_scene, first_evidence) = first.into_parts();
    let (second_scene, second_evidence) = second.into_parts();
    drop(first_evidence);
    drop(second_evidence);
    for (scene, expected, snapshot, observation) in [
        (&first_scene, IMAGE, &first_snapshot, &first_observation),
        (
            &second_scene,
            REPLACEMENT_IMAGE,
            &second_snapshot,
            &second_observation,
        ),
    ] {
        assert_eq!(scene.profile_resource_count(), 3);
        let image = scene.images().nth(1).unwrap();
        assert_eq!(image.encoded_bytes(), expected);
        let backings = observation.backings.lock().unwrap();
        let (_, input_address, _) = backings
            .iter()
            .find(|(path, _, _)| path == TEXTURE)
            .unwrap();
        assert_ne!(image.encoded_bytes().as_ptr() as usize, *input_address);
        assert_eq!(
            scene.capture_snapshot(limits).unwrap().digest(),
            snapshot.digest()
        );
    }
    drop(first_observation);
    drop(second_observation);
    assert_eq!(first_scene.images().nth(1).unwrap().encoded_bytes(), IMAGE);
    assert_eq!(
        second_scene.images().nth(1).unwrap().encoded_bytes(),
        REPLACEMENT_IMAGE
    );
}

#[test]
fn simultaneous_nested_reports_keep_endpoints_after_scene_drop() {
    let (a, _) = run(Mode::Default);
    let (b, _) = run(Mode::Default);
    let (a_scene, a_evidence) = a.unwrap().into_parts();
    let (b_scene, b_evidence) = b.unwrap().into_parts();
    let a = a_evidence.resources();
    let b = b_evidence.resources();
    let request = a.requests().nth(2).unwrap();
    let copied_request = request;
    let texture = a.requests().nth(2).unwrap().target().unwrap();
    let role = a.requests().nth(2).unwrap().role();
    let reference = a.requests().nth(2).unwrap().reference();
    let authored = a.requests().nth(2).unwrap().authored_reference();
    drop(a_scene);
    drop(b_scene);

    for (owner, foreign) in [(a, b), (b, a)] {
        let primary = owner.requests().next().unwrap().origin();
        let material = owner.requests().next().unwrap().target().unwrap();
        let baozi_import::ResourceRequestOutcome::Available { target: texture } =
            owner.requests().nth(2).unwrap().outcome()
        else {
            panic!("nested texture request must be available")
        };
        assert!(std::ptr::eq(primary, owner.primary()));
        assert_eq!(primary.identity().value().as_str(), PRIMARY);
        assert_eq!(primary.byte_length(), PRIMARY_BYTES.len() as u64);
        assert_eq!(material.identity().value().as_str(), MATERIAL);
        assert_eq!(material.byte_length(), MATERIAL_BYTES.len() as u64);
        assert_eq!(texture.identity().value().as_str(), TEXTURE);
        assert_eq!(texture.byte_length(), IMAGE.len() as u64);
        for (index, request) in owner.requests().enumerate() {
            let (origin, target) = if index < 2 {
                (primary, material)
            } else {
                (material, texture)
            };
            assert!(std::ptr::eq(request.origin(), origin));
            assert!(std::ptr::eq(request.target().unwrap(), target));
            for endpoint in [request.origin(), request.target().unwrap()] {
                assert!(
                    owner
                        .acquired()
                        .iter()
                        .any(|row| std::ptr::eq(row, endpoint))
                );
                assert!(
                    !foreign
                        .acquired()
                        .iter()
                        .any(|row| std::ptr::eq(row, endpoint))
                );
            }
        }
    }

    drop(b_evidence);
    assert!(std::ptr::eq(request.origin(), copied_request.origin()));
    assert!(std::ptr::eq(copied_request.target().unwrap(), texture));
    assert_eq!(role.as_str(), "texture.image");
    assert_eq!(
        copied_request.requirement(),
        DependencyRequirement::Required
    );
    assert!(matches!(
        reference,
        baozi_import::ResourceReference::Normalized(identity)
            if identity.value().as_str() == TEXTURE
    ));
    assert_eq!(authored.spelling(), Some("../textures/color.bin"));
    assert_eq!(a_evidence.source().as_str(), PRIMARY);
    assert_eq!(texture.byte_length(), IMAGE.len() as u64);
}

#[test]
fn shared_dependencies_enforce_local_and_total_bytes_with_cached_references() {
    let total = (PRIMARY_BYTES.len() + MATERIAL_BYTES.len() + IMAGE.len()) as u64;
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_dependency_asset_bytes = Some(IMAGE.len() as u64);
    limits.max_total_asset_bytes = Some(total);
    limits.max_dependency_acquisition_work = Some(2);
    let (exact, _) = run_with_limits(Mode::Default, limits.clone());
    assert_eq!(
        exact
            .unwrap()
            .scene()
            .images()
            .nth(1)
            .unwrap()
            .encoded_bytes(),
        IMAGE
    );

    for local in [true, false] {
        let mut denied_limits = limits.clone();
        let limit = if local {
            IMAGE.len() as u64 - 1
        } else {
            total - 1
        };
        if local {
            denied_limits.max_dependency_asset_bytes = Some(limit);
        } else {
            denied_limits.max_total_asset_bytes = Some(limit);
        }
        let (failure, observation) = run_with_limits(Mode::Default, denied_limits);
        let failure = failure.unwrap_err().into_operation_failure().unwrap();
        match failure.cause() {
            ImportCause::Scope(abort) if local => assert!(matches!(
                abort.cause(),
                ScopeAbortCause::ResourceLimit {
                    resource: "asset-bytes",
                    limit: actual,
                }
                    if *actual == limit
            )),
            ImportCause::Scope(abort) => assert!(matches!(
                abort.cause(),
                ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                    class: CounterClass::Attempted,
                    dimension: ImportDimension::TotalAssetBytes,
                    value,
                    limit: actual,
                }) if *value == total && *actual == limit
            )),
            cause => panic!("shared dependency byte refusal must preserve its cause: {cause:?}"),
        }
        assert_eq!(
            *observation.opens.lock().unwrap(),
            [PRIMARY, MATERIAL, TEXTURE]
        );
        assert_eq!(
            *observation.dependency_progress.lock().unwrap(),
            [(MATERIAL_BYTES.len() as u64, None)]
        );
        assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn acquired_image_submission_obeys_the_exact_live_byte_budget() {
    let (baseline, _) = run(Mode::Default);
    let peak = baseline.unwrap().resource_usage().peak_live_bytes();
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_live_bytes = Some(peak);
    let (exact, _) = run_with_limits(Mode::Default, limits.clone());
    let exact = exact.unwrap();
    assert_eq!(exact.resource_usage().peak_live_bytes(), peak);
    assert_eq!(
        exact.scene().images().nth(1).unwrap().encoded_bytes(),
        IMAGE
    );

    limits.max_live_bytes = Some(peak - 1);
    let (denied, _) = run_with_limits(Mode::Default, limits);
    let failure = denied.unwrap_err().into_operation_failure().unwrap();
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                    class: CounterClass::Live,
                    value,
                    limit,
                    ..
                }) if *value == peak && *limit == peak - 1
            )
    ));
}

#[test]
fn repeated_registration_reuses_one_resource_identity_and_snapshot() {
    let (once, _) = run(Mode::Default);
    let (repeated, observation) = run(Mode::RepeatedRegistration);
    let once = once.unwrap();
    let repeated = repeated.unwrap();
    assert_eq!(
        *observation.opens.lock().unwrap(),
        [PRIMARY, MATERIAL, TEXTURE]
    );
    assert_eq!(repeated.scene().profile_resource_count(), 3);
    assert_eq!(repeated.resources().acquired().len(), 3);
    assert_eq!(
        repeated.resources().requests().len(),
        once.resources().requests().len(),
        "registration reuses the snapshot without another dependency request"
    );
}

#[test]
fn bulk_and_convenience_authoring_complete_the_same_acquired_resources() {
    let (convenience, _) = run(Mode::Default);
    let (bulk, _) = run(Mode::BulkInput);
    let convenience = convenience.unwrap();
    let bulk = bulk.unwrap();
    let limits = SceneSnapshotLimits::try_new(64 * 1024, 256, 100_000).unwrap();
    assert_eq!(
        convenience
            .scene()
            .capture_snapshot(limits)
            .unwrap()
            .digest(),
        bulk.scene().capture_snapshot(limits).unwrap().digest(),
    );
}

#[test]
fn supplied_image_source_and_owner_ids_survive_host_resource_completion() {
    let (report, _) = run(Mode::FineImage);
    let report = report.unwrap();
    let scene = report.scene();
    let image = scene.images().nth(1).unwrap();
    let source = scene
        .source_origin(image.metadata_owner())
        .unwrap()
        .unwrap();
    assert_eq!(scene.source_identity_count(), 1);
    assert_eq!(source.index(), 0, "producer source IDs must not shift");
    assert_eq!(source.resource().index(), 2);
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Image,
            index: 17
        }
    );
    assert_eq!(image.encoded_bytes(), IMAGE);
    assert_eq!(
        source.content_digest(),
        Some((DigestAlgorithm::Sha256, &IMAGE_DIGEST[..]))
    );
    let metadata: Vec<_> = source.metadata_entries().collect();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].key(), "fixture:temperature");
    assert_eq!(metadata[0].value(), baozi_core::MetadataValueRef::U64(23));
}

#[test]
fn automatic_resource_labels_are_generated_dense_ordinals() {
    let (report, observation) = run(Mode::InvalidIdentities);
    let report = report.unwrap();
    assert_eq!(observation.opens.lock().unwrap().len(), 4);
    let image_addresses: Vec<_> = observation
        .backings
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _, _)| path.starts_with("models/textures/"))
        .map(|(_, address, _)| *address)
        .collect();
    assert_eq!(image_addresses.len(), 2);
    assert_eq!(image_addresses[0], image_addresses[1]);
    for (index, resource) in report.scene().profile_resources().enumerate().skip(2) {
        assert_eq!(resource.identity(), format!("session/resource/{index}"));
        assert_eq!(
            resource.stability(),
            ProfileResourceStabilityRef::SessionOpaque(ProfileSessionOpaqueReason::Generated)
        );
    }
    assert_ne!(
        report
            .scene()
            .profile_resources()
            .nth(2)
            .unwrap()
            .identity(),
        report
            .scene()
            .profile_resources()
            .nth(3)
            .unwrap()
            .identity()
    );
}

#[test]
fn registered_and_explicit_resource_tables_cannot_be_mixed_or_renumbered() {
    let (failure, observation) = run(Mode::MixedResources);
    let failure = failure.unwrap_err().into_operation_failure().unwrap();
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::DescriptorContract { code: "authoring-resource-tables-mixed" }))
    );
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
}

#[test]
fn resource_completion_does_not_make_invalid_source_metadata_valid() {
    let (failure, observation) = run(Mode::InvalidMetadataSource);
    let failure = failure.unwrap_err().into_operation_failure().unwrap();
    let expected = SceneValidationError::MetadataSourceOutOfRange {
        entry: 0,
        source_index: 0,
        source_count: 0,
    };
    assert_eq!(failure.scene_validation_error(), Some(&expected));
    assert!(matches!(failure.cause(), ImportCause::SceneValidation(error) if *error == expected));
    assert_eq!(failure.cause().owner(), CauseOwner::Core);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
}

#[test]
fn registered_resources_cannot_erase_failure_latches_or_publish_after_submit_failure() {
    for mode in [
        Mode::RequiredFailure,
        Mode::Cancellation,
        Mode::SubmitThenFail,
    ] {
        let (failure, observation) = run(mode);
        let failure = failure.unwrap_err().into_operation_failure().unwrap();
        match mode {
            Mode::RequiredFailure => {
                let context = failure
                    .cause()
                    .dependency_context()
                    .expect("required dependency origin must remain available");
                assert_eq!(failure.cause().owner(), CauseOwner::Io);
                assert_eq!(context.origin().path().as_str(), MATERIAL);
                assert_eq!(context.role(), &role("texture.image"));
                assert_eq!(context.requested_reference(), Some("missing.bin"));
            }
            Mode::Cancellation => {
                assert_eq!(failure.cause().owner(), CauseOwner::Operation);
                assert!(
                    matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled { .. })))
                );
            }
            Mode::SubmitThenFail => assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "fixture-after-resource-submit", limit: 0 }))
            ),
            _ => unreachable!(),
        }
        assert_eq!(
            observation.submitted.load(Ordering::SeqCst),
            usize::from(mode == Mode::SubmitThenFail)
        );
    }
}
