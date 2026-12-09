//! Exercises the embedded humanoid module through BZI checking and Scene lowering.

use baozi_core::{AnimationTarget, MeshInstance, Scene};
use baozi_model::csg::CsgControl;
use baozi_model::external::{NoopAssetResolver, extract_closed_solid_from_scene};
use baozi_model::mesh::PolyMesh;
use baozi_model::recipe::text::{
    NullResolver, TextCheckReport, check_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::{ModelBudget, ModelLedger, compile_recipe};

const CHARACTER: &str = r#"bzi 1
use "std/humanoid" as h
use "std/profiles" as prof
param stature: length = 1650mm
param heads: float = 6.5
let p = h.proportions(stature, heads)
let rest = h.rig_joints(stature, heads)
skeleton rig { joints: [
    { name: pelvis, transform: { translate: rest[0].translate } },
    for i, j in rest { if i > 0 { { name: j.name, parent: j.parent, transform: { translate: j.translate } } } },
] }
material skin_tone { base_color: [0.81, 0.48, 0.36, 1], roughness: 0.84 }
body_mesh = h.stylized_body(stature, heads) | paint(all, skin_tone)
head_mesh = h.stylized_head(p.head_h, 0.69, 0.20 * p.head_h) | paint(all, skin_tone)
left_mesh = h.hand_hull(+1, p.hand_len) | paint(all, skin_tone)
right_mesh = h.hand_hull(-1, p.hand_len) | paint(all, skin_tone)
node { name: body, source: body_mesh, skin: { skeleton: rig, weights: { kind: bone_heat } } }
node { name: face, source: head_mesh, translate: [0mm, 0mm, p.chin_z], skin: { skeleton: rig, weights: { kind: rigid, joint: head } } }
node { name: left_hand, source: left_mesh, translate: rest[8].pos, skin: { skeleton: rig, weights: { kind: rigid, joint: hand_l } } }
node { name: right_hand, source: right_mesh, translate: rest[16].pos, skin: { skeleton: rig, weights: { kind: rigid, joint: hand_r } } }
"#;

const FACE: &str = r#"base_head = h.stylized_head(p.head_h, 0.69, 0.20 * p.head_h) | paint(all, skin_tone)
let left_eye = frame([0.149 * p.head_h, -0.36 * p.head_h, 0.52 * p.head_h], -Y, +Z)
let right_eye = frame([-0.149 * p.head_h, -0.36 * p.head_h, 0.52 * p.head_h], -Y, +Z)
let left_cheek = frame([0.20 * p.head_h, -0.36 * p.head_h, 0.34 * p.head_h], -Y, +Z)
let right_cheek = frame([-0.20 * p.head_h, -0.36 * p.head_h, 0.34 * p.head_h], -Y, +Z)
eye_l = h.anime_eye_sketch(base_head, left_eye, 0.255 * p.head_h, 0.16 * p.head_h, depth = 0.19 * p.head_h)
eye_r = h.anime_eye_sketch(eye_l, right_eye, 0.255 * p.head_h, 0.16 * p.head_h, depth = 0.19 * p.head_h)
cheek_l = h.face_blush_sketch(eye_r, left_cheek, 0.15 * p.head_h, 0.079 * p.head_h, depth = 0.21 * p.head_h)
head_mesh = h.face_blush_sketch(cheek_l, right_cheek, 0.15 * p.head_h, 0.079 * p.head_h, depth = 0.21 * p.head_h)
"#;

const TUNIC_AND_GESTURE: &str = r#"material indigo { base_color: [0.06, 0.18, 0.37, 1], roughness: 0.85 }
wrap = loft { sections: [
    { profile: prof.ellipse(0.58 * p.hip_w, 0.48 * p.chest_d, 32), transform: { translate: [0mm, 0mm, p.hip_z - 0.02 * p.chin_z] } },
    { profile: prof.ellipse(0.58 * p.hip_w, 0.49 * p.chest_d, 32), transform: { translate: [0mm, 0mm, p.hip_z + 0.05 * p.chin_z] } },
    { profile: prof.ellipse(0.57 * p.waist_w, 0.51 * p.chest_d, 32), transform: { translate: [0mm, 0mm, p.waist_z] } },
    { profile: prof.ellipse(0.41 * p.shoulder_w, 0.52 * p.chest_d, 32), transform: { translate: [0mm, 0mm, p.chest_z + 0.012 * p.chin_z] } },
] }
tunic_mesh = wrap | shell {
    thickness: 2mm, open_faces: { or: [tag("loft_cap_start"), tag("loft_cap_end")] },
} | paint(all, indigo)
node { name: tunic, source: tunic_mesh, skin: { skeleton: rig, weights: { kind: transfer, source: body, max_distance: 120mm } } }
animation { clip: gesture, target: upper_arm_l, timestamps: [0s, 0.5s, 1s], values: { axis_angle_deg: { axis: [0, 1, 0], angles_deg: [0deg, -28deg, -53deg] } } }
animation { clip: gesture, target: thigh_r, timestamps: [0s, 0.5s, 1s], values: { axis_angle_deg: { axis: [1, 0, 0], angles_deg: [0deg, -14deg, -24deg] } } }
animation { clip: gesture, target: head, timestamps: [0s, 0.5s, 1s], values: { axis_angle_deg: { axis: [0, 0, 1], angles_deg: [0deg, -8deg, -15deg] } } }
"#;

const SEED_PROBE: &str = r#"
node { name: seed_probe, source: body_mesh, skin: { skeleton: rig, weights: { kind: bone_heat, diffusion: 0.0001 } } }
"#;

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn compile(source: &str) -> Scene {
    let report = check(source);
    assert!(
        report.passed() && report.diagnostics.is_empty(),
        "{report:#?}"
    );
    assert!(report.stats.loop_iterations < 64, "{:?}", report.stats);
    let budget = ModelBudget::default();
    let parsed =
        parse_recipe_bzi(source, &budget, &Default::default(), &Default::default()).unwrap();
    let compiled = compile_recipe(
        parsed.recipe(),
        &budget,
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    compiled.scene
}

fn mesh_instance<'a>(scene: &'a Scene, name: &str) -> &'a MeshInstance {
    scene
        .mesh_instances
        .iter()
        .find(|instance| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing mesh placement {name}"))
}

fn closed_sphere(scene: &Scene, name: &str) -> PolyMesh {
    // Skin lowering moves the mesh to a bind-space node under the shared rig.
    let node = mesh_instance(scene, name).node;
    let mut scene = scene.clone();
    scene[node].name = Some("surface_under_test".into());
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    // Solid extraction checks closure, winding, and triangle intersections.
    let mesh =
        extract_closed_solid_from_scene(&scene, Some("surface_under_test"), None, &mut ledger)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    let vertex_count = mesh.positions.len();
    assert!(mesh.signed_volume() > 0.0, "{name}");
    assert_eq!(
        vertex_count + mesh.faces.len(),
        mesh.edges().len() + 2,
        "{name}"
    );

    let mut neighbors = vec![Vec::new(); vertex_count];
    for edge in mesh.edges() {
        let [a, b] = edge.vertices.map(|vertex| vertex.0 as usize);
        neighbors[a].push(b);
        neighbors[b].push(a);
    }
    let mut visited = vec![false; vertex_count];
    let mut stack = vec![0];
    visited[0] = true;
    while let Some(vertex) = stack.pop() {
        for &neighbor in &neighbors[vertex] {
            if !visited[neighbor] {
                visited[neighbor] = true;
                stack.push(neighbor);
            }
        }
    }
    assert!(
        visited.into_iter().all(|seen| seen),
        "{name} has disconnected shells"
    );
    mesh
}

fn assert_leg_seeds(scene: &Scene, height_below_chin: f64) {
    let body = mesh_instance(scene, "seed_probe");
    let palette = &scene[body.skin.unwrap()].joints;
    let worlds = scene.compute_world_transforms();
    let thigh = *palette
        .iter()
        .find(|&&joint| scene[joint].name.as_deref() == Some("thigh_l"))
        .unwrap();
    let hip_z = worlds[thigh].transform_point3_f64([0.0; 3])[2];
    let mut sampled = [0; 2];
    for primitive in &scene[body.mesh].primitives {
        let rows = primitive.influences.as_ref().unwrap();
        for i in 0..primitive.positions.len() {
            let world = worlds[body.node].transform_point3_f64(primitive.positions.get_f64(i));
            let [x, _, z] = world;
            if z >= hip_z {
                continue;
            }
            if z < 0.48 * height_below_chin {
                assert!(
                    x.abs() > 0.01 * height_below_chin,
                    "leg clearance at {world:?}"
                );
            }
            // Centerline vertices at the crotch belong to the shared junction.
            if x.abs() < 1e-9 {
                continue;
            }
            let (own, opposite, side) = if x > 0.0 {
                ("_l", "_r", 0)
            } else {
                ("_r", "_l", 1)
            };
            let (indices, weights) = rows.row(i).unwrap();
            let name = scene[palette[indices[0] as usize]].name.as_deref().unwrap();
            // A direct seed dominates its row at this diffusion. Unseeded vertices can blend.
            assert!(
                !(weights[0] > 0.98 && name.ends_with(opposite)),
                "{world:?} seeds to {name} at {}",
                weights[0]
            );
            sampled[side] += usize::from(weights[0] > 0.98 && name.ends_with(own));
        }
    }
    assert!(
        sampled.iter().all(|&count| count > 50),
        "leg seed samples: {sampled:?}"
    );
}

fn assert_character(source: &str, height: f64, ratio: f64) -> Scene {
    let scene = compile(&format!("{source}{SEED_PROBE}"));
    let [skin] = scene.skins.as_slice() else {
        panic!("character placements must share one skin");
    };
    assert_eq!(skin.joints.len(), 21);
    let name = |i: usize| scene[skin.joints[i]].name.as_deref().unwrap();
    assert!(
        (0..5)
            .map(name)
            .eq(["pelvis", "spine", "chest", "neck", "head"])
    );
    for (first, side) in [(5, 'l'), (13, 'r')] {
        let limbs = [
            "shoulder",
            "upper_arm",
            "forearm",
            "hand",
            "thigh",
            "shin",
            "foot",
            "toe",
        ];
        for (offset, limb) in limbs.iter().enumerate() {
            assert_eq!(name(first + offset), format!("{limb}_{side}"));
        }
    }

    let height_below_chin = height - height / ratio;
    assert_leg_seeds(&scene, height_below_chin);
    // Solid extraction converts the +Z scene into +Y-up coordinates.
    let min_up = closed_sphere(&scene, "body").aabb().unwrap().min[1];
    assert!(min_up.abs() < 0.0005, "{ratio} heads: sole at {min_up} m");
    for part in ["face", "left_hand", "right_hand"] {
        let solid = closed_sphere(&scene, part);
        let instance = mesh_instance(&scene, part);
        assert_eq!(instance.skin, mesh_instance(&scene, "body").skin);
        if part == "face" {
            let min = solid
                .positions
                .iter()
                .map(|pos| pos[1])
                .fold(f64::INFINITY, f64::min);
            let max = solid
                .positions
                .iter()
                .map(|pos| pos[1])
                .fold(f64::NEG_INFINITY, f64::max);
            assert!((min - height_below_chin).abs() < 1e-6, "chin at {min}");
            assert!((max - height).abs() < 1e-6, "crown at {max}");
        }
    }
    let worlds = scene.compute_world_transforms();
    for (part, joint) in [
        ("left_hand", skin.joints[8]),
        ("right_hand", skin.joints[16]),
    ] {
        let wrist = worlds[joint].transform_point3_f64([0.0; 3]);
        let (placement, _) = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(part))
            .unwrap();
        let placement = worlds[placement].transform_point3_f64([0.0; 3]);
        assert!(
            wrist
                .iter()
                .zip(placement)
                .all(|(a, b)| (a - b).abs() < 1e-6)
        );
    }
    scene
}

#[test]
fn chibi_preset_checks_and_lowers_closed_shells_with_heat() {
    let source = CHARACTER.replace("1650mm", "1100mm").replace("6.5", "3.5");
    assert_character(&source, 1.1, 3.5);
}

#[test]
fn realistic_preset_checks_and_lowers_closed_shells_with_heat() {
    let source = CHARACTER.replace("1650mm", "1750mm").replace("6.5", "7.5");
    assert_character(&source, 1.75, 7.5);
}

#[test]
fn anime_character_shares_heat_and_transfer_on_one_animated_skin() {
    let source = CHARACTER.replace(
        "head_mesh = h.stylized_head(p.head_h, 0.69, 0.20 * p.head_h) | paint(all, skin_tone)\n",
        FACE,
    );
    let scene = assert_character(&format!("{source}{TUNIC_AND_GESTURE}"), 1.65, 6.5);
    let tunic = mesh_instance(&scene, "tunic");
    assert_eq!(tunic.skin, mesh_instance(&scene, "body").skin);
    assert!(scene[tunic.mesh].primitives.iter().any(|primitive| {
        let rows = primitive.influences.as_ref().unwrap();
        (0..primitive.positions.len()).any(|i| rows.row(i).unwrap().1.len() > 1)
    }));
    assert!(!scene.images.is_empty(), "eye and blush layers must bake");
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one gesture clip");
    };
    let targets: Vec<_> = clip
        .channels
        .iter()
        .map(|channel| {
            assert_eq!(channel.timestamps, [0.0, 0.5, 1.0]);
            let AnimationTarget::NodeRotation(joint) = channel.target else {
                panic!("expected a joint rotation");
            };
            assert!(scene.skins[0].joints.contains(&joint));
            scene[joint].name.as_deref().unwrap()
        })
        .collect();
    assert_eq!(targets, ["upper_arm_l", "thigh_r", "head"]);
}

#[test]
fn stylized_body_chest_is_wider_and_deeper_than_waist() {
    let scene = compile(CHARACTER);
    let body = mesh_instance(&scene, "body");
    let worlds = scene.compute_world_transforms();
    let world_to_z_up = |p: [f64; 3]| worlds[body.node].transform_point3_f64(p);
    let mut points = Vec::new();
    for primitive in &scene[body.mesh].primitives {
        for i in 0..primitive.positions.len() {
            points.push(world_to_z_up(primitive.positions.get_f64(i)));
        }
    }
    let slice_span = |z_target: f64, axis: usize| {
        let band: Vec<f64> = points
            .iter()
            .filter(|p| (p[2] - z_target).abs() < 0.03 && p[0].abs() < 0.16)
            .map(|p| p[axis])
            .collect();
        assert!(!band.is_empty(), "empty torso slice at z={z_target}");
        let min = band.iter().copied().fold(f64::INFINITY, f64::min);
        let max = band.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        max - min
    };
    let chin_z = 1.65 - 1.65 / 6.5;
    let waist_z = 0.685 * chin_z;
    let chest_z = 0.86 * chin_z;
    let waist_w = slice_span(waist_z, 0);
    let chest_w = slice_span(chest_z, 0);
    let waist_d = slice_span(waist_z, 1);
    let chest_d = slice_span(chest_z, 1);
    assert!(
        chest_w > waist_w,
        "expected chest width {chest_w:.4} > waist width {waist_w:.4}"
    );
    assert!(
        chest_d > waist_d,
        "expected chest depth {chest_d:.4} > waist depth {waist_d:.4}"
    );
}

#[test]
fn y_up_host_can_keep_the_head_in_character_space() {
    let scene = compile(
        r#"bzi 1
option up_axis = +Y
use "std/humanoid" as h
head_mesh = h.stylized_head(240mm, 0.69, 48mm, section_pitch = 90deg)
node { name: face, source: head_mesh }
"#,
    );
    let mesh = closed_sphere(&scene, "face");
    let max = mesh
        .positions
        .iter()
        .map(|pos| pos[2])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((max - 0.24).abs() < 1e-6);
}

#[test]
fn stylized_head_without_section_pitch_has_the_same_volume_in_each_host() {
    let [z_up, y_up] = ["+Z", "+Y"].map(|axis| {
        let source = format!(
            r#"bzi 1
option up_axis = {axis}
use "std/humanoid" as h
head_mesh = h.stylized_head(240mm, 0.69, 48mm)
node {{ name: face, source: head_mesh }}
"#
        );
        closed_sphere(&compile(&source), "face")
    });
    let z_bounds = z_up.aabb().unwrap();
    let y_bounds = y_up.aabb().unwrap();
    assert!(y_bounds.min[2].abs() < 1e-6, "{y_bounds:?}");
    assert!((y_bounds.max[2] - 0.24).abs() < 1e-6, "{y_bounds:?}");
    for (z, y) in [(0, 0), (1, 2), (2, 1)] {
        let z_extent = z_bounds.max[z] - z_bounds.min[z];
        let y_extent = y_bounds.max[y] - y_bounds.min[y];
        assert!(y_extent > 0.14, "collapsed head: {y_bounds:?}");
        assert!(
            (z_extent - y_extent).abs() < 1e-6,
            "{z_bounds:?}, {y_bounds:?}"
        );
    }
    let volume = y_up.signed_volume();
    assert!(volume > 0.003, "head volume {volume} m³");
    assert!((z_up.signed_volume() - volume).abs() < 1e-9);
}

#[test]
fn proportions_validate_height_and_the_inclusive_ratio_bounds() {
    for ratio in [2.5, 9.0] {
        let source = format!(
            r#"bzi 1
use "std/humanoid" as h
let p = h.proportions(1m, {ratio})
assert approx_eq(p.head_h * {ratio}, p.height, 0.001mm)
assert p.neck_z > p.shoulder_z && p.hip_z > p.knee_z && p.knee_z > p.ankle_z
"#
        );
        assert!(check(&source).passed());
    }
    for (args, message) in [
        ("0mm, 6.5", "positive height"),
        ("1m, 2.49", "head_ratio"),
        ("1m, 9.01", "head_ratio"),
    ] {
        let source = format!("bzi 1\nuse \"std/humanoid\" as h\nlet p = h.proportions({args})\n");
        let report = check(&source);
        assert!(!report.passed());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|item| item.message.contains(message)),
            "{report:?}"
        );
    }
}
