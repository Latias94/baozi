use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::OnceLock,
};

use baozi_core::{
    Aabb, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, CancellationToken, InfluenceRows,
    LogicalMesh, Mat4, MeshId, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Node,
    Primitive, Quat, Scene, Skin, TangentAttribute, TangentBasis, TopologyKind, TypedAttribute,
    Vec3,
};
use baozi_eval::{
    ContactAuditConfig, EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, WidePose,
    analyze_scene_contacts,
};

struct PrepAllocator;

#[global_allocator]
static ALLOCATOR: PrepAllocator = PrepAllocator;

thread_local! {
    static CANCEL_AT_ALLOCATION: Cell<Option<(usize, &'static CancellationToken)>> = const { Cell::new(None) };
}

// SAFETY: The allocation and deallocation requests are forwarded unchanged to System.
unsafe impl GlobalAlloc for PrepAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: GlobalAlloc's caller supplies a valid layout.
        let ptr = unsafe { System.alloc(layout) };
        let _ = CANCEL_AT_ALLOCATION.try_with(|trigger| {
            if let Some((bytes, cancel)) = trigger.get()
                && bytes == layout.size()
            {
                trigger.set(None);
                cancel.cancel();
            }
        });
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The allocation came from System with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

fn assert_cancelled_during_allocation<T>(
    token: &'static OnceLock<CancellationToken>,
    bytes: usize,
    prepare: impl FnOnce(&'static CancellationToken) -> Result<T, EvalError>,
) {
    let token = token.get_or_init(CancellationToken::new);
    assert!(!token.is_cancelled());
    CANCEL_AT_ALLOCATION.set(Some((bytes, token)));
    let result = prepare(token);
    CANCEL_AT_ALLOCATION.set(None);
    assert!(
        token.is_cancelled(),
        "preparation allocation was not observed"
    );
    assert_eq!(result.err(), Some(EvalError::Cancelled));
}

#[test]
fn cancellation_during_wide_pose_setup_preempts_hierarchy_errors() {
    let mut scene = Scene::new();
    for _ in 0..2049 {
        scene.add_root_node(Node::new());
    }
    // Narrow pose sampling skips duplicate roots. Wide pose preparation rejects them.
    scene.roots.push(scene.roots[0]);
    let pose = ScenePose::from_rest(&scene).unwrap();
    assert!(matches!(
        WidePose::new(&scene, &pose, None),
        Err(EvalError::InvalidData("invalid wide node hierarchy"))
    ));

    static CANCEL: OnceLock<CancellationToken> = OnceLock::new();
    assert_cancelled_during_allocation(
        &CANCEL,
        scene.nodes.len() * size_of::<[[f64; 4]; 4]>(),
        |cancel| WidePose::new(&scene, &pose, Some(cancel)),
    );
}

#[test]
fn cancellation_during_rest_pose_setup_preempts_mesh_reference_errors() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(Vec::new()));
    for _ in 0..2049 {
        scene.add_mesh_instance(root, mesh).unwrap();
    }
    scene.mesh_instances[0].mesh = MeshId(u32::MAX);
    assert_eq!(
        ScenePose::from_rest(&scene).err(),
        Some(EvalError::InvalidData(
            "mesh instance references an unknown mesh"
        ))
    );

    static CANCEL: OnceLock<CancellationToken> = OnceLock::new();
    assert_cancelled_during_allocation(
        &CANCEL,
        scene.mesh_instances.len() * size_of::<Vec<f32>>(),
        |cancel| {
            SceneEvaluator::new().evaluate_rest_with_cancellation(
                &scene,
                &mut ScenePose::default(),
                Some(cancel),
            )
        },
    );
}

#[test]
fn rest_contact_reaches_cancellable_wide_setup_without_narrow_worlds() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let triangle = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
    scene.add_mesh_instance(root, mesh).unwrap();
    let mut scaled = Node::new();
    scaled.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(1e30, 1.0, 1.0),
    };
    let scaled_root = scene.add_root_node(scaled.clone());
    scene.add_child_node(scaled_root, scaled).unwrap();
    for _ in 0..2048 {
        scene.add_child_node(root, Node::new()).unwrap();
    }
    assert_eq!(
        ScenePose::from_rest(&scene).err(),
        Some(EvalError::NonFinite("world transform"))
    );

    let config = ContactAuditConfig::default();
    static CANCEL: OnceLock<CancellationToken> = OnceLock::new();
    assert_cancelled_during_allocation(
        &CANCEL,
        scene.nodes.len() * size_of::<[[f64; 4]; 4]>(),
        |cancel| analyze_scene_contacts(&scene, &config, Some(cancel)),
    );
    let analysis = analyze_scene_contacts(&scene, &config, None).unwrap();
    assert_eq!(analysis.report.body_count, 1);
}

fn translation(value: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: value.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn translated_node(value: [f32; 3]) -> Node {
    let mut node = Node::new();
    node.transform = translation(value);
    node
}

fn points(positions: Vec<[f32; 3]>) -> Primitive {
    Primitive::new(TopologyKind::Points, positions.into())
}

fn framed_points(positions: Vec<[f32; 3]>) -> Primitive {
    let count = positions.len();
    let mut primitive = points(positions);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; count],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, -1.0]; count],
        TangentBasis::SignInW,
    ));
    primitive
}

fn sparse(index: u32, value: [f32; 3]) -> MorphDelta {
    MorphDelta::Sparse {
        indices: vec![index],
        values: vec![value],
    }
}

fn assert_close<const N: usize>(actual: [f32; N], expected: [f32; N]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }
}

#[test]
fn blends_dense_and_sparse_relative_and_absolute_morphs_against_the_base() {
    let mut primitive = framed_points(vec![[2.0, 0.0, 0.0], [4.0, 1.0, 0.0]]);
    primitive.morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![
                [2.0, 0.0, 0.0],
                [0.0, 4.0, 0.0],
            ])))
            .with_normals(Some(sparse(1, [0.0, 2.0, 0.0])))
            .with_tangents(Some(MorphDelta::Dense(vec![
                [0.0, 2.0, 0.0],
                [0.0, 0.0, 2.0],
            ]))),
        MorphTargetDeltas::default()
            .with_positions(Some(sparse(0, [10.0, 0.0, 0.0])))
            .with_normals(Some(MorphDelta::Dense(vec![
                [0.0, 1.0, 1.0],
                [0.0, 0.0, 3.0],
            ])))
            .with_tangents(Some(sparse(0, [3.0, 0.0, 0.0]))),
    ];
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets = vec![
        MorphTargetInfo::default(),
        MorphTargetInfo::default().with_mode(MorphMode::Absolute),
    ];
    mesh.default_morph_weights = vec![0.5, 0.0];
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index: 1,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )],
    ));
    scene.validate().unwrap();
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[3.0, 0.0, 0.0], [4.0, 3.0, 0.0]]);
    let buffers = (
        out.positions.as_ptr(),
        out.normals().unwrap().as_ptr(),
        out.tangents().unwrap().as_ptr(),
    );

    eval.evaluate_clip(&scene, clip, 0.5, &mut pose).unwrap();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[7.0, 0.0, 0.0], [4.0, 3.0, 0.0]]);
    let normals = out.normals().unwrap();
    let tangents = out.tangents().unwrap();
    assert_eq!(
        (out.positions.as_ptr(), normals.as_ptr(), tangents.as_ptr()),
        buffers
    );
    let inv_root_5 = 1.0 / 5.0_f32.sqrt();
    for &normal in normals {
        assert_close(normal, [0.0, inv_root_5, 2.0 * inv_root_5]);
    }
    let len = 30.0_f32.sqrt();
    assert_close(tangents[0], [5.0 / len, 2.0 / len, -1.0 / len, -1.0]);
    assert_close(tangents[1], [5.0 / len, -2.0 / len, 1.0 / len, -1.0]);
}

#[test]
fn mixed_primitives_reuse_direction_buffers_after_unframed_draws() {
    let framed = framed_points(vec![[0.0; 3], [1.0, 0.0, 0.0]]);
    let unframed = Primitive::new(TopologyKind::Points, framed.positions.clone());
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![framed, unframed]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let evaluator = SceneEvaluator::new();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut output = EvaluatedPrimitive::default();

    evaluator
        .deform_primitive(&scene, &pose, instance, 0, &mut output)
        .unwrap();
    let normals = output.normals().unwrap().as_ptr();
    let tangents = output.tangents().unwrap().as_ptr();
    evaluator
        .deform_primitive(&scene, &pose, instance, 1, &mut output)
        .unwrap();
    assert!(output.take_normals().is_none());
    assert!(output.take_tangents().is_none());
    evaluator
        .deform_primitive(&scene, &pose, instance, 0, &mut output)
        .unwrap();
    let moved_normals = output.take_normals().unwrap();
    let moved_tangents = output.take_tangents().unwrap();
    assert_eq!(moved_normals.as_ptr(), normals);
    assert_eq!(moved_tangents.as_ptr(), tangents);
}

#[test]
fn conjugates_each_skinned_placement_with_raw_weights_and_rigid_fallback_rows() {
    let mut scene = Scene::new();
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: [10.0, 0.0, 0.0].into(),
        rotation: Quat::IDENTITY,
        scale: [2.0, 1.0, 1.0].into(),
    };
    let node = scene.add_root_node(node);
    let joint_a = scene.add_root_node(translated_node([4.0, 0.0, 0.0]));
    let joint_b = scene.add_root_node(translated_node([0.0, 6.0, 0.0]));
    let skin = scene.add_skin(Skin::new(
        vec![joint_a, joint_b],
        vec![translation([1.0, 2.0, 0.0]).to_matrix(), Mat4::IDENTITY],
    ));
    let mut primitive = framed_points(vec![[2.0, 4.0, 0.0], [1.0, 1.0, 0.0], [3.0, 1.0, 0.0]]);
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 2, 2, 3],
        vec![0, 1, 0],
        vec![0.25, 0.25, 0.0],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![
        primitive,
        framed_points(vec![[0.0; 3]]),
    ]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(
        out.positions,
        [[2.25, 4.0, 0.0], [12.0, 1.0, 0.0], [16.0, 1.0, 0.0]]
    );

    scene[instance].instance_transforms = Some(vec![
        translation([2.0, 0.0, 0.0]),
        AuthoredTransform::Matrix(Mat4::from([
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 3.0, 0.0, 1.0],
        ])),
    ]);
    scene.validate().unwrap();
    pose.reset_to_rest(&scene).unwrap();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(
        out.positions,
        [[4.25, 4.0, 0.0], [16.0, 1.0, 0.0], [20.0, 1.0, 0.0]]
    );
    eval.deform_primitive_at(&scene, &pose, instance, 1, 0, &mut out)
        .unwrap();
    assert_eq!(
        out.positions,
        [[14.0, 0.125, 0.0], [14.0, 4.0, 0.0], [14.0, 6.0, 0.0]]
    );
    assert!(out.reflected_placement);
    assert_eq!(out.normals().unwrap(), &[[0.0, 0.0, 1.0]; 3]);
    assert_eq!(out.tangents().unwrap(), &[[0.0, 1.0, 0.0, 1.0]; 3]);
    eval.deform_primitive_at(&scene, &pose, instance, 1, 1, &mut out)
        .unwrap();
    assert!(out.reflected_placement);
    assert_eq!(out.positions, [[12.0, 3.0, 0.0]]);
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        Some(Aabb::from([[4.25, 0.0, 0.0], [20.0, 6.0, 0.0]]))
    );

    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(joint_a),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[4.0, 0.0, 0.0], [8.0, 0.0, 0.0]]),
        )],
    ));
    eval.evaluate_clip(&scene, clip, 1.0, &mut pose).unwrap();
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        Some(Aabb::from([[5.25, 0.0, 0.0], [20.0, 6.0, 0.0]]))
    );
}

#[test]
fn keeps_surviving_frame_directions_under_a_singular_transform() {
    let mut scene = Scene::new();
    let mut node = Node::new();
    let tiny = f32::MIN_POSITIVE;
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: [tiny, tiny, 0.0].into(),
    };
    let node = scene.add_root_node(node);
    let mut primitive = framed_points(vec![[1.0, 1.0, 1.0], [0.0; 3]]);
    primitive.tangents.as_mut().unwrap().values[1] = [0.0, 0.0, 1.0, -1.0];
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    SceneEvaluator::new()
        .deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[tiny, tiny, 0.0], [0.0; 3]]);
    assert_eq!(out.normals().unwrap(), [[0.0, 0.0, 1.0]; 2]);
    assert_eq!(out.tangents().unwrap(), [[1.0, 0.0, 0.0, -1.0], [0.0; 4]]);
}

#[test]
fn bounds_cover_all_instances_and_placements_at_the_sampled_pose() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(translated_node([2.0, 0.0, 0.0]));
    let other_node = scene.add_root_node(translated_node([-3.0, 0.0, 0.0]));
    let mut primitive = framed_points(vec![[0.0; 3], [1.0, 1.0, 0.0]]);
    primitive
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(sparse(1, [2.0, 2.0, 0.0]))));
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let mesh = scene.add_mesh(mesh);
    scene.add_mesh_instance(other_node, mesh).unwrap();
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        translation([5.0, -2.0, 0.0]),
    ]);
    scene.add_mesh(LogicalMesh::new(vec![points(vec![[100.0; 3]])]));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(node),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[2.0, 0.0, 0.0], [6.0, 0.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance,
                    target_index: 0,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0, 1.0]),
            ),
        ],
    ));
    scene.validate().unwrap();
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut scratch = EvaluatedPrimitive::default();
    eval.deform_primitive_at(&scene, &pose, instance, 0, 0, &mut scratch)
        .unwrap();
    assert!(scratch.normals().is_some());
    assert!(scratch.tangents().is_some());
    scratch.positions.reserve(8);
    let buffer = scratch.positions.as_ptr();
    let rest = eval
        .compute_animated_bounds_with_scratch(&scene, &pose, &mut scratch)
        .unwrap();
    assert_eq!(rest, Some(Aabb::from([[-3.0, -2.0, 0.0], [8.0, 1.0, 0.0]])));
    assert_eq!(rest, scene.compute_bounds());
    assert!(scratch.normals().is_none());
    assert!(scratch.tangents().is_none());

    eval.evaluate_clip(&scene, clip, 0.5, &mut pose).unwrap();
    let animated = eval
        .compute_animated_bounds_with_scratch(&scene, &pose, &mut scratch)
        .unwrap();
    assert_eq!(
        animated,
        Some(Aabb::from([[-3.0, -2.0, 0.0], [11.0, 2.0, 0.0]]))
    );
    assert_eq!(scratch.positions.as_ptr(), buffer);
}

#[test]
fn accumulates_f32_morphs_before_applying_the_world_transform() {
    let mut scene = Scene::new();
    let large = 16_777_216.0_f32;
    let node = scene.add_root_node(translated_node([-large, 0.0, 0.0]));
    let mut primitive = points(vec![[large, 0.0, 0.0]]);
    primitive
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(sparse(0, [1.0, 0.0, 0.0]))));
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(1.0);
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let eval = SceneEvaluator::new();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[0.0; 3]]);
    eval.deform_positions_f64_at(&scene, &pose, instance, 0, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions_f64(), [[0.0; 3]]);
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        Some(Aabb::from([[0.0; 3]; 2]))
    );
}

#[test]
fn absolute_morphs_preserve_small_targets_at_full_weight() {
    for positions in [
        vec![[100_000_000.0_f32, 0.0, 0.0]; 3].into(),
        vec![[1e30_f64, 0.0, 0.0]; 3].into(),
    ] {
        let mut primitive = Primitive::new(TopologyKind::Points, positions);
        primitive.morph_deltas = vec![
            MorphTargetDeltas::default().with_positions(Some(sparse(0, [1.0, 0.0, 0.0]))),
            MorphTargetDeltas::default().with_positions(Some(sparse(1, [2.0, 0.0, 0.0]))),
            MorphTargetDeltas::default().with_positions(Some(sparse(1, [4.0, 0.0, 0.0]))),
        ];
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.morph_targets = vec![MorphTargetInfo::default().with_mode(MorphMode::Absolute); 3];
        mesh.default_morph_weights = vec![1.0, 0.25, 0.75];
        let mut scene = Scene::new();
        let node = scene.add_root_node(Node::new());
        let mesh = scene.add_mesh(mesh);
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        let pose = ScenePose::from_rest(&scene).unwrap();
        let base = scene[mesh].primitives[0].positions.get_f64(2)[0];
        assert_eq!(
            SceneEvaluator::new()
                .compute_animated_bounds_f64_with_scratch(
                    &scene,
                    &pose,
                    &mut EvaluatedPrimitive::default(),
                )
                .unwrap(),
            Some(([1.0, 0.0, 0.0], [base, 0.0, 0.0]))
        );
        let mut out = EvaluatedPrimitive::default();
        SceneEvaluator::new()
            .deform_positions_at(&scene, &pose, instance, 0, 0, &mut out)
            .unwrap();
        assert_eq!(
            out.positions,
            [[1.0, 0.0, 0.0], [3.5, 0.0, 0.0], [base as f32, 0.0, 0.0]]
        );
    }
}

#[test]
fn transforms_wide_morphed_positions_before_narrowing() {
    let mut scene = Scene::new();
    let wide = 2.0_f64.powi(140);
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: [2.0_f32.powi(-120), 1.0, 1.0].into(),
    };
    let node = scene.add_root_node(node);
    let mut primitive = Primitive::new(
        TopologyKind::Points,
        vec![[wide, 0.0, 0.0], [wide, 2.0, 0.0]].into(),
    );
    primitive
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(sparse(1, [0.0; 3]))));
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets
        .push(MorphTargetInfo::default().with_mode(MorphMode::Absolute));
    mesh.default_morph_weights.push(0.0);
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene.validate().unwrap();
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    let scaled = 2.0_f32.powi(20);
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[scaled, 0.0, 0.0], [scaled, 2.0, 0.0]]);
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        scene.compute_bounds()
    );

    scene[instance].morph_weights = Some(vec![0.5]);
    pose.reset_to_rest(&scene).unwrap();
    eval.deform_primitive(&scene, &pose, instance, 0, &mut out)
        .unwrap();
    assert_eq!(
        out.positions,
        [[scaled, 0.0, 0.0], [scaled * 0.5, 1.0, 0.0]]
    );
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        Some(Aabb::from([[scaled * 0.5, 0.0, 0.0], [scaled, 1.0, 0.0]]))
    );

    scene[node].transform = AuthoredTransform::IDENTITY;
    pose.reset_to_rest(&scene).unwrap();
    assert!(matches!(
        eval.deform_primitive(&scene, &pose, instance, 0, &mut out),
        Err(EvalError::NonFinite(_))
    ));
    assert!(matches!(
        eval.compute_animated_bounds(&scene, &pose),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn bounds_match_the_mesh_local_fallback_only_without_instances() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[1.0 + f64::EPSILON, 2.0, 3.0]].into(),
    )]));
    let eval = SceneEvaluator::new();
    let expected = Some(Aabb::from([[1.0, 2.0, 3.0], [1.0_f32.next_up(), 2.0, 3.0]]));
    assert_eq!(
        eval.compute_animated_bounds(&scene, &ScenePose::default())
            .unwrap(),
        expected
    );
    assert_eq!(scene.compute_bounds(), expected);

    scene[mesh].primitives[0].positions = vec![[f64::MAX, 2.0, 3.0]].into();
    assert_eq!(scene.compute_bounds(), None);
    assert_eq!(
        eval.compute_animated_bounds(&scene, &ScenePose::default())
            .unwrap(),
        None
    );

    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(Vec::new());
    let pose = ScenePose::from_rest(&scene).unwrap();
    assert_eq!(eval.compute_animated_bounds(&scene, &pose).unwrap(), None);
    assert!(matches!(
        eval.deform_primitive(
            &scene,
            &pose,
            instance,
            0,
            &mut EvaluatedPrimitive::default()
        ),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn unsupported_frames_are_omitted_or_rejected_without_affecting_bounds() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mut unknown_tangent = framed_points(vec![[0.0; 3]]);
    unknown_tangent.tangents.as_mut().unwrap().basis = TangentBasis::Unknown;
    let mut corner_tangent = framed_points(vec![[1.0; 3]]);
    corner_tangent.tangents.as_mut().unwrap().domain = AttributeDomain::Corner;
    let mut corner_normal = framed_points(vec![[2.0; 3]]);
    corner_normal.normals.as_mut().unwrap().domain = AttributeDomain::Corner;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![
        unknown_tangent,
        corner_tangent,
        corner_normal,
    ]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene.validate().unwrap();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let eval = SceneEvaluator::new();
    let mut out = EvaluatedPrimitive::default();
    for index in 0..2 {
        eval.deform_primitive(&scene, &pose, instance, index, &mut out)
            .unwrap();
        assert!(out.normals().is_some());
        assert!(out.tangents().is_none());
    }
    assert!(matches!(
        eval.deform_primitive(&scene, &pose, instance, 2, &mut out),
        Err(EvalError::Unsupported(_))
    ));
    eval.deform_positions_at(&scene, &pose, instance, 0, 2, &mut out)
        .unwrap();
    assert_eq!(out.positions, [[2.0; 3]]);
    assert!(out.normals().is_none());
    assert!(out.tangents().is_none());
    assert!(matches!(
        eval.deform_primitive_at(&scene, &pose, instance, 1, 0, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert_eq!(
        eval.compute_animated_bounds(&scene, &pose).unwrap(),
        Some(Aabb::from([[0.0; 3], [2.0; 3]]))
    );
}

#[test]
fn rejects_out_of_range_sparse_vertices_and_joints() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mut primitive = points(vec![[0.0; 3]]);
    primitive
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(sparse(1, [1.0; 3]))));
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(1.0);
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let eval = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut out = EvaluatedPrimitive::default();
    assert!(matches!(
        eval.deform_primitive(&scene, &pose, instance, 0, &mut out),
        Err(EvalError::InvalidData(_))
    ));

    let other_mesh = scene.add_mesh(LogicalMesh::new(vec![points(vec![[0.0; 3]])]));
    let skin = scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    scene[other_mesh].primitives[0].influences =
        Some(InfluenceRows::new(vec![0, 1], vec![1], vec![1.0]));
    scene[instance].mesh = other_mesh;
    scene[instance].skin = Some(skin);
    pose.reset_to_rest(&scene).unwrap();
    assert!(matches!(
        eval.deform_primitive(&scene, &pose, instance, 0, &mut out),
        Err(EvalError::InvalidData(_))
    ));
    assert!(matches!(
        eval.compute_animated_bounds(&scene, &pose),
        Err(EvalError::InvalidData(_))
    ));
}
