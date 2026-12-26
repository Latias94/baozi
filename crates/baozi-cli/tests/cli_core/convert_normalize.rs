use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::export::Exporter;
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationMarker, AnimationTarget,
    AnimationValues, Node, Scene, SceneSpace, vrm::VrmSpecVersion,
};
use baozi::{Aabb, Importer};

fn convert(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .arg("convert")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn converts_center_ground_and_extent_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 2 4 6\nv 6 4 6\nv 2 6 8\nf 1 2 3\n",
    )
    .unwrap();
    for (flags, bounds) in [
        (&["--center"][..], [[-2.0, -1.0, -1.0], [2.0, 1.0, 1.0]]),
        (
            &["--ground", "--normalize-extent", "2"][..],
            [[-1.0, 0.0, -0.5], [1.0, 1.0, 0.5]],
        ),
        (
            &["--normalize-extent", "2"][..],
            [[1.0, 2.0, 3.0], [3.0, 3.0, 4.0]],
        ),
    ] {
        let args = [
            &["triangle.obj", "normalized.ply", "--overwrite"][..],
            flags,
        ]
        .concat();
        let output = convert(dir.path(), &args);
        assert!(output.status.success(), "{flags:?}: {output:?}");
        let imported = Importer::default()
            .read_file(dir.path().join("normalized.ply"))
            .unwrap();
        assert_eq!(imported.scene.compute_bounds(), Some(Aabb::from(bounds)));
    }

    let output = convert(dir.path(), &["triangle.obj", "triangle.glb"]);
    assert!(output.status.success(), "{output:?}");
    let output = convert(
        dir.path(),
        &[
            "triangle.glb",
            "normalized.glb",
            "--center",
            "--normalize-extent",
            "2",
            "--loss-policy",
            "strict",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let imported = Importer::default()
        .read_file(dir.path().join("normalized.glb"))
        .unwrap();
    assert_eq!(imported.scene.space.unit_scale_to_meters, Some(1.0));
    assert_eq!(
        imported.scene.compute_bounds(),
        Some(Aabb::from([[-1.0, -0.5, -0.5], [1.0, 0.5, 0.5]]))
    );
}

#[test]
fn rejects_conflicting_anchors_and_invalid_extents_before_import() {
    let dir = tempfile::tempdir().unwrap();
    let output = convert(
        dir.path(),
        &["missing.obj", "out.glb", "--center", "--ground"],
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be used with"), "{stderr}");
    for value in ["0", "-1", "NaN", "inf"] {
        let flag = format!("--normalize-extent={value}");
        let output = convert(dir.path(), &["missing.obj", "out.glb", &flag]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("expected a finite positive extent"),
            "{stderr}"
        );
    }
    assert!(!dir.path().join("out.glb").exists());
}

#[test]
fn grounds_geometry_without_an_authored_up_axis_for_3mf() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("triangle.obj"),
        b"v 2 4 6\nv 6 4 6\nv 2 6 8\nf 1 2 3\n",
    )
    .unwrap();
    let output = convert(dir.path(), &["triangle.obj", "normalized.3mf", "--ground"]);
    assert!(output.status.success(), "{output:?}");
    let imported = Importer::default()
        .read_file(dir.path().join("normalized.3mf"))
        .unwrap();
    assert_eq!(
        imported.scene.compute_bounds(),
        Some(Aabb::from([[-2.0, -1.0, 0.0], [2.0, 1.0, 2.0]]))
    );
}

#[test]
fn converts_animation_conditioning_flags_and_diffs_markers() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut node = Node::new();
    node.name = Some("Root".into());
    let root = scene.add_root_node(node);
    let mut clip = AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(root),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0]]),
        )],
    );
    clip.name = Some("Packed".into());
    clip.markers = vec![
        AnimationMarker::new("FootL", 0.5),
        AnimationMarker::new("Jump", 0.85),
    ];
    scene.animations.push(clip);

    let input_glb = dir.path().join("packed.glb");
    let (bytes, _) = Exporter::default()
        .export_to_bytes("packed.glb", &scene)
        .unwrap();
    fs::write(&input_glb, bytes).unwrap();

    let output = convert(
        dir.path(),
        &[
            "packed.glb",
            "sliced.glb",
            "--sanitize-animations",
            "--bake-euler",
            "--reorder-skin",
            "--split-clip",
            "Packed:Walk=0.25..0.75",
            "--split-clip",
            "Packed:Run=0.75..1.0",
        ],
    );
    assert!(output.status.success(), "{output:?}");

    let imported = Importer::default()
        .read_file(dir.path().join("sliced.glb"))
        .unwrap();
    assert_eq!(imported.scene.animations.len(), 2);
    assert_eq!(imported.scene.animations[0].name.as_deref(), Some("Walk"));
    assert_eq!(imported.scene.animations[0].markers.len(), 1);
    assert_eq!(imported.scene.animations[0].markers[0].name, "FootL");
    assert!((imported.scene.animations[0].markers[0].time - 0.25).abs() < 1e-6);
    assert_eq!(imported.scene.animations[1].name.as_deref(), Some("Run"));
    assert_eq!(imported.scene.animations[1].markers.len(), 1);
    assert_eq!(imported.scene.animations[1].markers[0].name, "Jump");
    assert!((imported.scene.animations[1].markers[0].time - 0.10).abs() < 1e-6);

    // Mutate only a marker and ensure `baozi diff` reports the change.
    let mut mutated = imported.scene.clone();
    mutated.animations[0].markers[0].time = 0.30;
    let mutated_glb = dir.path().join("sliced_mutated.glb");
    let (bytes, _) = Exporter::default()
        .export_to_bytes("sliced_mutated.glb", &mutated)
        .unwrap();
    fs::write(&mutated_glb, bytes).unwrap();
    let diff = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir.path())
        .args(["diff", "sliced.glb", "sliced_mutated.glb"])
        .output()
        .unwrap();
    assert!(
        !diff.status.success(),
        "expected diff to detect marker delta: {diff:?}"
    );
    let stdout = String::from_utf8_lossy(&diff.stdout);
    let stderr = String::from_utf8_lossy(&diff.stderr);
    assert!(
        stdout.contains("marker") || stderr.contains("marker"),
        "expected marker mention in diff output:\nstdout={stdout}\nstderr={stderr}"
    );

    // Pure marker.metadata mutation must also produce exit code 3 in `baozi diff`.
    let mut meta_mutated = imported.scene.clone();
    meta_mutated.animations[0].markers[0].metadata.insert(
        "foot".into(),
        baozi::scene::MetadataValue::String("right".into()),
    );
    let meta_mutated_glb = dir.path().join("sliced_meta_mutated.glb");
    let (bytes, _) = Exporter::default()
        .export_to_bytes("sliced_meta_mutated.glb", &meta_mutated)
        .unwrap();
    fs::write(&meta_mutated_glb, bytes).unwrap();
    let diff_meta = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir.path())
        .args(["diff", "sliced.glb", "sliced_meta_mutated.glb"])
        .output()
        .unwrap();
    assert_eq!(diff_meta.status.code(), Some(3), "{diff_meta:?}");

    // `--bake-frame` and `--split-clip` must fail fast with CLI usage exit code 2.
    let conflict = convert(
        dir.path(),
        &[
            "packed.glb",
            "conflict.glb",
            "--bake-frame",
            "0.5",
            "--split-clip",
            "Walk=0..0.5",
        ],
    );
    assert_eq!(conflict.status.code(), Some(2), "{conflict:?}");
}

#[test]
fn converts_vrm0_to_strict_vrm1_with_normalize_vrm() {
    let dir = tempfile::tempdir().unwrap();
    let mut hips_children = vec![1usize];
    let mut nodes = vec![
        serde_json::json!({ "name": "Hips", "children": [], "translation": [0.0, 1.0, 0.0] }),
        serde_json::json!({ "name": "Spine", "children": [2], "translation": [0.0, 0.2, 0.0] }),
        serde_json::json!({ "name": "Head", "children": [3], "translation": [0.0, 0.4, 0.0] }),
        serde_json::json!({ "name": "Hair0", "translation": [0.0, 0.0, -0.1] }),
    ];
    let mut human_bones = vec![
        serde_json::json!({ "bone": "hips", "node": 0 }),
        serde_json::json!({ "bone": "spine", "node": 1 }),
        serde_json::json!({ "bone": "head", "node": 2 }),
    ];
    for &bone in baozi::scene::vrm::VrmHumanoid::REQUIRED_V1_BONES {
        if matches!(bone, "hips" | "spine" | "head") {
            continue;
        }
        let index = nodes.len();
        hips_children.push(index);
        nodes.push(serde_json::json!({ "name": bone }));
        human_bones.push(serde_json::json!({ "bone": bone, "node": index }));
    }
    nodes[0]["children"] = serde_json::json!(hips_children);
    let vrm0 = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": nodes,
        "extensionsUsed": ["VRM"],
        "extensions": {
            "VRM": {
                "exporterVersion": "UniVRM-0.99",
                "specVersion": "0.0",
                "meta": {
                    "title": "Avatar0",
                    "author": "Test",
                    "licenseName": "CC0"
                },
                "humanoid": {
                    "humanBones": human_bones
                },
                "secondaryAnimation": {
                    "boneGroups": [{
                        "comment": "Hair",
                        "stiffiness": 1.0,
                        "gravityPower": 0.5,
                        "gravityDir": { "x": 0.0, "y": -1.0, "z": 0.0 },
                        "dragForce": 0.4,
                        "hitRadius": 0.02,
                        "bones": [3]
                    }]
                }
            }
        }
    });
    fs::write(
        dir.path().join("avatar0.vrm"),
        serde_json::to_vec(&vrm0).unwrap(),
    )
    .unwrap();
    // VRM 0.x files can be glTF JSON (.gltf) or GLB; save as .gltf so importer auto-detects glTF.
    fs::rename(
        dir.path().join("avatar0.vrm"),
        dir.path().join("avatar0.gltf"),
    )
    .unwrap();

    let output = convert(
        dir.path(),
        &[
            "avatar0.gltf",
            "avatar1.glb",
            "--normalize-vrm",
            "--loss-policy",
            "strict",
        ],
    );
    assert!(output.status.success(), "{output:?}");

    let imported = Importer::default()
        .read_file(dir.path().join("avatar1.glb"))
        .unwrap();
    let vrm = imported.scene.vrm.as_ref().expect("VRM 1.0 payload");
    assert_eq!(vrm.spec_version, VrmSpecVersion::V1);
    let spring_bone = vrm.spring_bone.as_ref().expect("VRM spring_bone payload");
    assert_eq!(spring_bone.springs.len(), 1);
    assert_eq!(
        spring_bone.springs[0].joints.len(),
        2,
        "expected materialized leaf tail node in VRM 1.0 spring chain"
    );
    let hair = imported
        .scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Hair0"))
        .map(|(id, _)| id)
        .unwrap();
    let world = imported.scene.compute_world_transforms();
    let pos = world[hair].columns[3];
    assert!(
        (pos[2] - 0.1).abs() < 1e-4,
        "expected 180 deg Y rotation moving Hair0 from z=-0.1 to z=+0.1, got {pos:?}"
    );
}
