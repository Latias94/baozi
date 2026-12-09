use std::{collections::HashSet, f32::consts::FRAC_1_SQRT_2};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, InfluenceRows, LogicalMesh, Mat4, MeshInstanceId,
    MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, Primitive, Quat, Scene, SceneSpace, Skin,
    SkinId, TopologyKind, Vec3,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_export::{ExportErrorKind, ExportMode, ExportOptions, ExportRegistry, Exporter};
use baozi_export_usd::UsdExporter;
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

const ENCODINGS: [&str; 3] = ["avatar.usda", "avatar.usdc", "avatar.usdz"];
const TIMES: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
const DEFAULTS: [f32; 3] = [0.25, 0.375, 0.75];
const WEIGHT_ROWS: [[f32; 3]; 5] = [
    [0.0, 0.375, 0.25],
    [0.375, 0.375, 0.25],
    [0.75, 0.375, 0.5],
    [0.875, 0.375, 0.75],
    [1.0, 0.375, 0.75],
];

fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(UsdExporter).unwrap();
    Exporter::new(registry)
}

fn export(name: &str, scene: &Scene) -> Vec<u8> {
    let (assets, report) = exporter()
        .with_mode(ExportMode::Strict)
        .export_to_memory(name, scene)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{name}");
    assets.primary
}

fn import(name: &str, bytes: &[u8]) -> Scene {
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes(name, bytes)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    report.scene
}

fn avatar() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.name = Some("Avatar".into());
    scene
}

fn translation(translation: Vec3) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn mesh(
    scene: &mut Scene,
    skin: Option<SkinId>,
    name: &str,
    transform: AuthoredTransform,
    morphs: &[(&str, f32, [f32; 3])],
) -> MeshInstanceId {
    let mut part = Primitive::new(
        TopologyKind::Triangles,
        vec![[1.0_f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3]].into(),
    );
    if skin.is_some() {
        part.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![0; 3],
            vec![1.0; 3],
        ));
    }
    for &(_, _, offset) in morphs {
        part.morph_deltas
            .push(
                MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                    indices: vec![0],
                    values: vec![offset],
                })),
            );
    }
    let mut mesh = LogicalMesh::new(vec![part]);
    mesh.name = Some(name.into());
    for &(name, weight, _) in morphs {
        mesh.morph_targets
            .push(MorphTargetInfo::default().with_name(Some(name.into())));
        mesh.default_morph_weights.push(weight);
    }
    let mesh = scene.add_mesh(mesh);
    let mut node = Node::new();
    node.transform = transform;
    let node = scene.add_root_node(node);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = skin;
    instance
}

fn shared_scene() -> Scene {
    let mut scene = avatar();
    let mut joint = Node::new();
    joint.transform = translation(Vec3::new(2.0, 1.0, 0.0));
    let joint = scene.add_root_node(joint);
    let inverse_bind = translation(Vec3::new(-1.0, -2.0, 0.0)).to_matrix();
    let skin = Some(scene.add_skin(Skin::new(vec![joint], vec![inverse_bind])));
    mesh(
        &mut scene,
        skin,
        "garment",
        translation(Vec3::new(5.0, 8.0, 0.0)),
        &[],
    );
    let body = mesh(
        &mut scene,
        skin,
        "body",
        AuthoredTransform::Trs {
            translation: Vec3::new(4.0, -5.0, 1.0),
            rotation: Quat::from_xyzw(0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2),
            scale: Vec3::new(2.0, 1.0, 3.0),
        },
        &[
            ("smile", 0.125, [1.0, 0.0, 0.0]),
            ("muscular", 0.375, [0.0, 0.0, 2.0]),
        ],
    );
    scene[body].morph_weights = Some(DEFAULTS[..2].to_vec());
    let eyelashes = mesh(
        &mut scene,
        skin,
        "eyelashes",
        translation(Vec3::new(-3.0, 2.0, 4.0)),
        &[("smile", 0.75, [0.0, 1.0, 0.0])],
    );
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(joint),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[2.0, 1.0, 0.0], [3.0, 2.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance: body,
                    target_index: 0,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 0.5, 1.0],
                AnimationValues::Scalar(vec![0.0, 0.75, 1.0]),
            ),
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(eyelashes),
                AnimationInterpolation::Linear,
                vec![0.25, 0.75],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.25, 0.75],
                },
            ),
        ],
    ));
    scene
}

fn instance(scene: &Scene, name: &str) -> MeshInstanceId {
    let index = scene
        .mesh_instances
        .iter()
        .position(|instance| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing mesh {name}"));
    MeshInstanceId::try_from(index).unwrap()
}

fn vertices(scene: &Scene, instance: MeshInstanceId, time: Option<f64>) -> Vec<[f64; 3]> {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(scene).unwrap();
    if let Some(time) = time {
        evaluator
            .evaluate_clip(scene, AnimationClipId(0), time, &mut pose)
            .unwrap();
    }
    let mut output = EvaluatedPrimitive::default();
    evaluator
        .deform_positions_f64_at(scene, &pose, instance, 0, 0, &mut output)
        .unwrap();
    output.positions_f64().to_vec()
}

fn assert_point(actual: [f64; 3], expected: [f64; 3], context: &str) {
    let distance_squared = actual
        .into_iter()
        .zip(expected)
        .map(|(actual, expected)| (actual - expected).powi(2))
        .sum::<f64>();
    assert!(
        distance_squared <= 1e-10,
        "{context}: {actual:?} vs {expected:?}"
    );
}

fn values<'a>(text: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(move |line| line.trim_start().strip_prefix(prefix))
}

fn only_value<'a>(text: &'a str, prefix: &'a str) -> &'a str {
    let mut found = values(text, prefix);
    let first = found.next().unwrap_or_else(|| panic!("missing {prefix}"));
    assert!(found.next().is_none(), "duplicate {prefix}");
    first
}

fn assert_bindings(text: &str, mesh_count: usize) {
    for (schema, relationship, count) in [
        ("def Skeleton \"", "rel skel:skeleton = ", mesh_count),
        (
            "def SkelAnimation \"",
            "rel skel:animationSource = ",
            mesh_count + 1,
        ),
    ] {
        let name = only_value(text, schema).split_once('"').unwrap().0;
        let target = format!("</Avatar/{name}>");
        let bindings = values(text, relationship).collect::<Vec<_>>();
        assert_eq!(bindings, vec![target.as_str(); count]);
    }
    let binds =
        values(text, "uniform matrix4d primvars:skel:geomBindTransform = ").collect::<Vec<_>>();
    assert_eq!(
        binds,
        vec!["((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))"; mesh_count]
    );
}

fn tokens(text: &str) -> Vec<&str> {
    text.split('"').skip(1).step_by(2).collect()
}

fn floats(text: &str) -> Vec<f32> {
    text.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|value| value.trim().parse().unwrap())
        .collect()
}

fn assert_weight_table(text: &str) {
    let rig_tokens = tokens(only_value(text, "uniform token[] blendShapes = "));
    assert_eq!(rig_tokens.len(), 3);
    assert_eq!(rig_tokens.iter().collect::<HashSet<_>>().len(), 3);
    let subsets = values(text, "uniform token[] skel:blendShapes = ")
        .map(tokens)
        .collect::<Vec<_>>();
    let [body, eyelashes] = subsets.as_slice() else {
        panic!("expected two morphed meshes")
    };
    assert_eq!((body.len(), eyelashes.len()), (2, 1));
    assert_eq!(
        rig_tokens,
        body.iter().chain(eyelashes).copied().collect::<Vec<_>>()
    );
    assert_eq!(
        floats(only_value(text, "float[] blendShapeWeights = ")),
        DEFAULTS
    );

    let (_, samples) = text
        .split_once("float[] blendShapeWeights.timeSamples = {\n")
        .unwrap();
    let rows = samples
        .lines()
        .map(str::trim)
        .take_while(|line| *line != "}")
        .map(|row| {
            let (time, weights) = row.trim_end_matches(',').split_once(':').unwrap();
            (time.parse::<f64>().unwrap(), floats(weights))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        TIMES
            .into_iter()
            .zip(WEIGHT_ROWS.map(|row| row.to_vec()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn shared_skin_roundtrips_independent_morphs_and_unmorphed_garment() {
    let source = shared_scene();
    for name in ENCODINGS {
        let bytes = export(name, &source);
        if name.ends_with(".usda") {
            let text = str::from_utf8(&bytes).unwrap();
            assert_bindings(text, 3);
            assert_weight_table(text);
        }
        let restored = import(name, &bytes);
        assert_eq!(restored.skins.len(), 1, "{name}");
        let [clip] = restored.animations.as_slice() else {
            panic!("{name}: expected one timeline")
        };
        for (mesh_name, targets, columns) in [
            ("garment", &[][..], 0..0),
            ("body", &["smile", "muscular"][..], 0..2),
            ("eyelashes", &["smile"][..], 2..3),
        ] {
            let original = instance(&source, mesh_name);
            let imported = instance(&restored, mesh_name);
            assert_eq!(
                restored[imported].skin,
                Some(SkinId(0)),
                "{name}: {mesh_name}"
            );
            let mesh = &restored[restored[imported].mesh];
            let names = mesh
                .morph_targets
                .iter()
                .map(|target| target.name.as_deref().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(names, targets);
            assert_eq!(mesh.default_morph_weights, DEFAULTS[columns.clone()]);
            let track = clip.channels.iter().find(|channel| {
                channel.target == AnimationTarget::MeshInstanceMorphWeights(imported)
            });
            if targets.is_empty() {
                assert!(track.is_none());
            } else {
                let track = track.unwrap();
                assert_eq!(track.timestamps, TIMES);
                assert_eq!(
                    track.values,
                    AnimationValues::MorphWeights {
                        target_count: targets.len(),
                        values: WEIGHT_ROWS
                            .iter()
                            .flat_map(|row| row[columns.clone()].iter().copied())
                            .collect(),
                    }
                );
            }
            for time in [None, Some(0.0), Some(0.5), Some(1.0)] {
                let expected = vertices(&source, original, time);
                let actual = vertices(&restored, imported, time);
                assert_eq!(actual.len(), expected.len());
                for (actual, expected) in actual.into_iter().zip(expected) {
                    assert_point(
                        actual,
                        expected,
                        &format!("{name}: {mesh_name} at {time:?}"),
                    );
                }
            }
        }
    }
}

#[test]
fn static_morphs_create_a_shared_animation_for_the_whole_rig() {
    let mut scene = shared_scene();
    scene.animations.clear();
    let bytes = export("avatar.usda", &scene);
    let text = str::from_utf8(&bytes).unwrap();
    assert_bindings(text, 3);
    assert_eq!(
        floats(only_value(text, "float[] blendShapeWeights = ")),
        DEFAULTS
    );
    assert!(!text.contains("blendShapeWeights.timeSamples"));

    let restored = import("avatar.usda", &bytes);
    assert_eq!(restored.skins.len(), 1);
    assert!(restored.animations.is_empty());
    for mesh_name in ["garment", "body", "eyelashes"] {
        let imported = instance(&restored, mesh_name);
        assert_eq!(restored[imported].skin, Some(SkinId(0)));
        assert_eq!(
            vertices(&restored, imported, None),
            vertices(&scene, instance(&scene, mesh_name), None)
        );
    }
}

#[test]
fn usdz_trajectory_morphs_before_rotating_the_shared_skin() {
    let mut scene = avatar();
    let joint = scene.add_root_node(Node::new());
    let skin = Some(scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY])));
    mesh(&mut scene, skin, "garment", translation(Vec3::ZERO), &[]);
    let body = mesh(
        &mut scene,
        skin,
        "body",
        translation(Vec3::ZERO),
        &[("smile", 0.0, [1.0, 0.0, 0.0])],
    );
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeRotation(joint),
                AnimationInterpolation::Slerp,
                vec![0.0, 1.0],
                AnimationValues::Quat(vec![
                    Quat::IDENTITY.to_array(),
                    [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2],
                ]),
            ),
            AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance: body,
                    target_index: 0,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0, 1.0]),
            ),
        ],
    ));

    let name = "trajectory.usdz";
    let restored = import(name, &export(name, &scene));
    assert_eq!(restored.skins.len(), 1);
    let mid = std::f64::consts::FRAC_1_SQRT_2;
    for (mesh_name, points) in [
        (
            "body",
            [
                [1.0, 0.0, 0.0],
                [1.06066017, 1.06066017, 0.0],
                [0.0, 2.0, 0.0],
            ],
        ),
        (
            "garment",
            [[1.0, 0.0, 0.0], [mid, mid, 0.0], [0.0, 1.0, 0.0]],
        ),
    ] {
        let imported = instance(&restored, mesh_name);
        assert_eq!(restored[imported].skin, Some(SkinId(0)));
        for (time, point) in [0.0, 0.5, 1.0].into_iter().zip(points) {
            let actual = vertices(&restored, imported, Some(time))[0];
            assert_point(actual, point, &format!("{mesh_name} at {time}"));
        }
    }
}

fn two_clips() -> Scene {
    let mut scene = avatar();
    let body = mesh(
        &mut scene,
        None,
        "body",
        translation(Vec3::new(0.0, 2.0, 0.0)),
        &[("smile", 0.125, [1.0, 0.0, 0.0])],
    );
    for (name, duration, weight) in [("idle", 1.0, 0.25), ("action_pose", 2.0, 1.0)] {
        let mut clip = AnimationClip::new(
            duration,
            vec![AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance: body,
                    target_index: 0,
                },
                AnimationInterpolation::Linear,
                vec![0.0, duration],
                AnimationValues::Scalar(vec![0.0, weight]),
            )],
        );
        clip.name = Some(name.into());
        scene.animations.push(clip);
    }
    scene
}

#[test]
fn timeline_clip_selection_changes_the_exported_motion_and_duration() {
    let scene = two_clips();
    let exporter = exporter();
    let name = "avatar.usda";
    let action = ExportOptions::new().with_animation_clip("action_pose");
    for (options, clip, duration, point, diagnostic) in [
        (
            ExportOptions::new(),
            "idle",
            1.0,
            [1.25, 2.0, 0.0],
            "usd.animation_clips",
        ),
        (
            action.clone(),
            "action_pose",
            2.0,
            [1.5, 2.0, 0.0],
            "usd.multiple_animations",
        ),
    ] {
        let (assets, report) = exporter
            .export_to_memory_with(name, &scene, &options)
            .unwrap();
        let text = str::from_utf8(&assets.primary).unwrap();
        assert!(only_value(text, "def Skeleton \"").starts_with("MorphRig"));
        assert_eq!(only_value(text, "documentation = "), format!("\"{clip}\""));
        let restored = import(name, &assets.primary);
        assert!(restored.skins.is_empty());
        assert_eq!(restored.animations.len(), 1);
        assert_eq!(restored.animations[0].duration, duration);
        assert_point(
            vertices(&restored, instance(&restored, "body"), Some(1.0))[0],
            point,
            clip,
        );
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, diagnostic);
    }
    let strict = action.with_mode(ExportMode::Strict);
    let error = exporter
        .export_to_memory_with(name, &scene, &strict)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "usd.multiple_animations",
            ..
        }
    ));
}

#[test]
fn timeline_clip_selection_rejects_missing_and_ambiguous_names() {
    let mut scene = two_clips();
    scene.animations.push(scene.animations[1].clone());
    for (name, reason) in [("missing", "not found"), ("action_pose", "ambiguous")] {
        let options = ExportOptions::new().with_animation_clip(name);
        let Err(error) = exporter().export_to_memory_with("avatar.usda", &scene, &options) else {
            panic!("selecting {name:?} unexpectedly succeeded");
        };
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message)
            if message.contains(name) && message.contains(reason)),
            "{error}"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn openusd_tools_validate_the_shared_rig_encodings() {
    use std::{fs, io::ErrorKind, process::Command};

    let scene = shared_scene();
    let temporary = tempfile::tempdir().unwrap();
    for name in ENCODINGS {
        let path = temporary.path().join(name);
        fs::write(&path, export(name, &scene)).unwrap();
        for (tool, flag) in [("usdchecker", "--strict"), ("usdcat", "--loadOnly")] {
            let result = match Command::new(tool)
                .env("PXR_WORK_THREAD_LIMIT", "1")
                .arg(flag)
                .arg(&path)
                .output()
            {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                result => result.unwrap(),
            };
            let stdout = String::from_utf8_lossy(&result.stdout);
            let stderr = unexpected_usd_stderr(&result.stderr);
            assert!(
                result.status.success() && stderr.is_empty(),
                "{tool} {flag} {name}: {stdout}\n{stderr}"
            );
            println!("{tool} {flag} {name}: {stdout}");
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn unexpected_usd_stderr(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty()
                && !(trimmed.contains("RegisterBehaviorForPrimTypeId")
                    && trimmed.contains("usdShade/connectableAPIBehavior.cpp")
                    && trimmed.contains("UsdShade Connectable behavior already registered"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
