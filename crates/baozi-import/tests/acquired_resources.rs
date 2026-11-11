#![allow(
    clippy::result_large_err,
    reason = "resource handoff tests retain complete terminal failure evidence"
)]

use std::fmt::Write as _;
use std::num::NonZeroU64;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use baozi_core::{
    DigestAlgorithm, NamespacedName, ProfileResourceStabilityRef, ProfileSessionOpaqueReason,
    ProvenanceKindRef, SceneSnapshotLimits, SceneValidationError, SourceObjectLocatorRef,
};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, ContentDigest, DeformationAuthoringBatch,
    ExtensionValueRef, FormatId, GeometryAuthoringBatch, ImageAuthoring, LineageAuthoringBatch,
    MetadataAuthoringBatch, MetadataAuthoringEntry, NodeAuthoringBatch, ObservedResourceAuthoring,
    OperationKind, OptionsDigest, OwnerProvenanceAuthoring, Presence, ProfileAuthoringBatch,
    ProfileOwner, ProvenanceLocalId, ProvenanceNodeAuthoring, ProvenanceOperationAuthoring,
    ResourceIdentity, ResourceIdentityLocalId, ResourceSnapshotAuthoring, SceneAuthoringBatch,
    SceneSpace, SessionOpaqueReason, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SpatialAuthoringBatch, StaticSceneBuilder,
};
use baozi_import::{
    CauseOwner, CompiledOptions, DependencyRequirement, DependencyRoleId, DetectionOutcome,
    DetectionResult, DetectionScope, Format, FormatDescriptor, FormatEncoding, ImportCause,
    ImportDimension, ImportOperationControl, ImportReport, ImportRequest, ImportResult,
    NoFormatOptions, OptionCompileError, OptionCompileLimits, ParseContext, ParseResult,
    ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope, RegistryBuilder,
    ScopeAbortCause,
};
use baozi_io::{
    AssetIo, AssetOpenError, AssetOpenWorkError, AssetPath, AuthorityDomain,
    ImmutableMemoryAssetIo, OpenedAsset,
};
use baozi_operation::{CancellationToken, ControlCause};
use sha2::{Digest, Sha256};

const FORMAT: &str = "dev.baozi.test.acquired-resources";
const PRIMARY: &str = "models/asset.resources";
const MATERIAL: &str = "models/materials/library.side";
const TEXTURE: &str = "models/textures/color.bin";
const PRIMARY_BYTES: &[u8] = b"materials/library.side";
const MATERIAL_BYTES: &[u8] = b"../textures/color.bin";
const IMAGE: &[u8] = b"\x89PNG\r\n\x1a\nowned-encoded-payload";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Default,
    BulkInput,
    RepeatedRegistration,
    FineImage,
    InvalidMetadataSource,
    InvalidIdentities,
    MixedResources,
    MixedSnapshots,
    RequiredFailure,
    Cancellation,
    SubmitThenFail,
}

#[derive(Default)]
struct Observation {
    opens: Mutex<Vec<String>>,
    io_drops: AtomicUsize,
    format_drops: AtomicUsize,
    submitted: AtomicUsize,
}

struct LoggedIo {
    inner: ImmutableMemoryAssetIo,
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
        let reference = std::str::from_utf8(context.primary_bytes()).unwrap();
        let primary_origin = context.root_origin();
        let material = context.dependency(&primary_origin, &role("material.library"), reference)?;
        let material = context.into_available_dependency(material)?;
        assert_eq!(
            context.resource(&material)?,
            ResourceIdentityLocalId::new(1)
        );
        let repeated = context.dependency(&primary_origin, &role("material.library"), reference)?;
        let repeated = context.into_available_dependency(repeated)?;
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
            let id = context.resource(&texture)?;
            assert_eq!(id, ResourceIdentityLocalId::new(index as u32 + 2));
            let repeated =
                context.dependency(&material.origin(), &role("texture.image"), reference)?;
            let repeated = context.into_available_dependency(repeated)?;
            assert_eq!(context.resource(&repeated)?, id);
            assert_eq!(texture.bytes(), IMAGE);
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
            let provenance = [ProvenanceNodeAuthoring::operation(
                ProvenanceOperationAuthoring::new(
                    &OperationKind::Generated,
                    OptionsDigest::sha256([0; 32]),
                    &[],
                    &[],
                ),
            )];
            let references = [ProvenanceLocalId::new(0)];
            let owners = [
                ProfileOwner::Scene,
                ProfileOwner::SyntheticRoot,
                ProfileOwner::Image(0),
                ProfileOwner::Image(1),
            ]
            .map(|owner| OwnerProvenanceAuthoring::new(owner, &references));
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
                        LineageAuthoringBatch::new(&[], &[], &provenance, &owners),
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
                .with_content_digest(ContentDigest::sha256(Sha256::digest(IMAGE).into())),
            ];
        let fine_provenance = [ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(
            0,
        ))];
        let fine_roots = [ProvenanceLocalId::new(0)];
        let fine_owners = [OwnerProvenanceAuthoring::new(
            ProfileOwner::Image(1),
            &fine_roots,
        )];
        let explicit_identity = ResourceIdentity::new("explicit/resource.bin").unwrap();
        let explicit_resources = [ObservedResourceAuthoring::session_opaque(
            &explicit_identity,
            SessionOpaqueReason::CallerLabel,
        )];
        let explicit_snapshots = [ResourceSnapshotAuthoring::snapshotted(b"explicit")];
        let fine = self.mode == Mode::FineImage;
        let fine_key = NamespacedName::new("fixture:temperature").unwrap();
        let fine_metadata = [MetadataAuthoringEntry::for_source(
            SourceIdentityLocalId::new(0),
            &fine_key,
            ExtensionValueRef::U64(23),
        )];
        let profile = ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(
                if self.mode == Mode::MixedResources {
                    &explicit_resources
                } else {
                    &[]
                },
                if fine { &fine_sources } else { &[] },
                if fine { &fine_provenance } else { &[] },
                if fine { &fine_owners } else { &[] },
            ),
            MetadataAuthoringBatch::new(if fine { &fine_metadata } else { &[] }),
        )
        .with_resource_snapshots(if self.mode == Mode::MixedSnapshots {
            &explicit_snapshots
        } else {
            &[]
        });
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
    let observation = Arc::new(Observation::default());
    let cancellation = CancellationToken::new();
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
    for reference in std::str::from_utf8(&material).unwrap().lines() {
        let local = reference.strip_prefix("../textures/").unwrap();
        entries.push((
            AssetPath::new(format!("models/textures/{local}")).unwrap(),
            Arc::from(IMAGE),
        ));
        // Resolving against the primary document would select this valid but wrong payload.
        entries.push((
            AssetPath::new(format!("textures/{local}")).unwrap(),
            Arc::from(b"decoy".as_slice()),
        ));
    }
    let io = LoggedIo {
        inner: ImmutableMemoryAssetIo::try_from_entries(entries).unwrap(),
        observation: Arc::clone(&observation),
    };
    let mut builder = RegistryBuilder::new();
    builder
        .register(ResourceImporter {
            mode,
            observation: Arc::clone(&observation),
            cancellation: cancellation.clone(),
        })
        .unwrap();
    let registry = builder.freeze(RegistryBuildLimits::default()).unwrap();
    drop(builder);
    let plan = registry
        .plan(&ImportRequest::new(), OptionCompileLimits::default())
        .unwrap();
    let result = plan.read_asset(
        &io,
        AssetPath::new(PRIMARY).unwrap(),
        ImportOperationControl::default().with_cancellation(cancellation),
    );
    drop(plan);
    drop(registry);
    drop(io);
    assert_eq!(observation.io_drops.load(Ordering::SeqCst), 1);
    assert_eq!(observation.format_drops.load(Ordering::SeqCst), 1);
    (result, observation)
}

fn assert_released(report: &ImportReport) {
    assert_eq!(report.ledger().current_live_bytes(), 0);
    assert_eq!(report.ledger().active_reservations(), 0);
}

#[test]
fn nested_acquired_images_keep_real_origins_cached_bytes_and_owned_lifetimes() {
    let (report, observation) = run(Mode::Default);
    let report = report.unwrap();
    assert_eq!(
        *observation.opens.lock().unwrap(),
        [PRIMARY, MATERIAL, TEXTURE]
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
    for request in &observed.requests()[..2] {
        assert_eq!(request.origin(), observed.primary());
        assert!(
            matches!(request.outcome(), baozi_import::ResourceRequestOutcome::Available { target } if *target == material.id())
        );
        assert_eq!(request.role().as_str(), "material.library");
    }
    for request in &observed.requests()[2..] {
        assert_eq!(request.origin(), material.id());
        assert!(
            matches!(request.outcome(), baozi_import::ResourceRequestOutcome::Available { target } if *target == texture.id())
        );
        assert_eq!(request.role().as_str(), "texture.image");
    }
    assert_eq!(texture.byte_length(), IMAGE.len() as u64);
    assert_eq!(
        texture.content_digest().as_bytes(),
        <[u8; 32]>::from(Sha256::digest(IMAGE))
    );
    assert_eq!(report.scene().profile_resource_count(), 3);
    assert_eq!(report.scene().source_identity_count(), 3);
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
        let sources: Vec<_> = report
            .scene()
            .owner_provenance(image.metadata_owner())
            .unwrap()
            .collect();
        assert_eq!(sources.len(), 1);
        let ProvenanceKindRef::Source(source) = sources[0].kind() else {
            panic!("resource source")
        };
        assert_eq!(source.resource().index(), if index == 0 { 0 } else { 2 });
        assert_eq!(
            source.resource().identity(),
            if index == 0 { PRIMARY } else { TEXTURE }
        );
        assert_eq!(
            source.content_digest().unwrap(),
            (
                DigestAlgorithm::Sha256,
                Sha256::digest(image.encoded_bytes()).as_slice()
            )
        );
    }
    assert_released(&report);
    let (scene, evidence) = report.into_parts();
    drop(evidence);
    let bytes = scene.images().nth(1).unwrap().encoded_bytes().to_vec();
    drop(scene);
    assert_eq!(bytes, IMAGE);
}

#[test]
fn repeated_registration_reuses_one_resource_identity_and_the_cached_digest() {
    let (once, _) = run(Mode::Default);
    let (repeated, observation) = run(Mode::RepeatedRegistration);
    let once = once.unwrap();
    let repeated = repeated.unwrap();
    assert_eq!(
        *observation.opens.lock().unwrap(),
        [PRIMARY, MATERIAL, TEXTURE]
    );
    assert_eq!(repeated.scene().profile_resource_count(), 3);
    assert_eq!(
        repeated
            .ledger()
            .dimension(ImportDimension::WorkUnits)
            .unwrap()
            .consumed(),
        once.ledger()
            .dimension(ImportDimension::WorkUnits)
            .unwrap()
            .consumed(),
        "registration and observation finalization must reuse each snapshot's cached hash"
    );
    assert_released(&once);
    assert_released(&repeated);
}

#[test]
fn bulk_and_convenience_authoring_complete_the_same_acquired_resource_sources() {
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
    assert_released(&convenience);
    assert_released(&bulk);
}

#[test]
fn supplied_image_source_and_owner_ids_survive_host_resource_completion() {
    let (report, _) = run(Mode::FineImage);
    let report = report.unwrap();
    let scene = report.scene();
    let image = scene.images().nth(1).unwrap();
    let source = scene
        .owner_provenance(image.metadata_owner())
        .unwrap()
        .next()
        .unwrap();
    let ProvenanceKindRef::Source(source) = source.kind() else {
        panic!("fine image source")
    };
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
    let metadata: Vec<_> = source.metadata_entries().collect();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].key(), "fixture:temperature");
    assert_eq!(metadata[0].value(), baozi_core::MetadataValueRef::U64(23));
    assert_released(&report);
}

#[test]
fn invalid_logical_identities_use_digest_and_dense_ordinal_without_truncation() {
    let (report, observation) = run(Mode::InvalidIdentities);
    let report = report.unwrap();
    assert_eq!(observation.opens.lock().unwrap().len(), 4);
    let mut expected_digest = String::new();
    for byte in Sha256::digest(IMAGE) {
        write!(expected_digest, "{byte:02x}").unwrap();
    }
    for (index, resource) in report.scene().profile_resources().enumerate().skip(2) {
        assert_eq!(
            resource.identity(),
            format!("resource/{index}/sha256/{expected_digest}")
        );
        assert_eq!(
            resource.stability(),
            ProfileResourceStabilityRef::SessionOpaque(ProfileSessionOpaqueReason::SessionFallback)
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
    assert_released(&report);
}

#[test]
fn registered_and_explicit_resource_tables_cannot_be_mixed_or_renumbered() {
    for mode in [Mode::MixedResources, Mode::MixedSnapshots] {
        let (failure, observation) = run(mode);
        let failure = failure.unwrap_err().into_operation_failure().unwrap();
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::DescriptorContract { code: "authoring-resource-tables-mixed" }))
        );
        assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
    }
}

#[test]
fn default_sources_do_not_make_invalid_source_metadata_valid() {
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
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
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
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
    }
}
