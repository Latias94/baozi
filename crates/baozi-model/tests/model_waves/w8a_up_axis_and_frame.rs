//! Native Z-up coordinates and declarative workplanes in BZI recipes.

#[cfg(feature = "csg")]
use baozi_core::ImageData;
use baozi_core::{MeshInstanceId, Scene, SceneSpace};
#[cfg(feature = "csg")]
use baozi_model::ModelLedger;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
#[cfg(feature = "csg")]
use baozi_model::external::extract_closed_solid_from_scene;
#[cfg(feature = "csg")]
use baozi_model::math::dot;
use baozi_model::math::transform_point;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, TextCheckReport, TextError, check_recipe_bzi, format_recipe_bzi,
    format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{CompiledModel, ModelErrorKind, Recipe, compile_recipe};

#[cfg(feature = "csg")]
#[path = "../../src/texture/png/test_decode.rs"]
mod png;

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
}

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn roundtrip(source: &str) -> ParsedBziRecipe {
    let report = check(source);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let format =
        |source| format_source_bzi(source, &Default::default(), &Default::default()).unwrap();
    let parsed = parse(source).unwrap();
    let formatted = format(source);
    assert_eq!(format(&formatted), formatted);
    assert_eq!(
        parse(&formatted).unwrap().template_json,
        parsed.template_json
    );
    parsed
}

fn build(source: &str) -> CompiledModel {
    roundtrip(source)
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap()
}

fn canonical_roundtrip(recipe: &Recipe) {
    let text = format_recipe_bzi(recipe, &Default::default(), &Default::default()).unwrap();
    let restored = roundtrip(&text);
    assert_eq!(
        restored.recipe().digest().unwrap(),
        recipe.digest().unwrap()
    );
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

fn points(scene: &Scene, name: &str) -> Vec<[f64; 3]> {
    let worlds = scene.compute_world_transforms_f64();
    let mut points = Vec::new();
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        if !std::iter::successors(Some(instance.node), |&id| scene[id].parent)
            .any(|id| scene[id].name.as_deref() == Some(name))
        {
            continue;
        }
        let id = MeshInstanceId::new(u32::try_from(index).unwrap());
        for matrix in scene.instance_transforms_f64(id, &worlds) {
            let row_major = std::array::from_fn(|row| std::array::from_fn(|col| matrix[col][row]));
            for primitive in &scene[instance.mesh].primitives {
                points.extend(
                    (0..primitive.positions.len())
                        .map(|i| transform_point(&row_major, primitive.positions.get_f64(i))),
                );
            }
        }
    }
    points
}

fn bounds(points: &[[f64; 3]]) -> [[f64; 3]; 2] {
    assert!(!points.is_empty());
    let mut bounds = [points[0]; 2];
    for point in points {
        for (axis, &position) in point.iter().enumerate() {
            bounds[0][axis] = bounds[0][axis].min(position);
            bounds[1][axis] = bounds[1][axis].max(position);
        }
    }
    bounds
}

#[test]
fn z_up_extrusion_uses_native_xy() {
    let model = build(
        r#"bzi 1
option up_axis = +Z
body = extrude(rect(20mm, 10mm), 30mm)
root { source: body, name: "body" }
"#,
    );
    assert_eq!(model.scene.space, SceneSpace::BLENDER);
    let [min, max] = bounds(&points(&model.scene, "body"));
    for (axis, half_extent) in [0.010, 0.005, 0.015].into_iter().enumerate() {
        near(min[axis], -half_extent);
        near(max[axis], half_extent);
    }

    let model = build(
        r#"bzi 1
option up_axis = +Z
body = extrude(rect(20mm, 10mm) | translate_2d(2mm, 3mm), 30mm)
root { source: body, name: "body" }
"#,
    );
    let [min, max] = bounds(&points(&model.scene, "body"));
    near(min[1], -0.002);
    near(max[1], 0.008);
}

#[test]
fn up_axis_default_and_diagnostics() {
    let implicit = "bzi 1\nbody = box(1m, 2m, 3m)\nroot { source: body }\n";
    let y_up = "bzi 1\noption up_axis = +Y\nbody = box(1m, 2m, 3m)\nroot { source: body }\n";
    let recipe = |source| roundtrip(source).recipe().to_canonical_json().unwrap();
    assert_eq!(
        roundtrip(implicit).recipe().up_axis,
        baozi_model::recipe::UpAxis::PosZ
    );
    assert_ne!(recipe(implicit), recipe(y_up));
    assert_eq!(build(y_up).scene.space, SceneSpace::GLTF);
    let z_up = roundtrip("bzi 1\noption up_axis = +Z\n");
    assert_eq!(z_up.recipe().up_axis, baozi_model::recipe::UpAxis::PosZ);
    assert_eq!(
        build("bzi 1\noption up_axis = +Z\n").scene.space,
        SceneSpace::BLENDER
    );
    canonical_roundtrip(z_up.recipe());
    let json = Recipe::from_json_bounded(
        br#"{"schema_version":1,"up_axis":"z"}"#,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(json.digest().unwrap(), z_up.recipe().digest().unwrap());
    for (options, code) in [
        ("option up_axis = +X", "bzi.invalid_option"),
        ("option up_axis = -Z", "bzi.invalid_option"),
        (
            "option up_axis = +Z\noption up_axis = +Y",
            "bzi.duplicate_option",
        ),
    ] {
        let source = format!("bzi 1\n{options}\n");
        let report = check(&source);
        assert!(!report.passed());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "{:?}",
            report.diagnostics
        );
    }
}

#[test]
fn canonical_recipe_json_expresses_both_up_axes() {
    let legacy =
        Recipe::from_json_bounded(br#"{"schema_version":1}"#, &Default::default()).unwrap();
    assert_eq!(legacy.up_axis, baozi_model::recipe::UpAxis::PosY);
    assert!(
        legacy
            .to_canonical_json()
            .unwrap()
            .contains(r#""up_axis":"pos_y""#)
    );
    for (axis, json_axis) in [("+Y", "pos_y"), ("+Z", "pos_z")] {
        let parsed = roundtrip(&format!("bzi 1\noption up_axis = {axis}\n"));
        let json = parsed.recipe().to_canonical_json().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json).unwrap()["up_axis"],
            json_axis
        );
        let restored = Recipe::from_json_bounded(json.as_bytes(), &Default::default()).unwrap();
        assert_eq!(restored.up_axis, parsed.recipe().up_axis);
        canonical_roundtrip(&restored);
    }
}

#[test]
fn native_empty_recipe_reports_z_up_space() {
    let recipe = {
        let mut configured_recipe = Recipe::default();
        configured_recipe.up_axis = baozi_model::recipe::UpAxis::PosZ;
        configured_recipe
    };
    let model = compile_recipe(
        &recipe,
        &Default::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(model.scene.space, SceneSpace::BLENDER);
}

#[test]
fn z_up_ground_seats_below_the_placed_geometry() {
    let model = build(
        r#"bzi 1
option up_axis = +Z
body = box(20mm, 10mm, 30mm) | rotate_x(90deg)
root { source: body, name: "grounded", ground: true, transform: { translate: [1mm, 4mm, 60mm] } }
"#,
    );
    let [min, max] = bounds(&points(&model.scene, "grounded"));
    near(min[2], 0.0);
    near(max[2], 0.010);
    near(min[1], -0.011);
}

#[test]
fn z_up_axial_primitives_and_stacking() {
    let model = build(
        r#"bzi 1
option up_axis = +Z
shaft = cylinder(4mm, 40mm, 32)
cone = cone(5mm, 24mm, 32)
capsule = capsule(3mm, 24mm, 32, 8)
turned = revolve([[0mm, -22mm], [5mm, -22mm], [5mm, 15mm], [0mm, 15mm]], 32)
ring = torus(10mm, 2mm, 32, 16)
plate = box(40mm, 30mm, 8mm)
stack = plate | place_on_top(shaft, 1mm, target_name = "plate", child_name = "stacked")
root { source: shaft, name: "shaft" }
root { source: cone, name: "cone" }
root { source: capsule, name: "capsule" }
root { source: turned, name: "turned" }
root { source: ring, name: "ring" }
root { source: stack }
node { source: plate, children: [
    node { source: shaft, name: "nested", attach: { kind: on_top, gap: 2mm } }
] }
"#,
    );
    for (name, radius, min_z, max_z) in [
        ("shaft", 0.004, -0.020, 0.020),
        ("cone", 0.005, -0.012, 0.012),
        ("capsule", 0.003, -0.015, 0.015),
        ("turned", 0.005, -0.022, 0.015),
        ("ring", 0.012, -0.002, 0.002),
    ] {
        let [min, max] = bounds(&points(&model.scene, name));
        for axis in [0, 1] {
            near(min[axis], -radius);
            near(max[axis], radius);
        }
        near(min[2], min_z);
        near(max[2], max_z);
    }
    near(bounds(&points(&model.scene, "stacked"))[0][2], 0.005);
    near(bounds(&points(&model.scene, "nested"))[0][2], 0.006);
}

#[test]
fn z_up_semantic_selectors_and_cap_treatments() {
    let model = build(
        r#"bzi 1
option up_axis = +Z
material red { base_color: [1, 0, 0, 1] }
material blue { base_color: [0, 0, 1, 1] }
blank = box(20mm, 10mm, 30mm)
marked = blank | tag_faces(sides, "side", assertion = { exact_count: 4 })
    | paint(top, red, assertion = { exact_count: 1 })
    | paint(bottom, blue, assertion = { exact_count: 1 })
upper = blank | bevel_edges(top_rim & horizontal, 1mm, assertion = { exact_count: 4 })
lower = blank | bevel_edges(bottom_rim & horizontal, 1mm, assertion = { exact_count: 4 })
upright = blank | bevel_edges(vertical, 1mm, assertion = { exact_count: 4 })
cap = extrude(rect(20mm, 10mm), 30mm, top_chamfer = 1mm, bottom_fillet = 2mm)
root { source: marked, name: "marked" }
root { source: upper, name: "upper" }
root { source: lower, name: "lower" }
root { source: upright, name: "upright" }
root { source: cap, name: "cap" }
"#,
    );
    let marked = model
        .scene
        .meshes
        .iter()
        .find(|mesh| mesh.name.as_deref() == Some("marked"))
        .unwrap();
    for (name, cap_z) in [("red", 0.015), ("blue", -0.015)] {
        let cap = marked
            .primitives
            .iter()
            .find(|primitive| {
                primitive.material.is_some_and(|id| {
                    model.scene.materials[id.index()].name.as_deref() == Some(name)
                })
            })
            .unwrap();
        for row in 0..cap.positions.len() {
            near(cap.positions.get_f64(row)[2], cap_z);
        }
    }
    for (name, z, x_radius) in [
        ("cap", 0.015, 0.009),
        ("cap", -0.015, 0.008),
        ("upper", 0.015, 0.009),
        ("upper", -0.015, 0.010),
        ("lower", 0.015, 0.010),
        ("lower", -0.015, 0.009),
    ] {
        let end = points(&model.scene, name)
            .into_iter()
            .filter(|point| (point[2] - z).abs() < 1e-9)
            .collect::<Vec<_>>();
        near(bounds(&end)[1][0], x_radius);
    }
    for point in points(&model.scene, "upright") {
        near(point[2].abs(), 0.015);
    }
}

#[test]
fn explicit_frames_rotate_and_reuse_named_sockets() {
    let source = r#"bzi 1
fn spin(f: frame) -> frame { f | rotate_frame(90deg) }
part mount(p: shape, f: frame) -> shape {
    p | define_sockets({ axis: f, legacy: { position: [0mm, 1mm, 0mm], forward: +X, up: -Z } })
}
let base: frame = frame(origin = [1mm, 2mm, 3mm], normal = +Z, up = [0, 2, 3])
let turned = spin(translate_frame(base, [0mm, 4mm, 0mm]))
body = box(10mm, 20mm, 30mm)
mount_body = mount(body, turned)
let restored = translate_frame(socket_frame(mount_body, "axis"), 2mm, 0, 0)
final = mount_body | define_sockets({ out: restored })
root { source: final, name: "base" }
"#;
    let model = build(source);
    canonical_roundtrip(roundtrip(source).recipe());
    let socket = &model.sockets["base/out"];
    for (actual, expected) in socket.origin.into_iter().zip([0.001, 0.008, 0.003]) {
        near(actual, expected);
    }
    near(socket.up[0], -1.0);
    near(socket.forward[2], 1.0);
}

#[test]
fn face_frame_uses_the_area_centroid_of_a_holed_cap() {
    let model = build(
        r#"bzi 1
option up_axis = +Z
let p = profile {
    outer: [[0, 0], [40mm, 0], [40mm, 30mm], [0, 30mm]],
    holes: [[[10mm, 5mm], [20mm, 5mm], [20mm, 15mm], [10mm, 15mm]]]
}
body = extrude(p, 8mm)
let end = face_frame(body, top)
root { source: body | define_sockets({ cap: end }), name: "body" }
"#,
    );
    let cap = &model.sockets["body/cap"];
    near(cap.origin[0], 0.020 + 0.005 / 11.0);
    near(cap.origin[1], 0.015 + 0.005 / 11.0);
    near(cap.origin[2], 0.004);
    assert_eq!(cap.forward, [0.0, 0.0, 1.0]);
    assert_eq!(cap.up, [0.0, 1.0, 0.0]);
}

#[test]
fn invalid_frame_dependencies_are_rejected_without_geometry() {
    let source = r#"bzi 1
body = box(1m, 1m, 1m)
let missing = socket_frame(body, "missing") | rotate_frame(90deg)
unused = body | define_sockets({ out: missing })
"#;
    assert!(!check(source).passed());
    let invalid = parse(source).unwrap();
    let error = compile_recipe(
        invalid.recipe(),
        &Default::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::MissingSocket);

    let source = r#"bzi 1
body = box(1m, 1m, 1m)
let parallel = frame([0, 0, 0], +Z, -Z)
root { source: body | define_sockets({ out: parallel }) }
"#;
    assert!(!check(source).passed());
}

#[cfg(feature = "csg")]
const PANEL: &str = r#"bzi 1
option up_axis = +Z
part panel_face(p: shape) -> frame { face_frame(p, tag("bezel"), up = +Z) }
housing = box(60mm, 38mm, 6mm) | tag_faces(top, "bezel") | rotate_x(15deg)
let f = panel_face(housing)
cut = housing | cut_on(f, rect(12mm, 8mm), depth = 2mm, offset = 0mm, tag = "pocket")
with_boss = cut | boss_on(f | translate_frame(18mm, 0, 0), circle(4mm, 16), height = 3mm, top_fillet = 0.5mm, tag = "boss")
"#;

#[cfg(feature = "csg")]
#[test]
fn tilted_panel_frame_drives_cut_boss_decal_and_socket() {
    let source = format!(
        r#"{PANEL}
label = with_boss | project_decal {{ on: f, at: [0mm, -12mm], width: 24mm, height: 8mm,
    mode: mesh_card, lift: 0.05mm, pattern: text {{ text: "24V ±5%" }} }}
final = label | define_sockets({{ out: f | translate_frame(0, 0, 3mm) }})
root {{ source: final, name: "panel" }}
"#
    );
    let model = build(&source);
    model.scene.validate().unwrap();
    assert_eq!(model.scene.space, SceneSpace::BLENDER);
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("model.decal_")),
        "{:?}",
        model.diagnostics
    );
    let (sin, cos) = 15f64.to_radians().sin_cos();
    let normal = [0.0, -sin, cos];
    let socket = &model.sockets["panel/out"];
    near(dot(socket.forward, normal), 1.0);
    near(dot(socket.origin, normal), 0.006);
    let points = points(&model.scene, "panel");
    for height in [0.001, 0.006] {
        assert!(
            points
                .iter()
                .any(|&p| (dot(p, normal) - height).abs() < 1e-8)
        );
    }
    canonical_roundtrip(roundtrip(&source).recipe());
    let image = model
        .scene
        .images
        .iter()
        .find_map(|image| match &image.data {
            ImageData::Encoded { bytes, .. } => png::decode_png(bytes),
            _ => None,
        })
        .expect("a valid mesh-card PNG");
    assert_eq!(image.width, 256);
    assert_eq!(image.channels, 4);
    assert_eq!(image.pixel(0, 0)[3], 0);
    assert!(
        image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[3] >= 128)
            .count()
            > 100
    );
}

#[test]
fn frame_atlas_projection_accepts_keyword_call() {
    let model = build(
        r#"bzi 1
panel = box(40mm, 20mm, 4mm)
let f = face_frame(panel, facing([0, 0, 1], 5deg), up = +Y)
label = panel | project_decal(on = f, at = [0mm, 0mm], width = 16mm, height = 8mm, lift = 0.05mm,
    max_depth = 0.2mm, max_angle = 15deg, face_selector = all, resolution = 128,
    mode = atlas, pattern = text { text: "24V", color: [1, 0, 0, 1] })
root { source: label }
"#,
    );
    assert!(!model.scene.images.is_empty());
    assert!(
        model
            .diagnostics
            .iter()
            .all(|d| d.code != "model.decal_zero_hit")
    );
}

#[test]
fn wave_7b_paint_sweep_and_holed_extrusion() {
    let source = r#"bzi 1
material matte_black { base_color: [0.02, 0.02, 0.02, 1] }
body = box(20mm, 30mm, 40mm) | tag_faces(top, "shell_inner")
    | paint(unpainted & !tag("shell_inner"), matte_black, assertion = { exact_count: 5 })
let saddle: path = polyline_3d([[0, 0, 0], [32mm, 0, 4mm], [32mm, 24mm, 0], [0, 24mm, -4mm]],
    bend_radius = 3mm, segments_per_bend = 8, closed = true, up_hint = +Z, twist = 0deg)
ring = sweep { profile: circle(0.7mm, 12), path: saddle }
let p = annulus(16mm, 5mm)
let roll: length = 2mm
rounded = extrude(p, 10mm, top_fillet = roll, bottom_fillet = 1mm, fillet_segments = 4)
alternate = extrude { profile: p, height: 10mm, top_fillet: roll }
root { source: body }
root { source: ring }
root { source: rounded }
root { source: alternate }
"#;
    let parsed = roundtrip(source);
    canonical_roundtrip(parsed.recipe());
    let model = build(source);
    assert_eq!(model.scene.mesh_instances.len(), 4);
}

#[cfg(feature = "csg")]
#[test]
fn wave_7b_origin_labels_select_boolean_seams() {
    let model = build(
        r#"bzi 1
plate = box(4m, 800mm, 3m)
block = box(600mm, 800mm, 600mm)
left = block | translate(-900mm, 500mm, 0mm) | as_origin("boss_fl")
right = as_origin(block | translate(900mm, 500mm, 0mm), "boss_fr")
body = union(plate, left, right)
fillet = body | bevel_edges(on_seam("plate", "boss_fl") & !on_seam("plate", "boss_fr"), 40mm,
    assertion = { exact_count: 8 })
root { source: fillet }
"#,
    );
    let mesh = extract_closed_solid_from_scene(
        &model.scene,
        None,
        None,
        &mut ModelLedger::new(&Default::default()),
    )
    .unwrap();
    assert!(mesh.signed_volume() > 9.6);
}
