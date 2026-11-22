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
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const FIXTURE_GEOMETRY: &[u8] = &[
    0, 0, 40, 66, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 64, 64, 0, 0, 0, 0, 0, 0, 44, 66, 255, 255, 2, 0, 0, 0, 1, 0, 255, 255,
];

const FIXTURE_PRIMARY: &[u8] =
    br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,3,0],"bufferView":0},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"buffers":[{"byteLength":54}],"bufferViews":[{"buffer":0,"byteOffset":4,"byteLength":36},{"buffer":0,"byteOffset":46,"byteLength":6}]}"#;

#[derive(Clone, Default)]
enum FixtureFault {
    #[default]
    None,
    MissingNodeSource,
    MissingNodeOrigin,
    MissingAttributeOrigin,
    RetiredAttributeOrigin,
    InspectSourceMap,
    InspectGeometrySources,
    AttributeShape {
        lanes: u8,
        logical_count: u32,
    },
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
        let active = RefCell::new(super::super::accessor::ActiveRead::Empty);
        let result =
            { build_fixture(context, &self.0, &active) }.and_then(|model| submit(context, &model));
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

fn build_fixture<'scope, 'bytes>(
    scope: &mut ParseContext<'scope, '_>,
    fault: &FixtureFault,
    active: &'bytes RefCell<super::super::accessor::ActiveRead<'bytes>>,
) -> Result<NormalizedGltf<'scope, 'bytes>> {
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
    if matches!(fault, FixtureFault::RetiredAttributeOrigin) {
        sources.declare_origin(
            scope,
            1,
            ProfileOwner::Attribute {
                primitive: 0,
                local: 0,
            },
            position_source,
        )?;
    }
    // Borrow exact nonzero byte windows; the surrounding guard values must never be read.
    let position_accessor = document.accessors().next().unwrap();
    let bound = crate::document::read::bind(position_accessor, |_| Some(FIXTURE_GEOMETRY))?;
    let positions = super::super::accessor::FloatAttributeSource::from_bound(
        position_accessor,
        bound,
        crate::document::Semantic::Positions,
        3,
        active,
    )?;
    let index_accessor = document.accessors().last().unwrap();
    let bound = crate::document::read::bind(index_accessor, |_| Some(FIXTURE_GEOMETRY))?;
    let indices =
        super::super::accessor::IndexSource::from_bound(index_accessor, bound, 3, 3, active)?;
    if matches!(fault, FixtureFault::InspectGeometrySources) {
        let mut decoded = [0.0_f32; 9];
        let mut decoded_indices = [0; 3];
        {
            let _reading = active.borrow_mut();
            assert!(positions.read(0, &mut decoded[..2]).is_err());
            assert!(indices.read(0, &mut decoded_indices[..1]).is_err());
        }
        assert_eq!(positions.read(0, &mut decoded[..2])?, 2);
        assert_eq!(indices.read(0, &mut decoded_indices[..1])?, 1);
        assert!(positions.read(2, &mut decoded[2..6]).is_err());
        // A new field starts at zero even when the previous cursor was partial.
        assert_eq!(positions.read(0, &mut decoded[..2])?, 2);
        assert_eq!(positions.read(2, &mut decoded[2..6])?, 4);
        assert_eq!(positions.read(6, &mut decoded[6..])?, 3);
        assert_eq!(decoded, [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 3.0, 0.0]);
        assert!(indices.read(1, &mut decoded_indices[1..]).is_err());
        assert_eq!(indices.read(0, &mut decoded_indices[..2])?, 2);
        assert_eq!(indices.read(2, &mut decoded_indices[2..])?, 1);
        assert_eq!(decoded_indices, [2, 0, 1]);
        // Actual submission reads both same sources from offset zero again.
    }
    let position_attribute = AttributeStorage {
        semantic: AttributeSemantic::Position,
        lanes: 3,
        logical_count: 3,
        source: 0,
        source_origin: if matches!(
            fault,
            FixtureFault::MissingAttributeOrigin | FixtureFault::RetiredAttributeOrigin
        ) {
            None
        } else {
            Some(authoring_u32(
                scope,
                position_source.source_index,
                "gltf-source-accessor",
            )?)
        },
    };
    let mut attributes = one(scope, position_attribute)?;
    if matches!(
        fault,
        FixtureFault::InspectGeometrySources | FixtureFault::AttributeShape { .. }
    ) {
        let source_origin =
            authoring_u32(scope, delta_source.source_index, "gltf-source-accessor")?;
        let (lanes, logical_count) = match fault {
            FixtureFault::AttributeShape {
                lanes,
                logical_count,
            } => (*lanes, *logical_count),
            _ => (3, 3),
        };
        scope.push(
            &mut attributes,
            AttributeStorage {
                semantic: AttributeSemantic::Custom(
                    CustomAttributeSemantic::new("gltf:_SHARED").unwrap(),
                ),
                lanes,
                logical_count,
                source: 0,
                source_origin: Some(source_origin),
            },
        )?;
        if matches!(fault, FixtureFault::AttributeShape { .. }) {
            scope.push(
                &mut attributes,
                AttributeStorage {
                    semantic: AttributeSemantic::Custom(
                        CustomAttributeSemantic::new("gltf:_SHARED_AGAIN").unwrap(),
                    ),
                    lanes: 3,
                    logical_count: 3,
                    source: 0,
                    source_origin: Some(source_origin),
                },
            )?;
        }
    }
    let primitive = PrimitiveStorage {
        topology: GeometryTopologyAuthoring::TriangleList,
        indices: Some((3, 0)),
        material_assignment: MaterialAssignment::Unspecified,
        attributes: 0..attributes.len(),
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
        primitives: 0..1,
    };
    let node_id = NodeLocalId::new(0);
    let geometry = GeometryStorage {
        logical_meshes: one(scope, mesh)?,
        primitives: one(scope, primitive)?,
        attributes,
        logical_mesh_ids: values(scope, &[Some(LogicalMeshLocalId::new(0))])?,
        bindings: super::super::accessor::BindingSet {
            attributes: one(scope, (AttributeSource::F32(positions), 0))?,
            indices: one(scope, indices)?,
        },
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
                sparse: None,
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
    Ok(())
}

#[test]
fn hand_built_light_reaches_spatial_authoring_and_direct_source_origin()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    // The light payload deliberately has no decoder meaning; this seam submits the owned model.
    let primary = br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,3,0],"bufferView":0},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"extensions":{"KHR_lights_punctual":{"lights":[{"fixture":true}]}},"buffers":[{"byteLength":54}],"bufferViews":[{"buffer":0,"byteOffset":4,"byteLength":36},{"buffer":0,"byteOffset":46,"byteLength":6}]}"#;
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
        .find(r#"{"fixture":true}"#)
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
fn borrowed_geometry_sources_cross_tuple_blocks_and_restart_for_actual_submission()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let report = import_fixture(FIXTURE_PRIMARY, FixtureFault::InspectGeometrySources)??;
    let scene = report.scene();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.vertex_count(), 3);
    assert_eq!(primitive.indices(), Some([2, 0, 1].as_slice()));
    let Some(baozi_core::AttributeElement::F32(value)) = primitive.positions().unwrap().element(2)
    else {
        panic!("the re-read source must retain F32 positions");
    };
    assert_eq!(value, &[0.0, 3.0, 0.0]);
    let Some(baozi_core::AttributeElement::F32(shared)) = primitive
        .attribute(
            baozi_core::AttributeSemanticRef::Custom("gltf:_SHARED"),
            AttributeDomain::Vertex,
        )
        .unwrap()
        .element(2)
    else {
        panic!("the shared payload must retain F32 values");
    };
    assert_eq!(shared, value);
    assert_eq!(shared.as_ptr(), value.as_ptr());
    let position_source = scene
        .source_origin(primitive.positions().unwrap().metadata_owner())?
        .unwrap();
    let shared_source = scene
        .source_origin(
            primitive
                .attribute(
                    baozi_core::AttributeSemanticRef::Custom("gltf:_SHARED"),
                    AttributeDomain::Vertex,
                )
                .unwrap()
                .metadata_owner(),
        )?
        .unwrap();
    for (source, index) in [(position_source, 0), (shared_source, 1)] {
        assert!(
            matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
            if locator.kind() == SourceObjectKind::Accessor && locator.index() == index)
        );
    }
    assert_ne!(position_source.index(), shared_source.index());
    Ok(())
}

#[test]
fn normalized_attribute_shape_mismatches_keep_the_independent_source_path()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let report = import_fixture(
        FIXTURE_PRIMARY,
        FixtureFault::AttributeShape {
            lanes: 1,
            logical_count: 3,
        },
    )??;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let attribute = primitive
        .attribute(
            baozi_core::AttributeSemanticRef::Custom("gltf:_SHARED"),
            AttributeDomain::Vertex,
        )
        .unwrap();
    assert_eq!(attribute.lanes(), 1);
    assert_eq!(attribute.len(), 3);
    let Some(baozi_core::AttributeElement::F32(value)) = attribute.element(0) else {
        panic!("the independent declaration must retain its own F32 shape");
    };
    let Some(baozi_core::AttributeElement::F32(position)) =
        primitive.positions().unwrap().element(0)
    else {
        panic!("expected F32 positions");
    };
    assert_eq!(value, &[0.0]);
    assert_ne!(value.as_ptr(), position.as_ptr());
    let Some(baozi_core::AttributeElement::F32(shared_again)) = primitive
        .attribute(
            baozi_core::AttributeSemanticRef::Custom("gltf:_SHARED_AGAIN"),
            AttributeDomain::Vertex,
        )
        .unwrap()
        .element(0)
    else {
        panic!("a later matching row must retain the original definition");
    };
    assert_eq!(shared_again, position);
    assert_eq!(shared_again.as_ptr(), position.as_ptr());

    let failure = import_fixture(
        FIXTURE_PRIMARY,
        FixtureFault::AttributeShape {
            lanes: 3,
            logical_count: 2,
        },
    )?
    .expect_err("a reused binding must not replace the consumer's declared count")
    .into_operation_failure()?;
    assert!(matches!(
        failure.cause().scene_validation_error(),
        Some(baozi_core::SceneValidationError::AttributeCardinality {
            attribute: 1,
            domain: AttributeDomain::Vertex,
            expected: 3,
            actual: 2,
        })
    ));
    Ok(())
}

fn import_geometry_sources(
    document: &[u8],
    binary: &[u8],
) -> std::result::Result<
    baozi_import::ImportResult<baozi_import::ImportReport>,
    Box<dyn std::error::Error>,
> {
    let io = MemoryAssetIo::new();
    for (path, bytes) in [("sources.gltf", document), ("sources.bin", binary)] {
        io.try_insert(AssetPath::new(path)?, Arc::<[u8]>::from(bytes))?;
    }
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter)?;
    let request = registry
        .freeze(RegistryBuildLimits::default())?
        .plan(&ImportRequest::new(), OptionCompileLimits::default())?;
    Ok(request.read_asset(
        &io,
        AssetPath::new("sources.gltf")?,
        ImportOperationControl::default(),
    ))
}

#[test]
fn direct_geometry_sources_preserve_mixed_streams_across_primitives()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_core::{AttributeDomain, AttributeElement, AttributeSemanticRef};
    use serde_json::json;

    const COUNT: usize = 37;
    const FLOAT_BITS: [u32; 3] = [0x8000_0000, 0x3eaa_aaab, 0xbf80_0001];
    const INTEGER_VALUES: [[u32; 2]; 3] = [[65535, 7], [1, 60000], [32769, 42]];
    const NORMALIZED_VALUES: [[f32; 2]; 3] = [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]];
    const COLOR_VALUES: [[f32; 4]; 3] = [
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    ];
    let mut binary = (0..COUNT)
        .flat_map(|row| match row % 3 {
            0 => [-0.0_f32, 0.0, 0.0],
            1 => [1.0, 0.0, 0.0],
            _ => [0.0, 1.0, 0.0],
        })
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let float_offset = binary.len();
    binary.extend((0..COUNT).flat_map(|row| FLOAT_BITS[row % 3].to_le_bytes()));
    let integer_offset = binary.len();
    binary.extend((0..COUNT).flat_map(|row| {
        INTEGER_VALUES[row % 3]
            .into_iter()
            .flat_map(|value| (value as u16).to_le_bytes())
    }));
    let color_offset = binary.len();
    for row in 0..COUNT {
        binary.extend_from_slice(&match row % 3 {
            0 => [255, 0, 0, 177],
            1 => [0, 255, 0, 178],
            _ => [0, 0, 255, 179],
        });
    }
    let normalized_offset = binary.len();
    for row in 0..COUNT {
        binary.extend_from_slice(&match row % 3 {
            0 => [0, 255, 177, 178],
            1 => [255, 0, 179, 180],
            _ => [255, 255, 181, 182],
        });
    }
    let index_offset = binary.len();
    binary.extend([2_u16, 0, 1].into_iter().flat_map(u16::to_le_bytes));
    let attributes = json!({
        "POSITION": 0, "_FLOAT": 1, "_ID": 2, "COLOR_0": 3,
        "_NORMALIZED": 4, "TEXCOORD_0": 6, "_UV_COPY": 6,
        "_FLOAT_COPY": 1, "_ID_COPY": 2, "COLOR_1": 3, "_COLOR_DATA": 3,
    });
    let document = serde_json::to_vec(&json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0, 1]}], "nodes": [{"mesh": 0}, {"mesh": 1}],
        "meshes": [
            {"primitives": [
                {"attributes": attributes.clone(), "indices": 5, "mode": 0},
                {"attributes": attributes.clone(), "mode": 0},
            ]},
            {"primitives": [{"attributes": attributes, "indices": 5, "mode": 0}]},
        ],
        "buffers": [{"uri": "sources.bin", "byteLength": binary.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": COUNT * 12},
            {"buffer": 0, "byteOffset": float_offset, "byteLength": COUNT * 4},
            {"buffer": 0, "byteOffset": integer_offset, "byteLength": COUNT * 4, "byteStride": 4},
            {"buffer": 0, "byteOffset": color_offset, "byteLength": COUNT * 4, "byteStride": 4},
            {"buffer": 0, "byteOffset": normalized_offset, "byteLength": COUNT * 4, "byteStride": 4},
            {"buffer": 0, "byteOffset": index_offset, "byteLength": 6},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": COUNT, "type": "VEC3",
                "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": COUNT, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5123, "count": COUNT, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5121, "count": COUNT, "type": "VEC3",
                "normalized": true},
            {"bufferView": 4, "componentType": 5121, "count": COUNT, "type": "VEC2",
                "normalized": true},
            {"bufferView": 5, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"componentType": 5126, "count": COUNT, "type": "VEC2"},
        ],
    }))?;
    let report = import_geometry_sources(&document, &binary)??;
    let (scene, evidence) = report.into_parts();
    drop((evidence, document, binary));
    assert_eq!(scene.meshes().count(), 2);
    let mut ordinal = 0;
    let mut previous_positions = None;
    let mut previous_indices = None;
    for mesh in scene.meshes() {
        for primitive in mesh.primitives() {
            assert_eq!(primitive.vertex_count(), COUNT as u32);
            assert_eq!(primitive.attributes().len(), 11);
            assert_eq!(
                primitive.indices(),
                if ordinal == 1 {
                    None
                } else {
                    Some([2, 0, 1].as_slice())
                },
            );
            if let Some(indices) = primitive.indices() {
                if let Some(previous) = previous_indices {
                    assert_ne!(indices.as_ptr(), previous);
                }
                previous_indices = Some(indices.as_ptr());
            }
            for attribute in primitive.attributes() {
                assert_eq!(attribute.domain(), AttributeDomain::Vertex);
                assert_eq!(attribute.element(COUNT), None);
                let accessor = match attribute.semantic() {
                    AttributeSemanticRef::Position => 0,
                    AttributeSemanticRef::Texcoord(0)
                    | AttributeSemanticRef::Custom("gltf:_UV_COPY") => 6,
                    AttributeSemanticRef::Color(0 | 1)
                    | AttributeSemanticRef::Custom("gltf:_COLOR_DATA") => 3,
                    AttributeSemanticRef::Custom("gltf:_FLOAT" | "gltf:_FLOAT_COPY") => 1,
                    AttributeSemanticRef::Custom("gltf:_ID" | "gltf:_ID_COPY") => 2,
                    AttributeSemanticRef::Custom("gltf:_NORMALIZED") => 4,
                    semantic => panic!("unexpected source attribute {semantic:?}"),
                };
                let source = scene.source_origin(attribute.metadata_owner())?.unwrap();
                assert!(
                    matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                    if locator.kind() == SourceObjectKind::Accessor
                        && locator.parent_index().is_none() && locator.index() == accessor)
                );
                assert_eq!(source.resource().index(), 0);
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
            let float_copy = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_FLOAT_COPY"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let integer_copy = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_ID_COPY"),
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
            let color_copy = primitive
                .attribute(AttributeSemanticRef::Color(1), AttributeDomain::Vertex)
                .unwrap();
            let color_data = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_COLOR_DATA"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let texcoords = primitive.texcoords(0, AttributeDomain::Vertex).unwrap();
            let uv_copy = primitive
                .attribute(
                    AttributeSemanticRef::Custom("gltf:_UV_COPY"),
                    AttributeDomain::Vertex,
                )
                .unwrap();
            let Some(AttributeElement::F32(position)) = primitive.positions().unwrap().element(0)
            else {
                panic!("expected F32 positions");
            };
            assert_eq!(position[0].to_bits(), (-0.0_f32).to_bits());
            if let Some(previous) = previous_positions {
                assert_eq!(position.as_ptr(), previous);
            }
            previous_positions = Some(position.as_ptr());
            for vertex in 0..COUNT {
                let bits = FLOAT_BITS[vertex % 3];
                let Some(AttributeElement::F32(value)) = floats.element(vertex) else {
                    panic!("expected F32 custom values");
                };
                assert_eq!(value.len(), 1);
                assert_eq!(value[0].to_bits(), bits);
                let Some(AttributeElement::F32(copy)) = float_copy.element(vertex) else {
                    panic!("expected shared F32 custom values");
                };
                assert_eq!(copy[0].to_bits(), bits);
                assert_eq!(copy.as_ptr(), value.as_ptr());
                assert_eq!(
                    integers.element(vertex),
                    Some(AttributeElement::U32(&INTEGER_VALUES[vertex % 3])),
                );
                let Some(AttributeElement::U32(value)) = integers.element(vertex) else {
                    panic!("expected U32 custom values");
                };
                let Some(AttributeElement::U32(copy)) = integer_copy.element(vertex) else {
                    panic!("expected shared U32 custom values");
                };
                assert_eq!(copy, value);
                assert_eq!(copy.as_ptr(), value.as_ptr());
                assert_eq!(
                    normalized.element(vertex),
                    Some(AttributeElement::F32(&NORMALIZED_VALUES[vertex % 3])),
                );
                assert_eq!(
                    colors.element(vertex),
                    Some(AttributeElement::F32(&COLOR_VALUES[vertex % 3])),
                );
                let Some(AttributeElement::F32(color)) = colors.element(vertex) else {
                    panic!("expected F32 color values");
                };
                let Some(AttributeElement::F32(copy)) = color_copy.element(vertex) else {
                    panic!("expected shared F32 color values");
                };
                assert_eq!(copy, color);
                assert_eq!(copy.as_ptr(), color.as_ptr());
                assert_eq!(
                    color_data.element(vertex),
                    Some(AttributeElement::F32(&COLOR_VALUES[vertex % 3][..3])),
                );
                assert_eq!(
                    texcoords.element(vertex),
                    Some(AttributeElement::F32(&[0.0, 0.0])),
                );
                let Some(AttributeElement::F32(uv)) = texcoords.element(vertex) else {
                    panic!("expected F32 texture coordinates");
                };
                let Some(AttributeElement::F32(copy)) = uv_copy.element(vertex) else {
                    panic!("expected shared F32 custom texture coordinates");
                };
                assert_eq!(copy, uv);
                assert_eq!(copy.as_ptr(), uv.as_ptr());
            }
            ordinal += 1;
        }
    }
    assert_eq!(ordinal, 3);
    Ok(())
}

#[test]
fn direct_attribute_origins_keep_morph_skin_and_animation_domains_distinct()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_core::AttributeSemanticRef;
    use serde_json::json;

    let mut binary = [0.0_f32, 0.0, 1.0]
        .repeat(3)
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    for tuple in [[1.0_f32, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 0.0]] {
        binary.extend(tuple.repeat(3).into_iter().flat_map(f32::to_le_bytes));
    }
    let document = serde_json::to_vec(&json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"mesh": 0, "skin": 0}, {}],
        "meshes": [{"primitives": [{
            "mode": 0,
            "attributes": {"POSITION": 0, "NORMAL": 1, "TANGENT": 2,
                "JOINTS_0": 3, "WEIGHTS_0": 4, "_INTEGER": 5},
            "targets": [{"POSITION": 6}]
        }]}],
        "skins": [{"joints": [1], "skeleton": 1}],
        "animations": [{
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}],
            "samplers": [{"input": 7, "output": 8}]
        }],
        "buffers": [{"uri": "sources.bin", "byteLength": binary.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 48},
            {"buffer": 0, "byteOffset": 84, "byteLength": 48}
        ],
        "accessors": [
            {"componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [0, 0, 0]},
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"componentType": 5121, "count": 3, "type": "VEC4"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"componentType": 5123, "count": 3, "type": "SCALAR"},
            {"componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [0, 0, 0]},
            {"componentType": 5126, "count": 1, "type": "SCALAR", "min": [0], "max": [0]},
            {"componentType": 5126, "count": 1, "type": "VEC3"}
        ]
    }))?;
    let report = import_geometry_sources(&document, &binary)??;
    let (scene, evidence) = report.into_parts();
    drop((evidence, document, binary));
    let mesh = scene.meshes().next().unwrap();
    let primitive = mesh.primitives().next().unwrap();
    assert_eq!(primitive.attributes().len(), 4);
    let position = primitive.positions().unwrap();
    let normal = primitive.normals(AttributeDomain::Vertex).unwrap();
    let tangent = primitive
        .attribute(AttributeSemanticRef::Tangent, AttributeDomain::Vertex)
        .unwrap();
    let integer = primitive
        .attribute(
            AttributeSemanticRef::Custom("gltf:_INTEGER"),
            AttributeDomain::Vertex,
        )
        .unwrap();
    let definition = mesh.morph_target_definitions().next().unwrap();
    let delta = primitive
        .morph_targets()
        .next()
        .unwrap()
        .deltas()
        .next()
        .unwrap();
    let skin = scene.skins().next().unwrap();
    let clip = scene.animation_clips().next().unwrap();
    let channel = clip.channels().next().unwrap();
    for (owner, kind, parent, index) in [
        (
            position.metadata_owner(),
            SourceObjectKind::Accessor,
            None,
            0,
        ),
        (normal.metadata_owner(), SourceObjectKind::Accessor, None, 1),
        (
            tangent.metadata_owner(),
            SourceObjectKind::Accessor,
            None,
            2,
        ),
        (
            integer.metadata_owner(),
            SourceObjectKind::Accessor,
            None,
            5,
        ),
        (mesh.metadata_owner(), SourceObjectKind::Mesh, None, 0),
        (
            primitive.metadata_owner(),
            SourceObjectKind::Primitive,
            Some(0),
            0,
        ),
        (definition.metadata_owner(), SourceObjectKind::Mesh, None, 0),
        (delta.metadata_owner(), SourceObjectKind::Accessor, None, 6),
        (skin.metadata_owner(), SourceObjectKind::Skin, None, 0),
        (clip.metadata_owner(), SourceObjectKind::Animation, None, 0),
        (
            channel.metadata_owner(),
            SourceObjectKind::AnimationChannel,
            Some(0),
            0,
        ),
    ] {
        let source = scene.source_origin(owner)?.unwrap();
        let SourceObjectLocatorRef::Structural(locator) = source.locator() else {
            panic!("glTF origins must retain their structural declaration locator");
        };
        assert_eq!(
            (locator.kind(), locator.parent_index(), locator.index()),
            (kind, parent, index)
        );
        assert_eq!(source.resource().index(), 0);
        assert!(
            scene
                .source_identities()
                .any(|retained| retained.index() == source.index())
        );
    }
    for index in [3, 4, 7, 8] {
        assert!(scene.source_identities().any(|source| {
            matches!(source.locator(), SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::Accessor && locator.index() == index)
        }));
    }
    let material = scene.materials().next().unwrap();
    assert!(scene.source_origin(material.metadata_owner())?.is_none());
    Ok(())
}

#[test]
fn shared_accessors_preserve_direction_roles_and_index_position_domains()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use baozi_import::{FormatFailureDetailValue, ImportCause};
    use serde_json::json;

    for (semantic, tuple, reason) in [
        (
            "NORMAL",
            vec![2.0_f32, 0.0, 0.0],
            "NORMAL must be unit length",
        ),
        (
            "TANGENT",
            vec![1.0, 0.0, 0.0, 0.5],
            "TANGENT W must be -1 or +1",
        ),
        (
            "TANGENT",
            vec![2.0, 0.0, 0.0, 1.0],
            "TANGENT XYZ must be unit length",
        ),
        ("INDICES", vec![], "index 2 contains invalid vertex index 4"),
    ] {
        let indices = semantic == "INDICES";
        let binary = if indices {
            [0_u16, 1, 4]
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        } else {
            tuple
                .repeat(3)
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect()
        };
        let mut document = json!({
            "asset": {"version": "2.0"}, "scene": 0,
            "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [
                {"mode": 0, "attributes": {"POSITION": 0, "_DATA": 1}},
                {"mode": 0, "attributes": {"POSITION": 0, (semantic): 1}},
            ]}],
            "buffers": [{"uri": "sources.bin", "byteLength": binary.len()}],
            "bufferViews": [{"buffer": 0, "byteLength": binary.len()}],
            "accessors": [
                {"componentType": 5126, "count": 3, "type": "VEC3",
                    "min": [0, 0, 0], "max": [0, 0, 0]},
                {"bufferView": 0, "componentType": 5126, "count": 3,
                    "type": if tuple.len() == 3 {"VEC3"} else {"VEC4"}},
            ],
        });
        if indices {
            document["accessors"][0]["count"] = json!(6);
            document["accessors"][1] = json!({
                "bufferView": 0, "componentType": 5123, "count": 3, "type": "SCALAR",
            });
            let smaller_positions = json!({
                "componentType": 5126, "count": 3, "type": "VEC3",
                "min": [0, 0, 0], "max": [0, 0, 0],
            });
            document["accessors"]
                .as_array_mut()
                .unwrap()
                .push(smaller_positions);
            document["meshes"][0]["primitives"] = json!([
                {"mode": 0, "attributes": {"POSITION": 0}, "indices": 1},
                {"mode": 0, "attributes": {"POSITION": 2}, "indices": 1},
            ]);
        }
        let failure = import_geometry_sources(&serde_json::to_vec(&document)?, &binary)?
            .expect_err("a prior binding must not weaken a later role or position domain")
            .into_operation_failure()?;
        let ImportCause::Format(envelope) = failure.cause() else {
            panic!("expected glTF source failure, got {:?}", failure.cause());
        };
        let expected_code = if indices {
            crate::GltfFailureCode::InvalidDocument
        } else {
            crate::GltfFailureCode::InvalidAccessor
        };
        assert_eq!(envelope.code(), expected_code.as_str());
        assert!(envelope.details().iter().any(|detail| {
            detail.key() == "reason"
                && matches!(detail.value(), FormatFailureDetailValue::String(value)
                    if value.as_str().contains(reason))
        }));
        if !indices {
            assert!(envelope.details().iter().any(|detail| {
                detail.key() == "index"
                    && matches!(detail.value(), FormatFailureDetailValue::Unsigned(1))
            }));
        }
    }
    Ok(())
}

#[test]
fn normalized_authoring_rejects_missing_declared_source_ranges()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let missing_source = br#"{"asset":{"version":"2.0"},"fixture":true,"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,3,0],"bufferView":0},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"buffers":[{"byteLength":54}],"bufferViews":[{"buffer":0,"byteOffset":4,"byteLength":36},{"buffer":0,"byteOffset":46,"byteLength":6}]}"#;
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
    let json = br#"{"asset":{"version":"2.0"},"fixture":true,"nodes":[{"name":"same"},{"name":"same"},{"name":"omitted"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}},{"attributes":{"POSITION":0}}]},{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,3,0],"bufferView":0},{"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[3,3,3]},{"componentType":5126,"count":3,"type":"SCALAR"},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],"animations":[{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}},{"sampler":0,"target":{"node":1,"path":"translation"}}],"samplers":[{"input":2,"output":0}]},{"channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}],"samplers":[{"input":2,"output":0}]}],"buffers":[{"byteLength":54}],"bufferViews":[{"buffer":0,"byteOffset":4,"byteLength":36},{"buffer":0,"byteOffset":46,"byteLength":6}]}"#;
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
        matches!(other.scene().source_origin(primitive.positions().unwrap().metadata_owner()),
        Err(baozi_core::SourceOriginLookupError::GenerationMismatch { expected, actual })
            if expected == other.scene().generation() && actual == scene.generation())
    );
    Ok(())
}

#[test]
fn normalized_authoring_accepts_an_owner_without_a_declared_origin()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    for fault in [
        FixtureFault::MissingNodeOrigin,
        FixtureFault::MissingAttributeOrigin,
    ] {
        let missing_attribute = matches!(fault, FixtureFault::MissingAttributeOrigin);
        let report = import_fixture(FIXTURE_PRIMARY, fault)??;
        let scene = report.scene();
        let owner = if missing_attribute {
            scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .positions()
                .unwrap()
                .metadata_owner()
        } else {
            scene
                .nodes()
                .find(|node| node.name() == Some("手工节点"))
                .unwrap()
                .metadata_owner()
        };
        assert!(scene.source_origin(owner)?.is_none());
    }
    Ok(())
}

#[test]
fn normalized_authoring_rejects_an_attribute_origin_only_in_the_retired_profile_route()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    import_fixture(FIXTURE_PRIMARY, FixtureFault::RetiredAttributeOrigin)?
        .expect_err("attribute origins must be authored on the actual attribute declaration")
        .into_operation_failure()?;
    Ok(())
}
