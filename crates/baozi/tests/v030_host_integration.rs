#![cfg(all(
    feature = "postprocess",
    feature = "eval",
    feature = "format-vrm",
    feature = "export-gltf"
))]

use std::collections::{BTreeMap, HashMap, HashSet};

use baozi::eval::{SceneEvaluator, ScenePose, VrmSpringBoneSolver};
use baozi::formats::gltf::{GltfOptions, animation_source_index, node_source_index};
use baozi::postprocess::{ConvertSpace, PostProcessPass};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationExtrapolation,
    AnimationInterpolation, AnimationMarker, AnimationTarget, AnimationValues, AuthoredTransform,
    AuthoredTransform64, Axis, BezierLowerError, EulerOrder, Handedness, InfluenceRows,
    LogicalMesh, Material, MetadataValue, Node, NodeId, Primitive, ShadingModel, Skin, SkinId,
    ToonFactors, TopologyKind, lower_bezier_to_cubic_spline,
    vrm::{
        VrmAvatar, VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmData,
        VrmHumanBone, VrmHumanoid, VrmMeta, VrmPlane, VrmSpecVersion, VrmSphere, VrmSpring,
        VrmSpringBone, VrmSpringJoint,
    },
};
use baozi::{
    BakeEulerRotations, ClipSelector, ClipSplitSpec, ExportMode, Exporter, ImportMode, Importer,
    IntermediateJointPolicy, Mat4, PassContext, PassStage, Pipeline, Quat, ReorderSkinPalette,
    SanitizeAnimations, Scene, SceneSpace, SplitAnimationClips, Vec3,
};

fn mat4_max_diff(a: Mat4, b: Mat4) -> f32 {
    a.columns
        .into_iter()
        .flatten()
        .zip(b.columns.into_iter().flatten())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0_f32, f32::max)
}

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

fn minimal_vrm_humanoid(root: NodeId) -> VrmHumanoid {
    let mut map = BTreeMap::new();
    map.insert("hips".into(), VrmHumanBone::new(root));
    VrmHumanoid::new(map)
}

#[test]
fn vrm_extended_collider_roundtrip_fallback_extras_required_and_space() {
    // 1. Import VRM 1.0 glTF with:
    //    - collider 0: non-dummy core capsule fallback + extended plane + BOTH extension-level
    //      and shape-level extras;
    //    - collider 1: empty core fallback + extended inside capsule;
    //    - collider 2: extended sphere with explicit `inside: false` (provenance must survive).
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "root", "children": [1] },
            { "name": "hair_0", "translation": [0.0, 1.0, 0.0], "children": [2] },
            { "name": "hair_1", "translation": [0.0, -0.5, 0.0] }
        ],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [
                    {
                        "node": 0,
                        "shape": {
                            "capsule": { "offset": [0.1, 0.2, 0.3], "tail": [0.1, 0.5, 0.3], "radius": 0.12 },
                            "extras": { "fb": "core_capsule" }
                        },
                        "extensions": {
                            "VRMC_springBone_extended_collider": {
                                "specVersion": "1.0",
                                "extras": { "ext_root": "keep_me" },
                                "shape": {
                                    "extras": { "ext_shape": "separate_layer" },
                                    "plane": {
                                        "offset": [0.2, 0.6, 0.0],
                                        "normal": [0.6, 0.8, 0.0]
                                    }
                                }
                            }
                        }
                    },
                    {
                        "node": 0,
                        "shape": { "sphere": { "offset": [0.0, -10000.0, 0.0], "radius": 0.0 } },
                        "extensions": {
                            "VRMC_springBone_extended_collider": {
                                "specVersion": "1.0",
                                "shape": {
                                    "capsule": {
                                        "offset": [0.0, 0.0, 0.0],
                                        "tail": [0.0, 0.4, 0.2],
                                        "radius": 0.35,
                                        "inside": true
                                    }
                                }
                            }
                        }
                    },
                    {
                        "node": 0,
                        "shape": {
                            "sphere": { "offset": [0.0, -1.0, 0.0], "radius": 0.05 }
                        },
                        "extensions": {
                            "VRMC_springBone_extended_collider": {
                                "specVersion": "1.0",
                                "shape": {
                                    "sphere": { "offset": [0.1, 0.2, 0.3], "radius": 0.5, "inside": false }
                                }
                            }
                        }
                    }
                ],
                "colliderGroups": [
                    { "name": "extended", "colliders": [0, 1, 2] }
                ],
                "springs": [{
                    "name": "hair",
                    "joints": [
                        { "node": 1, "hitRadius": 0.05, "stiffness": 0.0, "gravityPower": 1.0, "gravityDir": [0.0, -1.0, 0.0], "dragForce": 0.1 },
                        { "node": 2 }
                    ],
                    "colliderGroups": [0]
                }]
            }
        }
    });

    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::khronos_validator())
        .read_bytes("extended_colliders.gltf", gltf.to_string().as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();

    let sb = scene
        .vrm
        .as_deref()
        .and_then(|v| v.spring_bone.as_ref())
        .expect("spring bone imported");
    assert_eq!(sb.colliders.len(), 3);
    assert!(sb.colliders[0].uses_extended_collider());
    assert!(
        sb.colliders[0]
            .extended_fallback
            .as_ref()
            .unwrap()
            .capsule
            .is_some()
    );
    assert!(
        sb.colliders[0]
            .extended_metadata
            .as_ref()
            .unwrap()
            .contains_key("extras")
    );
    assert!(sb.colliders[0].shape.metadata.contains_key("extras"));
    assert!(sb.colliders[1].shape.capsule.as_ref().unwrap().inside);
    assert!(sb.colliders[2].uses_extended_collider());
    assert!(!sb.colliders[2].shape.sphere.as_ref().unwrap().inside);

    // 2. Strict GLB export round-trip preserves core fallback, both extras layers, and provenance!
    let (glb, export_report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("extended_colliders.glb", &scene)
        .unwrap();
    assert!(export_report.diagnostics.is_empty());

    let rt = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::khronos_validator())
        .read_bytes("extended_colliders.glb", &glb)
        .unwrap()
        .scene;
    let rt_sb = rt.vrm.as_deref().unwrap().spring_bone.as_ref().unwrap();
    assert_eq!(rt_sb.colliders[0].shape, sb.colliders[0].shape);
    assert_eq!(
        rt_sb.colliders[0].extended_fallback,
        sb.colliders[0].extended_fallback
    );
    assert_eq!(
        rt_sb.colliders[0].extended_metadata,
        sb.colliders[0].extended_metadata
    );
    assert_eq!(rt_sb.colliders[1].shape, sb.colliders[1].shape);
    assert!(rt_sb.colliders[2].uses_extended_collider());
    assert_eq!(
        rt_sb.colliders[2].extended_fallback,
        sb.colliders[2].extended_fallback
    );

    // 3. Space conversion with BOTH X-reflection AND non-unity scale (meters -> cm = 100x)
    //    must convert oblique plane normal AND extended_fallback synchronously!
    let mut converted = scene.clone();
    let cm_lh = SceneSpace {
        handedness: Some(Handedness::LeftHanded),
        up_axis: Some(Axis::PosY),
        front_axis: Some(Axis::PosZ),
        unit_scale_to_meters: Some(0.01),
        front_face_winding: None,
        uv_origin: None,
    };
    ConvertSpace::new(cm_lh)
        .run(&mut converted, &mut PassContext::new())
        .unwrap();
    let csb = converted
        .vrm
        .as_deref()
        .unwrap()
        .spring_bone
        .as_ref()
        .unwrap();
    let pl = csb.colliders[0].shape.plane.as_ref().unwrap();
    // X mirrored and length * 100: offset [0.2, 0.6, 0] -> [-20, 60, 0], normal [0.6, 0.8, 0] -> [-0.6, 0.8, 0]
    assert!((pl.offset[0] + 20.0).abs() < 1e-4);
    assert!((pl.offset[1] - 60.0).abs() < 1e-4);
    assert!((pl.normal[0] + 0.6).abs() < 1e-5);
    assert!((pl.normal[1] - 0.8).abs() < 1e-5);
    let fb_cap = csb.colliders[0]
        .extended_fallback
        .as_ref()
        .unwrap()
        .capsule
        .as_ref()
        .unwrap();
    assert!((fb_cap.offset[0] + 10.0).abs() < 1e-4);
    assert!((fb_cap.radius - 12.0).abs() < 1e-4);

    // 4. Reject malformed JSON array `[]` for extended collider plane shape even in Strict.
    let bad_array = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{
                    "node": 0,
                    "shape": { "sphere": { "offset": [0.0, -10000.0, 0.0], "radius": 0.0 } },
                    "extensions": {
                        "VRMC_springBone_extended_collider": {
                            "specVersion": "1.0",
                            "shape": { "plane": [] }
                        }
                    }
                }]
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("bad_plane_array.gltf", bad_array.to_string().as_bytes())
            .is_err()
    );

    // 5. Required `VRMC_springBone_extended_collider` must fail if its collider node is dropped
    //    by scene selection OR if it is placed on an invalid host even in Lenient mode!
    let required_dropped = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "extensionsRequired": ["VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }, { "nodes": [1] }],
        "nodes": [{ "name": "in_scene0" }, { "name": "in_scene1" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [{
                    "node": 1,
                    "shape": {},
                    "extensions": {
                        "VRMC_springBone_extended_collider": {
                            "specVersion": "1.0",
                            "shape": { "plane": { "offset": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0] } }
                        }
                    }
                }]
            }
        }
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Lenient)
            .read_bytes("req_dropped.gltf", required_dropped.to_string().as_bytes())
            .is_err()
    );

    let required_misplaced = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone_extended_collider"],
        "extensionsRequired": ["VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{
            "name": "wrong_host",
            "extensions": {
                "VRMC_springBone_extended_collider": {
                    "specVersion": "1.0",
                    "shape": { "plane": { "offset": [0.0, 0.0, 0.0], "normal": [0.0, 1.0, 0.0] } }
                }
            }
        }]
    });
    assert!(
        Importer::default()
            .with_mode(ImportMode::Lenient)
            .read_bytes(
                "req_misplaced.gltf",
                required_misplaced.to_string().as_bytes()
            )
            .is_err()
    );
}

#[test]
fn vrm_extended_collider_eval_collinear_plane_inside_sphere_capsule_and_sheared_scale() {
    // (a) Collinear bone + plane counterexample: head=(0,0,0), tail=(0,-1,0), L=1, plane y=-0.5,
    //     normal +Y, hit_radius=0, zero gravity/stiffness -> must converge on bone sphere at y=-0.5!
    let mut plane_scene = Scene::new();
    plane_scene.space = SceneSpace::GLTF;
    let r = plane_scene.add_root_node(trs_node("root", Vec3::ZERO));
    let h = plane_scene
        .add_child_node(r, trs_node("head", Vec3::ZERO))
        .unwrap();
    let t = plane_scene
        .add_child_node(h, trs_node("tail", Vec3::new(0.0, -1.0, 0.0)))
        .unwrap();
    let mut sb_plane = VrmSpringBone::new("1.0");
    sb_plane.colliders.push(VrmCollider::new(
        r,
        VrmColliderShape::from_plane(VrmPlane::new([0.0, -0.5, 0.0], [0.0, 1.0, 0.0])),
    ));
    sb_plane
        .collider_groups
        .push(VrmColliderGroup::new(vec![0]));
    let mut j0 = VrmSpringJoint::new(h);
    j0.hit_radius = 0.0;
    j0.stiffness = 0.0;
    j0.gravity_power = 0.0;
    j0.drag_force = 1.0;
    let mut sp = VrmSpring::new(vec![j0, VrmSpringJoint::new(t)]);
    sp.collider_groups = vec![0];
    sb_plane.springs.push(sp);
    let mut vrm_plane = VrmData::new(VrmSpecVersion::V1);
    vrm_plane.spring_bone = Some(sb_plane);
    plane_scene.vrm = Some(Box::new(vrm_plane));
    plane_scene.validate().unwrap();

    let mut pose = ScenePose::from_rest(&plane_scene).unwrap();
    let mut solver = VrmSpringBoneSolver::new(&plane_scene, &pose).unwrap();
    solver.step(&plane_scene, &mut pose, 1.0 / 60.0).unwrap();
    let tail_pos = Vec3::new(
        pose.worlds()[t].columns[3][0],
        pose.worlds()[t].columns[3][1],
        pose.worlds()[t].columns[3][2],
    );
    assert!(
        tail_pos.y >= -0.501 && (tail_pos.length() - 1.0).abs() < 1e-4,
        "collinear plane failed bone-sphere projection: tail={tail_pos:?}"
    );

    // (b) Collinear inside sphere counterexample: head=(0,0,0), tail=(0,-1,0), L=1,
    //     center=(0,0.5,0), radius=1.0 -> must move onto intersection circle (dist <= 1.0)!
    let mut sph_scene = Scene::new();
    sph_scene.space = SceneSpace::GLTF;
    let sr = sph_scene.add_root_node(trs_node("root", Vec3::ZERO));
    let sh = sph_scene
        .add_child_node(sr, trs_node("head", Vec3::ZERO))
        .unwrap();
    let st = sph_scene
        .add_child_node(sh, trs_node("tail", Vec3::new(0.0, -1.0, 0.0)))
        .unwrap();
    let mut sb_sph = VrmSpringBone::new("1.0");
    sb_sph.colliders.push(VrmCollider::new(
        sr,
        VrmColliderShape::new(
            Some(VrmSphere::new([0.0, 0.5, 0.0], 1.0).with_inside(true)),
            None,
        ),
    ));
    sb_sph.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut sj0 = VrmSpringJoint::new(sh);
    sj0.hit_radius = 0.0;
    sj0.stiffness = 0.0;
    sj0.gravity_power = 0.0;
    sj0.drag_force = 1.0;
    let mut ssp = VrmSpring::new(vec![sj0, VrmSpringJoint::new(st)]);
    ssp.collider_groups = vec![0];
    sb_sph.springs.push(ssp);
    let mut vrm_sph = VrmData::new(VrmSpecVersion::V1);
    vrm_sph.spring_bone = Some(sb_sph);
    sph_scene.vrm = Some(Box::new(vrm_sph));
    sph_scene.validate().unwrap();

    let mut spose = ScenePose::from_rest(&sph_scene).unwrap();
    let mut ssolver = VrmSpringBoneSolver::new(&sph_scene, &spose).unwrap();
    ssolver.step(&sph_scene, &mut spose, 1.0 / 60.0).unwrap();
    let stail = Vec3::new(
        spose.worlds()[st].columns[3][0],
        spose.worlds()[st].columns[3][1],
        spose.worlds()[st].columns[3][2],
    );
    let center = Vec3::new(0.0, 0.5, 0.0);
    assert!(
        (stail - center).length() <= 1.001 && (stail.length() - 1.0).abs() < 1e-4,
        "collinear inside sphere failed bone-sphere intersection: tail={stail:?}"
    );

    // (c) Inside capsule + non-uniform rotated parent scale(2, 1, 2) * Rz(45 deg):
    //     Gershgorin lower bound is exact sigma_min = 1.0 (not inflated sqrt(2.5) = 1.581).
    let mut cap_scene = Scene::new();
    cap_scene.space = SceneSpace::GLTF;
    let mut parent = Node::new();
    parent.name = Some("scaled_parent".into());
    parent.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(2.0, 1.0, 2.0),
    };
    let pr = cap_scene.add_root_node(parent);
    let mut rotated_col = Node::new();
    rotated_col.name = Some("rotated_col".into());
    let s45 = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
    let _ = s45;
    let half = std::f32::consts::FRAC_PI_8; // 22.5 deg -> 45 deg rotation around Z
    rotated_col.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::from_xyzw(0.0, 0.0, half.sin(), half.cos()),
        scale: Vec3::ONE,
    };
    let col_node = cap_scene.add_child_node(pr, rotated_col).unwrap();
    let ch = cap_scene.add_root_node(trs_node("head", Vec3::ZERO));
    let ct = cap_scene
        .add_child_node(ch, trs_node("tail", Vec3::new(0.0, 1.3, 0.0)))
        .unwrap();
    let mut sb_cap = VrmSpringBone::new("1.0");
    sb_cap.colliders.push(VrmCollider::new(
        col_node,
        VrmColliderShape::new(
            None,
            Some(VrmCapsule::new([0.0, 0.0, 0.0], 1.0, [0.0, 0.0, 0.2]).with_inside(true)),
        ),
    ));
    sb_cap.collider_groups.push(VrmColliderGroup::new(vec![0]));
    let mut cj0 = VrmSpringJoint::new(ch);
    cj0.hit_radius = 0.0;
    cj0.stiffness = 0.0;
    cj0.gravity_power = 0.0;
    cj0.drag_force = 1.0;
    let mut csp = VrmSpring::new(vec![cj0, VrmSpringJoint::new(ct)]);
    csp.collider_groups = vec![0];
    sb_cap.springs.push(csp);
    let mut vrm_cap = VrmData::new(VrmSpecVersion::V1);
    vrm_cap.spring_bone = Some(sb_cap);
    cap_scene.vrm = Some(Box::new(vrm_cap));
    cap_scene.validate().unwrap();

    let mut cpose = ScenePose::from_rest(&cap_scene).unwrap();
    let mut csolver = VrmSpringBoneSolver::new(&cap_scene, &cpose).unwrap();
    // Tail at (0, 1.3, 0) exceeds true sigma_min * r = 1.0 even though column lengths are sqrt(2.5) = 1.58!
    // Bone length is 1.3 and capsule segment is z in [0, 0.4]; solver pulls tail along +Z toward segment!
    csolver.step(&cap_scene, &mut cpose, 1.0 / 60.0).unwrap();
    let ctail = Vec3::new(
        cpose.worlds()[ct].columns[3][0],
        cpose.worlds()[ct].columns[3][1],
        cpose.worlds()[ct].columns[3][2],
    );
    assert!(
        ctail.y < 1.29,
        "inside capsule under sheared world matrix failed conservative sigma_min bound: tail={ctail:?}"
    );
}

#[test]
fn authored_transform_trs_decomposition_covers_branches_shear_and_extreme_f64_scales() {
    let cases = [
        (
            Vec3::new(1.0, -2.0, 3.5),
            Quat::from_xyzw(0.1, 0.2, 0.3, 0.927_361_85),
            Vec3::new(1.0, 2.0, 0.5),
        ),
        (
            Vec3::new(-4.0, 0.5, 2.0),
            Quat::from_xyzw(1.0, 0.0, 0.0, 0.0),
            Vec3::new(2.0, 3.0, 4.0),
        ),
        (
            Vec3::new(0.0, 1.0, 0.0),
            Quat::from_xyzw(0.0, 1.0, 0.0, 0.0),
            Vec3::new(0.5, 1.5, 2.5),
        ),
        (
            Vec3::new(0.0, 0.0, -1.0),
            Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, -1.0),
        ),
        (
            Vec3::new(3.0, 4.0, 5.0),
            Quat::from_xyzw(0.0, 0.707_106_77, 0.0, 0.707_106_77),
            Vec3::new(2.0, 0.0, 3.0),
        ),
        (
            Vec3::new(1.0, 2.0, 3.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 5.0, 0.0),
        ),
        (Vec3::new(7.0, 8.0, 9.0), Quat::IDENTITY, Vec3::ZERO),
    ];

    for (t, r, s) in cases {
        let m = Mat4::from_trs(t, r, s);
        let auth = AuthoredTransform::Matrix(m);
        let (dt, dr, ds) = auth.try_to_trs().expect("shear-free matrix decomposes");
        assert!((dr.length() - 1.0).abs() < 1e-5);
        assert!(mat4_max_diff(m, Mat4::from_trs(dt, dr, ds)) < 1e-5);

        let auth64 = AuthoredTransform64::from(auth);
        let (t64, r64, s64) = auth64.try_to_trs().expect("f64 decomposes");
        let rebuilt64 = AuthoredTransform64::Trs {
            translation: t64,
            rotation: r64,
            scale: s64,
        }
        .to_matrix_f64();
        let diff64 = auth64
            .to_matrix_f64()
            .into_iter()
            .flatten()
            .zip(rebuilt64.into_iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f64, f64::max);
        assert!(diff64 < 1e-6);
    }

    // Extreme f64 scales (1e200 and 1e-200) must NOT collapse to 0!
    for extreme in [1e200_f64, 1e-200_f64] {
        let m64 = AuthoredTransform64::Matrix([
            [extreme, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        let (_, _, s64) = m64.try_to_trs().expect("extreme f64 scale decomposes");
        assert!(
            (s64[0] - extreme).abs() <= extreme * 1e-12,
            "extreme f64 scale {extreme:e} collapsed to {:e}",
            s64[0]
        );
    }

    // Shear rejected by strict `try_to_trs`, orthogonalized by `decompose_trs_lossy`.
    let sheared = Mat4::from_cols_array_2d([
        [1.0, 0.0, 0.0, 0.0],
        [0.5, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [1.0, 2.0, 3.0, 1.0],
    ]);
    assert!(AuthoredTransform::Matrix(sheared).try_to_trs().is_none());
    let (lt, lr, ls) = AuthoredTransform::Matrix(sheared)
        .decompose_trs_lossy()
        .unwrap();
    assert_eq!(lt, Vec3::new(1.0, 2.0, 3.0));
    assert!((lr.length() - 1.0).abs() < 1e-5 && ls.is_finite());
}

#[test]
fn bezier_lowering_handles_exact_quantized_export_precision_loss_and_sparse_morph() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let n = scene.add_root_node(trs_node("n", Vec3::ZERO));
    let mut bez_pos = AnimationChannel::new(
        AnimationTarget::NodeTranslation(n),
        AnimationInterpolation::Bezier,
        vec![0.25, 0.75, 2.0],
        AnimationValues::Vec3(vec![
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.3, 1.2, -0.5],
            [0.7, 0.9, 0.2],
            [1.0, 2.0, 0.5],
            [1.6, 2.4, 1.0],
            [2.4, 0.5, -0.8],
            [3.0, -1.0, 0.0],
            [3.0, -1.0, 0.0],
        ]),
    );
    bez_pos.extrapolation = AnimationExtrapolation::Linear;

    let bez_rot = AnimationChannel::new(
        AnimationTarget::NodeRotation(n),
        AnimationInterpolation::Bezier,
        vec![0.0, 1.0],
        AnimationValues::Quat(vec![
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.2, 0.1, 0.0, 0.95],
            [0.6, 0.3, 0.0, 0.7],
            [0.707_106_77, 0.0, 0.0, 0.707_106_77],
            [0.707_106_77, 0.0, 0.0, 0.707_106_77],
        ]),
    );
    scene.animations.push(AnimationClip::new(
        2.5,
        vec![bez_pos.clone(), bez_rot.clone()],
    ));
    scene.validate().unwrap();

    // 1. Interior + linear extrapolation parity with baozi-eval.
    let mut lowered_scene = scene.clone();
    let stats = SanitizeAnimations::for_character()
        .run_with_stats(&mut lowered_scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(stats.bezier_channels_lowered, 2);

    let eval = SceneEvaluator::new();
    let mut p_bez = ScenePose::default();
    let mut p_cub = ScenePose::default();
    for i in 0..=25 {
        let t = i as f64 * 0.1;
        eval.evaluate_clip(&scene, AnimationClipId(0), t, &mut p_bez)
            .unwrap();
        eval.evaluate_clip(&lowered_scene, AnimationClipId(0), t, &mut p_cub)
            .unwrap();
        assert!(mat4_max_diff(p_bez.worlds()[n], p_cub.worlds()[n]) < 1e-4);
    }

    // 2. Strict glTF export of Clamp Bezier succeeds with ZERO loss diagnostics!
    let mut clamp_scene = scene.clone();
    clamp_scene.animations[0].duration = 2.0;
    clamp_scene.animations[0].channels[0].extrapolation = AnimationExtrapolation::Clamp;
    let (glb, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("bezier_exact.glb", &clamp_scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let rt = Importer::default()
        .read_bytes("bezier_exact.glb", &glb)
        .unwrap()
        .scene;
    assert_eq!(
        rt.animations[0].channels[0].interpolation,
        AnimationInterpolation::CubicSpline
    );

    // 3. Quantized f32 glTF timestamp Bezier export must preserve midpoint 0.75 (not inflate to 1.43)!
    let mut q_scene = Scene::new();
    q_scene.space = SceneSpace::GLTF;
    let qn = q_scene.add_root_node(trs_node("qn", Vec3::ZERO));
    q_scene.animations.push(AnimationClip::new(
        100.000_004,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(qn),
            AnimationInterpolation::Bezier,
            vec![100.0, 100.000_004],
            AnimationValues::Vec3(vec![
                [0.0; 3],
                [0.0; 3],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0; 3],
                [0.0; 3],
            ]),
        )],
    ));
    let (q_glb, _) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("quantized_bez.glb", &q_scene)
        .unwrap();
    let q_rt = Importer::default()
        .read_bytes("quantized_bez.glb", &q_glb)
        .unwrap()
        .scene;
    let q_ch = &q_rt.animations[0].channels[0];
    let mid_t = 0.5 * (q_ch.timestamps[0] + q_ch.timestamps[1]);
    let mut qp = ScenePose::default();
    eval.evaluate_clip(&q_rt, AnimationClipId(0), mid_t, &mut qp)
        .unwrap();
    let mid_x = qp.worlds()[qn].columns[3][0];
    assert!(
        (mid_x - 0.75).abs() < 1e-3,
        "quantized glTF Bezier inflated midpoint: expected 0.75, got {mid_x}"
    );

    // 4. PrecisionLoss guard catches both underflow (dt = 1e50) and near-zero quat collapse!
    let underflow = AnimationChannel::new(
        AnimationTarget::NodeTranslation(n),
        AnimationInterpolation::Bezier,
        vec![0.0, 1e50],
        AnimationValues::Vec3(vec![
            [0.0; 3],
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
            [0.0; 3],
        ]),
    );
    assert_eq!(
        lower_bezier_to_cubic_spline(&underflow),
        Err(BezierLowerError::PrecisionLoss)
    );

    let near_neg_third = (-1.0_f32 / 3.0_f32).next_up();
    let near_zero_quat = AnimationChannel::new(
        AnimationTarget::NodeRotation(n),
        AnimationInterpolation::Bezier,
        vec![0.0, 1.0],
        AnimationValues::Quat(vec![
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, near_neg_third],
            [0.0, 0.0, 0.0, near_neg_third],
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
        ]),
    );
    assert_eq!(
        lower_bezier_to_cubic_spline(&near_zero_quat),
        Err(BezierLowerError::PrecisionLoss)
    );

    // 5. Failing channel in SanitizeAnimations must NOT wipe sibling channels in the same clip!
    let mut err_scene = Scene::new();
    let en = err_scene.add_root_node(trs_node("en", Vec3::ZERO));
    err_scene.animations.push(AnimationClip::new(
        1e50,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeScale(en),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[1.0; 3], [2.0; 3]]),
            ),
            underflow,
        ],
    ));
    assert!(
        SanitizeAnimations::for_character()
            .run(&mut err_scene, &mut PassContext::new())
            .is_err()
    );
    assert_eq!(err_scene.animations[0].channels.len(), 2);
}

#[test]
fn sanitize_and_split_markers_dedup_interleaved_and_overlapping_ranges() {
    let mut scene = Scene::new();
    let n = scene.add_root_node(trs_node("n", Vec3::ZERO));
    let mut clip = AnimationClip::new(
        2.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(n),
            AnimationInterpolation::Linear,
            vec![0.0, 0.5, 0.5 + 2e-10, 2.0],
            AnimationValues::Vec3(vec![[0.0; 3], [1.0; 3], [1.0; 3], [2.0; 3]]),
        )],
    );
    clip.markers = vec![
        AnimationMarker::new("Footstep", 0.5),
        AnimationMarker::new("Swing", 0.5),
        AnimationMarker::new("Footstep", 0.5 + 2e-10),
        // Two overlapping range markers that become identical [0, 1] after slicing [1, 2]:
        AnimationMarker::new("AttackWindow", 0.0).with_duration(2.0),
        AnimationMarker::new("AttackWindow", 0.5).with_duration(1.5),
    ];
    scene.animations.push(clip);

    let stats = SanitizeAnimations::default()
        .with_min_key_interval_sec(1e-9)
        .with_sort_and_dedup_markers(true)
        .with_drop_empty_channels(true)
        .run_with_stats(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(stats.keys_merged, 1);
    assert_eq!(scene.animations[0].markers.len(), 4);

    // Slicing [1.0, 2.0] clamps both AttackWindow ranges to [0.0, 1.0] -> deduplicated to 1!
    SplitAnimationClips::new(vec![ClipSplitSpec::new(
        ClipSelector::Index(0),
        "SecondHalf",
        1.0,
        2.0,
    )])
    .run(&mut scene, &mut PassContext::new())
    .unwrap();
    assert_eq!(scene.animations[0].markers.len(), 1);
    assert_eq!(scene.animations[0].markers[0].name, "AttackWindow");
    assert!((scene.animations[0].markers[0].time - 0.0).abs() < 1e-9);
    assert!((scene.animations[0].markers[0].duration.unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn host_integration_out_of_order_arena_multi_skin_shared_mesh_and_vrm_recipe() {
    assert_eq!(VrmHumanoid::STANDARD_V1_BONES.len(), 55);
    let unique_v1: HashSet<&str> = VrmHumanoid::STANDARD_V1_BONES.iter().copied().collect();
    assert_eq!(unique_v1.len(), 55);
    for req in VrmHumanoid::REQUIRED_V1_BONES {
        assert!(unique_v1.contains(req));
    }

    // Build a GENUINELY out-of-order scene.nodes arena: NodeId(0) is the leaf, NodeId(2) is the root!
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut leaf = Node::new();
    leaf.name = Some("hair_tip".into());
    leaf.transform = AuthoredTransform::Matrix(Mat4::from_trs(
        Vec3::new(0.0, 0.25, 0.0),
        Quat::IDENTITY,
        Vec3::ONE,
    ));
    let mut mid = trs_node("spine_intermediate", Vec3::new(0.0, 0.4, 0.0));
    mid.source_index = Some(1);
    let mut root = trs_node("hips", Vec3::new(0.0, 0.9, 0.0));
    root.source_index = Some(2);

    let leaf_id = NodeId(0);
    let mid_id = NodeId(1);
    let root_id = NodeId(2);
    leaf.parent = Some(mid_id);
    mid.parent = Some(root_id);
    mid.children = vec![leaf_id];
    root.children = vec![mid_id];
    scene.nodes = vec![leaf, mid, root];
    scene.roots = vec![root_id];

    let mut toon_mat = Material::default();
    toon_mat.shading_model = ShadingModel::Toon;
    toon_mat.toon = Some(ToonFactors::default());
    let mat_id = scene.add_material(toon_mat);

    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [0.2, 0.0, 0.0], [0.0, 0.2, 0.0]].into(),
    );
    prim.material = Some(mat_id);
    prim.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0, 1, 0],
        vec![1.0, 1.0, 1.0],
    ));
    let mut shared_mesh = LogicalMesh::new(vec![prim]);
    shared_mesh.source_index = Some(0);
    let mesh_id = scene.add_mesh(shared_mesh);

    let worlds = scene.compute_world_transforms();
    // Skin 0: [leaf, root] (out of order, missing mid) -> reorders to [root, mid, leaf]
    let skin0 = Skin::new(
        vec![leaf_id, root_id],
        vec![
            worlds[leaf_id].inverse().unwrap(),
            worlds[root_id].inverse().unwrap(),
        ],
    );
    // Skin 1: [root, leaf] (different effective slot remap on the SAME shared mesh!) -> clones mesh
    let skin1 = Skin::new(
        vec![root_id, leaf_id],
        vec![
            worlds[root_id].inverse().unwrap(),
            worlds[leaf_id].inverse().unwrap(),
        ],
    );
    scene.skins.push(skin0);
    scene.skins.push(skin1);
    let inst0 = scene.add_mesh_instance(root_id, mesh_id).unwrap();
    scene[inst0].skin = Some(SkinId(0));
    let inst1 = scene.add_mesh_instance(root_id, mesh_id).unwrap();
    scene[inst1].skin = Some(SkinId(1));

    // VRM 0.x avatar + SpringBone leaf
    let mut sb = VrmSpringBone::new("0.x");
    sb.springs
        .push(VrmSpring::new(vec![VrmSpringJoint::new(leaf_id)]));
    let mut avatar = VrmAvatar::new("0.x");
    let mut meta = VrmMeta::default();
    meta.name = Some("HostAvatar".into());
    meta.authors = vec!["Author".into()];
    avatar.meta = Some(meta);
    avatar.humanoid = Some(minimal_vrm_humanoid(root_id));
    let mut vrm = VrmData::new(VrmSpecVersion::V0);
    vrm.avatar = Some(avatar);
    vrm.spring_bone = Some(sb);
    scene.vrm = Some(Box::new(vrm));

    let mut clip = AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: mid_id,
                    order: EulerOrder::Xyz,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [0.0, 1.2, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(root_id),
                AnimationInterpolation::Bezier,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![
                    [0.0, 0.9, 0.0],
                    [0.0, 0.9, 0.0],
                    [0.0, 1.1, 0.0],
                    [0.0, 1.1, 0.0],
                    [0.0, 0.9, 0.0],
                    [0.0, 0.9, 0.0],
                ]),
            ),
        ],
    );
    clip.name = Some("MasterTake".into());
    clip.source_index = Some(0);
    clip.markers = vec![AnimationMarker::new("Footstep", 1.25)];
    clip.metadata
        .insert("source".into(), MetadataValue::String("fbx".into()));
    scene.animations.push(clip);
    scene.validate().unwrap();

    Pipeline::for_character(SceneSpace::WGPU)
        .with_sanitize_animations(
            SanitizeAnimations::for_character().with_min_key_interval_sec(1e-9),
        )
        .with_reorder_skin_palette(
            ReorderSkinPalette::default()
                .with_intermediates(IntermediateJointPolicy::PromoteToJoints),
        )
        .with_stage(
            PassStage::Animation,
            SplitAnimationClips::new(vec![ClipSplitSpec::new(
                ClipSelector::Name("MasterTake".into()),
                "Walk",
                1.0,
                2.0,
            )]),
        )
        .run(&mut scene)
        .unwrap();

    // Shared mesh was cloned for distinct effective skin remaps, clearing source_index on both.
    assert_eq!(scene.meshes.len(), 2);
    assert_ne!(scene[inst0].mesh, scene[inst1].mesh);
    assert_eq!(scene[scene[inst0].mesh].source_index, None);
    assert_eq!(scene[scene[inst1].mesh].source_index, None);

    assert_eq!(scene.space, SceneSpace::WGPU);
    assert_eq!(
        scene.vrm.as_deref().unwrap().spec_version,
        VrmSpecVersion::V1
    );
    assert_eq!(scene.materials[0].shading_model, ShadingModel::Toon);
    let sb_v1 = scene.vrm.as_deref().unwrap().spring_bone.as_ref().unwrap();
    assert_eq!(sb_v1.springs[0].joints.len(), 2);
    let tail_id = sb_v1.springs[0].joints[1].node;
    assert_eq!(node_source_index(&scene, tail_id), None);

    assert_eq!(scene.animations.len(), 1);
    assert_eq!(animation_source_index(&scene, AnimationClipId(0)), None);
    for ch in &scene.animations[0].channels {
        assert!(!matches!(
            ch.target,
            AnimationTarget::NodeEulerRotation { .. }
        ));
        assert_ne!(ch.interpolation, AnimationInterpolation::Bezier);
    }

    for skin_idx in 0..2 {
        assert_eq!(scene.skins[skin_idx].joints, vec![root_id, mid_id, leaf_id]);
        assert_eq!(
            scene.skins[skin_idx].joint_parents(&scene),
            vec![None, Some(0), Some(1)]
        );
    }

    // Truly out-of-order arena [leaf=0, mid=1, root=2, tail=3] -> nodes_preorder returns [2, 1, 0, 3]!
    let order = scene.nodes_preorder();
    assert_eq!(order, vec![root_id, mid_id, leaf_id, tail_id]);
    let mut bone_of_node: HashMap<NodeId, usize> = HashMap::new();
    for (idx, &node_id) in order.iter().enumerate() {
        if let Some(parent) = scene[node_id].parent {
            assert!(bone_of_node[&parent] < idx);
        }
        let (t, r, s) = scene[node_id].transform.try_to_trs().unwrap();
        assert!(t.is_finite() && (r.length() - 1.0).abs() < 1e-5 && s.is_finite());
        bone_of_node.insert(node_id, idx);
    }

    // Reference verification via SceneEvaluator::with_vrm_constraints + VrmSpringBoneSolver.
    let evaluator = SceneEvaluator::with_vrm_constraints(&scene).unwrap();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    let mut springs = VrmSpringBoneSolver::new(&scene, &pose).unwrap();
    evaluator
        .evaluate_clip(&scene, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    springs.step(&scene, &mut pose, 1.0 / 60.0).unwrap();

    // Verify documented skin palette & MToon binding APIs from docs/guides/host-integration.md.
    let mut local_palette = Vec::new();
    pose.skin_palette_for_instance(&scene, inst0, &mut local_palette)
        .unwrap();
    assert_eq!(local_palette.len(), 3);
    let world_slice = pose.skin_palette_world(SkinId(0)).unwrap();
    assert_eq!(world_slice.len(), 3);
    let mut world_palette = Vec::new();
    scene.skins[0]
        .compute_palette(pose.worlds(), None, &mut world_palette)
        .unwrap();
    assert_eq!(world_palette, world_slice);

    for material in &scene.materials {
        if material.shading_model == ShadingModel::Toon
            && let Some(toon) = &material.toon
        {
            let shift_binding = material
                .bindings
                .iter()
                .find(|b| b.role == baozi::scene::TextureRole::ShadingShift);
            let _ = (
                toon.matcap_color,
                toon.outline_width_mode,
                shift_binding.map(|b| (b.uv_set, b.strength, b.transform)),
            );
        }
    }
}

#[test]
fn bake_euler_rotations_approximate_extrapolation_opt_in() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(trs_node("bone", Vec3::ZERO));
    let mut channel = AnimationChannel::new(
        AnimationTarget::NodeEulerRotation {
            node,
            order: EulerOrder::Xyz,
        },
        AnimationInterpolation::Linear,
        vec![0.0, 1.0],
        AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [0.5, 0.8, 0.3]]),
    );
    channel.extrapolation = AnimationExtrapolation::Linear;
    scene
        .animations
        .push(AnimationClip::new(1.0, vec![channel]));
    scene.validate().unwrap();

    // Default (`approximate_extrapolation = false`): leaves multi-axis Linear-extrapolated Euler
    // untouched and emits a diagnostic warning.
    let mut skipped = scene.clone();
    let mut ctx = PassContext::new();
    Pipeline::new()
        .with_bake_euler_rotations(BakeEulerRotations::default())
        .run_with(&mut skipped, &mut ctx)
        .unwrap();
    assert!(matches!(
        skipped.animations[0].channels[0].target,
        AnimationTarget::NodeEulerRotation { .. }
    ));
    assert!(
        ctx.into_diagnostics()
            .iter()
            .any(|d| d.pass == "bake_euler_rotations"),
        "expected warning when skipping Linear-extrapolated multi-axis Euler channel"
    );

    // Opt-in (`with_approximate_extrapolation(true)`): lowers to unit, hemisphere-aligned Slerp.
    let mut baked = scene;
    let mut ctx = PassContext::new();
    Pipeline::new()
        .with_bake_euler_rotations(
            BakeEulerRotations::default().with_approximate_extrapolation(true),
        )
        .run_with(&mut baked, &mut ctx)
        .unwrap();
    assert!(ctx.into_diagnostics().is_empty());
    let ch = &baked.animations[0].channels[0];
    assert_eq!(ch.target, AnimationTarget::NodeRotation(node));
    assert_eq!(ch.interpolation, AnimationInterpolation::Slerp);
    assert_eq!(ch.extrapolation, AnimationExtrapolation::Linear);
    let AnimationValues::Quat(quats) = &ch.values else {
        panic!("expected quaternion values");
    };
    assert!(quats.len() > 2);
    for pair in quats.windows(2) {
        let dot = pair[0][0] * pair[1][0]
            + pair[0][1] * pair[1][1]
            + pair[0][2] * pair[1][2]
            + pair[0][3] * pair[1][3];
        assert!(dot >= 0.0, "expected hemisphere-aligned quaternions");
    }
    baked.validate().unwrap();
}

#[test]
fn vrm_extended_collider_plane_default_normal_is_plus_z_on_import_and_export() {
    assert_eq!(VrmPlane::default().offset, [0.0, 0.0, 0.0]);
    assert_eq!(VrmPlane::default().normal, [0.0, 0.0, 1.0]);

    // Omitting `offset` and `normal` in `VRMC_springBone_extended_collider.shape.plane`
    // must default to offset=[0, 0, 0], normal=[0, 0, 1] per VRMC_springBone_extended_collider 1.0.
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_springBone", "VRMC_springBone_extended_collider"],
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "root" }],
        "extensions": {
            "VRMC_springBone": {
                "specVersion": "1.0",
                "colliders": [
                    {
                        "node": 0,
                        "shape": { "sphere": { "offset": [0.0, -10000.0, 0.0], "radius": 0.0 } },
                        "extensions": {
                            "VRMC_springBone_extended_collider": {
                                "specVersion": "1.0",
                                "shape": { "plane": {} }
                            }
                        }
                    },
                    {
                        "node": 0,
                        "shape": { "sphere": { "offset": [0.0, -10000.0, 0.0], "radius": 0.0 } },
                        "extensions": {
                            "VRMC_springBone_extended_collider": {
                                "specVersion": "1.0",
                                "shape": { "plane": { "normal": [0.0, 1.0, 0.0] } }
                            }
                        }
                    }
                ]
            }
        }
    });

    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("plane_defaults.gltf", gltf.to_string().as_bytes())
        .unwrap()
        .scene;
    let sb = scene.vrm.as_deref().unwrap().spring_bone.as_ref().unwrap();
    let default_plane = sb.colliders[0].shape.plane.as_ref().unwrap();
    assert_eq!(default_plane.offset, [0.0, 0.0, 0.0]);
    assert_eq!(default_plane.normal, [0.0, 0.0, 1.0]);
    let plus_y_plane = sb.colliders[1].shape.plane.as_ref().unwrap();
    assert_eq!(plus_y_plane.normal, [0.0, 1.0, 0.0]);

    // Export to glTF JSON and verify the raw JSON directly:
    // - default +Z omits `normal`
    // - explicit +Y MUST write `"normal": [0.0, 1.0, 0.0]`
    let (exported, _) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("plane_defaults_out.gltf", &scene)
        .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&exported).unwrap();
    let colliders = doc["extensions"]["VRMC_springBone"]["colliders"]
        .as_array()
        .unwrap();
    let p0 = &colliders[0]["extensions"]["VRMC_springBone_extended_collider"]["shape"]["plane"];
    assert!(
        p0.get("normal").is_none(),
        "default +Z plane normal should be omitted on export: {p0}"
    );
    let p1 = &colliders[1]["extensions"]["VRMC_springBone_extended_collider"]["shape"]["plane"];
    assert_eq!(
        p1["normal"],
        serde_json::json!([0.0, 1.0, 0.0]),
        "+Y plane normal must be explicitly serialized on export: {p1}"
    );

    // Round-trip both back through strict import.
    let reimported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("plane_defaults_out.gltf", &exported)
        .unwrap()
        .scene;
    let rt_sb = reimported
        .vrm
        .as_deref()
        .unwrap()
        .spring_bone
        .as_ref()
        .unwrap();
    assert_eq!(
        rt_sb.colliders[0].shape.plane.as_ref().unwrap().normal,
        [0.0, 0.0, 1.0]
    );
    assert_eq!(
        rt_sb.colliders[1].shape.plane.as_ref().unwrap().normal,
        [0.0, 1.0, 0.0]
    );
}

#[test]
fn host_importer_with_postprocess_preserves_mesh_origin_source_index_across_skin_split() {
    use baozi::scene::MeshId;
    use base64::Engine as _;

    // Minimal valid glTF with 1 shared skinned mesh (source_index = 0) bound to 2 skins
    // whose DFS pre-orders diverge: skin 0 is [root=0, child=1], skin 1 is [child=1, root=0].
    let mut bin = Vec::new();
    // 0..36: 3 positions (VEC3 f32)
    for v in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    // 36..48: 3 JOINTS_0 (VEC4 u8) -> joint 0 and joint 1
    for j in [[0_u8, 1, 0, 0]; 3] {
        bin.extend_from_slice(&j);
    }
    // 48..96: 3 WEIGHTS_0 (VEC4 f32)
    for w in [[0.6_f32, 0.4, 0.0, 0.0]; 3] {
        for c in w {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    // 96..224: 2 identity MAT4 IBMs (128 bytes)
    let id_mat: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    for _ in 0..2 {
        for c in id_mat {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let data_uri = format!(
        "data:application/octet-stream;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bin)
    );
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 2, 3] }],
        "nodes": [
            { "name": "Root", "children": [1] },
            { "name": "Child", "translation": [0.0, 1.0, 0.0] },
            { "name": "InstA", "mesh": 0, "skin": 0 },
            { "name": "InstB", "mesh": 0, "skin": 1 }
        ],
        "skins": [
            { "joints": [0, 1], "inverseBindMatrices": 3 },
            { "joints": [1, 0], "inverseBindMatrices": 3 }
        ],
        "meshes": [{
            "name": "SharedBody",
            "primitives": [{
                "attributes": { "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 }
            }]
        }],
        "buffers": [{ "uri": data_uri, "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 12, "target": 34962 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 48, "target": 34962 },
            { "buffer": 0, "byteOffset": 96, "byteLength": 128 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0] },
            { "bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4" },
            { "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" }
        ]
    });

    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_postprocess(Pipeline::new().with_reorder_skin_palette(
            ReorderSkinPalette::default().with_intermediates(IntermediateJointPolicy::Preserve),
        ))
        .read_bytes("shared_skin_split.gltf", gltf.to_string().as_bytes())
        .unwrap();

    assert_eq!(report.scene.meshes.len(), 2);
    let m0 = MeshId(0);
    let m1 = MeshId(1);
    assert_eq!(report.scene[m0].source_index, None);
    assert_eq!(report.scene[m1].source_index, None);
    assert_eq!(report.mesh_origin_source_index(m0), Some(0));
    assert_eq!(report.mesh_origin_source_index(m1), Some(0));
    let remap = report.postprocess_remap.as_ref().unwrap();
    assert_eq!(remap.mesh_origin(m0), Some(MeshId(0)));
    assert_eq!(remap.mesh_origin(m1), Some(MeshId(0)));
    assert_eq!(
        remap.meshes_from(MeshId(0)).collect::<Vec<_>>(),
        vec![m0, m1]
    );
}
