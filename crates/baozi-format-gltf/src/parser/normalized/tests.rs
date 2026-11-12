use super::*;
use crate::parser::model::{AttributeStorage, LogicalMeshStorage, PrimitiveStorage};
use crate::parser::{ContentError, owned_name};
use crate::source_map::{GltfSourceMap, SourceEntityKind};
use baozi_import::ParseContext;
use baozi_import::{
    DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor, FormatSelection,
    ImportConfigOverlay, ImportOperationControl, ImportRequest, ImportRequestLayer,
    OptionCompileLimits, ParseResult, Probe, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuilder, SourceObjectLocatorRef,
};
use baozi_io::{AssetPath, MemoryAssetIo};
use std::sync::Arc;

const FIXTURE_PRIMARY: &[u8] =
    br#"{"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{}]}],"accessors":[{},{}]}"#;

#[derive(Clone, Copy, Default)]
enum FixtureFault {
    #[default]
    None,
    MissingNodeSource,
    MissingNodeOwner,
    InspectSourceMap,
    Light,
}

struct HandBuiltModel(FixtureFault);

impl Format for HandBuiltModel {
    type Options = baozi_import::NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut baozi_import::RegistryBuildScope<'_>,
    ) -> std::result::Result<
        baozi_import::CompiledOptions<Self::Options>,
        baozi_import::OptionCompileError,
    > {
        Self::Options::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        crate::format_descriptor()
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
        let result = { build_fixture(context, self.0) }.and_then(|model| submit(context, &model));
        match result {
            Ok(()) => Ok(()),
            Err(ContentError::Scope(failure)) => Err(failure),
            Err(error) => Err(context.format_failure(error.into_format_failure())),
        }
    }
}

fn values<'scope, T: Copy>(
    scope: &mut ParseContext<'scope, '_>,
    values: &[T],
) -> Result<MeteredVec<'scope, T>> {
    let mut output = scope.vec("normalized-fixture");
    scope.extend(&mut output, values)?;
    Ok(output)
}

fn one<'scope, T>(scope: &mut ParseContext<'scope, '_>, value: T) -> Result<MeteredVec<'scope, T>> {
    let mut output = scope.vec("normalized-fixture");
    scope.push(&mut output, value)?;
    Ok(output)
}

fn build_fixture<'scope>(
    scope: &mut ParseContext<'scope, '_>,
    fault: FixtureFault,
) -> Result<NormalizedGltf<'scope>> {
    use source_profile::{DOCUMENT, OwnerSourceRun, SelectedSourceProfile, entity};
    let map = GltfSourceMap::from_primary_for_test(scope)?;
    if matches!(fault, FixtureFault::InspectSourceMap) {
        inspect_source_inventory(scope, &map)?;
    }
    let node_source = entity(SourceEntityKind::Node, None, 0);
    let mesh_source = entity(SourceEntityKind::Mesh, None, 0);
    let primitive_source = entity(SourceEntityKind::Primitive, Some(0), 0);
    let position_source = entity(SourceEntityKind::Accessor, None, 0);
    let delta_source = entity(SourceEntityKind::Accessor, None, 1);
    let light_source = entity(SourceEntityKind::Light, None, 0);
    let inventory = [
        DOCUMENT,
        node_source,
        mesh_source,
        primitive_source,
        position_source,
        delta_source,
        light_source,
    ];
    let mut sources = SelectedSourceProfile::from_source_map(scope, &map, |id| {
        inventory.contains(&id)
            && !(matches!(fault, FixtureFault::MissingNodeSource) && id == node_source)
    })?;
    let mut run = OwnerSourceRun::new(scope)?;
    let suspended = OwnerSourceRun::new(scope)?;
    for (owner, identities) in [
        (ProfileOwner::Scene, &[DOCUMENT][..]),
        (ProfileOwner::SyntheticRoot, &[DOCUMENT][..]),
        (ProfileOwner::Node(NodeLocalId::new(0)), &[node_source][..]),
        (ProfileOwner::LogicalMesh(0), &[mesh_source][..]),
        (ProfileOwner::Primitive(0), &[primitive_source][..]),
        (
            ProfileOwner::Attribute(0),
            &[primitive_source, position_source][..],
        ),
        (
            ProfileOwner::MeshInstance(0),
            &[node_source, mesh_source][..],
        ),
        (ProfileOwner::MorphDefinition(0), &[mesh_source][..]),
        (
            ProfileOwner::MorphDelta(0),
            &[primitive_source, delta_source][..],
        ),
    ] {
        if matches!(fault, FixtureFault::MissingNodeOwner)
            && owner == ProfileOwner::Node(NodeLocalId::new(0))
        {
            continue;
        }
        for &source in identities {
            sources.link(scope, &mut run, owner, source)?;
        }
        sources.complete_owner(scope, &mut run, owner)?;
    }
    if matches!(fault, FixtureFault::Light) {
        sources.link(scope, &mut run, ProfileOwner::Light(0), light_source)?;
        sources.complete_owner(scope, &mut run, ProfileOwner::Light(0))?;
    }
    sources.finish(scope, &run, &suspended)?;
    let positions = AttributeStorage {
        semantic: AttributeSemantic::Position,
        lanes: 3,
        values: AttributeValues::F32(values(
            scope,
            &[0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 3.0, 0.0],
        )?),
        provenance: AccessorSources::ROOT,
    };
    let primitive = PrimitiveStorage {
        topology: GeometryTopologyAuthoring::TriangleList,
        has_indices: true,
        indices: values(scope, &[2, 0, 1])?,
        material_assignment: MaterialAssignment::Unspecified,
        attributes: one(scope, positions)?,
        influence_offsets: values(scope, &[])?,
        influences: values(scope, &[])?,
        provenance_offset: 0,
        provenance_count: 1,
    };
    let appearance = AppearanceStorage {
        images: scope.vec("fixture-images"),
        image_names: scope.vec("fixture-image-names"),
        encoded_image_payloads: scope.vec("fixture-images"),
        samplers: scope.vec("fixture-samplers"),
        sampler_names: scope.vec("fixture-sampler-names"),
        sampler_provenance: values(scope, &[])?,
        textures: scope.vec("fixture-textures"),
        texture_provenance: values(scope, &[])?,
        texture_names: scope.vec("fixture-texture-names"),
        bindings: scope.vec("fixture-bindings"),
        materials: scope.vec("fixture-materials"),
        image_ids: values(scope, &[])?,
        sampler_ids: values(scope, &[])?,
        texture_ids: values(scope, &[])?,
        default_sampler: None,
        default_material: None,
        material_ids: values(scope, &[])?,
    };
    let mesh = LogicalMeshStorage {
        name: owned_name(scope, Some("hand-built mesh"), "fixture-mesh-name")?,
        primitives: one(scope, primitive)?,
    };
    let node_id = NodeLocalId::new(0);
    let geometry = GeometryStorage {
        logical_meshes: one(scope, mesh)?,
        logical_mesh_ids: values(scope, &[Some(LogicalMeshLocalId::new(0))])?,
        primitive_provenance: values(scope, &[0])?,
    };
    let nodes = NodeStorage {
        roots: values(scope, &[node_id])?,
        nodes: values(
            scope,
            &[NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                if matches!(fault, FixtureFault::Light) {
                    Presence::Present(LightLocalId::new(0))
                } else {
                    Presence::Absent
                },
            )],
        )?,
        names: {
            let argument_0 = owned_name(scope, Some("手工节点"), "fixture-node-name")?;
            one(scope, argument_0)
        }?,
        node_ids: values(scope, &[Some(node_id)])?,
        mesh_instances: one(
            scope,
            MeshInstanceStorage {
                authored: GeometryMeshInstanceAuthoring::new(node_id, LogicalMeshLocalId::new(0)),
                skin_index: None,
                source_node_index: 0,
            },
        )?,
    };
    let morphs = morph::MorphStorage {
        definitions: values(
            scope,
            &[MorphTargetDefinitionAuthoring::new(
                MorphTargetIdentity::new(0),
                Presence::Absent,
            )],
        )?,
        logical_meshes: {
            let argument_0 = morph::LogicalMorphStorage {
                definitions: AuthoringRange::new(0, 1),
                weights: values(scope, &[0.5])?,
            };
            one(scope, argument_0)
        }?,
        primitives: one(scope, 0..1)?,
        targets: one(scope, morph::MorphTargetStorage { deltas: 0..1 })?,
        deltas: {
            let argument_0 = morph::MorphDeltaStorage {
                semantic: MorphDeltaSemantic::Position,
                values: values(scope, &[0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 3.0])?,
                provenance: AccessorSources::ROOT,
            };
            one(scope, argument_0)
        }?,
    };
    Ok(NormalizedGltf {
        selection_request: SourceScopeSelectionRequest::DocumentDefault,
        sources,
        appearance,
        geometry,
        cameras: CameraStorage {
            authored: scope.vec("fixture-cameras"),
            names: scope.vec("fixture-camera-names"),
            camera_ids: values(scope, &[])?,
        },
        lights: if matches!(fault, FixtureFault::Light) {
            super::super::lights::LightStorage {
                authored: one(
                    scope,
                    LightDefinition::try_from_scaled_linear_srgb(
                        LightKind::point(Some(8.0)).unwrap(),
                        LocalAxes::STANDARD,
                        Color::WHITE,
                        2.0,
                    )
                    .unwrap(),
                )?,
                names: {
                    let argument_0 =
                        owned_name(scope, Some("Hand-built light"), "fixture-light-name")?;
                    one(scope, argument_0)
                }?,
                light_ids: values(scope, &[Some(LightLocalId::new(0))])?,
            }
        } else {
            super::super::lights::LightStorage {
                authored: values(scope, &[])?,
                names: scope.vec("fixture-light-names"),
                light_ids: values(scope, &[])?,
            }
        },
        nodes,
        skins: SkinStorage {
            skins: scope.vec("fixture-skins"),
            skin_ids: values(scope, &[])?,
        },
        instance_deformations: {
            let argument_0 = InstanceDeformationStorage {
                skin: Presence::Absent,
                weights: Some(values(scope, &[0.75])?),
            };
            one(scope, argument_0)
        }?,
        buffers: BufferResources {
            values: scope.vec("fixture-buffers"),
        },
        external_images: ExternalImageResources {
            values: scope.vec("fixture-images"),
            resource_offset: 1,
        },
        animations: animation::AnimationStorage::empty(scope),
        morphs,
    })
}

fn import_fixture(
    primary: &[u8],
    fault: FixtureFault,
) -> std::result::Result<
    baozi_import::ImportResult<baozi_import::ImportReport>,
    Box<dyn std::error::Error>,
> {
    let mut registry = RegistryBuilder::new();
    registry.register(HandBuiltModel(fault))?;
    let request = registry.freeze(RegistryBuildLimits::default())?.plan(
        &ImportRequest::from_layers(
            ImportRequestLayer::default(),
            ImportRequestLayer::new(
                ImportConfigOverlay::default()
                    .with_format_selection(FormatSelection::Forced(FormatId::new(FORMAT_ID)?)),
            ),
        ),
        OptionCompileLimits::default(),
    )?;
    let io = MemoryAssetIo::new();
    let path = AssetPath::new("hand-built.gltf")?;
    io.try_insert(path.clone(), Arc::<[u8]>::from(primary))?;
    Ok(request.read_asset(&io, path, ImportOperationControl::default()))
}

#[test]
fn hand_built_light_reaches_spatial_authoring_and_root_definition_provenance()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    // The light payload deliberately has no decoder meaning; this seam submits the owned model.
    let primary = br#"{"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{}]}],"accessors":[{},{}],"extensions":{"KHR_lights_punctual":{"lights":[{"fixture":true}]}}}"#;
    let report = import_fixture(primary, FixtureFault::Light)??;
    let scene = report.scene();
    let light = scene.lights().next().unwrap();
    assert_eq!(scene.lights().count(), 1);
    assert_eq!(
        scene.nodes().next().unwrap().light().unwrap().id(),
        light.id()
    );
    assert_eq!(light.definition().intensity(), 2.0);
    assert_eq!(light.definition().kind().range(), Some(8.0));
    let offset = std::str::from_utf8(primary)?
        .find(r#"{"fixture":true}]}}"#)
        .unwrap();
    assert!(scene.owner_provenance(light.metadata_owner())?.any(|node| {
        matches!(node.kind(), baozi_core::ProvenanceKindRef::Source(source)
            if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::Light
                    && locator.parent_index().is_none()
                    && locator.index() == 0
                    && locator.byte_range() == (offset as u64..offset as u64 + 16)))
    }));
    Ok(())
}

#[test]
fn canonical_authoring_accepts_a_hand_built_model_without_a_decoder()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let report = import_fixture(FIXTURE_PRIMARY, FixtureFault::None)??;
    let scene = report.scene();
    let space = scene.space();
    assert_eq!(space.handedness, Handedness::Right);
    assert_eq!(space.up_axis, Axis::PositiveY);
    assert_eq!(space.front_axis, Axis::PositiveZ);
    assert_eq!(space.unit_scale_to_meters, Some(1.0));
    assert_eq!(space.front_face_winding, FrontFaceWinding::CounterClockwise);
    assert_eq!(space.uv_origin, UvOrigin::UpperLeft);
    let mesh = scene.meshes().next().unwrap();
    assert_eq!(mesh.name(), Some("hand-built mesh"));
    assert_eq!(mesh.default_morph_weights(), &[0.5]);
    assert_eq!(
        mesh.morph_target_definitions()
            .next()
            .unwrap()
            .stable_identity(),
        0
    );
    let primitive = mesh.primitives().next().unwrap();
    assert_eq!(primitive.indices(), Some([2, 0, 1].as_slice()));
    assert_eq!(primitive.vertex_count(), 3);
    assert!(
        primitive
            .attributes()
            .all(|attribute| attribute.tangent_conventions().is_none())
    );
    assert_eq!(
        primitive
            .morph_targets()
            .next()
            .unwrap()
            .deltas()
            .next()
            .unwrap()
            .data()
            .value(2),
        Some(Vec3::new(0.0, 0.0, 3.0))
    );
    let instance = scene.mesh_instances().next().unwrap();
    assert_eq!(instance.morph_weights(), Some([0.75].as_slice()));
    assert_eq!(
        scene
            .nodes()
            .find(|node| node.name() == Some("手工节点"))
            .unwrap()
            .name(),
        Some("手工节点")
    );
    assert!(report.diagnostics().is_empty());
    let snapshot = scene.capture_snapshot(baozi_import::SceneSnapshotLimits::try_new(
        32 * 1024,
        256,
        1_000_000,
    )?)?;
    assert_eq!(snapshot.profile_resource_count(), 1);
    assert_eq!(snapshot.profile_source_count(), 6);
    assert_eq!(snapshot.profile_provenance_node_count(), 7);
    assert_eq!(snapshot.profile_operation_count(), 1);
    assert_eq!(snapshot.profile_evidence_count(), 1);
    assert_eq!(snapshot.profile_parent_reference_count(), 1);
    assert_eq!(snapshot.profile_attachment_count(), 19);
    Ok(())
}

#[test]
fn normalized_authoring_rejects_missing_required_source_ranges_and_owner_links()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let missing_source = br#"{"fixture":true,"meshes":[{"primitives":[{}]}],"accessors":[{},{}]}"#;
    for (primary, fault) in [
        (missing_source.as_slice(), FixtureFault::None),
        (FIXTURE_PRIMARY, FixtureFault::MissingNodeSource),
        (FIXTURE_PRIMARY, FixtureFault::MissingNodeOwner),
    ] {
        let result = import_fixture(primary, fault)?;
        assert!(
            result.is_err(),
            "an incomplete source inventory must not publish a Scene"
        );
    }
    Ok(())
}

fn inspect_source_inventory(
    scope: &mut ParseContext<'_, '_>,
    map: &GltfSourceMap<'_>,
) -> Result<()> {
    use source_profile::{DOCUMENT, OwnerSourceRun, SelectedSourceProfile, entity};
    let mut sources = SelectedSourceProfile::from_source_map(scope, map, |id| {
        id.kind != SourceEntityKind::Node || id.source_index < 2
    })?;
    let raw_base = if scope.primary_bytes().starts_with(b"glTF") {
        20
    } else {
        0
    };
    let document = sources.required(scope, DOCUMENT)?;
    let SourceObjectLocator::Structural(document) = &document.locator else {
        panic!("glTF document must have a structural locator");
    };
    assert_eq!(document.kind(), SourceObjectKind::Document);
    assert_eq!(document.parent_index(), None);
    assert_eq!(document.index(), 0);
    assert_eq!(document.byte_offset(), raw_base);

    for (entity_kind, object_kind) in [
        (SourceEntityKind::Primitive, SourceObjectKind::Primitive),
        (
            SourceEntityKind::AnimationChannel,
            SourceObjectKind::AnimationChannel,
        ),
        (
            SourceEntityKind::AnimationSampler,
            SourceObjectKind::AnimationSampler,
        ),
    ] {
        let left = sources.required(scope, entity(entity_kind, Some(0), 0))?;
        let right = sources.required(scope, entity(entity_kind, Some(1), 0))?;
        let (SourceObjectLocator::Structural(left), SourceObjectLocator::Structural(right)) =
            (&left.locator, &right.locator)
        else {
            panic!("nested glTF declarations must have structural locators");
        };
        assert_eq!(
            (left.kind(), left.parent_index(), left.index()),
            (object_kind, Some(0), 0)
        );
        assert_eq!(
            (right.kind(), right.parent_index(), right.index()),
            (object_kind, Some(1), 0)
        );
        assert_ne!(left, right);
    }
    let node_zero = entity(SourceEntityKind::Node, None, 0);
    let node_one = entity(SourceEntityKind::Node, None, 1);
    assert!(
        sources
            .required(scope, entity(SourceEntityKind::Node, None, 2))
            .is_err()
    );
    let raw = scope.primary_bytes();
    let json = std::str::from_utf8(&raw[raw_base as usize..]).unwrap();
    let node_text = r#"{"name":"same"}"#;
    let first_node = json.find(node_text).unwrap();
    let second_node = first_node
        + node_text.len()
        + json[first_node + node_text.len()..]
            .find(node_text)
            .unwrap();
    for (source, offset) in [(node_zero, first_node), (node_one, second_node)] {
        let selected = sources.required(scope, source)?;
        let SourceObjectLocator::Structural(locator) = &selected.locator else {
            panic!("selected glTF node must have a structural locator");
        };
        assert_eq!(locator.kind(), SourceObjectKind::Node);
        assert_eq!(locator.parent_index(), None);
        assert_eq!(locator.index(), source.source_index as u64);
        assert_eq!(
            locator.byte_range(),
            raw_base + offset as u64..raw_base + (offset + node_text.len()) as u64
        );
    }
    let mut run = OwnerSourceRun::new(scope)?;
    let suspended = OwnerSourceRun::new(scope)?;
    let owner = ProfileOwner::Node(NodeLocalId::new(1));
    sources.link(scope, &mut run, owner, node_one)?;
    sources.complete_owner(scope, &mut run, owner)?;
    let owner = ProfileOwner::Node(NodeLocalId::new(0));
    sources.link(scope, &mut run, owner, node_zero)?;
    sources.link(scope, &mut run, owner, node_zero)?;
    sources.complete_owner(scope, &mut run, owner)?;
    sources.finish(scope, &run, &suspended)?;
    assert_eq!(sources.link_count(), 2);
    let ordinal = sources.for_owner(scope, owner)?[0];
    assert_eq!(sources.source(scope, ordinal)?.id, node_zero);
    assert_ne!(
        sources.source_index(scope, 1, node_zero)?,
        sources.source_index(scope, 1, node_one)?
    );
    let mut owners = scope.vec("fixture-source-order-owners");
    let mut provenance = scope.vec("fixture-source-order-values");
    push_owner_sources(
        scope,
        &mut owners,
        &mut provenance,
        &sources,
        3,
        owner,
        [0, 1, 2],
    )?;
    let other = ProfileOwner::Node(NodeLocalId::new(1));
    push_owner_sources(
        scope,
        &mut owners,
        &mut provenance,
        &sources,
        3,
        other,
        [0, 2],
    )?;
    assert_eq!(
        provenance.as_slice(),
        [0, 1, 2, 3, 0, 2, 4].map(ProvenanceLocalId::new)
    );
    assert_eq!(owners.as_slice()[0].provenance_count, 4);
    assert_eq!(owners.as_slice()[1].provenance_offset, 4);
    Ok(())
}

#[test]
fn selected_inventory_preserves_nested_parent_identity_and_glb_raw_offsets_without_a_decoder()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let json = br#"{"fixture":true,"nodes":[{"name":"same"},{"name":"same"},{"name":"omitted"}],"meshes":[{"primitives":[{},{}]},{"primitives":[{}]}],"accessors":[{},{}],"animations":[{"channels":[{},{}],"samplers":[{}]},{"channels":[{}],"samplers":[{}]}]}"#;
    let padded_length = json.len().div_ceil(4) * 4;
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(20 + padded_length as u32).to_le_bytes());
    glb.extend_from_slice(&(padded_length as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(json);
    glb.resize(20 + padded_length, b' ');
    for primary in [json.as_slice(), glb.as_slice()] {
        let report = import_fixture(primary, FixtureFault::InspectSourceMap)??;
        let snapshot =
            report
                .scene()
                .capture_snapshot(baozi_import::SceneSnapshotLimits::try_new(
                    32 * 1024,
                    256,
                    1_000_000,
                )?)?;
        assert_eq!(snapshot.profile_source_count(), 6);
    }
    Ok(())
}

#[test]
fn borrowed_source_dependencies_keep_external_prefix_sparse_base_extras_and_image_roles()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_core::{
        MetadataOwnerRef, MetadataValueRef, ProvenanceKindRef, ProvenanceOperationKindRef,
    };
    let primary = serde_json::to_vec(&serde_json::json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}, "emissiveTexture": {"index": 1}}],
        "textures": [{"source": 0}, {"source": 1}],
        "images": [{"uri": "image.png", "name": "external"}, {"bufferView": 3, "mimeType": "image/png"}],
        "buffers": [
            {"byteLength": 36, "uri": "base.bin", "extras": {"declared-base": true}},
            {"byteLength": 4, "uri": "indices.bin"},
            {"byteLength": 37, "uri": "values.bin"},
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36, "extras": "base-view"},
            {"buffer": 1, "byteLength": 3},
            {"buffer": 2, "byteLength": 36},
            {"buffer": 2, "byteOffset": 36, "byteLength": 1},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0], "extras": ["sparse"],
                "sparse": {"count": 3, "indices": {"bufferView": 1, "componentType": 5121}, "values": {"bufferView": 2}}},
            {"componentType": 5126, "count": 3, "type": "VEC2"},
        ],
    }))?;
    let mut replacements = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    replacements.push(0);
    let io = MemoryAssetIo::new();
    for (path, bytes) in [
        ("source-dependencies.gltf", primary.as_slice()),
        ("base.bin", &[0; 36][..]),
        ("indices.bin", &[0, 1, 2, 0][..]),
        ("values.bin", replacements.as_slice()),
        ("image.png", &[0][..]),
    ] {
        io.try_insert(AssetPath::new(path)?, Arc::<[u8]>::from(bytes))?;
    }
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter)?;
    let plan = registry
        .freeze(RegistryBuildLimits::default())?
        .plan(&ImportRequest::new(), OptionCompileLimits::default())?;
    let report = plan.read_asset(
        &io,
        AssetPath::new("source-dependencies.gltf")?,
        ImportOperationControl::default(),
    )?;
    assert!(report.evidence().matches_scene(report.scene()));
    let (scene, evidence) = report.into_parts();
    drop((evidence, io, primary, replacements));

    let coordinates = |node: baozi_core::ProvenanceRef<'_>| {
        let ProvenanceKindRef::Source(source) = node.kind() else {
            panic!("source dependencies must remain Source nodes");
        };
        let SourceObjectLocatorRef::Structural(locator) = source.locator() else {
            panic!("declaration dependencies retain primary structural locators");
        };
        assert_eq!(source.resource().index(), 0);
        assert!(source.index() >= 5);
        (locator.kind(), locator.index())
    };
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let direct = scene
        .owner_provenance(primitive.positions().unwrap().metadata_owner())?
        .collect::<Vec<_>>();
    let accessor = direct
        .iter()
        .copied()
        .find(|node| {
            matches!(node.kind(), ProvenanceKindRef::Source(source)
            if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::Accessor))
        })
        .unwrap();
    assert_eq!(coordinates(accessor), (SourceObjectKind::Accessor, 0));
    assert_eq!(accessor.depth(), 3);
    assert_eq!(
        accessor.parents().map(coordinates).collect::<Vec<_>>(),
        vec![
            (SourceObjectKind::BufferView, 0),
            (SourceObjectKind::BufferView, 1),
            (SourceObjectKind::BufferView, 2),
        ]
    );
    for (index, view) in accessor.parents().enumerate() {
        assert_eq!(view.depth(), 2);
        assert_eq!(view.parents().len(), 1);
        let buffer = view.parents().next().unwrap();
        assert_eq!(
            coordinates(buffer),
            (SourceObjectKind::Buffer, index as u64)
        );
        assert_eq!(buffer.depth(), 1);
        assert_eq!(buffer.parents().len(), 0);
    }
    let implicit_zero = scene
        .provenance_nodes()
        .find(|node| {
            matches!(node.kind(), ProvenanceKindRef::Source(source)
            if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::Accessor && locator.index() == 1))
        })
        .unwrap();
    assert_eq!(implicit_zero.parents().len(), 0);
    assert_eq!(implicit_zero.depth(), 1);
    let images = scene.images().collect::<Vec<_>>();
    let external_image = scene
        .owner_provenance(images[0].metadata_owner())?
        .collect::<Vec<_>>();
    assert_eq!(external_image.len(), 3);
    assert!(external_image.iter().any(|node| {
        matches!(node.kind(), ProvenanceKindRef::Source(source)
            if source.resource().index() == 4 && source.resource().identity() == "image.png")
    }));
    let embedded_image = scene
        .owner_provenance(images[1].metadata_owner())?
        .collect::<Vec<_>>();
    assert_eq!(embedded_image.len(), 4);
    let image_view = embedded_image
        .iter()
        .copied()
        .find(|node| {
            matches!(node.kind(), ProvenanceKindRef::Source(source)
            if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::BufferView))
        })
        .unwrap();
    assert_eq!(coordinates(image_view), (SourceObjectKind::BufferView, 3));
    assert_eq!(
        image_view.parents().map(coordinates).collect::<Vec<_>>(),
        vec![(SourceObjectKind::Buffer, 2)]
    );
    for (kind, raw) in [
        (
            SourceObjectKind::Buffer,
            br#"{"declared-base":true}"#.as_slice(),
        ),
        (SourceObjectKind::BufferView, br#""base-view""#.as_slice()),
        (SourceObjectKind::Accessor, br#"["sparse"]"#.as_slice()),
    ] {
        let entry = scene
            .metadata_entries()
            .find(|entry| {
                entry.key() == "org.baozi.gltf:extras"
                    && matches!(entry.owner(), MetadataOwnerRef::SourceObject(source)
                    if matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                        if locator.kind() == kind && locator.index() == 0))
            })
            .unwrap();
        assert!(
            matches!(entry.value(), MetadataValueRef::Bytes { media_type: "application/json", payload } if payload == raw)
        );
    }
    assert!(
        scene
            .metadata_entries()
            .any(|entry| entry.key() == "org.baozi.gltf:source-name"
                && matches!(entry.value(), MetadataValueRef::String("external")))
    );
    let operations = scene
        .provenance_nodes()
        .filter_map(|node| match node.kind() {
            ProvenanceKindRef::Operation(operation) => Some((node, operation)),
            ProvenanceKindRef::Source(_) => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(operations.len(), 2);
    for ((node, operation), (kind, code, digest, parents)) in operations.into_iter().zip([
        (
            ProvenanceOperationKindRef::Generated,
            "org.baozi.gltf:projection-root-v1",
            "a75232861e1b7e0e75bcb08fef6c333c6fb6800c72e71a76b2131707b68edf8e",
            2,
        ),
        (
            ProvenanceOperationKindRef::Default,
            "org.baozi.gltf:implicit-sampler-v1",
            "92460eb46123a64f897fea883fe3fe8cd370ef08786c8b1ab3ca88681130c026",
            3,
        ),
    ]) {
        assert_eq!(operation.kind(), kind);
        assert_eq!(node.parents().len(), parents);
        let actual_digest = operation
            .options_digest()
            .1
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(actual_digest, digest);
        let evidence = operation.evidence().collect::<Vec<_>>();
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].code(), code);
        assert_eq!(evidence[0].occurrence_count(), 1);
        assert_eq!(evidence[0].digest(), Some(operation.options_digest()));
    }
    let snapshot = scene.capture_snapshot(baozi_import::SceneSnapshotLimits::try_new(
        128 * 1024,
        4096,
        1_000_000,
    )?)?;
    assert_eq!(snapshot.profile_resource_count(), 5);
    assert_eq!(snapshot.profile_operation_count(), 2);
    assert_eq!(snapshot.profile_parent_reference_count(), 12);
    let other = plan.read_bytes(
        AssetPath::new("different-generation.gltf")?,
        br#"{"asset":{"version":"2.0"}}"#,
        ImportOperationControl::default(),
    )?;
    assert!(other.scene().provenance(accessor.id()).is_err());
    assert!(
        other
            .scene()
            .owner_provenance(primitive.metadata_owner())
            .is_err()
    );
    Ok(())
}
