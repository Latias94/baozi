#![allow(
    clippy::result_large_err,
    reason = "public-operation errors retain complete owned invocation failure evidence"
)]

mod common;

use baozi_core::{
    AttributeData, AttributeDomain, AttributeRef, AttributeSemanticRef, DigestAlgorithm,
    MetadataOwnerRef, MetadataValueRef, PrimitiveId, SceneLookupError, SceneProfileOwner,
    SceneSnapshot, SceneSnapshotLimits, SourceObjectLocatorRef, ValidatedScene,
};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeSemantic, AuthoredTransform,
    AuthoringRange, ContentDigest, CustomAttributeSemantic, DeformationAuthoringBatch,
    ExtensionMediaType, ExtensionValueRef, FormatId, GeometryAttributeAuthoring,
    GeometryAuthoringBatch, GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LogicalMeshLocalId,
    LogicalMorphAuthoring, MeshInstanceDeformationAuthoring, MetadataAuthoringBatch,
    MetadataAuthoringEntry, NamespacedName, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    ObservedResourceAuthoring, Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch,
    ProfileOwner, ResourceIdentity, ResourceIdentityLocalId, ResourceSnapshotAuthoring,
    SceneAuthoringBatch, SceneSpace, SessionOpaqueReason, SourceIdentityAuthoring,
    SourceIdentityLocalId, SourceObjectKind, SourceObjectLocator, SourceOriginAuthoring,
    SpatialAuthoringBatch,
};
use baozi_import::{
    CapabilityStatus, CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format,
    FormatCapability, FormatDescriptor, FormatEncoding, FormatSelection, ImportConfigOverlay,
    ImportOperationControl, ImportReport, ImportRequest, ImportRequestLayer, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder,
};
use baozi_io::AssetPath;
use baozi_postprocess::{
    ExistingNormals, GeometryFieldEffects, NormalMode, NormalOptions, PostProcessCause,
    PostProcessControl, PostProcessOperation, PostProcessReport, PostProcessResourceEvidence,
    PostProcessRunDisposition, PostProcessRunError, generate_normals,
};

const FORMAT: &str = "dev.baozi.test.normals-metadata";
const PATH: &str = "fixtures/two-primitives.nmfixture";
const SOURCE: &[u8] = b"abc";
const SOURCE_RAW_METADATA: &[u8] = b" {\"extras\":[1.0000000000000002,-0.0]}\n";
// SHA-256 of the fixed primary bytes. This is the same digest the import manifest observes.
const SOURCE_DIGEST: [u8; 32] = [
    0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
    0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
];
const POSITIONS: [f32; 12] = [0.0, -0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
const NORMALS: [f32; 12] = [0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0];
const TANGENTS: [f32; 16] = [
    1.0, -0.0, 0.0, 1.0, 1.0, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0,
];
const TEXCOORDS: [f32; 12] = [0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0];
const INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];
const PRECISE: f64 = f64::from_bits(0x3ff0_0000_0000_0001);
const SECOND_PRECISE: f64 = f64::from_bits(0x4000_0000_0000_0001);
const CUSTOM: [f64; 4] = [1.0, -0.0, PRECISE, 4.0];
const SECOND_POSITIONS: [f32; 9] = [0.0, 0.0, 2.0, 1.0, -0.0, 2.0, 0.0, 1.0, 2.0];
const SECOND_CUSTOM: [f64; 3] = [-0.0, SECOND_PRECISE, -7.0];

struct MetadataImporter {
    authored_normals: bool,
    resource: ResourceIdentity,
    format: FormatId,
}

impl Format for MetadataImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(self.format.clone(), "Normal metadata fixture")
            .extensions(["nmfixture"])
            .encoding(FormatEncoding::Binary)
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .build()
            .expect("fixture format descriptor")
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
        assert_eq!(context.source().as_str(), PATH);
        assert_eq!(context.primary_bytes(), SOURCE);
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        let mut attributes = vec![GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &POSITIONS,
            Presence::Absent,
        )];
        if self.authored_normals {
            attributes.push(GeometryAttributeAuthoring::f32(
                AttributeSemantic::Normal,
                AttributeDomain::Vertex,
                3,
                &NORMALS,
                Presence::Absent,
            ));
        }
        let tangent = attributes.len() as u32;
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &TANGENTS,
            Presence::Absent,
        ));
        let uv = attributes.len() as u32;
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            2,
            &TEXCOORDS,
            Presence::Absent,
        ));
        let groups = [7, 7];
        attributes.push(GeometryAttributeAuthoring::u32(
            AttributeSemantic::SmoothingGroup,
            AttributeDomain::Face,
            1,
            &groups,
        ));
        let custom = attributes.len() as u32;
        let semantic = CustomAttributeSemantic::new("test:precision").expect("custom semantic");
        attributes.push(GeometryAttributeAuthoring::f64(
            AttributeSemantic::Custom(semantic.clone()),
            AttributeDomain::Vertex,
            1,
            &CUSTOM,
        ));
        let second_start = attributes.len() as u32;
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &SECOND_POSITIONS,
            Presence::Absent,
        ));
        attributes.push(GeometryAttributeAuthoring::f64(
            AttributeSemantic::Custom(semantic),
            AttributeDomain::Vertex,
            1,
            &SECOND_CUSTOM,
        ));
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
        let primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Present(&INDICES),
                baozi_core::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, second_start),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                baozi_core::MaterialAssignment::Unspecified,
                AuthoringRange::new(second_start, 2),
            ),
        ];
        let instances = [GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(0),
            LogicalMeshLocalId::new(0),
        )];
        let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
        let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
        let instance_deformations = [MeshInstanceDeformationAuthoring::new(
            Presence::Absent,
            Presence::Absent,
        )];

        let resources = [ObservedResourceAuthoring::session_opaque(
            &self.resource,
            SessionOpaqueReason::CallerLabel,
        )];
        let mut locators = vec![SourceObjectLocator::indexed(SourceObjectKind::Document, 0)];
        locators.extend(
            (0..attributes.len()).map(|index| {
                SourceObjectLocator::indexed(SourceObjectKind::Accessor, index as u64)
            }),
        );
        let sources: Vec<_> = locators
            .iter()
            .map(|locator| {
                SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &self.format, locator)
                    .with_content_digest(ContentDigest::sha256(SOURCE_DIGEST))
            })
            .collect();
        let origins = [SourceOriginAuthoring::new(
            ProfileOwner::Scene,
            SourceIdentityLocalId::new(0),
        )];
        let attributes: Vec<_> = attributes
            .into_iter()
            .enumerate()
            .map(|(index, attribute)| {
                attribute.with_source_origin(SourceIdentityLocalId::new(index as u32 + 1))
            })
            .collect();
        let keys = [
            "test:scene",
            "test:normal-label",
            "test:tangent-bytes",
            "test:tangent-weight",
            "test:uv-negative-zero",
            "test:precision-next",
            "test:second-bits",
            "test:second-label",
            "test:source-raw",
        ]
        .map(|key| NamespacedName::new(key).expect("metadata key"));
        let media_type = ExtensionMediaType::new("application/octet-stream").expect("media type");
        let raw_media_type = ExtensionMediaType::new("application/json").expect("raw media type");
        let discarded = [0xde, 0xad, 0xbe, 0xef];
        let mut metadata = vec![MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &keys[0],
            ExtensionValueRef::U64(73),
        )];
        if self.authored_normals {
            metadata.push(MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: 1,
                },
                &keys[1],
                ExtensionValueRef::String("authored α normal"),
            ));
        }
        metadata.extend([
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: tangent,
                },
                &keys[2],
                ExtensionValueRef::Bytes {
                    media_type: &media_type,
                    payload: &discarded,
                },
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: tangent,
                },
                &keys[3],
                ExtensionValueRef::F64(123.125),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: uv,
                },
                &keys[4],
                ExtensionValueRef::F64(-0.0),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: custom,
                },
                &keys[5],
                ExtensionValueRef::F64(PRECISE),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 1,
                    local: 1,
                },
                &keys[6],
                ExtensionValueRef::F64(SECOND_PRECISE),
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 1,
                    local: 1,
                },
                &keys[7],
                ExtensionValueRef::String("second primitive β"),
            ),
            MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(0),
                &keys[8],
                ExtensionValueRef::Bytes {
                    media_type: &raw_media_type,
                    payload: SOURCE_RAW_METADATA,
                },
            ),
        ]);
        let space = SceneSpace::UNKNOWN;
        let snapshots = [ResourceSnapshotAuthoring::snapshotted(
            context.primary_bytes(),
        )];
        context.submit_complete(SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&space, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances),
            DeformationAuthoringBatch::new(
                &[],
                &[],
                &logical_morphs,
                &primitive_deformations,
                &instance_deformations,
            ),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::new(
                &resources,
                &sources,
                MetadataAuthoringBatch::new(&metadata),
            )
            .with_source_origins(&origins)
            .with_resource_snapshots(&snapshots),
        ))
    }
}

fn import_fixture(authored_normals: bool) -> ImportReport {
    let mut registry = RegistryBuilder::new();
    registry
        .register(MetadataImporter {
            authored_normals,
            resource: ResourceIdentity::new(PATH).expect("document resource identity"),
            format: FormatId::new(FORMAT).expect("fixture format"),
        })
        .expect("metadata fixture registration");
    let registry = registry
        .freeze(RegistryBuildLimits::default())
        .expect("fixture registry");
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
            FormatId::new(FORMAT).expect("forced fixture format"),
        )),
    ));
    let request = registry
        .plan(&request, OptionCompileLimits::default())
        .expect("fixture import request");
    request
        .read_bytes(
            AssetPath::new(PATH).expect("fixture asset path"),
            SOURCE,
            ImportOperationControl::default(),
        )
        .expect("explicit metadata Scene must retain its declared resource and source facts")
}

fn snapshot(scene: &ValidatedScene) -> SceneSnapshot {
    let snapshot = scene
        .capture_snapshot(
            SceneSnapshotLimits::try_new(64 * 1024, 256, 1_000_000).expect("snapshot limits"),
        )
        .expect("complete public Scene snapshot");
    assert!(!snapshot.preview_bytes_truncated());
    assert!(!snapshot.preview_items_truncated());
    snapshot
}

fn target(scene: &ValidatedScene) -> PrimitiveId {
    scene
        .meshes()
        .next()
        .expect("fixture mesh")
        .primitives()
        .next()
        .expect("target primitive")
        .id()
}

fn metadata_rows(snapshot: &SceneSnapshot) -> impl Iterator<Item = &str> {
    snapshot
        .preview()
        .lines()
        .filter(|line| line.starts_with("  profile_metadata["))
}

fn metadata_row<'a>(snapshot: &'a SceneSnapshot, key: &str) -> &'a str {
    let marker = format!(" key={key} ");
    let mut rows = metadata_rows(snapshot).filter(|line| line.contains(&marker));
    let row = rows
        .next()
        .unwrap_or_else(|| panic!("missing metadata key {key}"));
    assert!(rows.next().is_none(), "duplicate metadata key {key}");
    row
}

fn assert_attribute_metadata(
    scene: &ValidatedScene,
    snapshot: &SceneSnapshot,
    key: &str,
    attribute: AttributeRef<'_>,
    value: &str,
) {
    let resolved = scene
        .attribute(attribute.id())
        .expect("live metadata attribute");
    let entry = scene
        .metadata_entries()
        .find(|entry| entry.key() == key)
        .unwrap();
    assert_eq!(
        entry.owner(),
        MetadataOwnerRef::Entity(resolved.metadata_owner())
    );
    let SceneProfileOwner::Attribute { primitive, local } = resolved.metadata_owner().descriptor()
    else {
        panic!("attribute metadata owner");
    };
    assert_eq!(local, attribute.id().local());
    let row = metadata_row(snapshot, key);
    assert!(
        row.contains(&format!(
            " owner_kind=12 owner_primitive={primitive} owner_local={local} key={key} "
        )),
        "{row}"
    );
    assert!(row.ends_with(value), "{row}");
}

fn assert_retained_metadata(scene: &ValidatedScene, snapshot: &SceneSnapshot, had_normal: bool) {
    // Metadata currently has a public bounded snapshot view. Require its complete preview and
    // every surviving row, including exact floating-point bits, rather than only total counts.
    assert_eq!(
        snapshot.profile_metadata_entry_count(),
        if had_normal { 7 } else { 6 }
    );
    assert_eq!(
        metadata_rows(snapshot).count(),
        snapshot.profile_metadata_entry_count()
    );
    assert!(!snapshot.preview().contains(" key=test:tangent-"));
    let scene_row = metadata_row(snapshot, "test:scene");
    assert!(scene_row.contains(" owner_kind=0 owner_index=0 key=test:scene "));
    assert!(scene_row.ends_with("value_kind=2 u64=73"));
    let mesh = scene.meshes().next().unwrap();
    let primitive = mesh.primitives().next().unwrap();
    let second = mesh.primitives().nth(1).unwrap();
    fn retained<'scene>(
        primitive: baozi_core::PrimitiveRef<'scene>,
        semantic: AttributeSemanticRef<'_>,
    ) -> AttributeRef<'scene> {
        primitive
            .attributes()
            .find(|attribute| attribute.semantic() == semantic)
            .unwrap()
    }
    if had_normal {
        assert_attribute_metadata(
            scene,
            snapshot,
            "test:normal-label",
            retained(primitive, AttributeSemanticRef::Normal),
            "value_kind=4 string=authored α normal",
        );
    } else {
        assert!(!snapshot.preview().contains(" key=test:normal-label "));
    }
    for (key, attribute, value) in [
        (
            "test:uv-negative-zero",
            retained(primitive, AttributeSemanticRef::Texcoord(0)),
            -0.0_f64,
        ),
        (
            "test:precision-next",
            retained(primitive, AttributeSemanticRef::Custom("test:precision")),
            PRECISE,
        ),
        (
            "test:second-bits",
            retained(second, AttributeSemanticRef::Custom("test:precision")),
            SECOND_PRECISE,
        ),
    ] {
        assert_attribute_metadata(
            scene,
            snapshot,
            key,
            attribute,
            &format!("value_kind=3 f64_bits=0x{:016x}", value.to_bits()),
        );
    }
    assert_attribute_metadata(
        scene,
        snapshot,
        "test:second-label",
        retained(second, AttributeSemanticRef::Custom("test:precision")),
        "value_kind=4 string=second primitive β",
    );
}

fn source_raw_metadata(scene: &ValidatedScene) -> &[u8] {
    let source = scene.source_identities().next().expect("document source");
    let entry = source
        .metadata_entries()
        .find(|entry| entry.key() == "test:source-raw")
        .expect("retained source-object metadata");
    let MetadataValueRef::Bytes {
        media_type,
        payload,
    } = entry.value()
    else {
        panic!("raw source metadata must retain its byte payload")
    };
    assert_eq!(media_type, "application/json");
    assert_eq!(payload, SOURCE_RAW_METADATA);
    payload
}

fn assert_f32_bits(actual: &[f32], expected: &[f32]) {
    assert_eq!(
        actual
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
}

fn assert_f64_bits(actual: &[f64], expected: &[f64]) {
    assert_eq!(
        actual
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
}

fn assert_output_geometry(
    scene: &ValidatedScene,
    output_target: PrimitiveId,
    normal_domain: AttributeDomain,
) {
    assert_eq!(scene.attribute_count(), 7);
    let primitive = scene
        .primitive(output_target)
        .expect("new-generation target");
    assert!(
        primitive
            .attributes()
            .map(|attribute| attribute.semantic())
            .eq([
                AttributeSemanticRef::Position,
                AttributeSemanticRef::Normal,
                AttributeSemanticRef::Texcoord(0),
                AttributeSemanticRef::SmoothingGroup,
                AttributeSemanticRef::Custom("test:precision"),
            ])
    );
    assert_eq!(primitive.indices(), Some(INDICES.as_slice()));
    assert_eq!(
        (
            primitive.vertex_count(),
            primitive.corner_count(),
            primitive.face_count()
        ),
        (4, 6, 2)
    );
    let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("retained position payload");
    };
    assert_f32_bits(values, &POSITIONS);
    let normals = primitive.normals(normal_domain).expect("generated normals");
    assert_eq!(normals.domain(), normal_domain);
    assert_eq!(normals.id(), output_target.attribute(1));
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("generated F32 normals");
    };
    assert_eq!(
        values.len(),
        match normal_domain {
            AttributeDomain::Vertex => 12,
            AttributeDomain::Corner => 18,
            _ => panic!("expected Vertex or Corner normals"),
        }
    );
    for normal in values.as_chunks::<3>().0 {
        assert_eq!(normal, &[0.0, 0.0, 1.0]);
    }
    let AttributeData::DenseF32 { lanes: 2, values } = primitive
        .texcoords(0, AttributeDomain::Corner)
        .unwrap()
        .data()
    else {
        panic!("retained UV payload");
    };
    assert_f32_bits(values, &TEXCOORDS);
    let AttributeData::DenseU32 { lanes: 1, values } = primitive
        .attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
        .unwrap()
        .data()
    else {
        panic!("retained Face smoothing groups");
    };
    assert_eq!(values, &[7, 7]);
    let AttributeData::DenseF64 { lanes: 1, values } = primitive
        .attribute(
            AttributeSemanticRef::Custom("test:precision"),
            AttributeDomain::Vertex,
        )
        .unwrap()
        .data()
    else {
        panic!("retained F64 custom attribute");
    };
    assert_f64_bits(values, &CUSTOM);
    let second = primitive
        .mesh()
        .primitives()
        .nth(1)
        .expect("following primitive");
    assert!(
        second
            .attributes()
            .map(|attribute| attribute.semantic())
            .eq([
                AttributeSemanticRef::Position,
                AttributeSemanticRef::Custom("test:precision"),
            ])
    );
    assert_eq!(second.indices(), None);
    let AttributeData::DenseF32 { lanes: 3, values } = second.positions().unwrap().data() else {
        panic!("following primitive positions");
    };
    assert_f32_bits(values, &SECOND_POSITIONS);
    let AttributeData::DenseF64 { lanes: 1, values } = second
        .attribute(
            AttributeSemanticRef::Custom("test:precision"),
            AttributeDomain::Vertex,
        )
        .unwrap()
        .data()
    else {
        panic!("following primitive custom values");
    };
    assert_f64_bits(values, &SECOND_CUSTOM);
}

fn assert_attribute_origin(
    scene: &ValidatedScene,
    attribute: AttributeRef<'_>,
    original_index: u32,
) {
    let source = scene
        .source_origin(attribute.metadata_owner())
        .unwrap()
        .expect("an existing field retains its direct source declaration");
    assert_eq!(source.index(), original_index as usize + 1);
    assert_eq!(source.generation(), scene.generation());
    assert_eq!(source.resource().identity(), PATH);
    assert_eq!(source.format(), FORMAT);
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Accessor,
            index: u64::from(original_index),
        }
    );
}

fn assert_retained_origins(
    scene: &ValidatedScene,
    output_target: PrimitiveId,
    had_normal: bool,
    normal_domain: AttributeDomain,
) {
    assert_eq!(scene.profile_resource_count(), 1);
    assert_eq!(
        scene.source_identity_count(),
        if had_normal { 9 } else { 8 }
    );
    for (index, source) in scene.source_identities().enumerate() {
        assert_eq!(source.resource().identity(), PATH);
        assert_eq!(source.format(), FORMAT);
        assert_eq!(
            source.content_digest(),
            Some((DigestAlgorithm::Sha256, SOURCE_DIGEST.as_slice()))
        );
        assert_eq!(
            source.locator(),
            if index == 0 {
                SourceObjectLocatorRef::Indexed {
                    kind: SourceObjectKind::Document,
                    index: 0,
                }
            } else {
                SourceObjectLocatorRef::Indexed {
                    kind: SourceObjectKind::Accessor,
                    index: index as u64 - 1,
                }
            }
        );
    }
    let source = scene
        .source_origin(scene.metadata_owner())
        .unwrap()
        .unwrap();
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Document,
            index: 0,
        }
    );
    let primitive = scene.primitive(output_target).unwrap();
    assert!(
        scene
            .source_origin(primitive.metadata_owner())
            .unwrap()
            .is_none()
    );
    // Replacement retains metadata and source inventory; generated normals have no direct origin.
    let expected_sources = if had_normal {
        [Some(0), None, Some(3), Some(4), Some(5), Some(6), Some(7)]
    } else {
        [Some(0), None, Some(2), Some(3), Some(4), Some(5), Some(6)]
    };
    let attributes: Vec<_> = primitive
        .mesh()
        .primitives()
        .flat_map(|primitive| primitive.attributes())
        .collect();
    assert_eq!(attributes.len(), expected_sources.len());
    for (attribute, expected) in attributes.into_iter().zip(expected_sources) {
        if let Some(original_index) = expected {
            assert_attribute_origin(scene, attribute, original_index);
        } else {
            assert_eq!(attribute.semantic(), AttributeSemanticRef::Normal);
            assert_eq!(attribute.domain(), normal_domain);
            assert!(
                scene
                    .source_origin(attribute.metadata_owner())
                    .unwrap()
                    .is_none()
            );
        }
    }
    assert_eq!(source_raw_metadata(scene), SOURCE_RAW_METADATA);
}

fn assert_finished(resources: &PostProcessResourceEvidence) {
    assert!(resources.consumed_work_actions() > 0);
}

fn assert_changed_report(
    report: &PostProcessReport,
    scene: &ValidatedScene,
    input: PrimitiveId,
    options: NormalOptions,
    replaced: bool,
    removed: bool,
    removed_metadata: u32,
) -> PrimitiveId {
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_eq!(
        report.operation(),
        PostProcessOperation::GenerateNormals {
            target: input,
            options
        }
    );
    assert_eq!(report.input_generation(), input.generation());
    assert_eq!(report.output_generation(), scene.generation());
    assert_ne!(report.input_generation(), report.output_generation());
    assert!(report.matches_scene(scene));
    assert_finished(report.resources());
    let geometry = common::geometry(report);
    assert_eq!(geometry.selected_target_count(), 1);
    assert_eq!(geometry.remaps().len(), 0);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: usize::from(replaced),
            tangent_removals: usize::from(removed),
            ..Default::default()
        }
    );
    assert_eq!(geometry.removed_metadata_entries(), removed_metadata);
    let primitive = geometry.resolve_primitive(scene, input).unwrap();
    assert_eq!(primitive.id(), target(scene));
    let attribute = primitive
        .attributes()
        .find(|attribute| attribute.semantic() == AttributeSemanticRef::Normal)
        .expect("published Normal attribute");
    assert_eq!(attribute.id().primitive(), primitive.id());
    assert_eq!(
        scene.attribute(attribute.id()).unwrap().id(),
        attribute.id()
    );
    primitive.id()
}

#[test]
fn default_tangent_rejection_returns_the_original_scene_and_all_metadata() {
    for authored_normals in [false, true] {
        let (mut scene, import_evidence) = import_fixture(authored_normals).into_parts();
        let before = snapshot(&scene);
        let generation = scene.generation();
        let input = target(&scene);
        let options = if authored_normals {
            NormalOptions {
                existing: ExistingNormals::Replace,
                ..NormalOptions::default()
            }
        } else {
            NormalOptions::default()
        };
        let failure = generate_normals(
            &mut scene,
            input,
            options,
            baozi_postprocess::TangentPolicy::default(),
            PostProcessControl::default(),
        )
        .expect_err("generating normals requires explicit Tangent removal");
        assert_eq!(scene.generation(), generation);
        assert!(import_evidence.matches_scene(&scene));
        assert_eq!(snapshot(&scene), before);
        assert!(
            scene
                .primitive(input)
                .unwrap()
                .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
                .is_some()
        );
        let PostProcessRunError::Rejected {
            operation,
            cause: PostProcessCause::InvalidatedTangent,
            resources,
        } = &failure
        else {
            panic!("expected a rejection for invalidated tangents: {failure:?}");
        };
        assert_eq!(
            *operation,
            PostProcessOperation::GenerateNormals {
                target: input,
                options
            }
        );
        assert_finished(resources);
        drop(import_evidence);
        assert_eq!(snapshot(&scene), before);
    }
}

#[test]
fn replace_and_remove_preserves_other_metadata_and_accepts_a_second_new_target_operation() {
    let (mut scene, import_evidence) = import_fixture(true).into_parts();
    let before = snapshot(&scene);
    assert_eq!(before.profile_resource_count(), 1);
    assert_eq!(before.profile_source_count(), 9);
    assert_eq!(before.attribute_count(), 8);
    assert_eq!(before.profile_metadata_entry_count(), 9);
    assert_eq!(source_raw_metadata(&scene), SOURCE_RAW_METADATA);
    let source_digest_pointer = scene
        .source_identities()
        .next()
        .unwrap()
        .content_digest()
        .unwrap()
        .1
        .as_ptr();
    assert_attribute_metadata(
        &scene,
        &before,
        "test:uv-negative-zero",
        scene
            .primitive(target(&scene))
            .unwrap()
            .texcoords(0, AttributeDomain::Corner)
            .unwrap(),
        "value_kind=3 f64_bits=0x8000000000000000",
    );
    assert_attribute_metadata(
        &scene,
        &before,
        "test:second-label",
        scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .nth(1)
            .unwrap()
            .attribute(
                AttributeSemanticRef::Custom("test:precision"),
                AttributeDomain::Vertex,
            )
            .unwrap(),
        "value_kind=4 string=second primitive β",
    );
    let input = target(&scene);
    let primitive = scene.primitive(input).unwrap();
    for (original_index, attribute) in primitive
        .mesh()
        .primitives()
        .flat_map(|primitive| primitive.attributes())
        .enumerate()
    {
        assert_attribute_origin(&scene, attribute, original_index as u32);
    }
    let options = NormalOptions {
        existing: ExistingNormals::Replace,
        ..NormalOptions::default()
    };
    let first_report = generate_normals(
        &mut scene,
        input,
        options,
        baozi_postprocess::TangentPolicy::Remove,
        PostProcessControl::default(),
    )
    .expect("explicit replacement/removal must publish");
    let first_target = assert_changed_report(&first_report, &scene, input, options, true, true, 2);
    assert!(!import_evidence.matches_scene(&scene));
    let first_snapshot = snapshot(&scene);
    assert_eq!(
        first_snapshot.attribute_count(),
        before.attribute_count() - 1
    );
    assert_eq!(
        first_snapshot.profile_source_count(),
        before.profile_source_count()
    );
    assert_eq!(
        first_snapshot.profile_resource_count(),
        before.profile_resource_count()
    );
    assert_retained_metadata(&scene, &first_snapshot, true);
    assert_output_geometry(&scene, first_target, AttributeDomain::Vertex);
    assert_retained_origins(&scene, first_target, true, AttributeDomain::Vertex);
    assert_eq!(
        scene
            .source_identities()
            .next()
            .unwrap()
            .content_digest()
            .unwrap()
            .1
            .as_ptr(),
        source_digest_pointer
    );
    let raw_metadata_pointer = source_raw_metadata(&scene).as_ptr();
    drop(import_evidence);
    assert_eq!(source_raw_metadata(&scene), SOURCE_RAW_METADATA);

    let options = NormalOptions {
        mode: NormalMode::Flat,
        existing: ExistingNormals::Replace,
    };
    let second_report = generate_normals(
        &mut scene,
        first_target,
        options,
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .expect("the newly published target must support another operation");
    let second_target = assert_changed_report(
        &second_report,
        &scene,
        first_target,
        options,
        true,
        false,
        0,
    );
    assert!(!first_report.matches_scene(&scene));
    let first_geometry = common::geometry(&first_report);
    assert!(matches!(
        first_geometry.resolve_primitive(&scene, input),
        Err(SceneLookupError::GenerationMismatch { .. })
    ));
    assert_eq!(first_geometry.removed_metadata_entries(), 2);
    let second_snapshot = snapshot(&scene);
    assert_eq!(
        second_snapshot.profile_source_count(),
        before.profile_source_count()
    );
    assert_eq!(
        second_snapshot.profile_resource_count(),
        before.profile_resource_count()
    );
    assert!(metadata_rows(&first_snapshot).eq(metadata_rows(&second_snapshot)));
    assert_retained_metadata(&scene, &second_snapshot, true);
    assert_retained_origins(&scene, second_target, true, AttributeDomain::Corner);
    assert_eq!(source_raw_metadata(&scene).as_ptr(), raw_metadata_pointer);
    drop(first_report);
    drop(second_report);
    assert_output_geometry(&scene, second_target, AttributeDomain::Corner);
    assert_retained_metadata(&scene, &snapshot(&scene), true);
    assert_retained_origins(&scene, second_target, true, AttributeDomain::Corner);
}

#[test]
fn add_and_remove_keeps_the_attribute_count_and_retains_a_detached_effect_report() {
    let (mut scene, import_evidence) = import_fixture(false).into_parts();
    let before = snapshot(&scene);
    let input = target(&scene);
    assert!(
        scene
            .primitive(input)
            .unwrap()
            .normals(AttributeDomain::Corner)
            .is_none()
    );
    assert_eq!(before.attribute_count(), 7);
    assert_eq!(before.profile_metadata_entry_count(), 8);
    let options = NormalOptions::default();
    let report = generate_normals(
        &mut scene,
        input,
        options,
        baozi_postprocess::TangentPolicy::Remove,
        PostProcessControl::default(),
    )
    .expect("adding Normal and removing Tangent must keep the total attribute count");
    let output = assert_changed_report(&report, &scene, input, options, false, true, 2);
    let after = snapshot(&scene);
    assert_eq!(after.attribute_count(), before.attribute_count());
    assert_eq!(after.profile_source_count(), before.profile_source_count());
    assert_eq!(
        after.profile_resource_count(),
        before.profile_resource_count()
    );
    assert_retained_metadata(&scene, &after, false);
    assert_output_geometry(&scene, output, AttributeDomain::Vertex);
    assert_retained_origins(&scene, output, false, AttributeDomain::Vertex);
    drop(scene);
    drop(import_evidence);
    assert_eq!(report.input_generation(), input.generation());
    assert_eq!(report.output_generation(), output.generation());
    let geometry = common::geometry(&report);
    assert_eq!(geometry.removed_metadata_entries(), 2);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            tangent_removals: 1,
            ..Default::default()
        }
    );
    assert_finished(report.resources());
}

#[test]
fn default_preserve_keeps_authored_normal_tangent_and_metadata_unchanged() {
    let (mut scene, import_evidence) = import_fixture(true).into_parts();
    let before = snapshot(&scene);
    let input = target(&scene);
    let report = generate_normals(
        &mut scene,
        input,
        NormalOptions::default(),
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .expect("preserving authored normals does not invalidate Tangent");
    assert_eq!(scene.generation(), input.generation());
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert!(matches!(
        report.outcome(),
        baozi_postprocess::PostProcessOutcome::Unchanged
    ));
    assert!(import_evidence.matches_scene(&scene));
    assert_eq!(snapshot(&scene), before);
    assert_finished(report.resources());
    drop(report);
    drop(import_evidence);
    assert_eq!(snapshot(&scene), before);
}
