//! Analytic assembly and skin pose checks through the public recipe entry point.

use baozi_core::{
    AnimationTarget, AnimationValues, AuthoredTransform, MetadataValue, NodeId, Quat, Scene,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn build(value: &Value, embed: bool) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(value).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions {
            embed_mating_metadata: embed,
            ..CompileOptions::default()
        },
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn node(scene: &Scene, name: &str) -> NodeId {
    let index = scene
        .nodes
        .iter()
        .position(|node| node.name.as_deref() == Some(name))
        .unwrap();
    NodeId::new(index as u32)
}

fn check<const N: usize>(actual: [f64; N], expected: [f64; N]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 8e-6),
        "{actual:?} != {expected:?}"
    );
}

fn rotate_z([x, y, z]: [f64; 3], angle: f64) -> [f64; 3] {
    let (sin, cos) = angle.to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos, z]
}

fn local_pose(scene: &Scene, time: f64) -> Vec<AuthoredTransform> {
    let mut pose = scene
        .nodes
        .iter()
        .map(|node| node.transform)
        .collect::<Vec<_>>();
    for channel in &scene.animations[0].channels {
        let upper = channel.timestamps.partition_point(|key| *key <= time);
        let first = upper.saturating_sub(1);
        let last = upper.min(channel.timestamps.len() - 1);
        let fraction = if first == last {
            0.0
        } else {
            ((time - channel.timestamps[first])
                / (channel.timestamps[last] - channel.timestamps[first])) as f32
        };
        match (&channel.target, &channel.values) {
            (AnimationTarget::NodeRotation(id), AnimationValues::Quat(keys)) => {
                let AuthoredTransform::Trs { rotation, .. } = &mut pose[id.index()] else {
                    panic!("rotation must target TRS")
                };
                *rotation = Quat::from(keys[first]).slerp(Quat::from(keys[last]), fraction);
            }
            (AnimationTarget::NodeTranslation(id), AnimationValues::Vec3(keys)) => {
                let AuthoredTransform::Trs { translation, .. } = &mut pose[id.index()] else {
                    panic!("translation must target TRS")
                };
                *translation = std::array::from_fn(|axis| {
                    keys[first][axis] * (1.0 - fraction) + keys[last][axis] * fraction
                })
                .into();
            }
            _ => panic!("unexpected channel"),
        }
    }
    pose
}

#[test]
fn eccentric_socket_and_reused_rig_follow_analytic_world_trajectories() {
    let mut recipe = json!({
        "schema_version":1,
        "defs":{
            "body":{"op":"box","size":[4,2,2]},
            "arm":{"op":"box","size":[2,2,2]},
            "socket_body":{"op":"define_sockets","source":"body","sockets":[
                {"name":"left","origin":[-2,0,0],"up":[0,1,0],"forward":[0,0,1]},
                {"name":"right","origin":[2,0,0],"up":[0,1,0],"forward":[0,0,1]}
            ]},
            "socket_arm":{"op":"define_sockets","source":"arm","sockets":[
                {"name":"inner_plus","origin":[1,0,0],"up":[0,1,0],"forward":[0,0,1]},
                {"name":"inner_minus","origin":[-1,0,0],"up":[0,1,0],"forward":[0,0,1]}
            ]}
        },
        "skeletons":{"arm_rig":{"joints":[
            {"name":"elbow","parent":"base","transform":{"translate":[0.5,0,0]}}, {"name":"base"}
        ]}},
        "roots":[{
            "name":"body","source":"socket_body","ground":true,
            "transform":{"translate":[10,7,-2],"rotate_deg":[0,0,90],"scale":[2,1,0.5]},
            "children":[
                {"name":"left_arm","source":"socket_arm","transform":{"scale":[1.25,0.5,2]},
                 "attach":{"kind":"socket","parent_socket":{"named":"left"},"child_socket":{"named":"inner_plus"},"gap":0.25},
                 "skin":{"skeleton":"arm_rig","weights":{"kind":"rigid","joint":"elbow"}}},
                {"name":"right_arm","source":"socket_arm",
                 "attach":{"kind":"socket","parent_socket":{"named":"right"},"child_socket":{"named":"inner_minus"},"gap":-0.125},
                 "skin":{"skeleton":"arm_rig","weights":{"kind":"rigid","joint":"elbow"}}}
            ]
        }],
        "motions":[
            {"kind":"spin","target":"body","axis":[0,0,1],"start_time":0,"duration":1,"start_angle_deg":0,"angle_deg":90},
            {"kind":"spin","target":"left_arm","axis":[0,0,1],"start_time":0,"duration":1,"start_angle_deg":0,"angle_deg":360},
            {"kind":"spin","target":"right_arm/elbow","axis":[0,0,1],"start_time":0,"duration":1,"start_angle_deg":0,"angle_deg":90}
        ],
        "animations":[{"target":"left_arm/elbow","timestamps":[0,1],"values":{"translation":[[0.5,0,0],[0.5,0.5,0]]}}]
    });
    let model = build(&recipe, false).unwrap();
    let embedded = build(&recipe, true).unwrap();
    assert_eq!(model.recipe_digest, embedded.recipe_digest);
    assert_ne!(model.build_key, embedded.build_key);
    assert!(model.scene.metadata.is_empty());
    assert_eq!(model.mating_relations, embedded.mating_relations);
    let MetadataValue::Array(metadata) = &embedded.scene.metadata["baozi_mating_relations_v1"]
    else {
        panic!("expected mating declarations")
    };
    assert_eq!(metadata.len(), 2);

    let scene = &model.scene;
    let body = node(scene, "body");
    assert_eq!(scene.roots, [body]);
    let mut palette = Vec::new();
    let rest = scene.compute_world_transforms();
    check(scene.compute_bounds_f64().unwrap().0, [9.0, 0.0, -3.0]);
    for (index, (name, socket_x, mount_x, gap)) in [
        ("left_arm", 1.0, -2.25, 0.25),
        ("right_arm", -1.0, 1.875, -0.125),
    ]
    .into_iter()
    .enumerate()
    {
        let target = node(scene, name);
        assert!(matches!(
            scene[target].transform,
            AuthoredTransform::Trs { .. }
        ));
        let mount = scene[target].parent.unwrap();
        assert_eq!(scene[mount].parent, Some(body));
        let instance = &scene.mesh_instances[index + 1];
        assert!(instance.instance_transforms.is_none());
        let skin = &scene[instance.skin.unwrap()];
        let child_offset = scene[instance.node].parent.unwrap();
        assert_eq!(scene[child_offset].parent, Some(target));
        assert_eq!(scene[skin.skeleton.unwrap()].parent, Some(child_offset));
        assert_eq!(scene[instance.node].transform, AuthoredTransform::IDENTITY);
        let relation = &model.mating_relations[index];
        assert_eq!(relation.reference_node, body);
        assert_eq!(relation.target_leaf_nodes, [body]);
        assert_eq!(relation.child_leaf_nodes, [instance.node]);
        assert_eq!(relation.label, format!("body -> {name}"));
        assert_eq!(relation.expected_gap_meters, gap);
        check(relation.plane_point_local, [-2.0 * socket_x, 0.0, 0.0]);
        check(relation.plane_normal_local, [-socket_x, 0.0, 0.0]);
        let half_height = if index == 0 { 0.5 } else { 1.0 };
        let extents = [relation.u_axis_local, relation.v_axis_local]
            .map(|[_, y, z]| half_height * y.abs() + z.abs());
        check(relation.footprint_min_uv, extents.map(|extent| -extent));
        check(relation.footprint_max_uv, extents);
        check(
            baozi_model::math::cross(relation.u_axis_local, relation.v_axis_local),
            relation.plane_normal_local,
        );

        let primitive = &scene[instance.mesh].primitives[0];
        let row = primitive.influences.as_ref().unwrap();
        skin.compute_palette(&rest, None, &mut palette).unwrap();
        for vertex in 0..primitive.positions.len() {
            let point = primitive.positions.get_f64(vertex);
            assert_eq!(row.row(vertex), Some((&[1][..], &[1.0][..])));
            check(
                palette[1].transform_point3_f64(point),
                rest[instance.node].transform_point3_f64(point),
            );
        }
        for time in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let worlds = scene.compute_world_transforms_with(&local_pose(scene, time));
            skin.compute_palette(&worlds, None, &mut palette).unwrap();
            let parent = |[x, y, z]: [f64; 3]| {
                let [x, y, z] = rotate_z([2.0 * x, y, z * 0.5], 90.0 + 90.0 * time);
                [x + 10.0, y + 9.5, z - 2.0]
            };
            check(
                worlds[instance.node].transform_point3_f64([socket_x, 0.0, 0.0]),
                parent([mount_x, 0.0, 0.0]),
            );
            for vertex in 0..primitive.positions.len() {
                let [x, y, z] = primitive.positions.get_f64(vertex);
                let expected = if index == 0 {
                    let [x, y, z] = rotate_z(
                        [1.25 * (x - socket_x), 0.5 * (y + 0.5 * time), 2.0 * z],
                        360.0 * time,
                    );
                    parent([mount_x + x, y, z])
                } else {
                    let [x, y, z] = rotate_z([x - 0.5, y, z], 90.0 * time);
                    parent([mount_x + x + 0.5 - socket_x, y, z])
                };
                check(palette[1].transform_point3_f64([x, y, z]), expected);
            }
        }
    }
    recipe["animations"][0]["target"] = json!("elbow");
    let err = build(&recipe, false).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("ambiguous"));
}

#[test]
fn named_operators_mount_real_children_and_preserve_anonymous_siblings() {
    for (op, expected_normal) in [
        (
            json!({"op":"place_on_top","target":"large","child":"small","gap":0.125}),
            [0.0, 1.0, 0.0],
        ),
        (
            json!({"op":"attach_socket","target":"large","child":"small","target_socket":{"anchor":"max_x"},"child_socket":{"anchor":"min_x"}}),
            [1.0, 0.0, 0.0],
        ),
    ] {
        let mut recipe = json!({"schema_version":1,"defs":{
            "large":{"op":"box","size":[4,4,4]},
            "small":{"op":"box","size":[2,2,2]},"pair":op
        },"roots":[{"source":"pair"}]});
        let legacy = build(&recipe, false).unwrap();
        assert_eq!(legacy.scene.nodes.len(), 3);
        assert_eq!(legacy.scene.nodes[1].parent, legacy.scene.nodes[2].parent);
        recipe["defs"]["pair"]["target_name"] = json!("target");
        recipe["defs"]["pair"]["child_name"] = json!("child");
        recipe["animations"] = json!([{"target":"target","timestamps":[0,1],"values":{"translation":[[0,0,0],[1,2,3]]}}]);
        let named = build(&recipe, false).unwrap();
        let scene = &named.scene;
        let target = node(scene, "target");
        let child = node(scene, "child");
        assert_eq!(scene[scene[child].parent.unwrap()].parent, Some(target));
        let relation = &named.mating_relations[0];
        assert_eq!(relation.reference_node, target);
        assert_eq!(relation.target_leaf_nodes, [target]);
        check(relation.plane_normal_local, expected_normal);
        check(relation.footprint_min_uv, [-1.0, -1.0]);
        check(relation.footprint_max_uv, [1.0, 1.0]);
        let leaf = relation.child_leaf_nodes[0];
        let rest = scene.compute_world_transforms()[leaf].transform_point3_f64([0.0; 3]);
        let moved = scene.compute_world_transforms_with(&local_pose(scene, 1.0))[leaf]
            .transform_point3_f64([0.0; 3]);
        check(std::array::from_fn(|i| moved[i] - rest[i]), [1.0, 2.0, 3.0]);
    }
}

#[test]
fn attach_requires_a_parent_and_cannot_be_combined_with_grounding() {
    for roots in [
        json!([{"source":"box","attach":{"kind":"on_top"}}]),
        json!([{"source":"box","children":[{"source":"box","ground":true,"attach":{"kind":"on_top"}}]}]),
    ] {
        let err = build(
            &json!({"schema_version":1,"defs":{"box":{"op":"box","size":[1,1,1]}},"roots":roots}),
            false,
        )
        .unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        assert!(err.message.contains("requires a parent"), "{err}");
    }
}
