#![cfg(all(
    feature = "postprocess",
    feature = "eval",
    feature = "format-vrm",
    feature = "export-gltf"
))]

use std::collections::BTreeMap;
use std::f32::consts::{FRAC_PI_2, PI};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose, VrmSpringBoneSolver};
use baozi::export::Exporter;
use baozi::postprocess::{
    BakeEulerRotations, ClipSelector, ClipSplitSpec, ConvertSpace, IntermediateJointPolicy,
    NormalizeVrm, PassContext, PostProcessPass, ReorderSkinPalette, SplitAnimationClips,
};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationMarker,
    AnimationTarget, AnimationValues, AuthoredTransform, EulerOrder, InfluenceRows, LogicalMesh,
    Mat4, Material, MetadataMap, MetadataValue, Node, Primitive, Quat, Scene, SceneSpace,
    ShadingModel, Skin, ToonFactors, ToonOutlineWidthMode, TopologyKind, Vec3,
    vrm::{
        VrmAimAxis, VrmAvatar, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmConstraintKind,
        VrmData, VrmHumanBone, VrmHumanoid, VrmMeta, VrmNodeConstraint, VrmNodeConstraintBinding,
        VrmRollAxis, VrmSpecVersion, VrmSphere, VrmSpring, VrmSpringBone, VrmSpringJoint,
    },
};
use baozi::{Importer, Scene as BaoziScene};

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

fn mat4_max_diff(a: Mat4, b: Mat4) -> f32 {
    a.columns
        .iter()
        .flatten()
        .zip(b.columns.iter().flatten())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max)
}

#[test]
fn euler_bake_and_split_match_baozi_eval_oracle_across_all_interpolations() {
    let mut scene = Scene::default();
    let root = scene.add_root_node(trs_node("root", Vec3::ZERO));
    let n_lin = scene
        .add_child_node(root, trs_node("lin", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let n_cub = scene
        .add_child_node(n_lin, trs_node("cub", Vec3::new(0.5, 0.0, 0.0)))
        .unwrap();
    let n_bez = scene
        .add_child_node(n_cub, trs_node("bez", Vec3::new(0.0, 0.0, 0.5)))
        .unwrap();

    let clip = AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n_lin,
                    order: EulerOrder::Xyz,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0; 3], [PI, FRAC_PI_2, 0.7]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n_cub,
                    order: EulerOrder::Zyx,
                },
                AnimationInterpolation::CubicSpline,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![
                    [0.0; 3],
                    [0.1, 0.2, 0.3],
                    [0.6, -0.4, 0.3],
                    [0.2, 0.5, -0.2],
                    [1.1, 0.7, 0.9],
                    [0.0; 3],
                ]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: n_bez,
                    order: EulerOrder::Yxz,
                },
                AnimationInterpolation::Bezier,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![
                    [0.0; 3],
                    [0.0; 3],
                    [0.5, 0.2, 0.1],
                    [0.8, 0.9, 0.4],
                    [1.2, 0.5, 0.6],
                    [1.2, 0.5, 0.6],
                ]),
            ),
        ],
    );
    scene.animations.push(clip);
    scene.validate().unwrap();

    let mut baked = scene.clone();
    BakeEulerRotations::default()
        .with_max_chord_error(1e-4)
        .run(&mut baked, &mut PassContext::new())
        .unwrap();
    baked.validate().unwrap();

    let mut sliced = scene.clone();
    SplitAnimationClips::new(vec![ClipSplitSpec::new(
        ClipSelector::Index(0),
        "Mid",
        0.4,
        1.6,
    )])
    .run(&mut sliced, &mut PassContext::new())
    .unwrap();
    sliced.validate().unwrap();

    let eval = SceneEvaluator::new();
    let mut pose_orig = ScenePose::default();
    let mut pose_baked = ScenePose::default();
    let mut pose_sliced = ScenePose::default();

    for i in 0..=24 {
        let t = 2.0 * (i as f64 / 24.0);
        eval.evaluate_clip(&scene, AnimationClipId(0), t, &mut pose_orig)
            .unwrap();
        eval.evaluate_clip(&baked, AnimationClipId(0), t, &mut pose_baked)
            .unwrap();
        for node in [root, n_lin, n_cub, n_bez] {
            let err = mat4_max_diff(pose_orig.worlds()[node], pose_baked.worlds()[node]);
            assert!(
                err < 2e-3,
                "euler bake oracle drift at t={t}, node={node:?}: err={err}"
            );
        }
        if (0.4..=1.6).contains(&t) {
            eval.evaluate_clip(&sliced, AnimationClipId(0), t - 0.4, &mut pose_sliced)
                .unwrap();
            for node in [root, n_lin, n_cub, n_bez] {
                let err = mat4_max_diff(pose_orig.worlds()[node], pose_sliced.worlds()[node]);
                assert!(
                    err < 1e-4,
                    "clip split oracle drift at t={t}, node={node:?}: err={err}"
                );
            }
        }
    }
}

#[test]
fn reorder_skin_palette_preserves_exact_skinned_deformation() {
    let mut scene = Scene::default();
    let root = scene.add_root_node(trs_node("root", Vec3::ZERO));
    let mid = scene
        .add_child_node(root, trs_node("mid", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();
    let tip = scene
        .add_child_node(mid, trs_node("tip", Vec3::new(0.0, 1.0, 0.0)))
        .unwrap();

    let worlds = scene.compute_world_transforms();
    let skin = scene.add_skin(Skin::new(
        vec![tip, root],
        vec![
            worlds[tip].inverse().unwrap(),
            worlds[root].inverse().unwrap(),
        ],
    ));
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.2_f32, 2.0, 0.0], [0.2, 0.0, 0.0], [-0.2, 1.0, 0.0]].into(),
    );
    prim.influences = Some(InfluenceRows::new(
        vec![0, 2, 4, 6],
        vec![0, 1, 0, 1, 0, 1],
        vec![0.8, 0.2, 0.1, 0.9, 0.5, 0.5],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![prim]));
    let inst = scene.add_mesh_instance(root, mesh).unwrap();
    scene[inst].skin = Some(skin);

    scene.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(mid),
            AnimationInterpolation::Slerp,
            vec![0.0, 1.0],
            AnimationValues::Quat(vec![
                [0.0, 0.0, 0.0, 1.0],
                EulerOrder::Xyz.to_quat([0.0, 0.0, 0.6]).to_array(),
            ]),
        )],
    ));
    scene.validate().unwrap();

    let mut reordered = scene.clone();
    ReorderSkinPalette::default()
        .with_intermediates(IntermediateJointPolicy::PromoteToJoints)
        .run(&mut reordered, &mut PassContext::new())
        .unwrap();
    reordered.validate().unwrap();

    let eval = SceneEvaluator::new();
    let mut pose_a = ScenePose::default();
    let mut pose_b = ScenePose::default();
    eval.evaluate_clip(&scene, AnimationClipId(0), 0.7, &mut pose_a)
        .unwrap();
    eval.evaluate_clip(&reordered, AnimationClipId(0), 0.7, &mut pose_b)
        .unwrap();

    let mut deformed_a = EvaluatedPrimitive::default();
    let mut deformed_b = EvaluatedPrimitive::default();
    eval.deform_primitive(&scene, &pose_a, inst, 0, &mut deformed_a)
        .unwrap();
    eval.deform_primitive(&reordered, &pose_b, inst, 0, &mut deformed_b)
        .unwrap();
    for (pa, pb) in deformed_a
        .positions_f64()
        .iter()
        .zip(deformed_b.positions_f64())
    {
        for axis in 0..3 {
            assert!(
                (pa[axis] - pb[axis]).abs() < 1e-5,
                "deformed vertex mismatch: {pa:?} vs {pb:?}"
            );
        }
    }
}

fn vrm_physics_scene(version: VrmSpecVersion) -> (BaoziScene, baozi::scene::NodeId) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let hips = scene.add_root_node(trs_node("hips", Vec3::ZERO));
    let head = scene
        .add_child_node(hips, trs_node("head", Vec3::new(0.0, 1.5, 0.0)))
        .unwrap();
    let hair0 = scene
        .add_child_node(head, trs_node("hair0", Vec3::new(0.0, 0.0, -0.1)))
        .unwrap();
    let hair1 = scene
        .add_child_node(hair0, trs_node("hair1", Vec3::new(0.0, -0.2, 0.0)))
        .unwrap();

    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]].into(),
    )]));
    scene.add_mesh_instance(hips, mesh).unwrap();

    let ext_ver = if version == VrmSpecVersion::V0 {
        "0.0"
    } else {
        "1.0"
    };
    let mut avatar = VrmAvatar::new(ext_ver);
    let mut meta = VrmMeta::default();
    meta.name = Some("OracleAvatar".into());
    meta.authors = vec!["Baozi".into()];
    meta.license_url = Some("https://vrm.dev/licenses/1.0/".into());
    avatar.meta = Some(meta);
    // Required bones for VRM 1.0 export
    let mut bones = BTreeMap::new();
    bones.insert("hips".into(), VrmHumanBone::new(hips));
    bones.insert("head".into(), VrmHumanBone::new(head));
    avatar.humanoid = Some(VrmHumanoid::new(bones));

    let mut sb = VrmSpringBone::new(ext_ver);
    sb.colliders.push(VrmCollider::new(
        head,
        VrmColliderShape::new(Some(VrmSphere::new([0.0, -0.05, -0.05], 0.08)), None),
    ));
    sb.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut j0 = VrmSpringJoint::new(hair0);
    j0.hit_radius = 0.02;
    j0.stiffness = 1.2;
    j0.gravity_power = 0.8;
    j0.gravity_dir = [0.2, -1.0, 0.1];
    j0.drag_force = 0.4;
    let mut j1 = VrmSpringJoint::new(hair1);
    j1.hit_radius = 0.02;
    j1.stiffness = 1.0;
    j1.gravity_power = 0.8;
    j1.gravity_dir = [0.2, -1.0, 0.1];
    j1.drag_force = 0.4;
    let mut spring = VrmSpring::new(vec![j0, j1]);
    spring.collider_groups = vec![0];
    spring.center = Some(hips);
    sb.springs.push(spring);

    let mut vrm = VrmData::new(version);
    vrm.avatar = Some(avatar);
    vrm.spring_bone = Some(sb);
    vrm.node_constraints = vec![
        VrmNodeConstraintBinding::new(
            hair0,
            VrmNodeConstraint::new(head, 0.5, VrmConstraintKind::Aim(VrmAimAxis::PositiveZ)),
        ),
        VrmNodeConstraintBinding::new(
            hair1,
            VrmNodeConstraint::new(head, 0.5, VrmConstraintKind::Roll(VrmRollAxis::Y)),
        ),
    ];
    scene.vrm = Some(Box::new(vrm));
    scene.validate().unwrap();
    (scene, hair1)
}

#[test]
fn vrm_spring_bone_is_equivariant_across_convert_space_and_normalize_vrm() {
    let (v1_gltf, hair1) = vrm_physics_scene(VrmSpecVersion::V1);
    let mut pose_gltf = ScenePose::from_rest(&v1_gltf).unwrap();
    let mut solver_gltf = VrmSpringBoneSolver::new(&v1_gltf, &pose_gltf).unwrap();
    for _ in 0..10 {
        solver_gltf
            .step(&v1_gltf, &mut pose_gltf, 1.0 / 60.0)
            .unwrap();
    }
    let gltf_pos = Vec3::new(
        pose_gltf.worlds()[hair1].columns[3][0],
        pose_gltf.worlds()[hair1].columns[3][1],
        pose_gltf.worlds()[hair1].columns[3][2],
    );

    // 1. WGPU (-Z front, 180 deg Y) + centimeters (100x)
    let mut v1_wgpu_cm = v1_gltf.clone();
    let mut target = SceneSpace::WGPU;
    target.unit_scale_to_meters = Some(0.01);
    ConvertSpace::new(target)
        .run(&mut v1_wgpu_cm, &mut PassContext::new())
        .unwrap();
    let mut pose_wgpu = ScenePose::from_rest(&v1_wgpu_cm).unwrap();
    let mut solver_wgpu = VrmSpringBoneSolver::new(&v1_wgpu_cm, &pose_wgpu).unwrap();
    for _ in 0..10 {
        solver_wgpu
            .step(&v1_wgpu_cm, &mut pose_wgpu, 1.0 / 60.0)
            .unwrap();
    }
    let wgpu_pos = Vec3::new(
        pose_wgpu.worlds()[hair1].columns[3][0],
        pose_wgpu.worlds()[hair1].columns[3][1],
        pose_wgpu.worlds()[hair1].columns[3][2],
    );
    // Expected: 180 deg around Y (x -> -x, y -> y, z -> -z) and scaled by 100x.
    let expected = Vec3::new(-gltf_pos.x * 100.0, gltf_pos.y * 100.0, -gltf_pos.z * 100.0);
    assert!(
        (wgpu_pos - expected).length() < 5e-3,
        "spring bone space equivariance drift: got {wgpu_pos:?}, expected {expected:?}"
    );

    // 2. Unity (left-handed, +Y up, +Z front)
    let mut v1_unity = v1_gltf.clone();
    ConvertSpace::new(SceneSpace::UNITY)
        .run(&mut v1_unity, &mut PassContext::new())
        .unwrap();
    let mut pose_unity = ScenePose::from_rest(&v1_unity).unwrap();
    let mut solver_unity = VrmSpringBoneSolver::new(&v1_unity, &pose_unity).unwrap();
    for _ in 0..10 {
        solver_unity
            .step(&v1_unity, &mut pose_unity, 1.0 / 60.0)
            .unwrap();
    }
    let unity_pos = Vec3::new(
        pose_unity.worlds()[hair1].columns[3][0],
        pose_unity.worlds()[hair1].columns[3][1],
        pose_unity.worlds()[hair1].columns[3][2],
    );
    // GLTF (RH +Y +Z) -> Unity (LH +Y +Z): x flips sign, y & z unchanged.
    let expected_unity = Vec3::new(-gltf_pos.x, gltf_pos.y, gltf_pos.z);
    assert!(
        (unity_pos - expected_unity).length() < 5e-4,
        "spring bone unity equivariance drift: got {unity_pos:?}, expected {expected_unity:?}"
    );

    // 3. VRM 0.x normalized via NormalizeVrm exports as valid VRM 1.0 GLB without version-loss warning!
    let (mut v0, _) = vrm_physics_scene(VrmSpecVersion::V0);
    NormalizeVrm::default()
        .run(&mut v0, &mut PassContext::new())
        .unwrap();
    let (bytes, report) = Exporter::default()
        .export_to_bytes("upgraded.glb", &v0)
        .unwrap();
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|d| d.code == "gltf.vrm_version"),
        "expected clean VRM 1.0 export without gltf.vrm_version warning: {:?}",
        report.diagnostics
    );
    let reimported = Importer::default()
        .read_bytes("upgraded.glb", &bytes)
        .unwrap();
    assert_eq!(
        reimported.scene.vrm.as_deref().unwrap().spec_version,
        VrmSpecVersion::V1
    );
}

#[test]
fn gltf_round_trips_animation_markers_and_full_typed_toon_factors() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(trs_node("actor", Vec3::ZERO));

    let mut mat = Material::default();
    mat.shading_model = ShadingModel::Toon;
    let mut toon = ToonFactors::default();
    toon.shade_color = [0.2, 0.3, 0.4];
    toon.gi_equalization = 0.35;
    toon.rim_lighting_mix = 0.6;
    toon.outline_width_mode = ToonOutlineWidthMode::ScreenCoordinates;
    toon.outline_width = 0.04;
    toon.outline_lighting_mix = 0.25;
    toon.transparent_with_z_write = true;
    toon.render_queue_offset = 3;
    toon.uv_animation_scroll_x = 0.5;
    toon.uv_animation_scroll_y = -0.25;
    toon.uv_animation_rotation = 0.125;
    mat.alpha_mode = baozi::scene::AlphaMode::Blend(baozi::scene::BlendMode::Alpha);
    mat.toon = Some(toon);
    let mat_id = scene.add_material(mat);

    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    prim.material = Some(mat_id);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![prim]));
    scene.add_mesh_instance(node, mesh).unwrap();

    let mut clip = AnimationClip::new(
        1.5,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.5],
            AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
        )],
    );
    clip.name = Some("Walk".into());
    let mut marker_meta = MetadataMap::new();
    marker_meta.insert("foot".into(), MetadataValue::String("left".into()));
    clip.markers = vec![
        AnimationMarker::new("LeftFootDown", 0.25).with_metadata(marker_meta),
        AnimationMarker::new("Hitbox", 0.5).with_duration(0.4),
    ];
    scene.animations.push(clip);
    scene.validate().unwrap();

    let (bytes, _) = Exporter::default()
        .export_to_bytes("markers_toon.glb", &scene)
        .unwrap();
    let reimported = Importer::default()
        .read_bytes("markers_toon.glb", &bytes)
        .unwrap();

    let rt_toon = reimported.scene.materials[0].toon.unwrap();
    assert_eq!(
        rt_toon.outline_width_mode,
        ToonOutlineWidthMode::ScreenCoordinates
    );
    assert!((rt_toon.gi_equalization - 0.35).abs() < 1e-6);
    assert!((rt_toon.rim_lighting_mix - 0.6).abs() < 1e-6);
    assert!((rt_toon.outline_lighting_mix - 0.25).abs() < 1e-6);
    assert!(rt_toon.transparent_with_z_write);
    assert_eq!(rt_toon.render_queue_offset, 3);
    assert!((rt_toon.uv_animation_scroll_x - 0.5).abs() < 1e-6);
    assert!((rt_toon.uv_animation_scroll_y - -0.25).abs() < 1e-6);
    assert!((rt_toon.uv_animation_rotation - 0.125).abs() < 1e-6);

    let rt_markers = &reimported.scene.animations[0].markers;
    assert_eq!(rt_markers.len(), 2);
    assert_eq!(rt_markers[0].name, "LeftFootDown");
    assert!((rt_markers[0].time - 0.25).abs() < 1e-9);
    assert_eq!(
        rt_markers[0].metadata.get("foot"),
        Some(&MetadataValue::String("left".into()))
    );
    assert_eq!(rt_markers[1].name, "Hitbox");
    assert!((rt_markers[1].time - 0.5).abs() < 1e-9);
    assert!((rt_markers[1].duration.unwrap() - 0.4).abs() < 1e-9);

    // Verify VRM NodeConstraint equivariance across GLTF -> WGPU and GLTF -> UNITY!
    let (v1_gltf, _) = vrm_physics_scene(VrmSpecVersion::V1);
    let eval_gltf = SceneEvaluator::with_vrm_constraints(&v1_gltf).unwrap();
    let mut pose_gltf = ScenePose::default();
    eval_gltf.evaluate_rest(&v1_gltf, &mut pose_gltf).unwrap();

    for (target_space, mirror_x, mirror_z) in [
        (SceneSpace::WGPU, -1.0_f32, -1.0_f32),
        (SceneSpace::UNITY, -1.0_f32, 1.0_f32),
    ] {
        let mut converted = v1_gltf.clone();
        ConvertSpace::new(target_space)
            .run(&mut converted, &mut PassContext::new())
            .unwrap();
        let eval_conv = SceneEvaluator::with_vrm_constraints(&converted).unwrap();
        let mut pose_conv = ScenePose::default();
        eval_conv.evaluate_rest(&converted, &mut pose_conv).unwrap();
        for node_idx in 0..v1_gltf.nodes.len() {
            let id = baozi::scene::NodeId(node_idx as u32);
            let p_orig = Vec3::new(
                pose_gltf.worlds()[id].columns[3][0],
                pose_gltf.worlds()[id].columns[3][1],
                pose_gltf.worlds()[id].columns[3][2],
            );
            let p_conv = Vec3::new(
                pose_conv.worlds()[id].columns[3][0],
                pose_conv.worlds()[id].columns[3][1],
                pose_conv.worlds()[id].columns[3][2],
            );
            let expected = Vec3::new(p_orig.x * mirror_x, p_orig.y, p_orig.z * mirror_z);
            assert!(
                (p_conv - expected).length() < 1e-4,
                "constraint space equivariance mismatch for {target_space:?} node {node_idx}"
            );
        }
    }
}

#[test]
fn gltf_imports_community_animation_extras_markers() {
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "actor", "translation": [0.0, 0.0, 0.0] }],
        "buffers": [{
            "uri": "data:application/octet-stream;base64,AAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAA",
            "byteLength": 36
        }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 8, "byteLength": 24 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0] },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" }
        ],
        "animations": [{
            "name": "Run",
            "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }],
            "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
            "extras": {
                "markers": [
                    { "name": "LeftFootDown", "time": 0.25 },
                    { "name": "RightFootDown", "time": 0.75, "duration": 0.1 }
                ]
            }
        }]
    });
    let report = Importer::default()
        .read_bytes("markers.gltf", gltf.to_string().as_bytes())
        .unwrap();
    let markers = &report.scene.animations[0].markers;
    assert_eq!(markers.len(), 2);
    assert_eq!(markers[0].name, "LeftFootDown");
    assert!((markers[0].time - 0.25).abs() < 1e-9);
    assert_eq!(markers[1].name, "RightFootDown");
    assert!((markers[1].time - 0.75).abs() < 1e-9);
    assert!((markers[1].duration.unwrap() - 0.1).abs() < 1e-9);
}
