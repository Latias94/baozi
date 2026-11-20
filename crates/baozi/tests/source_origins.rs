use baozi::{
    AttributeSemanticRef, CapabilityStatus, EntityMetadataOwner, FormatCapability,
    FormatDescriptor, FormatEncoding, FormatId, ImportReport, Importer, MetadataOwnerRef,
    MetadataValueRef, ReadConfidence, SourceIdentityRef, SourceObjectKind, SourceObjectLocatorRef,
    SourceOriginLookupError, TangentBasisRef, TangentEncodingRef, ValidatedScene,
};
use baozi_import::authoring::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AttributeDomain, AttributeSemantic,
    AuthoredTransform, AuthoringRange, DeformationAuthoringBatch, ExtensionMediaType,
    ExtensionSchemaId, ExtensionValueRef, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    LogicalMorphAuthoring, MetadataAuthoringBatch, MetadataAuthoringEntry, NamespacedName,
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent, ObservedResourceAuthoring,
    Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch, ProfileOwner, ResourceIdentity,
    ResourceIdentityLocalId, SceneAuthoringBatch, SceneSpace, SessionOpaqueReason,
    SourceDisplayName, SourceIdentityAuthoring, SourceIdentityLocalId, SourceLocatorValue,
    SourceObjectLocator, SourceOriginAuthoring, SpatialAuthoringBatch,
};
use baozi_import::{
    CompiledOptions, DetectionOutcome, DetectionResult, DetectionScope, Format, NoFormatOptions,
    OptionCompileError, ParseContext, ParseResult, Probe, ReadHint, RegistryBuildScope,
};

const JSON: &[u8] = br#"{ "nested": [null, 1.00e+02, {"escape":"\u0061"}] }"#;
const TANGENT_SOURCE_SCHEMA: &str = "org.baozi.source-fixture:tangent-origin";
const TANGENT_SOURCE_VALUE: &str = "smoothing-group=front";

// Public plugin authoring gives the fixture polygons and tangents that no current format imports
// together. All observations below use the ordinary baozi facade, including after real edits.
struct SourceFixture;

impl Format for SourceFixture {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> std::result::Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("org.baozi.source-fixture").unwrap(),
            "Direct source reader fixture",
        )
        .extensions(["source"])
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Unknown)])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _probe: &Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _options: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let roots = [NodeLocalId::new(1)];
        let nodes = [
            NodeAuthoringNode::new(
                Presence::Present(NodeParent::new(NodeLocalId::new(1), 0)),
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )
            .with_name("same"),
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )
            .with_name("same"),
        ];
        let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
        let normals = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
        let tangents = [
            1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0,
        ];
        let mut attributes: [_; 6] = std::array::from_fn(|index| {
            let (semantic, lanes, values): (_, _, &[f32]) = match index % 3 {
                0 => (AttributeSemantic::Position, 3, &positions),
                1 => (AttributeSemantic::Normal, 3, &normals),
                _ => (AttributeSemantic::Tangent, 4, &tangents),
            };
            GeometryAttributeAuthoring::f32(
                semantic,
                AttributeDomain::Vertex,
                lanes,
                values,
                Presence::Absent,
            )
            .with_source_origin(SourceIdentityLocalId::new([1, 1, 0, 1, 1, 3][index]))
        });
        let indices = [0, 1, 2, 3];
        let faces = [4];
        let primitives: [_; 2] = std::array::from_fn(|index| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Polygons(&faces),
                Presence::Present(&indices),
                baozi::MaterialAssignment::Unspecified,
                AuthoringRange::new(index as u32 * 3, 3),
            )
        });
        let meshes =
            [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2)).with_name("same")];
        let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
        let deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
        let resource = ResourceIdentity::new("models/retained.source").unwrap();
        let resources = [ObservedResourceAuthoring::session_opaque(
            &resource,
            SessionOpaqueReason::CallerLabel,
        )];
        let format = FormatId::new("org.baozi.source-fixture").unwrap();
        let same_name = SourceDisplayName::new("same").unwrap();
        let locators = [
            SourceObjectLocator::indexed(SourceObjectKind::Primitive, 93),
            SourceObjectLocator::indexed(SourceObjectKind::Primitive, 17),
            SourceObjectLocator::indexed(SourceObjectKind::Document, 99),
            SourceObjectLocator::try_namespaced(
                Some(ExtensionSchemaId::new(TANGENT_SOURCE_SCHEMA, 2).unwrap()),
                SourceLocatorValue::new(TANGENT_SOURCE_VALUE).unwrap(),
            )
            .unwrap(),
        ];
        let sources = locators.each_ref().map(|locator| {
            SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, locator)
                .with_display_name(&same_name)
        });
        // Source rows and original declaration ordinals deliberately use different orders.
        // Multiple owners may directly declare the same source; absent origins stay absent.
        let origins = [
            SourceOriginAuthoring::new(ProfileOwner::Scene, SourceIdentityLocalId::new(2)),
            SourceOriginAuthoring::new(
                ProfileOwner::Node(NodeLocalId::new(0)),
                SourceIdentityLocalId::new(1),
            ),
            SourceOriginAuthoring::new(
                ProfileOwner::Node(NodeLocalId::new(1)),
                SourceIdentityLocalId::new(0),
            ),
            SourceOriginAuthoring::new(ProfileOwner::Primitive(0), SourceIdentityLocalId::new(1)),
            SourceOriginAuthoring::new(ProfileOwner::Primitive(1), SourceIdentityLocalId::new(0)),
        ];
        let key = NamespacedName::new("test:extras").unwrap();
        let media_type = ExtensionMediaType::new("application/json").unwrap();
        let metadata = [
            MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(0),
                &key,
                ExtensionValueRef::Bytes {
                    media_type: &media_type,
                    payload: JSON,
                },
            ),
            MetadataAuthoringEntry::for_source(
                SourceIdentityLocalId::new(1),
                &key,
                ExtensionValueRef::Bytes {
                    media_type: &media_type,
                    payload: b"null",
                },
            ),
            MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local: 2,
                },
                &key,
                ExtensionValueRef::String("canonical tangent annotation"),
            ),
        ];
        scope.submit_complete(SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &deformations, &[]),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::new(
                &resources,
                &sources,
                MetadataAuthoringBatch::new(&metadata),
            )
            .with_source_origins(&origins),
        ))
    }
}

fn fixture_report() -> ImportReport {
    let mut builder = Importer::builder();
    builder.register(SourceFixture).unwrap();
    builder
        .build()
        .unwrap()
        .read_bytes("fixture.source", b"fixture")
        .unwrap()
}

#[test]
fn facade_keeps_undeclared_tangent_conventions_unknown_on_each_attribute() {
    let report = fixture_report();
    for primitive in report.scene().meshes().next().unwrap().primitives() {
        let tangent = primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
            .unwrap();
        let conventions = tangent.tangent_conventions().unwrap();
        assert_eq!(conventions.basis, TangentBasisRef::Unknown);
        assert_eq!(conventions.encoding, TangentEncodingRef::Unknown);
        assert!(
            primitive
                .attributes()
                .filter(|attribute| attribute.semantic() != AttributeSemanticRef::Tangent)
                .all(|attribute| attribute.tangent_conventions().is_none())
        );
    }
}

fn direct_source(scene: &ValidatedScene, owner: EntityMetadataOwner) -> SourceIdentityRef<'_> {
    scene
        .source_origin(owner)
        .unwrap()
        .expect("authored direct source")
}

fn assert_namespaced_tangent_source(scene: &ValidatedScene, primitive: baozi::PrimitiveRef<'_>) {
    let tangent = primitive
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
        .unwrap();
    assert_eq!(
        direct_source(scene, tangent.metadata_owner()).locator(),
        SourceObjectLocatorRef::Namespaced {
            schema: TANGENT_SOURCE_SCHEMA,
            schema_version: 2,
            value: TANGENT_SOURCE_VALUE,
        }
    );
}

fn extras(source: SourceIdentityRef<'_>) -> &[u8] {
    let entry = source.metadata_entries().next().expect("source has extras");
    assert_eq!(entry.owner(), MetadataOwnerRef::SourceObject(source));
    let MetadataValueRef::Bytes {
        media_type,
        payload,
    } = entry.value()
    else {
        panic!("source extras are exact byte payloads")
    };
    assert_eq!(media_type, "application/json");
    payload
}

#[cfg(feature = "postprocess")]
fn assert_source_payloads(scene: &ValidatedScene, owner: EntityMetadataOwner) {
    assert_eq!(
        direct_source(scene, owner).locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Primitive,
            index: 17,
        }
    );
    for (index, expected) in [(17, b"null".as_slice()), (93, JSON)] {
        let source = scene
            .source_identities()
            .find(|source| {
                source.locator()
                    == SourceObjectLocatorRef::Indexed {
                        kind: SourceObjectKind::Primitive,
                        index,
                    }
            })
            .expect("the original source inventory survives an edit");
        assert_eq!(extras(source), expected);
        assert_eq!(source.resource().identity(), "models/retained.source");
        assert_eq!(source.generation(), scene.generation());
    }
}

#[test]
fn facade_joins_reordered_same_named_and_shared_direct_sources() {
    let report = fixture_report();
    let scene = report.scene();
    assert_eq!(scene.source_identity_count(), 4);
    let root = scene.roots().next().unwrap();
    let child = root.children().next().unwrap();
    assert_eq!((root.name(), child.name()), (Some("same"), Some("same")));
    let root_source = direct_source(scene, root.metadata_owner());
    let child_source = direct_source(scene, child.metadata_owner());
    assert_eq!(root_source.display_name(), child_source.display_name());
    assert_eq!((root_source.index(), child_source.index()), (0, 1));
    assert_eq!(
        root_source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Primitive,
            index: 93,
        }
    );
    assert_eq!(
        child_source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Primitive,
            index: 17,
        }
    );
    assert_eq!(
        (extras(root_source), extras(child_source)),
        (JSON, b"null".as_slice())
    );
    assert_eq!(root_source.resource().identity(), "models/retained.source");
    assert_eq!(root_source.resource().generation(), scene.generation());
    let mesh = scene.meshes().next().unwrap();
    assert!(
        scene
            .source_origin(mesh.metadata_owner())
            .unwrap()
            .is_none()
    );
    let first = mesh.primitives().next().unwrap();
    let second = mesh.primitives().next_back().unwrap();
    assert_namespaced_tangent_source(scene, second);
    for primitive in [first, second] {
        assert_eq!(
            direct_source(scene, primitive.positions().unwrap().metadata_owner()),
            child_source
        );
    }
    assert_eq!(direct_source(scene, first.metadata_owner()), child_source);
    assert_eq!(direct_source(scene, second.metadata_owner()), root_source);
    let document = direct_source(scene, scene.metadata_owner());
    assert_eq!(
        document.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Document,
            index: 99,
        }
    );
    assert_eq!(document.metadata_entries().len(), 0);
}

#[test]
fn facade_rejects_tokens_from_another_scene_even_when_the_origin_is_absent() {
    let first = fixture_report();
    let second = fixture_report();
    let owner = first.scene().meshes().next().unwrap().metadata_owner();
    assert!(first.scene().source_origin(owner).unwrap().is_none());
    for owner in [
        owner,
        first.scene().roots().next().unwrap().metadata_owner(),
    ] {
        assert!(matches!(
            second.scene().source_origin(owner),
            Err(SourceOriginLookupError::GenerationMismatch { expected, actual })
                if expected == second.scene().generation() && actual == first.scene().generation()
        ));
    }
}

#[cfg(feature = "postprocess")]
#[test]
fn facade_keeps_source_joins_after_triangulation_conversion_and_tangent_deletion() {
    use baozi::postprocess::{
        ExistingNormals, GeometryFieldEffects, NormalMode, NormalOptions, PostProcessControl,
        PostProcessOutcome, PostProcessRunDisposition, SpaceConversionOptions, TangentPolicy,
        TrianglePreparationOptions, convert_scene_space, prepare_triangles, triangulate_primitive,
    };
    use baozi::{
        AttributeSemanticRef, Axis, FrontFaceWinding, Handedness, TargetSpace, TopologyKind,
    };

    let mut scene = fixture_report().into_parts().0;
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let old_owner = primitive.metadata_owner();
    let target = primitive.id();
    let triangulated =
        triangulate_primitive(&mut scene, target, PostProcessControl::default()).unwrap();
    assert_eq!(
        triangulated.disposition(),
        PostProcessRunDisposition::Changed
    );
    assert!(matches!(
        scene.source_origin(old_owner),
        Err(SourceOriginLookupError::GenerationMismatch { .. })
    ));
    let PostProcessOutcome::Geometry(geometry) = triangulated.outcome() else {
        panic!("changed triangulation must report geometry");
    };
    assert_eq!(geometry.remaps().len(), 1);
    let remap = geometry.remaps().next().unwrap();
    assert_eq!(remap.input_target(), target);
    assert_eq!(remap.source_face_triangle_offsets(), &[0, 2]);
    assert_eq!(remap.source_corner_origins().len(), 6);
    assert!(
        remap
            .source_corner_origins()
            .iter()
            .all(|&corner| corner < 4)
    );
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    assert_eq!(primitive.id(), remap.output_target());
    assert_eq!(primitive.topology(), TopologyKind::TriangleList);
    assert_eq!(primitive.indices(), Some(remap.source_corner_origins()));
    assert_source_payloads(&scene, primitive.metadata_owner());

    let converted = convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target: TargetSpace::try_new(
                Handedness::Right,
                Axis::PositiveY,
                Axis::NegativeZ,
                0.5,
                FrontFaceWinding::CounterClockwise,
            )
            .unwrap(),
            source_assumptions: None,
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(converted.disposition(), PostProcessRunDisposition::Changed);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_source_payloads(&scene, primitive.metadata_owner());
    let tangent_owner = primitive
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
        .unwrap()
        .metadata_owner();
    let target = primitive.id();
    let generated = prepare_triangles(
        &mut scene,
        &[target],
        TrianglePreparationOptions {
            normals: Some(NormalOptions {
                mode: NormalMode::Flat,
                existing: ExistingNormals::Replace,
            }),
            tangents: TangentPolicy::Remove,
            ..TrianglePreparationOptions::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(generated.disposition(), PostProcessRunDisposition::Changed);
    assert!(matches!(
        scene.source_origin(tangent_owner),
        Err(SourceOriginLookupError::GenerationMismatch { .. })
    ));
    let PostProcessOutcome::Geometry(geometry) = generated.outcome() else {
        panic!("normal replacement and tangent removal must report geometry");
    };
    assert_eq!(geometry.selected_target_count(), 1);
    assert_eq!(geometry.remaps().len(), 0);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: 1,
            tangent_removals: 1,
            ..GeometryFieldEffects::default()
        }
    );
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    assert!(
        primitive
            .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
            .is_none()
    );
    assert!(primitive.normals(AttributeDomain::Vertex).is_none());
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    let normal = primitive.normals(AttributeDomain::Face).unwrap();
    assert_eq!(normal.len(), 2);
    assert!(
        scene
            .metadata_entries()
            .all(|entry| entry.value() != MetadataValueRef::String("canonical tangent annotation"))
    );
    let untouched = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next_back()
        .unwrap();
    assert_namespaced_tangent_source(&scene, untouched);
    // Removing an entity annotation leaves source-owned bytes and the surviving origins intact.
    assert_source_payloads(&scene, primitive.metadata_owner());
    let normal = scene.attribute(normal.id()).unwrap();
    assert!(
        scene
            .source_origin(normal.metadata_owner())
            .unwrap()
            .is_none()
    );
}

#[cfg(feature = "format-gltf")]
#[test]
fn facade_follows_actual_gltf_source_locators_after_selected_node_reordering() {
    let document = br#"{
      "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[2]}],
      "nodes":[
        {"name":"same","extras": {"exact":1.00e+02}},
        {"name":"unselected","extras":false},
        {"name":"same","children":[0],"extras":null}
      ]
    }"#;
    let report = Importer::new()
        .unwrap()
        .read_bytes("reordered.gltf", document)
        .unwrap();
    let scene = report.scene();
    let root = scene.roots().next().unwrap();
    let child = root.children().next().unwrap();
    assert_eq!((root.name(), child.name()), (Some("same"), Some("same")));
    for (node, expected_index, expected_declaration, expected_json) in [
        (
            root,
            2,
            br#"{"name":"same","children":[0],"extras":null}"#.as_slice(),
            b"null".as_slice(),
        ),
        (
            child,
            0,
            br#"{"name":"same","extras": {"exact":1.00e+02}}"#.as_slice(),
            br#"{"exact":1.00e+02}"#.as_slice(),
        ),
    ] {
        let object = direct_source(scene, node.metadata_owner());
        let SourceObjectLocatorRef::Structural(locator) = object.locator() else {
            panic!("node origin retains its selected original source object");
        };
        assert_eq!(locator.kind(), SourceObjectKind::Node);
        assert_eq!(locator.index(), expected_index);
        assert_eq!(locator.parent_index(), None);
        let range = locator.byte_range();
        assert_eq!(
            &document[usize::try_from(range.start).unwrap()..usize::try_from(range.end).unwrap()],
            expected_declaration
        );
        assert_eq!(object.resource().identity(), "reordered.gltf");
        assert_eq!(object.format(), "org.baozi.gltf");
        assert_eq!(extras(object), expected_json);
        assert_eq!(
            object.metadata_entries().next().unwrap().key(),
            "org.baozi.gltf:extras"
        );
    }
}
