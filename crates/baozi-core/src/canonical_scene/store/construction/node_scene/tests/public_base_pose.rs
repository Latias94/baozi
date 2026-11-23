use crate::AnimationCurveKind;

use std::mem::size_of;
use std::sync::atomic::AtomicU64;

use baozi_operation::CancellationToken;

use super::gltf_capability::build_gltf_capability_scene_for_probe;
use super::{
    SINGLE_TRS_NODES, SINGLE_TRS_ROOTS, parent, profile_fixture, successful_parts, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::NodeSceneTestTransaction;
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationCurveAuthoring, AnimationTargetAuthoring, AppearanceAuthoringBatch, AuthoringRange,
    DeformationAuthoringBatch, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, LogicalMeshLocalId, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphDeltaAuthoring, MorphDeltaPayloadAuthoring,
    MorphTargetDefinitionAuthoring, MorphTargetIdentity, NodeAuthoringBatch, NodeAuthoringNode,
    NodeLocalId, Presence, PrimitiveDeformationAuthoring, PrimitiveMorphTargetAuthoring,
    SceneAuthoringBatch, SpatialAuthoringBatch,
};
use crate::{
    Aabb, AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain, AttributeDomain,
    AttributeSemantic, AuthoredTransform, Mat4, MorphDeltaSemantic, NodeId, NumericConversionError,
    Quat, SceneEntityKind, SceneLookupError, SceneSnapshotLimits, SceneSpace,
    SceneValidationLimits, SpatialQueryError, SpatialQueryLimit, SpatialQueryLimits,
    ValidatedScene, Vec3,
};

const UNLIMITED: SpatialQueryLimits = SpatialQueryLimits::new(u64::MAX, u64::MAX);
const PLACEMENT_WORLD_ROW_BYTES: u64 = size_of::<([[f64; 4]; 4], [u32; 3])>() as u64;

fn publish_scene(
    nodes: NodeAuthoringBatch<'_>,
    geometry: GeometryAuthoringBatch<'_, '_>,
    deformation: DeformationAuthoringBatch<'_>,
    animation: AnimationAuthoringBatch<'_>,
) -> ValidatedScene {
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let appearance = AppearanceAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        nodes,
        appearance,
        &geometry,
        deformation,
        animation,
    );
    let parts = successful_parts(
        NodeSceneTestTransaction::try_new(
            test_limits(),
            SceneAuthoringBatch::new(
                spatial,
                nodes,
                appearance,
                geometry,
                deformation,
                animation,
                profile.batch(),
            ),
            SceneValidationLimits::default(),
        )
        .expect("base-pose fixture admission")
        .finish_draft()
        .expect("base-pose fixture activation")
        .complete_for_test()
        .expect("base-pose fixture publication"),
    );
    ValidatedScene::from_node_scene(parts.scene)
}

fn publish_static_scene(
    nodes: NodeAuthoringBatch<'_>,
    geometry: GeometryAuthoringBatch<'_, '_>,
) -> ValidatedScene {
    let meshes = vec![
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]);
        geometry.logical_meshes().len()
    ];
    let primitives = vec![
        PrimitiveDeformationAuthoring::new(Presence::Absent, &[]);
        geometry.primitives().len()
    ];
    let instances = vec![
        MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent);
        geometry.mesh_instances().len()
    ];
    publish_scene(
        nodes,
        geometry,
        DeformationAuthoringBatch::new(&[], &[], &meshes, &primitives, &instances),
        AnimationAuthoringBatch::empty(),
    )
}

fn snapshot_digest(scene: &ValidatedScene) -> [u8; 32] {
    // The digest traverses every payload even with no preview, using the same work bound
    // as the complete glTF capability fixture's existing snapshot checks.
    scene
        .capture_snapshot(SceneSnapshotLimits::try_new(0, 0, 1_000_000).unwrap())
        .unwrap()
        .digest()
}

// Canonical attribute order puts Position first. Normal and Texcoord remain unvisited by the
// bounds query, so the work budget distinguishes lookup from scanning the complete range.
fn shared_triangle_scene() -> ValidatedScene {
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Vertex,
            2,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            Presence::Absent,
        ),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 3),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
    ];
    publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    )
}

fn placement_scene(owners: &[u32]) -> ValidatedScene {
    let roots = [NodeLocalId::new(10), NodeLocalId::new(11)];
    let nodes: [_; 21] = std::array::from_fn(|index| {
        let index = index as u32;
        let parent = match index {
            0..=1 => parent(2, index),
            2..=9 => parent(index + 1, 0),
            10 | 11 => Presence::Absent,
            _ => parent(index - 1, 0),
        };
        let mut matrix = Mat4::IDENTITY;
        matrix.cols[0][3] = -0.0;
        match index {
            0 => matrix.cols[3][0] = -4.0,
            1 => matrix.cols[3][0] = 2.0,
            2 => matrix.cols[3][0] = 2.0_f32.powi(-30),
            10 => {
                matrix.cols[0][0] = 2.0;
                matrix.cols[3][0] = 10.0;
            }
            11..=19 => matrix.cols[0][0] = 2.0_f32.powi(120),
            _ => {}
        }
        NodeAuthoringNode::new(
            parent,
            AuthoredTransform::try_matrix(matrix).unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
    });
    publish_point_placements(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        owners,
    )
}

fn publish_point_placements(nodes: NodeAuthoringBatch<'_>, owners: &[u32]) -> ValidatedScene {
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[0.0; 3],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances: Vec<_> = owners
        .iter()
        .map(|&owner| {
            GeometryMeshInstanceAuthoring::new(NodeLocalId::new(owner), LogicalMeshLocalId::new(0))
        })
        .collect();
    publish_static_scene(
        nodes,
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    )
}

#[test]
fn base_pose_placements_share_ancestor_work_capacity_and_matrix_bits() {
    let ancestors = 9;
    let bytes = ancestors * PLACEMENT_WORLD_ROW_BYTES;
    let cases = [
        (&[1, 0][..], 2, 0),
        (&[11, 1, 0, 1][..], 2, 1),
        (&[1, 0, 1, 0, 1, 0][..], 2, 0),
        (&[2, 1, 0, 2][..], 2, 0),
    ];
    for (owners, leaf_evaluations, bytes_prefix) in cases {
        let scene = placement_scene(owners);
        let work = owners.len() as u64 + ancestors + leaf_evaluations;
        let mut expected = scene.mesh_instances().zip(owners);
        scene
            .visit_base_pose_placements(
                SpatialQueryLimits::new(work, bytes),
                None,
                |instance, world| {
                    let (published, &owner) = expected.next().unwrap();
                    assert_eq!(instance.id(), published.id());
                    assert_eq!(instance.node().id().index(), owner);
                    let reference = published
                        .node()
                        .base_pose_world_transform(SpatialQueryLimits::new(10, 256), None)
                        .unwrap();
                    assert_eq!(
                        world.map(|column| column.map(f64::to_bits)),
                        reference.map(|column| column.map(f64::to_bits)),
                    );
                },
            )
            .unwrap();
        assert!(expected.next().is_none());

        for (limits, limit, actual, maximum, prefix_len) in [
            (
                SpatialQueryLimits::new(work - 1, bytes),
                SpatialQueryLimit::Work,
                work,
                work - 1,
                owners.len() - 1,
            ),
            (
                SpatialQueryLimits::new(work, bytes - 1),
                SpatialQueryLimit::Bytes,
                bytes,
                bytes - 1,
                bytes_prefix,
            ),
        ] {
            let mut seen = 0;
            assert_eq!(
                scene.visit_base_pose_placements(limits, None, |instance, _| {
                    assert_eq!(instance.node().id().index(), owners[seen]);
                    seen += 1;
                }),
                Err(SpatialQueryError::LimitExceeded {
                    limit,
                    actual,
                    maximum,
                })
            );
            assert_eq!(seen, prefix_len);
        }
    }
}

#[test]
fn base_pose_placements_keep_one_parent_row_for_wide_and_repeated_leaves() {
    const LEAF_COUNT: u32 = 4096;
    let roots = [NodeLocalId::new(LEAF_COUNT)];
    let nodes: Vec<_> = (0..=LEAF_COUNT)
        .map(|index| {
            let mut matrix = Mat4::IDENTITY;
            let parent = if index == LEAF_COUNT {
                matrix.cols[3][0] = 1.0;
                Presence::Absent
            } else {
                matrix.cols[3][0] = 2.0_f32.powi(-30);
                matrix.cols[3][1] = index as f32;
                parent(LEAF_COUNT, index)
            };
            NodeAuthoringNode::new(
                parent,
                AuthoredTransform::try_matrix(matrix).unwrap(),
                Presence::Absent,
                Presence::Absent,
            )
        })
        .collect();
    let owners: Vec<_> = (0..LEAF_COUNT).rev().chain([0, 0]).collect();
    let scene = publish_point_placements(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        &owners,
    );
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let work = owners.len() as u64 + u64::from(LEAF_COUNT) + 1;
    let mut expected = scene.mesh_instances().zip(owners);
    scene
        .visit_base_pose_placements(
            SpatialQueryLimits::new(work, PLACEMENT_WORLD_ROW_BYTES),
            None,
            |instance, world| {
                let (published, owner) = expected.next().unwrap();
                assert_eq!(instance.id(), published.id());
                assert_eq!(instance.node().id().index(), owner);
                let reference = table.node_transform(published.node().id()).unwrap();
                assert_eq!(
                    world.map(|column| column.map(f64::to_bits)),
                    reference.map(|column| column.map(f64::to_bits)),
                );
            },
        )
        .unwrap();
    assert!(expected.next().is_none());
}

#[test]
fn base_pose_placements_with_one_child_use_the_single_node_path_limits() {
    let scene = placement_scene(&[1]);
    let bytes = 9 * size_of::<crate::NodeRef<'_>>() as u64;
    let mut seen = 0;
    scene
        .visit_base_pose_placements(SpatialQueryLimits::new(10, bytes), None, |_, world| {
            assert_eq!(world[3][0], 14.0 + 2.0_f64.powi(-29));
            seen += 1;
        })
        .unwrap();
    assert_eq!(seen, 1);
    assert_eq!(
        scene.visit_base_pose_placements(
            SpatialQueryLimits::new(10, bytes - 1),
            None,
            |_, _| panic!("path capacity denied"),
        ),
        Err(SpatialQueryError::LimitExceeded {
            limit: SpatialQueryLimit::Bytes,
            actual: bytes,
            maximum: bytes - 1,
        })
    );
}

#[test]
fn base_pose_placements_report_overflow_at_the_requested_ancestor() {
    let scene = placement_scene(&[1, 20]);
    let overflow = Err(SpatialQueryError::TransformNumeric {
        node: scene.nodes().nth(19).unwrap().id(),
        source: NumericConversionError::NonFiniteOutput,
    });
    let mut seen = 0;
    assert_eq!(
        scene.visit_base_pose_placements(SpatialQueryLimits::new(22, 4096), None, |instance, _| {
            assert_eq!(instance.node().id().index(), 1);
            seen += 1;
        },),
        overflow,
    );
    assert_eq!(seen, 1);
    assert_eq!(
        scene
            .base_pose_world_transforms(SpatialQueryLimits::new(42, 4096), None)
            .map(|_| ()),
        overflow,
    );
}

#[test]
fn base_pose_placements_with_only_roots_or_no_instances_use_no_heap() {
    for owners in [&[][..], &[10][..], &[11, 10, 10][..]] {
        let scene = placement_scene(owners);
        let allocations = allocation_counter::measure(|| {
            let mut seen = 0;
            scene
                .visit_base_pose_placements(
                    SpatialQueryLimits::new(owners.len() as u64, 0),
                    None,
                    |instance, world| {
                        assert_eq!(instance.node().id().index(), owners[seen]);
                        assert_eq!(world[0][3].to_bits(), (-0.0_f64).to_bits());
                        seen += 1;
                    },
                )
                .unwrap();
            assert_eq!(seen, owners.len());
        });
        assert_eq!(allocations.count_total, 0);
    }
}

#[test]
fn base_pose_placements_check_cancellation_at_entry_between_visits_and_on_return() {
    let owners = [1, 1, 0];
    let scene = placement_scene(&owners);
    for cancel_after in 0..=owners.len() {
        let cancellation = CancellationToken::new();
        if cancel_after == 0 {
            cancellation.cancel();
        }
        let limits = if cancel_after == 0 {
            SpatialQueryLimits::new(0, 0)
        } else {
            SpatialQueryLimits::new(14, 9 * PLACEMENT_WORLD_ROW_BYTES)
        };
        let mut seen = 0;
        let allocations = allocation_counter::measure(|| {
            assert_eq!(
                scene.visit_base_pose_placements(limits, Some(&cancellation), |instance, _| {
                    assert_eq!(instance.node().id().index(), owners[seen]);
                    seen += 1;
                    if seen == cancel_after {
                        cancellation.cancel();
                    }
                }),
                Err(SpatialQueryError::Cancelled),
            );
        });
        assert_eq!(seen, cancel_after);
        assert_eq!(allocations.count_current, 0);
        if cancel_after == 0 {
            assert_eq!(allocations.count_total, 0);
        }
    }
}

#[test]
fn precision_contract_public_world_transforms_retain_f64_residual() {
    let roots = [NodeLocalId::new(1)];
    let translations = [2.0_f32.powi(-30), 1.0];
    let nodes: [_; 2] = std::array::from_fn(|index| {
        NodeAuthoringNode::new(
            if index == 1 {
                Presence::Absent
            } else {
                parent(1, 0)
            },
            AuthoredTransform::try_trs(
                Vec3::new(translations[index], 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::new(1.0, 1.0, 1.0),
            )
            .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(if index == 1 { "root" } else { "child" })
    });
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        GeometryAuthoringBatch::empty(),
    );
    let before = snapshot_digest(&scene);
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let root = scene.roots().next().unwrap();
    let child = scene
        .nodes()
        .find(|node| node.name() == Some("child"))
        .unwrap();

    assert_eq!(root.id().index(), 1);
    assert_eq!(child.id().index(), 0);
    assert_eq!(root.children().next().unwrap().id(), child.id());
    assert!(root.parent().is_none());
    assert_eq!(child.parent().unwrap().id(), root.id());
    let expected = table.node_transform(child.id()).unwrap();
    assert_eq!(expected[3][0], 1.0 + 2.0_f64.powi(-30));
    let bytes = size_of::<crate::NodeRef<'_>>() as u64;
    assert_eq!(
        child.base_pose_world_transform(SpatialQueryLimits::new(2, bytes), None),
        Ok(expected)
    );
    assert_eq!(
        child.base_pose_world_transform(SpatialQueryLimits::new(1, 0), None),
        Err(SpatialQueryError::LimitExceeded {
            limit: SpatialQueryLimit::Work,
            actual: 2,
            maximum: 1,
        })
    );
    assert_eq!(
        child.base_pose_world_transform(SpatialQueryLimits::new(2, bytes - 1), None),
        Err(SpatialQueryError::LimitExceeded {
            limit: SpatialQueryLimit::Bytes,
            actual: bytes,
            maximum: bytes - 1,
        })
    );
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(
        child.base_pose_world_transform(SpatialQueryLimits::new(0, 0), Some(&token)),
        Err(SpatialQueryError::Cancelled)
    );
    let root_world = table.node_transform(root.id()).unwrap();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            root.base_pose_world_transform(SpatialQueryLimits::new(1, 0), None),
            Ok(root_world),
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(snapshot_digest(&scene), before);
    drop(scene);
}

#[test]
fn precision_contract_public_bounds_retain_f64_derived_values() {
    for (translation, scale, position, expected) in [
        (1.0, 1.0, 2.0_f32.powi(-30), 1.0 + 2.0_f64.powi(-30)),
        (0.0, f32::MAX, 2.0, f64::from(f32::MAX) * 2.0),
        (
            0.0,
            0.5,
            f32::from_bits(1),
            f64::from(f32::from_bits(1)) * 0.5,
        ),
    ] {
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_trs(
                Vec3::new(translation, 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::new(scale, 1.0, 1.0),
            )
            .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )];
        let positions = [position, 0.0, 0.0];
        let mut attributes = [GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        )];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        let instances = [GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(0),
            LogicalMeshLocalId::new(0),
        )];
        let scene = publish_static_scene(
            NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
        );
        let before = snapshot_digest(&scene);
        let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
        let instance = scene.mesh_instances().next().unwrap();
        let bounds = table
            .instance_bounds(instance, UNLIMITED, None)
            .unwrap()
            .unwrap();

        assert_eq!(bounds.min[0], expected);
        assert_eq!(bounds.max[0], expected);
        assert_eq!(
            table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
            Some(bounds)
        );
        assert_eq!(snapshot_digest(&scene), before);
        drop(scene);
    }
}

#[test]
fn public_bounds_retain_affine_point_residuals_after_translation_cancels() {
    let h = 2.0_f32.powi(54);
    let delta = h.recip();
    let matrix = Mat4 {
        cols: [
            [h, h, 0.0, 0.0],
            [h, -h, 0.0, 0.0],
            [0.0, 0.0, h, 0.0],
            [-h, -h, 0.0, 1.0],
        ],
    };
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::try_matrix(matrix).unwrap(),
        Presence::Absent,
        Presence::Absent,
    )];
    let positions = [1.0, 0.0, 0.0, 1.0, delta, 0.0, 1.0, 0.0, delta];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let table = scene
        .base_pose_world_transforms(SpatialQueryLimits::new(1, 0), None)
        .unwrap();
    let instance = scene.mesh_instances().next().unwrap();
    let limits = SpatialQueryLimits::new(5, 0);
    let expected = Some(Aabb {
        min: [0.0, -1.0, 0.0],
        max: [1.0, 0.0, 1.0],
    });
    assert_eq!(
        table.instance_bounds(instance, limits, None).unwrap(),
        expected
    );
    assert_eq!(table.scene_bounds(&scene, limits, None).unwrap(), expected);
}

#[test]
fn world_transforms_follow_authored_hierarchy_and_bound_each_shared_placement() {
    let translation = |x, y, z| {
        AuthoredTransform::try_trs(Vec3::new(x, y, z), Quat::IDENTITY, Vec3::new(1.0, 1.0, 1.0))
            .unwrap()
    };
    // Public indices retain producer order, including middle before its root. Root and child
    // order remain explicit and independent of node enumeration and placement owners.
    let roots = [NodeLocalId::new(2), NodeLocalId::new(1)];
    let nodes = [
        NodeAuthoringNode::new(
            parent(2, 0),
            translation(1.0, 2.0, -4.0),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("middle"),
        NodeAuthoringNode::new(
            Presence::Absent,
            translation(-10.0, 0.0, 0.0),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("other-root"),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_matrix(Mat4 {
                cols: [
                    [0.0, -2.0, 0.0, 0.0],
                    [-3.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.5, 0.0],
                    [10.0, -2.0, 3.0, 1.0],
                ],
            })
            .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("root"),
        NodeAuthoringNode::new(
            parent(0, 0),
            translation(-1.0, 0.0, 2.0),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("leaf"),
        NodeAuthoringNode::new(
            parent(2, 1),
            translation(2.0, -1.0, 8.0),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("sibling"),
        NodeAuthoringNode::new(
            parent(1, 0),
            translation(4.0, 5.0, 6.0),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("other-leaf"),
    ];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 4.0],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(3), LogicalMeshLocalId::new(0)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(0)),
    ];
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let before = snapshot_digest(&scene);
    let generation = scene.generation();
    let named_node = |name: &str| {
        scene
            .nodes()
            .find(|node| node.name() == Some(name))
            .unwrap()
    };

    assert_eq!(scene.node_count(), 6);
    for (index, (node, name)) in scene
        .nodes()
        .zip([
            "middle",
            "other-root",
            "root",
            "leaf",
            "sibling",
            "other-leaf",
        ])
        .enumerate()
    {
        assert_eq!(node.id().index() as usize, index);
        assert_eq!(node.name(), Some(name));
    }
    assert_eq!(
        scene
            .roots()
            .map(|node| node.name().unwrap())
            .collect::<Vec<_>>(),
        ["root", "other-root"]
    );
    for (name, children) in [
        ("root", &["middle", "sibling"][..]),
        ("middle", &["leaf"][..]),
        ("other-root", &["other-leaf"][..]),
        ("leaf", &[][..]),
        ("sibling", &[][..]),
        ("other-leaf", &[][..]),
    ] {
        assert_eq!(
            named_node(name)
                .children()
                .map(|node| node.name().unwrap())
                .collect::<Vec<_>>(),
            children
        );
    }

    let query_bytes = 6 * (size_of::<[[f64; 4]; 4]>() + size_of::<usize>()) as u64;
    for maximum in [0, 6, 11] {
        let allocations = allocation_counter::measure(|| {
            assert_eq!(
                scene
                    .base_pose_world_transforms(SpatialQueryLimits::new(maximum, query_bytes), None)
                    .unwrap_err(),
                SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Work,
                    actual: 12,
                    maximum,
                }
            );
        });
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
    }
    let table = scene
        .base_pose_world_transforms(SpatialQueryLimits::new(12, query_bytes), None)
        .unwrap();
    assert_eq!(table.generation(), scene.generation());
    assert_eq!(table.node_count(), 6);
    // Expected matrices are explicit numeric oracles, independent of the query's composition
    // and traversal. Resolve each name to its published ID so misplaced appends cannot pass.
    for (name, translation) in [
        ("root", [10.0, -2.0, 3.0, 1.0]),
        ("middle", [4.0, -4.0, 1.0, 1.0]),
        ("leaf", [4.0, -2.0, 2.0, 1.0]),
        ("sibling", [13.0, -6.0, 7.0, 1.0]),
    ] {
        let node = named_node(name);
        assert_eq!(
            table.node_transform(node.id()).unwrap(),
            [
                [0.0, -2.0, 0.0, 0.0],
                [-3.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 0.5, 0.0],
                translation,
            ]
        );
    }
    for (name, translation) in [
        ("other-root", [-10.0, 0.0, 0.0, 1.0]),
        ("other-leaf", [-6.0, 5.0, 6.0, 1.0]),
    ] {
        let node = named_node(name);
        assert_eq!(
            table.node_transform(node.id()).unwrap(),
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                translation,
            ]
        );
    }
    let leaf = scene.mesh_instances().next().unwrap();
    let other = scene.mesh_instances().nth(1).unwrap();
    assert_eq!(leaf.node().name(), Some("leaf"));
    assert_eq!(other.node().name(), Some("other-root"));
    assert_eq!(leaf.node().id().index(), 3);
    assert_eq!(other.node().id().index(), 1);
    assert_eq!(leaf.mesh().id(), other.mesh().id());
    assert_eq!(
        table.instance_bounds(leaf, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [1.0, -6.0, 2.0],
            max: [4.0, -2.0, 4.0],
        })
    );
    assert_eq!(
        table.instance_bounds(other, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [-10.0, 0.0, 0.0],
            max: [-8.0, 1.0, 4.0],
        })
    );
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [-10.0, -6.0, 0.0],
            max: [4.0, 1.0, 4.0],
        })
    );
    assert_eq!(scene.generation(), generation);
    assert_eq!(snapshot_digest(&scene), before);

    drop(scene);
}

#[test]
fn authored_trs_supports_rotation_negative_and_zero_scale_without_sampling_animation() {
    let transform = AuthoredTransform::try_trs(
        Vec3::new(5.0, 6.0, 7.0),
        Quat::from_xyzw(0.5, 0.5, 0.5, 0.5),
        Vec3::new(-2.0, 3.0, 0.0),
    )
    .unwrap();
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        transform,
        Presence::Absent,
        Presence::Absent,
    )];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[1.0, 2.0, 9.0, -1.0, -2.0, -9.0],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let overrides = [MeshInstanceDeformationAuthoring::new(
        Presence::Absent,
        Presence::Absent,
    )];
    let channels = [AnimationChannelAuthoring::new(
        0,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
        0,
        AnimationExtrapolation::Constant,
        AnimationExtrapolation::Constant,
    )];
    let curves = [AnimationCurveAuthoring::new(
        0,
        AnimationCurveKind::Translation,
        AnimationInterpolation::Linear,
        &[100.0, 200.0, 300.0, 400.0, 500.0, 600.0],
        Presence::Absent,
        Presence::Absent,
    )];
    let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
    let clips = [AnimationClipAuthoring::new(
        0,
        1.0,
        AnimationTimeDomain::Seconds,
        AuthoringRange::new(0, 1),
    )];
    let scene = publish_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
        DeformationAuthoringBatch::new(&[], &[], &morphs, &deformations, &overrides),
        AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
    );
    let before = snapshot_digest(&scene);
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let node = scene.nodes().next().unwrap();
    assert_eq!(scene.animation_clip_count(), 1);
    assert_eq!(node.authored_transform(), transform);
    assert_eq!(
        table.node_transform(node.id()).unwrap(),
        [
            [0.0, -2.0, 0.0, 0.0],
            [0.0, 0.0, 3.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [5.0, 6.0, 7.0, 1.0],
        ]
    );
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [5.0, 4.0, 1.0],
            max: [5.0, 8.0, 13.0],
        })
    );
    assert_eq!(snapshot_digest(&scene), before);
    drop(scene);
}

#[test]
fn shear_bounds_transform_actual_vertices_without_introducing_local_box_corners() {
    let shear = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::try_matrix(shear).unwrap(),
        Presence::Absent,
        Presence::Absent,
    )];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
        Presence::Absent,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let node = scene.nodes().next().unwrap();
    assert_eq!(
        table.node_transform(node.id()).unwrap(),
        shear.cols.map(|column| column.map(f64::from))
    );
    assert_eq!(node.authored_transform().authored_matrix(), Some(shear));
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [0.0; 3],
            max: [1.0, 1.0, 0.0],
        })
    );
    drop(scene);
}

#[test]
fn sparse_positions_match_dense_vertices_and_ignore_defaults_without_omissions() {
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::try_trs(
            Vec3::new(1.0, 2.0, -1.0),
            Quat::IDENTITY,
            Vec3::new(2.0, -1.0, 0.5),
        )
        .unwrap(),
        Presence::Absent,
        Presence::Absent,
    )];
    let sparse_values = [-2.0, 4.0, 0.0, 3.0, 2.0, -5.0];
    let mut attributes = [
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            4,
            &[1, 3],
            &sparse_values,
            &[10.0, -1.0, 2.0],
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[
                10.0, -1.0, 2.0, -2.0, 4.0, 0.0, 10.0, -1.0, 2.0, 3.0, 2.0, -5.0,
            ],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            2,
            &[0, 1],
            &sparse_values,
            &[f32::MAX; 3],
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            2,
            &[],
            &[],
            &[10.0, -1.0, 2.0],
        ),
        GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            0,
            &[],
            &[],
            &[f32::MAX; 3],
        ),
    ];
    let primitives: [_; 5] = std::array::from_fn(|index| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(index as u32, 1),
        )
    });
    let meshes: [_; 5] = std::array::from_fn(|index| {
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(index as u32, 1))
    });
    let instances: [_; 5] = std::array::from_fn(|index| {
        GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(0),
            LogicalMeshLocalId::new(index as u32),
        )
    });
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let dense_and_sparse = Some(Aabb {
        min: [-3.0, -2.0, -3.5],
        max: [21.0, 3.0, 0.0],
    });
    let expected = [
        dense_and_sparse,
        dense_and_sparse,
        Some(Aabb {
            min: [-3.0, -2.0, -3.5],
            max: [7.0, 0.0, -1.0],
        }),
        Some(Aabb {
            min: [21.0, 3.0, 0.0],
            max: [21.0, 3.0, 0.0],
        }),
        None,
    ];
    for (instance, expected) in scene.mesh_instances().zip(expected) {
        assert_eq!(
            table.instance_bounds(instance, UNLIMITED, None).unwrap(),
            expected
        );
    }
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        dense_and_sparse
    );
    drop(scene);
}

#[test]
fn precision_contract_public_f64_dense_and_sparse_bounds_preserve_logical_values() {
    let first = [16_777_216.0, -1.0e-100, f64::from_bits(1)];
    let second = [
        f64::from_bits(first[0].to_bits() + 1),
        1.0e-100,
        -f64::from_bits(1),
    ];
    let values = [
        first[0], first[1], first[2], second[0], second[1], second[2],
    ];
    let dense = [
        first[0], first[1], first[2], second[0], second[1], second[2], first[0], first[1], first[2],
    ];
    let mut attributes = [
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &dense,
        ),
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            &[1],
            &second,
            &first,
        ),
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            2,
            &[0, 1],
            &values,
            &[f64::MAX; 3],
        ),
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            2,
            &[],
            &[],
            &first,
        ),
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            0,
            &[],
            &[],
            &[f64::MAX; 3],
        ),
    ];
    let primitives: [_; 5] = std::array::from_fn(|index| {
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(index as u32, 1),
        )
    });
    let meshes: [_; 5] = std::array::from_fn(|index| {
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(index as u32, 1))
    });
    let instances: [_; 5] = std::array::from_fn(|index| {
        GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(0),
            LogicalMeshLocalId::new(index as u32),
        )
    });
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let before = snapshot_digest(&scene);

    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let extent = Some(Aabb {
        min: [first[0], first[1], second[2]],
        max: [second[0], second[1], first[2]],
    });
    let expected = [
        extent,
        extent,
        extent,
        Some(Aabb {
            min: first,
            max: first,
        }),
        None,
    ];
    let allocations = allocation_counter::measure(|| {
        for ((instance, expected), logical_count) in
            scene.mesh_instances().zip(expected).zip([3, 3, 2, 2, 0])
        {
            let work = 2 + logical_count;
            assert_eq!(
                table.instance_bounds(instance, SpatialQueryLimits::new(work, 0), None),
                Ok(expected)
            );
            assert_eq!(
                table.instance_bounds(instance, SpatialQueryLimits::new(work - 1, 0), None),
                Err(SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Work,
                    actual: work,
                    maximum: work - 1,
                })
            );
        }
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(20, 0), None),
            Ok(extent)
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(snapshot_digest(&scene), before);

    drop(scene);
}

fn repeated_position_scene(
    position: GeometryAttributeAuthoring<'_>,
    transform: AuthoredTransform,
) -> ValidatedScene {
    let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        transform,
        Presence::Absent,
        Presence::Absent,
    ); 2];
    let mut attributes = [position];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances =
        roots.map(|node| GeometryMeshInstanceAuthoring::new(node, LogicalMeshLocalId::new(0)));
    publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    )
}

#[test]
fn sparse_bounds_preserve_logical_limits_without_heap_storage() {
    for logical_count in [16, 4096, 65_536] {
        let indices = [logical_count - 1];
        for position in [
            GeometryAttributeAuthoring::sparse_f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                logical_count,
                &indices,
                &[1.0, 2.0, 3.0],
                &[0.0; 3],
            ),
            GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                logical_count,
                &indices,
                &[1.0, 2.0, 3.0],
                &[0.0; 3],
            ),
        ] {
            let scene = repeated_position_scene(position, AuthoredTransform::identity_trs());
            let generation = scene.generation();
            let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
            let instance = scene.mesh_instances().next().unwrap();
            let expected = Some(Aabb {
                min: [0.0; 3],
                max: [1.0, 2.0, 3.0],
            });
            let work = 2 + u64::from(logical_count);
            let allocations = allocation_counter::measure(|| {
                assert_eq!(
                    table.instance_bounds(instance, SpatialQueryLimits::new(work, 0), None),
                    Ok(expected)
                );
                for maximum in [0, 2, 3, 257, 258, 259, work - 1] {
                    if maximum < work {
                        assert_eq!(
                            table.instance_bounds(
                                instance,
                                SpatialQueryLimits::new(maximum, 0),
                                None,
                            ),
                            Err(SpatialQueryError::LimitExceeded {
                                limit: SpatialQueryLimit::Work,
                                actual: maximum + 1,
                                maximum,
                            })
                        );
                    }
                }
                assert_eq!(
                    table.scene_bounds(&scene, SpatialQueryLimits::new(2 * work, 0), None),
                    Ok(expected)
                );
                for maximum in [work + 3, 2 * work - 1] {
                    assert_eq!(
                        table.scene_bounds(&scene, SpatialQueryLimits::new(maximum, 0), None),
                        Err(SpatialQueryError::LimitExceeded {
                            limit: SpatialQueryLimit::Work,
                            actual: maximum + 1,
                            maximum,
                        })
                    );
                }
            });
            assert_eq!(allocations.count_total, 0);
            assert_eq!(allocations.bytes_total, 0);
            assert_eq!(scene.generation(), generation);
        }
    }
}

#[test]
fn sparse_bounds_ignore_numeric_defaults_when_empty_or_fully_explicit() {
    let transform =
        AuthoredTransform::try_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(2.0, 1.0, 1.0)).unwrap();
    for (logical_count, indices, values, expected) in [
        (0, &[][..], &[][..], None),
        (
            2,
            &[0, 1][..],
            &[0.0, 0.0, 0.0, 1.0, 2.0, 3.0][..],
            Some(Aabb {
                min: [0.0; 3],
                max: [2.0, 2.0, 3.0],
            }),
        ),
    ] {
        let position = GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            logical_count,
            indices,
            values,
            &[f64::MAX, 0.0, 0.0],
        );
        let scene = repeated_position_scene(position, transform);
        let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
        let before = snapshot_digest(&scene);
        let work = 2 + u64::from(logical_count);
        let instance = scene.mesh_instances().next().unwrap();
        assert_eq!(
            table.instance_bounds(instance, SpatialQueryLimits::new(work, 0), None),
            Ok(expected)
        );
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(2 * work, 0), None),
            Ok(expected)
        );
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        for limits in [SpatialQueryLimits::new(0, 0), UNLIMITED] {
            assert_eq!(
                table.instance_bounds(instance, limits, Some(&cancellation)),
                Err(SpatialQueryError::Cancelled)
            );
            assert_eq!(
                table.scene_bounds(&scene, limits, Some(&cancellation)),
                Err(SpatialQueryError::Cancelled)
            );
        }
        assert_eq!(snapshot_digest(&scene), before);
    }
}

#[test]
fn sparse_bounds_keep_source_order_for_numeric_errors_and_logical_admission() {
    let overflow = [f64::MAX, 0.0, 0.0];
    let underflow = [0.0, f64::from_bits(1), 0.0];
    let transform =
        AuthoredTransform::try_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(2.0, 0.5, 1.0)).unwrap();
    for (indices, values, default, vertex, source) in [
        (
            &[1023][..],
            &underflow[..],
            &overflow,
            0,
            NumericConversionError::NonFiniteOutput,
        ),
        (
            &[0][..],
            &underflow[..],
            &overflow,
            0,
            NumericConversionError::UnderflowToZero,
        ),
        (
            &[0, 1][..],
            &[0.0; 6][..],
            &overflow,
            2,
            NumericConversionError::NonFiniteOutput,
        ),
        (
            &[1023][..],
            &overflow[..],
            &[0.0; 3],
            1023,
            NumericConversionError::NonFiniteOutput,
        ),
        (
            &[0, 1023][..],
            &[0.0, 0.0, 0.0, underflow[0], underflow[1], underflow[2]][..],
            &overflow,
            1,
            NumericConversionError::NonFiniteOutput,
        ),
    ] {
        let position = GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            1024,
            indices,
            values,
            default,
        );
        let scene = repeated_position_scene(position, transform);
        let before = snapshot_digest(&scene);
        let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
        let instance = scene.mesh_instances().next().unwrap();
        let expected = Err(SpatialQueryError::PositionNumeric {
            instance: instance.id(),
            primitive: instance.mesh().primitives().next().unwrap().id(),
            vertex,
            source,
        });
        let work = 3 + u64::from(vertex);
        assert_eq!(table.instance_bounds(instance, UNLIMITED, None), expected);
        assert_eq!(table.scene_bounds(&scene, UNLIMITED, None), expected);
        assert_eq!(
            table.instance_bounds(instance, SpatialQueryLimits::new(work, 0), None),
            expected
        );
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(work, 0), None),
            expected
        );
        let denied = Err(SpatialQueryError::LimitExceeded {
            limit: SpatialQueryLimit::Work,
            actual: work,
            maximum: work - 1,
        });
        assert_eq!(
            table.instance_bounds(instance, SpatialQueryLimits::new(work - 1, 0), None),
            denied
        );
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(work - 1, 0), None),
            denied
        );
        assert_eq!(snapshot_digest(&scene), before);
    }
}

#[test]
fn precision_contract_public_f64_positions_use_composed_f64_world_matrices() {
    let roots = [NodeLocalId::new(1)];
    let nodes: [_; 2] = std::array::from_fn(|index| {
        NodeAuthoringNode::new(
            if index == 1 {
                Presence::Absent
            } else {
                parent(1, 0)
            },
            AuthoredTransform::try_trs(
                Vec3::new(if index == 1 { 1.0 } else { 2.0_f32.powi(-30) }, 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::new(1.0, 1.0, 1.0),
            )
            .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(if index == 1 { "root" } else { "child" })
    });
    let positions = [
        0.0,
        -1.0e-100,
        f64::from_bits(1),
        2.0_f64.powi(-31),
        1.0e-100,
        -f64::from_bits(1),
    ];
    let mut attributes = [GeometryAttributeAuthoring::f64(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
    )];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
    );
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let instance = scene.mesh_instances().next().unwrap();
    assert_eq!(instance.node().name(), Some("child"));
    assert_eq!(instance.node().id().index(), 0);
    assert_eq!(
        table.node_transform(instance.node().id()).unwrap()[3][0],
        1.0 + 2.0_f64.powi(-30)
    );
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [1.0 + 2.0_f64.powi(-30), -1.0e-100, -f64::from_bits(1)],
            max: [
                1.0 + 2.0_f64.powi(-30) + 2.0_f64.powi(-31),
                1.0e-100,
                f64::from_bits(1),
            ],
        })
    );
    drop(scene);
}

#[test]
fn bounds_distinguish_empty_points_indices_and_uninstanced_meshes() {
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[
                0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 100.0, -100.0, 50.0,
            ],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[7.0, 8.0, 9.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 0.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[f32::MAX; 3],
            Presence::Absent,
        ),
    ];
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&[0, 1, 2]),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Present(&[]),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(1, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(2, 0),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(2, 1),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::Points,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(3, 1),
        ),
    ];
    let meshes: [_; 5] = std::array::from_fn(|index| {
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(index as u32, 1))
    });
    let instances: [_; 4] = std::array::from_fn(|index| {
        GeometryMeshInstanceAuthoring::new(
            NodeLocalId::new(0),
            LogicalMeshLocalId::new(index as u32),
        )
    });
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances);
    let nodes = NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES);
    let scene = publish_static_scene(nodes, geometry);
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    let expected = [
        Some(Aabb {
            min: [0.0, -100.0, 0.0],
            max: [100.0, 1.0, 50.0],
        }),
        Some(Aabb {
            min: [7.0, 8.0, 9.0],
            max: [7.0, 8.0, 9.0],
        }),
        None,
        Some(Aabb {
            min: [0.0; 3],
            max: [0.0; 3],
        }),
    ];
    for (instance, expected) in scene.mesh_instances().zip(expected) {
        assert_eq!(
            table.instance_bounds(instance, UNLIMITED, None).unwrap(),
            expected
        );
    }
    assert_eq!(
        table.scene_bounds(&scene, UNLIMITED, None).unwrap(),
        Some(Aabb {
            min: [0.0, -100.0, 0.0],
            max: [100.0, 8.0, 50.0],
        })
    );
    let uninstanced = publish_static_scene(
        nodes,
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
    );
    let table = uninstanced
        .base_pose_world_transforms(UNLIMITED, None)
        .unwrap();
    assert_eq!(
        table.scene_bounds(&uninstanced, SpatialQueryLimits::new(0, 0), None),
        Ok(None)
    );
    let empty = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        GeometryAuthoringBatch::empty(),
    );
    let mut empty_table = None;
    let allocations = allocation_counter::measure(|| {
        empty_table = Some(
            empty
                .base_pose_world_transforms(SpatialQueryLimits::new(0, 0), None)
                .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    let empty_table = empty_table.unwrap();
    assert_eq!(empty_table.node_count(), 0);
    assert_eq!(empty_table.allocated_bytes(), 0);
    assert_eq!(empty_table.generation(), empty.generation());
    assert_eq!(
        empty_table.scene_bounds(&empty, SpatialQueryLimits::new(0, 0), None),
        Ok(None)
    );
    drop(empty);
    drop(uninstanced);
    drop(scene);
}

#[test]
fn morph_overrides_take_precedence_and_nonzero_weights_reject_even_empty_geometry() {
    for positions in [&[2.0, 3.0, 4.0][..], &[][..]] {
        for defaults in [[0.25, -0.5], [0.0, -0.0]] {
            let mut attributes = [GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                positions,
                Presence::Absent,
            )];
            let primitives = [GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            )];
            let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
            let instances = [GeometryMeshInstanceAuthoring::new(
                NodeLocalId::new(0),
                LogicalMeshLocalId::new(0),
            ); 3];
            let definitions = [
                MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(0), Presence::Absent),
                MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(1), Presence::Absent),
            ];
            let morphs = [LogicalMorphAuthoring::new(
                AuthoringRange::new(0, 2),
                &defaults,
            )];
            let deltas = [MorphDeltaAuthoring::new(
                MorphDeltaSemantic::Position,
                MorphDeltaPayloadAuthoring::Dense {
                    values: if positions.is_empty() {
                        &[]
                    } else {
                        &[99.0; 3]
                    },
                },
            )];
            let targets = [
                PrimitiveMorphTargetAuthoring::new(&deltas),
                PrimitiveMorphTargetAuthoring::new(&[]),
            ];
            let deformations = [PrimitiveDeformationAuthoring::new(
                Presence::Absent,
                &targets,
            )];
            let overrides = [
                MeshInstanceDeformationAuthoring::new(
                    Presence::Absent,
                    Presence::Present(&[0.0, -0.0]),
                ),
                MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent),
                MeshInstanceDeformationAuthoring::new(
                    Presence::Absent,
                    Presence::Present(&[0.0, 0.125]),
                ),
            ];
            let scene = publish_scene(
                NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES),
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
                DeformationAuthoringBatch::new(
                    &[],
                    &definitions,
                    &morphs,
                    &deformations,
                    &overrides,
                ),
                AnimationAuthoringBatch::empty(),
            );
            let before = snapshot_digest(&scene);
            let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
            let zero = scene.mesh_instances().next().unwrap();
            let inherited = scene.mesh_instances().nth(1).unwrap();
            let nonzero = scene.mesh_instances().nth(2).unwrap();
            let expected = (!positions.is_empty()).then_some(Aabb {
                min: [2.0, 3.0, 4.0],
                max: [2.0, 3.0, 4.0],
            });
            // Instance + two effective weights + primitive + logical vertices.
            let exact_work = if positions.is_empty() { 4 } else { 5 };
            assert_eq!(
                table.instance_bounds(zero, SpatialQueryLimits::new(exact_work, 0), None),
                Ok(expected)
            );
            assert_eq!(
                table.instance_bounds(zero, SpatialQueryLimits::new(exact_work - 1, 0), None),
                Err(SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Work,
                    actual: exact_work,
                    maximum: exact_work - 1,
                })
            );
            let inherited_expected = if defaults[0] == 0.0 {
                Ok(expected)
            } else {
                Err(SpatialQueryError::NonzeroMorphWeight {
                    instance: inherited.id(),
                    target: 0,
                })
            };
            assert_eq!(
                table.instance_bounds(inherited, UNLIMITED, None),
                inherited_expected
            );
            assert_eq!(
                table.instance_bounds(nonzero, UNLIMITED, None),
                Err(SpatialQueryError::NonzeroMorphWeight {
                    instance: nonzero.id(),
                    target: 1
                })
            );
            assert_eq!(
                table.scene_bounds(&scene, UNLIMITED, None),
                Err(SpatialQueryError::NonzeroMorphWeight {
                    instance: if defaults[0] == 0.0 {
                        nonzero.id()
                    } else {
                        inherited.id()
                    },
                    target: if defaults[0] == 0.0 { 1 } else { 0 },
                })
            );
            assert_eq!(snapshot_digest(&scene), before);
            drop(scene);
        }
    }
}

#[test]
fn skinned_animated_scene_allows_base_transforms_but_rejects_static_bounds() {
    let parts = build_gltf_capability_scene_for_probe(&AtomicU64::new(0));
    let scene = ValidatedScene::from_node_scene(parts.scene);
    let before = snapshot_digest(&scene);
    assert!(scene.animation_clip_count() > 0);
    let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
    for node in scene.nodes() {
        assert_eq!(
            table.node_transform(node.id()).unwrap(),
            Mat4::IDENTITY.cols.map(|column| column.map(f64::from))
        );
    }
    let instance = scene.mesh_instances().next().unwrap();
    assert!(instance.skin().is_some());
    let expected = Err(SpatialQueryError::SkinUnsupported {
        instance: instance.id(),
    });
    assert_eq!(table.instance_bounds(instance, UNLIMITED, None), expected);
    assert_eq!(table.scene_bounds(&scene, UNLIMITED, None), expected);
    assert_eq!(snapshot_digest(&scene), before);
    drop(scene);
}

#[test]
fn all_root_world_table_only_allocates_the_final_matrices_in_source_order() {
    let mut matrix = Mat4::IDENTITY;
    matrix.cols[3][0] = 3.0;
    let nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_matrix(matrix).unwrap(),
            Presence::Absent,
            Presence::Absent,
        ),
        SINGLE_TRS_NODES[0],
    ];
    let roots = [NodeLocalId::new(1), NodeLocalId::new(0)];
    let scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        GeometryAuthoringBatch::empty(),
    );
    let ids: Vec<_> = scene.nodes().map(|node| node.id()).collect();
    assert_eq!(scene.roots().next().unwrap().id(), ids[1]);
    let bytes = (2 * size_of::<[[f64; 4]; 4]>()) as u64;
    let denied = allocation_counter::measure(|| {
        assert_eq!(
            scene
                .base_pose_world_transforms(SpatialQueryLimits::new(1, bytes), None)
                .unwrap_err(),
            SpatialQueryError::LimitExceeded {
                limit: SpatialQueryLimit::Work,
                actual: 2,
                maximum: 1,
            }
        );
        assert_eq!(
            scene
                .base_pose_world_transforms(SpatialQueryLimits::new(2, bytes - 1), None)
                .unwrap_err(),
            SpatialQueryError::LimitExceeded {
                limit: SpatialQueryLimit::Bytes,
                actual: bytes,
                maximum: bytes - 1,
            }
        );
    });
    assert_eq!(denied.count_total, 0);
    let mut table = None;
    let allocations = allocation_counter::measure(|| {
        table = Some(
            scene
                .base_pose_world_transforms(SpatialQueryLimits::new(2, bytes), None)
                .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 1);
    assert_eq!(allocations.bytes_total, bytes);
    drop(scene);
    let table = table.unwrap();
    assert_eq!(table.allocated_bytes() as u64, bytes);
    assert_eq!(
        table.node_transform(ids[0]).unwrap()[3],
        [3.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        table.node_transform(ids[1]).unwrap()[3],
        [0.0, 0.0, 0.0, 1.0]
    );
}

#[test]
fn spatial_limits_charge_combined_live_bytes_and_complete_query_work() {
    let scene = shared_triangle_scene();
    let before = snapshot_digest(&scene);
    let generation = scene.generation();

    let matrix_bytes = size_of::<[[f64; 4]; 4]>() as u64;
    let query_bytes = matrix_bytes + size_of::<usize>() as u64;
    let multi_nodes = [
        SINGLE_TRS_NODES[0],
        NodeAuthoringNode::new(
            parent(0, 0),
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let multi_scene = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &multi_nodes),
        GeometryAuthoringBatch::empty(),
    );
    for maximum in [0, 2 * matrix_bytes, 2 * query_bytes - 1] {
        let allocations = allocation_counter::measure(|| {
            assert_eq!(
                multi_scene
                    .base_pose_world_transforms(SpatialQueryLimits::new(4, maximum), None)
                    .unwrap_err(),
                SpatialQueryError::LimitExceeded {
                    limit: SpatialQueryLimit::Bytes,
                    actual: 2 * query_bytes,
                    maximum,
                }
            );
        });
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
    }
    let refused = allocation_counter::measure(|| {
        assert_eq!(
            scene
                .base_pose_world_transforms(SpatialQueryLimits::new(0, 0), None)
                .unwrap_err(),
            SpatialQueryError::LimitExceeded {
                limit: SpatialQueryLimit::Work,
                actual: 1,
                maximum: 0,
            }
        );
    });
    assert_eq!(refused.count_total, 0);
    assert_eq!(refused.bytes_total, 0);
    let mut table = None;
    let allocations = allocation_counter::measure(|| {
        table = Some(
            scene
                .base_pose_world_transforms(SpatialQueryLimits::new(1, 0), None)
                .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.count_max, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(allocations.bytes_max, 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    let table = table.unwrap();
    assert_eq!(table.allocated_bytes(), 0);
    let mut multi_table = None;
    let allocations = allocation_counter::measure(|| {
        multi_table = Some(
            multi_scene
                .base_pose_world_transforms(SpatialQueryLimits::new(4, 2 * query_bytes), None)
                .unwrap(),
        );
    });
    assert_eq!(allocations.count_total, 2);
    assert_eq!(allocations.count_max, 2);
    assert_eq!(allocations.bytes_total, 2 * query_bytes);
    assert_eq!(allocations.bytes_max, 2 * query_bytes);
    assert_eq!(allocations.count_current, 1);
    assert_eq!(allocations.bytes_current, (2 * matrix_bytes) as i64);
    assert_eq!(
        multi_table.unwrap().allocated_bytes() as u64,
        2 * matrix_bytes
    );
    let instance = scene.mesh_instances().next().unwrap();
    let expected = Some(Aabb {
        min: [0.0; 3],
        max: [1.0, 1.0, 0.0],
    });
    // One instance, one primitive, three vertices.
    let allocations = allocation_counter::measure(|| {
        assert_eq!(
            table.instance_bounds(instance, SpatialQueryLimits::new(5, 0), None),
            Ok(expected)
        );
        assert_eq!(
            table.instance_bounds(instance, SpatialQueryLimits::new(4, 0), None),
            Err(SpatialQueryError::LimitExceeded {
                limit: SpatialQueryLimit::Work,
                actual: 5,
                maximum: 4
            })
        );
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(10, 0), None),
            Ok(expected)
        );
        assert_eq!(
            table.scene_bounds(&scene, SpatialQueryLimits::new(9, 0), None),
            Err(SpatialQueryError::LimitExceeded {
                limit: SpatialQueryLimit::Work,
                actual: 10,
                maximum: 9
            })
        );
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(scene.generation(), generation);
    assert_eq!(snapshot_digest(&scene), before);

    drop(scene);
}

#[test]
fn world_transform_table_checks_generation_range_and_outlives_source_scene() {
    let scene = shared_triangle_scene();
    let other = shared_triangle_scene();
    let node = scene.nodes().next().unwrap().id();
    let other_node = other.nodes().next().unwrap().id();
    let mut table = None;
    let allocations = allocation_counter::measure(|| {
        table = Some(scene.base_pose_world_transforms(UNLIMITED, None).unwrap());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    let table = table.unwrap();
    assert_eq!(table.allocated_bytes(), 0);
    assert_eq!(
        table.node_transform(other_node),
        Err(SceneLookupError::GenerationMismatch {
            kind: SceneEntityKind::Node,
            expected: scene.generation(),
            actual: other.generation(),
        })
    );
    for index in [1, u32::MAX] {
        assert_eq!(
            table.node_transform(NodeId::new(scene.generation(), index)),
            Err(SceneLookupError::OutOfRange {
                kind: SceneEntityKind::Node,
                length: 1
            })
        );
    }
    assert_eq!(
        table.instance_bounds(other.mesh_instances().next().unwrap(), UNLIMITED, None),
        Err(SpatialQueryError::Lookup(
            SceneLookupError::GenerationMismatch {
                kind: SceneEntityKind::MeshInstance,
                expected: scene.generation(),
                actual: other.generation(),
            }
        ))
    );
    assert_eq!(
        table.scene_bounds(&other, UNLIMITED, None),
        Err(SpatialQueryError::Lookup(
            SceneLookupError::GenerationMismatch {
                kind: SceneEntityKind::Node,
                expected: scene.generation(),
                actual: other.generation(),
            }
        ))
    );
    drop(other);
    drop(scene);

    assert_eq!(table.generation(), node.generation());
    assert_eq!(table.node_count(), 1);
    assert_eq!(
        table.node_transform(node).unwrap(),
        Mat4::IDENTITY.cols.map(|column| column.map(f64::from))
    );
}

#[test]
fn precancelled_queries_return_no_result_without_allocation_or_scene_mutation() {
    let scene = shared_triangle_scene();
    let empty = publish_static_scene(
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        GeometryAuthoringBatch::empty(),
    );
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    for scene in [&scene, &empty] {
        let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
        let before = snapshot_digest(scene);
        let generation = scene.generation();

        let allocations = allocation_counter::measure(|| {
            for limits in [SpatialQueryLimits::new(0, 0), UNLIMITED] {
                assert_eq!(
                    scene
                        .base_pose_world_transforms(limits, Some(&cancellation))
                        .unwrap_err(),
                    SpatialQueryError::Cancelled
                );
            }
            assert_eq!(
                table.scene_bounds(scene, SpatialQueryLimits::new(0, 0), Some(&cancellation)),
                Err(SpatialQueryError::Cancelled)
            );
            if let Some(instance) = scene.mesh_instances().next() {
                assert_eq!(
                    table.instance_bounds(
                        instance,
                        SpatialQueryLimits::new(0, 0),
                        Some(&cancellation)
                    ),
                    Err(SpatialQueryError::Cancelled)
                );
            }
        });
        assert_eq!(allocations.count_total, 0);
        assert_eq!(allocations.bytes_total, 0);
        assert_eq!(scene.generation(), generation);
        assert_eq!(snapshot_digest(scene), before);
        let uncancelled = CancellationToken::new();
        let recovered = scene
            .base_pose_world_transforms(UNLIMITED, Some(&uncancelled))
            .unwrap();
        assert_eq!(recovered.generation(), generation);
        assert_eq!(recovered.node_count(), table.node_count());
        for node in scene.nodes() {
            assert_eq!(
                recovered.node_transform(node.id()),
                table.node_transform(node.id())
            );
        }
    }
    drop(empty);
    drop(scene);
}

#[test]
fn effective_rotation_and_hierarchy_cells_at_or_beyond_f32_range_preserve_the_scene() {
    let almost_unit = Quat::from_xyzw(0.0, 1.00002, 0.0, 0.0);
    assert!(almost_unit.is_admissible_rotation());
    let root_rotation = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::try_trs(Vec3::ZERO, almost_unit, Vec3::new(f32::MAX, 1.0, 1.0)).unwrap(),
        Presence::Absent,
        Presence::Absent,
    )
    .with_name("root")];
    let chain_overflow = [
        NodeAuthoringNode::new(
            parent(1, 0),
            AuthoredTransform::try_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(f32::MAX, 1.0, 1.0))
                .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("child"),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(2.0, 1.0, 1.0))
                .unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name("root"),
    ];
    for (nodes, root_index, inspected_name, expected) in [
        (&root_rotation[..], 0, "root", -f64::from(f32::MAX)),
        (&chain_overflow[..], 1, "child", 2.0 * f64::from(f32::MAX)),
    ] {
        let roots = [NodeLocalId::new(root_index)];
        let scene = publish_static_scene(
            NodeAuthoringBatch::new(Presence::Present(&roots), nodes),
            GeometryAuthoringBatch::empty(),
        );
        let before = snapshot_digest(&scene);
        let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
        let node = scene
            .nodes()
            .find(|node| node.name() == Some(inspected_name))
            .unwrap();
        assert_eq!(table.node_transform(node.id()).unwrap()[0][0], expected);
        if inspected_name == "root" {
            let retained = node.authored_transform().authored_trs().unwrap().rotation();
            assert_eq!(
                [retained.x, retained.y, retained.z, retained.w].map(f32::to_bits),
                [almost_unit.x, almost_unit.y, almost_unit.z, almost_unit.w].map(f32::to_bits),
            );
        }
        assert_eq!(snapshot_digest(&scene), before);
        drop(scene);
    }
}

#[test]
fn root_and_descendant_effective_rotations_preserve_arbitrary_source_magnitudes() {
    for component in [
        f32::from_bits(0x3f35_07c8),
        f32::from_bits(1),
        2.0,
        f32::MAX,
    ] {
        let mut previous_digest = None;
        for sign in [1.0, -1.0] {
            let a = component * sign;
            let rotation = Quat::from_xyzw(-0.0, 0.0, a, a);
            let nodes = [
                NodeAuthoringNode::new(
                    Presence::Absent,
                    AuthoredTransform::try_trs(
                        Vec3::new(1.0, 2.0, 3.0),
                        rotation,
                        Vec3::new(1.0, 1.0, 1.0),
                    )
                    .unwrap(),
                    Presence::Absent,
                    Presence::Absent,
                ),
                NodeAuthoringNode::new(
                    parent(0, 0),
                    AuthoredTransform::try_trs(
                        Vec3::new(4.0, 0.0, 0.0),
                        rotation,
                        Vec3::new(1.0, 1.0, 1.0),
                    )
                    .unwrap(),
                    Presence::Absent,
                    Presence::Absent,
                ),
            ];
            let scene = publish_static_scene(
                NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &nodes),
                GeometryAuthoringBatch::empty(),
            );
            let before = snapshot_digest(&scene);
            let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
            // Each local rotation maps X to Y. The child world rotation maps X to -X.
            let expected = [
                [
                    [0.0, 1.0, 0.0, 0.0],
                    [-1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [1.0, 2.0, 3.0, 1.0],
                ],
                [
                    [-1.0, 0.0, 0.0, 0.0],
                    [0.0, -1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                    [1.0, 6.0, 3.0, 1.0],
                ],
            ];
            for (node, expected) in scene.nodes().zip(expected) {
                let world = table.node_transform(node.id()).unwrap();
                for (actual, expected) in world.iter().flatten().zip(expected.iter().flatten()) {
                    assert!((actual - expected).abs() <= 8.0e-15);
                }
                let retained = node.authored_transform().authored_trs().unwrap().rotation();
                assert_eq!(
                    [retained.x, retained.y, retained.z, retained.w].map(f32::to_bits),
                    [(-0.0_f32).to_bits(), 0, a.to_bits(), a.to_bits()],
                );
            }
            assert_eq!(snapshot_digest(&scene), before);
            if let Some(previous) = previous_digest {
                assert_ne!(previous, before);
            }
            previous_digest = Some(before);
        }
    }
}

#[test]
fn numeric_transform_failures_identify_the_descendant_without_changing_scene() {
    for (scale, source) in [
        (2.0_f32.powi(100), NumericConversionError::NonFiniteOutput),
        (2.0_f32.powi(-100), NumericConversionError::UnderflowToZero),
    ] {
        let roots = [NodeLocalId::new(10)];
        let nodes: Vec<_> = (0..11)
            .map(|index| {
                let node = NodeAuthoringNode::new(
                    if index == 10 {
                        Presence::Absent
                    } else {
                        parent(index + 1, 0)
                    },
                    AuthoredTransform::try_trs(
                        Vec3::ZERO,
                        Quat::IDENTITY,
                        Vec3::new(scale, 1.0, 1.0),
                    )
                    .unwrap(),
                    Presence::Absent,
                    Presence::Absent,
                );
                if index == 0 {
                    node.with_name("failing-leaf")
                } else {
                    node
                }
            })
            .collect();
        let scene = publish_static_scene(
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            GeometryAuthoringBatch::empty(),
        );
        let before = snapshot_digest(&scene);
        let generation = scene.generation();
        let leaf = scene
            .nodes()
            .find(|node| node.name() == Some("failing-leaf"))
            .unwrap();
        assert_eq!(leaf.id().index(), 0);
        let allocations = allocation_counter::measure(|| {
            assert_eq!(
                scene
                    .base_pose_world_transforms(UNLIMITED, None)
                    .unwrap_err(),
                SpatialQueryError::TransformNumeric {
                    node: leaf.id(),
                    source,
                }
            );
        });
        let query_bytes = 11 * (size_of::<[[f64; 4]; 4]>() + size_of::<usize>()) as u64;
        assert_eq!(allocations.count_total, 2);
        assert_eq!(allocations.bytes_max, query_bytes);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
        assert_eq!(scene.generation(), generation);
        assert_eq!(snapshot_digest(&scene), before);
        drop(scene);
    }
}

#[test]
fn numeric_position_failures_identify_instance_primitive_and_logical_vertex() {
    for (scale, position, source) in [
        (2.0, f64::MAX, NumericConversionError::NonFiniteOutput),
        (
            0.5,
            f64::from_bits(1),
            NumericConversionError::UnderflowToZero,
        ),
    ] {
        let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
        let nodes = [
            SINGLE_TRS_NODES[0],
            NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::try_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(scale, 1.0, 1.0))
                    .unwrap(),
                Presence::Absent,
                Presence::Absent,
            ),
        ];
        let positions = [0.0, 0.0, 0.0, position, 0.0, 0.0];
        let failing_position = [position, 0.0, 0.0];
        for failing_attribute in [
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
            ),
            GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                2,
                &[1],
                &failing_position,
                &[0.0; 3],
            ),
            GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                2,
                &[0],
                &[0.0; 3],
                &failing_position,
            ),
        ] {
            let mut attributes = [
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    &[0.0; 3],
                    Presence::Absent,
                ),
                failing_attribute,
            ];
            let primitives: [_; 2] = std::array::from_fn(|index| {
                GeometryPrimitiveAuthoring::new(
                    GeometryTopologyAuthoring::Points,
                    Presence::Absent,
                    crate::MaterialAssignment::Unspecified,
                    AuthoringRange::new(index as u32, 1),
                )
            });
            let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
            let instances = [
                GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
                GeometryMeshInstanceAuthoring::new(NodeLocalId::new(1), LogicalMeshLocalId::new(0)),
            ];
            let scene = publish_static_scene(
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &instances),
            );
            let before = snapshot_digest(&scene);
            let table = scene.base_pose_world_transforms(UNLIMITED, None).unwrap();
            let instance = scene.mesh_instances().nth(1).unwrap();
            let expected = Err(SpatialQueryError::PositionNumeric {
                instance: instance.id(),
                primitive: instance.mesh().primitives().nth(1).unwrap().id(),
                vertex: 1,
                source,
            });
            assert_eq!(table.instance_bounds(instance, UNLIMITED, None), expected);
            assert_eq!(table.scene_bounds(&scene, UNLIMITED, None), expected);
            assert_eq!(snapshot_digest(&scene), before);
            drop(scene);
        }
    }
}
