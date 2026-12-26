use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{
    FsModuleResolver, ModuleResolver, ParsedBziRecipe, PathSegment, TextError, TextParseBudget,
    check_recipe_bzi, format_source_bzi, parse_recipe_bzi, parse_recipe_bzi_with_modules,
    parse_recipe_bzi_with_modules_at,
};
use baozi_model::{CompileOptions, ModelBudget};
use serde_json::{Value, json};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
}

fn template(parsed: &ParsedBziRecipe) -> Value {
    serde_json::from_str(&parsed.template_json).unwrap()
}

fn roundtrip(source: &str) -> Value {
    let format = |source| {
        format_source_bzi(source, &ModelBudget::default(), &TextParseBudget::default()).unwrap()
    };
    let formatted = format(source);
    assert_eq!(format(&formatted), formatted);
    let original = template(&parse(source).unwrap());
    assert_eq!(template(&parse(&formatted).unwrap()), original);
    original
}

#[test]
fn std_ellipse_is_ccw_and_deterministic_without_loop_iterations() {
    for segments in [3, 12, 14, 32] {
        let source = format!(
            "bzi 1\nuse \"std/profiles\" as p\nbody = p.ellipse(2m, 1m, {segments}) | extrude(1m)\nnode {{ source: body }}"
        );
        let budget = ModelBudget::default();
        let parsed = parse(&source).unwrap();
        assert_eq!(parsed.template_json, parse(&source).unwrap().template_json);
        let value = roundtrip(&source);
        let ring = value["defs"]["body"]["profile"]["outer"]
            .as_array()
            .unwrap();
        assert_eq!(ring.len(), segments);
        assert_eq!(ring[0], json!([2.0, 0.0]));
        for (i, point) in ring.iter().enumerate() {
            let theta = std::f64::consts::TAU * i as f64 / segments as f64;
            assert!((point[0].as_f64().unwrap() - 2.0 * theta.cos()).abs() < 1e-12);
            assert!((point[1].as_f64().unwrap() - theta.sin()).abs() < 1e-12);
        }
        let check = |source: &str, budget: &ModelBudget| {
            let mut limits = TextParseBudget::default();
            limits.max_total_loop_iterations = 1;
            check_recipe_bzi(
                source,
                &Default::default(),
                budget,
                &limits,
                &TemplateBudget::default(),
                CsgControl::default(),
                &baozi_model::recipe::text::NullResolver,
            )
        };
        let report = check(&source, &budget);
        assert!(report.passed(), "{:?}", report.diagnostics);
        assert_eq!(report.stats.loop_iterations, 0);
        assert!(report.stats.usage.work_steps > segments);
        let mut tight = budget;
        tight.max_profile_points = segments - 1;
        assert!(!check(&source, &tight).passed());
    }
}

#[test]
fn std_ellipse_validates_arguments_and_does_not_reserve_the_name() {
    let source = r#"bzi 1
use "std/profiles" as p
fn ellipse(rx: length, ry: length, segments: uint) -> profile {
    profile { outer: [for i in 0..segments {
        let angle = 360deg * i / segments
        [rx * cos(angle), ry * sin(angle)]
    }] }
}
body = ellipse(2m, 1m, 14) | extrude(1m)
other = p.ellipse(2m, 1m, 14) | extrude(1m)
node { source: body }
node { source: other }
"#;
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        CsgControl::default(),
        &baozi_model::recipe::text::NullResolver,
    );
    assert!(report.passed(), "{:?}", report.diagnostics);
    assert_eq!(report.stats.loop_iterations, 14);
    let parsed = parse(source).unwrap();
    let compiled = baozi_model::compile_recipe(
        parsed.recipe(),
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(compiled.scene.mesh_instances.len(), 2);
    for args in [
        "0m, 1m, 14",
        "-2m, 1m, 14",
        "2m, 0m, 14",
        "2m, -1m, 14",
        "2m, 1m, 2",
    ] {
        let invalid = source.replace("p.ellipse(2m, 1m, 14)", &format!("p.ellipse({args})"));
        let error = parse(&invalid).unwrap_err();
        assert!(error.error.message.contains("ellipse requires"), "{error}");
    }
}

#[test]
fn physical_quantities_use_four_base_dimensions() {
    let recipe = roundtrip(
        r#"bzi 1
let s: time = 1s + 500ms
let N: force = 4N
let m: mass = 2.7g
let d: density = m / (1cm * 1cm * 1cm)
let rho: density = 2700 kg/m3
let rho2: density = 2700kg_m3
let rho3: density = 2.7g_cm3
let torque: torque = N * 50cm
let speed: speed = 15mm / s
let spin: angular_speed = 180deg/s
let distance: length = arc_length(10mm, 90deg)
let z: force = 0.0
assert approx_eq(d, rho, 1e-9kg/m3) && rho == rho2 && rho == rho3
assert approx_eq(2700kg / (1m * 1m * 1m), rho, 1e-9kg/m3)
assert torque == 2Nm && speed == 10mm/s && spin == pi * 1rad/s
assert hypot(3kg, 4kg) == 5kg && sqrt(m * m) == m && atan2(1s, 1s) == 45deg
assert approx_eq(distance, 5mm * pi, 1e-12m) && z == 0N
assert 10mm / 2 == 5mm
body = box(distance, 1cm, 1cm)
root { source: body, rigid_body: { kind: dynamic, mass: m + 0.0 } }
root { source: body, rigid_body: { kind: dynamic, density: rho } }
"#,
    );
    assert_eq!(recipe["roots"][0]["rigid_body"]["mass_kg"], json!(0.0027));
    assert_eq!(
        recipe["roots"][1]["rigid_body"]["density_kg_m3"],
        json!(2700.0)
    );
}

#[test]
fn length_angle_mismatch_suggests_arc_length() {
    for source in [
        "bzi 1\nlet r = 10mm\nlet theta = 90deg\nlet length: length = r * theta",
        "bzi 1\npart ring(r: length, theta: angle) -> shape { box(r * theta, r, r) }",
    ] {
        let error = parse(source).unwrap_err();
        assert!(
            error.error.message.contains("arc_length(r, angle)"),
            "{error}"
        );
        assert!(error.error.message.contains("1rad"), "{error}");
    }
}

#[test]
fn constructors_lower_to_extrinsic_xyz() {
    let recipe = roundtrip(
        r#"bzi 1
body = box(1cm, 1cm, 1cm)
a = body | rotate(rpy(0deg, 0deg, 90deg))
b = body | rotate(axis_angle([0, 0, 5], 90deg))
c = body | rotate(quat(0, 0, 1, 1))
d = transform { source: body, rotate: quat(0, 0, 1, 1) }
node { source: body, rotate: rpy(0deg, 0deg, 90deg) }
node { source: body, rotate_deg: axis_angle([0, 0, 1], 90deg) }
"#,
    );
    let matrix = |rotation: &Value| {
        baozi_model::math::rotate_deg(serde_json::from_value(rotation.clone()).unwrap())
    };
    let expected = baozi_model::math::rotate_deg([0.0, 0.0, 90.0]);
    for name in ["a", "b", "c", "d"] {
        assert_eq!(
            matrix(&recipe["defs"][name]["transform"]["rotate_deg"]),
            expected
        );
    }
    for root in recipe["roots"].as_array().unwrap() {
        assert_eq!(matrix(&root["transform"]["rotate_deg"]), expected);
    }
}

#[test]
fn nearby_curves_snap_to_the_same_harmonic_step() {
    let recipe = roundtrip(
        r#"bzi 1
option chord_tol = 0.05mm
outer = cylinder(19mm, 20mm)
inner = cylinder(18mm, 20mm)
"#,
    );
    for name in ["outer", "inner"] {
        assert_eq!(recipe["defs"][name]["segments"], 48);
    }
}

#[test]
fn collection_records_and_conditional_pipes_round_trip() {
    let recipe = roundtrip(
        r#"bzi 1
fn dims(w: length, h: length) -> { size: { w: length, h: length } } {
    { size: { w: w, h: h } }
}
let sizes: [length; 2] = [10mm, 20mm]
let widths = [for i, size in sizes { dims(size, sizes[i]).size.w }]
for i, w in widths {
    "item_{i}" = box(w, w, w) | when(false, translate(1m, 0, 0))
    node { source: "item_{i}", name: "item_{i}" }
}
let p = rect(widths[0], widths[1]) | when(true, translate_2d(1mm, 2mm))
plate = p | when(false, rotate_2d(90deg)) | extrude(1mm)
"#,
    );
    let defs = &recipe["defs"];
    let item = &defs["item_0"];
    let input = item["source"].as_str().unwrap();
    assert_eq!(defs[input]["size"], json!([0.01, 0.01, 0.01]));
    assert_eq!(item["transform"], json!({}));
    assert_eq!(recipe["roots"][1]["name"], "item_1");
    assert_eq!(recipe["defs"]["plate"]["op"], "extrude");
}

#[test]
fn builtin_modules_load_without_filesystem_access() {
    let source = r#"bzi 1
use "std/fasteners" as iso
use "std/profiles" as prof
assert iso.bolt_clearance(2) == 2.4mm && iso.bolt_clearance(2.5) == 2.9mm
assert iso.bolt_clearance(3) == 3.4mm && iso.bolt_clearance(4) == 4.5mm
assert iso.bolt_clearance(5) == 5.5mm && iso.bolt_clearance(6) == 6.6mm
assert iso.bolt_clearance(8) == 9mm && iso.bolt_clearance(10) == 11mm
assert iso.bolt_clearance(12) == 13.5mm
assert iso.shcs_head_d(4) == 7mm && iso.shcs_head_h(4) == 4mm
bolt = iso.shcs_bolt(4, 12mm)
nut = iso.hex_nut(4)
washer = iso.washer(4)
cutter = iso.counterbore_cutter(4, 12mm, 2mm)
panel = prof.mounting_tab(20mm, 10mm, 2mm) | extrude(2mm)
flange = prof.iso9409_flange(50mm, 3mm, 4, 32mm, 10mm) | extrude(2mm)
keyed = circle(20mm) | difference_2d(prof.keyed_bore(8mm, 4mm, 2mm)) | extrude(3mm)
node { source: bolt }
node { source: panel }
node { source: nut }
node { source: washer }
node { source: cutter }
node { source: flange }
node { source: keyed }
"#;
    let recipe = roundtrip(source);
    assert_eq!(recipe["roots"].as_array().unwrap().len(), 7);
    assert_eq!(
        recipe["defs"]["flange"]["profile"]["holes"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    #[cfg(feature = "csg")]
    parse(source)
        .unwrap()
        .compile(
            source,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
}

#[test]
fn joint_slots_accept_typed_effort_and_velocity_and_legacy_numbers() {
    let recipe = roundtrip(
        r#"bzi 1
let turn: angular_speed = 180deg / 1s
let slide: speed = 35mm/s
let pull: force = 2kg * 1m / (1s * 1s)
let torque: torque = pull * 1m
body = box(1cm, 2cm, 3cm)
node { source: body, children: [
    node { source: body, joint: { name: hinge, kind: revolute,
        limits: { lower: -90deg, upper: 90deg, effort: torque, velocity: turn } } },
    node { source: body, joint: { name: literal, kind: revolute,
        limits: { lower: 0deg, upper: 90deg, effort: 2Nm, velocity: 1rad/s } } },
    node { source: body, joint: { name: rail, kind: prismatic,
        limits: { lower: 0mm, upper: 40mm, effort: pull, velocity: slide } } },
    node { source: body, joint: { name: numeric, kind: revolute,
        limits: { lower_deg: 0, upper_deg: 90, effort: 2, velocity: 3 } } },
] }
"#,
    );
    let children = recipe["roots"][0]["children"].as_array().unwrap();
    for (child, expected) in children.iter().zip([std::f64::consts::PI, 1.0, 0.035, 3.0]) {
        let limits = &child["joint"]["limits"];
        assert!((limits["velocity"].as_f64().unwrap() - expected).abs() < 1e-15);
        assert_eq!(limits["effort"].as_f64(), Some(2.0));
    }
    let wrong = "bzi 1\nbody = box(1cm, 1cm, 1cm)\nnode { source: body, rigid_body: { kind: dynamic, mass: 1s } }";
    assert_eq!(
        parse(wrong).unwrap_err().code(),
        Some("bzi.dimension_mismatch")
    );
}

#[test]
fn rotations_agree_for_mixed_axes_and_pitch_poles() {
    let recipe = roundtrip(
        r#"bzi 1
body = box(1cm, 1cm, 1cm)
let half = 60deg
let x = sin(half) / sqrt(3)
let w = cos(half)
a = body | rotate(axis_angle([2, 2, 2], 120deg))
b = body | rotate(quat(x, x, x, w))
c = body | rotate(90deg, 0deg, 90deg)
d = body | rotate(quat(0.5, 0.5, -0.5, 0.5))
e = body | rotate(rpy(0deg, 90deg, -90deg))
f = body | rotate(quat(0.5, -0.5, 0.5, 0.5))
g = body | rotate([0deg, -90deg, 90deg])
h = body | rotate(quat(0, 0, 1e300, 1e300))
i = body | rotate(quat(0, 0, 1e-300, 1e-300))
"#,
    );
    let matrix = |name: &str| {
        let angles = recipe["defs"][name]["transform"]["rotate_deg"].clone();
        baozi_model::math::rotate_deg(serde_json::from_value(angles).unwrap())
    };
    for (a, b) in [("a", "b"), ("a", "c"), ("d", "e"), ("f", "g"), ("h", "i")] {
        for (a, b) in matrix(a)
            .into_iter()
            .flatten()
            .zip(matrix(b).into_iter().flatten())
        {
            assert!((a - b).abs() < 2e-15, "{a} != {b}");
        }
    }
    for constructor in ["axis_angle([0,0,0],0deg)", "quat(0,0,0,0)"] {
        let error = parse(&format!("bzi 1\nlet invalid = {constructor}")).unwrap_err();
        assert_eq!(error.code(), Some("bzi.math_domain_error"));
    }
}

#[test]
fn ladder_covers_every_step_and_respects_a_non_aligned_cap() {
    let ladder = [12, 24, 24, 48, 48, 96, 96, 192, 192, 384, 384, 384];
    let required = [11, 15, 23, 31, 47, 63, 95, 127, 191, 255, 270, 350];
    let mut source = String::from("bzi 1\noption chord_tol = 0.01mm\n");
    for (i, required) in required.into_iter().enumerate() {
        use std::fmt::Write;
        let half_angle = std::f64::consts::PI / (f64::from(required) - 0.25);
        let radius = 0.01 / (1.0 - half_angle.cos());
        writeln!(source, "c{i} = cylinder({radius}mm, 10mm)").unwrap();
    }
    let recipe = roundtrip(&source);
    for (i, expected) in ladder.into_iter().enumerate() {
        assert_eq!(recipe["defs"][format!("c{i}")]["segments"], expected);
    }
    let budget = ModelBudget::default().with_max_segments(271);
    let parsed = parse_recipe_bzi(
        &source,
        &budget,
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap();
    assert_eq!(template(&parsed)["defs"]["c11"]["segments"], 192);
}

#[test]
fn collection_splices_work_in_parts_functions_and_recipe_arrays() {
    let recipe = roundtrip(
        r#"bzi 1
fn widths(xs: [length]) -> [length] {
    for item in xs { assert item > 0mm }
    [for i, item in xs { item + i * 1mm }]
}
part combined(xs: [length]) -> shape {
    for item in xs { assert item <= 50mm }
    union(for i, item in xs { box(item, 1cm, 1cm) | translate(0, i * 1mm, 0) })
}
let xs = widths([10mm, 20mm, 30mm])
body = combined(xs)
let names = ["left", "right"]
roots = [
    for i, name in names { node { source: body, name: "{name}_{i}" } },
    for item in [body] { node { source: item } },
]
let profiles = [for r in [1mm, 2mm] { circle(r) | translate_2d(r * 4, 0) }]
plate = rect(30mm, 10mm) | difference_2d(profiles) | extrude(1mm)
"#,
    );
    assert_eq!(recipe["roots"][0]["name"], "left_0");
    assert_eq!(recipe["roots"][1]["name"], "right_1");
    assert_eq!(recipe["roots"][2]["source"], "body");
    assert_eq!(recipe["defs"]["body"]["transform"], json!({}));
    assert_eq!(
        recipe["defs"]["plate"]["profile"]["holes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let invalid = "bzi 1\nfor item in 2kg { assert true }";
    assert_eq!(
        parse(invalid).unwrap_err().code(),
        Some("bzi.type_mismatch")
    );
}

#[test]
fn conditional_stages_type_check_inactive_branches_and_skip_evaluation() {
    let recipe = roundtrip(
        r#"bzi 1
param enabled: bool = true
let p = rect(20mm, 10mm) | when(enabled, translate_2d { dx: 2mm, dy: 1mm })
plate = p | when(false, rotate_2d(1deg / 0)) | extrude(1mm)
body = box(1cm, 1cm, 1cm) | when(enabled, transform { translate: [2mm, 0, 0] })
pass = body | when(false, translate(1mm / 0, 0, 0))
rotated = pass | when(true, rotate(0deg, 90deg, 0deg))
"#,
    );
    assert_eq!(
        recipe["defs"]["body"]["transform"]["translate"],
        json!([0.002, 0, 0])
    );
    assert_eq!(recipe["defs"]["pass"]["transform"], json!({}));
    assert_eq!(
        recipe["defs"]["rotated"]["transform"]["rotate_deg"],
        json!([0.0, 90.0, 0.0])
    );
    for code in [
        "body = box(1cm, 1cm, 1cm) | when(42, rotate(0deg, 0deg, 90deg))",
        "body = box(1cm, 1cm, 1cm) | when(false, translate(1kg, 0, 0))",
        "let p = rect(20mm, 10mm) | when(false, rotate_2d { angle: 1kg })",
    ] {
        let error = parse(&format!("bzi 1\n{code}")).unwrap_err();
        assert!(
            matches!(
                error.code(),
                Some("bzi.type_mismatch" | "bzi.dimension_mismatch")
            ),
            "{error}"
        );
    }
}

#[test]
fn records_coerce_structurally_and_retain_dotted_recipe_names() {
    let recipe = roundtrip(
        r#"bzi 1
fn result() -> { scalar: float, nested: { title: string, extent: length } } {
    { nested: { extent: 0.0, title: "zero" }, scalar: 2 }
}
let value = result()
let array = [value, { scalar: 3, nested: { title: "a", extent: 1mm } }]
assert array[0].nested.extent == 0mm && value.scalar == 2.0
item.body = box(1cm, 1cm, 1cm)
node { source: item.body, name: value.nested.title }
"#,
    );
    assert_eq!(recipe["roots"][0]["name"], "zero");
    assert_eq!(recipe["roots"][0]["source"], "item.body");
    for (statement, code) in [
        ("let v = { a: 1, a: 2 }", "bzi.duplicate_field"),
        (
            "let v: { a: int, a: int } = { a: 1 }",
            "bzi.duplicate_field",
        ),
        ("let v = { a: 1 }; let x = v.b", "bzi.unknown_field"),
        (
            "fn broken() -> { a: length } { { a: 1kg } }",
            "bzi.dimension_mismatch",
        ),
    ] {
        assert_eq!(
            parse(&format!("bzi 1\n{statement}")).unwrap_err().code(),
            Some(code)
        );
    }
}

#[derive(Default)]
struct MemoryModules {
    sources: std::collections::BTreeMap<&'static str, &'static str>,
    reads: Vec<String>,
}

impl ModuleResolver for MemoryModules {
    fn load(&mut self, id: &str) -> Result<String, String> {
        self.reads.push(id.into());
        self.sources
            .get(id)
            .map(|source| (*source).into())
            .ok_or_else(|| "missing module".into())
    }
}

fn parse_at(
    source: &str,
    id: &str,
    modules: &mut dyn ModuleResolver,
) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi_with_modules_at(
        source,
        id,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
        modules,
    )
}

#[test]
fn imports_resolve_lexically_once_and_keep_module_namespaces_isolated() {
    const BASE: &str = r#"bzi 1
let edge = 8mm
let dims = { edge: edge }
texture tex = checker { width: 2, height: 2, color_a: [0,0,0,1], color_b: [1,1,1,1], tiles: [1,1] }
material steel { base_color: [0.3,0.4,0.5,1], base_color_texture: { texture: tex } }
fn width() -> length { edge }
part block() -> shape {
    material finish { base_color: [1,0,0,1] }
    raw = box(width(), width(), width())
    raw | paint(all, finish)
}
"#;
    const CHILD: &str = r#"bzi 1
use "../base.bzi" as base
let edge = 12mm
fn width() -> length { edge }
part block() -> shape {
    material finish { base_color: [1,0,0,1] }
    raw = box(width(), base.dims.edge, width())
    raw | paint(all, finish)
}
"#;
    const ENTRY: &str = r#"bzi 1
use "../base.bzi" as first
use "./child.bzi" as child
use ".././base.bzi" as alias
let edge = 1m
assert first.width() == 8mm && child.width() == 12mm && alias.dims.edge == 8mm
a = first.block()
b = child.block()
node { source: a, material: first.steel }
node { source: b }
"#;
    let mut modules = MemoryModules {
        sources: [("base.bzi", BASE), ("nested/child.bzi", CHILD)].into(),
        ..MemoryModules::default()
    };
    let parsed = parse_at(ENTRY, "nested/model.bzi", &mut modules).unwrap();
    assert_eq!(modules.reads, ["base.bzi", "nested/child.bzi"]);
    let raw = template(&parsed);
    let mats = raw["materials"].as_object().unwrap();
    assert_eq!(mats.len(), 3);
    let steel = raw["roots"][0]["material"].as_str().unwrap();
    let texture = mats[steel]["base_color_texture"]["texture"]
        .as_str()
        .unwrap();
    assert_eq!(raw["textures"][texture]["kind"], "checker");
    let defs = raw["defs"].as_object().unwrap();
    let mut sources = Vec::new();
    for (name, value) in defs {
        if value["op"] == "box" {
            let path = [
                PathSegment::Key("defs".into()),
                PathSegment::Key(name.clone()),
            ];
            let origin = parsed.source_map.get(&path).unwrap();
            let (module, span) = parsed.source_map.module_span(origin.span).unwrap();
            let source = modules.sources[module];
            assert!(source[span.start..span.end].starts_with("box("));
            sources.push(module);
        }
    }
    sources.sort_unstable();
    assert_eq!(sources, ["base.bzi", "nested/child.bzi"]);
    let formatted =
        format_source_bzi(ENTRY, &ModelBudget::default(), &TextParseBudget::default()).unwrap();
    assert_eq!(
        template(&parse_at(&formatted, "nested/model.bzi", &mut modules).unwrap()),
        raw
    );
    parsed
        .compile(
            ENTRY,
            &ModelBudget::default(),
            &CompileOptions::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
}

#[test]
fn module_diagnostics_cover_cycles_escapes_forbidden_items_and_missing_exports() {
    let mut modules = MemoryModules {
        sources: [
            ("a.bzi", "bzi 1\nuse \"./b.bzi\" as b"),
            ("b.bzi", "bzi 1\nuse \"./a.bzi\" as a"),
            ("params.bzi", "bzi 1\nparam x: length = 1mm"),
            ("roots.bzi", "bzi 1\nroot { source: none }"),
            ("options.bzi", "bzi 1\noption chord_tol = 0.1mm"),
            ("override.bzi", "bzi 1\noverride x = 1"),
            ("sub.bzi", "bzi 1\nlet x = 1mm"),
            ("hidden.bzi", "bzi 1\nfn leak() -> length { parent }"),
        ]
        .into(),
        ..MemoryModules::default()
    };
    let cycle = parse_at("bzi 1\nuse \"./a.bzi\" as a", "main.bzi", &mut modules).unwrap_err();
    assert_eq!(cycle.code(), Some("bzi.module_cycle"));
    assert_eq!(cycle.module_id(), Some("b.bzi"));
    assert!(cycle.to_string().contains("a.bzi -> b.bzi -> a.bzi"));
    assert_eq!(cycle.position.unwrap().line, 2);
    for file in ["params", "roots", "options", "override"] {
        let error = parse_at(
            &format!("bzi 1\nuse \"./{file}.bzi\" as sub"),
            "main.bzi",
            &mut modules,
        )
        .unwrap_err();
        assert_eq!(error.code(), Some("bzi.module_forbidden_item"));
        assert_eq!(error.module_id(), Some(format!("{file}.bzi").as_str()));
    }
    for (source, expected) in [
        (r#"use "../sub.bzi" as sub"#, "bzi.module_path"),
        (r#"use "/sub.bzi" as sub"#, "bzi.module_path"),
        (r#"use "C:\\sub.bzi" as sub"#, "bzi.module_path"),
        (r#"use "./C:/sub.bzi" as sub"#, "bzi.module_path"),
        (r#"use "std/unknown" as sub"#, "bzi.module_path"),
        (
            r#"use "./sub.bzi" as sub; use "./a.bzi" as sub"#,
            "bzi.module_duplicate_alias",
        ),
        (
            r#"use "./sub.bzi" as sub; let x = sub.unknown"#,
            "bzi.module_missing_export",
        ),
        (
            r#"use "./sub.bzi" as sub; let x = sub.x()"#,
            "bzi.module_missing_export",
        ),
        (r#"use "./missing.bzi" as sub"#, "bzi.module_load"),
        (
            r#"use "./hidden.bzi" as hidden; param parent: length = 1mm"#,
            "bzi.unknown_binding",
        ),
    ] {
        let error = parse_at(&format!("bzi 1\n{source}"), "main.bzi", &mut modules).unwrap_err();
        assert_eq!(error.code(), Some(expected), "{source}\n{error}");
    }
    let error = parse_at(
        "bzi 1\nuse \"./model.bzi\" as self_import",
        "model.bzi",
        &mut modules,
    )
    .unwrap_err();
    assert!(error.to_string().contains("model.bzi -> model.bzi"));
}

#[test]
fn filesystem_resolver_uses_the_canonical_root_and_checks_symlinks() {
    use std::fs;
    let temp = TempModules::new();
    let root = temp.0.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("sub.bzi"), "bzi 1\nlet width = 2mm\n").unwrap();
    let source = "bzi 1\nuse \"./sub.bzi\" as sub\nbody = box(sub.width, 2mm, 3mm)\n";
    let limits = TextParseBudget::default();
    let budget = ModelBudget::default();
    let mut resolver = FsModuleResolver::new(&root);
    let parsed = parse_recipe_bzi_with_modules(
        source,
        &budget,
        &limits,
        &TemplateBudget::default(),
        &mut resolver,
    )
    .unwrap();
    assert_eq!(
        template(&parsed)["defs"]["body"]["size"],
        json!([0.002, 0.002, 0.003])
    );
    let report = check_recipe_bzi(
        source,
        &Default::default(),
        &budget,
        &limits,
        &TemplateBudget::default(),
        CsgControl::default(),
        &resolver,
    );
    assert!(report.passed(), "{:?}", report.diagnostics);
    #[cfg(unix)]
    {
        let outside = temp.0.join("outside.bzi");
        fs::write(&outside, "bzi 1\nlet secret = 1mm").unwrap();
        std::os::unix::fs::symlink(outside, root.join("escape.bzi")).unwrap();
        let error = parse_at(
            "bzi 1\nuse \"./escape.bzi\" as sub",
            "main.bzi",
            &mut resolver,
        )
        .unwrap_err();
        assert!(error.to_string().contains("escapes the filesystem root"));
    }
}

struct TempModules(std::path::PathBuf);

impl TempModules {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir()
            .join("agent-scratch/ephemeral")
            .join(format!("baozi-w7a-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempModules {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
