use std::collections::BTreeMap;

use baozi_core::{
    AuthoredTransform, Axis, LogicalMesh, Node, Primitive, Quat, Scene, SceneSpace, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver};
use baozi_model::math::{cross, dot, length, sub};
use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::{
    CollisionProxyKind, CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind,
    Recipe, RecipeBuilder, compile_recipe,
};
use serde_json::{Value, json};

type Point = [f64; 3];

fn compile(
    value: &Value,
    resolver: &mut dyn ExternalAssetResolver,
) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(value).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
}

fn world_points(scene: &Scene) -> Vec<Vec<Point>> {
    let worlds = scene.compute_world_transforms();
    let visible = scene.compute_effective_visibility();
    scene
        .placements(&worlds)
        .filter(|placed| visible[placed.node.unwrap().index()])
        .map(|placed| {
            scene[placed.mesh]
                .primitives
                .iter()
                .flat_map(|primitive| {
                    (0..primitive.corner_count()).map(move |corner| {
                        placed.transform.transform_point3_f64(
                            primitive.positions.get_f64(primitive.vertex_index(corner)),
                        )
                    })
                })
                .collect()
        })
        .collect()
}

fn bounds(points: &[Point]) -> [Point; 2] {
    assert!(!points.is_empty());
    points
        .iter()
        .skip(1)
        .fold([points[0]; 2], |[min, max], point| {
            [
                std::array::from_fn(|axis| min[axis].min(point[axis])),
                std::array::from_fn(|axis| max[axis].max(point[axis])),
            ]
        })
}

fn check(actual: Point, expected: Point) {
    assert!(
        length(sub(actual, expected)) < 3e-6,
        "{actual:?} != {expected:?}"
    );
}

fn placed_mesh(
    scene: &mut Scene,
    primitive: Primitive,
) -> (baozi_core::NodeId, baozi_core::MeshId) {
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    (node, mesh)
}

fn external_triangle() -> MemoryAssetResolver {
    let mut scene = Scene::new();
    scene.space = SceneSpace {
        up_axis: Some(Axis::PosZ),
        front_axis: Some(Axis::NegY),
        unit_scale_to_meters: Some(0.5),
        ..SceneSpace::GLTF
    };
    let mut triangle = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64; 3],
            [4.0, 0.0, 0.0],
            [0.0, 0.0, 2.0],
            [500., 500., 500.],
        ]
        .into(),
    );
    triangle.indices = Some(vec![0, 1, 2]);
    let (node, mesh) = placed_mesh(&mut scene, triangle);
    scene[node].transform = AuthoredTransform::Trs {
        translation: [6.0, 0.0, 2.0].into(),
        rotation: Quat::IDENTITY,
        scale: [-1.0, 1.0, 1.0].into(),
    };
    let instance = scene[node].mesh_instances[0];
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::Trs {
        translation: [0.0, 0.0, 2.0].into(),
        rotation: Quat::IDENTITY,
        scale: [1.0; 3].into(),
    }]);
    let mut hidden = Node::new();
    hidden.visible = false;
    let hidden = scene.add_root_node(hidden);
    let mut far = Node::new();
    far.transform = AuthoredTransform::Trs {
        translation: [30.0; 3].into(),
        rotation: Quat::IDENTITY,
        scale: [1.0; 3].into(),
    };
    let hidden_child = scene.add_child_node(hidden, far.clone()).unwrap();
    scene.add_mesh_instance(hidden_child, mesh).unwrap();
    let unplaced = scene.add_root_node(far);
    let unplaced = scene.add_mesh_instance(unplaced, mesh).unwrap();
    scene[unplaced].instance_transforms = Some(Vec::new());
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("triangle", scene);
    resolver
}

#[test]
fn rotated_referenced_geometry_agrees_across_fit_anchors_ground_stack_and_proxy() {
    let q = 0.5_f64.sqrt();
    let mut resolver = external_triangle();
    let mut value = json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"triangle"},
            "group": {"op":"group", "children":[{"source":"raw"}]},
            "placed": {"op":"transform", "source":"group",
                       "transform":{"rotate_deg":[0,0,45], "translate":[2,-4,5]}},
            "fitted": {"op":"fit_bounds", "source":"placed", "target_extent_m":6.0*q},
            "boxed": {"op":"fit_bounds", "source":"placed", "fit_box_m":[q,7.0*q,0.5],
                      "center_xz":false, "ground_y":false},
            "proxy": {"op":"collision_proxy", "source":"placed", "margin_m":0.25},
            "block": {"op":"box", "size":[1,1,1]},
            "stack": {"op":"place_on_top", "target":"placed", "child":"block", "gap":0.125}
        },
        "roots": [
            {"source":"placed"}, {"source":"placed", "ground":true},
            {"source":"fitted"}, {"source":"boxed"}, {"source":"proxy"}, {"source":"stack"}
        ]
    });
    let min = [2.0 - q, -4.0 + 3.0 * q, 5.0];
    let max = [2.0 + q, -4.0 + 6.0 * q, 5.0];
    for (name, _) in anchors(min, max) {
        value["defs"][name] = json!({
            "op":"attach_socket", "target":"placed", "target_socket":{"anchor":name},
            "child":"block", "child_socket":{"anchor":"center"}
        });
        value["roots"]
            .as_array_mut()
            .unwrap()
            .push(json!({"source":name}));
    }
    let compiled = compile(&value, &mut resolver).unwrap();
    let measured = world_points(&compiled.scene);
    assert_eq!(measured.len(), 7 + 2 * anchors(min, max).len());
    for (index, expected) in [
        [min, max],
        [[min[0], 0.0, min[2]], [max[0], 3.0 * q, max[2]]],
        [[-2.0 * q, 0., 0.], [2.0 * q, 6.0 * q, 0.]],
        [min.map(|v| v * 0.5), max.map(|v| v * 0.5)],
        [min.map(|v| v - 0.25), max.map(|v| v + 0.25)],
        [min, max],
        [[1.5, max[1] + 0.125, 4.5], [2.5, max[1] + 1.125, 5.5]],
    ]
    .into_iter()
    .enumerate()
    {
        let [actual_min, actual_max] = bounds(&measured[index]);
        check(actual_min, expected[0]);
        check(actual_max, expected[1]);
    }
    let (pairs, remainder) = measured[7..].as_chunks::<2>();
    assert!(remainder.is_empty());
    for ((name, expected), pair) in anchors(min, max).into_iter().zip(pairs) {
        let [min, max] = bounds(&pair[1]);
        let actual = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        assert!(
            length(sub(actual, expected)) < 3e-6,
            "anchor {name}: {actual:?} != {expected:?}"
        );
    }
}

fn anchors(min: Point, max: Point) -> [(&'static str, Point); 9] {
    let [x, y, z] = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
    [
        ("center", [x, y, z]),
        ("top_center", [x, max[1], z]),
        ("bottom_center", [x, min[1], z]),
        ("min_x", [min[0], y, z]),
        ("max_x", [max[0], y, z]),
        ("min_y", [x, min[1], z]),
        ("max_y", [x, max[1], z]),
        ("min_z", [x, y, min[2]]),
        ("max_z", [x, y, max[2]]),
    ]
}

#[test]
fn final_discrete_capsule_triangles_enclose_all_eight_expanded_corners() {
    let critical_z = (std::f64::consts::PI / 8.0).tan();
    let nearby = [2.0, -2.0, 4.0];
    for (center, half, margin, segments) in [
        (nearby, [1.0, 0.0, critical_z], 0.0, 8),
        (nearby, [1.0, 10.0, critical_z], 0.0, 8),
        (nearby, [2.0, 0.5, 0.0], 0.2, 8),
        (nearby, [0.003, 8.0, 0.004], 0.0, 9),
        (nearby, [0.6, 1.7, 1.3], 0.15, 64),
        ([100_000.0, 0.0, 100_000.0], [1.0, 0.5, critical_z], 0.0, 8),
        ([1e12, 0.0, 1e12], [1.0, 0.5, critical_z], 0.0, 8),
    ] {
        let min = std::array::from_fn(|axis| center[axis] - half[axis]);
        let max = std::array::from_fn(|axis| center[axis] + half[axis]);
        let mut scene = Scene::new();
        scene.space = SceneSpace::GLTF;
        placed_mesh(
            &mut scene,
            Primitive::new(TopologyKind::Points, vec![min, max].into()),
        );
        let mut resolver = MemoryAssetResolver::new();
        resolver.insert("source", scene);
        let recipe = RecipeBuilder::new()
            .define(
                "source",
                NodeDef::ExternalPart {
                    logical_ref: "source".into(),
                },
            )
            .collision_proxy(
                "capsule",
                "source",
                CollisionProxyKind::Capsule,
                margin,
                segments,
            )
            .root(InstanceNode::new("capsule"))
            .build()
            .unwrap();
        let model = compile_recipe(
            &recipe,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut resolver,
            CsgControl::default(),
        )
        .unwrap();
        let points = world_points(&model.scene);
        assert_eq!(points.len(), 1);
        check_closed_enclosure(
            &points[0],
            center,
            min.map(|v| v - margin),
            max.map(|v| v + margin),
            true,
        );
    }
}

fn check_closed_enclosure(points: &[Point], center: Point, min: Point, max: Point, strict: bool) {
    let corners: [Point; 8] = std::array::from_fn(|mask| {
        std::array::from_fn(|axis| {
            if mask & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })
    });
    let triangles = points.as_chunks::<3>();
    assert!(triangles.1.is_empty());
    assert!(!triangles.0.is_empty());
    let mut edges = BTreeMap::<_, (usize, i32)>::new();
    for &[a, b, c] in triangles.0 {
        let outward = cross(sub(b, a), sub(c, a));
        assert!(
            dot(outward, sub(a, center)) > 0.0,
            "inward or degenerate triangle {a:?} {b:?} {c:?}"
        );
        for point in corners {
            let side = dot(outward, sub(point, a));
            assert!(
                if strict { side < 0.0 } else { side <= 0.0 },
                "corner {point:?} escaped face {a:?} {b:?} {c:?}"
            );
        }
        for (start, end) in [(a, b), (b, c), (c, a)] {
            let [start, end] =
                [start, end].map(|p| p.map(|value| if value == 0.0 { 0 } else { value.to_bits() }));
            let entry = edges.entry([start.min(end), start.max(end)]).or_default();
            entry.0 += 1;
            entry.1 += if start < end { 1 } else { -1 };
        }
    }
    assert!(
        edges
            .values()
            .all(|&(count, direction)| (count, direction) == (2, 0))
    );
}

#[test]
fn box_proxy_is_exact_and_remains_a_polygon_modifier_input() {
    let value = json!({
        "schema_version":1,
        "defs":{
            "box":{"op":"box", "size":[2,4,6]},
            "fitted":{"op":"fit_bounds", "source":"box", "target_extent_m":3},
            "proxy":{"op":"collision_proxy", "source":"fitted", "margin_m":0.25},
            "tagged":{"op":"tag_faces", "source":"proxy", "selector":"all", "tag":"collider"}
        },
        "roots":[{"source":"tagged"}]
    });
    let model = compile(&value, &mut NoopAssetResolver).unwrap();
    let measured = world_points(&model.scene);
    let min = [-0.75, -0.25, -1.75];
    let max = [0.75, 2.25, 1.75];
    assert_eq!(bounds(&measured[0]), [min, max]);
    check_closed_enclosure(&measured[0], [0.0, 1.0, 0.0], min, max, false);
}

#[cfg(feature = "csg")]
#[test]
fn fit_and_proxy_accept_a_boolean_solid() {
    let value = json!({
        "schema_version":1,
        "defs":{
            "base":{"op":"box", "size":[2,2,2]},
            "shift":{"op":"transform", "source":"base", "transform":{"translate":[1,0,0]}},
            "solid":{"op":"boolean", "operation":"intersection", "left":"base", "right":"shift"},
            "fitted":{"op":"fit_bounds", "source":"solid", "target_extent_m":4},
            "proxy":{"op":"collision_proxy", "source":"solid", "margin_m":0.5}
        },
        "roots":[{"source":"fitted"}, {"source":"proxy"}]
    });
    let model = compile(&value, &mut NoopAssetResolver).unwrap();
    let measured = world_points(&model.scene);
    assert_eq!(bounds(&measured[0]), [[-1., 0., -2.], [1., 4., 2.]]);
    assert_eq!(bounds(&measured[1]), [[-0.5, -1.5, -1.5], [1.5; 3]]);
}

#[test]
fn fit_and_proxy_reject_invalid_selectors_and_bounds() {
    let mut value = json!({
        "schema_version":1,
        "defs":{
            "box":{"op":"box", "size":[2,2,2]},
            "group":{"op":"group", "children":[]},
            "external":{"op":"external_part", "logical_ref":"triangle"},
            "points":{"op":"external_part", "logical_ref":"point"},
            "overflow":{"op":"external_part", "logical_ref":"overflow"}
        },
        "roots":[{"source":"probe"}]
    });
    let mut resolver = external_triangle();
    let mut point = Scene::new();
    placed_mesh(
        &mut point,
        Primitive::new(TopologyKind::Points, vec![[1.0_f64; 3]].into()),
    );
    resolver.insert("point", point);
    let mut overflow = Scene::new();
    overflow.space.unit_scale_to_meters = Some(f64::MAX);
    placed_mesh(
        &mut overflow,
        Primitive::new(TopologyKind::Points, vec![[-2.0_f64; 3], [2.0; 3]].into()),
    );
    resolver.insert("overflow", overflow);
    for (op, needle) in [
        (json!({"op":"fit_bounds", "source":"box"}), "exactly one"),
        (
            json!({"op":"fit_bounds", "source":"box", "target_extent_m":1, "fit_box_m":[1,1,1]}),
            "exactly one",
        ),
        (
            json!({"op":"fit_bounds", "source":"box", "fit_box_m":[1,0,1]}),
            "finite and positive",
        ),
        (
            json!({"op":"fit_bounds", "source":"group", "target_extent_m":1}),
            "nonempty",
        ),
        (
            json!({"op":"fit_bounds", "source":"points", "target_extent_m":1}),
            "nonzero extent",
        ),
        (
            json!({"op":"fit_bounds", "source":"overflow", "target_extent_m":1}),
            "non-finite position",
        ),
        (
            json!({"op":"collision_proxy", "source":"box", "margin_m":-1}),
            "nonnegative",
        ),
        (
            json!({"op":"collision_proxy", "source":"box", "margin_m":f64::MAX}),
            "finite extents",
        ),
        (
            json!({"op":"collision_proxy", "source":"box", "segments":7}),
            "8..=64",
        ),
        (
            json!({"op":"collision_proxy", "source":"external"}),
            "finite and positive",
        ),
        (
            json!({"op":"collision_proxy", "source":"points", "margin_m":1}),
            "nonzero extent",
        ),
    ] {
        value["defs"]["probe"] = op;
        let error = compile(&value, &mut resolver).unwrap_err();
        assert!(error.message.contains(needle), "{value}: {error}");
    }
}

#[test]
fn a_single_referenced_point_can_still_be_grounded_and_used_as_an_anchor() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    placed_mesh(
        &mut scene,
        Primitive::new(TopologyKind::Points, vec![[2.0_f64, 3.0, 4.0]].into()),
    );
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("point", scene);
    let value = json!({
        "schema_version":1,
        "defs":{
            "point":{"op":"external_part", "logical_ref":"point"},
            "box":{"op":"box", "size":[1,1,1]},
            "attached":{"op":"attach_socket", "target":"point", "child":"box",
                        "target_socket":{"anchor":"center"}, "child_socket":{"anchor":"center"}},
            "stacked":{"op":"place_on_top", "target":"point", "child":"box", "gap":0.125}
        },
        "roots":[{"source":"point", "ground":true}, {"source":"attached"}, {"source":"stacked"}]
    });
    let model = compile(&value, &mut resolver).unwrap();
    let measured = world_points(&model.scene);
    assert_eq!(measured[0], [[2.0, 0.0, 4.0]]);
    assert_eq!(bounds(&measured[2]), [[1.5, 2.5, 3.5], [2.5, 3.5, 4.5]]);
    assert_eq!(bounds(&measured[4]), [[1.5, 3.125, 3.5], [2.5, 4.125, 4.5]]);
}

#[test]
fn capsule_respects_segment_and_cumulative_geometry_budgets() {
    let recipe = RecipeBuilder::new()
        .box_part("box", [1.0; 3])
        .collision_proxy("proxy", "box", CollisionProxyKind::Capsule, 0.0, 8)
        .root(InstanceNode::new("proxy"))
        .build()
        .unwrap();
    for budget in [
        ModelBudget {
            max_segments: 7,
            ..ModelBudget::default()
        },
        ModelBudget {
            max_vertices: 20,
            ..ModelBudget::default()
        },
    ] {
        let error = compile_recipe(
            &recipe,
            &budget,
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
        assert_eq!(error.node.as_deref(), Some("proxy"));
    }
}

#[test]
fn fit_scales_existing_mating_plane_footprint_and_gap_but_keeps_new_gap_in_meters() {
    for named in [false, true] {
        let mut value = json!({
            "schema_version":1,
            "defs":{
                "support":{"op":"box", "size":[4,1,3]},
                "block":{"op":"box", "size":[2,1,1]},
                "pair":{"op":"place_on_top", "target":"support", "child":"block", "gap":0.125},
                "one":{"op":"fit_bounds", "source":"pair", "target_extent_m":8},
                "two":{"op":"fit_bounds", "source":"one", "target_extent_m":16},
                "fresh":{"op":"place_on_top", "target":"two", "child":"block", "gap":0.125}
            },
            "roots":[{"source":"fresh"}]
        });
        if named {
            value["defs"]["pair"]["target_name"] = json!("support");
            value["defs"]["pair"]["child_name"] = json!("block");
        }
        let model = compile(&value, &mut NoopAssetResolver).unwrap();
        assert!(model.diagnostics.is_empty());
        assert_eq!(model.mating_relations.len(), 2);
        let [existing, fresh] = model.mating_relations.as_slice() else {
            panic!("expected two mating declarations");
        };
        assert_eq!(existing.expected_gap_meters, 0.5);
        assert_eq!(fresh.expected_gap_meters, 0.125);

        let scene = &model.scene;
        let worlds = scene.compute_world_transforms();
        let footprint_point = |u: f64, v: f64| {
            use baozi_model::math::{add, mul_scalar};
            let local = add(
                existing.plane_point_local,
                add(
                    mul_scalar(existing.u_axis_local, u),
                    mul_scalar(existing.v_axis_local, v),
                ),
            );
            worlds[existing.reference_node].transform_point3_f64(local)
        };
        check(footprint_point(0.0, 0.0), [0.0, 4.0, 0.0]);
        let [min_u, min_v] = existing.footprint_min_uv;
        let [max_u, max_v] = existing.footprint_max_uv;
        let corners = [
            footprint_point(min_u, min_v),
            footprint_point(min_u, max_v),
            footprint_point(max_u, min_v),
            footprint_point(max_u, max_v),
        ];
        let [min, max] = bounds(&corners);
        check(min, [-4.0, 4.0, -2.0]);
        check(max, [4.0, 4.0, 2.0]);
        let measured = world_points(scene);
        let support_max = bounds(&measured[0])[1][1];
        let [block_min, block_max] = bounds(&measured[1]);
        let fresh_min = bounds(&measured[2])[0][1];
        assert_eq!(block_min[1] - support_max, existing.expected_gap_meters);
        assert_eq!(fresh_min - block_max[1], fresh.expected_gap_meters);
    }
}

#[test]
fn fitted_mating_without_a_reliable_footprint_is_omitted_and_reported() {
    let value = json!({
        "schema_version":1,
        "defs":{
            "sphere":{"op":"sphere", "radius":1, "segments_u":8, "segments_v":8},
            "block":{"op":"box", "size":[1,1,1]},
            "pair":{"op":"place_on_top", "target":"sphere", "child":"block", "gap":0.125},
            "fitted":{"op":"fit_bounds", "source":"pair", "target_extent_m":8}
        },
        "roots":[{"source":"fitted"}]
    });
    let model = compile(&value, &mut NoopAssetResolver).unwrap();
    assert!(model.mating_relations.is_empty());
    assert_eq!(model.diagnostics.len(), 1);
    let diagnostic = &model.diagnostics[0];
    assert_eq!(diagnostic.code, "fit_bounds.mating_invalid");
    assert_eq!(
        diagnostic.severity,
        baozi_model::DiagnosticSeverity::Warning
    );
    assert!(diagnostic.message.contains("footprint"));
    assert_eq!(world_points(&model.scene).len(), 2);
}

#[test]
fn a_fitted_mating_patch_excludes_an_actual_intersection_on_disconnected_flanks() {
    let model = compile(&json!({
        "schema_version": 1,
        "defs": {
            "block": {"op":"box", "size":[2,2,2]},
            "base_group": {"op":"group", "children":[
                {"source":"block"}, {"source":"block", "transform":{"translate":[5,0,0]}}
            ]},
            "base": {"op":"define_sockets", "source":"base_group", "sockets":[
                {"name":"first", "origin":[0,1,0], "up":[0,1,0], "forward":[0,0,1]}
            ]},
            "child_group": {"op":"group", "children":[
                {"source":"block"}, {"source":"block", "transform":{"translate":[5,-0.5,0]}}
            ]},
            "child": {"op":"define_sockets", "source":"child_group", "sockets":[
                {"name":"first", "origin":[0,-1,0], "up":[0,1,0], "forward":[0,0,1]}
            ]},
            "assembled": {"op":"group", "children":[{"source":"base", "children":[
                {"source":"child", "attach":{"kind":"socket", "parent_socket":{"named":"first"}, "child_socket":{"named":"first"}, "gap":0.125}}
            ]}]},
            "fit": {"op":"fit_bounds", "source":"assembled", "target_extent_m":14, "center_xz":false, "ground_y":false}
        },
        "roots":[{"source":"fit"}]
    }), &mut NoopAssetResolver).unwrap();
    let [relation] = model.mating_relations.as_slice() else {
        panic!("expected one reliable patch");
    };
    assert_eq!(relation.expected_gap_meters, 0.25);
    let scene = &model.scene;
    let worlds = scene.compute_world_transforms();
    let [min_u, min_v] = relation.footprint_min_uv;
    let [max_u, max_v] = relation.footprint_max_uv;
    let patch = [
        (min_u, min_v),
        (min_u, max_v),
        (max_u, min_v),
        (max_u, max_v),
    ]
    .map(|(u, v)| {
        use baozi_model::math::{add, mul_scalar};
        let point = add(
            relation.plane_point_local,
            add(
                mul_scalar(relation.u_axis_local, u),
                mul_scalar(relation.v_axis_local, v),
            ),
        );
        worlds[relation.reference_node].transform_point3_f64(point)
    });
    assert_eq!(bounds(&patch), [[-2.0, 2.0, -2.0], [2.0, 2.0, 2.0]]);

    let measured = world_points(scene);
    let flanks = measured
        .iter()
        .map(|points| bounds(points))
        .filter(|box_bounds| box_bounds[0][0] >= 8.0)
        .collect::<Vec<_>>();
    let [first, second] = flanks.as_slice() else {
        panic!("expected two separate flanks");
    };
    let intersection_min: Point = std::array::from_fn(|axis| first[0][axis].max(second[0][axis]));
    let intersection_max: Point = std::array::from_fn(|axis| first[1][axis].min(second[1][axis]));
    assert!(
        (0..3).all(|axis| intersection_min[axis] < intersection_max[axis]),
        "flank boxes must actually intersect"
    );
    assert!(
        intersection_min[0] > bounds(&patch)[1][0],
        "the scaled mating footprint must not claim this intersection"
    );
}

#[test]
fn fitting_an_external_scene_preserves_skin_and_animation_local_frames() {
    use baozi_core::{
        AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
        InfluenceRows, Mat4, Skin,
    };

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[2.0_f64, 1.0, 0.0], [4.0, 1.0, 0.0], [2.0, 3.0, 0.0]].into(),
    );
    let weights = InfluenceRows::new(vec![0, 1, 2, 3], vec![0; 3], vec![1.0; 3]);
    primitive.influences = Some(weights.clone());
    let (node, _) = placed_mesh(&mut scene, primitive);
    let joint = scene.add_child_node(node, Node::new()).unwrap();
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let instance = scene[node].mesh_instances[0];
    scene[instance].skin = Some(skin);
    let animation_values = AnimationValues::Vec3(vec![[0.0; 3], [0.5, 0.0, 0.0]]);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(joint),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            animation_values.clone(),
        )],
    ));
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("rigged", scene);
    let value = json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"rigged"},
            "fitted": {"op":"fit_bounds", "source":"raw", "target_extent_m":4.0}
        },
        "roots": [{"source":"fitted"}]
    });
    let model = compile(&value, &mut resolver).unwrap();
    let scene = &model.scene;
    assert_eq!(
        bounds(&world_points(scene)[0]),
        [[-2.0, 0.0, 0.0], [2.0, 4.0, 0.0]]
    );
    let instance = &scene.mesh_instances[0];
    let skin = &scene[instance.skin.unwrap()];
    let channel = &scene.animations[0].channels[0];
    assert_eq!(
        channel.target,
        AnimationTarget::NodeTranslation(skin.joints[0])
    );
    assert_eq!(channel.values, animation_values);
    assert_eq!(skin.inverse_bind_matrices, [Mat4::IDENTITY]);
    assert_eq!(
        scene[instance.mesh].primitives[0].influences.as_ref(),
        Some(&weights)
    );
    let worlds = scene.compute_world_transforms();
    let mut palette = Vec::new();
    let mesh_inverse = worlds[instance.node].inverse().unwrap();
    skin.compute_palette(&worlds, Some(mesh_inverse), &mut palette)
        .unwrap();
    assert_eq!(palette, [Mat4::IDENTITY]);
}

#[test]
fn external_bounds_use_instance_morphs_and_the_skinned_rest_pose() {
    use baozi_core::{
        InfluenceRows, Mat4, MorphDelta, MorphMode, MorphTargetDeltas, MorphTargetInfo, Skin,
    };
    use baozi_model::{ModelLedger, external::external_scene_bounds};

    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 1.0, 0.0],
            [2.0, 1.0, 0.0],
            [0.0, 3.0, 2.0],
            [900.0; 3],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.morph_deltas = vec![
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
            [0.0; 3],
            [4.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [100.0; 3],
        ]))),
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
            indices: vec![2],
            values: vec![[0.0, 7.0, 4.0]],
        })),
    ];
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4],
        vec![0; 4],
        vec![1.0; 4],
    ));
    let (first, mesh) = placed_mesh(&mut scene, primitive);
    scene[mesh].morph_targets = vec![
        MorphTargetInfo::default(),
        MorphTargetInfo::default().with_mode(MorphMode::Absolute),
    ];
    scene[mesh].default_morph_weights = vec![0.5, 0.0];
    let translation = |translation: [f32; 3]| AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: [1.0; 3].into(),
    };
    let mut joint_parent = Node::new();
    joint_parent.transform = translation([10.0, 2.0, 1.0]);
    joint_parent.visible = false;
    let joint_parent = scene.add_root_node(joint_parent);
    let mut joint = Node::new();
    joint.transform = translation([0.0, 1.0, 0.0]);
    let joint = scene.add_child_node(joint_parent, joint).unwrap();
    let skin = scene.add_skin(Skin::new(
        vec![joint],
        vec![translation([-1.0, 0.0, 0.0]).to_matrix()],
    ));
    let instance = scene[first].mesh_instances[0];
    scene[instance].skin = Some(skin);
    let mut second = Node::new();
    second.transform = translation([5.0, 0.0, 0.0]);
    let second = scene.add_root_node(second);
    let second = scene.add_mesh_instance(second, mesh).unwrap();
    scene[second].skin = Some(skin);
    scene[second].morph_weights = Some(vec![1.0, 0.5]);
    scene[second].instance_transforms = Some(vec![translation([8.0, 0.0, 0.0])]);

    let rest = external_scene_bounds(
        &scene,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap()
    .unwrap();
    assert_eq!([rest.min, rest.max], [[9.0, 4.0, 1.0], [23.0, 10.0, 4.0]]);

    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("rigged", scene);
    let model = compile(&json!({
        "schema_version": 1,
        "defs": {
            "raw": {"op":"external_part", "logical_ref":"rigged"},
            "fitted": {"op":"fit_bounds", "source":"raw", "target_extent_m":28.0},
            "block": {"op":"box", "size":[2,2,2]},
            "attached": {"op":"attach_socket", "target":"raw", "target_socket":{"anchor":"top_center"},
                         "child":"block", "child_socket":{"anchor":"center"}},
            "proxy": {"op":"collision_proxy", "source":"raw", "margin_m":0.5}
        },
        "roots":[{"source":"fitted"}, {"source":"attached"}, {"source":"proxy"}]
    }), &mut resolver).unwrap();

    let scene = &model.scene;
    let worlds = scene.compute_world_transforms();
    let mut palette = Vec::new();
    let mut fitted = Vec::new();
    for (instance, morphed) in scene.mesh_instances.iter().zip([
        [[0.0, 1.0, 0.0], [4.0, 1.0, 0.0], [0.0, 4.0, 2.0]],
        [[0.0, 1.0, 0.0], [6.0, 1.0, 0.0], [0.0, 7.0, 3.0]],
    ]) {
        let frame = if let Some(locals) = &instance.instance_transforms {
            let node_world = worlds[instance.node];
            node_world * locals[0].to_matrix() * node_world.inverse().unwrap()
        } else {
            Mat4::IDENTITY
        };
        scene[instance.skin.unwrap()]
            .compute_palette(&worlds, None, &mut palette)
            .unwrap();
        fitted.extend(morphed.map(|point| (frame * palette[0]).transform_point3_f64(point)));
    }
    assert_eq!(bounds(&fitted), [[-14.0, 0.0, -3.0], [14.0, 12.0, 3.0]]);
    let measured = world_points(scene);
    assert_eq!(bounds(&measured[4]), [[15.0, 9.0, 1.5], [17.0, 11.0, 3.5]]);
    assert_eq!(bounds(&measured[5]), [[8.5, 3.5, 0.5], [23.5, 10.5, 4.5]]);
}
