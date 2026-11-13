use super::*;
use crate::GltfFailure;
use crate::parser::model::{AttributeStorage, LogicalMeshStorage, PrimitiveStorage};
use crate::parser::{ContentError, animation, owned_name};
use crate::source_map::SourceEntityKind;
use baozi_import::{
    DetectionOutcome, DetectionResult, DetectionScope, Format, FormatDescriptor, FormatSelection,
    ImportConfigOverlay, ImportOperationControl, ImportRequest, ImportRequestLayer,
    OptionCompileLimits, ParseResult, Probe, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuilder, SourceObjectLocatorRef,
};
use baozi_import::{MeteredVec, ParseContext};
use baozi_io::{AssetPath, MemoryAssetIo};
use baozi_operation::{CancellationOrigin, CancellationToken, ControlCause};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const FIXTURE_PRIMARY: &[u8] =
    br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]}]}"#;

#[derive(Clone, Default)]
enum FixtureFault {
    #[default]
    None,
    MissingNodeSource,
    MissingNodeOrigin,
    InspectSourceMap,
    Light,
    CancelSourceParents(CancellationToken, Arc<AtomicUsize>),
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
        let result = { build_fixture(context, &self.0) }.and_then(|model| submit(context, &model));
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
    fault: &FixtureFault,
) -> Result<NormalizedGltf<'scope>> {
    use source_profile::{DOCUMENT, SelectedSourceProfile, entity};
    let surfaces = crate::admission::admit(scope)?;
    let document = crate::document::Document::decode(scope, surfaces)?;
    if let FixtureFault::CancelSourceParents(token, visited) = fault {
        document.visit_source_ids(scope, |id, _| {
            if id.kind == SourceEntityKind::Animation {
                visited.fetch_add(1, Ordering::SeqCst);
                if id.source_index + 1 == document.tables().animations.len() {
                    token.cancel();
                }
            }
            Ok::<(), baozi_import::ParseFailure>(())
        })?;
        return Err(GltfFailure::internal("empty source parents ignored cancellation").into());
    }
    if matches!(fault, FixtureFault::InspectSourceMap) {
        inspect_source_inventory(scope, &document)?;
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
    let mut sources = SelectedSourceProfile::from_document(scope, &document, |id| {
        inventory.contains(&id)
            && !(matches!(fault, FixtureFault::MissingNodeSource) && id == node_source)
    })?;
    for (owner, source) in [
        (ProfileOwner::Node(NodeLocalId::new(0)), node_source),
        (ProfileOwner::LogicalMesh(0), mesh_source),
        (ProfileOwner::Primitive(0), primitive_source),
        (ProfileOwner::Attribute(0), position_source),
        (ProfileOwner::MeshInstance(0), node_source),
        (ProfileOwner::MorphDefinition(0), mesh_source),
        (ProfileOwner::MorphDelta(0), delta_source),
    ] {
        if matches!(fault, FixtureFault::MissingNodeOrigin)
            && owner == ProfileOwner::Node(NodeLocalId::new(0))
        {
            continue;
        }
        sources.declare_origin(scope, 1, owner, source)?;
    }
    if matches!(fault, FixtureFault::Light) {
        sources.declare_origin(scope, 1, ProfileOwner::Light(0), light_source)?;
    }
    // Unused neighbors make the fixture exercise exact, nonzero pool ranges.
    let f32_values = values(
        scope,
        &[42.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 3.0, 0.0, 43.0],
    )?;
    let u32_values = values(scope, &[u32::MAX, 2, 0, 1, u32::MAX])?;
    let positions = AttributeStorage {
        semantic: AttributeSemantic::Position,
        lanes: 3,
        values: AttributeValues::F32(1..10),
    };
    let primitive = PrimitiveStorage {
        topology: GeometryTopologyAuthoring::TriangleList,
        has_indices: true,
        indices: 1..4,
        material_assignment: MaterialAssignment::Unspecified,
        attributes: one(scope, positions)?,
        influence_offsets: values(scope, &[])?,
        influences: values(scope, &[])?,
    };
    let appearance = AppearanceStorage {
        images: scope.vec("fixture-images"),
        image_names: scope.vec("fixture-image-names"),
        encoded_image_payloads: scope.vec("fixture-images"),
        samplers: scope.vec("fixture-samplers"),
        sampler_names: scope.vec("fixture-sampler-names"),
        textures: scope.vec("fixture-textures"),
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
        f32_values,
        u32_values,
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
            };
            one(scope, argument_0)
        }?,
    };
    Ok(NormalizedGltf {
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
    let control = match &fault {
        FixtureFault::CancelSourceParents(token, _) => {
            ImportOperationControl::default().with_cancellation(token.clone())
        }
        _ => ImportOperationControl::default(),
    };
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
    Ok(request.read_asset(&io, path, control))
}

#[test]
fn source_id_traversal_cancels_before_skipping_empty_animation_parents()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut document: serde_json::Value = serde_json::from_slice(FIXTURE_PRIMARY)?;
    document["animations"] = serde_json::json!(vec![
        serde_json::json!({"channels": [], "samplers": []});
        257
    ]);
    let visited = Arc::new(AtomicUsize::new(0));
    let failure = import_fixture(
        &serde_json::to_vec(&document)?,
        FixtureFault::CancelSourceParents(CancellationToken::new(), Arc::clone(&visited)),
    )?
    .expect_err("empty-parent traversal must observe the armed signal")
    .into_operation_failure()?;
    assert_eq!(visited.load(Ordering::SeqCst), 257);
    assert!(matches!(
        failure.cause(),
        baozi_import::ImportCause::Scope(abort)
            if matches!(abort.cause(), baozi_import::ScopeAbortCause::Control(
                ControlCause::Cancelled { origin: CancellationOrigin::Signal }
            ))
    ));
    assert_eq!(failure.ledger().committed_scene_publications(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
    Ok(())
}

#[test]
fn hand_built_light_reaches_spatial_authoring_and_direct_source_origin()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    // The light payload deliberately has no decoder meaning; this seam submits the owned model.
    let primary = br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]}],"extensions":{"KHR_lights_punctual":{"lights":[{"fixture":true}]}}}"#;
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
    let source = scene.source_origin(light.metadata_owner())?.unwrap();
    assert!(
        matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
        if locator.kind() == SourceObjectKind::Light
            && locator.parent_index().is_none() && locator.index() == 0
            && locator.byte_range() == (offset as u64..offset as u64 + 16))
    );
    Ok(())
}

#[test]
fn canonical_authoring_accepts_a_hand_built_model_with_real_declaration_sources()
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
    Ok(())
}

#[test]
fn decoded_geometry_pools_preserve_mixed_streams_across_primitives()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_core::{AttributeDomain, AttributeElement, AttributeSemanticRef};
    use serde_json::json;

    const FLOAT_BITS: [u32; 3] = [0x8000_0000, 0x3eaa_aaab, 0xbf80_0001];
    const INTEGER_VALUES: [[u32; 2]; 3] = [[65535, 7], [1, 60000], [32769, 42]];
    const NORMALIZED_VALUES: [[f32; 2]; 3] = [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]];
    const COLOR_VALUES: [[f32; 4]; 3] = [
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    ];
    let mut binary = [-0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    binary.extend(FLOAT_BITS.into_iter().flat_map(u32::to_le_bytes));
    binary.extend(
        [65535_u16, 7, 1, 60000, 32769, 42]
            .into_iter()
            .flat_map(u16::to_le_bytes),
    );
    binary.extend_from_slice(&[255, 0, 0, 177, 0, 255, 0, 178, 0, 0, 255, 179]);
    binary.extend_from_slice(&[0, 255, 177, 178, 255, 0, 179, 180, 255, 255, 181, 182]);
    binary.extend([2_u16, 0, 1].into_iter().flat_map(u16::to_le_bytes));
    let attributes = json!({
        "POSITION": 0, "_FLOAT": 1, "_ID": 2, "COLOR_0": 3,
        "_NORMALIZED": 4, "TEXCOORD_0": 6,
    });
    let document = serde_json::to_vec(&json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0, 1]}], "nodes": [{"mesh": 0}, {"mesh": 1}],
        "meshes": [
            {"primitives": [
                {"attributes": attributes.clone(), "indices": 5},
                {"attributes": attributes.clone()},
            ]},
            {"primitives": [{"attributes": attributes, "indices": 5}]},
        ],
        "buffers": [{"uri": "pooled.bin", "byteLength": binary.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 12},
            {"buffer": 0, "byteOffset": 48, "byteLength": 12, "byteStride": 4},
            {"buffer": 0, "byteOffset": 60, "byteLength": 12, "byteStride": 4},
            {"buffer": 0, "byteOffset": 72, "byteLength": 12, "byteStride": 4},
            {"buffer": 0, "byteOffset": 84, "byteLength": 6},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5123, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC3",
                "normalized": true},
            {"bufferView": 4, "componentType": 5121, "count": 3, "type": "VEC2",
                "normalized": true},
            {"bufferView": 5, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"componentType": 5126, "count": 3, "type": "VEC2"},
        ],
    }))?;
    let io = MemoryAssetIo::new();
    for (path, bytes) in [
        ("pooled.gltf", document.as_slice()),
        ("pooled.bin", binary.as_slice()),
    ] {
        io.try_insert(AssetPath::new(path)?, Arc::<[u8]>::from(bytes))?;
    }
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter)?;
    let request = registry
        .freeze(RegistryBuildLimits::default())?
        .plan(&ImportRequest::new(), OptionCompileLimits::default())?;
    let report = request.read_asset(
        &io,
        AssetPath::new("pooled.gltf")?,
        ImportOperationControl::default(),
    )?;
    let (scene, evidence) = report.into_parts();
    drop((evidence, io, document, binary));
    assert_eq!(scene.meshes().count(), 2);
    let mut ordinal = 0;
    for mesh in scene.meshes() {
        for primitive in mesh.primitives() {
            assert_eq!(primitive.vertex_count(), 3);
            assert_eq!(primitive.attributes().len(), 6);
            assert_eq!(
                primitive.indices(),
                if ordinal == 1 {
                    None
                } else {
                    Some([2, 0, 1].as_slice())
                },
            );
            for attribute in primitive.attributes() {
                assert_eq!(attribute.domain(), AttributeDomain::Vertex);
                assert_eq!(attribute.element(3), None);
            }
            let floats = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_FLOAT"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let integers = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_ID"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let normalized = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_NORMALIZED"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let colors = primitive
                .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Vertex)
                .unwrap();
            let texcoords = primitive.texcoords(0, AttributeDomain::Vertex).unwrap();
            let Some(AttributeElement::F32(position)) = primitive.positions().unwrap().element(0)
            else {
                panic!("expected F32 positions");
            };
            assert_eq!(position[0].to_bits(), (-0.0_f32).to_bits());
            for (vertex, bits) in FLOAT_BITS.into_iter().enumerate() {
                let Some(AttributeElement::F32(value)) = floats.element(vertex) else {
                    panic!("expected F32 custom values");
                };
                assert_eq!(value.len(), 1);
                assert_eq!(value[0].to_bits(), bits);
                assert_eq!(
                    integers.element(vertex),
                    Some(AttributeElement::U32(&INTEGER_VALUES[vertex])),
                );
                assert_eq!(
                    normalized.element(vertex),
                    Some(AttributeElement::F32(&NORMALIZED_VALUES[vertex])),
                );
                assert_eq!(
                    colors.element(vertex),
                    Some(AttributeElement::F32(&COLOR_VALUES[vertex])),
                );
                assert_eq!(
                    texcoords.element(vertex),
                    Some(AttributeElement::F32(&[0.0, 0.0])),
                );
            }
            ordinal += 1;
        }
    }
    assert_eq!(ordinal, 3);
    Ok(())
}

#[test]
fn normalized_authoring_rejects_missing_declared_source_ranges()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let missing_source = br#"{"asset":{"version":"2.0"},"fixture":true,"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]}]}"#;
    for (primary, fault) in [
        (missing_source.as_slice(), FixtureFault::None),
        (FIXTURE_PRIMARY, FixtureFault::MissingNodeSource),
    ] {
        let result = import_fixture(primary, fault)?;
        assert!(
            result.is_err(),
            "an incomplete source inventory must not publish a Scene"
        );
    }
    Ok(())
}

fn inspect_source_inventory<'scope>(
    scope: &mut ParseContext<'scope, '_>,
    document: &crate::document::Document<'scope>,
) -> Result<()> {
    use source_profile::{DOCUMENT, SelectedSourceProfile, entity};
    let mut sources = SelectedSourceProfile::from_document(scope, document, |id| {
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
    sources.declare_origin(scope, 3, ProfileOwner::Node(NodeLocalId::new(0)), node_zero)?;
    sources.declare_origin(scope, 3, ProfileOwner::Node(NodeLocalId::new(1)), node_one)?;
    assert_eq!(sources.origins().len(), 2);
    assert_eq!(
        sources.origins()[0].source(),
        SourceIdentityLocalId::new(sources.source_index(scope, 3, node_zero)?)
    );
    assert_ne!(
        sources.source_index(scope, 3, node_zero)?,
        sources.source_index(scope, 3, node_one)?
    );
    Ok(())
}

#[test]
fn selected_inventory_preserves_nested_parent_identity_and_glb_raw_offsets_from_typed_declarations()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let json = br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{"name":"same"},{"name":"same"},{"name":"omitted"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}},{"attributes":{"POSITION":0}}]},{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"SCALAR"}],"animations":[{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}},{"sampler":0,"target":{"node":1,"path":"translation"}}],"samplers":[{"input":2,"output":0}]},{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}],"samplers":[{"input":2,"output":0}]}]}"#;
    let reordered = serde_json::to_vec(&serde_json::from_slice::<serde_json::Value>(json)?)?;
    for json in [json.as_slice(), reordered.as_slice()] {
        let padded_length = json.len().div_ceil(4) * 4;
        let mut glb = Vec::new();
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(20 + padded_length as u32).to_le_bytes());
        glb.extend_from_slice(&(padded_length as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(json);
        glb.resize(20 + padded_length, b' ');
        for primary in [json, glb.as_slice()] {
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
    }
    Ok(())
}

#[test]
fn direct_origins_keep_external_inventory_sparse_base_extras_and_image_roles()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_core::{MetadataOwnerRef, MetadataValueRef};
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

    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let source = scene
        .source_origin(primitive.positions().unwrap().metadata_owner())?
        .unwrap();
    assert!(
        matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
        if locator.kind() == SourceObjectKind::Accessor && locator.index() == 0)
    );
    assert_eq!(source.resource().index(), 0);
    assert!(source.index() >= 5);
    for (kind, index) in [
        (SourceObjectKind::Buffer, 0),
        (SourceObjectKind::Buffer, 1),
        (SourceObjectKind::Buffer, 2),
        (SourceObjectKind::BufferView, 0),
        (SourceObjectKind::BufferView, 1),
        (SourceObjectKind::BufferView, 2),
        (SourceObjectKind::BufferView, 3),
        (SourceObjectKind::Accessor, 1),
    ] {
        assert!(
            scene
                .source_identities()
                .any(|source| source.resource().index() == 0
                    && matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == kind && locator.index() == index))
        );
    }
    let images = scene.images().collect::<Vec<_>>();
    for (index, image) in images.iter().enumerate() {
        let source = scene.source_origin(image.metadata_owner())?.unwrap();
        assert!(
            matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
            if locator.kind() == SourceObjectKind::Image && locator.index() == index as u64)
        );
    }
    assert!(scene.source_identities().any(
        |source| source.resource().index() == 4 && source.resource().identity() == "image.png"
    ));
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
    let sampler = scene.samplers().next().unwrap();
    assert!(sampler.is_implicit_default());
    assert!(scene.source_origin(sampler.metadata_owner())?.is_none());
    let snapshot = scene.capture_snapshot(baozi_import::SceneSnapshotLimits::try_new(
        128 * 1024,
        4096,
        1_000_000,
    )?)?;
    assert_eq!(snapshot.profile_resource_count(), 5);
    let other = plan.read_bytes(
        AssetPath::new("different-generation.gltf")?,
        br#"{"asset":{"version":"2.0"}}"#,
        ImportOperationControl::default(),
    )?;
    assert!(
        matches!(other.scene().source_origin(primitive.metadata_owner()),
        Err(baozi_core::SourceOriginLookupError::GenerationMismatch { expected, actual })
            if expected == other.scene().generation() && actual == scene.generation())
    );
    Ok(())
}

#[test]
fn normalized_authoring_accepts_an_owner_without_a_declared_origin()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let report = import_fixture(FIXTURE_PRIMARY, FixtureFault::MissingNodeOrigin)??;
    let scene = report.scene();
    let node = scene
        .nodes()
        .find(|node| node.name() == Some("手工节点"))
        .unwrap();
    assert!(scene.source_origin(node.metadata_owner())?.is_none());
    Ok(())
}
