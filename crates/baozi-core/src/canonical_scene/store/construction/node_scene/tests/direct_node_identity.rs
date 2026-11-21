use crate::AnimationCurveKind;

use super::{successful_parts, test_limits};
use crate::canonical_scene::store::construction::node_scene::NodeSceneTestTransaction;
use crate::canonical_scene::store::production::*;
use crate::provenance::{ResourceIdentity, SourceObjectLocator};
use crate::{
    AnimationExtrapolation, AnimationInterpolation, AnimationTarget, AnimationTimeDomain,
    AttributeDomain, AttributeSemantic, AuthoredTransform, FormatId, Mat4, MaterialAssignment,
    NamespacedName, SceneSpace, SceneValidationLimits, SkinMatrixSpaces, SourceObjectKind,
    SpatialQueryLimits, ValidatedScene,
};

#[test]
fn non_topological_node_identities_reach_every_fresh_domain_and_world_query() {
    let roots = [NodeLocalId::new(2), NodeLocalId::new(1)];
    let parents = [
        Some((2, 0)),
        None,
        None,
        Some((0, 0)),
        Some((2, 1)),
        Some((1, 0)),
    ];
    let names = [
        "child",
        "second-root",
        "first-root",
        "grandchild",
        "sibling",
        "other-child",
    ];
    let nodes: [_; 6] = std::array::from_fn(|local| {
        NodeAuthoringNode::new(
            parents[local].map_or(Presence::Absent, |(parent, ordinal)| {
                Presence::Present(NodeParent::new(NodeLocalId::new(parent), ordinal))
            }),
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(names[local])
    });
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[0., 0., 0., 1., 0., 0., 0., 1., 0.],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let joints = [NodeLocalId::new(3)];
    let inverse_binds = [Mat4::IDENTITY];
    let skins = [SkinAuthoring::new(
        Presence::Absent,
        &joints,
        &inverse_binds,
        Presence::Present(NodeLocalId::new(2)),
        SkinMatrixSpaces::canonical(),
    )];
    let clips = [AnimationClipAuthoring::new(
        0,
        0.,
        AnimationTimeDomain::Seconds,
        AuthoringRange::new(0, 1),
    )];
    let channels = [AnimationChannelAuthoring::new(
        0,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(3)),
        0,
        AnimationExtrapolation::Constant,
        AnimationExtrapolation::Constant,
    )];
    let curves = [AnimationCurveAuthoring::new(
        0,
        AnimationCurveKind::Translation,
        AnimationInterpolation::Linear,
        &[0., 0., 0.],
        Presence::Absent,
        Presence::Absent,
    )];
    let time_tracks: [&[f64]; 1] = [&[0.]];
    let resource = ResourceIdentity::new("fixtures/direct-nodes").unwrap();
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let format = FormatId::new("org.baozi.fixture").unwrap();
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Node, 4);
    let sources = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &format,
        &locator,
    )];
    let origins = [SourceOriginAuthoring::new(
        ProfileOwner::Node(NodeLocalId::new(4)),
        SourceIdentityLocalId::new(0),
    )];
    let key = NamespacedName::new("test:local-node").unwrap();
    let metadata = [MetadataAuthoringEntry::new(
        ProfileOwner::Node(NodeLocalId::new(4)),
        &key,
        crate::extension::ExtensionValueRef::U64(4),
    )];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
        DeformationAuthoringBatch::new(&skins, &[], &[], &[], &[]),
        AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&metadata))
            .with_source_origins(&origins),
    );
    let parts = successful_parts(
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .unwrap()
            .finish_draft()
            .unwrap()
            .complete_for_test()
            .unwrap(),
    );
    let scene = ValidatedScene::from_node_scene(parts.scene);
    let actual: Vec<_> = scene.nodes().collect();
    assert_eq!(
        actual
            .iter()
            .map(|node| node.id().index())
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    assert_eq!(
        actual
            .iter()
            .map(|node| node.name().unwrap())
            .collect::<Vec<_>>(),
        names
    );
    assert_eq!(
        scene
            .roots()
            .map(|node| node.id().index())
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(
        actual[2]
            .children()
            .map(|node| node.id().index())
            .collect::<Vec<_>>(),
        [0, 4]
    );
    assert_eq!(actual[0].children().next().unwrap().id(), actual[3].id());
    assert_eq!(actual[1].children().next().unwrap().id(), actual[5].id());
    assert_eq!(
        scene.mesh_instances().next().unwrap().node().id(),
        actual[0].id()
    );
    let skin = scene.skins().next().unwrap();
    assert_eq!(skin.skeleton_root().unwrap().id(), actual[2].id());
    assert_eq!(skin.joints().next().unwrap(), actual[3].id());
    assert_eq!(
        scene
            .animation_clips()
            .next()
            .unwrap()
            .channel(0)
            .unwrap()
            .target(),
        AnimationTarget::NodeTranslation(actual[3].id())
    );
    assert_eq!(
        scene
            .source_origin(actual[4].metadata_owner())
            .unwrap()
            .unwrap()
            .index(),
        0
    );
    let entry = scene.metadata_entries().next().unwrap();
    assert_eq!(
        entry.owner(),
        crate::MetadataOwnerRef::Entity(actual[4].metadata_owner())
    );
    assert_eq!(entry.value(), crate::MetadataValueRef::U64(4));
    let generation = scene.generation();
    let worlds = scene
        .base_pose_world_transforms(
            SpatialQueryLimits::new(12, 6 * (128 + std::mem::size_of::<usize>() as u64)),
            None,
        )
        .unwrap();
    for node in actual {
        assert_eq!(
            worlds.node_transform(node.id()).unwrap(),
            [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.]
            ]
        );
    }
    assert_eq!(scene.generation(), generation);
}
