//! Projector and pattern regressions sampled through the compiled Scene's PNGs.

use baozi_core::{ColorInterpretation, Scene, TextureRole};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

#[path = "../m10_decal/scene_sample.rs"]
mod scene_sample;

use scene_sample::SurfacePoint;

const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

fn compile(input: &Value) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(&serde_json::to_vec(input).unwrap(), &budget)?;
    compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn stock_box() -> Value {
    json!({"op": "box", "size": [2, 1, 2]})
}

fn recipe(stock: Value, decal: Value) -> Value {
    json!({
        "schema_version": 1,
        "materials": {"paint": {"base_color": [0, 0, 1, 1], "roughness": 0.8, "metallic": 0}},
        "defs": {
            "stock": stock,
            "painted": {"op": "paint_material", "source": "stock", "selector": "all", "material": "paint"},
            "decal": decal
        },
        "roots": [{"source": "decal", "name": "finished"}]
    })
}

fn project(source: &str, selector: &str, projection: Value, pattern: Value) -> Value {
    json!({
        "op": "project_decal", "source": source, "face_selector": selector,
        "projection": projection, "pattern": pattern
    })
}

fn planar(width: f64, height: f64) -> Value {
    json!({
        "kind": "planar", "origin": [0, 0.5, 0], "u_axis": [3, 0, 0], "v_axis": [2, 0, -7],
        "width_m": width, "height_m": height, "max_depth_m": 0.1, "front_facing_only": true
    })
}

fn solid_red_decal(alpha: f32) -> Value {
    json!({"kind": "caution_stripes", "color_a": [1., 0., 0., alpha],
        "color_b": [1., 0., 0., alpha], "count": 2, "angle_deg": 0})
}

fn paint_at(scene: &Scene, position: [f64; 3]) -> [u8; 4] {
    let point = SurfacePoint::locate(scene, "finished", position);
    match point.texture(TextureRole::BaseColor) {
        Some((rgba, _)) => rgba,
        None => {
            assert_eq!(
                point.material().pbr_metallic_roughness.unwrap().base_color,
                [0.0, 0.0, 1.0, 1.0]
            );
            BLUE
        }
    }
}

#[test]
fn planar_axes_keep_metric_extents_and_facing_stops_thin_shell_bleed() {
    let mut input = recipe(
        json!({"op": "shell", "source": "solid", "thickness": 0.02, "direction": "inward"}),
        project(
            "painted",
            "all",
            planar(1.4, 1.2),
            json!({
                "kind": "caution_stripes", "color_a": [1, 0, 0, 1], "color_b": [0, 1, 0, 1],
                "count": 2, "angle_deg": 0
            }),
        ),
    );
    input["defs"]["solid"] = stock_box();
    let model = compile(&input).unwrap();
    let outer = [-0.60, 0.5, 0.51];
    let inner = [-0.60, 0.48, 0.51];
    assert_eq!(paint_at(&model.scene, outer), RED);
    assert_eq!(paint_at(&model.scene, [-0.22, 0.5, 0.15]), [0, 255, 0, 255]);
    assert_eq!(paint_at(&model.scene, inner), BLUE);
    assert_eq!(paint_at(&model.scene, [0.83, 0.5, 0.15]), BLUE);
    assert_eq!(paint_at(&model.scene, [-0.60, 0.5, 0.73]), BLUE);

    input["defs"]["decal"]["projection"]["front_facing_only"] = json!(false);
    let two_sided = compile(&input).unwrap();
    assert_eq!(paint_at(&two_sided.scene, inner), RED);
    assert_eq!(paint_at(&two_sided.scene, [-0.60, -0.5, 0.51]), BLUE);
}

#[test]
fn cylindrical_dial_crosses_the_world_atan2_cut_on_one_face() {
    // Nine segments put the negative X axis through a side face instead of along an edge.
    let input = recipe(
        json!({"op": "cylinder", "radius_bottom": 1, "radius_top": 1, "height": 2, "segments": 9}),
        project(
            "painted",
            "sides",
            json!({
                "kind": "cylindrical", "axis_origin": [0, 0, 0], "axis_dir": [0, 3, 0],
                "zero_angle_dir": [-1, 0.2, 0], "angular_span_deg": 72, "height_m": 2,
                "min_radius_m": 0.9, "max_radius_m": 1.1, "front_facing_only": true
            }),
            json!({
                "kind": "radial_dial", "ticks": 8, "major_every": 2, "color": [1, 0, 0, 1],
                "inner_radius": 0.19, "outer_radius": 0.45
            }),
        ),
    );
    let model = compile(&input).unwrap();
    let apothem = (std::f64::consts::PI / 9.0).cos();
    let surface = |angle: f64, y| [-apothem, y, apothem * angle.to_radians().tan()];
    for angle in [-0.6, 0.6] {
        assert_eq!(
            paint_at(&model.scene, surface(angle, 0.6)),
            RED,
            "angle {angle}"
        );
    }
    assert_eq!(paint_at(&model.scene, surface(13.0, 0.6)), BLUE);

    let diagonal = |r: f64| {
        let offset = r * std::f64::consts::FRAC_1_SQRT_2;
        surface(72.0 * offset, 2.0 * offset)
    };
    assert_eq!(paint_at(&model.scene, diagonal(0.25)), BLUE);
    assert_eq!(paint_at(&model.scene, diagonal(0.38)), RED);
    assert_eq!(paint_at(&model.scene, [0.0, 1.0, 0.0]), BLUE);
}

fn text_label(text: &str) -> Value {
    json!({
        "kind": "text", "text": text, "color": [1, 1, 1, 0.5],
        "background": [0, 0, 0, 0.5], "stroke_width": 0.06
    })
}

#[test]
fn unicode_degree_and_times_strokes_are_composited_in_linear_space() {
    let input = recipe(
        stock_box(),
        project("painted", "top", planar(2.0, 2.0), text_label("°×")),
    );
    let model = compile(&input).unwrap();
    let on_top = |u: f64, v: f64| [2.0 * u - 1.0, 0.5, 1.0 - 2.0 * v];
    let degree_top = SurfacePoint::locate(&model.scene, "finished", on_top(0.264, 0.763));
    let (pixel, size) = degree_top.texture(TextureRole::BaseColor).unwrap();
    assert_eq!(size, [256, 256]);
    assert_eq!(
        degree_top
            .material()
            .binding(TextureRole::BaseColor)
            .unwrap()
            .color_interpretation,
        ColorInterpretation::SrgbColor
    );
    assert_color(pixel, [188, 188, 225, 255]);
    assert_color(
        paint_at(&model.scene, on_top(0.733, 0.5)),
        [188, 188, 225, 255],
    );
    assert_color(
        paint_at(&model.scene, on_top(0.267, 0.667)),
        [0, 0, 188, 255],
    );
}

#[test]
fn opaque_decal_compositing_uses_effective_alpha() {
    let mut input = recipe(
        stock_box(),
        project("painted", "top", planar(2.0, 2.0), solid_red_decal(0.5)),
    );
    input["materials"]["paint"]["base_color"][3] = json!(0.0);
    for (mode, expected) in [
        ("opaque", [188, 0, 188, 255]),
        ("blend", [255, 0, 0, 128]),
        ("mask", [255, 0, 0, 128]),
    ] {
        input["materials"]["paint"]["alpha_mode"] = json!({"mode": mode});
        let model = compile(&input).unwrap();
        assert_color(paint_at(&model.scene, [0.0, 0.5, 0.0]), expected);
    }
}

#[test]
fn decal_layers_keep_baked_base_color_and_packed_orm() {
    let mut input = recipe(
        stock_box(),
        project(
            "badge",
            "top",
            planar(2.0, 2.0),
            json!({
                "kind": "polyline", "closed": true, "points": [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75]],
                "color": [0, 1, 0, 0.5], "stroke_width": 0.11
            }),
        ),
    );
    input["defs"]["baked"] = json!({
        "op": "bake_surface_maps", "source": "painted", "edge_wear": {
            "wear_color": [0.9, 0.9, 0.9], "wear_roughness": 0.3, "wear_metallic": 1,
            "dihedral_threshold_deg": 30, "wear_width_m": 0.35, "intensity": 1
        }
    });
    input["defs"]["badge"] = project(
        "baked",
        "top",
        planar(1.2, 1.2),
        json!({
            "kind": "badge", "border_color": [1, 1, 0, 0.5], "fill_color": [1, 0, 0, 0.5],
            "text": "", "text_color": [1, 1, 1, 1]
        }),
    );
    input["roots"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source": "baked", "name": "baked"}));

    let model = compile(&input).unwrap();
    let scene = &model.scene;
    assert_color(paint_at(scene, [0.0, 0.5, 0.0]), [137, 188, 137, 255]);
    assert_color(paint_at(scene, [-0.3, 0.5, -0.2]), [188, 0, 188, 255]);
    assert_color(paint_at(scene, [-0.56, 0.5, 0.15]), [188, 188, 188, 255]);

    let edge = [0.92, 0.5, 0.08];
    let baked = SurfacePoint::locate(scene, "baked", edge);
    let finished = SurfacePoint::locate(scene, "finished", edge);
    let baked_base = baked.texture(TextureRole::BaseColor).unwrap().0;
    assert!(
        baked_base[0] > 170,
        "expected exposed metal at the edge, got {baked_base:?}"
    );
    assert_color(
        finished.texture(TextureRole::BaseColor).unwrap().0,
        baked_base,
    );
    let orm = baked.texture(TextureRole::MetallicRoughness).unwrap().0;
    assert!(orm[2] > 180, "expected metallic edge wear, got {orm:?}");
    assert_color(
        finished.texture(TextureRole::MetallicRoughness).unwrap().0,
        orm,
    );
    assert_eq!(
        finished.image(TextureRole::MetallicRoughness),
        finished.image(TextureRole::Occlusion)
    );
}

#[test]
fn decal_and_bake_variants_have_unique_names_alongside_authored_materials() {
    let mut input = recipe(
        stock_box(),
        project("painted", "top", planar(2.0, 2.0), solid_red_decal(1.0)),
    );
    input["defs"]["decal"]["resolution"] = json!(64);
    input["defs"]["second_decal"] = input["defs"]["decal"].clone();
    input["defs"]["bake"] =
        json!({"op": "bake_surface_maps", "source": "painted", "resolution": 64});
    input["materials"]["paint.decal"] = json!({});
    input["materials"]["paint.baked"] = json!({});
    input["roots"] = json!([
        {"source": "painted", "name": "base"},
        {"source": "decal", "name": "first"},
        {"source": "second_decal", "name": "second"},
        {"source": "bake", "name": "baked"},
        {"source": "stock", "material": "paint.decal"},
        {"source": "stock", "material": "paint.baked"}
    ]);
    let model = compile(&input).unwrap();
    let scene = &model.scene;
    let names = ["base", "first", "second", "baked"].map(|node| {
        SurfacePoint::locate(scene, node, [0.0, 0.5, 0.0])
            .material()
            .name
            .as_deref()
    });
    assert_eq!(
        names,
        [
            Some("paint"),
            Some("paint.decal_1"),
            Some("paint.decal_2"),
            Some("paint.baked_1")
        ]
    );
    let names: Vec<_> = scene
        .materials
        .iter()
        .filter_map(|mat| mat.name.as_deref())
        .collect();
    assert!(names.contains(&"paint.decal"));
    assert!(names.contains(&"paint.baked"));
    let unique: std::collections::BTreeSet<_> = names.iter().copied().collect();
    assert_eq!(names.len(), unique.len(), "{names:?}");
}

#[test]
fn invalid_inputs_and_stroke_limits_return_structured_errors() {
    let input = recipe(
        stock_box(),
        project("painted", "top", planar(2.0, 2.0), text_label("°×")),
    );
    for (text, kind, message) in [
        ("λ".to_owned(), ModelErrorKind::InvalidRecipe, "U+03BB"),
        (" ".repeat(65), ModelErrorKind::BudgetExceeded, "glyphs"),
        ("8".repeat(35), ModelErrorKind::BudgetExceeded, "segments"),
    ] {
        let mut invalid = input.clone();
        invalid["defs"]["decal"]["pattern"]["text"] = json!(text);
        let error = compile(&invalid).unwrap_err();
        assert_eq!(error.kind, kind, "{error}");
        assert!(error.message.contains(message), "{error}");
    }

    let mut invalid = input;
    invalid["defs"]["decal"]["projection"]["v_axis"] = json!([-9, 0, 0]);
    let error = compile(&invalid).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("non-collinear"), "{error}");
}

fn assert_color(actual: [u8; 4], expected: [u8; 4]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "pixel {actual:?}, expected {expected:?}"
    );
}
