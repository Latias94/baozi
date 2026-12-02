use baozi_core::vrm::{
    VrmAvatar, VrmConstraintKind, VrmData, VrmHumanBone, VrmHumanoid, VrmNodeConstraint,
    VrmNodeConstraintBinding, VrmSpecVersion, VrmSpring, VrmSpringBone, VrmSpringJoint,
};
use baozi_core::*;
use baozi_postprocess::{
    OptimizeGraph, PassContext, Pipeline, PostProcessErrorKind, PostProcessPass,
};

fn point_scene() -> Scene {
    let point = [1.0 + f64::from(f32::EPSILON) / 8.0, 2.0, 3.0];
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F64(vec![point]));
    primitive.bounds = Aabb::try_from_f64_extrema(point, point);
    Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        ..Default::default()
    }
}

fn translate(x: f32) -> AuthoredTransform {
    trs([x, 0.0, 0.0], [1.0; 3])
}

fn trs(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: scale.into(),
    }
}

fn add_node(scene: &mut Scene, parent: Option<NodeId>, transform: AuthoredTransform) -> NodeId {
    let id = NodeId(scene.nodes.len() as u32);
    scene.nodes.push({
        let mut node = Node::new();
        node.parent = parent;
        node.transform = transform;
        node
    });
    if let Some(parent) = parent {
        scene[parent].children.push(id);
    } else {
        scene.roots.push(id);
    }
    id
}

fn attach(scene: &mut Scene, node: NodeId) -> MeshInstanceId {
    let id = MeshInstanceId(scene.mesh_instances.len() as u32);
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), node);
        instance.instance_transforms = None;
        instance.skin = None;
        instance.morph_weights = None;
        instance.metadata = MetadataMap::new();
        instance
    });
    scene[node].mesh_instances.push(id);
    id
}

fn placement_worlds(scene: &Scene) -> Vec<Vec<Mat4>> {
    let worlds = scene.compute_world_transforms();
    scene
        .mesh_instances
        .iter()
        .map(|instance| {
            let world = worlds[instance.node.index()];
            match &instance.instance_transforms {
                None => vec![world],
                Some(transforms) => transforms
                    .iter()
                    .map(|transform| world.mul_mat4(transform.to_matrix()))
                    .collect(),
            }
        })
        .collect()
}

fn optimize(scene: &mut Scene, pass: OptimizeGraph) {
    scene.validate().unwrap();
    assert!(Pipeline::new().with(pass).run(scene).unwrap().is_empty());
}

fn channel(target: AnimationTarget, values: AnimationValues) -> AnimationChannel {
    {
        let mut channel =
            AnimationChannel::new(target, AnimationInterpolation::Step, vec![0.0], values);
        channel.extrapolation = AnimationExtrapolation::SourceDefault;
        channel
    }
}

#[test]
fn collapses_static_branches_in_forest_order_and_preserves_placement_worlds() {
    let mut scene = point_scene();
    let root = add_node(&mut scene, None, trs([3.0, 1.0, -7.0], [2.0, 3.0, 1.0]));
    let branch = add_node(
        &mut scene,
        Some(root),
        AuthoredTransform::Trs {
            translation: [2.0, 1.0, 0.0].into(),
            rotation: Quat::from_xyzw(0.0, 0.0, 1.0, 1.0),
            scale: Vec3::ONE,
        },
    );
    let left = add_node(&mut scene, Some(branch), translate(-3.0));
    add_node(&mut scene, Some(branch), AuthoredTransform::IDENTITY);
    let right = add_node(&mut scene, Some(branch), translate(5.0));
    let other = add_node(&mut scene, None, translate(9.0));
    scene[branch].children.reverse();
    scene.roots.reverse();
    let right_placement = attach(&mut scene, right);
    let other_placement = attach(&mut scene, other);
    let left_placement = attach(&mut scene, left);
    let worlds = placement_worlds(&scene);
    let bounds = scene.compute_bounds().unwrap();
    let meshes = scene.meshes.clone();

    optimize(&mut scene, OptimizeGraph::default());

    assert_eq!(scene.nodes.len(), 3);
    assert_eq!(scene.roots, [NodeId(2), NodeId(1), NodeId(0)]);
    assert_eq!(scene[NodeId(0)].mesh_instances, [left_placement]);
    assert_eq!(scene[NodeId(1)].mesh_instances, [right_placement]);
    assert_eq!(scene[NodeId(2)].mesh_instances, [other_placement]);
    assert_eq!(placement_worlds(&scene), worlds);
    assert_eq!(scene.compute_bounds(), Some(bounds));
    assert_eq!(scene.meshes, meshes);
    scene.validate().unwrap();
}

#[test]
fn nonidentity_edges_under_animation_keep_the_order_of_matrix_products() {
    let mut scene = point_scene();
    let animated = add_node(&mut scene, None, AuthoredTransform::IDENTITY);
    let translated = add_node(&mut scene, Some(animated), translate(1.0));
    let identity = add_node(&mut scene, Some(translated), AuthoredTransform::IDENTITY);
    let mesh = add_node(&mut scene, Some(identity), translate(1.0));
    scene[mesh]
        .metadata
        .insert("source".into(), MetadataValue::String("asset".into()));
    attach(&mut scene, mesh);
    let samples = vec![[0.0, 0.0, 0.0], [16_777_216.0, 0.0, 0.0]];
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![{
            let mut channel = channel(
                AnimationTarget::NodeTranslation(animated),
                AnimationValues::Vec3(samples.clone()),
            );
            channel.timestamps = vec![0.0, 1.0];
            channel
        }],
    ));
    let original = scene.clone();
    optimize(&mut scene, OptimizeGraph::default());
    assert_eq!(scene.nodes.len(), 3);
    for sample in samples {
        let mut original = original.clone();
        original[animated].transform = translate(sample[0]);
        scene[animated].transform = translate(sample[0]);
        assert_eq!(placement_worlds(&scene), placement_worlds(&original));
    }
}

#[test]
fn hoists_single_placements_in_preorder_and_preserves_morph_targets() {
    let mut scene = point_scene();
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);
    scene.meshes[0].primitives[0].morph_deltas.push(
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![[1.0, 0.0, 0.0]]))),
    );

    let root = add_node(&mut scene, None, translate(20.0));
    let early = add_node(&mut scene, Some(root), AuthoredTransform::IDENTITY);
    let translated = add_node(&mut scene, Some(root), translate(5.0));
    let bridge = add_node(
        &mut scene,
        Some(root),
        trs([2.0, 1.0, 0.0], [2.0, 1.0, 1.0]),
    );
    let folded = add_node(&mut scene, Some(bridge), translate(3.0));
    let barrier = add_node(&mut scene, Some(root), translate(9.0));
    scene[barrier]
        .metadata
        .insert("scope".into(), MetadataValue::Bool(true));
    let late = add_node(&mut scene, Some(root), AuthoredTransform::IDENTITY);
    let late_placement = attach(&mut scene, late);
    let morph = attach(&mut scene, early);
    let root_placement = attach(&mut scene, root);
    let translated_placement = attach(&mut scene, translated);
    let folded_placement = attach(&mut scene, folded);
    let barrier_placement = attach(&mut scene, barrier);
    let early_placement = attach(&mut scene, early);
    scene[early].mesh_instances.reverse();
    scene[morph].morph_weights = Some(vec![0.25]);
    scene.animations.push({
        let mut clip = AnimationClip::default();
        clip.channels = vec![channel(
            AnimationTarget::MeshInstanceMorphWeights(morph),
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![0.75],
            },
        )];
        clip
    });
    let worlds = placement_worlds(&scene);
    let bounds = scene.compute_bounds().unwrap();
    let mut expected_morph = scene[morph].clone();
    expected_morph.node = root;
    let animations = scene.animations.clone();

    optimize(&mut scene, OptimizeGraph::default());

    assert_eq!(scene.nodes.len(), 3);
    assert_eq!(
        scene[root].mesh_instances,
        [
            root_placement,
            early_placement,
            morph,
            translated_placement,
            folded_placement
        ]
    );
    assert_eq!(scene[root].children, [NodeId(1), NodeId(2)]);
    assert_eq!(scene[NodeId(1)].mesh_instances, [barrier_placement]);
    assert_eq!(scene[NodeId(2)].mesh_instances, [late_placement]);
    assert_eq!(scene[morph], expected_morph);
    assert_eq!(scene[early_placement].instance_transforms, None);
    assert_eq!(
        scene[translated_placement].instance_transforms,
        Some(vec![translate(5.0)])
    );
    assert_eq!(
        scene[folded_placement].instance_transforms,
        Some(vec![AuthoredTransform::Matrix(
            trs([8.0, 1.0, 0.0], [2.0, 1.0, 1.0]).to_matrix()
        )])
    );
    assert_eq!(scene.animations, animations);
    assert_eq!(placement_worlds(&scene), worlds);
    assert_eq!(scene.compute_bounds(), Some(bounds));
}

#[test]
fn keeps_referenced_nodes_and_remaps_all_node_ids_with_their_parent_spaces() {
    let mut scene = point_scene();
    scene.meshes[0].primitives[0].influences = Some(InfluenceRows {
        offsets: vec![0, 1],
        joints: vec![0],
        weights: vec![1.0],
    });
    add_node(&mut scene, None, translate(37.0));
    let root = add_node(&mut scene, None, trs([3.0, 0.0, 0.0], [2.0, 3.0, 1.0]));
    let animation_parent = add_node(&mut scene, Some(root), translate(6.0));
    let animated = add_node(&mut scene, Some(animation_parent), translate(7.0));
    let euler = add_node(&mut scene, Some(root), translate(8.0));
    let skeleton = add_node(&mut scene, Some(root), translate(9.0));
    let joint_parent = add_node(&mut scene, Some(skeleton), translate(10.0));
    let joint = add_node(&mut scene, Some(joint_parent), translate(11.0));
    let skinned = add_node(&mut scene, Some(root), AuthoredTransform::IDENTITY);
    let camera = add_node(&mut scene, Some(root), translate(14.0));
    let light = add_node(&mut scene, Some(root), translate(15.0));
    let vrm_parent = add_node(&mut scene, Some(root), translate(17.0));
    let vrm_node = add_node(&mut scene, Some(vrm_parent), translate(18.0));
    let vrm_source = add_node(&mut scene, Some(root), translate(20.0));
    let vrm_joint = add_node(&mut scene, Some(root), translate(21.0));

    scene.skins.push({
        let mut skin = Skin::new(vec![joint], vec![translate(-3.0).to_matrix()]);
        skin.skeleton = Some(skeleton);
        skin
    });
    let skinned_placement = attach(&mut scene, skinned);
    scene[skinned_placement].skin = Some(SkinId(0));
    scene.cameras.push(Camera::default());
    scene[camera].cameras.push(CameraId(0));
    scene.lights.push(Light::default());
    scene[light].lights.push(LightId(0));
    let vrm_ordinary_child = add_node(&mut scene, Some(vrm_node), translate(19.0));
    attach(&mut scene, vrm_ordinary_child);

    scene.animations.push({
        let mut clip = AnimationClip::default();
        clip.channels = vec![
            channel(
                AnimationTarget::NodeTranslation(animated),
                AnimationValues::Vec3(vec![[8.0, 2.0, 3.0]]),
            ),
            channel(
                AnimationTarget::NodeScale(animated),
                AnimationValues::Vec3(vec![[3.0, 4.0, 5.0]]),
            ),
            channel(
                AnimationTarget::NodeRotation(animated),
                AnimationValues::Quat(vec![[0.0, 0.0, 1.0, 1.0]]),
            ),
            channel(
                AnimationTarget::NodeEulerRotation {
                    node: euler,
                    order: EulerOrder::Zxy,
                },
                AnimationValues::Vec3(vec![[0.0, 0.0, 1.0]]),
            ),
        ];
        clip
    });
    let mut avatar = VrmAvatar::new("1.0");
    avatar.humanoid = Some(VrmHumanoid::new(
        [("hips".into(), VrmHumanBone::new(vrm_node))].into(),
    ));
    avatar
        .metadata
        .insert("sourceNode".into(), MetadataValue::Uint(99));
    let mut springs = VrmSpringBone::new("1.0");
    springs
        .springs
        .push(VrmSpring::new(vec![VrmSpringJoint::new(vrm_joint)]));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    vrm.spring_bone = Some(springs);
    vrm.node_constraints.push(VrmNodeConstraintBinding::new(
        vrm_node,
        VrmNodeConstraint::new(vrm_source, 1.0, VrmConstraintKind::Rotation),
    ));
    scene.vrm = Some(Box::new(vrm));
    let original = scene.clone();
    let bounds = original.compute_bounds().unwrap();

    optimize(&mut scene, OptimizeGraph::default());

    let shift = |node: NodeId| NodeId(node.0 - 1);
    assert_eq!(scene.roots, [shift(root)]);
    assert_eq!(scene.nodes.len(), original.nodes.len() - 1);
    for (actual, before) in scene.nodes.iter().zip(&original.nodes[1..]) {
        let mut expected = before.clone();
        expected.parent = expected.parent.map(shift);
        expected
            .children
            .iter_mut()
            .for_each(|child| *child = shift(*child));
        assert_eq!(*actual, expected);
    }
    for (actual, before) in scene.mesh_instances.iter().zip(&original.mesh_instances) {
        let mut expected = before.clone();
        expected.node = shift(expected.node);
        assert_eq!(*actual, expected);
    }
    let mut expected_skin = original.skins[0].clone();
    expected_skin.joints = vec![shift(joint)];
    expected_skin.skeleton = Some(shift(skeleton));
    assert_eq!(scene.skins, [expected_skin]);
    let mut expected_clip = original.animations[0].clone();
    expected_clip.channels[0].target = AnimationTarget::NodeTranslation(shift(animated));
    expected_clip.channels[1].target = AnimationTarget::NodeScale(shift(animated));
    expected_clip.channels[2].target = AnimationTarget::NodeRotation(shift(animated));
    expected_clip.channels[3].target = AnimationTarget::NodeEulerRotation {
        node: shift(euler),
        order: EulerOrder::Zxy,
    };
    assert_eq!(scene.animations, [expected_clip]);
    let vrm = scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("hips"), Some(shift(vrm_node)));
    assert_eq!(
        vrm.avatar.as_ref().unwrap().metadata["sourceNode"],
        MetadataValue::Uint(99)
    );
    assert_eq!(
        vrm.node_constraints,
        [VrmNodeConstraintBinding::new(
            shift(vrm_node),
            VrmNodeConstraint::new(shift(vrm_source), 1.0, VrmConstraintKind::Rotation),
        )]
    );
    assert_eq!(
        vrm.spring_bone.as_ref().unwrap().springs[0].joints[0].node,
        shift(vrm_joint)
    );
    assert_eq!(
        scene.compute_world_transforms().as_slice(),
        &original.compute_world_transforms()[1..]
    );
    assert_eq!(scene.compute_bounds(), Some(bounds));
}

#[test]
fn graph_compaction_drops_out_of_range_optional_vrm_bindings() {
    let mut scene = Scene::new();
    scene.add_root_node(Node::new());
    let kept = scene.add_root_node(Node::new());
    let mut avatar = VrmAvatar::new("1.0");
    avatar.humanoid = Some(VrmHumanoid::new(
        [
            ("hips".into(), VrmHumanBone::new(kept)),
            ("leftEye".into(), VrmHumanBone::new(NodeId(u32::MAX))),
        ]
        .into(),
    ));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    OptimizeGraph::default()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    assert_eq!(scene.roots, [NodeId(0)]);
    let vrm = scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("hips"), Some(NodeId(0)));
    assert_eq!(vrm.human_bone("leftEye"), None);
    scene.validate().unwrap();
}

#[test]
fn keeps_explicit_placement_lists_and_their_node_scope() {
    for authored in [
        Vec::new(),
        vec![
            translate(3.0),
            AuthoredTransform::Matrix(translate(-2.0).to_matrix()),
        ],
    ] {
        let mut scene = point_scene();
        let root = add_node(&mut scene, None, translate(2.0));
        let instanced = add_node(&mut scene, Some(root), translate(1000.0));
        let ordinary = add_node(&mut scene, Some(instanced), translate(-1000.0));
        add_node(&mut scene, Some(root), AuthoredTransform::IDENTITY);
        attach(&mut scene, root);
        let instanced_placement = attach(&mut scene, instanced);
        scene[instanced_placement].instance_transforms = Some(authored.clone());
        let ordinary_placement = attach(&mut scene, ordinary);
        let worlds = placement_worlds(&scene);
        let bounds = scene.compute_bounds().unwrap();
        assert_eq!(bounds.max.x < 1000.0, authored.is_empty());

        optimize(&mut scene, OptimizeGraph::default());

        assert_eq!(scene.nodes.len(), 3);
        assert_eq!(scene[instanced].mesh_instances, [instanced_placement]);
        assert_eq!(
            scene[instanced_placement].instance_transforms,
            Some(authored)
        );
        assert_eq!(scene[ordinary].mesh_instances, [ordinary_placement]);
        assert_eq!(scene[ordinary_placement].instance_transforms, None);
        assert_eq!(placement_worlds(&scene), worlds);
        assert_eq!(scene.compute_bounds(), Some(bounds));
    }
}

#[test]
fn preserves_metadata_and_optionally_preserves_named_nodes() {
    let mut scene = point_scene();
    let root = add_node(&mut scene, None, translate(2.0));
    let named = add_node(&mut scene, Some(root), translate(3.0));
    scene[named].name = Some("mount".into());
    let mesh = add_node(&mut scene, Some(named), translate(5.0));
    attach(&mut scene, mesh);
    let tagged = add_node(&mut scene, Some(root), translate(7.0));
    scene[tagged]
        .metadata
        .insert("purpose".into(), MetadataValue::String("probe".into()));
    let bounds = scene.compute_bounds().unwrap();
    let original = scene.clone();

    for preserve_named_nodes in [false, true] {
        let mut scene = original.clone();
        let pass = if preserve_named_nodes {
            OptimizeGraph::default().with_preserve_named_nodes(preserve_named_nodes)
        } else {
            OptimizeGraph::default()
        };
        optimize(&mut scene, pass);
        assert_eq!(scene.nodes.len(), 2 + usize::from(preserve_named_nodes));
        assert_eq!(
            scene
                .nodes
                .iter()
                .any(|node| node.name.as_deref() == Some("mount")),
            preserve_named_nodes
        );
        assert_eq!(
            scene.nodes.last().unwrap().metadata,
            original[tagged].metadata
        );
        assert_eq!(scene.compute_bounds(), Some(bounds));
    }
}

#[test]
fn retains_edges_when_composition_would_overflow_or_round_world_coordinates() {
    for [root_transform, bridge_transform, leaf_transform] in [
        [
            trs([0.0; 3], [f32::MIN_POSITIVE, 1.0, 1.0]),
            trs([0.0; 3], [f32::MAX, 1.0, 1.0]),
            trs([0.0; 3], [2.0, 1.0, 1.0]),
        ],
        [
            translate(33_554_432.0),
            translate(-33_554_432.0),
            translate(1.0),
        ],
    ] {
        let mut scene = point_scene();
        let root = add_node(&mut scene, None, root_transform);
        scene[root]
            .metadata
            .insert("anchor".into(), MetadataValue::Bool(true));
        let bridge = add_node(&mut scene, Some(root), bridge_transform);
        let leaf = add_node(&mut scene, Some(bridge), leaf_transform);
        let placement = attach(&mut scene, leaf);
        let worlds = placement_worlds(&scene);
        let bounds = scene.compute_bounds().unwrap();

        optimize(&mut scene, OptimizeGraph::default());

        assert_eq!(scene.nodes.len(), 2);
        assert_eq!(scene[bridge].parent, Some(root));
        assert_eq!(scene[bridge].transform, bridge_transform);
        assert_eq!(scene[placement].node, bridge);
        assert_eq!(
            scene[placement].instance_transforms,
            Some(vec![leaf_transform])
        );
        assert_eq!(placement_worlds(&scene), worlds);
        assert_eq!(scene.compute_bounds(), Some(bounds));
    }
}

#[test]
fn keeps_decomposable_local_transforms_when_their_product_has_shear() {
    let mut scene = point_scene();
    let parent_transform = trs([0.0; 3], [2.0, 1.0, 1.0]);
    let parent = add_node(&mut scene, None, parent_transform);
    let (sin, cos) = std::f32::consts::FRAC_PI_8.sin_cos();
    let child_transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::from_xyzw(0.0, 0.0, sin, cos),
        scale: Vec3::ONE,
    };
    let child = add_node(&mut scene, Some(parent), child_transform);
    let placement = attach(&mut scene, child);
    let worlds = placement_worlds(&scene);
    assert!(!worlds[0][0].is_trs_decomposable());

    optimize(&mut scene, OptimizeGraph::default());

    assert_eq!(scene[parent].transform, parent_transform);
    assert_eq!(scene[parent].children, vec![child]);
    assert_eq!(scene[child].transform, child_transform);
    assert_eq!(scene[placement].node, child);
    assert_eq!(placement_worlds(&scene), worlds);
}

#[test]
fn opaque_pointer_skips_compaction_and_reports_a_diagnostic() {
    let mut scene = point_scene();
    add_node(&mut scene, None, translate(37.0));
    let attached = add_node(&mut scene, None, translate(2.0));
    attach(&mut scene, attached);
    scene.animations.push({
        let mut clip = AnimationClip::default();
        clip.channels = vec![channel(
            AnimationTarget::Pointer("/nodes/1/translation".into()),
            AnimationValues::Vec3(vec![[3.0, 0.0, 0.0]]),
        )];
        clip
    });
    let original = scene.clone();

    let diagnostics = Pipeline::new()
        .with(OptimizeGraph::default())
        .run(&mut scene)
        .unwrap();

    assert_eq!(scene, original);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].pass, "optimize_graph");
    assert!(diagnostics[0].message.contains("opaque animation targets"));
}

#[test]
fn preserves_visibility_boundaries_and_remaps_visibility_animation() {
    let mut scene = point_scene();
    let discarded = add_node(&mut scene, None, AuthoredTransform::IDENTITY);
    let hidden = add_node(&mut scene, None, translate(4.0));
    scene[hidden].visible = false;
    let child = add_node(&mut scene, Some(hidden), translate(1.0));
    let leaf = add_node(&mut scene, Some(child), translate(2.0));
    let hidden_draw = attach(&mut scene, leaf);
    let wrapper = add_node(&mut scene, None, translate(8.0));
    let animated = add_node(&mut scene, Some(wrapper), translate(16.0));
    let leaf = add_node(&mut scene, Some(animated), translate(32.0));
    let animated_draw = attach(&mut scene, leaf);
    let text = format!(
        "/nodes/{}/extensions/KHR_node_visibility/visible",
        animated.0
    );
    let original_pointer = GltfAnimationPointer::parse(&text).unwrap();
    let values = AnimationValues::Bool(vec![false]);
    let clip = scene.add_animation(AnimationClip::new(
        0.0,
        vec![channel(AnimationTarget::Pointer(text), values.clone())],
    ));
    let worlds = placement_worlds(&scene);
    let mut ctx = PassContext::new().with_arena_remap(&scene);

    Pipeline::new()
        .with(OptimizeGraph::default())
        .run_with(&mut scene, &mut ctx)
        .unwrap();

    assert!(ctx.diagnostics().is_empty());
    assert_eq!(placement_worlds(&scene), worlds);
    let remap = ctx.arena_remap().unwrap();
    assert_eq!(remap.node(discarded), Some(None));
    assert_eq!(remap.node(wrapper), Some(None));
    let [hidden, child, animated] =
        [hidden, child, animated].map(|id| remap.node(id).flatten().unwrap());
    assert!(!scene[hidden].visible);
    assert!(scene[child].visible);
    assert_eq!(scene[child].parent, Some(hidden));
    assert!(!scene.is_node_visible(scene[hidden_draw].node));
    assert!(scene.is_node_visible(scene[animated_draw].node));

    let expected = format!(
        "/nodes/{}/extensions/KHR_node_visibility/visible",
        animated.0
    );
    let channel = &scene[clip].channels[0];
    assert_eq!(channel.values, values);
    let rewritten = remap.animation_pointer(original_pointer).flatten().unwrap();
    assert_eq!(rewritten.to_string(), expected);
    assert_eq!(channel.target, AnimationTarget::Pointer(expected));
    scene[animated].visible = false;
    assert!(!scene.is_node_visible(scene[animated_draw].node));
}

#[test]
fn cancellation_and_invalid_attachment_leave_the_graph_intact() {
    let mut scene = point_scene();
    add_node(&mut scene, None, AuthoredTransform::IDENTITY);
    let attached = add_node(&mut scene, None, translate(2.0));
    let placement = attach(&mut scene, attached);
    let original = scene.clone();
    let cancelled = baozi_core::CancellationToken::new();
    cancelled.cancel();
    let error = OptimizeGraph::default()
        .run(
            &mut scene,
            &mut PassContext::new().with_cancellation(cancelled.clone()),
        )
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);

    scene[attached].mesh_instances.push(placement);
    let invalid = scene.clone();
    assert!(
        OptimizeGraph::default()
            .run(&mut scene, &mut PassContext::default())
            .is_err()
    );
    assert_eq!(scene, invalid);
}

#[test]
fn collapses_deep_chains_iteratively() {
    let mut scene = point_scene();
    let mut parent = None;
    for _ in 0..4096 {
        parent = Some(add_node(&mut scene, parent, translate(1.0)));
    }
    attach(&mut scene, parent.unwrap());
    let bounds = scene.compute_bounds().unwrap();

    optimize(&mut scene, OptimizeGraph::default());

    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(
        scene[NodeId(0)].transform.to_matrix(),
        translate(4096.0).to_matrix()
    );
    assert_eq!(scene.compute_bounds(), Some(bounds));
}
