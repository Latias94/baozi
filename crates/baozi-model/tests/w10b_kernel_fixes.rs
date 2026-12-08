//! Regression coverage for mesh card, atlas, shell, and convex hull delivery.

use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    ImageData, LogicalMesh, Node, Positions, Primitive, Scene, TexcoordValues, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    MemoryAssetResolver, NoopAssetResolver, extract_closed_solid_from_scene,
};
use baozi_model::math::{cross, dot, sub};
use baozi_model::mesh::PolyMesh;
use baozi_model::ops::auto_uv::auto_uv;
use baozi_model::ops::{ShellDirection, make_shell};
use baozi_model::physics::convex::convex_hull;
use baozi_model::primitives::{extrude_profile, make_box, revolve_profile};
use baozi_model::profile::Profile2D;
use baozi_model::{CompileOptions, CompiledModel, ModelError, ModelLedger, Recipe, compile_recipe};
use serde_json::{Value, json};

#[path = "../src/texture/png/test_decode.rs"]
mod png;

fn build(recipe: &Value) -> Result<CompiledModel, ModelError> {
    build_with_options(recipe, &CompileOptions::default())
}

fn build_with_options(
    recipe: &Value,
    options: &CompileOptions,
) -> Result<CompiledModel, ModelError> {
    let budget = Default::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(recipe).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        options,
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

fn card_recipe(body: Value, width: f64, height: f64) -> Value {
    json!({
        "schema_version": 1,
        "defs": {
            "body": body,
            "label": {"op": "project_decal", "source": "body", "mode": "mesh_card",
                "resolution": 512, "face_selector": "all",
                "projection": {"kind": "planar", "origin": [0, 0.005, 0],
                    "u_axis": [1, 0, 0], "v_axis": [0, 0, -1],
                    "width_m": width, "height_m": height, "max_depth_m": 0.003,
                    "front_facing_only": true},
                "pattern": {"kind": "caution_stripes", "color_a": [1, 1, 1, 1],
                    "color_b": [1, 1, 1, 1], "count": 1, "angle_deg": 0}}
        },
        "roots": [{"source": "label"}]
    })
}

fn image(model: &CompiledModel) -> png::DecodedPng {
    let ImageData::Encoded { bytes, .. } = &model.scene.images[0].data else {
        panic!("expected an encoded decal texture");
    };
    png::decode_png(bytes).unwrap()
}

fn assert_manifold_after_position_welding(card: &Primitive, f32_positions: bool) {
    let mut ids = BTreeMap::new();
    let mut links = vec![BTreeMap::<usize, Vec<usize>>::new(); card.positions.len()];
    for face in 0..card.face_count() {
        let triangle = card.triangle_corners(face).unwrap().map(|corner| {
            let point = card
                .positions
                .get_f64(card.try_vertex_index(corner).unwrap());
            let key = point.map(|p| {
                let p = if f32_positions {
                    f64::from(p as f32)
                } else {
                    p
                };
                if p == 0.0 { 0 } else { p.to_bits() }
            });
            let next = ids.len();
            *ids.entry(key).or_insert(next)
        });
        for side in 0..3 {
            let [vertex, a, b] = std::array::from_fn(|i| triangle[(side + i) % 3]);
            assert!(vertex != a && a != b && b != vertex);
            links[vertex].entry(a).or_default().push(b);
            links[vertex].entry(b).or_default().push(a);
        }
    }
    for link in links.iter().take(ids.len()) {
        assert!(link.values().all(|edges| (1..=2).contains(&edges.len())));
        let mut visited = BTreeSet::new();
        let mut pending = vec![*link.keys().next().unwrap()];
        while let Some(id) = pending.pop() {
            if visited.insert(id) {
                pending.extend(&link[&id]);
            }
        }
        assert_eq!(visited.len(), link.len(), "disconnected welded vertex fan");
    }
}

#[test]
fn clipped_cards_use_pot_padding_without_scaling_the_projected_content() {
    for (width, height, content, canvas, resolution) in [
        (0.024, 0.010, [512, 213], [512, 256], 512),
        (0.040, 0.009, [512, 115], [512, 128], 400),
        (0.112, 0.020, [512, 91], [512, 128], 512),
        (0.009, 0.040, [115, 512], [128, 512], 512),
    ] {
        let mut recipe = card_recipe(
            json!({"op": "chamfered_box", "size": [0.15, 0.01, 0.05], "chamfer": 0.002}),
            width,
            height,
        );
        let label = &mut recipe["defs"]["label"];
        label["projection"]["origin"][2] = json!(0.023);
        label["resolution"] = json!(resolution);
        label["lift_m"] = json!(1e-9);
        let model = build(&recipe).unwrap();
        let image = image(&model);
        assert_eq!([image.width, image.height], canvas);
        assert!(image.width.is_power_of_two() && image.height.is_power_of_two());
        let [columns, rows] = content;
        assert_eq!(image.pixel(columns - 1, rows - 1), [255; 4]);
        if columns < image.width {
            assert_eq!(image.pixel(columns, 0), [255; 4]);
            assert_eq!(image.pixel(columns + 1, 0), [0; 4]);
        } else {
            assert_eq!(image.pixel(0, rows), [255; 4]);
            assert_eq!(image.pixel(0, rows + 1), [0; 4]);
        }
        let card = &model.scene.meshes.last().unwrap().primitives[0];
        let TexcoordValues::Vec2(uvs) = &card.texcoords[0].values else {
            panic!("expected UV0");
        };
        let scale = std::array::from_fn::<_, 2, _>(|i| content[i] as f64 / canvas[i] as f64);
        assert_eq!(uvs.len(), card.corner_count());
        for (corner, uv) in uvs.iter().enumerate() {
            let [x, _, z] = card
                .positions
                .get_f64(card.try_vertex_index(corner).unwrap());
            let projected = [x / width + 0.5, (z - 0.023) / height + 0.5];
            for (axis, &coordinate) in uv.iter().enumerate() {
                let coordinate = f64::from(coordinate);
                assert!((0.0..=scale[axis]).contains(&coordinate));
                let expected = projected[axis].clamp(0.0, 1.0) * scale[axis];
                assert!((coordinate - expected).abs() < 2e-7);
            }
        }
        assert!(uvs.iter().any(|&[_, v]| v == 0.0));
        assert_manifold_after_position_welding(card, false);
        assert_manifold_after_position_welding(card, true);
    }
}

#[test]
fn annular_card_remains_manifold_where_the_projector_touches_the_hole() {
    let radius = 1.0 / 128.0;
    let height = 1.0 / 64.0;
    let mut recipe = card_recipe(
        json!({"op": "revolve", "segments": 32, "points_rz": [
            [radius, -0.005], [0.04, -0.005], [0.04, 0.005], [radius, 0.005]
        ]}),
        0.024,
        height,
    );
    let label = &mut recipe["defs"]["label"];
    label["projection"]["origin"][2] = json!(radius - height / 2.0);
    label["face_selector"] = json!({"tag": "cap_top"});
    let model = build(&recipe).unwrap();
    let card = &model.scene.meshes.last().unwrap().primitives[0];
    assert!(card.face_count() > 2);
    assert_manifold_after_position_welding(card, false);
    assert_manifold_after_position_welding(card, true);
}

#[test]
fn text_and_badges_render_two_separately_centered_lines() {
    let mut recipe = card_recipe(json!({"op": "box", "size": [0.1, 0.01, 0.1]}), 0.04, 0.02);
    let text = "CLASS 1 LASER PRODUCT\n905nm ±10nm";
    for pattern in [
        json!({"kind": "text", "text": text, "color": [1, 1, 1, 1], "stroke_width": 0.012}),
        json!({"kind": "badge", "text": text, "text_color": [1, 1, 1, 1],
            "border_color": [0, 0, 0, 1], "fill_color": [0, 0, 0, 1], "stroke_width": 0.012}),
    ] {
        recipe["defs"]["label"]["pattern"] = pattern;
        let model = build(&recipe).unwrap();
        let image = image(&model);
        for (start, end) in [(0, image.height / 2), (image.height / 2, image.height)] {
            let ink = (start..end).flat_map(|y| (0..image.width).map(move |x| (x, y)));
            let mut run = [image.width, 0];
            for (x, _) in ink.filter(|&(x, y)| image.pixel(x, y) == [255; 4]) {
                run = [run[0].min(x), run[1].max(x)];
            }
            assert!(
                run[1] > run[0],
                "line inside rows {start}..{end} has no ink"
            );
            assert!((run[0] + run[1]).abs_diff(image.width - 1) < 4);
        }
        assert!((0..image.width).all(|x| image.pixel(x, image.height / 2) != [255; 4]));
    }
}

#[test]
fn card_glyph_diagnostics_measure_ink_height_without_png_padding() {
    let mut recipe = card_recipe(json!({"op": "box", "size": [0.1, 0.01, 0.1]}), 0.04, 0.0105);
    let label = &mut recipe["defs"]["label"];
    label["resolution"] = json!(64);
    label["pattern"] =
        json!({"kind": "text", "text": "A\nB", "color": [1, 1, 1, 1], "stroke_width": 0.03});
    let model = build(&recipe).unwrap();
    assert_eq!(image(&model).height, 32);
    assert!(
        model
            .diagnostics
            .iter()
            .any(|d| { d.code == "model.decal_glyph_too_small" && d.message.contains("5.8 px") })
    );
}

#[test]
fn revolved_collars_have_finite_closed_convex_hulls() {
    let profile = [
        [0.0, -0.045],
        [0.041, -0.045],
        [0.052, -0.034],
        [0.052, -0.020],
        [0.046, -0.016],
        [0.046, 0.025],
        [0.051, 0.031],
        [0.051, 0.043],
        [0.044, 0.050],
        [0.0, 0.050],
    ];
    for segments in [20, 12, 16, 24] {
        let mut ledger = ModelLedger::new(&Default::default());
        let solid = revolve_profile(&profile, segments).unwrap();
        let source = solid.validate_surface_mesh(&mut ledger, None).unwrap();
        let hull = convex_hull(&solid.positions, None, &mut ledger, CsgControl::default())
            .unwrap_or_else(|error| panic!("revolve({segments}), uncapped: {error}"));
        assert!(hull.signed_volume() >= source.signed_volume);

        let proxy = build(&json!({
            "schema_version": 1,
            "defs": {
                "collar": {"op": "revolve", "points_rz": profile, "segments": segments},
                "base": {"op": "cylinder", "radius_bottom": 0.041, "radius_top": 0.041, "height": 0.01, "segments": segments},
                "assembly": {"op": "group", "children": [
                    {"source": "collar"}, {"source": "base", "transform": {"translate": [0, -0.05, 0]}}
                ]},
                "proxy": {"op": "collision_proxy", "source": "assembly", "kind": {"convex_hull": {"max_vertices": 32}}}
            },
            "roots": [{"source": "proxy"}]
        }))
        .unwrap_or_else(|error| panic!("revolve({segments}), collision proxy: {error}"));
        let proxy = closed(&proxy);
        assert!(proxy.positions.len() <= 32);
        assert!(proxy.signed_volume() >= source.signed_volume);
    }
}

fn filleted_housing() -> Value {
    let profile = Profile2D::rounded_rect(0.480, 0.180, 0.018, 8).unwrap();
    json!({
        "schema_version": 1,
        "defs": {
            "case": {"op": "extrude", "profile": profile, "height": 0.140,
                "top_fillet_m": 0.006, "bottom_fillet_m": 0.006, "fillet_segments": 4},
            "wall": {"op": "shell", "source": "case", "thickness": 0.0035}
        },
        "roots": [{"source": "wall"}]
    })
}

#[test]
fn filleted_rounded_rectangle_shell_is_closed_at_the_requested_thickness() {
    let options = CompileOptions {
        validate_f32_export_precision: true,
        ..Default::default()
    };
    let shell = closed(&build_with_options(&filleted_housing(), &options).unwrap());
    let bounds = |axis: usize, expected: f64| {
        assert!(
            shell
                .positions
                .iter()
                .any(|p| (p[axis] - expected).abs() < 1e-8)
        );
    };
    for (axis, half) in [(0, 0.240), (1, 0.070), (2, 0.090)] {
        for sign in [-1.0, 1.0] {
            bounds(axis, sign * half);
            bounds(axis, sign * (half - 0.0035));
        }
    }
}

#[test]
fn atlas_joins_generated_planar_uvs_on_a_shelled_finned_housing() {
    let mut profile = Profile2D::rounded_rect(0.48, 0.18, 0.018, 11).unwrap();
    let start = profile
        .outer
        .windows(2)
        .position(|edge| edge[0][1] == 0.09 && edge[1][1] == 0.09 && edge[0][0] > edge[1][0])
        .unwrap()
        + 1;
    profile.outer.splice(
        start..start,
        (0..7).flat_map(|fin| {
            let x = 0.195 - 0.058 * f64::from(fin);
            [
                [x, 0.09],
                [x - 0.009, 0.108],
                [x - 0.019, 0.108],
                [x - 0.028, 0.09],
            ]
        }),
    );
    let source = extrude_profile(&profile, 0.140, Some(0.006), Some(0.006)).unwrap();
    let shell = make_shell(
        &source,
        0.0035,
        ShellDirection::Inward,
        None,
        &Default::default(),
        &mut ModelLedger::new(&Default::default()),
        None,
    )
    .unwrap();
    let unwrap = |angle| {
        let mut mesh = shell.clone();
        let mut ledger = ModelLedger::new(&Default::default());
        let start = std::time::Instant::now();
        let islands = auto_uv(
            &mut mesh,
            angle,
            1024,
            4,
            &mut ledger,
            CsgControl::default(),
        )
        .unwrap();
        let elapsed = start.elapsed();
        let steps = ledger.usage().work_steps;
        assert!(
            islands.len() >= 1200,
            "only {} delivered triangles",
            islands.len()
        );
        let charts = islands.into_iter().collect::<BTreeSet<_>>().len();
        eprintln!("{angle}°: {charts} islands / {steps} work steps / {elapsed:?}");
        assert!(steps < 50_000_000);
        mesh.validate_closed_manifold().unwrap();
        charts
    };
    let narrow = unwrap(45.0);
    let wide = unwrap(80.0);
    assert!(wide < 150 && wide < narrow, "{narrow} -> {wide} islands");
}

#[test]
fn near_coincident_revolve_rings_preserve_convex_proxy_containment() {
    // At y=0 the narrow ring disappears in the hull's normalized f64 frame.
    // At y=-0.04 it survives f64 construction but collapses in f32 delivery.
    let options = CompileOptions {
        validate_f32_export_precision: true,
        ..Default::default()
    };
    for (base, delta) in [(0.0, 1e-18), (-0.04, 1e-10)] {
        let profile = [
            [0.0, base],
            [0.05, base],
            [0.05, base + delta],
            [0.04, base + 0.02],
            [0.021, base + 0.08],
            [0.0, base + 0.08],
        ];
        let solid = revolve_profile(&profile, 20).unwrap();
        let source = solid
            .validate_surface_mesh(&mut ModelLedger::new(&Default::default()), None)
            .unwrap();
        for cap in [None, Some(32)] {
            let doc = json!({"schema_version": 1,
                "defs": {"body": {"op": "revolve", "segments": 20, "points_rz": profile},
                "proxy": {"op": "collision_proxy", "source": "body", "kind": {"convex_hull": {"max_vertices": cap}}}},
                "roots": [{"source": "proxy"}]
            });
            let model = build_with_options(&doc, &options)
                .unwrap_or_else(|error| panic!("base={base} cap={cap:?}: {error}"));
            let hull = closed(&model);
            assert!(cap.is_none_or(|cap| hull.positions.len() <= cap as usize));
            assert!(hull.signed_volume() >= source.signed_volume);
            assert!(hull.signed_volume() < 1.2 * source.signed_volume);
            for face in &hull.faces {
                let [a, b, c] =
                    std::array::from_fn(|i| hull.positions[face.corners[i].vertex.0 as usize]);
                let normal = cross(sub(b, a), sub(c, a));
                assert!(
                    solid
                        .positions
                        .iter()
                        .all(|&point| dot(normal, sub(point, a)) <= 0.0)
                );
            }
        }
    }
}

#[test]
fn f32_edge_repair_tries_the_endpoint_that_keeps_two_shells_apart() {
    let cube = make_box([2.0; 3]).unwrap();
    let height = |x| 1.0 + 0.25 * x;
    let delta = 2.0_f64.powi(-26);
    let a = [0.5, height(0.5) + delta, 0.0];
    let b = [0.5 + delta, height(0.5 + delta) + delta / 2.0, 0.0];
    let mut positions = cube.positions.clone();
    for p in &mut positions {
        if p[1] == 1.0 {
            p[1] = height(p[0]);
        }
    }
    let [keep, lower] = [positions.len() as u32, positions.len() as u32 + 1];
    positions.extend([a, b]);
    let mut triangles = Vec::new();
    for (i, face) in cube.faces.iter().enumerate() {
        let ids: Vec<_> = face.corners.iter().map(|c| c.vertex.0).collect();
        if ids.iter().all(|&id| cube.positions[id as usize][1] == 1.0) {
            let edge = (0..4)
                .find(|&j| {
                    [ids[j], ids[(j + 1) % 4]]
                        .iter()
                        .all(|&id| positions[id as usize][0] == 1.0)
                })
                .unwrap();
            let [u, v, w, x] = std::array::from_fn(|j| ids[(edge + j) % 4]);
            // Contracting toward a raises the right-hand fan into the other shell.
            triangles.extend([
                [v, keep, lower],
                [keep, u, lower],
                [u, v, lower],
                [v, w, keep],
                [w, x, keep],
                [x, u, keep],
            ]);
        } else {
            triangles.extend(
                cube.triangulate_face(baozi_model::mesh::FaceId(i as u32))
                    .unwrap()
                    .into_iter()
                    .map(|tri| tri.map(|corner| ids[corner])),
            );
        }
    }
    let tip_x = 0.75 + 2.0_f64.powi(-22);
    let y = height(tip_x) + 0.375 * delta;
    let top = y + 0.25;
    let base = positions.len() as u32;
    positions.extend([
        [tip_x, y, 0.0],
        [tip_x - 0.02, top, -0.02],
        [tip_x, top, 0.02],
        [tip_x + 0.02, top, -0.02],
    ]);
    for (mut tri, opposite) in [
        ([0, 1, 2], 3),
        ([0, 2, 3], 1),
        ([0, 3, 1], 2),
        ([1, 2, 3], 0),
    ] {
        let [a, b, c] = tri.map(|id| positions[(base + id) as usize]);
        if dot(
            cross(sub(b, a), sub(c, a)),
            sub(positions[(base + opposite) as usize], a),
        ) > 0.0
        {
            tri.swap(1, 2);
        }
        triangles.push(tri.map(|id| base + id));
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F64(positions));
    primitive.indices = Some(triangles.into_iter().flatten().collect());
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    let mut assets = MemoryAssetResolver::new();
    assets.insert("repair", scene);
    let budget = Default::default();
    let doc = json!({"schema_version": 1,
        "defs": {"body": {"op": "external_solid", "logical_ref": "repair"}},
        "roots": [{"source": "body"}]
    });
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(&doc).unwrap(), &budget).unwrap();
    let options = CompileOptions {
        validate_f32_export_precision: true,
        ..Default::default()
    };
    let model = compile_recipe(
        &recipe,
        &budget,
        &options,
        &mut assets,
        CsgControl::default(),
    )
    .unwrap();
    let mesh = closed(&model);
    assert!(mesh.positions.contains(&b));
    assert!(!mesh.positions.contains(&a));
}
