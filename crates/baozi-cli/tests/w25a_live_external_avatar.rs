#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::model::csg::CsgControl;
use baozi::model::external::MemoryAssetResolver;
use baozi::model::recipe::text::parse_recipe_bzi;
use baozi::model::{CompileOptions, ModelBudget, compile_recipe};
use baozi::scene::{
    AnimationClipId, AuthoredTransform, InfluenceRows, LogicalMesh, MeshInstanceId, MorphDelta,
    MorphTargetDeltas, MorphTargetInfo, Node, Primitive, Skin, TopologyKind,
};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Mat4, Quat, Scene, SceneSpace, Vec3};
use serde_json::Value;

const SOURCE: &str = r#"bzi 1
option up_axis = +Y
body = external_part("avatar.glb")
panel = box(1m, 1m, 1m)
"#;

#[track_caller]
fn cli(dir: &Path, args: &[&str], success: bool) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn write_avatar(dir: &Path, names: &[&str]) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut ancestor = Node::new();
    ancestor.name = Some("ancestor".into());
    ancestor.transform = AuthoredTransform::Trs {
        translation: Vec3::new(2.0, -1.0, 3.0),
        rotation: Quat::from([
            std::f32::consts::FRAC_1_SQRT_2,
            0.0,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ]),
        scale: Vec3::ONE,
    };
    let ancestor = scene.add_root_node(ancestor);
    let mut arm = Node::new();
    arm.name = Some("arm".into());
    arm.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.0, 2.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let arm = scene.add_child_node(ancestor, arm).unwrap();
    let inverse_bind = Mat4::from_trs(Vec3::new(0.0, 0.0, -2.0), Quat::IDENTITY, Vec3::ONE);
    let mut skin = Skin::new(vec![arm], vec![inverse_bind]);
    skin.skeleton = Some(arm);
    let skin = scene.add_skin(skin);
    for &name in names {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[1.0_f32, 0.0, 0.0], [1.0, 0.25, 0.0], [0.0, 0.25, 0.0]].into(),
        );
        primitive.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![0; 3],
            vec![1.0; 3],
        ));
        primitive.morph_deltas = vec![
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                [
                    1.0, 0.0, 0.0
                ];
                3
            ]))),
        ];
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.name = Some(name.into());
        mesh.morph_targets
            .push(MorphTargetInfo::default().with_name(Some("smile".into())));
        mesh.default_morph_weights = vec![0.0];
        let mesh = scene.add_mesh(mesh);
        let mut host = Node::new();
        host.name = Some(format!("{name}_node"));
        let host = scene.add_child_node(ancestor, host).unwrap();
        let instance = scene.add_mesh_instance(host, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join("avatar.glb"), &scene)
        .unwrap();
}

fn read_glb(path: &Path) -> Scene {
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(path)
        .unwrap()
        .scene
}

fn glb_json(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(&bytes[16..20], b"JSON");
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

fn compile_core(dir: &Path, source: &str) -> Scene {
    let budget = ModelBudget::default();
    let recipe =
        parse_recipe_bzi(source, &budget, &Default::default(), &Default::default()).unwrap();
    let mut assets = MemoryAssetResolver::new();
    assets.insert("avatar.glb", read_glb(&dir.join("avatar.glb")));
    compile_recipe(
        recipe.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut assets,
        CsgControl::default(),
    )
    .unwrap()
    .scene
}

fn instance(scene: &Scene, name: &str) -> MeshInstanceId {
    scene
        .mesh_instances_iter()
        .find(|(_, instance)| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap()
        .0
}

fn sampled(scene: &Scene, time: f64) -> (SceneEvaluator, ScenePose) {
    assert_eq!(scene.animations.len(), 1);
    let evaluator = SceneEvaluator::default();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(scene, AnimationClipId::new(0), time, &mut pose)
        .unwrap();
    (evaluator, pose)
}

fn deformed(
    evaluator: &SceneEvaluator,
    scene: &Scene,
    pose: &ScenePose,
    id: MeshInstanceId,
) -> Vec<[f64; 3]> {
    let mut out = EvaluatedPrimitive::default();
    evaluator
        .deform_positions_f64_at(scene, pose, id, 0, 0, &mut out)
        .unwrap();
    out.positions_f64().to_vec()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

const TOLERANCE: f64 = 1e-5;

#[track_caller]
fn near(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        distance(actual, expected) <= TOLERANCE,
        "{actual:?} vs {expected:?}"
    );
}

#[test]
fn morph_then_skin_and_shared_garment_follow_the_analytic_pose_in_core_and_glb() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = format!(
        r#"{SOURCE}
node {{ name: coat, source: panel, transform: {{ translate: [6.5m, 12.5m, 15.5m] }},
    skin: {{ from_placement: avatar, weights: {{ kind: rigid, joint: arm }} }} }}
node {{ name: stage, transform: {{ translate: [5m, 7m, 11m], rotate_deg: [0, 0, 90deg] }},
    children: [{{ name: avatar, source: body, transform: {{ translate: [2m, 0, 1m] }} }}] }}
animation {{ clip: lift, target: "avatar/arm", timestamps: [0s, 1s],
    values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0deg, 90deg] }} }} }}
animation {{ clip: lift, target: avatar, timestamps: [0s, 1s],
    values: {{ morph_weight: {{ channel: smile, values: [0, 1] }} }} }}
"#
    );
    fs::write(dir.join("recipe.bzi"), &source).unwrap();
    let checked = cli(dir, &["check", "recipe.bzi", "--json"], true);
    let checked: Value = serde_json::from_slice(&checked.stdout).unwrap();
    let digest = checked["files"][0]["lowered_digest"].as_str().unwrap();
    cli(dir, &["fmt", "recipe.bzi"], true);
    let formatted = fs::read(dir.join("recipe.bzi")).unwrap();
    cli(dir, &["fmt", "recipe.bzi"], true);
    cli(dir, &["fmt", "--check", "recipe.bzi"], true);
    assert_eq!(fs::read(dir.join("recipe.bzi")).unwrap(), formatted);
    let checked = cli(dir, &["check", "recipe.bzi", "--json"], true);
    let checked: Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(checked["files"][0]["lowered_digest"].as_str(), Some(digest));

    write_avatar(dir, &["face"]);
    cli(dir, &["build", "recipe.bzi", "--dry-run"], true);
    cli(dir, &["build", "recipe.bzi", "result.glb"], true);
    let output = dir.join("result.glb");
    assert_eq!(glb_json(&output)["skins"].as_array().unwrap().len(), 1);

    let unanchor = |[x, y, z]: [f64; 3]| [y - 11.0, z - 15.0, x - 6.0];
    for scene in [compile_core(dir, &source), read_glb(&output)] {
        assert_eq!(scene.skins.len(), 1);
        let face = instance(&scene, "face");
        let coat = instance(&scene, "coat");
        assert_eq!(scene[face].skin, scene[coat].skin);
        assert!(scene[coat].skin.is_some());
        assert!(scene[scene[coat].mesh].morph_targets.is_empty());
        for (time, expected_body) in [
            (0.0, [1.0, 0.0, 0.0]),
            (0.5, [1.0606601717798212, 1.0606601717798212, 0.0]),
            (1.0, [0.0, 2.0, 0.0]),
        ] {
            let (evaluator, pose) = sampled(&scene, time);
            near(
                unanchor(deformed(&evaluator, &scene, &pose, face)[0]),
                expected_body,
            );
            let (sin, cos) = (time * std::f64::consts::FRAC_PI_2).sin_cos();
            let coat_world = deformed(&evaluator, &scene, &pose, coat);
            let corners: Vec<_> = [1.0, 2.0]
                .into_iter()
                .flat_map(|x| {
                    [0.0, 1.0].into_iter().flat_map(move |y| {
                        [0.0, 1.0].map(|z| [x * cos - y * sin, x * sin + y * cos, z])
                    })
                })
                .collect();
            for expected in &corners {
                assert!(
                    coat_world
                        .iter()
                        .any(|&p| distance(unanchor(p), *expected) <= TOLERANCE),
                    "missing garment corner {expected:?} at {time}s: {coat_world:?}"
                );
            }
            for p in coat_world {
                assert!(
                    corners
                        .iter()
                        .any(|&expected| distance(unanchor(p), expected) <= TOLERANCE),
                    "unexpected garment vertex {:?} at {time}s",
                    unanchor(p)
                );
            }
        }
    }
}

#[test]
fn shared_skin_with_rotated_nonuniform_frames_survives_strict_glb_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_avatar(dir, &["face"]);
    let source = format!(
        r#"{SOURCE}
node {{ name: coat, source: panel, transform: {{ translate: [5m, 0, 3m], rotate_deg: [0, 0, 45deg], scale: [-1, 2, 1] }},
    skin: {{ from_placement: avatar, weights: {{ kind: rigid, joint: arm }} }} }}
node {{ name: avatar, source: body, transform: {{ scale: [2, 3, 4] }} }}
animation {{ target: "avatar/arm", timestamps: [0, 1],
    values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0, 90] }} }} }}
"#,
    );
    fs::write(dir.join("recipe.bzi"), &source).unwrap();
    let output = dir.join("result.glb");
    cli(dir, &["build", "recipe.bzi", "result.glb"], true);
    assert_eq!(glb_json(&output)["skins"].as_array().unwrap().len(), 1);
    for scene in [compile_core(dir, &source), read_glb(&output)] {
        for time in [0.0, 1.0] {
            let (evaluator, pose) = sampled(&scene, time);
            let vertices = deformed(&evaluator, &scene, &pose, instance(&scene, "coat"));
            let d = std::f64::consts::FRAC_1_SQRT_2;
            for x in [-0.5, 0.5] {
                for y in [-1.0, 1.0] {
                    for z in [-0.5, 0.5] {
                        let rest = [5.0 - d * (x + y), d * (y - x), 3.0 + z];
                        let expected = if time == 0.0 {
                            rest
                        } else {
                            // In the bind frame, turn (x, y, z) into (-y, x, z) then reapply the ancestor.
                            [10.0 - rest[2] / 2.0, rest[1], 4.0 + rest[0] * 2.0]
                        };
                        assert!(
                            vertices.iter().any(|&p| distance(p, expected) <= TOLERANCE),
                            "missing garment corner {expected:?} at {time}s"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn two_glb_placements_have_independent_sampled_weights_and_joints() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_avatar(dir, &["face"]);
    let source = format!(
        r##"{SOURCE}
node {{ name: hero_a, source: body, morph_weights: {{ smile: 0.25 }} }}
node {{ name: hero_b, source: body, morph_weights: {{ smile: 0.75 }}, transform: {{ translate: [10m, 0, 0] }} }}
animation {{ clip: lift, target: "hero_a/arm", timestamps: [0, 1], values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0, 90] }} }} }}
animation {{ clip: lift, target: "hero_b/arm", timestamps: [0, 1], values: {{ axis_angle_deg: {{ axis: [0, 0, 1], angles_deg: [0, -90] }} }} }}
animation {{ clip: lift, target: "hero_a/#0", timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0, 1] }} }} }}
animation {{ clip: lift, target: "hero_b/face_node", timestamps: [0, 1], values: {{ morph_weight: {{ channel: smile, values: [0, 0.5] }} }} }}
"##
    );
    fs::write(dir.join("recipe.bzi"), &source).unwrap();
    cli(dir, &["build", "recipe.bzi", "result.glb"], true);
    let output = dir.join("result.glb");
    assert_eq!(glb_json(&output)["skins"].as_array().unwrap().len(), 2);
    for scene in [compile_core(dir, &source), read_glb(&output)] {
        assert_eq!(scene.skins.len(), 2);
        assert_ne!(scene.skins[0].joints, scene.skins[1].joints);
        assert_eq!(scene.mesh_instances.len(), 2);
        assert_ne!(scene.mesh_instances[0].skin, scene.mesh_instances[1].skin);
        let (evaluator, pose) = sampled(&scene, 0.5);
        for (index, (id, instance)) in scene.mesh_instances_iter().enumerate() {
            let (rest, weight, sign, offset) =
                [(0.25, 0.5, 1.0, 0.0), (0.75, 0.25, -1.0, 10.0)][index];
            assert_eq!(instance.morph_weights.as_deref(), Some([rest].as_slice()));
            assert_eq!(pose.morph_weights(id), Some([weight].as_slice()));
            let d = (1.0 + f64::from(weight)) * std::f64::consts::FRAC_1_SQRT_2;
            near(
                deformed(&evaluator, &scene, &pose, id)[0],
                [2.0 + offset + d, -1.0, 3.0 + sign * d],
            );
        }
    }
}

#[test]
fn check_defers_glb_morph_names_and_qualified_weights_build_independently() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(
        dir.join("recipe.bzi"),
        format!("{SOURCE}node {{ name: avatar, source: body, morph_weights: {{ smile: 0.5 }} }}"),
    )
    .unwrap();
    cli(dir, &["check", "recipe.bzi"], true);
    write_avatar(dir, &["face", "eyelashes"]);
    let result = cli(dir, &["build", "recipe.bzi", "--dry-run"], false);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        error.contains("ambiguous morph target")
            && error.contains("<mesh_or_node_name>/<morph_name>"),
        "{error}"
    );
    fs::write(dir.join("recipe.bzi"), format!(r#"{SOURCE}node {{ name: avatar, source: body, morph_weights: {{ "face/smile": 0.8, "eyelashes/smile": 0.3 }} }}"#)).unwrap();
    cli(dir, &["check", "recipe.bzi"], true);
    cli(dir, &["build", "recipe.bzi", "result.glb"], true);
    let scene = read_glb(&dir.join("result.glb"));
    assert_eq!(
        scene[instance(&scene, "face")].morph_weights,
        Some(vec![0.8])
    );
    assert_eq!(
        scene[instance(&scene, "eyelashes")].morph_weights,
        Some(vec![0.3])
    );
}
