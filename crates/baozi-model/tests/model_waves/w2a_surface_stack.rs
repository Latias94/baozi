use std::collections::BTreeMap;

use baozi_core::{
    AttributeDomain, ImageData, LogicalMesh, Node, Primitive, Scene, SceneSpace, TexcoordValues,
    TextureRole, TopologyKind,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::{ExternalAssetResolver, MemoryAssetResolver, NoopAssetResolver};
use baozi_model::math::{Vec3D, cross, dot, length, sub};
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{NullResolver, TextParseBudget, check_recipe_bzi};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, Recipe, compile_recipe};
use serde_json::{Value, json};

#[path = "../../src/texture/png/test_decode.rs"]
mod png;

use png::{DecodedPng, decode_png};

const TOP: f64 = 0.0125;

fn build(input: &Value) -> CompiledModel {
    build_with_assets(input, &mut NoopAssetResolver)
}

fn build_with_assets(input: &Value, resolver: &mut dyn ExternalAssetResolver) -> CompiledModel {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(input).unwrap(), &budget).unwrap();
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        resolver,
        CsgControl::default(),
    )
    .unwrap()
}

fn housing() -> Value {
    json!({
        "schema_version": 1,
        "materials": {"grip": {"base_color": [0.02, 0.03, 0.04, 1], "metallic": 0.9, "roughness": 0.25}},
        "defs": {
            "body": {"op": "box", "size": [0.120, 0.025, 0.080]},
            "painted": {"op": "paint_material", "source": "body", "selector": "all", "material": "grip"}
        }
    })
}

fn projector(x: f64, z: f64, width: f64, height: f64) -> Value {
    json!({"kind": "planar", "origin": [x, TOP, z], "u_axis": [1, 0, 0], "v_axis": [0, 0, -1],
        "width_m": width, "height_m": height, "max_depth_m": 0.001, "front_facing_only": true})
}

fn solid(color: [f32; 4]) -> Value {
    json!({"kind": "caution_stripes", "color_a": color, "color_b": color, "count": 1, "angle_deg": 0})
}

fn decal(source: &str, projection: Value, pattern: Value, resolution: u32) -> Value {
    json!({"op": "project_decal", "source": source, "face_selector": "top", "projection": projection,
        "pattern": pattern, "resolution": resolution, "gutter_px": 4})
}

fn encoded<'a>(scene: &'a Scene, name: &str) -> &'a [u8] {
    let image = scene
        .images
        .iter()
        .find(|image| image.name.as_deref() == Some(name))
        .unwrap();
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        panic!("expected encoded PNG: {name}")
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    bytes
}

fn atlas(scene: &Scene, name: &str) -> DecodedPng {
    decode_png(encoded(scene, name))
        .expect("valid compressed PNG, CRC, scanline filters and Adler32")
}

fn primitives<'a>(scene: &'a Scene, node: &str) -> &'a [Primitive] {
    let node = scene
        .nodes
        .iter()
        .find(|value| value.name.as_deref() == Some(node))
        .unwrap();
    &scene[scene[node.mesh_instances[0]].mesh].primitives
}

fn sample(scene: &Scene, node: &str, point: Vec3D, role: TextureRole, png: &DecodedPng) -> [u8; 4] {
    for primitive in primitives(scene, node) {
        for face in 0..primitive.face_count() {
            let corners = primitive.triangle_corners(face).unwrap();
            let [a, b, c] =
                corners.map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner)));
            let ab = sub(b, a);
            let ac = sub(c, a);
            let offset = sub(point, a);
            let normal = cross(ab, ac);
            if dot(offset, normal).abs() > 1e-8 * length(normal) {
                continue;
            }
            let squared = dot(normal, normal);
            let beta = dot(cross(offset, ac), normal) / squared;
            let gamma = dot(cross(ab, offset), normal) / squared;
            let weights = [1.0 - beta - gamma, beta, gamma];
            if weights.iter().any(|weight| *weight < -1e-8) {
                continue;
            }
            let binding = scene[primitive.material.unwrap()].binding(role).unwrap();
            let channel = primitive.texcoord(binding.uv_set).unwrap();
            let TexcoordValues::Vec2(values) = &channel.values else {
                panic!("UV0 must have two components")
            };
            let uv = corners.map(|corner| {
                values[if channel.domain == AttributeDomain::Corner {
                    corner
                } else {
                    primitive.vertex_index(corner)
                }]
                .map(f64::from)
            });
            let [u, v] = std::array::from_fn(|axis| dot(weights, uv.map(|value| value[axis])));
            return png.pixel(
                (u * png.width as f64) as usize,
                (v * png.height as f64) as usize,
            );
        }
    }
    panic!("no triangle at {point:?} on {node}");
}

#[test]
fn eight_decal_layers_share_one_pair_of_compressed_atlases() {
    let mut input = housing();
    let mut source = "painted".to_owned();
    for index in 0..8 {
        let name = format!("decal_{index}");
        let x = (index % 4) as f64 * 0.025 - 0.0375;
        let z = (index / 4) as f64 * 0.030 - 0.015;
        input["defs"][&name] = decal(&source, projector(x, z, 0.019, 0.02), solid([1.0; 4]), 1024);
        source = name;
    }
    input["roots"] = json!([{"source": source, "name": "finished"}]);
    let model = build(&input);
    assert_eq!(model.scene.images.len(), 2);
    assert_eq!(model.scene.textures.len(), 2);
    assert_eq!(model.stats.usage.textures, 2);
    assert!(model.stats.usage.peak_texture_bytes < ModelBudget::default().max_total_texture_bytes);
    let mut total = 0;
    for name in ["decal_7.base_color", "decal_7.orm"] {
        let bytes = encoded(&model.scene, name);
        assert!(bytes.len() < 256 * 1024, "{name}: {} bytes", bytes.len());
        total += bytes.len();
        let png = atlas(&model.scene, name);
        assert_eq!((png.width, png.height, png.channels), (1024, 1024, 4));
    }
    assert_eq!(model.stats.usage.texture_bytes, total);
    let base = atlas(&model.scene, "decal_7.base_color");
    let orm = atlas(&model.scene, "decal_7.orm");
    for index in 0..8 {
        let point = [
            (index % 4) as f64 * 0.025 - 0.0375,
            TOP,
            (index / 4) as f64 * 0.030 - 0.015,
        ];
        assert_eq!(
            sample(
                &model.scene,
                "finished",
                point,
                TextureRole::BaseColor,
                &base
            ),
            [255; 4]
        );
        assert_eq!(
            sample(
                &model.scene,
                "finished",
                point,
                TextureRole::MetallicRoughness,
                &orm
            ),
            [255, 115, 0, 255]
        );
    }
    let blank = sample(
        &model.scene,
        "finished",
        [0.0, TOP, 0.0],
        TextureRole::MetallicRoughness,
        &orm,
    );
    assert_eq!(blank, [255, 64, 230, 255]);
    assert!(model.diagnostics.is_empty(), "{:?}", model.diagnostics);
}

#[test]
fn branch_materialization_is_independent_of_root_order() {
    let mut input = housing();
    input["defs"]["first"] = decal(
        "painted",
        projector(0.0, 0.0, 0.06, 0.04),
        solid([1.0, 0.0, 0.0, 1.0]),
        128,
    );
    input["defs"]["second"] = decal(
        "first",
        projector(0.0, 0.0, 0.02, 0.02),
        solid([0.0, 1.0, 0.0, 0.5]),
        256,
    );
    input["roots"] =
        json!([{"source": "first", "name": "first"}, {"source": "second", "name": "second"}]);
    let first = build(&input);
    input["roots"].as_array_mut().unwrap().reverse();
    let second = build(&input);
    for model in [&first, &second] {
        assert_eq!(model.scene.images.len(), 4);
        let parent = atlas(&model.scene, "first.base_color");
        let child = atlas(&model.scene, "second.base_color");
        assert_eq!((parent.width, child.width), (128, 256));
        assert_eq!(
            sample(
                &model.scene,
                "first",
                [0.0, TOP, 0.0],
                TextureRole::BaseColor,
                &parent
            ),
            [255, 0, 0, 255]
        );
        assert_eq!(
            sample(
                &model.scene,
                "second",
                [0.0, TOP, 0.0],
                TextureRole::BaseColor,
                &child
            ),
            [188, 188, 0, 255]
        );
        assert_eq!(
            sample(
                &model.scene,
                "second",
                [0.021, TOP, 0.0],
                TextureRole::BaseColor,
                &child
            ),
            [255, 0, 0, 255]
        );
    }
    for name in [
        "first.base_color",
        "second.base_color",
        "first.orm",
        "second.orm",
    ] {
        assert_eq!(encoded(&first.scene, name), encoded(&second.scene, name));
    }
}

#[test]
fn atlases_replaced_by_a_later_material_edit_are_not_delivered() {
    let mut input = housing();
    input["defs"]["first"] = decal(
        "painted",
        projector(0.0, 0.0, 0.06, 0.04),
        solid([1.0, 0.0, 0.0, 1.0]),
        128,
    );
    input["defs"]["repainted"] = json!({
        "op": "paint_material", "source": "first", "selector": "all", "material": "grip"
    });
    input["defs"]["last"] = decal(
        "repainted",
        projector(0.0, 0.0, 0.02, 0.02),
        solid([0.0, 1.0, 0.0, 1.0]),
        128,
    );
    input["roots"] = json!([{"source": "last", "name": "finished"}]);
    let model = build(&input);
    assert_eq!(model.scene.images.len(), 2);
    assert_eq!(model.scene.textures.len(), 2);
    assert_eq!(
        model.stats.usage.texture_bytes,
        encoded(&model.scene, "last.base_color").len() + encoded(&model.scene, "last.orm").len()
    );
    let base = atlas(&model.scene, "last.base_color");
    let primitive = primitives(&model.scene, "finished")
        .iter()
        .find(|primitive| {
            model.scene[primitive.material.unwrap()]
                .binding(TextureRole::BaseColor)
                .is_some()
        })
        .unwrap();
    let binding = model.scene[primitive.material.unwrap()]
        .binding(TextureRole::BaseColor)
        .unwrap();
    assert_eq!(
        model.scene[model.scene[binding.texture].image]
            .name
            .as_deref(),
        Some("last.base_color")
    );
    assert_eq!(
        sample(
            &model.scene,
            "finished",
            [0.0, TOP, 0.0],
            TextureRole::BaseColor,
            &base
        ),
        [0, 255, 0, 255]
    );
}

#[test]
fn normal_map_and_auto_uv_are_compatible_in_either_order() {
    for paint_before in [false, true] {
        let mut input = housing();
        input["textures"] = json!({"normal": {"kind": "normal_map", "width": 32, "height": 32,
            "height_source": {"kind": "sine", "cycles": [4, 3]}, "strength": 0.2}});
        input["materials"]["grip"]["normal_texture"] =
            json!({"texture": "normal", "scale": [4, 4]});
        input["defs"]["uv"] = json!({"op":"auto_uv", "source": if paint_before { "painted" } else { "body" }, "resolution":512, "gutter_px":4});
        if !paint_before {
            input["defs"]["painted"]["source"] = json!("uv");
        }
        let source = if paint_before { "uv" } else { "painted" };
        input["defs"]["baked"] =
            json!({"op":"bake_surface_maps", "source":source, "resolution":512, "gutter_px":4});
        input["roots"] =
            json!([{"source":source, "name":"original"}, {"source":"baked", "name":"baked"}]);
        let model = build(&input);
        let original = &primitives(&model.scene, "original")[0];
        let baked = &primitives(&model.scene, "baked")[0];
        assert_eq!(original.texcoords, baked.texcoords);
        assert_eq!(
            model.scene[original.material.unwrap()].binding(TextureRole::Normal),
            model.scene[baked.material.unwrap()].binding(TextureRole::Normal)
        );
        assert!(baked.tangents.is_some());
        input["defs"]["decorated"] = decal(
            "baked",
            projector(0.0, 0.0, 0.06, 0.04),
            solid([1.0; 4]),
            512,
        );
        input["roots"][1]["source"] = json!("decorated");
        let model = build(&input);
        assert_eq!(
            primitives(&model.scene, "original")[0].texcoords,
            primitives(&model.scene, "baked")[0].texcoords
        );
        assert_eq!(model.scene.images.len(), 3);
    }
}

#[test]
fn engineering_labels_rasterize_and_badge_preserves_physical_aspect() {
    let mut input = housing();
    input["defs"]["units"] = decal(
        "painted",
        projector(0.0, -0.018, 0.095, 0.02),
        json!({
            "kind":"text", "text":"CH1 1MΩ ±5° ⌀12mm 10μF", "color":[1,1,1,1], "stroke_width":0.045
        }),
        1024,
    );
    input["defs"]["badge"] = decal(
        "units",
        projector(0.0, 0.018, 0.060, 0.010),
        json!({
            "kind":"badge", "text":"H", "text_color":[1,1,1,1], "border_color":[1,0,0,1], "fill_color":[0,0,0,1], "stroke_width":0.075
        }),
        1024,
    );
    input["defs"]["mixed"] = decal(
        "badge",
        projector(0.0, 0.0, 0.06, 0.012),
        json!({
            "kind":"text", "text":"Hz / kHz / mV", "color":[1,1,1,1], "stroke_width":0.05
        }),
        1024,
    );
    input["roots"] = json!([{"source":"mixed", "name":"finished"}]);
    let model = build(&input);
    assert!(model.diagnostics.is_empty(), "{:?}", model.diagnostics);
    let base = atlas(&model.scene, "mixed.base_color");
    let mut bounds = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    let mut text_pixels = [0; 2];
    for row in 0..28 {
        for column in 0..180 {
            let x = (column as f64 - 89.5) * 0.0005;
            let z = (row as f64 - 13.5) * 0.0005;
            for (index, center) in [-0.018, 0.0].into_iter().enumerate() {
                if sample(
                    &model.scene,
                    "finished",
                    [x, TOP, center + z],
                    TextureRole::BaseColor,
                    &base,
                ) == [255; 4]
                {
                    text_pixels[index] += 1;
                }
            }
            if sample(
                &model.scene,
                "finished",
                [x, TOP, 0.018 + z],
                TextureRole::BaseColor,
                &base,
            ) == [255; 4]
            {
                for (bounds, coord) in bounds.iter_mut().zip([x, z]) {
                    bounds[0] = bounds[0].min(coord);
                    bounds[1] = bounds[1].max(coord);
                }
            }
        }
    }
    assert!(
        text_pixels.into_iter().all(|count| count > 10),
        "{text_pixels:?}"
    );
    let ratio = (bounds[0][1] - bounds[0][0]) / (bounds[1][1] - bounds[1][0]);
    assert!(
        (0.48..0.85).contains(&ratio),
        "badge H physical aspect {ratio}, {bounds:?}"
    );

    let source = r#"bzi 1
body = box(100mm, 20mm, 100mm)
label = body | project_decal(top, planar {origin:[0,10mm,0], u_axis:[1,0,0], v_axis:[0,0,-1], width_m:90mm, height_m:15mm, max_depth_m:1mm, front_facing_only:true}, text {text:"Hz / kHz / mV CH1 1MΩ ±5° ⌀12mm 10μF", color:[1,1,1,1], stroke_width:0.05}, 512, 4)
root {source:label}
"#;
    let report = check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert!(report.lowered_digest.is_some(), "{report:?}");
}

#[test]
fn miss_and_subpixel_label_are_reported_on_authored_definitions() {
    let mut input = housing();
    input["defs"]["miss"] = decal(
        "painted",
        projector(1.0, 1.0, 0.02, 0.02),
        solid([1.0; 4]),
        128,
    );
    input["defs"]["tiny"] = decal(
        "miss",
        projector(0.0, 0.0, 0.005, 0.005),
        json!({"kind":"text", "text":"tiny", "color":[1,1,1,1], "background":[0,0,0,1], "stroke_width":0.05}),
        128,
    );
    input["roots"] = json!([{"source":"tiny"}]);
    let model = build(&input);
    for (name, code) in [
        ("miss", "model.decal_zero_hit"),
        ("tiny", "model.decal_glyph_too_small"),
    ] {
        assert!(
            model
                .diagnostics
                .iter()
                .any(|warning| warning.node.as_deref() == Some(name) && warning.code == code),
            "{:?}",
            model.diagnostics
        );
    }
}

#[test]
fn full_resolution_ao_decorrelates_adjacent_texels_in_a_ribbed_housing() {
    let ribs = 10;
    let pitch = 0.006;
    let half_width = f64::from(ribs) * pitch * 0.5;
    let mut outer = vec![
        [-half_width, -0.022],
        [half_width, -0.022],
        [half_width, 0.0],
    ];
    for index in 0..ribs {
        let right = half_width - f64::from(index) * pitch;
        let a = right - pitch * 0.25;
        let b = right - pitch * 0.6;
        outer.extend([[a, 0.0], [a, 0.006], [b, 0.006], [b, 0.0]]);
    }
    outer.push([-half_width, 0.0]);
    let asset = ribbed_housing_asset(outer);
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("housing", asset);
    let input = json!({
        "schema_version": 1,
        "defs": {
            "ribs": {"op":"external_solid", "logical_ref":"housing"},
            "baked": {"op":"bake_surface_maps", "source":"ribs", "resolution":1024, "gutter_px":4,
                "cavity_ao":{"ray_samples":16, "max_distance_m":0.018, "ao_darkening":0.25, "ao_roughness_boost":0.2},
                "edge_wear":{"wear_color":[0.8,0.8,0.8], "wear_roughness":0.4, "wear_metallic":0.7,
                    "dihedral_threshold_deg":45, "wear_width_m":0.0004, "intensity":0.6},
                "micro_roughness_noise":{"scale":4, "octaves":2, "persistence_bp":500, "seed":37, "amplitude":0.035}}
        },
        "roots":[{"source":"baked", "name":"finished"}]
    });
    let model = build_with_assets(&input, &mut resolver);
    let triangle_count: usize = primitives(&model.scene, "finished")
        .iter()
        .map(Primitive::face_count)
        .sum();
    assert!(
        triangle_count >= 10_000,
        "{triangle_count} delivered triangles"
    );
    assert_eq!(model.scene.images.len(), 2);
    let usage = model.stats.usage;
    let ledger = baozi_model::ModelLedger::new(&ModelBudget::default());
    assert!(usage.work_steps < ledger.max_work_steps());
    assert!(usage.bake_compute_units > ledger.max_work_steps());
    assert!(usage.bake_compute_units < ledger.max_bake_compute_units());
    let orm = atlas(&model.scene, "baked.orm");
    assert_eq!((orm.width, orm.height), (1024, 1024));
    let valley = half_width - 3.8 * pitch;
    let samples: Vec<_> = (0..128)
        .map(|i| {
            let y = (f64::from(i) / 127.0 - 0.5) * 0.030;
            sample(
                &model.scene,
                "finished",
                [valley, y, 0.0],
                TextureRole::Occlusion,
                &orm,
            )[0]
        })
        .collect();
    let transitions = samples.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert!(
        transitions > 12,
        "AO across the flat floor of a rib: {samples:?}"
    );
    assert!(
        samples.iter().all(|&ao| ao < 255),
        "the valley should be occluded"
    );
}

fn ribbed_housing_asset(outer: Vec<[f64; 2]>) -> Scene {
    // Keep the rib geometry analytically flat while increasing the delivered triangle count.
    let profile = baozi_model::profile::Profile2D {
        outer,
        holes: Vec::new(),
    };
    let mesh = baozi_model::primitives::extrude_profile(&profile, 0.075, None, None).unwrap();
    let mut positions = mesh.positions.clone();
    let mut triangles: Vec<_> = mesh
        .faces
        .iter()
        .enumerate()
        .flat_map(|(face, data)| {
            mesh.triangulate_face(baozi_model::mesh::FaceId(face as u32))
                .unwrap()
                .into_iter()
                .map(|triangle| triangle.map(|corner| data.corners[corner].vertex.0))
        })
        .collect();
    for _ in 0..3 {
        let mut midpoints = BTreeMap::new();
        let mut midpoint = |a: u32, b: u32| {
            *midpoints.entry([a.min(b), a.max(b)]).or_insert_with(|| {
                let p = positions[a as usize];
                let q = positions[b as usize];
                let id = positions.len() as u32;
                positions.push(std::array::from_fn(|axis| p[axis].midpoint(q[axis])));
                id
            })
        };
        triangles = triangles
            .into_iter()
            .flat_map(|[a, b, c]| {
                let [ab, bc, ca] = [midpoint(a, b), midpoint(b, c), midpoint(c, a)];
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(triangles.into_iter().flatten().collect());
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::default());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[test]
fn bzi_badge_accepts_optional_stroke_width() {
    let source = r#"bzi 1
option up_axis = +Y
material panel { base_color: [0.1, 0.1, 0.12, 1.0] }
body = box(60mm, 20mm, 20mm) | paint(all, panel)
labeled = body | project_decal(top, planar { origin: [0mm, 10mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width_m: 50mm, height_m: 12mm, max_depth_m: 2mm, front_facing_only: true }, badge { border_color: [1, 1, 1, 1], fill_color: [0.05, 0.05, 0.08, 1], text: "CH1 1MΩ", text_color: [1, 1, 1, 1], stroke_width: 0.06 }, 256, 4)
root { source: labeled }
"#;
    let budget = ModelBudget::default();
    let report = check_recipe_bzi(
        source,
        &BTreeMap::new(),
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &NullResolver,
    );
    assert!(
        report.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        report.diagnostics
    );
    let parsed = baozi_model::recipe::text::parse_recipe_bzi_with_params(
        source,
        &BTreeMap::new(),
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    let compiled = compile_recipe(
        parsed.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert!(!compiled.scene.images.is_empty());
}
