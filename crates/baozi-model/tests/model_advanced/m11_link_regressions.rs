//! Link-frame and collision-role regressions through recipe compilation.

use baozi_core::{AuthoredTransform, CollisionRole, MeshInstanceId, NodeId, Scene};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver, core_affine_to_row_major,
};
use baozi_model::math::{
    IDENTITY, Mat4D, Vec3D, mul, rotate_deg, sub, transform_point, transform_vec, translate,
};
use baozi_model::socket::Aabb64;
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn compile(
    document: &Value,
    resolver: &mut dyn ExternalAssetResolver,
) -> Result<Scene, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(document).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
    .map(|model| model.scene)
}

fn named(scene: &Scene, name: &str) -> NodeId {
    let index = scene
        .nodes
        .iter()
        .position(|node| node.name.as_deref() == Some(name))
        .unwrap();
    NodeId::new(u32::try_from(index).unwrap())
}

fn world_frame(scene: &Scene, node: NodeId) -> Mat4D {
    let columns = scene.compute_world_transforms_f64()[node.index()];
    std::array::from_fn(|row| std::array::from_fn(|column| columns[column][row]))
}

fn instance_bounds(scene: &Scene, instance: MeshInstanceId, frame: &Mat4D) -> Aabb64 {
    let instance = &scene[instance];
    let identity = [AuthoredTransform::IDENTITY];
    let placements = instance.instance_transforms.as_deref().unwrap_or(&identity);
    let mut bounds: Option<Aabb64> = None;
    for placement in placements {
        let world = mul(frame, &core_affine_to_row_major(placement.to_matrix()));
        for primitive in &scene[instance.mesh].primitives {
            for index in 0..primitive.positions.len() {
                let point = transform_point(&world, primitive.positions.get_f64(index));
                bounds
                    .get_or_insert_with(|| Aabb64::from_point(point))
                    .expand(point);
            }
        }
    }
    bounds.unwrap()
}

fn center(bounds: Aabb64) -> Vec3D {
    std::array::from_fn(|axis| bounds.min[axis].midpoint(bounds.max[axis]))
}

fn instance_center(scene: &Scene, node: NodeId, frame: &Mat4D) -> Vec3D {
    center(instance_bounds(scene, scene[node].mesh_instances[0], frame))
}

fn near<const N: usize>(actual: [f64; N], expected: [f64; N]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }
}

fn external_link() -> (Value, MemoryAssetResolver) {
    let mut external = compile(
        &json!({
            "schema_version": 1,
            "defs": {"unit": {"op": "box", "size": [1, 1, 1]}},
            "roots": [
                {"source": "unit", "transform": {"translate": [10, 0, 0]}},
                {"source": "unit"},
                {"source": "unit", "transform": {"translate": [20, 0, 0]}}
            ]
        }),
        &mut NoopAssetResolver,
    )
    .unwrap();
    external.mesh_instances[0].collision_role = CollisionRole::Visual;
    external.mesh_instances[1].collision_role = CollisionRole::Collision;
    external.mesh_instances[2].collision_role = CollisionRole::VisualAndCollision;
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("external", external);
    let document = json!({
        "schema_version": 1,
        "defs": {
            "external": {"op": "external_part", "logical_ref": "external"},
            "unit": {"op": "box", "size": [1, 1, 1]},
            "proxy": {"op": "transform", "source": "unit", "transform": {"translate": [4, 0, 0]}}
        },
        "roots": [
            {"source": "external", "name": "link", "rigid_body": {"kind": "static"}},
            {"source": "unit", "name": "obstacle", "transform": {"translate": [0.25, 0, 0]}}
        ]
    });
    (document, resolver)
}

fn link_geometry(scene: &Scene) -> Vec<(CollisionRole, Vec3D)> {
    let link = named(scene, "link");
    let frame = world_frame(scene, link);
    scene[link]
        .mesh_instances
        .iter()
        .map(|&id| {
            (
                scene[id].collision_role,
                center(instance_bounds(scene, id, &frame)),
            )
        })
        .collect()
}

#[test]
fn external_link_retains_source_collision_roles_and_only_visual_mass() {
    let (mut document, mut resolver) = external_link();
    let scene = compile(&document, &mut resolver).unwrap();
    assert_eq!(
        link_geometry(&scene),
        [
            (CollisionRole::Visual, [10.0, 0.0, 0.0]),
            (CollisionRole::Collision, [0.0; 3]),
            (CollisionRole::VisualAndCollision, [20.0, 0.0, 0.0])
        ]
    );
    let link = named(&scene, "link");
    let proxy = instance_bounds(
        &scene,
        scene[link].mesh_instances[1],
        &world_frame(&scene, link),
    );
    let obstacle = named(&scene, "obstacle");
    let obstacle = instance_bounds(
        &scene,
        scene[obstacle].mesh_instances[0],
        &world_frame(&scene, obstacle),
    );
    assert!(proxy.overlaps_coarse(&obstacle, 0.0));

    document["roots"][0]["rigid_body"] = json!({"kind": "dynamic", "density_kg_m3": 1});
    let scene = compile(&document, &mut resolver).unwrap();
    let body = scene[named(&scene, "link")].rigid_body.unwrap();
    near([body.mass_kg], [2.0]);
    near(body.center_of_mass, [15.0, 0.0, 0.0]);
    near(
        body.inertia_tensor,
        [1.0 / 3.0, 50.0 + 1.0 / 3.0, 50.0 + 1.0 / 3.0, 0.0, 0.0, 0.0],
    );
}

#[test]
fn explicit_link_collision_replaces_external_proxies() {
    let (mut document, mut resolver) = external_link();
    document["roots"][0]["collision"] = json!("proxy");
    document["roots"][0]["rigid_body"] = json!({"kind": "dynamic", "density_kg_m3": 1});
    let scene = compile(&document, &mut resolver).unwrap();
    assert_eq!(
        link_geometry(&scene),
        [
            (CollisionRole::Visual, [10.0, 0.0, 0.0]),
            (CollisionRole::Visual, [20.0, 0.0, 0.0]),
            (CollisionRole::Collision, [4.0, 0.0, 0.0])
        ]
    );
    let body = scene[named(&scene, "link")].rigid_body.unwrap();
    near([body.mass_kg], [2.0]);
    near(body.center_of_mass, [15.0, 0.0, 0.0]);
}

#[test]
fn mounted_joint_keeps_the_bottom_mating_center_at_the_pivot() {
    let scene = compile(
        &json!({
            "schema_version": 1,
            "defs": {"unit": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{
                "source": "unit", "name": "base", "rigid_body": {"kind": "static"},
                "children": [{
                    "source": "unit", "name": "arm", "attach": {"kind": "on_top"},
                    "joint": {"name": "hinge", "kind": "revolute"},
                    "rigid_body": {"kind": "dynamic", "density_kg_m3": 1},
                    "collision": "unit",
                    "children": [{
                        "source": "unit", "name": "tip", "transform": {"translate": [0, 2, 0]},
                        "rigid_body": {"kind": "static"}
                    }]
                }]
            }]
        }),
        &mut NoopAssetResolver,
    )
    .unwrap();
    assert_eq!(scene.nodes.len(), 3);
    let arm = named(&scene, "arm");
    let rest = world_frame(&scene, arm);
    near(transform_point(&rest, [0.0; 3]), [0.0, 0.5, 0.0]);
    assert_eq!(scene[arm].joint.as_ref().unwrap().axis, [0.0, 0.0, 1.0]);
    let quarter_turn = mul(&rest, &rotate_deg([0.0, 0.0, 90.0]));
    for &instance in &scene[arm].mesh_instances {
        let bounds = instance_bounds(&scene, instance, &IDENTITY);
        let bottom = [center(bounds)[0], bounds.min[1], center(bounds)[2]];
        near(transform_point(&rest, bottom), [0.0, 0.5, 0.0]);
        near(transform_point(&quarter_turn, bottom), [0.0, 0.5, 0.0]);
        near(transform_point(&rest, center(bounds)), [0.0, 1.0, 0.0]);
        near(
            transform_point(&quarter_turn, center(bounds)),
            [-0.5, 0.5, 0.0],
        );
    }
    let body = scene[arm].rigid_body.unwrap();
    near(body.center_of_mass, [0.0, 0.5, 0.0]);
    near(
        body.inertia_tensor,
        [1.0 / 6.0, 1.0 / 6.0, 1.0 / 6.0, 0.0, 0.0, 0.0],
    );
    let tip = named(&scene, "tip");
    near(
        instance_center(&scene, tip, &world_frame(&scene, tip)),
        [0.0, 3.0, 0.0],
    );
    let tip_pose = mul(
        &quarter_turn,
        &core_affine_to_row_major(scene[tip].transform.to_matrix()),
    );
    near(instance_center(&scene, tip, &tip_pose), [-2.5, 0.5, 0.0]);
}

#[test]
fn local_uniform_scale_preserves_metric_link_mass_and_inertia() {
    let mut document = json!({
        "schema_version": 1,
        "defs": {
            "unit": {"op": "box", "size": [1, 1, 1]},
            "shifted": {"op": "transform", "source": "unit", "transform": {"translate": [0.25, 0.5, -0.5]}}
        },
        "roots": [{
            "source": "shifted", "name": "body", "rigid_body": {"kind": "dynamic", "density_kg_m3": 1},
            "transform": {"scale": [2, 2, 2]}
        }]
    });
    let direct = compile(&document, &mut NoopAssetResolver).unwrap();
    let mut child = document["roots"][0].clone();
    child.as_object_mut().unwrap().remove("transform");
    document["roots"] = json!([{
        "source": "unit", "transform": {"scale": [2, 2, 2]}, "children": [child]
    }]);
    let error = compile(&document, &mut NoopAssetResolver).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("unit scale"), "{error}");
    let node = named(&direct, "body");
    let body = direct[node].rigid_body.unwrap();
    near([body.mass_kg], [8.0]);
    near(body.center_of_mass, [0.5, 1.0, -1.0]);
    near(
        body.inertia_tensor,
        [16.0 / 3.0, 16.0 / 3.0, 16.0 / 3.0, 0.0, 0.0, 0.0],
    );
    let world = world_frame(&direct, node);
    assert_eq!(world, IDENTITY);
    let bounds = instance_bounds(&direct, direct[node].mesh_instances[0], &world);
    near(bounds.min, [-0.5, 0.0, -2.0]);
    near(bounds.max, [1.5, 2.0, 0.0]);
}

#[test]
fn metric_inertia_follows_the_delivered_axes_under_a_rotated_parent() {
    let scene = compile(
        &json!({
            "schema_version": 1,
            "defs": {
                "box": {"op": "box", "size": [1, 2, 4]},
                "shifted": {"op": "transform", "source": "box", "transform": {"translate": [0.25, 0.5, -0.5]}}
            },
            "roots": [{
                "source": "box",
                "transform": {"translate": [16_777_217, 0, 0], "rotate_deg": [37.123456, 0, 0]},
                "children": [{
                    "source": "shifted", "name": "body", "rigid_body": {"kind": "dynamic", "density_kg_m3": 1},
                    "transform": {"rotate_deg": [-15.4321, 0, 0], "scale": [2, 2, 2]}
                }]
            }]
        }),
        &mut NoopAssetResolver,
    )
    .unwrap();
    let node = named(&scene, "body");
    assert!(matches!(
        scene[node].transform,
        AuthoredTransform::Trs { .. }
    ));
    let world = world_frame(&scene, node);
    near(transform_point(&world, [0.0; 3]), [16_777_217.0, 0.0, 0.0]);
    let authored = 37.123456_f64 - 15.4321;
    let delivered = world[2][1].atan2(world[1][1]);
    let (s, c) = (authored.to_radians() - delivered).sin_cos();
    let [ix, iy, iz] = [80.0, 68.0, 20.0].map(|value| 64.0 * value / 12.0);
    let body = scene[node].rigid_body.unwrap();
    near([body.mass_kg], [64.0]);
    near(
        transform_vec(&world, body.center_of_mass),
        transform_vec(&rotate_deg([authored, 0.0, 0.0]), [0.5, 1.0, -1.0]),
    );
    near(
        body.inertia_tensor,
        [
            ix,
            c * c * iy + s * s * iz,
            s * s * iy + c * c * iz,
            0.0,
            0.0,
            s * c * (iy - iz),
        ],
    );
}

#[test]
fn joint_trs_preserves_a_small_offset_under_a_distant_parent() {
    let scene = compile(
        &json!({
            "schema_version": 1,
            "defs": {"unit": {"op": "box", "size": [1, 1, 1]}},
            "roots": [{
                "source": "unit", "transform": {"translate": [16_777_217, 0, 0]},
                "rigid_body": {"kind": "static"},
                "children": [{
                    "source": "unit", "name": "hinge", "transform": {"translate": [0.25, 0, 0]},
                    "rigid_body": {"kind": "dynamic", "mass_kg": 1},
                    "joint": {"name": "hinge", "kind": "revolute"}
                }]
            }]
        }),
        &mut NoopAssetResolver,
    )
    .unwrap();
    let hinge = named(&scene, "hinge");
    assert!(matches!(
        scene[hinge].transform,
        AuthoredTransform::Trs { .. }
    ));
    let rest = world_frame(&scene, hinge);
    let pivot = [16_777_217.25, 0.0, 0.0];
    near(transform_point(&rest, [0.0; 3]), pivot);
    near(instance_center(&scene, hinge, &rest), pivot);
    let pose = mul(&rest, &rotate_deg([0.0, 0.0, 90.0]));
    near(instance_center(&scene, hinge, &pose), pivot);
}

#[test]
fn nested_mount_inherits_the_folded_group_frame() {
    let scene = compile(
        &json!({
            "schema_version": 1,
            "defs": {
                "unit": {"op": "box", "size": [1, 1, 1]},
                "parts": {"op": "group", "children": [{
                    "source": "unit", "transform": {"translate": [2, 0, 0]},
                    "children": [{
                        "source": "unit", "attach": {"kind": "on_top"},
                        "children": [{
                            "source": "unit", "name": "tip", "attach": {"kind": "on_top"},
                            "joint": {"name": "hinge", "kind": "revolute"},
                            "rigid_body": {"kind": "dynamic", "density_kg_m3": 1}, "collision": "unit"
                        }]
                    }]
                }]},
                "shifted": {"op": "transform", "source": "parts", "transform": {"translate": [0, 3, 0]}}
            },
            "roots": [{
                "source": "shifted", "name": "body", "rigid_body": {"kind": "dynamic", "density_kg_m3": 1},
                "transform": {"translate": [16_777_217, 0, 0]}
            }]
        }),
        &mut NoopAssetResolver,
    )
    .unwrap();
    let body = named(&scene, "body");
    let tip = named(&scene, "tip");
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene[tip].parent, Some(body));
    near([scene[body].rigid_body.unwrap().mass_kg], [2.0]);
    let rest = world_frame(&scene, tip);
    near(transform_point(&rest, [0.0; 3]), [16_777_219.0, 4.5, 0.0]);
    let physics = scene[tip].rigid_body.unwrap();
    near([physics.mass_kg], [1.0]);
    near(physics.center_of_mass, [0.0, 0.5, 0.0]);
    let pose = mul(&rest, &rotate_deg([0.0, 0.0, 90.0]));
    for &instance in &scene[tip].mesh_instances {
        near(
            center(instance_bounds(&scene, instance, &rest)),
            [16_777_219.0, 5.0, 0.0],
        );
        near(
            center(instance_bounds(&scene, instance, &pose)),
            [16_777_218.5, 4.5, 0.0],
        );
    }
}

#[test]
fn reflected_prismatic_joint_retains_its_authored_world_direction() {
    let mut document = json!({
        "schema_version": 1,
        "defs": {"unit": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{"source": "unit", "rigid_body": {"kind": "static"}, "children": [{
            "source": "unit", "name": "moving", "transform": {"scale": [-1, 1, 1]},
            "joint": {"name": "slider", "kind": "prismatic", "axis": [1, 0, 0]}
        }]}]
    });
    for body in [
        json!({"kind": "static"}),
        json!({"kind": "dynamic", "mass_kg": 1}),
    ] {
        document["roots"][0]["children"][0]["rigid_body"] = body;
        let scene = compile(&document, &mut NoopAssetResolver).unwrap();
        let moving = named(&scene, "moving");
        let rest = world_frame(&scene, moving);
        let axis = scene[moving].joint.as_ref().unwrap().axis;
        let posed = mul(&rest, &translate(axis));
        near(
            sub(
                instance_center(&scene, moving, &posed),
                instance_center(&scene, moving, &rest),
            ),
            [-1.0, 0.0, 0.0],
        );
    }
}

#[test]
fn reflected_angular_joints_preserve_the_authored_rotation_sense() {
    let mut document = json!({
        "schema_version": 1,
        "defs": {
            "unit": {"op": "box", "size": [1, 1, 1]},
            "shifted": {"op": "transform", "source": "unit", "transform": {"translate": [1, 0, 0]}}
        },
        "roots": [{"source": "unit", "rigid_body": {"kind": "static"}, "children": [{
            "source": "shifted", "name": "moving", "transform": {"scale": [-1, 1, 1]},
            "joint": {"name": "hinge", "kind": "revolute", "axis": [0, 0, 1]}
        }]}]
    });
    for kind in ["revolute", "continuous"] {
        document["roots"][0]["children"][0]["joint"]["kind"] = json!(kind);
        for body in [
            json!({"kind": "static"}),
            json!({"kind": "dynamic", "mass_kg": 1}),
        ] {
            document["roots"][0]["children"][0]["rigid_body"] = body;
            let scene = compile(&document, &mut NoopAssetResolver).unwrap();
            let moving = named(&scene, "moving");
            let rest = world_frame(&scene, moving);
            let axis = scene[moving].joint.as_ref().unwrap().axis;
            assert_eq!([axis[0], axis[1]], [0.0; 2]);
            let posed = mul(&rest, &rotate_deg([0.0, 0.0, 90.0 * axis[2]]));
            near(instance_center(&scene, moving, &rest), [-1.0, 0.0, 0.0]);
            near(instance_center(&scene, moving, &posed), [0.0, 1.0, 0.0]);
        }
    }
}

#[test]
fn physical_link_preserves_f64_world_offsets_for_meshes_and_descendants() {
    let mut document = json!({
        "schema_version": 1,
        "defs": {"unit": {"op": "box", "size": [1, 1, 1]}},
        "roots": [{
            "source": "unit", "name": "body", "collision": "unit",
            "rigid_body": {"kind": "static"}, "transform": {"translate": [16_777_217, 0, 0]},
            "children": [{
                "source": "unit", "name": "child", "transform": {"translate": [1, 2, 3]},
                "rigid_body": {"kind": "static"}
            }]
        }]
    });
    for with_mass in [false, true] {
        if with_mass {
            document["roots"][0]["rigid_body"]["mass_kg"] = json!(1);
        }
        let scene = compile(&document, &mut NoopAssetResolver).unwrap();
        let node = named(&scene, "body");
        let frame = world_frame(&scene, node);
        for &instance in &scene[node].mesh_instances {
            assert_eq!(
                center(instance_bounds(&scene, instance, &frame)),
                [16_777_217.0, 0.0, 0.0]
            );
        }
        let child = named(&scene, "child");
        near(
            instance_center(&scene, child, &world_frame(&scene, child)),
            [16_777_218.0, 2.0, 3.0],
        );
        if with_mass {
            let body = scene[node].rigid_body.unwrap();
            assert_eq!(
                transform_point(&frame, body.center_of_mass),
                [16_777_217.0, 0.0, 0.0]
            );
            near(
                body.inertia_tensor,
                [1.0 / 6.0, 1.0 / 6.0, 1.0 / 6.0, 0.0, 0.0, 0.0],
            );
        }
    }
}

#[test]
fn animation_of_a_folded_rigid_subpart_reports_the_link_conflict() {
    let mut document = json!({
        "schema_version": 1,
        "defs": {
            "unit": {"op": "box", "size": [1, 1, 1]},
            "group": {"op": "group", "children": [{"source": "unit", "name": "moving"}]}
        },
        "roots": [{"source": "group", "name": "body"}],
        "animations": [{"target": "moving", "timestamps": [0, 1], "values": {"translation": [[0, 0, 0], [1, 0, 0]]}}]
    });
    let scene = compile(&document, &mut NoopAssetResolver).unwrap();
    assert_eq!(scene.animations.len(), 1);
    document["roots"][0]["rigid_body"] = json!({"kind": "static"});
    let error = compile(&document, &mut NoopAssetResolver).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("rigid_body"), "{error}");
    assert!(error.message.contains("moving"), "{error}");
    assert!(error.message.contains("body"), "{error}");
    document["animations"] = json!([]);
    let scene = compile(&document, &mut NoopAssetResolver).unwrap();
    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(scene[scene.roots[0]].mesh_instances.len(), 1);
}
