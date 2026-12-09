//! Delivery and motion checks for heat diffusion and bind-space weight transfer.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{
    AnimationClipId, AuthoredTransform, InfluenceRows, LogicalMesh, Material, MaterialId,
    MeshInstanceId, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, PbrMetallicRoughness,
    Primitive, Skin, TopologyKind,
};
use baozi::{ExportMode, Exporter, ImportMode, Importer, Mat4, Quat, Scene, SceneSpace, Vec3};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/mcp_stdio.rs"]
mod mcp_stdio;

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

fn export(dir: &Path, name: &str, scene: &Scene) {
    Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_file(dir.join(name), scene)
        .unwrap();
}

fn import(dir: &Path, name: &str) -> Scene {
    Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(dir.join(name))
        .unwrap()
        .scene
}

fn glb_json(dir: &Path, name: &str) -> Value {
    let bytes = fs::read(dir.join(name)).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(&bytes[16..20], b"JSON");
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + size]).unwrap()
}

fn instance(scene: &Scene, name: &str) -> MeshInstanceId {
    scene
        .mesh_instances_iter()
        .find(|(_, instance)| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap_or_else(|| {
            panic!(
                "missing mesh {name}: {:?}",
                scene
                    .meshes
                    .iter()
                    .map(|mesh| &mesh.name)
                    .collect::<Vec<_>>()
            )
        })
        .0
}

fn pose(scene: &Scene, time: f64) -> ScenePose {
    let mut pose = ScenePose::from_rest(scene).unwrap();
    SceneEvaluator::default()
        .evaluate_clip(scene, AnimationClipId::new(0), time, &mut pose)
        .unwrap();
    pose
}

fn vertices(
    scene: &Scene,
    pose: &ScenePose,
    mesh: MeshInstanceId,
    primitive: usize,
) -> Vec<[f64; 3]> {
    let mut out = EvaluatedPrimitive::default();
    SceneEvaluator::default()
        .deform_positions_f64_at(scene, pose, mesh, 0, primitive, &mut out)
        .unwrap();
    out.positions_f64().to_vec()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[track_caller]
fn near(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        distance(actual, expected) <= 1e-5,
        "{actual:?} versus {expected:?}"
    );
}

fn node(name: &str, translation: Vec3) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn avatar() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let frame = scene.add_root_node(node("asset_frame", Vec3::new(1.0, 2.0, 3.0)));
    let spine = scene
        .add_child_node(frame, node("spine", Vec3::ZERO))
        .unwrap();
    let arm = scene
        .add_child_node(spine, node("arm", Vec3::new(1.0, 0.0, 0.0)))
        .unwrap();
    let mut skin = Skin::new(
        vec![spine, arm],
        vec![
            Mat4::IDENTITY,
            Mat4::from_trs(Vec3::new(-1.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
        ],
    );
    skin.name = Some("avatar_skin".into());
    skin.skeleton = Some(spine);
    let skin = scene.add_skin(skin);
    for (name, host, joint, height) in [
        ("face", "face_node", 0, 0.125),
        ("arm_surface", "arm_carrier", 1, 0.0),
    ] {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![
                [1.0_f32, -1.0, height],
                [4.0, -1.0, height],
                [1.0, 2.0, height],
            ]
            .into(),
        );
        primitive.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![joint; 3],
            vec![1.0; 3],
        ));
        if joint == 0 {
            primitive.morph_deltas = vec![
                MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                    [
                        0.25, 0.0, 0.0
                    ];
                    3
                ]))),
            ];
        }
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.name = Some(name.into());
        if joint == 0 {
            mesh.morph_targets
                .push(MorphTargetInfo::default().with_name(Some("smile".into())));
            mesh.default_morph_weights = vec![0.0];
        }
        let mesh = scene.add_mesh(mesh);
        let host = scene.add_child_node(frame, node(host, Vec3::ZERO)).unwrap();
        let instance = scene.add_mesh_instance(host, mesh).unwrap();
        scene[instance].skin = Some(skin);
    }
    scene
}

const LIVE_RECIPE: &str = r#"bzi 1
option up_axis = +Y
imported = external_part("avatar.glb")
plate = box(50cm, 50cm, 12.5cm)
node { name: stage, transform: { translate: [4m, 5m, 6m], rotate_deg: [0deg, 0deg, 90deg] }, children: [
    { name: armor, source: plate, transform: { translate: [2.75m, 2m, 3.1875m] }, skin: {
        from_placement: avatar, weights: { kind: transfer, source: avatar, source_regions: [arm_carrier], max_distance: 26cm },
    } },
    { name: avatar, source: imported, morph_weights: { smile: 0.25 } },
] }
animation { clip: lift, target: "avatar/arm", timestamps: [0s, 1s],
    values: { axis_angle_deg: { axis: [0, 0, 1], angles_deg: [0deg, 90deg] } } }
animation { clip: lift, target: "avatar/face_node", timestamps: [0s, 1s],
    values: { morph_weight: { channel: smile, values: [0, 1] } } }
"#;

#[test]
fn live_armor_shares_the_avatar_skeleton_and_tracks_the_arm_in_glb_and_usdz() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("live.bzi"), LIVE_RECIPE).unwrap();
    assert!(!dir.join("avatar.glb").exists());
    let checked = |file| {
        let output = cli(dir, &["check", file, "--json"], true);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["files"][0]["lowered_digest"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let digest = checked("live.bzi");
    cli(dir, &["build", "live.bzi", "--dry-run"], false);
    cli(dir, &["fmt", "live.bzi"], true);
    let first = fs::read(dir.join("live.bzi")).unwrap();
    cli(dir, &["fmt", "live.bzi"], true);
    cli(dir, &["fmt", "--check", "live.bzi"], true);
    assert_eq!(first, fs::read(dir.join("live.bzi")).unwrap());
    assert_eq!(checked("live.bzi"), digest);

    export(dir, "avatar.glb", &avatar());
    cli(dir, &["build", "live.bzi", "--dry-run"], true);
    cli(dir, &["build", "live.bzi", "posed.glb"], true);
    cli(dir, &["build", "live.bzi", "posed.usdz"], true);
    let glb = glb_json(dir, "posed.glb");
    assert_eq!(glb["skins"].as_array().unwrap().len(), 1);
    assert_eq!(glb["skins"][0]["joints"].as_array().unwrap().len(), 2);
    if let Ok(output) = Command::new("usdcat")
        .current_dir(dir)
        .arg("posed.usdz")
        .output()
    {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.matches("def Skeleton \"").count(), 1);
    }

    for file in ["posed.glb", "posed.usdz"] {
        let scene = import(dir, file);
        assert_eq!(scene.skins.len(), 1, "{file}");
        let armor = instance(&scene, "armor");
        let face = instance(&scene, "face");
        assert!(scene[armor].skin.is_some());
        assert_eq!(scene[armor].skin, scene[face].skin);
        assert!(scene[scene[armor].mesh].morph_targets.is_empty());
        let world = |[x, y, z]: [f64; 3]| [4.0 - (2.0 + y), 5.0 + (1.0 + x), 9.0 + z];
        for time in [0.0, 0.5, 1.0] {
            let pose = pose(&scene, time);
            let (sin, cos) = (time * std::f64::consts::FRAC_PI_2).sin_cos();
            let mut expected = Vec::new();
            for x in [0.5, 1.0] {
                for y in [-0.25, 0.25] {
                    for z in [0.125, 0.25] {
                        expected.push(world([1.0 + x * cos - y * sin, x * sin + y * cos, z]));
                    }
                }
            }
            let actual = vertices(&scene, &pose, armor, 0);
            for (from, to) in [(&actual, &expected), (&expected, &actual)] {
                for &point in from {
                    assert!(
                        to.iter().any(|&other| distance(point, other) <= 1e-5),
                        "{file} at {time}, missing {point:?}"
                    );
                }
            }
            let face_world = vertices(&scene, &pose, face, 0);
            let expected_face = world([1.0 + time * 0.25, -1.0, 0.125]);
            near(
                *face_world
                    .iter()
                    .min_by(|&&a, &&b| {
                        distance(a, expected_face).total_cmp(&distance(b, expected_face))
                    })
                    .unwrap(),
                expected_face,
            );
        }
    }

    let missing = LIVE_RECIPE.replace("[arm_carrier]", "[missing_region]");
    fs::write(dir.join("missing.bzi"), missing).unwrap();
    cli(dir, &["check", "missing.bzi"], true);
    let failed = cli(dir, &["build", "missing.bzi", "--dry-run"], false);
    assert!(String::from_utf8_lossy(&failed.stderr).contains("missing_region"));
}

#[test]
fn transfer_preserves_heat_rows_and_tunic_clearance_at_sixty_degrees() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let source = r#"bzi 1
option up_axis = +Y
torso = box(2m, 1m, 1m)
front = box(2m, 1m, 4cm)
skeleton rig { joints: [
    { name: spine, transform: { translate: [1.4m, 1m, 0m] } },
    { name: arm, transform: { translate: [2.6m, 1m, 0m] } },
] }
node { name: tunic, source: front, transform: { translate: [2m, 1m, 55cm] }, skin: {
    skeleton: rig, weights: { kind: transfer, source: body, max_distance: 8cm },
} }
node { name: body, source: torso, transform: { translate: [2m, 1m, 0m] }, skin: {
    skeleton: rig, weights: { kind: bone_heat },
} }
animation { clip: lift, target: "body/arm", timestamps: [0s, 1s],
    values: { axis_angle_deg: { axis: [0, 0, 1], angles_deg: [0deg, 60deg] } } }
"#;
    fs::write(dir.join("local.bzi"), source).unwrap();
    cli(dir, &["check", "local.bzi"], true);
    cli(dir, &["build", "local.bzi", "local.glb"], true);
    assert_eq!(
        glb_json(dir, "local.glb")["skins"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let scene = import(dir, "local.glb");
    let body = instance(&scene, "body");
    let tunic = instance(&scene, "tunic");
    assert_eq!(scene[tunic].skin, scene[body].skin);
    let skin = &scene[scene[body].mesh].primitives[0];
    let garment = &scene[scene[tunic].mesh].primitives[0];
    let rest = pose(&scene, 0.0);
    let lifted = pose(&scene, 1.0);
    let body_world = vertices(&scene, &lifted, body, 0);
    let garment_world = vertices(&scene, &lifted, tunic, 0);
    assert!(
        vertices(&scene, &rest, body, 0)
            .iter()
            .zip(&body_world)
            .any(|(&a, &b)| distance(a, b) > 0.25)
    );
    let front_z = body_world
        .iter()
        .map(|p| p[2])
        .fold(f64::NEG_INFINITY, f64::max);
    for (i, &world) in garment_world.iter().enumerate() {
        let [x, y, _] = garment.positions.get_f64(i);
        let j = (0..skin.positions.len())
            .find(|&j| skin.positions.get_f64(j) == [x, y, 0.5])
            .unwrap();
        let row = garment.influences.as_ref().unwrap().row(i).unwrap();
        assert_eq!(row, skin.influences.as_ref().unwrap().row(j).unwrap());
        assert!(
            row.1.iter().filter(|&&weight| weight > 1e-6).count() > 1,
            "{row:?}"
        );
        near(world, [body_world[j][0], body_world[j][1], world[2]]);
        assert!(
            world[2] - front_z > 0.02999,
            "tunic crosses the posed body at {world:?}"
        );
    }
}

fn twin_legs() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let rings = 40;
    let xs = [-0.105, -0.005, 0.0, 0.1];
    let positions =
        |[x, y, z]: [usize; 3]| [xs[x], y as f32 * 0.05, if z == 0 { -0.05 } else { 0.05 }];
    let vertex = |[x, y, z]: [usize; 3]| (y * 8 + x * 2 + z) as u32;
    let points = (0..=rings)
        .flat_map(|y| (0..4).flat_map(move |x| (0..2).map(move |z| positions([x, y, z]))))
        .collect::<Vec<_>>();
    let filled = |[x, y, z]: [usize; 3]| x < 3 && y < rings && z == 0 && (x != 1 || y >= rings - 4);
    let mut indices = [Vec::new(), Vec::new()];
    for y in 0..rings {
        for x in 0..3 {
            let cell = [x, y, 0];
            if !filled(cell) {
                continue;
            }
            for axis in 0..3 {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                for positive in [false, true] {
                    let mut neighbor = cell;
                    neighbor[axis] = if positive {
                        cell[axis] + 1
                    } else {
                        cell[axis].wrapping_sub(1)
                    };
                    if filled(neighbor) {
                        continue;
                    }
                    let mut base = cell;
                    base[axis] += usize::from(positive);
                    let mut quad = [[0; 3]; 4];
                    for (index, (u, v)) in [(0, 0), (1, 0), (1, 1), (0, 1)].into_iter().enumerate()
                    {
                        quad[index] = base;
                        quad[index][a] += u;
                        quad[index][b] += v;
                    }
                    if !positive {
                        quad.swap(1, 3);
                    }
                    let [a, b, c, d] = quad.map(vertex);
                    indices[axis % 2].extend([a, b, c, a, c, d]);
                }
            }
        }
    }
    let parts = indices
        .into_iter()
        .enumerate()
        .map(|(index, triangles)| {
            let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
            material.name = Some(format!("material_{index}"));
            scene.materials.push(material);
            let mut primitive = Primitive::new(TopologyKind::Triangles, points.clone().into());
            primitive.material = Some(MaterialId::new(index as u32));
            primitive.indices = Some(triangles);
            primitive
        })
        .collect();
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(parts));
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[test]
fn five_millimeter_gap_prevents_heat_bleed_and_the_other_calf_stays_at_rest() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    export(dir, "legs.glb", &twin_legs());
    let source = r#"bzi 1
option up_axis = +Y
legs = external_solid("legs.glb")
skeleton rig { joints: [
    { name: left, transform: { translate: [-10cm, 195cm, 0cm] } },
    { name: left_end, parent: left, transform: { translate: [0cm, -192.5cm, 0cm] } },
    { name: right, transform: { translate: [5mm, 195cm, 0cm] } },
    { name: right_end, parent: right, transform: { translate: [0cm, -192.5cm, 0cm] } },
] }
node { name: body, source: legs, skin: { skeleton: rig, weights: {
    kind: bone_heat, max_influences: 2, allowed_bones: [left, right],
} } }
animation { clip: bend, target: "body/left", timestamps: [0s, 1s],
    values: { axis_angle_deg: { axis: [0, 0, 1], angles_deg: [0deg, 45deg] } } }
"#;
    fs::write(dir.join("heat.bzi"), source).unwrap();
    fs::write(
        dir.join("proximity.bzi"),
        source.replace("kind: bone_heat", "kind: bone_proximity, falloff: 2"),
    )
    .unwrap();
    let mut bleed = Vec::new();
    for strategy in ["heat", "proximity"] {
        let input = format!("{strategy}.bzi");
        let output = format!("{strategy}.glb");
        cli(dir, &["build", &input, &output], true);
        let scene = import(dir, &output);
        let mesh = instance(&scene, "body");
        let palette = &scene[scene[mesh].skin.unwrap()].joints;
        let right = palette
            .iter()
            .position(|&id| scene[id].name.as_deref() == Some("right"))
            .unwrap() as u32;
        let at_rest = pose(&scene, 0.0);
        let bent = pose(&scene, 1.0);
        let mut maximum = 0.0_f32;
        let mut matched = 0;
        let mut stationary = 0;
        let mut moved = 0;
        let parts = &scene[scene[mesh].mesh].primitives;
        assert_eq!(
            parts.len(),
            2,
            "the test must retain its material partitions"
        );
        for (part, primitive) in parts.iter().enumerate() {
            let rest = vertices(&scene, &at_rest, mesh, part);
            let posed = vertices(&scene, &bent, mesh, part);
            for (i, (&original, &deformed)) in rest.iter().zip(&posed).enumerate() {
                let [x, y, _] = original;
                if (-0.005 - x).abs() < 1e-6 && y < 0.5 {
                    let (joints, weights) = primitive.influences.as_ref().unwrap().row(i).unwrap();
                    let weight = joints
                        .iter()
                        .zip(weights)
                        .find_map(|(&j, &w)| (j == right).then_some(w))
                        .unwrap_or(0.0);
                    maximum = maximum.max(weight);
                    matched += 1;
                    moved += usize::from(distance(original, deformed) > 0.8);
                }
                if x >= -1e-6 && y < 0.5 && strategy == "heat" {
                    near(deformed, original);
                    stationary += 1;
                }
            }
        }
        assert!(matched > 10);
        if strategy == "heat" {
            assert!(stationary > 10 && moved > 10);
        }
        bleed.push(maximum);
    }
    assert!(
        bleed[0] < 0.02 && bleed[1] > 0.5,
        "heat and proximity cross-leg weights: {bleed:?}"
    );
}

#[test]
fn describe_projects_the_weight_registry_and_mcp_discovery_stays_under_budget() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let description = cli(dir, &["describe", "group", "--json"], true);
    let description: Value = serde_json::from_slice(&description.stdout).unwrap();
    let schema = &description["node_ops"][0]["schema"]["$defs"]["weights"]["oneOf"];
    let variant = |kind| {
        schema
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["properties"]["kind"]["const"] == kind)
            .unwrap()
    };
    let heat = variant("bone_heat");
    assert_eq!(heat["properties"]["diffusion"]["default"], 1.0);
    assert_eq!(heat["properties"]["max_iterations"]["default"], 200);
    assert_eq!(heat["properties"]["max_iterations"]["minimum"], 16.0);
    assert_eq!(heat["properties"]["max_iterations"]["maximum"], 512.0);
    assert_eq!(heat["properties"]["max_influences"]["default"], 4);
    let transfer = variant("transfer");
    assert!(
        transfer["required"]
            .as_array()
            .unwrap()
            .contains(&json!("source"))
    );
    let distance = transfer["properties"]["max_distance"]["anyOf"]
        .as_array()
        .unwrap();
    assert!(
        distance
            .iter()
            .any(|slot| slot["exclusiveMinimum"] == 0.0 && slot["x-baozi-unit"] == "m")
    );
    assert_eq!(transfer["properties"]["max_influences"]["default"], 4);

    let mut server = mcp_stdio::Server::start(dir, &["--init"]);
    server.init("2025-03-26");
    let described = server.call(
        "query",
        json!({"action":"describe", "topic":"group"}),
        false,
    );
    assert_eq!(described["data"], description);
    server.send(json!({"jsonrpc":"2.0", "id":"tools", "method":"tools/list", "params":{}}));
    let raw = server.receive_raw();
    let length = raw.len();
    println!(
        "MCP tools/list is {length} bytes ({}) including the frame newline",
        length + 1
    );
    assert!(length + 1 < 5_600);
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap()["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    server.finish(0);
}
