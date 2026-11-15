use super::*;
use crate::canonical_scene::store::construction::node_scene::semantic::profile::NodeSceneProfileTables;
use crate::canonical_scene::store::construction::node_scene::tests::profile_fixture;
use crate::canonical_scene::store::production::SourceOriginAuthoring;
use crate::space_conversion::{SpaceConversion, TargetSpace};

const JSON: &[u8] = br#" { "array": [1e+02, null, {"escaped":"\u0061"}] } "#;

fn source_scene(polygon: bool) -> NodeSceneSuccessParts {
    let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    let normals = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let tangents = [
        1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0,
    ];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &normals,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &tangents,
            Presence::Absent,
        )
        .with_source_origin(SourceIdentityLocalId::new(2))
        .with_tangent_conventions(crate::TangentConventions {
            basis: crate::TangentBasisConvention::Namespaced {
                schema_id: crate::ExtensionSchemaId::new("test:metadata-basis", 2).unwrap(),
            },
            encoding: crate::TangentHandednessEncoding::Namespaced {
                schema_id: crate::ExtensionSchemaId::new("test:metadata-sign", 3).unwrap(),
            },
        }),
    ];
    let indices: &[u32] = if polygon {
        &[0, 1, 2, 3]
    } else {
        &[0, 1, 2, 0, 2, 3]
    };
    let topology = if polygon {
        GeometryTopologyAuthoring::Polygons(&[4])
    } else {
        GeometryTopologyAuthoring::TriangleList
    };
    let primitives = [GeometryPrimitiveAuthoring::new(
        topology,
        Presence::Present(indices),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]);
    let nodes = single_trs_batch();
    let appearance = AppearanceAuthoringBatch::empty();
    let animation = AnimationAuthoringBatch::empty();
    let fixture = profile_fixture(spatial, nodes, appearance, geometry, deformation, animation);
    let format = FormatId::new("org.baozi.source-metadata").unwrap();
    let locators = [
        SourceObjectLocator::indexed(SourceObjectKind::Buffer, 0),
        SourceObjectLocator::indexed(SourceObjectKind::BufferView, 1),
        SourceObjectLocator::indexed(SourceObjectKind::Accessor, 2),
    ];
    let sources = locators.each_ref().map(|locator| {
        SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, locator)
    });
    let key = NamespacedName::new("test:extras").unwrap();
    let mime = ExtensionMediaType::new("application/json").unwrap();
    let value = ExtensionValueRef::Bytes {
        media_type: &mime,
        payload: JSON,
    };
    let metadata = [
        MetadataAuthoringEntry::for_source(SourceIdentityLocalId::new(2), &key, value),
        MetadataAuthoringEntry::new(
            ProfileOwner::Attribute {
                primitive: 0,
                local: 2,
            },
            &key,
            value,
        ),
    ];
    let origins = [SourceOriginAuthoring::new(
        ProfileOwner::Primitive(0),
        SourceIdentityLocalId::new(2),
    )];
    let profile = ProfileAuthoringBatch::new(
        fixture.batch().resources(),
        &sources,
        MetadataAuthoringBatch::new(&metadata),
    )
    .with_source_origins(&origins);
    successful_parts(
        NodeSceneTestTransaction::try_new(
            test_limits(),
            SceneAuthoringBatch::new(
                spatial,
                nodes,
                appearance,
                geometry,
                deformation,
                animation,
                profile,
            ),
            SceneValidationLimits::default(),
        )
        .unwrap()
        .finish_draft()
        .unwrap()
        .complete_for_test()
        .unwrap(),
    )
}

fn assert_source_payload(scene_tables: &SceneTables, expected_entries: usize) {
    let profile = &scene_tables.profile;
    let entries = &profile.state.as_ref().metadata_entries;
    assert_eq!(entries.len(), expected_entries);
    let entry = entries
        .iter()
        .find(|entry| entry.owner == CanonicalMetadataOwner::SourceObject(2))
        .unwrap();
    assert_eq!(
        entry.key.get_str(&profile.metadata.as_ref().text),
        Some("test:extras")
    );
    let StoredMetadataValue::Bytes {
        media_type,
        payload,
    } = entry.value
    else {
        panic!()
    };
    assert_eq!(
        media_type.get_str(&profile.metadata.as_ref().text),
        Some("application/json")
    );
    assert_eq!(payload.get(&profile.metadata.as_ref().bytes), Some(JSON));
    let tables = NodeSceneProfileTables::try_new(profile, &scene_tables.geometry).unwrap();
    assert_eq!(tables.source_at(2).unwrap().index(), 2);
    assert_eq!(
        tables.source_at(2).unwrap().format(),
        "org.baozi.source-metadata"
    );
    assert_eq!(
        tables.resource_at(0).unwrap().identity(),
        "fixtures/node-scene/input"
    );
    assert!(tables.source_at(3).is_err());
    assert!(tables.resource_at(1).is_err());
}

#[test]
fn normal_deletion_keeps_same_index_source_metadata_and_exact_json() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene(false);
    let mut input = ValidatedScene::from_node_scene(scene);
    let source_handle = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .metadata_owner();
    assert_eq!(
        input.as_node_scene().read_geometry().primitives()[0]
            .primary()
            .names(),
        b"test:metadata-basistest:metadata-sign"
    );

    let mut replacement = SceneGeometryReplacement::new(
        input
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id(),
    );
    replacement.normals = Some(VectorValues::F32(&GENERATED_NORMALS));
    replacement.remove_tangents = true;
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let plan = selected_profile_plan(input.as_node_scene(), &edits, &mut mappings);
    let sources_before = scene_tables(&input)
        .profile
        .sources
        .as_ref()
        .sources
        .as_ptr();
    let output = publish_selected_edit(&mut input, &edits);
    let output_geometry = &scene_tables(&input).geometry;
    assert!(output_geometry.names().is_empty());
    assert!(output_geometry.primitives()[0].primary().names().is_empty());
    assert_eq!(output_geometry.attribute_count(), 2);
    assert!(
        output_geometry
            .primitives()
            .iter()
            .flat_map(|primitive| primitive.attributes())
            .all(|attribute| attribute.tangent_conventions.is_none())
    );
    assert_valid_profile(scene_tables(&input), plan);
    assert_source_payload(scene_tables(&input), 1);
    assert_eq!(
        scene_tables(&input)
            .profile
            .sources
            .as_ref()
            .sources
            .as_ptr(),
        sources_before
    );
    let edited = &input;
    assert!(matches!(
        edited.source_origin(source_handle),
        Err(crate::SourceOriginLookupError::GenerationMismatch { .. })
    ));
    let primitive = edited.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(
        edited
            .source_origin(primitive.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        2
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .source_origins
            .len(),
        1
    );
    assert!(
        !scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .iter()
            .any(|entry| entry.owner
                == CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                    primitive: 0,
                    local: 2
                }))
    );
    drop(source_report);
    assert_source_payload(scene_tables(&input), 1);
    drop(output);
}

#[test]
fn triangulation_shares_source_json_and_preserves_direct_declarations() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene(true);
    let mut input = ValidatedScene::from_node_scene(scene);
    let triangles = [[0, 1, 2], [0, 2, 3]];

    let mut replacement = SceneGeometryReplacement::new(
        input
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id(),
    );
    replacement.origins = Some(super::super::super::transaction::SceneTriangleOrigins {
        triangles: &triangles,
        face_offsets: &[0, 2],
    });
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let plan = selected_profile_plan(input.as_node_scene(), &edits, &mut mappings);
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let output = publish_selected_edit(&mut input, &edits);
    assert_eq!(
        scene_tables(&input).geometry.primitives()[0].corner_count,
        6
    );
    assert_valid_profile(scene_tables(&input), plan);
    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    drop(source_report);
    assert_source_payload(scene_tables(&input), 2);
    let primitive = input.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(
        input
            .source_origin(primitive.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        2
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .source_origins
            .len(),
        1
    );
    let tangent = primitive
        .attribute(
            crate::AttributeSemanticRef::Tangent,
            AttributeDomain::Vertex,
        )
        .unwrap();
    assert_eq!(
        input
            .source_origin(tangent.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        2
    );
    drop(output);
}

#[test]
fn space_conversion_shares_exact_source_json_and_keeps_source_rows_independent_of_entities() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene(false);
    let mut input = ValidatedScene::from_node_scene(scene);
    let target = TargetSpace::try_new(
        crate::Handedness::Right,
        crate::Axis::PositiveY,
        crate::Axis::NegativeZ,
        0.5,
        crate::FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    let conversion = SpaceConversion::try_new(&SceneSpace::STANDARD_TARGET, target, None).unwrap();
    let plan = space_profile_facts(input.as_node_scene(), conversion);
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let output = publish_space_edit(&mut input, target, None);
    assert_valid_profile(scene_tables(&input), plan);
    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    drop(source_report);
    assert_source_payload(scene_tables(&input), 2);
    let primitive = input.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(
        input
            .source_origin(primitive.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        2
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .source_origins
            .len(),
        1
    );
    let tangent = primitive
        .attribute(
            crate::AttributeSemanticRef::Tangent,
            AttributeDomain::Vertex,
        )
        .unwrap();
    assert_eq!(
        input
            .source_origin(tangent.metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        2
    );
    drop(output);
}
