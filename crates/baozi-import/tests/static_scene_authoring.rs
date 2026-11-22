#![allow(
    clippy::result_large_err,
    reason = "authoring regressions preserve complete terminal evidence for their assertions"
)]

use std::error::Error;
use std::sync::Arc;

use baozi_core::{
    AttributeData, Color, LightDefinition, LightKind, LocalAxes, SceneSnapshot, SceneSnapshotLimits,
};
use baozi_import::authoring::{
    AlphaMode, AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain,
    AttributeSemantic, AuthoredTransform, AuthoringRange, ColorInterpretation, ContentDigest,
    DeformationAuthoringBatch, FormatId, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, ImageAuthoring, ImageLocalId, LogicalMeshLocalId, MaterialAuthoring,
    MaterialBindingAuthoring, MaterialFactors, MaterialLocalId, MetadataAuthoringBatch,
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent, ObservedResourceAuthoring,
    Presence, ProfileAuthoringBatch, ProfileOwner, ResourceIdentity, ResourceIdentityLocalId,
    SamplerAuthoring, SamplerLocalId, SamplerState, SceneAuthoringBatch, SceneSpace,
    SessionOpaqueReason, ShadingModel, SourceIdentityAuthoring, SourceIdentityLocalId,
    SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring, SpatialAuthoringBatch,
    TextureAuthoring, TextureBlendOperation, TextureChannelSwizzle, TextureLocalId, TextureRole,
    TextureStrength, TextureTransform,
};
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, DetectionOutcome, DetectionResult,
    DetectionScope, Format, FormatCapability, FormatDescriptor, FormatEncoding, ImportCause,
    ImportConfigOverlay, ImportOperationControl, ImportPlan, ImportProgressPhase,
    ImportProgressUnit, ImportReport, ImportRequest, ImportRequestLayer, ImportResult,
    NoFormatOptions, OptionCompileError, OptionCompileLimits, ParseContext, ParseResult,
    ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope, RegistryBuilder,
    ResourceLimitsOverlay, SceneValidationDomain, SceneValidationError, SceneValidationLimit,
};
use baozi_io::{AssetIo, AssetPath, ImmutableMemoryAssetIo, MemoryAssetIo};
use baozi_operation::{ProgressDecision, ProgressEvent};

const FORMAT: &str = "dev.baozi.test.static-scene";
const PATH: &str = "models/triangle.static";
const SOURCE: &[u8] = b"abc";
const SOURCE_DIGEST: [u8; 32] = [
    0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
    0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
];
const IMAGE: &[u8] = b"encoded-image";

#[derive(Clone, Copy)]
enum Input {
    Triangle,
    TwoMeshes,
    Appearance,
    ImplicitSampler,
    PrimaryImage,
    KnownSpace,
    EmptyPresent,
    EmptyAbsent,
    InvalidIndex,
    InvalidParent,
    Metadata,
    BulkDefault,
    PrimarySource,
    FineProfile,
    InvalidSourceOrigin,
    Lights(usize),
    ExplicitResourceImage {
        resource: u32,
        snapshot_bytes: Option<&'static [u8]>,
    },
}

struct CustomImporter {
    input: Input,
}

impl Format for CustomImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(FormatId::new(FORMAT).unwrap(), "Static Scene fixture")
            .extensions(["static"])
            .encoding(FormatEncoding::Binary)
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .build()
            .unwrap()
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _options: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        if let Input::Lights(count) = self.input {
            let lights = [LightDefinition::try_from_scaled_linear_srgb(
                LightKind::point(None).unwrap(),
                LocalAxes::STANDARD,
                Color::WHITE,
                1.0,
            )
            .unwrap(); 2];
            let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
            let nodes = [0, 1].map(|index| {
                NodeAuthoringNode::new(
                    Presence::Absent,
                    AuthoredTransform::identity_trs(),
                    Presence::Absent,
                    Presence::Present(baozi_import::authoring::LightLocalId::new(index)),
                )
            });
            return scope.submit(
                SceneAuthoringBatch::from_nodes(
                    Presence::Present(&roots[..count]),
                    &nodes[..count],
                )
                .with_spatial_definitions(&[], &lights[..count]),
            );
        }
        if matches!(self.input, Input::EmptyPresent | Input::EmptyAbsent) {
            let roots = if matches!(self.input, Input::EmptyPresent) {
                Presence::Present(&[][..])
            } else {
                Presence::Absent
            };
            return scope.submit(SceneAuthoringBatch::from_nodes(roots, &[]));
        }

        if matches!(self.input, Input::InvalidSourceOrigin) {
            let origins = [SourceOriginAuthoring::new(
                ProfileOwner::Scene,
                SourceIdentityLocalId::new(0),
            )];
            let images = [ImageAuthoring::session_resource(
                ResourceIdentityLocalId::new(0),
                Presence::Absent,
            )];
            return scope.submit(
                SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                    .with_appearance(&images, &[], &[], &[], &[])
                    .with_profile(ProfileAuthoringBatch::empty().with_source_origins(&origins)),
            );
        }

        if let Input::ExplicitResourceImage {
            resource,
            snapshot_bytes,
        } = self.input
        {
            let identity = ResourceIdentity::new(PATH).unwrap();
            let row = ObservedResourceAuthoring::session_opaque(
                &identity,
                SessionOpaqueReason::CallerLabel,
            );
            let resources = [match snapshot_bytes {
                Some(bytes) => row.with_snapshot_bytes(bytes),
                None => row,
            }];
            let format = FormatId::new(FORMAT).unwrap();
            let locator = SourceObjectLocator::indexed(SourceObjectKind::Image, 17);
            let sources =
                [
                    SourceIdentityAuthoring::new(
                        ResourceIdentityLocalId::new(0),
                        &format,
                        &locator,
                    )
                    .with_content_digest(ContentDigest::sha256(SOURCE_DIGEST)),
                ];
            let origins = [SourceOriginAuthoring::new(
                ProfileOwner::Image(0),
                SourceIdentityLocalId::new(0),
            )];
            let profile =
                ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::empty())
                    .with_source_origins(&origins);
            let images = [ImageAuthoring::session_resource(
                ResourceIdentityLocalId::new(resource),
                Presence::Absent,
            )];
            return scope.submit(
                SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                    .with_appearance(&images, &[], &[], &[], &[])
                    .with_profile(profile),
            );
        }

        let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
        let second_parent = if matches!(self.input, Input::InvalidParent) {
            Presence::Present(NodeParent::new(NodeLocalId::new(3), 0))
        } else {
            Presence::Absent
        };
        let nodes = [
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )
            .with_name("triangle"),
            NodeAuthoringNode::new(
                second_parent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            ),
        ];
        let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let mut attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
        ];
        let indices = [
            0,
            1,
            if matches!(self.input, Input::InvalidIndex) {
                3
            } else {
                2
            },
        ];
        let has_appearance = matches!(
            self.input,
            Input::Appearance | Input::ImplicitSampler | Input::PrimaryImage
        );
        let material = if has_appearance {
            baozi_import::authoring::MaterialAssignment::Authored(MaterialLocalId::new(0))
        } else {
            baozi_import::authoring::MaterialAssignment::Unspecified
        };
        let primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&indices),
                material,
                AuthoringRange::new(0, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&indices),
                baozi_import::authoring::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 1),
            ),
        ];
        let meshes = [
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1)),
            GeometryLogicalMeshAuthoring::new(AuthoringRange::new(1, 1)),
        ];
        let instances = [
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(1)),
        ];
        let row_count = if matches!(self.input, Input::TwoMeshes) {
            2
        } else {
            1
        };
        let node_count = if matches!(self.input, Input::InvalidParent) {
            2
        } else {
            row_count
        };
        let roots = Presence::Present(&roots[..row_count]);
        let nodes = &nodes[..node_count];
        let meshes = &meshes[..row_count];
        let primitives = &primitives[..row_count];
        let attributes = &mut attributes[..row_count];
        let instances = &instances[..row_count];

        if matches!(self.input, Input::BulkDefault) {
            return scope.submit(SceneAuthoringBatch::new(
                SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
                NodeAuthoringBatch::new(roots, nodes),
                AppearanceAuthoringBatch::empty(),
                GeometryAuthoringBatch::new(meshes, primitives, attributes, instances),
                DeformationAuthoringBatch::empty(),
                AnimationAuthoringBatch::empty(),
                ProfileAuthoringBatch::empty(),
            ));
        }

        // The submission helper aligns empty deformation rows without inventing source origins.
        let mut builder = SceneAuthoringBatch::from_nodes(roots, nodes)
            .with_geometry(meshes, primitives, attributes, instances);
        if matches!(self.input, Input::Metadata) {
            let key = baozi_core::NamespacedName::new("fixture:temperature").unwrap();
            let entries = [baozi_import::authoring::MetadataAuthoringEntry::new(
                ProfileOwner::Primitive(0),
                &key,
                baozi_import::authoring::ExtensionValueRef::F64(23.5),
            )];
            return scope.submit(builder.with_metadata(MetadataAuthoringBatch::new(&entries)));
        }
        if matches!(self.input, Input::PrimarySource) {
            let format = scope.selected_format_id();
            let locator = SourceObjectLocator::indexed(SourceObjectKind::Primitive, 17);
            let sources = [SourceIdentityAuthoring::new(
                ResourceIdentityLocalId::new(0),
                format,
                &locator,
            )];
            let origins = [SourceOriginAuthoring::new(
                ProfileOwner::Primitive(0),
                SourceIdentityLocalId::new(0),
            )];
            return scope.submit(
                builder.with_profile(
                    ProfileAuthoringBatch::new(&[], &sources, MetadataAuthoringBatch::empty())
                        .with_source_origins(&origins),
                ),
            );
        }
        if matches!(self.input, Input::FineProfile) {
            let (identity, reason) = match ResourceIdentity::new(scope.source().as_str()) {
                Ok(identity) => (identity, SessionOpaqueReason::CallerLabel),
                Err(_) => (
                    ResourceIdentity::new("session/stl-primary").unwrap(),
                    SessionOpaqueReason::SessionFallback,
                ),
            };
            let resources = [ObservedResourceAuthoring::session_opaque(&identity, reason)];
            let format = FormatId::new(FORMAT).unwrap();
            let locator = SourceObjectLocator::indexed(SourceObjectKind::Primitive, 17);
            let sources = [SourceIdentityAuthoring::new(
                ResourceIdentityLocalId::new(0),
                &format,
                &locator,
            )];
            let origins = [SourceOriginAuthoring::new(
                ProfileOwner::Primitive(0),
                SourceIdentityLocalId::new(0),
            )];
            return scope.submit(
                builder.with_profile(
                    ProfileAuthoringBatch::new(
                        &resources,
                        &sources,
                        MetadataAuthoringBatch::empty(),
                    )
                    .with_source_origins(&origins),
                ),
            );
        }
        let known_space = SceneSpace::STANDARD_TARGET;
        if matches!(self.input, Input::KnownSpace) {
            builder = builder.with_scene_space(&known_space);
        }
        if !has_appearance {
            return scope.submit(builder);
        }

        let images = [if matches!(self.input, Input::PrimaryImage) {
            ImageAuthoring::session_resource(ResourceIdentityLocalId::new(0), Presence::Absent)
        } else {
            ImageAuthoring::encoded(IMAGE, Presence::Absent)
        }];
        let samplers = [if matches!(self.input, Input::ImplicitSampler) {
            SamplerAuthoring::implicit_default()
        } else {
            SamplerAuthoring::new(SamplerState::CANONICAL_DEFAULT)
        }];
        let textures = [TextureAuthoring::new(
            ImageLocalId::new(0),
            SamplerLocalId::new(0),
        )];
        let role = TextureRole::BaseColor;
        let channels = TextureChannelSwizzle::RGBA;
        let interpretation = ColorInterpretation::SrgbColor;
        let blend = TextureBlendOperation::Replace;
        let bindings = [MaterialBindingAuthoring::try_from_parts(
            TextureLocalId::new(0),
            role,
            u16::MAX,
            channels,
            interpretation,
            TextureTransform::IDENTITY,
            TextureStrength::ONE,
            blend,
            None,
        )
        .unwrap()];
        let shading = ShadingModel::Unlit;
        let alpha = AlphaMode::Opaque;
        let materials = [MaterialAuthoring::try_from_parts(
            AuthoringRange::new(0, 1),
            shading,
            alpha,
            false,
            MaterialFactors::empty(),
        )
        .unwrap()
        .with_name("paint")];
        scope.submit(builder.with_appearance(&images, &samplers, &textures, &bindings, &materials))
    }
}

fn request_for(input: Input, limits: ResourceLimitsOverlay) -> ImportPlan {
    let mut builder = RegistryBuilder::new();
    builder.register(CustomImporter { input }).unwrap();
    let registry = builder.freeze(RegistryBuildLimits::default()).unwrap();
    registry
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(
                    ImportConfigOverlay::default().with_resource_limits(limits),
                ),
            ),
            OptionCompileLimits::default(),
        )
        .unwrap()
}

fn import_with(
    input: Input,
    path: &str,
    bytes: &[u8],
    limits: ResourceLimitsOverlay,
) -> ImportResult<ImportReport> {
    request_for(input, limits).read_bytes(
        AssetPath::new(path).unwrap(),
        bytes,
        ImportOperationControl::default(),
    )
}

fn import(input: Input) -> ImportReport {
    import_with(input, PATH, SOURCE, ResourceLimitsOverlay::default()).unwrap()
}

fn snapshot(report: &ImportReport) -> SceneSnapshot {
    report
        .scene()
        .capture_snapshot(SceneSnapshotLimits::try_new(64 * 1024, 256, 100_000).unwrap())
        .unwrap()
}

#[test]
fn custom_triangle_needs_only_nodes_and_geometry() {
    let report = import(Input::Triangle);
    let scene = report.scene();
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.primitive_count(), 1);
    assert_eq!(scene.mesh_instance_count(), 1);
    assert_eq!(scene.material_count(), 0);
    assert_eq!(scene.image_count(), 0);
    assert!(scene.space().handedness.is_unknown());
    assert!(scene.space().unit_scale_to_meters.is_none());
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
    let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("expected borrowed F32 position payload");
    };
    assert_eq!(values, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let snapshot = snapshot(&report);
    assert_eq!(snapshot.profile_resource_count(), 0);
    assert_eq!(snapshot.profile_source_count(), 0);
    assert_eq!(snapshot.profile_metadata_entry_count(), 0);
    assert!(
        scene
            .source_origin(scene.metadata_owner())
            .unwrap()
            .is_none()
    );
    assert!(
        scene
            .source_origin(primitive.metadata_owner())
            .unwrap()
            .is_none()
    );
}

#[test]
fn metadata_composes_without_unrelated_empty_domains() {
    let report = import(Input::Metadata);
    let scene = report.scene();
    let entry = scene.metadata_entries().next().unwrap();
    assert_eq!(entry.key(), "fixture:temperature");
    assert_eq!(entry.value(), baozi_core::MetadataValueRef::F64(23.5));
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let baozi_core::MetadataOwnerRef::Entity(owner) = entry.owner() else {
        panic!("entity metadata");
    };
    assert_eq!(owner, primitive.metadata_owner());
    assert_eq!(snapshot(&report).profile_metadata_entry_count(), 1);
    assert!(scene.source_origin(owner).unwrap().is_none());
}

#[test]
fn bulk_and_convenience_inputs_share_default_completion() {
    assert_eq!(
        snapshot(&import(Input::BulkDefault)).digest(),
        snapshot(&import(Input::Triangle)).digest()
    );
}

#[test]
fn direct_primitive_source_does_not_create_a_document_origin() {
    let report = import(Input::FineProfile);
    let scene = report.scene();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let source = scene
        .source_origin(primitive.metadata_owner())
        .unwrap()
        .unwrap();
    assert_eq!(
        source.locator(),
        baozi_core::SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Primitive,
            index: 17,
        }
    );
    assert_eq!(source.resource().identity(), PATH);
    assert_eq!(source.resource().index(), 0);
    assert_eq!(source.format(), FORMAT);
    assert_eq!(
        source.resource().stability(),
        baozi_core::ProfileResourceStabilityRef::SessionOpaque(SessionOpaqueReason::CallerLabel)
    );
    assert!(
        scene
            .source_origin(scene.metadata_owner())
            .unwrap()
            .is_none()
    );
    assert_eq!(scene.profile_resource_count(), 1);
    assert_eq!(scene.source_identity_count(), 1);
}

#[test]
fn direct_origin_lookup_rejects_metadata_tokens_from_another_generation() {
    let first = import(Input::FineProfile);
    let second = import(Input::FineProfile);
    let first_scene = first.scene();
    let second_scene = second.scene();
    let owner = first_scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .metadata_owner();
    assert_eq!(
        second_scene.source_origin(owner),
        Err(baozi_core::SourceOriginLookupError::GenerationMismatch {
            expected: second_scene.generation(),
            actual: first_scene.generation(),
        })
    );
}

#[test]
fn generated_empty_deformation_rows_align_with_every_geometry_row() {
    let report = import(Input::TwoMeshes);
    let snapshot = snapshot(&report);
    assert_eq!(snapshot.logical_mesh_count(), 2);
    assert_eq!(snapshot.primitive_count(), 2);
    assert_eq!(snapshot.attribute_count(), 2);
    assert_eq!(snapshot.mesh_instance_count(), 2);
    assert_eq!(snapshot.profile_resource_count(), 0);
    assert_eq!(snapshot.profile_source_count(), 0);
}

#[test]
fn appearance_tables_and_missing_origins_survive_submission() {
    let report = import(Input::Appearance);
    let scene = report.scene();
    let material = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .effective_material()
        .unwrap();
    assert_eq!(material.name(), Some("paint"));
    assert_eq!(material.bindings().next().unwrap().uv_set(), u16::MAX);
    assert_eq!(
        material
            .bindings()
            .next()
            .unwrap()
            .texture()
            .image()
            .encoded_bytes(),
        IMAGE
    );
    let snapshot = snapshot(&report);
    assert_eq!(snapshot.image_count(), 1);
    assert_eq!(snapshot.sampler_count(), 1);
    assert_eq!(snapshot.texture_count(), 1);
    assert_eq!(snapshot.material_binding_count(), 1);
    assert_eq!(snapshot.material_count(), 1);
    assert_eq!(snapshot.profile_resource_count(), 0);
    assert_eq!(snapshot.profile_source_count(), 0);
    let binding = material.bindings().next().unwrap();
    let texture = binding.texture();
    let sampler = texture.sampler();
    assert!(!sampler.is_implicit_default());
    for owner in [
        material.metadata_owner(),
        binding.metadata_owner(),
        texture.metadata_owner(),
        texture.image().metadata_owner(),
        sampler.metadata_owner(),
    ] {
        assert!(scene.source_origin(owner).unwrap().is_none());
    }
}

#[test]
fn implicit_sampler_retains_its_real_default_state_without_an_origin() {
    let report = import(Input::ImplicitSampler);
    let scene = report.scene();
    let sampler = scene.samplers().next().unwrap();
    assert!(sampler.is_implicit_default());
    assert_eq!(sampler.state(), SamplerState::CANONICAL_DEFAULT);
    assert!(
        scene
            .source_origin(sampler.metadata_owner())
            .unwrap()
            .is_none()
    );
    assert_eq!(scene.source_identity_count(), 0);
}

#[test]
fn primary_document_resource_references_use_the_session_snapshot() {
    let report = {
        let bytes = SOURCE.to_vec();
        import_with(
            Input::PrimaryImage,
            PATH,
            &bytes,
            ResourceLimitsOverlay::default(),
        )
        .unwrap()
    };
    assert_eq!(
        report.scene().images().next().unwrap().encoded_bytes(),
        SOURCE
    );
    assert_eq!(report.scene().profile_resource_count(), 1);
    assert_eq!(report.scene().source_identity_count(), 0);
    let image = report.scene().images().next().unwrap();
    assert!(
        report
            .scene()
            .source_origin(image.metadata_owner())
            .unwrap()
            .is_none()
    );

    for immutable in [false, true] {
        let bytes: Arc<[u8]> = Arc::from(SOURCE);
        let weak = Arc::downgrade(&bytes);
        let source = AssetPath::new(PATH).unwrap();
        let io: Box<dyn AssetIo> = if immutable {
            Box::new(
                ImmutableMemoryAssetIo::try_from_entries(vec![(
                    source.clone(),
                    Arc::clone(&bytes),
                )])
                .unwrap(),
            )
        } else {
            let memory = MemoryAssetIo::new();
            memory
                .try_insert(source.clone(), Arc::clone(&bytes))
                .unwrap();
            Box::new(memory)
        };
        let request = request_for(Input::PrimaryImage, ResourceLimitsOverlay::default());
        let report = request
            .read_asset(
                io.as_ref(),
                source.clone(),
                ImportOperationControl::default(),
            )
            .unwrap();
        let control = ImportOperationControl::default().with_progress_observer(
            |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Finalize {
                    ProgressDecision::Cancel
                } else {
                    ProgressDecision::Continue
                }
            },
        );
        let failure = request
            .clone()
            .read_asset(io.as_ref(), source, control)
            .expect_err("publication cancellation must release the primary backing")
            .into_operation_failure()
            .unwrap();
        drop(io);
        drop(bytes);
        assert!(weak.upgrade().is_none());
        assert_eq!(
            report.scene().images().next().unwrap().encoded_bytes(),
            SOURCE
        );
        assert_eq!(report.scene().profile_resource_count(), 1);
        assert!(std::ptr::eq(
            report.resources().primary(),
            report.resources().acquired().next().unwrap()
        ));
        assert_eq!(
            failure.last_completed().phase(),
            baozi_import::ImportPhase::Validated
        );
    }
}

#[test]
fn source_only_profiles_use_primary_completion_without_invented_origins() {
    let at_byte_limit = format!("a{}.static", "é".repeat(252));
    let over_byte_limit = format!("a{at_byte_limit}");
    for (path, identity, reason) in [
        (PATH, PATH, SessionOpaqueReason::CallerLabel),
        (
            &at_byte_limit,
            &at_byte_limit,
            SessionOpaqueReason::CallerLabel,
        ),
        (
            &over_byte_limit,
            "session/resource/0",
            SessionOpaqueReason::Generated,
        ),
        (
            "models/triangle#variant.static",
            "session/resource/0",
            SessionOpaqueReason::Generated,
        ),
        (
            "session/resource/fixture.static",
            "session/resource/0",
            SessionOpaqueReason::Generated,
        ),
    ] {
        let report = import_with(
            Input::PrimarySource,
            path,
            SOURCE,
            ResourceLimitsOverlay::default(),
        )
        .unwrap();
        let scene = report.scene();
        assert_eq!(scene.profile_resource_count(), 1);
        assert_eq!(scene.source_identity_count(), 1);
        assert_eq!(scene.image_count(), 0);
        let source = scene.source_identities().next().unwrap();
        assert_eq!(source.index(), 0);
        assert_eq!(source.resource().index(), 0);
        assert_eq!(source.resource().identity(), identity);
        assert_eq!(
            source.resource().stability(),
            baozi_core::ProfileResourceStabilityRef::SessionOpaque(reason)
        );
        assert_eq!(source.format(), FORMAT);
        assert_eq!(
            source.locator(),
            baozi_core::SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Primitive,
                index: 17,
            }
        );
        let mesh = scene.meshes().next().unwrap();
        let primitive = mesh.primitives().next().unwrap();
        assert_eq!(
            scene.source_origin(primitive.metadata_owner()).unwrap(),
            Some(source)
        );
        for owner in [scene.metadata_owner(), mesh.metadata_owner()] {
            assert!(scene.source_origin(owner).unwrap().is_none());
        }
        assert!(report.diagnostics().is_empty());
        assert!(report.loss_evidence().is_empty());
    }
}

#[test]
fn explicit_resource_rows_supply_their_own_image_bytes() {
    let report = import(Input::ExplicitResourceImage {
        resource: 0,
        snapshot_bytes: Some(IMAGE),
    });
    assert_eq!(
        report.scene().images().next().unwrap().encoded_bytes(),
        IMAGE,
    );
    assert_eq!(report.scene().profile_resource_count(), 1);
    assert_eq!(report.scene().source_identity_count(), 1);
    let image = report.scene().images().next().unwrap();
    let source = report
        .scene()
        .source_origin(image.metadata_owner())
        .unwrap()
        .unwrap();
    assert_eq!(source.index(), 0);
    assert_eq!(
        source.locator(),
        baozi_core::SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Image,
            index: 17
        }
    );
    assert_eq!(source.resource().identity(), PATH);
    assert_eq!(source.format(), FORMAT);
    assert_eq!(
        source.content_digest(),
        Some((baozi_core::DigestAlgorithm::Sha256, &SOURCE_DIGEST[..]))
    );
}

#[test]
fn empty_profile_records_actual_primary_length_without_payload_work() {
    let automatic = import(Input::Triangle);
    let larger_source = SOURCE.repeat(32 * 1024);
    let larger = import_with(
        Input::Triangle,
        PATH,
        &larger_source,
        ResourceLimitsOverlay::default(),
    )
    .unwrap();
    for (report, bytes) in [(&automatic, SOURCE), (&larger, larger_source.as_slice())] {
        let primary = report.resources().primary();
        assert_eq!(primary.byte_length(), bytes.len() as u64);
        assert_eq!(report.scene().profile_resource_count(), 0);
        assert_eq!(report.scene().source_identity_count(), 0);
    }
    assert_eq!(
        larger.resource_usage().consumed_work(),
        automatic.resource_usage().consumed_work(),
        "resource observation must not scan bytes the format does not consume",
    );
    let changed = import_with(
        Input::Triangle,
        PATH,
        b"abd",
        ResourceLimitsOverlay::default(),
    )
    .unwrap();
    assert_eq!(snapshot(&automatic).digest(), snapshot(&changed).digest());
}

#[test]
fn unsuitable_resource_labels_use_generated_ordinals_without_fingerprints() {
    let long_path = format!("models/{}.static", "long-name".repeat(64));
    let expected_identity = "session/resource/0";
    for path in [long_path.as_str(), "models/triangle#variant.static"] {
        let automatic = import_with(
            Input::PrimaryImage,
            path,
            SOURCE,
            ResourceLimitsOverlay::default(),
        )
        .unwrap();
        let resource = automatic.scene().profile_resources().next().unwrap();
        assert_eq!(automatic.scene().profile_resource_count(), 1);
        assert_eq!(automatic.scene().source_identity_count(), 0);
        assert_eq!(resource.identity(), expected_identity);
        assert_eq!(
            resource.stability(),
            baozi_core::ProfileResourceStabilityRef::SessionOpaque(SessionOpaqueReason::Generated)
        );
        assert_eq!(
            automatic.scene().images().next().unwrap().encoded_bytes(),
            SOURCE
        );
        let fine = import_with(
            Input::FineProfile,
            path,
            SOURCE,
            ResourceLimitsOverlay::default(),
        )
        .unwrap();
        let sources: Vec<_> = fine.scene().source_identities().collect();
        assert_eq!(sources.len(), 1);
        assert_eq!(fine.scene().profile_resource_count(), 1);
        assert_eq!(sources[0].resource().index(), 0);
        assert_eq!(sources[0].resource().identity(), "session/stl-primary");
        let primitive = fine
            .scene()
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        assert_eq!(
            fine.scene()
                .source_origin(primitive.metadata_owner())
                .unwrap(),
            Some(sources[0])
        );
        for source in sources {
            assert_eq!(
                source.resource().stability(),
                baozi_core::ProfileResourceStabilityRef::SessionOpaque(
                    SessionOpaqueReason::SessionFallback
                )
            );
        }
    }
}

#[test]
fn known_space_and_absent_root_declarations_are_preserved() {
    let report = import(Input::KnownSpace);
    assert_eq!(report.scene().space().unit_scale_to_meters, Some(1.0));
    let present = import(Input::EmptyPresent);
    assert_eq!(present.scene().profile_resource_count(), 0);
    assert_eq!(present.scene().source_identity_count(), 0);
    assert!(
        present
            .scene()
            .source_origin(present.scene().metadata_owner())
            .unwrap()
            .is_none()
    );
    let absent = import_with(
        Input::EmptyAbsent,
        PATH,
        SOURCE,
        ResourceLimitsOverlay::default(),
    )
    .unwrap_err()
    .into_operation_failure()
    .unwrap();
    assert_eq!(
        absent.scene_validation_error(),
        Some(&SceneValidationError::RootsAbsent)
    );
}

#[test]
fn static_submission_preserves_central_semantic_errors_and_their_source_chain() {
    for (input, expected) in [
        (
            Input::InvalidIndex,
            SceneValidationError::VertexIndexOutOfRange {
                primitive: 0,
                corner: 2,
                index: 3,
                vertex_count: 3,
            },
        ),
        (
            Input::InvalidParent,
            SceneValidationError::ParentOutOfRange {
                node: 1,
                parent: 3,
                node_count: 2,
            },
        ),
        (
            Input::InvalidSourceOrigin,
            SceneValidationError::SourceOriginOutOfRange {
                owner: baozi_core::SceneProfileOwner::Scene,
                source_index: 0,
                source_count: 0,
            },
        ),
        (
            Input::ExplicitResourceImage {
                resource: 0,
                snapshot_bytes: None,
            },
            SceneValidationError::ImageResourceSnapshotAbsent {
                image: 0,
                resource: 0,
            },
        ),
        (
            Input::ExplicitResourceImage {
                resource: 1,
                snapshot_bytes: Some(IMAGE),
            },
            SceneValidationError::ImageResourceOutOfRange {
                image: 0,
                resource: 1,
                resource_count: 1,
            },
        ),
        (
            Input::ExplicitResourceImage {
                resource: 0,
                snapshot_bytes: Some(&[]),
            },
            SceneValidationError::EmptyEncodedPayload { image: 0 },
        ),
    ] {
        let failure = import_with(input, PATH, SOURCE, ResourceLimitsOverlay::default())
            .unwrap_err()
            .into_operation_failure()
            .unwrap();
        assert_eq!(failure.scene_validation_error(), Some(&expected));
        assert!(
            matches!(failure.cause(), ImportCause::SceneValidation(detail) if *detail == expected)
        );
        assert_eq!(failure.cause().owner(), CauseOwner::Core);
        assert!(
            Error::source(failure.cause())
                .unwrap()
                .is::<SceneValidationError>()
        );
    }
}

#[test]
fn static_submission_uses_the_existing_scene_limits() {
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_graph_nodes = Some(2);
    let failure = import_with(Input::TwoMeshes, PATH, SOURCE, limits)
        .unwrap_err()
        .into_operation_failure()
        .unwrap();
    assert_eq!(
        failure.scene_validation_error(),
        Some(&SceneValidationError::LimitExceeded {
            domain: SceneValidationDomain::Scene,
            limit: SceneValidationLimit::Nodes,
            actual: 3,
            maximum: 2,
        })
    );
}

#[test]
fn independent_format_obeys_the_global_light_limit() {
    for count in [0, 1, 2] {
        let mut limits = ResourceLimitsOverlay::default();
        limits.max_lights = Some(count);
        let report = import_with(Input::Lights(count), PATH, SOURCE, limits.clone()).unwrap();
        assert_eq!(report.scene().light_count(), count);
        if count != 0 {
            limits.max_lights = Some(count - 1);
            let failure = import_with(Input::Lights(count), PATH, SOURCE, limits)
                .unwrap_err()
                .into_operation_failure()
                .unwrap();
            assert_eq!(
                failure.scene_validation_error(),
                Some(&SceneValidationError::LimitExceeded {
                    domain: SceneValidationDomain::Scene,
                    limit: SceneValidationLimit::Lights,
                    actual: count as u64,
                    maximum: (count - 1) as u64,
                })
            );
            assert_eq!(failure.cause().owner(), CauseOwner::Core);
        }
    }
}
