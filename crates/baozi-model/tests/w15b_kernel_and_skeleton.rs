//! Regressions through the recipe compiler for organic and mechanical geometry.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    AnimationTarget, AnimationValues, AuthoredTransform, GeometryRoleFlags, NodeId, Primitive,
    Quat, Scene,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::profile::Profile2D;
use baozi_model::{CompileOptions, CompiledModel, ModelError, ModelLedger, Recipe, compile_recipe};
use serde_json::{Value, json};

#[path = "w15b_kernel_and_skeleton/fixtures.rs"]
mod fixtures;
use fixtures::{decal, hair_rig, perforated_plate};

fn build(recipe: &Recipe) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &Default::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn build_json(value: &Value) -> Result<CompiledModel, ModelError> {
    build(&Recipe::from_json_bounded(
        &serde_json::to_vec(value).unwrap(),
        &Default::default(),
    )?)
}

fn named(scene: &Scene, name: &str) -> NodeId {
    NodeId::try_from(
        scene
            .nodes
            .iter()
            .position(|node| node.name.as_deref() == Some(name))
            .unwrap(),
    )
    .unwrap()
}

fn bounds(scene: &Scene, node: NodeId) -> [[f64; 3]; 2] {
    let frames = scene.compute_world_transforms_f64();
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        pending.extend(&scene[node].children);
        let frame = frames[node.index()];
        for &instance in &scene[node].mesh_instances {
            for primitive in &scene[scene[instance].mesh].primitives {
                for i in 0..primitive.positions.len() {
                    let p = primitive.positions.get_f64(i);
                    for axis in 0..3 {
                        let v = frame[3][axis] + (0..3).map(|j| frame[j][axis] * p[j]).sum::<f64>();
                        bounds[0][axis] = bounds[0][axis].min(v);
                        bounds[1][axis] = bounds[1][axis].max(v);
                    }
                }
            }
        }
    }
    bounds
}

#[test]
fn z_up_loft_resamples_a_32_gon_to_16_and_uses_authored_world_frames() {
    let source = r#"bzi 1
option up_axis = +Z
body = loft { sections: [
    { profile: circle(8mm, 32) },
    { profile: circle(6mm, 32), transform: { translate: [2mm, 0mm, 20mm] } }
], resample_segments: 16 }
root { source: body, name: lofted }
"#;
    let parsed = baozi_model::recipe::text::parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let scene = build(parsed.recipe()).unwrap().scene;
    let [[x_min, y_min, z_min], [x_max, y_max, z_max]] = bounds(&scene, named(&scene, "lofted"));
    for (actual, expected) in [
        (x_min, -0.008),
        (x_max, 0.008),
        (y_min, -0.008),
        (y_max, 0.008),
        (z_min, 0.0),
        (z_max, 0.020),
    ] {
        assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
    }
    assert_eq!(
        scene.meshes[0]
            .primitives
            .iter()
            .map(Primitive::face_count)
            .sum::<usize>(),
        60
    );
}

#[test]
fn tapered_catmull_rom_sweep_snaps_nearby_knots_and_subdivides_the_tip() {
    // Equally spaced collinear controls put the span boundaries at quarter lengths.
    // The second path exercises the miter branch on a curved, tapered strand.
    let profile = Profile2D::circle(0.0018, 12).unwrap();
    for (span_segments, excursion) in [(4, 0.0), (4, 0.002), (16, 0.002)] {
        let model = build_json(&json!({
            "schema_version": 1,
            "defs": {
                "strand": {"op": "sweep", "profile": profile,
                    "path": {"kind": "catmull_rom", "segments_per_span": span_segments,
                        "control_points": [[0,0,0],[excursion,0,0.01],[0,0,0.02],[-excursion,0,0.03],[0,0,0.04]]},
                    "profile_scale_curve": [[0,1],[0.250000001,0.9],[0.499999999,0.68],[0.750000001,0.42],[1,0.018]]},
                "smooth": {"op": "subdivide", "source": "strand", "levels": 1, "scheme": "catmull_clark"}
            },
            "roots": [{"source":"smooth", "name":"strand"}]
        })).unwrap();
        let mut ledger = ModelLedger::new(&Default::default());
        let mesh = baozi_model::external::extract_closed_solid_from_scene(
            &model.scene,
            None,
            None,
            &mut ledger,
        )
        .unwrap();
        assert!(
            mesh.validate_surface_mesh(&mut ledger, None)
                .unwrap()
                .signed_volume
                > 0.0
        );
        assert!(bounds(&model.scene, named(&model.scene, "strand"))[1][2] > 0.038);
    }
}

fn assert_manifold_card(card: &Primitive, narrow: bool) {
    let key = |i| {
        card.positions.get_f64(i).map(|v| {
            let v = if narrow { f64::from(v as f32) } else { v };
            if v == 0.0 { 0 } else { v.to_bits() }
        })
    };
    let mut links = BTreeMap::<_, BTreeMap<_, Vec<_>>>::new();
    for face in 0..card.face_count() {
        let triangle = card
            .triangle_corners(face)
            .unwrap()
            .map(|i| key(card.try_vertex_index(i).unwrap()));
        for side in 0..3 {
            let [vertex, a, b] = std::array::from_fn(|i| triangle[(side + i) % 3]);
            assert!(vertex != a && a != b && b != vertex);
            let link = links.entry(vertex).or_default();
            link.entry(a).or_default().push(b);
            link.entry(b).or_default().push(a);
        }
    }
    for link in links.values() {
        assert!(link.values().all(|edges| (1..=2).contains(&edges.len())));
        let mut visited = BTreeSet::new();
        let mut pending = vec![*link.keys().next().unwrap()];
        while let Some(vertex) = pending.pop() {
            if visited.insert(vertex) {
                pending.extend(&link[&vertex]);
            }
        }
        assert_eq!(visited.len(), link.len(), "disconnected welded vertex fan");
    }
}

#[test]
fn clipped_card_over_fifteen_holes_has_no_pinched_vertices() {
    let model = build_json(&json!({"schema_version":1, "up_axis":"pos_z", "defs":{
        "plate":perforated_plate(), "label":decal("plate", "mesh_card")
    }, "roots":[{"source":"label"}]}))
    .unwrap();
    let scene = &model.scene;
    let card = scene
        .mesh_instances
        .iter()
        .find(|instance| instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY)
        .unwrap();
    let primitive = &scene[card.mesh].primitives[0];
    assert!(primitive.face_count() > 45);
    assert_manifold_card(primitive, false);
    assert_manifold_card(primitive, true);
}

#[test]
fn touching_three_material_parts_decompose_into_separate_contact_hulls() {
    let model = build_json(&json!({"schema_version":1, "materials":{
        "aluminum":{"static_friction":0.4}, "tpu":{"static_friction":0.8}, "copper":{"static_friction":0.5}
    }, "defs":{
        "block":{"op":"box", "size":[0.02,0.01,0.01]},
        "parts":{"op":"group", "children":[
            {"source":"block", "material":"aluminum"},
            {"source":"block", "material":"tpu", "transform":{"translate":[0.02,0,0]}},
            {"source":"block", "material":"copper", "transform":{"translate":[0.04,0,0]}}
        ]},
        "proxy":{"op":"collision_proxy", "source":"parts", "kind":{"convex_decomposition":{
            "max_hulls":3, "max_concavity":0.01, "resolution":8}}}
    }, "roots":[{"source":"parts", "name":"link", "collision":"proxy"}]})).unwrap();
    let mut names = Vec::new();
    for instance in &model.scene.mesh_instances {
        if instance.collision_role == GeometryRoleFlags::COLLIDER_ONLY {
            let mesh = &model.scene[instance.mesh];
            assert_eq!(mesh.primitives.len(), 1);
            let primitive = &mesh.primitives[0];
            assert_eq!(primitive.face_count(), 12);
            assert_manifold_card(primitive, false);
            names.push(
                model.scene[primitive.material.unwrap()]
                    .name
                    .as_deref()
                    .unwrap(),
            );
        }
    }
    names.sort_unstable();
    assert_eq!(names, ["aluminum", "copper", "tpu"]);
}

#[test]
#[cfg(feature = "csg")]
fn variadic_union_only_reports_islands_in_its_result() {
    let source = r#"bzi 1
left_island = box(20mm, 20mm, 20mm) | translate([-20mm, 0mm, 0mm])
right_island = box(20mm, 20mm, 20mm) | translate([20mm, 0mm, 0mm])
bridge = box(25mm, 8mm, 8mm)
joined = union(left_island, right_island, bridge)
root { source: joined }
"#;
    let compile = |text: &str| {
        let parsed = baozi_model::recipe::text::parse_recipe_bzi(
            text,
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        build(parsed.recipe()).unwrap()
    };
    let islands = |model: &CompiledModel| {
        model
            .diagnostics
            .iter()
            .filter(|d| d.code == "geometry.disconnected_solid_islands")
            .count()
    };
    assert_eq!(islands(&compile(source)), 0);
    assert_eq!(
        islands(&compile(&source.replace(
            "bridge = box(25mm, 8mm, 8mm)",
            "bridge = box(10mm, 8mm, 8mm)"
        ))),
        1
    );
}

#[test]
#[cfg(feature = "csg")]
fn nested_booleans_report_islands_only_in_placed_results() {
    let defs = r#"bzi 1
left_arm = box(20mm, 20mm, 20mm) | translate([-20mm, 0mm, 0mm])
right_arm = box(20mm, 20mm, 20mm) | translate([20mm, 0mm, 0mm])
bridge = box(25mm, 8mm, 8mm)
"#;
    let compile = |operations: &str| {
        let parsed = baozi_model::recipe::text::parse_recipe_bzi(
            &format!("{defs}{operations}"),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        build(parsed.recipe()).unwrap()
    };
    let nested = compile("node { source: union(union(left_arm, right_arm), bridge) }");
    assert!(nested.diagnostics.is_empty(), "{:?}", nested.diagnostics);
    let grouped = compile(
        r#"arm = group { children: [{ source: left_arm }] }
node { source: intersect(arm, union(left_arm, right_arm)) }"#,
    );
    assert!(grouped.diagnostics.is_empty(), "{:?}", grouped.diagnostics);
    for operand in [
        "union(left_arm, right_arm)",
        "difference(box(60mm, 20mm, 20mm), box(20mm, 22mm, 22mm))",
        "intersect(union(left_arm, right_arm), box(70mm, 24mm, 24mm))",
    ] {
        let ops = format!("arms = {operand}\nnode {{ source: union(arms, bridge) }}\n");
        for (extra, expected) in [("", Vec::new()), ("node { source: arms }", vec!["arms"])] {
            let model = compile(&format!("{ops}{extra}"));
            let islands: Vec<_> = model
                .diagnostics
                .iter()
                .filter(|d| d.code == "geometry.disconnected_solid_islands")
                .map(|d| d.node.as_deref().unwrap())
                .collect();
            assert_eq!(islands, expected, "{operand}: {:?}", model.diagnostics);
        }
    }
}

#[test]
#[cfg(feature = "csg")]
fn disconnected_union_warns_only_when_it_has_a_non_cutter_use() {
    let defs = r#"bzi 1
plate = box(40mm, 30mm, 4mm)
hole1 = box(4mm, 4mm, 6mm) | translate([-8mm, 0, 0])
hole2 = box(4mm, 4mm, 6mm) | translate([8mm, 0, 0])
holes = union([hole1, hole2])
shifted = holes | translate([0, 2mm, 0])
"#;
    for (cutter, extra_root, expected) in [
        ("union([hole1, hole2])", "", 0),
        ("shifted", "", 0),
        ("holes", "node { source: holes }", 1),
        ("shifted", "node { source: shifted }", 1),
    ] {
        let parsed = baozi_model::recipe::text::parse_recipe_bzi(
            &format!(
                "{defs}part = plate | difference({cutter})\nnode {{ source: part }}\n{extra_root}\n"
            ),
            &Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        let model = build(parsed.recipe()).unwrap();
        let warnings: Vec<_> = model
            .diagnostics
            .iter()
            .filter(|d| d.code == "geometry.disconnected_solid_islands")
            .collect();
        assert_eq!(warnings.len(), expected, "{warnings:?}");
        if let Some(warning) = warnings.first() {
            assert_eq!(warning.node.as_deref(), Some("holes"));
        }
    }
}

#[test]
#[cfg(feature = "csg")]
fn an_unpainted_cutter_inherits_the_stock_material_and_mass() {
    let model = build_json(&json!({"schema_version":1, "materials":{"metal":{"density_kg_m3":1000}}, "defs":{
        "stock":{"op":"box", "size":[0.02,0.02,0.02]},
        "painted":{"op":"paint_material", "source":"stock", "selector":"all", "material":"metal"},
        "bit":{"op":"cylinder", "radius_bottom":0.004, "radius_top":0.004, "height":0.03, "segments":24},
        "bored":{"op":"boolean", "operation":"difference", "left":"painted", "right":"bit"}
    }, "roots":[{"source":"bored", "name":"stock_link", "rigid_body":{"kind":"dynamic"}}]})).unwrap();
    let scene = &model.scene;
    let link = named(scene, "stock_link");
    let mass = scene[link].rigid_body.unwrap().mass_kg;
    let hole = 12.0 * 0.004_f64.powi(2) * (std::f64::consts::TAU / 24.0).sin() * 0.02;
    assert!(
        (mass - 1000.0 * (0.02_f64.powi(3) - hole)).abs() < 1e-8,
        "{mass}"
    );
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        assert_eq!(
            scene[primitive.material.unwrap()].name.as_deref(),
            Some("metal")
        );
    }
}

#[test]
fn decals_on_groups_only_report_a_miss_if_every_child_misses() {
    for mode in ["atlas", "mesh_card"] {
        let mut label = decal("assembly", mode);
        label["projection"]["origin"][1] = json!(0.0);
        label["projection"]["origin"][2] = json!(0.002);
        let mut recipe = json!({"schema_version":1, "up_axis":"pos_z",
            "materials":{"blue":{"base_color":[0.1,0.2,0.7,1]}}, "defs":{
            "block":{"op":"box", "size":[0.02,0.02,0.004]},
            "remote":{"op":"group", "children":[{"source":"block", "name":"miss"}]},
            "assembly":{"op":"group", "children":[
                {"source":"block", "name":"hit", "material":"blue", "children":[
                    {"source":"remote", "transform":{"translate":[0.2,0,0]}}
                ]}
            ]}, "label":label
        }, "roots":[{"source":"label"}]});
        let result = build_json(&recipe).unwrap();
        let scene = &result.scene;
        assert!(!scene.images.is_empty());
        let materials = |name| {
            scene[named(scene, name)]
                .mesh_instances
                .iter()
                .flat_map(|&instance| {
                    scene[scene[instance].mesh]
                        .primitives
                        .iter()
                        .filter_map(|draw| draw.material)
                })
        };
        assert!(materials("hit").any(|id| !scene[id].bindings.is_empty()));
        let miss: Vec<_> = materials("miss")
            .map(|id| scene[id].name.as_deref())
            .collect();
        assert_eq!(miss, [Some("blue")]);
        assert!(
            result
                .diagnostics
                .iter()
                .all(|d| d.code != "model.decal_zero_hit")
        );
        recipe["defs"]["label"]["projection"]["origin"][1] = json!(0.2);
        let result = build_json(&recipe).unwrap();
        assert!(result.scene.images.is_empty());
        assert_eq!(
            result
                .diagnostics
                .iter()
                .filter(|d| d.code == "model.decal_zero_hit")
                .count(),
            1
        );
    }
}

#[test]
fn shared_hair_rig_keeps_six_offset_strands_in_bind_and_animated_space() {
    for group_binding in [true, false] {
        let mut scene = build_json(&hair_rig(group_binding)).unwrap().scene;
        assert_eq!(scene.skins.len(), 1);
        assert_eq!(scene.skins[0].joints.len(), 2);
        for name in ["anchor", "bend"] {
            assert_eq!(
                scene
                    .nodes
                    .iter()
                    .filter(|node| node.name.as_deref() == Some(name))
                    .count(),
                1
            );
        }
        assert_eq!(scene.animations[0].channels.len(), 1);
        let channel = &scene.animations[0].channels[0];
        let AnimationTarget::NodeRotation(bend) = channel.target else {
            panic!("expected rotation")
        };
        let AnimationValues::Quat(keys) = &channel.values else {
            panic!("expected quaternion keys")
        };
        let mut rest = Vec::new();
        scene.skins[0]
            .compute_palette(&scene.compute_world_transforms(), None, &mut rest)
            .unwrap();
        let AuthoredTransform::Trs {
            translation, scale, ..
        } = scene[bend].transform
        else {
            panic!("expected joint TRS")
        };
        scene[bend].transform = AuthoredTransform::Trs {
            translation,
            rotation: Quat::from_array(keys[1]),
            scale,
        };
        let mut pose = Vec::new();
        scene.skins[0]
            .compute_palette(&scene.compute_world_transforms(), None, &mut pose)
            .unwrap();
        let pivot_x = 0.25;
        let mut centers = Vec::new();
        for instance in &scene.mesh_instances {
            assert_eq!(instance.skin.unwrap().0, 0);
            let mut xs = [f64::INFINITY, f64::NEG_INFINITY];
            for primitive in &scene[instance.mesh].primitives {
                for i in 0..primitive.positions.len() {
                    let point = primitive.positions.get_f64(i);
                    let (joints, weights) = primitive.influences.as_ref().unwrap().row(i).unwrap();
                    assert_eq!(weights, [1.0]);
                    let joint = joints[0] as usize;
                    let before = rest[joint].transform_point3_f64(point);
                    let after = pose[joint].transform_point3_f64(point);
                    xs = [xs[0].min(before[0]), xs[1].max(before[0])];
                    let expected = [
                        pivot_x - (before[1] - 0.2),
                        0.2 + (before[0] - pivot_x),
                        before[2],
                    ];
                    for (actual, expected) in after.into_iter().zip(expected) {
                        assert!(
                            (actual - expected).abs() < 2e-7,
                            "{after:?} != {expected:?}"
                        );
                    }
                }
            }
            centers.push(xs[0].midpoint(xs[1]));
        }
        centers.sort_by(f64::total_cmp);
        assert_eq!(centers.len(), 6);
        for (actual, expected) in centers
            .into_iter()
            .zip([0.225, 0.235, 0.245, 0.255, 0.265, 0.275])
        {
            assert!((actual - expected).abs() < 2e-7, "{actual} != {expected}");
        }
    }
}

#[test]
fn stacking_translates_along_up_or_centers_with_an_explicit_choice() {
    for (up_axis, up) in [("pos_y", 1), ("pos_z", 2)] {
        let mut recipe = json!({"schema_version":1, "up_axis":up_axis, "defs":{
            "base":{"op":"box", "size":[0.06,0.04,0.04]},
            "small":{"op":"box", "size":[0.01,0.01,0.01]},
            "offset":{"op":"transform", "source":"small", "transform":{"translate":[0.008,0,0]}},
            "stacked":{"op":"place_on_top", "target":"base", "child":"offset", "gap":0.003,
                "target_name":"support", "child_name":"stack_child"}
        }, "roots":[{"source":"stacked"}]});
        for center in [None, Some(false), Some(true)] {
            recipe["defs"]["stacked"]["center_xy"] = json!(center);
            let model = build_json(&recipe).unwrap();
            let [min, max] = bounds(&model.scene, named(&model.scene, "stack_child"));
            assert!(
                (min[up] - 0.023).abs() < 1e-8,
                "{up_axis} {center:?}: {min:?} {max:?}"
            );
            assert!(
                (min[0].midpoint(max[0]) - if center == Some(false) { 0.008 } else { 0.0 }).abs()
                    < 1e-8
            );
            assert_eq!(
                model
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "geometry.place_on_top_centered_offset"),
                center.is_none()
            );
        }
    }
}

#[test]
fn bzi_text_checks_and_compiles_group_skinning_and_group_decals() {
    use baozi_model::recipe::text::{NullResolver, check_recipe_bzi, parse_recipe_bzi};
    let source = r#"bzi 1
material paint { base_color: [0.2, 0.4, 0.8, 1.0] }
skeleton hair {
    joints: [
        { name: root },
        { name: tip, parent: root, transform: { translate: [0, 0, 60mm] } }
    ]
}
strand = box(10mm, 10mm, 60mm) | transform(translate = [0, 0, 30mm])
twin = group { children: [
    { source: strand, translate: [-15mm, 0, 0] },
    { source: strand, translate: [15mm, 0, 0] }
] }
decaled = twin | project_decal(
    all,
    planar { origin: [0, -5mm, 30mm], u_axis: [1, 0, 0], v_axis: [0, 0, 1], width_m: 40mm, height_m: 40mm, max_depth_m: 4mm, front_facing_only: false },
    text { text: "OK" },
    64, 2,
    mode = mesh_card
)
node { name: hair_group, source: twin, material: paint, skin: { skeleton: hair, weights: { kind: bone_proximity, falloff: 2.0, max_influences: 2 } } }
node { name: decaled_group, source: decaled, translate: [80mm, 0, 0] }
"#;
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.passed(), "{report:?}");
    let parsed = parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let compiled = parsed
        .compile(
            source,
            &baozi_model::ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    assert_eq!(compiled.scene.skins.len(), 1);
    assert!(compiled.scene.meshes.len() >= 3);
}
