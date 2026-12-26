use std::f32::consts::{FRAC_PI_2, PI};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationMarker, AnimationTarget,
    AnimationValues, AuthoredTransform, EulerOrder, InfluenceRows, LogicalMesh, Mat4, Node,
    Primitive, Quat, Scene, Skin, TopologyKind, Vec3,
};
use baozi_postprocess::{
    BakeEulerRotations, ClipSelector, ClipSplitSpec, IntermediateJointPolicy, PassContext,
    PassStage, Pipeline, PostProcessFlags, ReorderSkinPalette, SanitizeAnimations,
    SplitAnimationClips,
};

fn trs_node(name: &str, t: Vec3) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation: t,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

#[test]
fn bake_euler_rotations_lowers_all_four_interpolations_with_hemisphere_alignment() {
    let mut scene = Scene::default();
    let n0 = scene.add_root_node(trs_node("step", Vec3::ZERO));
    let n1 = scene.add_root_node(trs_node("linear_multi", Vec3::ZERO));
    let n2 = scene.add_root_node(trs_node("cubic", Vec3::ZERO));
    let n3 = scene.add_root_node(trs_node("bezier", Vec3::ZERO));

    let clip = AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n0,
                    order: EulerOrder::Zyx,
                },
                AnimationInterpolation::Step,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [FRAC_PI_2, 0.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n1,
                    order: EulerOrder::Xyz,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [PI * 1.5, PI * 0.75, FRAC_PI_2]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n2,
                    order: EulerOrder::Yxz,
                },
                AnimationInterpolation::CubicSpline,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![
                    [0.0; 3],
                    [0.0, 0.0, 0.0],
                    [1.0, 0.5, 0.0],
                    [0.5, 1.0, 0.25],
                    [1.2, 0.8, 0.4],
                    [0.0; 3],
                ]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n3,
                    order: EulerOrder::Zxy,
                },
                AnimationInterpolation::Bezier,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![
                    [0.0; 3],
                    [0.0, 0.0, 0.0],
                    [0.4, 0.1, 0.0],
                    [0.8, 0.6, 0.2],
                    [1.0, 1.0, 0.5],
                    [1.0, 1.0, 0.5],
                ]),
            ),
        ],
    );
    scene.animations.push(clip);
    scene.validate().unwrap();

    let stats = BakeEulerRotations::default()
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
    assert_eq!(stats.channels_baked, 4);
    assert!(stats.keys_generated > 8);

    for (idx, channel) in scene.animations[0].channels.iter().enumerate() {
        assert!(matches!(channel.target, AnimationTarget::NodeRotation(_)));
        let expected_interp = if idx == 0 {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        assert_eq!(channel.interpolation, expected_interp);
        let AnimationValues::Quat(quats) = &channel.values else {
            panic!("expected quaternion samples");
        };
        for pair in quats.windows(2) {
            let dot: f64 = pair[0]
                .into_iter()
                .zip(pair[1])
                .map(|(a, b)| f64::from(a) * f64::from(b))
                .sum();
            assert!(dot >= 0.0, "channel {idx} flipped hemisphere: dot={dot}");
        }
        for &q in quats {
            let len: f64 = q
                .into_iter()
                .map(|v| f64::from(v).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!((len - 1.0).abs() < 1e-5, "non-unit quat len={len}");
        }
    }
}

#[test]
fn sanitize_animations_repairs_negative_unsorted_colliding_nonunit_flipped_and_markers() {
    let mut scene = Scene::default();
    let node = scene.add_root_node(trs_node("root", Vec3::ZERO));

    // Unvalidated dirty clip: negative times, out-of-order, colliding keys, non-unit & flipped quats, zero quat, dirty markers.
    let mut clip = AnimationClip::new(
        0.5, // stale too-small duration
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(node),
            AnimationInterpolation::Linear,
            vec![0.5, -0.5, 0.5 + 1e-8, 1.0],
            AnimationValues::Quat(vec![
                [0.0, 0.0, 0.0, -2.0], // non-unit & opposite hemisphere
                [0.0, 0.0, 0.0, 3.0],  // t = -0.5 -> shifted to 0.0
                [0.0, 0.0, 0.0, 0.0],  // zero quat colliding at t = 0.5 -> 1.0
                [0.0, 2.0, 0.0, 2.0],  // non-unit 90 deg Y
            ]),
        )],
    );
    clip.markers = vec![
        AnimationMarker::new("StepB", 0.75),
        AnimationMarker::new("", 0.2), // invalid empty name
        AnimationMarker::new("StepA", -0.5),
        AnimationMarker::new("StepA", -0.5), // duplicate
        AnimationMarker::new("Overrun", 0.9).with_duration(5.0),
    ];
    scene.animations.push(clip);

    let stats = SanitizeAnimations::default()
        .with_min_key_interval_sec(1e-6)
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();

    assert_eq!(stats.clips_modified, 1);
    assert_eq!(stats.channels_reordered, 1);
    assert_eq!(stats.keys_merged, 1);
    assert!(stats.quaternions_normalized >= 3);
    assert!(stats.markers_repaired >= 3);

    let clip = &scene.animations[0];
    assert!((clip.duration - 1.5).abs() < 1e-9);
    assert_eq!(clip.channels[0].timestamps.len(), 3);
    assert_eq!(clip.channels[0].timestamps[0], 0.0);
    assert!((clip.channels[0].timestamps[2] - 1.5).abs() < 1e-9);
    assert_eq!(clip.markers.len(), 3);
    assert_eq!(clip.markers[0].name, "StepA");
    assert_eq!(clip.markers[0].time, 0.0);
    assert_eq!(clip.markers[1].name, "StepB");
    assert!((clip.markers[1].time - 1.25).abs() < 1e-9);
    assert_eq!(clip.markers[2].name, "Overrun");
    assert!(
        (clip.markers[2].time + clip.markers[2].duration.unwrap() - clip.duration).abs() < 1e-9
    );
}

#[test]
fn split_animation_clips_preserves_linear_hermite_bezier_and_markers() {
    let mut scene = Scene::default();
    let n_lin = scene.add_root_node(trs_node("lin", Vec3::ZERO));
    let n_cub = scene.add_root_node(trs_node("cub", Vec3::ZERO));
    let n_bez = scene.add_root_node(trs_node("bez", Vec3::ZERO));

    let mut clip = AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(n_lin),
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [2.0, 4.0, 6.0]]),
            ),
            // f(t) = t^2 over [0, 2]: f(0)=0, f'(0)=0; f(2)=4, f'(2)=4
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(n_cub),
                AnimationInterpolation::CubicSpline,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [4.0, 0.0, 0.0],
                    [4.0, 0.0, 0.0],
                    [4.0, 0.0, 0.0],
                ]),
            ),
            // Cubic Bezier over [0, 2] with control points 0, 1, 3, 4 -> linear-ish symmetric curve
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(n_bez),
                AnimationInterpolation::Bezier,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [1.0, 2.0, 0.0],
                    [3.0, 2.0, 0.0],
                    [4.0, 0.0, 0.0],
                    [4.0, 0.0, 0.0],
                ]),
            ),
        ],
    );
    clip.name = Some("AllTakes".into());
    clip.markers = vec![
        AnimationMarker::new("IdleEnd", 0.4),
        AnimationMarker::new("WalkFoot", 0.75),
        AnimationMarker::new("AttackWindow", 0.8).with_duration(0.6),
        AnimationMarker::new("RunFoot", 1.8),
    ];
    scene.animations.push(clip);
    scene.validate().unwrap();

    let split = SplitAnimationClips::new(vec![
        ClipSplitSpec::new(ClipSelector::Name("AllTakes".into()), "MidSlice", 0.5, 1.5),
        ClipSplitSpec::from_frames(ClipSelector::Index(0), "TailSlice", 45.0, 60.0, 30.0),
    ]);
    let stats = split
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
    assert_eq!(stats.clips_created, 2);
    assert_eq!(stats.source_clips_removed, 1);
    assert_eq!(scene.animations.len(), 2);

    let mid = &scene.animations[0];
    assert_eq!(mid.name.as_deref(), Some("MidSlice"));
    assert!((mid.duration - 1.0).abs() < 1e-9);

    // Check linear slice endpoints: at t=0.5 -> (0.5, 1.0, 1.5), at t=1.5 -> (1.5, 3.0, 4.5)
    let AnimationValues::Vec3(lin_vals) = &mid.channels[0].values else {
        panic!("expected vec3");
    };
    assert!((lin_vals[0][0] - 0.5).abs() < 1e-5);
    assert!((lin_vals[1][2] - 4.5).abs() < 1e-5);

    // Check Hermite slice: f(0.5) = 0.25, f'(0.5) = 1.0; f(1.5) = 2.25, f'(1.5) = 3.0!
    let AnimationValues::Vec3(cub_vals) = &mid.channels[1].values else {
        panic!("expected vec3");
    };
    assert!((cub_vals[1][0] - 0.25).abs() < 1e-5);
    assert!((cub_vals[2][0] - 1.0).abs() < 1e-5);
    assert!((cub_vals[3][0] - 3.0).abs() < 1e-5);
    assert!((cub_vals[4][0] - 2.25).abs() < 1e-5);

    // Check Bezier slice endpoints match exact original Bezier curve at u=0.25 and u=0.75:
    // y(u) = 3(1-u)^2 u * 2 + 3(1-u) u^2 * 2 = 6 u (1 - u): at u=0.25 -> 1.125, at u=0.75 -> 1.125
    let AnimationValues::Vec3(bez_vals) = &mid.channels[2].values else {
        panic!("expected vec3");
    };
    assert!((bez_vals[1][1] - 1.125).abs() < 1e-5);
    assert!((bez_vals[4][1] - 1.125).abs() < 1e-5);

    // Check markers sliced and rebased onto [0, 1.0]: WalkFoot at 0.25, AttackWindow at [0.3, 0.9]
    assert_eq!(mid.markers.len(), 2);
    assert_eq!(mid.markers[0].name, "WalkFoot");
    assert!((mid.markers[0].time - 0.25).abs() < 1e-9);
    assert_eq!(mid.markers[1].name, "AttackWindow");
    assert!((mid.markers[1].time - 0.3).abs() < 1e-9);
    assert!((mid.markers[1].duration.unwrap() - 0.6).abs() < 1e-9);
}

#[test]
fn reorder_skin_palette_enforces_dfs_promotes_intermediates_and_forks_shared_meshes() {
    let mut scene = Scene::default();
    let root = scene.add_root_node(trs_node("root", Vec3::ZERO));
    let mid = scene
        .add_child_node(root, trs_node("static_mid", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let child_a = scene
        .add_child_node(mid, trs_node("child_a", Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    let child_b = scene
        .add_child_node(root, trs_node("child_b", Vec3::new(-1.0, 0.0, 0.0)))
        .unwrap();

    // Skin 0 has reversed order [child_a, child_b, root] AND skips intermediate `mid`.
    let skin0 = scene.add_skin(Skin::new(
        vec![child_a, child_b, root],
        vec![Mat4::IDENTITY; 3],
    ));
    // Skin 1 has different order [child_b, root, child_a] sharing the SAME LogicalMesh!
    let skin1 = scene.add_skin(Skin::new(
        vec![child_b, root, child_a],
        vec![Mat4::IDENTITY; 3],
    ));

    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    prim.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0, 1, 2], // points to [child_a, child_b, root] for skin0 and [child_b, root, child_a] for skin1
        vec![1.0, 1.0, 1.0],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![prim]));
    let inst0 = scene.add_mesh_instance(root, mesh).unwrap();
    let inst1 = scene.add_mesh_instance(root, mesh).unwrap();
    scene[inst0].skin = Some(skin0);
    scene[inst1].skin = Some(skin1);
    scene.validate().unwrap();

    let stats = ReorderSkinPalette::default()
        .with_intermediates(IntermediateJointPolicy::PromoteToJoints)
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();

    assert_eq!(stats.skins_reordered, 2);
    assert_eq!(stats.intermediates_promoted, 2); // `mid` promoted into both skins
    assert_eq!(stats.meshes_cloned, 1); // shared LogicalMesh cleanly forked!
    assert_ne!(scene[inst0].mesh, scene[inst1].mesh);

    // Verify strict parent < child DFS order on both skins AND verify vertex -> NodeId mapping invariant!
    for (inst, expected_nodes) in [
        (inst0, [child_a, child_b, root]),
        (inst1, [child_b, root, child_a]),
    ] {
        let skin = &scene[scene[inst].skin.unwrap()];
        assert_eq!(skin.joints.len(), 4);
        assert_eq!(skin.joints[0], root);
        for (slot, &joint) in skin.joints.iter().enumerate() {
            if let Some(parent) = scene[joint].parent
                && let Some(p_slot) = skin.joints.iter().position(|&n| n == parent)
            {
                assert!(p_slot < slot, "parent {p_slot} must precede child {slot}");
            }
        }
        let rows = scene[scene[inst].mesh].primitives[0]
            .influences
            .as_ref()
            .unwrap();
        for (v, expected_node) in expected_nodes.into_iter().enumerate() {
            let (joints, _) = rows.row(v).unwrap();
            assert_eq!(skin.joints[joints[0] as usize], expected_node);
        }
    }

    // Also verify Pipeline integration with PassStage::Animation and flags!
    let mut pipe_scene = Scene::default();
    let n = pipe_scene.add_root_node(trs_node("n", Vec3::ZERO));
    pipe_scene.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeEulerRotation {
                node: n,
                order: EulerOrder::Xyz,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [0.5, 0.25, 0.1]]),
        )],
    ));
    Pipeline::from_flags(
        PostProcessFlags::SANITIZE_ANIMATIONS
            | PostProcessFlags::BAKE_EULER_ROTATIONS
            | PostProcessFlags::REORDER_SKIN_PALETTE
            | PostProcessFlags::NORMALIZE_VRM,
    )
    .with_stage(PassStage::Animation, SplitAnimationClips::default())
    .run(&mut pipe_scene)
    .unwrap();
    assert!(matches!(
        pipe_scene.animations[0].channels[0].target,
        AnimationTarget::NodeRotation(_)
    ));
}

#[test]
fn dense_markers_keep_first_equivalent_event_and_stable_order() {
    let mut scene = Scene::new();
    let mut clip = AnimationClip::new(2., vec![]);
    let mut expected = Vec::new();
    for i in 0..2000 {
        let mut marker = AnimationMarker::new("sync", 1.);
        marker
            .metadata
            .insert("id".into(), baozi_core::MetadataValue::Int(i));
        expected.push(marker);
    }
    clip.markers = expected.clone();
    clip.markers.extend(expected.iter().rev().cloned());
    for time in [1.125, 1.25] {
        let mut marker = expected[0].clone();
        marker.time = time;
        clip.markers.push(marker);
    }
    expected.push(clip.markers.last().unwrap().clone());
    scene.animations.push(clip);
    SanitizeAnimations::default()
        .with_min_key_interval_sec(0.125)
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene.animations[0].markers, expected);
}
