//! Geometry, provenance, and surface delivery contracts for the modeling kernel.

use baozi_model::ModelLedger;
use baozi_model::ops::{ShellDirection, make_bevel_edges, make_shell};
use baozi_model::primitives::make_box;
use baozi_model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};

fn tag(name: &str) -> FaceSelector {
    FaceSelector::Tag(name.into())
}

#[test]
fn shell_tags_only_the_cavity_and_rim() {
    let source = make_box([2.0; 3]).unwrap();
    let shell = make_shell(
        &source,
        0.25,
        ShellDirection::Inward,
        Some(&FaceSelector::Top),
        &SelectorAssertion::ExactCount(1),
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    let inner = tag("shell_inner").select(&shell).unwrap();
    let rim = tag("shell_rim").select(&shell).unwrap();
    assert_eq!(inner.len(), 5);
    assert_eq!(rim.len(), 4);
    for (i, face) in shell.faces.iter().enumerate() {
        let outer_vertices = face.corners.iter().filter(|corner| {
            let [x, y, z] = shell.positions[corner.vertex.0 as usize];
            x.abs() == 1.0 || y == -1.0 || z.abs() == 1.0
        });
        let id = baozi_model::mesh::FaceId(i as u32);
        match outer_vertices.count() {
            0 => assert!(inner.contains(&id) && !rim.contains(&id)),
            n if n == face.corners.len() => assert!(!inner.contains(&id) && !rim.contains(&id)),
            _ => assert!(rim.contains(&id) && !inner.contains(&id)),
        }
    }
}

#[test]
fn bevel_tags_strips_and_corner_patches() {
    let source = make_box([2.0; 3]).unwrap();
    let mesh = make_bevel_edges(
        &source,
        &EdgeSelector::All,
        0.1,
        3,
        &SelectorAssertion::ExactCount(12),
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    let generated = tag("bevel_face").select(&mesh).unwrap();
    let strips = tag("bevel").select(&mesh).unwrap();
    let patches = tag("bevel_corner").select(&mesh).unwrap();
    assert!(!strips.is_empty() && !patches.is_empty());
    assert_eq!(generated.len(), strips.len() + patches.len());
    assert!(
        strips
            .iter()
            .chain(&patches)
            .all(|id| generated.contains(id))
    );
    assert_eq!(mesh.faces.len() - generated.len(), source.faces.len());
}

use baozi_core::{AlphaMode, CollisionRole, ImageData, Scene, TextureRole};
use baozi_model::csg::CsgControl;
use baozi_model::external::{NoopAssetResolver, extract_closed_solid_from_scene};
use baozi_model::math::{Vec3D, add, dot, length, mul_scalar, normalize, sub};
use baozi_model::mesh::PolyMesh;
use baozi_model::profile::Profile2D;
use baozi_model::recipe::NodeDef;
use baozi_model::{
    CompiledModel, ModelBudget, ModelError, ModelErrorKind, Path3D, Recipe, RecipeBuilder,
    compile_recipe,
};
use serde_json::{Value, json};

#[path = "../../src/texture/png/test_decode.rs"]
mod png;

fn build(json: &Value) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(json).unwrap(), &budget)?;
    build_recipe(&recipe)
}

fn build_recipe(recipe: &Recipe) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &Default::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn closed(model: &CompiledModel) -> PolyMesh {
    let mut ledger = ModelLedger::new(&Default::default());
    let mesh = extract_closed_solid_from_scene(&model.scene, None, None, &mut ledger).unwrap();
    let summary = mesh.validate_surface_mesh(&mut ledger, None).unwrap();
    assert!(summary.signed_volume > 0.0);
    mesh
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected} (tolerance {tolerance})"
    );
}

#[test]
fn unpainted_in_boolean_selectors_preserves_painted_group_members() {
    let mut recipe = json!({
        "schema_version":1,
        "materials":{"glass":{"base_color":[0.05,0.5,1,1]},"matte_black":{"base_color":[0.02,0.02,0.02,1]}},
        "defs":{
            "part":{"op":"box","size":[1,1,1]},
            "lens":{"op":"paint_material","source":"part","selector":"all","material":"glass"},
            "group":{"op":"group","children":[{"source":"part","name":"frame"},{"source":"lens","name":"lens","transform":{"translate":[2,0,0]}}]},
            "painted":{"op":"paint_material","source":"group","selector":"unpainted","material":"matte_black","assertion":{"exact_count":6}}
        },
        "roots":[{"source":"painted"}]
    });
    for selector in [
        json!("unpainted"),
        json!({"and":[{"or":["unpainted",{"not":"all"}]},{"not":{"material":1}}]}),
    ] {
        recipe["defs"]["painted"]["selector"] = selector;
        let compiled = build(&recipe).unwrap();
        let scene = &compiled.scene;
        for (node, expected) in [("frame", "matte_black"), ("lens", "glass")] {
            let node = scene
                .nodes
                .iter()
                .find(|n| n.name.as_deref() == Some(node))
                .unwrap();
            let mesh = &scene[scene[node.mesh_instances[0]].mesh];
            assert_eq!(mesh.primitives.len(), 1);
            assert_eq!(
                scene[mesh.primitives[0].material.unwrap()].name.as_deref(),
                Some(expected)
            );
        }
    }
}

#[test]
fn origin_builder_replaces_provenance_recursively_in_groups() {
    let mut recipe = RecipeBuilder::new()
        .define("part", NodeDef::Box { size: [1.0; 3] })
        .as_origin("first", "part", "original")
        .define(
            "assembly",
            serde_json::from_value(json!({"op":"group","children":[
                {"source":"first","children":[{"source":"part","transform":{"translate":[2,0,0]}}]},
                {"source":"first","transform":{"translate":[0,2,0]}}
            ]}))
            .unwrap(),
        )
        .as_origin("relabeled", "assembly", "boss_fl")
        .build()
        .unwrap();
    for (name, from, count) in [
        ("check_new", "boss_fl", 18),
        ("check_replaced", "original", 0),
    ] {
        recipe.defs.insert(
            name.into(),
            serde_json::from_value(json!({"op":"tag_faces","source":"relabeled",
            "selector":{"from_part":from},"tag":"selected","assertion":{"exact_count":count}}))
            .unwrap(),
        );
        recipe.roots = vec![serde_json::from_value(json!({"source":name})).unwrap()];
        build_recipe(&recipe).unwrap();
    }
}

#[cfg(feature = "csg")]
#[test]
fn origin_labels_select_distinct_instances_and_seams() {
    let mut recipe = json!({
        "schema_version":1,
        "defs":{
            "plate":{"op":"box","size":[4,0.8,3]},
            "boss":{"op":"box","size":[0.6,0.8,0.6]},
            "left":{"op":"transform","source":"boss","transform":{"translate":[-0.9,0.5,0]}},
            "right":{"op":"transform","source":"boss","transform":{"translate":[0.9,0.5,0]}},
            "labeled_left":{"op":"as_origin","source":"left","origin":"boss_fl"},
            "labeled_right":{"op":"as_origin","source":"right","origin":"boss_fr"},
            "left_union":{"op":"boolean","operation":"union","left":"plate","right":"labeled_left"},
            "body":{"op":"boolean","operation":"union","left":"left_union","right":"labeled_right"},
            "fillet":{"op":"bevel_edges","source":"body","selector":{"and":[{"on_seam":{"a":"plate","b":"boss_fl"}},{"not":{"on_seam":{"a":"plate","b":"boss_fr"}}}]},"width":0.04,"assertion":{"exact_count":8}},
            "probe":{"op":"tag_faces","source":"fillet","selector":{"and":[{"from_part":"boss_fr"},{"not":{"from_part":"boss_fl"}}]},"tag":"right_only","assertion":"non_empty"},
            "reassigned":{"op":"as_origin","source":"body","origin":"complete"},
            "old_missing":{"op":"tag_faces","source":"reassigned","selector":{"or":[{"from_part":"boss_fl"},{"from_part":"boss_fr"},{"from_part":"plate"}]},"tag":"stale","assertion":{"exact_count":0}}
        },
        "roots":[{"source":"probe"}]
    });
    assert!(closed(&build(&recipe).unwrap()).signed_volume() > 9.6);
    recipe["roots"][0]["source"] = json!("old_missing");
    closed(&build(&recipe).unwrap());
}

fn extrusion(profile: &Profile2D) -> Value {
    json!({"schema_version":1,"defs":{"plate":{"op":"extrude","profile":profile,"height":0.01,
        "top_fillet_m":0.0012,"bottom_fillet_m":0.0008,"fillet_segments":4}},"roots":[{"source":"plate"}]})
}

#[test]
fn rounded_extrusions_keep_circular_steps_and_holed_caps_watertight() {
    let mut profile = Profile2D::rounded_rect(0.08, 0.05, 0.004, 5).unwrap();
    for holed in [false, true] {
        if holed {
            for dx in [-0.016, 0.018] {
                let mut hole = Profile2D::regular_polygon(0.004, 16).unwrap().outer;
                for p in &mut hole {
                    p[0] += dx;
                }
                hole.reverse();
                profile.holes.push(hole);
            }
        }
        let mut recipe = extrusion(&profile);
        recipe["defs"]["tagged"] = json!({"op":"tag_faces","source":"plate","tag":"fillet",
            "selector":{"and":[{"tag":"bevel_face"},{"not":{"or":[{"tag":"cap_top"},{"tag":"cap_bottom"}]}}]}, "assertion":"non_empty"});
        recipe["roots"][0]["source"] = json!("tagged");
        let mesh = closed(&build(&recipe).unwrap());
        for (sign, radius) in [(-1.0, 0.0008), (1.0, 0.0012)] {
            for k in 0..=4 {
                let angle = std::f64::consts::FRAC_PI_2 * f64::from(k) / 4.0;
                let y = sign * (0.005 - radius + radius * angle.sin());
                let inset = radius * (1.0 - angle.cos());
                let layer = || mesh.positions.iter().filter(|p| (p[1] - y).abs() < 1e-8);
                let right = layer().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
                near(right, 0.04 - inset, 1e-8);
                if holed {
                    let hole_rim = layer()
                        .filter(|p| (p[0] - 0.018).abs() < 0.007 && p[2].abs() < 0.007)
                        .map(|p| p[0] - 0.018)
                        .fold(f64::NEG_INFINITY, f64::max);
                    near(
                        hole_rim,
                        0.004 + inset / (std::f64::consts::PI / 16.0).cos(),
                        1e-8,
                    );
                }
            }
        }
    }
}

#[test]
fn fillet_validates_caps_and_rejects_a_collapsing_web() {
    let plate = Profile2D::rect(0.02, 0.02).unwrap();
    let mut recipe = extrusion(&plate);
    for (field, value, needle) in [
        ("top_chamfer", json!(0.001), "mutually exclusive"),
        (
            "bottom_fillet_m",
            json!(0.009),
            "less than the extrusion height",
        ),
        ("bottom_fillet_m", json!(-0.001), "positive"),
        ("fillet_segments", json!(33), "2..=32"),
    ] {
        recipe["defs"]["plate"][field] = value;
        let err = build(&recipe).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        assert!(err.message.contains(needle), "{err}");
        recipe = extrusion(&plate);
    }
    let mut plate = plate;
    let mut hole = Profile2D::rect(0.018, 0.01).unwrap().outer;
    hole.reverse();
    plate.holes.push(hole);
    let err = build(&extrusion(&plate)).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        err.message
            .contains("fillet radius collapses profile feature"),
        "{err}"
    );
}

#[test]
fn bzi_records_expose_new_fields_through_metadata() {
    use baozi_model::recipe::text::parse_recipe_bzi;

    let source = r#"bzi 1
body = extrude { profile: rect(30mm, 20mm), height: 8mm, top_fillet_m: 1mm }
labeled = as_origin { source: body, origin: "flange" }
checked = tag_faces { source: labeled, selector: { and: [unpainted, { from_part: "flange" }] }, tag: "verified", assertion: non_empty }
root { source: checked }
"#;
    let parsed = parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    let model = parsed
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    closed(&model);
}

#[test]
fn polyline_3d_has_exact_bend_stations_and_validates_shared_setbacks() {
    let mut recipe = json!({"schema_version":1,"defs":{"sweep":{"op":"sweep",
        "profile":Profile2D::rect(0.006,0.004).unwrap(),"path":{"kind":"polyline_3d",
            "points":[[0,0,0],[1,0,0],[1,1,0]],"bend_radius_m":0.25,"segments_per_bend":4,"up_hint":[0,0,1]}}},
        "roots":[{"source":"sweep"}]});
    let mesh = closed(&build(&recipe).unwrap());
    let mut centers = vec![[0.0; 3], [1.0, 1.0, 0.0]];
    for k in 0..=4 {
        let (sin, cos) = (std::f64::consts::FRAC_PI_2 * f64::from(k) / 4.0).sin_cos();
        centers.push([0.75 + 0.25 * sin, 0.25 * (1.0 - cos), 0.0]);
    }
    assert_eq!(mesh.positions.len(), 4 * centers.len());
    for center in centers {
        let nearby: Vec<_> = mesh
            .positions
            .iter()
            .copied()
            .filter(|&p| length(sub(p, center)) < 0.01)
            .collect();
        assert_eq!(nearby.len(), 4, "station {center:?}");
        let actual = mul_scalar(nearby.into_iter().fold([0.0; 3], add), 0.25);
        near(length(sub(actual, center)), 0.0, 2e-7);
    }
    recipe["defs"]["sweep"]["path"]["points"] = json!([[0, 0, 0], [1, 0, 0], [1, 1, 0], [2, 1, 0]]);
    recipe["defs"]["sweep"]["path"]["bend_radius_m"] = json!(0.5);
    closed(&build(&recipe).unwrap());
    recipe["defs"]["sweep"]["path"]["bend_radius_m"] = json!(0.51);
    let err = build(&recipe).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("segment 1"), "{err}");

    recipe["defs"]["sweep"]["path"] = json!({"kind":"polyline_3d", "closed":true,
        "points":[[0,0,0],[1,0,0],[1,1,0],[0,1,0]],"bend_radius_m":0.5,"up_hint":[0,0,1]});
    let mesh = closed(&build(&recipe).unwrap());
    assert_eq!(mesh.positions.len(), 4 * 4 * 8);
}

#[test]
fn closed_nonplanar_saddle_sweep_has_no_frame_jump_or_self_intersections() {
    let points: Vec<Vec3D> = (0..96)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / 96.0;
            [
                angle.cos(),
                0.25 * (2.0 * angle).sin() + 0.19 * (3.0 * angle + 0.37).cos(),
                0.7 * angle.sin(),
            ]
        })
        .collect();
    let path = Path3D::polyline(points, true).unwrap();
    let profile = Profile2D::rect(0.028, 0.012).unwrap();
    for twist_deg in [0.0, 360.0] {
        let path = Path3D {
            twist_deg,
            ..path.clone()
        };
        let mut ledger = ModelLedger::new(&Default::default());
        let mesh = baozi_model::primitives::make_sweep(
            &profile,
            &path,
            None,
            Default::default(),
            &mut ledger,
            None,
        )
        .unwrap();
        mesh.validate_surface_mesh(&mut ledger, None).unwrap();
        let axes: Vec<_> = mesh
            .positions
            .as_chunks::<4>()
            .0
            .iter()
            .map(|points| normalize(sub(points[1], points[0])).unwrap())
            .collect();
        assert_eq!(axes.len(), 96);
        for i in 0..axes.len() {
            assert!(
                dot(axes[i], axes[(i + 1) % axes.len()]) > 0.98,
                "frame jump at {i}"
            );
        }
    }
}

fn label_recipe() -> Value {
    json!({
        "schema_version":1,
        "defs":{
            "body":{"op":"box","size":[0.48,0.18,0.14]},
            "label":{"op":"project_decal","source":"body","mode":"mesh_card","resolution":512,
                "face_selector":{"facing":{"dir":[0,0,1],"angle_tol_deg":5}},
                "projection":{"kind":"planar","origin":[0,0,0.07],"u_axis":[1,0,0],"v_axis":[0,1,0],
                    "width_m":0.024,"height_m":0.010,"max_depth_m":0.001,"front_facing_only":true},
                "pattern":{"kind":"text","text":"WARNING LASER RADIATION!","color":[1,0.6,0.05,1],"stroke_width":0.007}},
            "proxy":{"op":"collision_proxy","source":"label","kind":"box"}
        },
        "roots":[{"name":"housing","source":"label","rigid_body":{"kind":"dynamic","density_kg_m3":1200}}]
    })
}

fn alpha_image(scene: &Scene) -> (&[u8], png::DecodedPng) {
    assert_eq!(scene.images.len(), 1);
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &scene.images[0].data
    else {
        panic!("expected PNG")
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    (bytes, png::decode_png(bytes).unwrap())
}

#[test]
fn mesh_card_has_dedicated_high_density_alpha_and_preserves_the_rigid_body() {
    let recipe = label_recipe();
    let model = build(&recipe).unwrap();
    let mut baseline = recipe.clone();
    baseline["roots"][0]["source"] = json!("body");
    let original = build(&baseline).unwrap().scene;
    let scene = &model.scene;
    scene.validate().unwrap();
    assert_eq!(scene.nodes[0].rigid_body, original.nodes[0].rigid_body);
    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.meshes[0], original.meshes[0]);
    assert_eq!(
        scene.mesh_instances[0].collision_role,
        CollisionRole::VisualAndCollision
    );
    assert_eq!(
        scene.mesh_instances[1].collision_role,
        CollisionRole::DECAL_OVERLAY
    );
    assert_eq!(scene.mesh_instances[0].node, scene.mesh_instances[1].node);
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("model.decal_")),
        "{:?}",
        model.diagnostics
    );
    assert_eq!(model.stats.usage.textures, 1);
    let (bytes, image) = alpha_image(scene);
    assert!(
        bytes.len() < 50 * 1024,
        "decal PNG is {} bytes",
        bytes.len()
    );
    assert_eq!((image.width, image.height, image.channels), (512, 256, 4));
    let ink_rows = (0..image.height)
        .filter(|&y| (0..image.width).any(|x| image.pixel(x, y)[3] == 255))
        .count();
    assert!((18..=22).contains(&ink_rows), "ink height {ink_rows}px");
    assert_eq!(image.pixel(0, 0), [0; 4]);
    let card = &scene.meshes[1].primitives[0];
    let mat = &scene[card.material.unwrap()];
    assert_eq!(mat.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(mat.binding(TextureRole::BaseColor).unwrap().uv_set, 0);
    for i in 0..card.positions.len() {
        let [x, y, z] = card.positions.get_f64(i);
        assert!(x.abs() <= 0.01200001 && y.abs() <= 0.00500001);
        near(z, 0.07005, 1e-8);
    }

    let mut with_proxy = recipe;
    with_proxy["roots"][0]["collision"] = json!("proxy");
    let scene = build(&with_proxy).unwrap().scene;
    assert_eq!(scene.nodes[0].rigid_body, original.nodes[0].rigid_body);
    assert_eq!(
        scene
            .mesh_instances
            .iter()
            .filter(|inst| inst.collision_role.is_collision())
            .count(),
        1
    );
    let proxy = scene
        .mesh_instances
        .iter()
        .find(|inst| inst.collision_role.is_collision())
        .unwrap();
    for primitive in &scene[proxy.mesh].primitives {
        let max_z = (0..primitive.positions.len())
            .map(|i| primitive.positions.get_f64(i)[2])
            .fold(f64::NEG_INFINITY, f64::max);
        near(max_z, 0.07, 1e-8);
    }
}

#[test]
fn mesh_card_clips_to_selected_sloped_faces_and_validates_lift() {
    let mut recipe = label_recipe();
    recipe["defs"]["body"] = json!({"op":"chamfered_box","size":[0.48,0.18,0.14],"chamfer":0.02});
    let label = &mut recipe["defs"]["label"];
    label["lift_m"] = json!(0.0002);
    label["pattern"] = json!({"kind":"caution_stripes","color_a":[1,1,1,1],"color_b":[1,1,1,1],"count":1,"angle_deg":0});
    label["face_selector"] = json!({"tag":"chamfer"});
    label["projection"]["origin"] = json!([0.225, 0, 0.06]);
    label["projection"]["max_depth_m"] = json!(0.03);
    let scene = build(&recipe).unwrap().scene;
    let primitive = &scene.meshes[1].primitives[0];
    let mut z_range = [f64::INFINITY, f64::NEG_INFINITY];
    for i in 0..primitive.positions.len() {
        let [x, y, z] = primitive.positions.get_f64(i);
        assert!((0.22..=0.2372).contains(&x) && y.abs() <= 0.00500001);
        near(
            x + z,
            0.24 + 0.07 - 0.02 + 0.0002 * std::f64::consts::SQRT_2,
            1e-8,
        );
        z_range = [z_range[0].min(z), z_range[1].max(z)];
    }
    assert!(z_range[1] - z_range[0] > 0.015);
    for lift in [0.0, -0.001, 0.0101] {
        recipe["defs"]["label"]["lift_m"] = json!(lift);
        let err = build(&recipe).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        assert!(err.message.contains("lift_m"));
    }
}

#[test]
fn mesh_card_diagnostics_use_actual_ink_coverage_and_card_resolution() {
    let mut recipe = label_recipe();
    recipe["defs"]["label"]["resolution"] = json!(64);
    let compiled = build(&recipe).unwrap();
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == "model.decal_glyph_too_small")
    );
    recipe["defs"]["label"]["projection"]["origin"] = json!([0.4, 0, 0.07]);
    let compiled = build(&recipe).unwrap();
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == "model.decal_zero_hit")
    );
    assert!(compiled.scene.images.is_empty());
    assert_eq!(compiled.scene.meshes.len(), 1);
}
