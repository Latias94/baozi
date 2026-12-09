//! Model-to-Core rigging tests with analytic rest and animated vertex positions.

use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    AnimationTarget, AnimationValues, AuthoredTransform, NodeId, Primitive, Quat, Scene,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::math::{cross, dot, sub};
use baozi_model::recipe::{
    AnimationTrackDef, InstanceNode, NodeDef, TrackInterpolation, TrackValues, TransformDef,
};
use baozi_model::rig::{JointDef, SkinBindDef, WeightStop, WeightStrategy};
use baozi_model::selector::FaceSelector;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn decode(value: Value) -> Recipe {
    Recipe::from_json_bounded(
        &serde_json::to_vec(&value).unwrap(),
        &ModelBudget::default(),
    )
    .unwrap()
}

fn rig(joints: Value, weights: Value) -> Recipe {
    decode(json!({
        "schema_version": 1,
        "defs": {"body": {"op": "box", "size": [2, 2, 2]}},
        "skeletons": {"rig": {"joints": joints}},
        "roots": [{"source": "body", "name": "arm", "skin": {"skeleton": "rig", "weights": weights}}]
    }))
}

fn two_joints(weights: Value) -> Recipe {
    rig(
        json!([{"name": "base"}, {"name": "tip", "parent": "base"}]),
        weights,
    )
}

fn weights(recipe: &mut Recipe) -> &mut WeightStrategy {
    &mut recipe.roots[0].skin.as_mut().unwrap().weights
}

fn build(recipe: &Recipe, budget: &ModelBudget) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn compile(recipe: &Recipe) -> CompiledModel {
    build(recipe, &ModelBudget::default()).unwrap()
}

fn error(recipe: &Recipe) -> ModelError {
    build(recipe, &ModelBudget::default()).unwrap_err()
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 2e-5, "{actual} != {expected}");
}

fn near_point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        near(actual, expected);
    }
}

fn rows(primitive: &Primitive) -> impl Iterator<Item = (&[u32], &[f32])> {
    let influences = primitive.influences.as_ref().unwrap();
    assert_eq!(influences.offsets.len(), primitive.positions.len() + 1);
    assert_eq!(influences.offsets[0], 0);
    assert_eq!(
        *influences.offsets.last().unwrap() as usize,
        influences.weights.len()
    );
    assert_eq!(influences.joints.len(), influences.weights.len());
    (0..primitive.positions.len()).map(move |vertex| {
        let row = influences.row(vertex).unwrap();
        assert!((1..=4).contains(&row.0.len()));
        assert!(
            row.1
                .iter()
                .all(|weight| weight.is_finite() && *weight > 0.0)
        );
        assert_eq!(row.1.iter().sum::<f32>(), 1.0);
        assert_eq!(row.0.iter().collect::<BTreeSet<_>>().len(), row.0.len());
        row
    })
}

fn target_node(scene: &Scene, channel: usize) -> NodeId {
    match scene.animations[0].channels[channel].target {
        AnimationTarget::NodeTranslation(node) | AnimationTarget::NodeRotation(node) => node,
        _ => panic!("expected node channel"),
    }
}

fn translation(target: &str, timestamps: Vec<f64>) -> AnimationTrackDef {
    AnimationTrackDef {
        clip: None,
        target: target.into(),
        values: TrackValues::Translation(vec![[0.0; 3]; timestamps.len()]),
        timestamps,
        interpolation: TrackInterpolation::Linear,
    }
}

#[test]
fn forest_has_parent_first_palette_and_deforms_live_vertices_around_the_bind_pivot() {
    let mut recipe = rig(
        json!([
            {"name": "tip", "parent": "base", "transform": {
                "translate": [0.5, 0, 0], "rotate_deg": [0, 0, 90], "scale": [2, 1, 0.5]
            }},
            {"name": "base"},
            {"name": "aux", "transform": {"translate": [0, 3, 0]}}
        ]),
        json!({"kind": "axis_gradient", "axis": [10, 0, 0], "stops": [
            {"coord": -2, "joint": "base"}, {"coord": 2, "joint": "tip"}
        ]}),
    );
    let half = std::f32::consts::FRAC_1_SQRT_2;
    recipe.animations.push(AnimationTrackDef {
        clip: None,
        target: "arm/tip".into(),
        timestamps: vec![0.0, 1.0],
        interpolation: TrackInterpolation::Slerp,
        values: TrackValues::Rotation(vec![[0.0, 0.0, half, half], [0.0, 0.0, 1.0, 0.0]]),
    });
    let model = compile(&recipe);
    let scene = &model.scene;
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(scene.skins.len(), 1);
    let instance = &scene.mesh_instances[0];
    assert!(instance.instance_transforms.is_none());
    let skin = &scene[instance.skin.unwrap()];
    let [base, tip, aux] = skin.joints.as_slice() else {
        panic!("expected three palette joints");
    };
    assert_eq!(scene[*base].name.as_deref(), Some("base"));
    assert_eq!(scene[*tip].name.as_deref(), Some("tip"));
    assert_eq!(scene[*aux].name.as_deref(), Some("aux"));
    let skeleton_root = skin.skeleton.unwrap();
    assert_eq!(scene[*tip].parent, Some(*base));
    assert_eq!(scene[*base].parent, Some(skeleton_root));
    assert_eq!(scene[*aux].parent, Some(skeleton_root));
    assert!(!skin.joints.contains(&skeleton_root));
    assert_eq!(scene[instance.node].parent, scene[skeleton_root].parent);
    assert_eq!(scene[instance.node].transform, AuthoredTransform::IDENTITY);

    let primitive = &scene[instance.mesh].primitives[0];
    let mut palette = Vec::new();
    let rest = scene.compute_world_transforms();
    skin.compute_palette(&rest, None, &mut palette).unwrap();
    for matrix in &palette {
        for vertex in 0..primitive.positions.len() {
            let point = primitive.positions.get_f64(vertex);
            near_point(matrix.transform_point3_f64(point), point);
        }
    }

    // Sample the authored Core channel and use Core's live world matrices and
    // skin palette. Compute the expected bent positions independently from the
    // two known bind-space weights and a rotation about x = 0.5.
    let channel = &scene.animations[0].channels[0];
    assert_eq!(target_node(scene, 0), *tip);
    let AnimationValues::Quat(keys) = &channel.values else {
        panic!("expected joint rotation keys");
    };
    let [first, last] = keys.as_slice() else {
        panic!("expected two raw rotation keys");
    };
    assert_eq!(channel.timestamps, [0.0, 1.0]);
    for time in [0.0_f64, 0.5, 1.0] {
        let mut locals = scene
            .nodes
            .iter()
            .map(|node| node.transform)
            .collect::<Vec<_>>();
        let AuthoredTransform::Trs { rotation, .. } = &mut locals[tip.index()] else {
            panic!("expected animatable joint TRS");
        };
        *rotation = Quat::from(*first).slerp(Quat::from(*last), time as f32);
        let worlds = scene.compute_world_transforms_with(&locals);
        skin.compute_palette(&worlds, None, &mut palette).unwrap();
        let (sin, cos) = (time * std::f64::consts::FRAC_PI_2).sin_cos();
        for (vertex, (joints, weights)) in rows(primitive).enumerate() {
            let [x, y, z] = primitive.positions.get_f64(vertex);
            let mut actual = [0.0; 3];
            for (&joint, &weight) in joints.iter().zip(weights) {
                let transformed = palette[joint as usize].transform_point3_f64([x, y, z]);
                for (lane, transformed) in actual.iter_mut().zip(transformed) {
                    *lane += transformed * f64::from(weight);
                }
            }
            let fraction = (x + 2.0) / 4.0;
            let bent = [
                0.5 + (x - 0.5) * cos - y * sin,
                (x - 0.5) * sin + y * cos,
                z,
            ];
            let expected = std::array::from_fn(|axis| {
                [x, y, z][axis] * (1.0 - fraction) + bent[axis] * fraction
            });
            near_point(actual, expected);
        }
    }
}

#[test]
fn reused_skeletons_share_joints_and_bind_space_within_the_same_parent_scope() {
    let mut recipe = two_joints(json!({"kind": "rigid", "joint": "tip"}));
    recipe.animations.push(translation("tip", vec![0.0, 1.0]));
    let model = compile(&recipe);
    assert_eq!(target_node(&model.scene, 0), model.scene.skins[0].joints[1]);
    recipe.roots[0].name = None;
    let model = compile(&recipe);
    assert_eq!(target_node(&model.scene, 0), model.scene.skins[0].joints[1]);

    recipe.roots[0].name = Some("left".into());
    recipe.roots[0].transform.translate = [2.0, 0.0, 0.0];
    let mut right = recipe.roots[0].clone();
    right.name = Some("right".into());
    right.transform.translate = [5.0, 0.0, 0.0];
    right.transform.scale = [-2.0, 0.5, 1.0];
    recipe.roots.push(right);
    let model = compile(&recipe);
    let scene = &model.scene;
    assert_eq!(scene.skins.len(), 1);
    let skin = &scene.skins[0];
    assert_eq!(skin.joints.len(), 2);
    assert_eq!(target_node(scene, 0), skin.joints[1]);
    assert_eq!(scene.animations[0].channels.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 2);
    let skin_id = scene.mesh_instances[0].skin.unwrap();
    let rest = scene.compute_world_transforms();
    let mut palette = Vec::new();
    skin.compute_palette(&rest, None, &mut palette).unwrap();
    for (instance, (x, scale)) in scene
        .mesh_instances
        .iter()
        .zip([(2.0, [1.0; 3]), (5.0, [2.0, 0.5, 1.0])])
    {
        assert_eq!(instance.skin, Some(skin_id));
        assert!(instance.instance_transforms.is_none());
        let primitive = &scene[instance.mesh].primitives[0];
        assert_eq!(primitive.face_count(), 12);
        let triangles = primitive.indices.as_ref().unwrap().as_chunks::<3>().0;
        let normals = primitive
            .normals
            .as_ref()
            .unwrap()
            .values
            .as_chunks::<3>()
            .0;
        for (triangle, normals) in triangles.iter().zip(normals) {
            let [a, b, c] = triangle.map(|index| primitive.positions.get_f64(index as usize));
            let face_normal = cross(sub(b, a), sub(c, a));
            assert!(dot(face_normal, sub(a, [x, 0.0, 0.0])) > 0.0);
            assert!(
                normals
                    .iter()
                    .all(|n| dot(face_normal, n.map(f64::from)) > 0.0)
            );
        }
        for (vertex, (joints, weights)) in rows(primitive).enumerate() {
            assert_eq!(joints, [1]);
            assert_eq!(weights, [1.0]);
            let bind = primitive.positions.get_f64(vertex);
            let world = palette[1].transform_point3_f64(bind);
            near_point(world, rest[instance.node].transform_point3_f64(bind));
            near_point(
                [(world[0] - x).abs(), world[1].abs(), world[2].abs()],
                scale,
            );
        }
    }

    recipe.animations[0].target = "left/tip".into();
    let model = compile(&recipe);
    assert_eq!(target_node(&model.scene, 0), model.scene.skins[0].joints[1]);
    recipe.animations[0].target = "right/tip".into();
    let model = compile(&recipe);
    assert_eq!(target_node(&model.scene, 0), model.scene.skins[0].joints[1]);
    recipe
        .animations
        .push(translation("left/tip", vec![0.0, 1.0]));
    let conflict = error(&recipe);
    assert_eq!(conflict.kind, ModelErrorKind::InvalidRecipe);
    assert!(conflict.message.contains("conflicting animation channels"));

    let mut other_parent = InstanceNode::pivot();
    other_parent.children.push(recipe.roots.pop().unwrap());
    recipe.roots.push(other_parent);
    recipe.animations[0].target = "tip".into();
    let ambiguous = error(&recipe);
    assert_eq!(ambiguous.kind, ModelErrorKind::InvalidRecipe);
    assert!(ambiguous.message.contains("ambiguous"));

    recipe.animations[0].target = "left/tip".into();
    recipe.animations[1].target = "right/tip".into();
    let model = compile(&recipe);
    let scene = &model.scene;
    assert_eq!(scene.skins.len(), 2);
    assert_ne!(target_node(scene, 0), target_node(scene, 1));
    for (index, skin) in scene.skins.iter().enumerate() {
        assert_eq!(target_node(scene, index), skin.joints[1]);
        let instance = &scene.mesh_instances[index];
        assert_eq!(instance.skin.unwrap().index(), index);
        assert_eq!(
            scene[instance.node].parent,
            scene[skin.skeleton.unwrap()].parent
        );
        for (joints, weights) in rows(&scene[instance.mesh].primitives[0]) {
            assert_eq!(joints, [1]);
            assert_eq!(weights, [1.0]);
        }
    }
}

#[test]
fn axis_gradient_clamps_merges_repeated_joints_and_applies_smoothstep() {
    for (stops, smoothstep, expected) in [
        (vec![(-0.5, "base"), (0.5, "tip")], false, [1.0, 0.0]),
        (vec![(-2.0, "base"), (2.0, "tip")], false, [0.75, 0.25]),
        (vec![(-2.0, "base"), (2.0, "tip")], true, [0.84375, 0.15625]),
        (
            vec![(-2.0, "base"), (0.0, "base"), (2.0, "tip")],
            false,
            [1.0, 0.5],
        ),
    ] {
        let mut recipe = two_joints(json!({"kind": "rigid", "joint": "base"}));
        *weights(&mut recipe) = WeightStrategy::AxisGradient {
            axis: [4.0, 0.0, 0.0],
            stops: stops
                .into_iter()
                .map(|(coord, joint)| WeightStop {
                    coord,
                    joint: joint.into(),
                })
                .collect(),
            smoothstep,
        };
        let model = compile(&recipe);
        let primitive = &model.scene.meshes[0].primitives[0];
        assert_eq!(primitive.positions.len(), 8);
        for (vertex, (joints, weights)) in rows(primitive).enumerate() {
            let [x, _, _] = primitive.positions.get_f64(vertex);
            let base_weight = joints
                .iter()
                .position(|joint| *joint == 0)
                .map_or(0.0, |index| weights[index]);
            assert_eq!(base_weight, expected[usize::from(x > 0.0)]);
        }
    }
}

#[test]
fn bone_proximity_assigns_segments_to_parents_and_drops_negligible_weights() {
    let recipe = rig(
        json!([
            {"name": "base", "transform": {"translate": [-2, 1, 1]}},
            {"name": "tip", "parent": "base", "transform": {"translate": [4, 0, 0]}},
            {"name": "far", "transform": {"translate": [1000000, 0, 0]}}
        ]),
        json!({"kind": "bone_proximity", "falloff": 2, "max_influences": 3}),
    );
    let model = compile(&recipe);
    let primitive = &model.scene.meshes[0].primitives[0];
    let mut saw_segment = false;
    let mut saw_blend = false;
    for (vertex, (joints, weights)) in rows(primitive).enumerate() {
        assert!(!joints.contains(&2));
        let point = primitive.positions.get_f64(vertex);
        if point[1..] == [1.0, 1.0] {
            assert_eq!(joints, [0]);
            assert_eq!(weights, [1.0]);
            saw_segment = true;
        } else if point == [1.0, -1.0, 1.0] {
            // Squared distances are 4 to the outgoing segment and 5 to its continuation.
            assert_eq!(joints, [0, 1]);
            near(f64::from(weights[0]), 5.0 / 9.0);
            near(f64::from(weights[1]), 4.0 / 9.0);
            saw_blend = true;
        }
    }
    assert!(saw_segment && saw_blend);
}

#[test]
fn bone_proximity_follows_humanoid_limbs_and_blends_the_elbow_ring() {
    for (scale, falloff) in [(1.0, 2), (1.0 / 1024.0, 8)] {
        assert_humanoid_weights(scale, falloff);
    }
}

fn assert_humanoid_weights(scale: f64, falloff: u32) {
    let scaled = |point: [f64; 3]| point.map(|coordinate| coordinate * scale);
    let regions = [
        ("lower_torso", [0.0, 1.0, 0.0], 0),
        ("clavicle", [0.5, 2.0, 0.0], 1),
        ("neck", [0.0, 2.5, 0.0], 1),
        ("upper_arm", [2.0, 2.0, 0.0], 3),
        ("forearm", [4.0, 2.0, 0.0], 4),
        ("head", [0.0, 3.5, 0.0], 2),
        ("elbow", [3.0625, 2.0, 0.0], 4),
    ];
    let recipe = decode(json!({
        "schema_version": 1,
        "defs": {
            "sample": {"op": "box", "size": scaled([0.125; 3])},
            "body": {"op": "group", "children": regions.map(|(name, translate, _)| json!({
                "source": "sample", "name": name, "transform": {"translate": scaled(translate)}
            }))}
        },
        "skeletons": {"rig": {"joints": [
            {"name": "pelvis"},
            {"name": "chest", "parent": "pelvis", "transform": {"translate": scaled([0.0, 2.0, 0.0])}},
            {"name": "head", "parent": "chest", "transform": {"translate": scaled([0.0, 1.0, 0.0])}},
            {"name": "left_arm", "parent": "chest", "transform": {"translate": scaled([1.0, 0.0, 0.0])}},
            {"name": "left_forearm", "parent": "left_arm", "transform": {"translate": scaled([2.0, 0.0, 0.0])}}
        ]}},
        "roots": [{
            "source": "body",
            "skin": {"skeleton": "rig", "weights": {
                "kind": "bone_proximity", "falloff": falloff, "max_influences": 2
            }}
        }]
    }));
    let model = compile(&recipe);
    let scene = &model.scene;
    assert_eq!(scene.mesh_instances.len(), regions.len());
    let mut elbow_ring_vertices = 0;
    for (instance, (name, _, dominant)) in scene.mesh_instances.iter().zip(regions) {
        let primitive = &scene[instance.mesh].primitives[0];
        for (vertex, (joints, weights)) in rows(primitive).enumerate() {
            if name == "elbow" && primitive.positions.get_f64(vertex)[0] == 3.0 * scale {
                assert_eq!(joints, [3, 4]);
                assert_eq!(weights, [0.5, 0.5]);
                elbow_ring_vertices += 1;
            } else {
                assert_eq!(joints[0], dominant, "{name}: {joints:?} {weights:?}");
                if name != "elbow" {
                    assert!(weights[0] > 0.9, "{name}: {weights:?}");
                }
            }
        }
    }
    assert_eq!(elbow_ring_vertices, 4);
}

#[test]
fn bone_proximity_breaks_ties_by_palette_index_and_handles_zero_length_bones() {
    let mut recipe = rig(
        json!(
            (0..5)
                .map(|index| json!({"name": format!("j{index}")}))
                .collect::<Vec<_>>()
        ),
        json!({"kind": "bone_proximity", "falloff": 2, "max_influences": 4}),
    );
    for falloff in [2.0, f64::MAX] {
        *weights(&mut recipe) = WeightStrategy::BoneProximity {
            falloff,
            max_influences: 4,
            allowed_bones: Vec::new(),
        };
        let model = compile(&recipe);
        let primitive = &model.scene.meshes[0].primitives[0];
        for (joints, weights) in rows(primitive) {
            assert_eq!(joints, [0, 1, 2, 3]);
            assert_eq!(weights, [0.25; 4]);
        }
    }
    let joints = &mut recipe.skeletons.get_mut("rig").unwrap().joints;
    joints[0].transform.translate = [-1.0, 1.0, 1.0];
    joints[1].parent = Some("j0".into());
    let model = compile(&recipe);
    let primitive = &model.scene.meshes[0].primitives[0];
    let vertex = (0..primitive.positions.len())
        .find(|&vertex| primitive.positions.get_f64(vertex) == [-1.0, 1.0, 1.0])
        .unwrap();
    assert_eq!(rows(primitive).nth(vertex).unwrap(), (&[0][..], &[1.0][..]));
}

#[test]
fn bone_proximity_filters_allowed_bone_owners_and_validates_joint_names() {
    // The outgoing segment from the allowed branch still reaches the excluded leaf.
    let source = r#"bzi 1
body = box(2m, 2m, 2m)
skeleton rig { joints: [
    { name: leaf, parent: branch, transform: { translate: [10m, 0, 0] } },
    { name: branch, transform: { translate: [-10m, 0, 0] } },
    { name: remote, transform: { translate: [100m, 0, 0] } },
] }
node { source: body, skin: { skeleton: rig, weights: {
    kind: bone_proximity, falloff: 2.0, max_influences: 4, allowed_bones: [branch],
} } }
"#;
    use baozi_model::recipe::text::{NullResolver, check_recipe_bzi, parse_recipe_bzi};

    let budget = ModelBudget::default();
    let limits = Default::default();
    let template = Default::default();
    let control = CsgControl::default();
    let parse = |source| parse_recipe_bzi(source, &budget, &limits, &template).unwrap();
    let joint_index = |scene: &Scene, name| {
        scene.skins[0]
            .joints
            .iter()
            .position(|&id| scene[id].name.as_deref() == Some(name))
            .unwrap() as u32
    };
    let parsed = parse(source);
    let model = compile(parsed.recipe());
    let branch = joint_index(&model.scene, "branch");
    for row in rows(&model.scene.meshes[0].primitives[0]) {
        assert_eq!(row, (&[branch][..], &[1.0][..]));
    }
    let canonical = parsed.recipe().to_canonical_json().unwrap();
    assert!(canonical.contains(r#""allowed_bones":["branch"]"#));
    let unfiltered_source = source.replace("[branch]", "[]");
    let unfiltered = parse(&unfiltered_source);
    assert!(
        !unfiltered
            .recipe()
            .to_canonical_json()
            .unwrap()
            .contains("allowed_bones")
    );
    let unfiltered = compile(unfiltered.recipe());
    let leaf = joint_index(&unfiltered.scene, "leaf");
    assert!(
        rows(&unfiltered.scene.meshes[0].primitives[0]).any(|(joints, _)| joints.contains(&leaf))
    );

    let invalid = source.replace("[branch]", "[branch, missing]");
    let report = check_recipe_bzi(
        &invalid,
        &Default::default(),
        &budget,
        &limits,
        &template,
        control,
        &NullResolver,
    );
    assert!(!report.passed());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.message.contains("unknown joint \"missing\""))
    );
    assert!(
        error(parse(&invalid).recipe())
            .message
            .contains("unknown joint \"missing\"")
    );
}

fn vertex_bindings(primitive: &Primitive) -> BTreeMap<[u64; 3], BTreeSet<u32>> {
    let mut positions = BTreeMap::new();
    for (vertex, (joints, weights)) in rows(primitive).enumerate() {
        assert_eq!(weights, [1.0]);
        let position = primitive
            .positions
            .get_f64(vertex)
            .map(|value| if value == 0.0 { 0 } else { value.to_bits() });
        positions
            .entry(position)
            .or_insert_with(BTreeSet::new)
            .insert(joints[0]);
    }
    positions
}

fn assert_triangle_binding(primitive: &Primitive, expected: impl Fn([[f64; 3]; 3]) -> u32) {
    let influences = primitive.influences.as_ref().unwrap();
    for triangle in primitive.indices.as_ref().unwrap().as_chunks::<3>().0 {
        let points = triangle.map(|vertex| primitive.positions.get_f64(vertex as usize));
        let joint = expected(points);
        for &vertex in triangle {
            let (joints, weights) = influences.row(vertex as usize).unwrap();
            assert_eq!(joints, [joint]);
            assert_eq!(weights, [1.0]);
        }
    }
}

#[test]
fn face_tag_binding_splits_shared_vertices_before_csr_and_bills_extra_copies() {
    let mut recipe = two_joints(json!({"kind": "rigid", "joint": "base"}));
    let rigid = compile(&recipe);
    let original = &rigid.scene.meshes[0].primitives[0];
    *weights(&mut recipe) = WeightStrategy::ByFaceTag {
        rules: BTreeMap::from([("cap_top".into(), "tip".into())]),
        fallback_joint: "base".into(),
    };
    let model = compile(&recipe);
    let primitive = &model.scene.meshes[0].primitives[0];
    assert_eq!(model.scene.meshes[0].primitives.len(), 1);
    assert_eq!(primitive.positions.len(), 12);
    assert_eq!(primitive.normals, original.normals);
    assert_eq!(primitive.texcoords, original.texcoords);
    assert_eq!(primitive.face_count(), original.face_count());
    assert_eq!(model.stats.usage.vertices, rigid.stats.usage.vertices + 4);
    let bindings = vertex_bindings(primitive);
    assert_eq!(bindings.len(), 8);
    assert_eq!(
        bindings.values().filter(|joints| joints.len() == 2).count(),
        4
    );
    let expected = |points: [[f64; 3]; 3]| u32::from(points.iter().all(|point| point[1] == 1.0));
    assert_triangle_binding(primitive, expected);

    let budget = ModelBudget {
        max_vertices: rigid.stats.usage.vertices,
        ..ModelBudget::default()
    };
    assert_eq!(
        build(&recipe, &budget).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );

    recipe.materials.insert("accent".into(), Default::default());
    recipe.defs.insert(
        "paint".into(),
        NodeDef::PaintMaterial {
            source: "body".into(),
            selector: FaceSelector::Tag("cap_bottom".into()),
            material: "accent".into(),
            assertion: Default::default(),
        },
    );
    recipe.roots[0].source = Some("paint".into());
    let model = compile(&recipe);
    assert_eq!(model.scene.meshes[0].primitives.len(), 2);
    for (primitive, (vertices, unique)) in model.scene.meshes[0]
        .primitives
        .iter()
        .zip([(12, 8), (4, 4)])
    {
        assert_eq!(primitive.positions.len(), vertices);
        assert_eq!(vertex_bindings(primitive).len(), unique);
        assert_triangle_binding(primitive, expected);
    }
}

#[test]
fn overlapping_face_rules_must_agree_on_a_joint() {
    let mut recipe = two_joints(json!({
        "kind": "by_face_tag", "rules": {"cap_top": "tip", "marked": "base"}, "fallback_joint": "base"
    }));
    recipe.defs.insert(
        "tagged".into(),
        NodeDef::TagFaces {
            source: "body".into(),
            selector: FaceSelector::Tag("cap_top".into()),
            tag: "marked".into(),
            assertion: Default::default(),
        },
    );
    recipe.roots[0].source = Some("tagged".into());
    let conflict = error(&recipe);
    assert_eq!(conflict.kind, ModelErrorKind::InvalidRecipe);
    assert!(conflict.message.contains("cap_top") && conflict.message.contains("marked"));
    let WeightStrategy::ByFaceTag { rules, .. } = weights(&mut recipe) else {
        unreachable!()
    };
    rules.insert("marked".into(), "tip".into());
    assert_eq!(
        compile(&recipe).scene.meshes[0].primitives[0]
            .positions
            .len(),
        12
    );
}

#[cfg(feature = "csg")]
#[test]
fn boolean_cut_faces_resolve_tags_in_their_own_original_run() {
    // Both leaf boxes intern the common built-in tags in the same order. Their
    // next tag therefore has the same numeric ID, with a different name in
    // each leaf's namespace.
    let recipe = decode(json!({
        "schema_version": 1,
        "defs": {
            "stock_box": {"op": "box", "size": [4, 4, 4]},
            "cutter_box": {"op": "box", "size": [2, 2, 2]},
            "stock": {"op": "tag_faces", "source": "stock_box", "selector": "all", "tag": "stock_bind"},
            "cutter_tags": {"op": "tag_faces", "source": "cutter_box", "selector": "all", "tag": "cut_bind"},
            "cutter": {"op": "transform", "source": "cutter_tags", "transform": {"translate": [1.5, 0, 0]}},
            "cut": {"op": "boolean", "operation": "difference", "left": "stock", "right": "cutter"}
        },
        "skeletons": {"rig": {"joints": [{"name": "stock"}, {"name": "cut"}, {"name": "fallback"}]}},
        "roots": [{"name":"bracket", "source": "cut", "transform":{"translate":[5,-3,0.125],"scale":[2,0.5,1.25]},
            "skin": {"skeleton": "rig", "weights": {
                "kind": "by_face_tag", "rules": {"stock_bind": "stock", "cut_bind": "cut"}, "fallback_joint": "fallback"
            }}}],
        "animations": [{"target":"bracket/cut", "timestamps":[0,1],"values":{"translation":[[0,0,0],[1,0,0]]}}]
    }));
    let model = compile(&recipe);
    assert!(model.stats.boolean_seam_edge_count > 0);
    assert_eq!(model.scene.meshes[0].primitives.len(), 1);
    let primitive = &model.scene.meshes[0].primitives[0];
    let bindings = vertex_bindings(primitive);
    assert!(
        bindings
            .values()
            .any(|joints| *joints == BTreeSet::from([0, 1]))
    );
    assert!(
        bindings
            .values()
            .any(|joints| *joints == BTreeSet::from([0]))
    );
    assert!(
        bindings
            .values()
            .any(|joints| *joints == BTreeSet::from([1]))
    );
    assert_triangle_binding(primitive, |points| {
        let exterior = (0..3).any(|axis| {
            [-2.0, 2.0].into_iter().any(|plane| {
                points
                    .iter()
                    .all(|point| (point[axis] - plane).abs() < 1e-8)
            })
        });
        u32::from(!exterior)
    });
    let scene = &model.scene;
    let instance = &scene.mesh_instances[0];
    assert!(instance.instance_transforms.is_none());
    let skin = &scene[instance.skin.unwrap()];
    let joint = target_node(scene, 0);
    assert_eq!(joint, skin.joints[1]);
    let mut locals = scene
        .nodes
        .iter()
        .map(|node| node.transform)
        .collect::<Vec<_>>();
    let AuthoredTransform::Trs { translation, .. } = &mut locals[joint.index()] else {
        panic!("expected animatable joint TRS");
    };
    let AnimationValues::Vec3(keys) = &scene.animations[0].channels[0].values else {
        panic!("expected translation keys");
    };
    *translation = keys[1].into();
    let mut rest = Vec::new();
    let mut animated = Vec::new();
    skin.compute_palette(&scene.compute_world_transforms(), None, &mut rest)
        .unwrap();
    skin.compute_palette(
        &scene.compute_world_transforms_with(&locals),
        None,
        &mut animated,
    )
    .unwrap();
    for (vertex, (joint, _)) in rows(primitive).enumerate() {
        let joint = joint[0] as usize;
        let point @ [x, y, z] = primitive.positions.get_f64(vertex);
        let expected @ [world_x, world_y, world_z] =
            [2.0 * x + 5.0, 0.5 * y - 3.0, 1.25 * z + 0.125];
        near_point(rest[joint].transform_point3_f64(point), expected);
        near_point(
            animated[joint].transform_point3_f64(point),
            [world_x + 2.0 * f64::from(joint == 1), world_y, world_z],
        );
    }
}

#[test]
fn joint_forest_validation_rejects_invalid_references_cycles_and_nonpositive_scale() {
    for joints in [
        json!([]),
        json!([{"name": "base"}, {"name": "base"}]),
        json!([{"name": "base", "parent": "missing"}]),
        json!([{"name": "base", "parent": "base"}]),
        json!([{"name": "base", "parent": "tip"}, {"name": "tip", "parent": "base"}]),
        json!([{"name": "base", "transform": {"scale": [0, 1, 1]}}]),
        json!([{"name": "base", "transform": {"scale": [-1, -1, 1]}}]),
        json!([{"name": "base/child"}]),
    ] {
        let recipe = rig(joints, json!({"kind": "rigid", "joint": "base"}));
        assert_eq!(error(&recipe).kind, ModelErrorKind::InvalidRecipe);
    }
}

#[test]
fn relative_bind_inversion_accepts_small_scales_and_rejects_unrepresentable_ibms() {
    let mut recipe = rig(
        json!([{"name": "base", "transform": {"scale": [0.00001, 0.00001, 0.00001]}}]),
        json!({"kind": "rigid", "joint": "base"}),
    );
    let model = compile(&recipe);
    let skin = &model.scene.skins[0];
    let mut palette = Vec::new();
    skin.compute_palette(&model.scene.compute_world_transforms(), None, &mut palette)
        .unwrap();
    near_point(
        palette[0].transform_point3_f64([1.0, -2.0, 3.0]),
        [1.0, -2.0, 3.0],
    );
    recipe.skeletons.get_mut("rig").unwrap().joints[0]
        .transform
        .scale = [1e-40; 3];
    assert_eq!(error(&recipe).kind, ModelErrorKind::SingularTransform);
}

#[test]
fn weight_strategy_arguments_are_validated_before_geometry_binding() {
    for weights in [
        json!({"kind": "rigid", "joint": "missing"}),
        json!({"kind": "axis_gradient", "axis": [0, 0, 0], "stops": [{"coord": 0, "joint": "base"}, {"coord": 1, "joint": "tip"}]}),
        json!({"kind": "axis_gradient", "axis": [1, 0, 0], "stops": [{"coord": 0, "joint": "base"}]}),
        json!({"kind": "axis_gradient", "axis": [1, 0, 0], "stops": [{"coord": 0, "joint": "base"}, {"coord": 0, "joint": "tip"}]}),
        json!({"kind": "bone_proximity", "falloff": 0.99, "max_influences": 2}),
        json!({"kind": "bone_proximity", "falloff": 2, "max_influences": 0}),
        json!({"kind": "bone_proximity", "falloff": 2, "max_influences": 5}),
        json!({"kind": "by_face_tag", "rules": {}, "fallback_joint": "missing"}),
        json!({"kind": "by_face_tag", "rules": {"unused_tag": "missing"}, "fallback_joint": "base"}),
    ] {
        assert_eq!(
            error(&two_joints(weights)).kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}

fn chain(count: usize) -> Recipe {
    let mut recipe = two_joints(json!({"kind": "rigid", "joint": "base"}));
    recipe.skeletons.get_mut("rig").unwrap().joints = (0..count)
        .map(|index| JointDef {
            name: format!("j{index}"),
            parent: index.checked_sub(1).map(|parent| format!("j{parent}")),
            transform: TransformDef::default(),
        })
        .collect();
    *weights(&mut recipe) = WeightStrategy::Rigid { joint: "j0".into() };
    recipe
}

#[path = "m4_rig/delivery.rs"]
mod delivery;
