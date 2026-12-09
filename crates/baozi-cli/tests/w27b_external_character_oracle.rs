//! Character motion and language oracles through the CLI and format boundaries.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::{f64::consts::FRAC_PI_2, fs, path::Path, process::Command};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::export::{ExportOptions, UsdExportOptions, UsdPhysicsDialect};
use baozi::model::csg::CsgControl;
use baozi::model::external::{MemoryAssetResolver, NoopAssetResolver};
use baozi::model::recipe::text::{format_recipe_bzi, parse_recipe_bzi};
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, InfluenceRows, LogicalMesh,
    MeshInstanceId, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, NormalMapHandedness,
    Primitive, Skin, TexcoordChannel, TexcoordValues, TextureRole, TopologyKind,
};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Mat4, Quat, Scene, SceneSpace, Vec3};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

const ARMOR: &str = r#"bzi 1
option up_axis = +Y
texture relief = normal_map {
    width: 16, height: 16,
    height_source: {kind: diamond_knurl, cells_u: 2, cells_v: 2, depth_bp: 200}
}
material enamel {base_color: [0.38, 0.55, 0.7, 1], normal_texture: {texture: relief}}
cage = skeleton_hull {nodes: [
    {id: waist, position: [0.15m, -0.25m, 0.3m], radius: [0.24m, 0.14m]},
    {id: chest, parent: waist, position: [0.15m, 0.25m, 0.3m], radius: [0.27m, 0.14m]},
], segments: 8}
vest = cage | lattice_deform {
    dims: [2, 2, 2], offsets: [[0,0,0], [0,0,0], [0,0,0], [0,0,0],
                              [0,0,0], [0,0,0], [0,0,2cm], [0,0,2cm]],
} | transfer_normals {
    mode: {kind: sphere, center: [0.15m, 0m, 0.3m], radii: [0.27m, 0.3m, 0.18m]}, blend: 1
} | auto_uv {resolution: 128, gutter_px: 2} | paint(all, enamel)
"#;

const SINGLE: &str = r#"
imported = external_part("avatar.glb")
node {name: stage, translate: [4m, -1.35m, 6m], rotate_deg: [0, 0, 90deg], children: [
    {name: armor, source: vest, translate: [1.85m, 0.33m, -0.45m], rotate_deg: [0, 0, 15deg], skin: {
        from_placement: avatar, weights: {kind: transfer, source: avatar},
    }},
    {name: avatar, source: imported, translate: [2m, 0.25m, -0.5m],
        morph_weights: {"body/muscular": 0.4, "eyelashes/smile": 0.2}},
    // Extra avatar placement
]}
animation {clip: action_pose, target: "avatar/arm", timestamps: [0s, 1s], interpolation: slerp,
    values: {axis_angle_deg: {axis: [0, 0, 1], angles_deg: [0deg, 90deg]}}}
animation {clip: action_pose, target: "avatar/body", timestamps: [0s, 1s],
    values: {morph_weight: {channel: smile, values: [0, 1]}}}
"#;

const SECOND_PLACEMENT: &str = r#"
    {name: avatar_b, source: imported, translate: [5m, -0.25m, 0.5m],
        morph_weights: {"body/smile": 0.2, "body/muscular": 0.75, "eyelashes/smile": 0.6}},
"#;

const SECOND_TRACKS: &str = r#"
animation {clip: action_pose, target: "avatar_b/arm", timestamps: [0s, 1s], interpolation: slerp,
    values: {axis_angle_deg: {axis: [0, 0, 1], angles_deg: [0deg, -90deg]}}}
animation {clip: action_pose, target: "avatar_b/body", timestamps: [0s, 1s],
    values: {morph_weight: {channel: smile, values: [0.2, 0.4]}}}
"#;

const PHYSICS: &str = r#"
node {name: mount, rigid_body: {kind: static, virtual_inertia: true}, children: [
    {name: driver, rigid_body: {kind: dynamic, virtual_inertia: true},
        joint: {name: lead, kind: prismatic, axis: [1, 0, 0]}},
    {name: follower, rigid_body: {kind: dynamic, virtual_inertia: true},
        joint: {name: coupled, kind: prismatic, axis: [1, 0, 0], mimic: {joint: lead, multiplier: -1}}},
]}
"#;

const LANGUAGE: &str = r#"bzi 1
use "std/profiles" as p
option up_axis = +Y
badge=p.ellipse(0.11m, 0.07m, 12) | extrude(0.015m)
cage = skeleton_hull {nodes: [
    {id: waist, position: [0m, -0.72m, 0m], radius: [0.51m, 0.43m]},
    {id: chest, parent: waist, position: [0m, 0.72m, 0m], radius: [0.61m, 0.48m]},
], segments: 4}
tunic = cage | lattice_deform {
    dims: [2,2,2], offsets: [[0,0,0], [0,0,0], [6cm,0,0], [6cm,0,0],
                            [0,0,0], [0,0,0], [6cm,0,0], [6cm,0,0]],
} | subdivide {levels: 1, scheme: catmull_clark, smooth_normals: false}
projected = tunic | transfer_normals {
    mode: {kind: sphere, center: [0.03m, 0m, 0m], radii: [0.55m, 0.72m, 0.46m]}, blend: 1
}
lining = projected | scale([0.85, 0.85, 0.85]) | translate([0, 0, -0.82m])
skeleton rig {joints: [
    {name: spine, transform: {translate: [0, -0.5m, -0.82m]}},
    {name: arm, parent: spine, transform: {translate: [0, 0.5m, 0]}},
    {name: tip, parent: arm, transform: {translate: [0, 0.5m, 0]}},
]}
node {name: lining_body, source: lining, skin: {skeleton: rig, weights: {kind: bone_heat, allowed_bones: [spine, arm]}}}
node {name: tunic_shell, source: projected, skin: {skeleton: rig, weights: {kind: transfer, source: lining_body}}}
animation {clip: lift, target: "tunic_shell/arm", timestamps: [0s, 1s], interpolation: slerp,
    values: {axis_angle_deg: {axis: [0, 0, 1], angles_deg: [0deg, 90deg]}}}
avatar_part = external_part("avatar.glb")
node {name: guest, source: avatar_part, translate: [3m, 0, 0],
    morph_weights: {"body/muscular": 0.4, "eyelashes/smile": 0.2}}
node {name: crest, source: badge, translate: [-2m, 0, 0]}
"#;

const BODY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [-0.65, 0.7, 0.0], [-0.65, -0.7, 0.0]];
const LASHES: [[f32; 3]; 3] = [[0.15, 0.8, 0.08], [0.45, 0.8, 0.08], [0.3, 0.9, 0.08]];

fn named(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn translation(value: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: value.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn write_avatar(dir: &Path) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(named("asset"));
    let mut spine = named("spine");
    spine.transform = translation([0.0, -0.5, 0.0]);
    let spine = scene.add_child_node(root, spine).unwrap();
    let mut arm = named("arm");
    arm.transform = translation([0.0, 0.5, 0.0]);
    let arm = scene.add_child_node(spine, arm).unwrap();
    let mut skin = Skin::new(
        vec![spine, arm],
        vec![translation([0.0, 0.5, 0.0]).to_matrix(), Mat4::IDENTITY],
    );
    skin.skeleton = Some(spine);
    let skin = scene.add_skin(skin);
    let body_targets = [
        ("smile", 0, [1.0, 0.0, 0.0]),
        ("muscular", 1, [0.0, 0.0, 0.25]),
    ];
    let lash_targets = [("smile", 2, [0.0, 0.2, 0.0])];
    for (name, positions, joint, targets) in [
        ("body", BODY, 1, body_targets.as_slice()),
        ("eyelashes", LASHES, 0, lash_targets.as_slice()),
    ] {
        let mut draw = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
        draw.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![joint; 3],
            vec![1.0; 3],
        ));
        draw.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[1.0, 0.0], [0.0, 1.0], [0.0, 0.0]]),
        ));
        for &(_, index, delta) in targets {
            draw.morph_deltas
                .push(
                    MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                        indices: vec![index],
                        values: vec![delta],
                    })),
                );
        }
        let mut mesh = LogicalMesh::new(vec![draw]);
        mesh.name = Some(name.into());
        mesh.morph_targets = targets
            .iter()
            .map(|&(name, _, _)| MorphTargetInfo::default().with_name(Some(name.into())))
            .collect();
        mesh.default_morph_weights = vec![0.0; targets.len()];
        let mesh = scene.add_mesh(mesh);
        let node = scene.add_child_node(root, named(name)).unwrap();
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }
    let quarter_turn = std::f32::consts::FRAC_1_SQRT_2;
    let mut idle = AnimationClip::new(
        2.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(arm),
            AnimationInterpolation::Slerp,
            vec![0.0, 2.0],
            AnimationValues::Quat(vec![
                Quat::IDENTITY.to_array(),
                [0.0, 0.0, quarter_turn, quarter_turn],
            ]),
        )],
    );
    idle.name = Some("idle".into());
    scene.animations.push(idle);
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join("avatar.glb"), &scene)
        .unwrap();
}

#[track_caller]
fn cli(dir: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn import(dir: &Path, file: &str) -> Scene {
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.join(file))
        .unwrap_or_else(|error| panic!("{file}: {error}"))
        .scene
}

fn glb_json(dir: &Path, file: &str) -> Value {
    let bytes = fs::read(dir.join(file)).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(&bytes[16..20], b"JSON");
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

fn parse(source: &str) -> Recipe {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .recipe()
    .clone()
}

fn instance(scene: &Scene, mesh: &str, ancestor: Option<&str>) -> MeshInstanceId {
    let paths = scene.canonical_node_paths();
    let mut matches = scene.mesh_instances_iter().filter(|(_, part)| {
        scene[part.mesh].name.as_deref() == Some(mesh)
            && ancestor.is_none_or(|name| {
                paths[part.node.index()]
                    .split('/')
                    .any(|piece| piece == name)
            })
    });
    let (id, _) = matches
        .next()
        .unwrap_or_else(|| panic!("missing {ancestor:?}/{mesh}: {paths:?}"));
    assert!(matches.next().is_none(), "ambiguous {ancestor:?}/{mesh}");
    id
}

fn sample(scene: &Scene, clip: usize, time: f64) -> ScenePose {
    let mut pose = ScenePose::from_rest(scene).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(
            scene,
            AnimationClipId::try_from(clip).unwrap(),
            time,
            &mut pose,
        )
        .unwrap();
    pose
}

fn vertices(scene: &Scene, pose: &ScenePose, id: MeshInstanceId) -> Vec<[f64; 3]> {
    let evaluator = SceneEvaluator::new();
    let mut out = EvaluatedPrimitive::default();
    let mut vertices = Vec::new();
    for primitive in 0..scene[scene[id].mesh].primitives.len() {
        evaluator
            .deform_positions_f64_at(scene, pose, id, 0, primitive, &mut out)
            .unwrap();
        vertices.extend_from_slice(out.positions_f64());
    }
    vertices
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[track_caller]
fn assert_surface(actual: &[[f64; 3]], expected: &[[f64; 3]], label: &str, time: f64) {
    // UV and normal seams may duplicate a point or permute the vertex stream.
    assert!(!expected.is_empty());
    for (points, reference) in [(expected, actual), (actual, expected)] {
        for &point in points {
            assert!(
                reference.iter().any(|&p| distance(p, point) <= 1e-5),
                "{label} at {time}s: unmatched point {point:?}\n{reference:?}"
            );
        }
    }
}

fn rotate([x, y, z]: [f64; 3], angle: f64) -> [f64; 3] {
    let (sin, cos) = angle.sin_cos();
    [x * cos - y * sin, x * sin + y * cos, z]
}

fn avatar_frame([x, y, z]: [f64; 3], [dx, dy, dz]: [f64; 3]) -> [f64; 3] {
    [4.0 - (dy + y), -1.35 + dx + x, 6.0 + dz + z]
}

const AVATAR: [f64; 3] = [2.0, 0.25, -0.5];
const AVATAR_B: [f64; 3] = [5.0, -0.25, 0.5];

fn expected_body(probe: [f64; 3], angle: f64, muscular: f64, frame: [f64; 3]) -> [[f64; 3]; 3] {
    [
        probe,
        rotate([-0.65, 0.7, 0.25 * muscular], angle),
        rotate([-0.65, -0.7, 0.0], angle),
    ]
    .map(|point| avatar_frame(point, frame))
}

fn expected_lashes(smile: f64, frame: [f64; 3]) -> [[f64; 3]; 3] {
    [
        [0.15, 0.8, 0.08],
        [0.45, 0.8, 0.08],
        [0.3, 0.9 + 0.2 * smile, 0.08],
    ]
    .map(|point| avatar_frame(point, frame))
}

fn armor_bind_vertices() -> Vec<[f64; 3]> {
    let model = compile_recipe(
        &parse(&format!("{ARMOR}node {{name: armor, source: vest}}")),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    model.scene.meshes[0]
        .primitives
        .iter()
        .flat_map(|draw| {
            (0..draw.positions.len()).map(|i| {
                let [x, y, z] = rotate(draw.positions.get_f64(i), 15.0_f64.to_radians());
                [x - 0.15, y + 0.08, z + 0.05]
            })
        })
        .collect()
}

fn assert_action(scene: &Scene, clip: usize, armor_bind: &[[f64; 3]], label: &str) {
    assert_eq!(scene.skins.len(), 1, "{label}");
    let [body, eyelashes, armor] =
        ["body", "eyelashes", "armor"].map(|name| instance(scene, name, None));
    let skin = scene[body].skin.unwrap();
    assert_eq!(scene[eyelashes].skin, Some(skin));
    assert_eq!(scene[armor].skin, Some(skin));
    let morph_names = |id: MeshInstanceId| {
        scene[scene[id].mesh]
            .morph_targets
            .iter()
            .map(|target| target.name.as_deref().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(morph_names(body), ["smile", "muscular"]);
    assert_eq!(morph_names(eyelashes), ["smile"]);
    assert!(morph_names(armor).is_empty());
    let rest = ScenePose::from_rest(scene).unwrap();
    assert_eq!(rest.morph_weights(body), Some(&[0.0, 0.4][..]));
    assert_eq!(rest.morph_weights(eyelashes), Some(&[0.2][..]));

    for (time, probe) in [
        (0.0, [1.0, 0.0, 0.0]),
        (0.5, [1.06066017, 1.06066017, 0.0]),
        (1.0, [0.0, 2.0, 0.0]),
    ] {
        let pose = sample(scene, clip, time);
        let angle = time * FRAC_PI_2;
        assert_surface(
            &vertices(scene, &pose, body),
            &expected_body(probe, angle, 0.4, AVATAR),
            label,
            time,
        );
        assert_surface(
            &vertices(scene, &pose, eyelashes),
            &expected_lashes(0.2, AVATAR),
            label,
            time,
        );
        let armor_expected: Vec<_> = armor_bind
            .iter()
            .map(|&p| avatar_frame(rotate(p, angle), AVATAR))
            .collect();
        assert_surface(&vertices(scene, &pose, armor), &armor_expected, label, time);
    }
}

fn assert_unreal_streams(dir: &Path) {
    const FILE: &str = "scene_unreal.glb";
    let glb = glb_json(dir, FILE);
    let primitives = glb["meshes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|mesh| mesh["primitives"].as_array().unwrap());
    assert!(primitives.clone().count() >= 3);
    for draw in primitives {
        for name in ["TEXCOORD_1", "NORMAL", "TANGENT"] {
            assert!(draw["attributes"][name].is_u64(), "missing {name}: {draw}");
        }
    }
    let scene = import(dir, FILE);
    let mut normal_maps = scene
        .materials
        .iter()
        .filter_map(|material| material.binding(TextureRole::Normal))
        .peekable();
    assert!(normal_maps.peek().is_some());
    for binding in normal_maps {
        let image = scene.resolve_texture_binding(binding).unwrap().image;
        assert_eq!(image.normal_handedness, NormalMapHandedness::DirectX);
    }
    for mesh in scene.meshes {
        for draw in mesh.primitives {
            let normals = draw.normals.unwrap();
            let tangents = draw.tangents.unwrap();
            let uv = &draw.texcoords[1];
            for domain in [normals.domain, tangents.domain, uv.domain] {
                assert_eq!(domain, AttributeDomain::Vertex);
            }
            assert_eq!(normals.values.len(), draw.positions.len());
            assert_eq!(tangents.values.len(), draw.positions.len());
            let TexcoordValues::Vec2(uv) = &uv.values else {
                panic!("expected UV1 rows")
            };
            assert_eq!(uv.len(), draw.positions.len());
            assert!(uv.iter().flatten().all(|u| (0.0..=1.0).contains(u)));
            for ([nx, ny, nz], [tx, ty, tz, sign]) in
                normals.values.into_iter().zip(tangents.values)
            {
                assert!((nx * nx + ny * ny + nz * nz - 1.0).abs() <= 1e-5);
                assert!((tx * tx + ty * ty + tz * tz - 1.0).abs() <= 1e-5);
                assert!((nx * tx + ny * ty + nz * tz).abs() <= 1e-5);
                assert_eq!(sign.abs(), 1.0);
            }
        }
    }
}

fn import_selected_usdz(dir: &Path, recipe: &str, file: &str) -> Scene {
    // The build command exports the first clip. Select the named timeline through the exporter.
    let mut assets = MemoryAssetResolver::new();
    assets.insert("avatar.glb", import(dir, "avatar.glb"));
    let compiled = compile_recipe(
        &parse(recipe),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut assets,
        CsgControl::default(),
    )
    .unwrap();
    let options = ExportOptions::new()
        .with_animation_clip("action_pose")
        .with_option(UsdExportOptions::default().with_physics_dialect(UsdPhysicsDialect::Newton));
    let exported = Exporter::default()
        .export_to_file_with(dir.join(file), &compiled.scene, &options)
        .unwrap();
    assert!(
        exported
            .diagnostics
            .iter()
            .any(|d| d.code == "usd.multiple_animations")
    );
    let scene = import(dir, file);
    assert_eq!(scene.animations.len(), 1);
    assert_eq!(scene.animations[0].duration, 1.0);
    scene
}

#[test]
fn single_avatar_and_transferred_vest_survive_web_bevy_unreal_and_usdz() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_avatar(dir);
    let source = format!("{ARMOR}{SINGLE}{PHYSICS}");
    fs::write(dir.join("scene.bzi"), &source).unwrap();
    for (target, file) in [
        ("web", "scene_web.glb"),
        ("bevy", "scene_bevy.glb"),
        ("unreal", "scene_unreal.glb"),
    ] {
        let mut args = vec!["build", "scene.bzi", file, "--target", target];
        if target == "unreal" {
            args.extend(["--lightmap-uv", "--normal-handedness", "directx"]);
        }
        cli(dir, &args);
        let glb = glb_json(dir, file);
        let [skin] = glb["skins"].as_array().unwrap().as_slice() else {
            panic!("{target}: expected one skin");
        };
        assert_eq!(skin["joints"].as_array().unwrap().len(), 2, "{target}");
    }
    assert_unreal_streams(dir);

    for file in ["scene.usdz", "scene.usda"] {
        let report = cli(
            dir,
            &[
                "build",
                "scene.bzi",
                file,
                "--usd-physics-dialect",
                "newton",
            ],
        );
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "usd.animation_clips")
        );
    }
    let usda = fs::read_to_string(dir.join("scene.usda")).unwrap();
    let mut skeletons = usda
        .lines()
        .filter_map(|line| line.trim().strip_prefix("def Skeleton \""));
    let skeleton = skeletons.next().unwrap().split_once('"').unwrap().0;
    assert!(skeletons.next().is_none());
    let bindings: Vec<_> = usda
        .lines()
        .filter_map(|line| line.trim().strip_prefix("rel skel:skeleton = "))
        .collect();
    assert_eq!(bindings.len(), 3);
    assert!(
        bindings
            .iter()
            .all(|path| path.ends_with(&format!("/{skeleton}>")))
    );
    assert!(usda.contains("NewtonMimicAPI"));
    let idle = import(dir, "scene.usdz");
    assert_eq!(idle.skins.len(), 1);
    let shared_skin = idle[instance(&idle, "body", None)].skin.unwrap();
    for mesh in ["eyelashes", "armor"] {
        assert_eq!(idle[instance(&idle, mesh, None)].skin, Some(shared_skin));
    }
    let coupled = idle
        .nodes
        .iter()
        .filter_map(|node| node.joint.as_ref())
        .find(|joint| joint.name == "coupled")
        .unwrap();
    let mimic = coupled.mimic.as_ref().unwrap();
    assert_eq!(mimic.joint, "lead");
    assert_eq!(mimic.multiplier, -1.0);
    assert_eq!(idle.animations.len(), 1);
    assert_eq!(idle.animations[0].duration, 2.0);
    let idle_pose = sample(&idle, 0, 1.0);
    let idle_angle = FRAC_PI_2 * 0.5;
    assert_surface(
        &vertices(&idle, &idle_pose, instance(&idle, "body", None)),
        &expected_body(rotate([1.0, 0.0, 0.0], idle_angle), idle_angle, 0.4, AVATAR),
        "USDZ idle",
        1.0,
    );

    let action = import_selected_usdz(dir, &source, "scene_action.usdz");
    let armor = armor_bind_vertices();
    let web = import(dir, "scene_web.glb");
    assert_eq!(web.animations.len(), 2);
    assert!(
        web.animations
            .iter()
            .any(|clip| clip.name.as_deref() == Some("idle"))
    );
    assert_action(&web, action_clip(&web), &armor, "Web GLB action_pose");
    assert_action(&action, 0, &armor, "USDZ action_pose");
    for file in [
        "scene_web.glb",
        "scene_bevy.glb",
        "scene.usdz",
        "scene_action.usdz",
    ] {
        let report = cli(dir, &["lint", file, "--fail-on", "warning"]);
        assert_eq!(report["passed"], true, "{file}: {report}");
    }
}

fn action_clip(scene: &Scene) -> usize {
    scene
        .animations
        .iter()
        .position(|c| c.name.as_deref() == Some("action_pose"))
        .unwrap()
}

#[test]
fn two_placements_keep_independent_skin_palettes_and_morph_rows() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_avatar(dir);
    let dual = SINGLE.replace("// Extra avatar placement", SECOND_PLACEMENT);
    let source = format!("{ARMOR}{dual}{SECOND_TRACKS}");
    fs::write(dir.join("dual.bzi"), &source).unwrap();
    cli(dir, &["build", "dual.bzi", "dual.glb", "--target", "web"]);
    assert_eq!(
        glb_json(dir, "dual.glb")["skins"].as_array().unwrap().len(),
        2
    );
    let web = import(dir, "dual.glb");
    let clip_names: Vec<_> = web
        .animations
        .iter()
        .filter_map(|clip| clip.name.as_deref())
        .collect();
    assert!(clip_names.contains(&"avatar/idle"), "{clip_names:?}");
    assert!(clip_names.contains(&"avatar_b/idle"), "{clip_names:?}");
    assert!(clip_names.contains(&"action_pose"), "{clip_names:?}");
    let usd = import_selected_usdz(dir, &source, "dual.usdz");
    assert_independent_placements(&web, action_clip(&web));
    assert_independent_placements(&usd, 0);
    cli(
        dir,
        &[
            "build",
            "dual.bzi",
            "dual_cli_action.usdz",
            "--clip",
            "action_pose",
        ],
    );
    let usd_cli = import(dir, "dual_cli_action.usdz");
    assert_independent_placements(&usd_cli, 0);
    cli(
        dir,
        &[
            "build",
            "dual.bzi",
            "dual_cli_b_idle.usdz",
            "--clip",
            "avatar_b/idle",
        ],
    );
    let usd_idle = import(dir, "dual_cli_b_idle.usdz");
    assert_eq!(usd_idle.animations.len(), 1);
    assert_eq!(usd_idle.animations[0].duration, 2.0);
}

fn assert_independent_placements(scene: &Scene, clip: usize) {
    assert_eq!(scene.skins.len(), 2);
    let [a, b] = ["avatar", "avatar_b"].map(|name| instance(scene, "body", Some(name)));
    let [skin_a, skin_b] = [a, b].map(|id| scene[id].skin.unwrap());
    assert_ne!(skin_a, skin_b);
    assert!(
        scene[skin_a]
            .joints
            .iter()
            .all(|joint| !scene[skin_b].joints.contains(joint))
    );
    assert_eq!(scene[instance(scene, "armor", None)].skin, Some(skin_a));
    let pose = sample(scene, clip, 0.5);
    for (body, placement, skin, frame, sign, smile, muscular, lash_smile) in [
        (a, "avatar", skin_a, AVATAR, 1.0, 0.5, 0.4, 0.2),
        (b, "avatar_b", skin_b, AVATAR_B, -1.0, 0.3, 0.75, 0.6),
    ] {
        let angle = sign * FRAC_PI_2 / 2.0;
        let probe = rotate([1.0 + smile, 0.0, 0.0], angle);
        assert_surface(
            &vertices(scene, &pose, body),
            &expected_body(probe, angle, muscular, frame),
            placement,
            0.5,
        );
        let eyelashes = instance(scene, "eyelashes", Some(placement));
        assert_eq!(scene[eyelashes].skin, Some(skin));
        assert_surface(
            &vertices(scene, &pose, eyelashes),
            &expected_lashes(lash_smile, frame),
            placement,
            0.5,
        );
    }
}

#[test]
fn character_recipe_roundtrips_and_mcp_tools_stay_under_frame_budget() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_avatar(dir);
    fs::write(dir.join("character.bzi"), LANGUAGE).unwrap();
    let original = parse(LANGUAGE);
    let canonical =
        format_recipe_bzi(&original, &ModelBudget::default(), &Default::default()).unwrap();
    let restored = parse(&canonical);
    assert_eq!(
        original.to_canonical_json().unwrap(),
        restored.to_canonical_json().unwrap()
    );
    let digest = original.digest().unwrap();
    assert_eq!(restored.digest().unwrap(), digest);
    assert_eq!(
        format_recipe_bzi(&restored, &ModelBudget::default(), &Default::default()).unwrap(),
        canonical
    );
    assert_eq!(
        cli(dir, &["fmt", "character.bzi"])["files"][0]["changed"],
        true
    );
    let formatted = fs::read(dir.join("character.bzi")).unwrap();
    assert_eq!(
        cli(dir, &["fmt", "character.bzi"])["files"][0]["changed"],
        false
    );
    assert_eq!(fs::read(dir.join("character.bzi")).unwrap(), formatted);
    cli(dir, &["fmt", "--check", "character.bzi"]);
    let built = cli(dir, &["build", "character.bzi", "--dry-run"]);
    assert_eq!(built["recipe_digest"], digest);
    for version in ["2024-11-05", "2025-03-26"] {
        let mut server = mcp_stdio::Server::start(dir, &["--init", "--recipe", "character.bzi"]);
        assert_eq!(server.init(version)["protocolVersion"], version);
        server.list_tools(json!("tools"), version);
        server.finish(0);
    }
}
