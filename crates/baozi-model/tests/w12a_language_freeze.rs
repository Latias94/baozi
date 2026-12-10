//! End-to-end coverage of the `.bzi 1` language freeze.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::f64::consts::PI;
use std::fmt::Write;

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::ParamValue;
use baozi_model::recipe::text::{
    ModuleResolver, ParsedBziRecipe, PathSegment, TextError, format_source_bzi,
    parse_bzi_cli_param_value, parse_bzi_param_declarations, parse_recipe_bzi,
    parse_recipe_bzi_with_modules_at,
};
use serde_json::{Value, json};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
}

fn template(parsed: &ParsedBziRecipe) -> Value {
    serde_json::from_str(&parsed.template_json).unwrap()
}

fn format(source: &str) -> String {
    let formatted = format_source_bzi(source, &Default::default(), &Default::default()).unwrap();
    assert_eq!(
        format_source_bzi(&formatted, &Default::default(), &Default::default()).unwrap(),
        formatted
    );
    formatted
}

#[test]
fn compound_dimensions_are_radian_consistent_through_recipe_slots() {
    let source = r#"bzi 1
fn spring_torque(k: rotational_stiffness, theta: angle) -> torque { k * theta }
fn damped_torque(c: qty<Nms/rad>, omega: angle / time) -> torque { c * omega }
fn properties(a: length * length, i: qty<kg*m^2>) -> { a: qty<m^2>, i: inertia } { { a: a, i: i } }
param stiffness_input: qty<Nm/rad> = 10 Nm/rad
param cross_section: length^2 = 4cm2 [0mm2..=1m2]
let a = properties(1m2, 1kg*m2)
let v: volume = 1m3
let p: pressure = 1MPa
let k: qty<N/m> = 10N/m
let k2: stiffness = 1N/mm
let c: damping = 3Ns/m
let r: rotational_stiffness = stiffness_input
let equivalent: torque * angle^-1 = r
let drive = spring_torque(equivalent, 90deg)
assert cross_section == 400mm2
assert a.a == 1m * 1m && a.i == 1kg_m2
assert 4g*mm2 == 4g_mm2
assert approx_eq(100mm2, 1cm2, 1e-18m2) && approx_eq(1000cm3, 0.001m3, 1e-18m3)
assert approx_eq(1000mm3, 1cm3, 1e-18m3) && v == 1m * a.a
assert p == 1000kPa && p == 1000000Pa
assert k == 10N / 1m && k2 == 1000N/m && c == 3N * 1s / 1m
let w: power = 2W
let e: energy = 2J
let lin: acceleration = 1m/s2
let rot: angular_acceleration = 1rad/s2
let extreme: qty<m^-128 * kg^127 * s^-128 * rad^127> = 0
let same: length^-128 * mass^127 * time^-128 * angle^127 = extreme
assert same == 0
assert w * 1s == e && lin * 1s == 1m/s && rot * 1s == 1rad/s
assert 1deg/s2 * 1s == 1deg/s
assert r * (180deg / pi) == 10 Nm
assert damped_torque(10 Nms/rad, 1 rad/s) == 10 Nm
assert 1 Nm/deg * 10deg == 10Nm && 1 Nms/deg * 10deg/s == 10Nm
assert (1 rad/s / 1 rad) * 2m == 2 m/s
assert sin(30deg + 30deg + 30deg) == 1.0 && cos(30deg * 3) == 0.0
body = box(10mm, 10mm, 10mm)
node { source: body, children: [
    node { source: body, joint: { name: hinge, kind: revolute,
        stiffness: r, damping: 10 Nms/rad,
        limits: { lower: 0deg, upper: 90deg, effort: drive, velocity: 1rad/s } } },
    node { source: body, joint: { name: slide, kind: prismatic, stiffness: k, damping: c } },
] }
"#;
    let original = template(&parse(source).unwrap());
    assert_eq!(template(&parse(&format(source)).unwrap()), original);
    let children = &original["roots"][0]["children"];
    let hinge = &children[0]["joint"];
    let expected = 10.0 * PI / 2.0;
    assert!((hinge["limits"]["effort"].as_f64().unwrap() / expected - 1.0).abs() < 1e-15);
    assert_eq!(hinge["limits"]["velocity"], 1.0);
    assert_eq!(hinge["stiffness"], 10.0);
    assert_eq!(hinge["damping"], 10.0);
    assert_eq!(children[1]["joint"]["stiffness"], 10.0);
    assert_eq!(children[1]["joint"]["damping"], 3.0);
    let budget = Default::default();
    let mut ledger = baozi_model::budget::ModelLedger::new(&budget);
    let declarations = parse_bzi_param_declarations(
        source,
        &mut ledger,
        &Default::default(),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(
        declarations["stiffness_input"].dimension_exponents,
        [2, 1, -2, -1]
    );
    assert_eq!(
        parse_bzi_cli_param_value(&declarations["cross_section"], "500 mm2", &mut ledger).unwrap(),
        ParamValue::Float(0.0005),
    );
    assert!(
        parse_bzi_cli_param_value(&declarations["cross_section"], "500 mm3", &mut ledger).is_err()
    );
    for ty in ["length^128", "qty<rad^-129>", "(length^127) * length"] {
        let invalid = format!("bzi 1\nlet x: {ty} = 0");
        assert_eq!(
            parse(&invalid).unwrap_err().code(),
            Some("bzi.dimension_overflow")
        );
    }
}

#[test]
fn parts_and_lets_carry_shapes_in_records_and_arrays() {
    let source = r#"bzi 1
part motor(d: length) -> { stator: shape, rotor: shape, mount: frame, axial_len: length } {
    let s: shape = box(d, d, 40mm)
    r = cylinder(d / 4, 40mm)
    let f = frame([0, 0, 20mm], +Z, +Y)
    { stator: s, rotor: r, mount: f, axial_len: 40mm }
}
part shapes(m: { stator: shape, rotor: shape, mount: frame, axial_len: length }) -> [shape] {
    [m.stator, m.rotor]
}
let m = motor(30mm)
let parts: [shape] = shapes(m)
let blank = parts[0]
combined = difference(blank, parts[1])
unioned = union(parts)
pocket = cut_on(m.stator, m.mount, rect(5mm, 5mm), 3mm)
spaced = parts[1] | translate(0, 0, m.axial_len + 5mm)
assert m.axial_len / 2 == 20mm
node { source: m.stator }
node { source: combined }
node { source: pocket }
node { source: spaced }
node { source: blank }
node { source: parts[1] }
node { source: unioned }
"#;
    let parsed = parse(source).unwrap();
    let recipe = template(&parsed);
    let stator = recipe["roots"][0]["source"].as_str().unwrap();
    assert_eq!(recipe["defs"][stator]["size"], json!([0.03, 0.03, 0.04]));
    assert_eq!(recipe["defs"]["combined"]["op"], "boolean");
    assert_eq!(recipe["defs"]["combined"]["left"], stator);
    assert_eq!(recipe["defs"]["unioned"]["left"], stator);
    assert_eq!(
        recipe["defs"]["unioned"]["right"],
        recipe["defs"]["combined"]["right"]
    );
    assert_eq!(recipe["roots"][4]["source"], stator);
    assert_eq!(
        recipe["roots"][5]["source"],
        recipe["defs"]["combined"]["right"]
    );
    assert_eq!(
        recipe["defs"]["spaced"]["transform"]["translate"],
        json!([0, 0, 0.045])
    );
    #[cfg(feature = "csg")]
    parsed
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    for definition in [
        "fn bad(x: { things: [shape] }) -> float { 1.0 }",
        "fn bad() -> [shape] { [] }",
        "fn bad() -> float { let x = { body: box(1mm,1mm,1mm) }; 1.0 }",
    ] {
        assert!(
            parse(&format!("bzi 1\n{definition}")).is_err(),
            "{definition}"
        );
    }
}

const GRIPPER: &str = r#"bzi 1
assembly gripper(open: length = 10mm) {
    texture checkerboard = checker { width: 2, height: 2, color_a: [0, 0, 0, 1], color_b: [1, 1, 1, 1], tiles: [1, 1] }
    material coating { base_color: [0.4, 0.5, 0.6, 1], density: 7800kg/m3, base_color_texture: { texture: checkerboard } }
    let palm = box(30mm, 30mm, 10mm) | paint(all, coating)
    jaw = box(5mm, 10mm, 20mm) | paint(all, coating)
    root { name: palm, source: palm, rigid_body: { kind: dynamic }, children: [
        node { name: jaw_l, source: jaw, translate: [open, 0, 0], rigid_body: { kind: dynamic },
            joint: { name: j_left, kind: prismatic, axis: [1, 0, 0], limits: { lower: 0mm, upper: 30mm } } },
        node { name: jaw_r, source: jaw, translate: [-open, 0, 0],
            rigid_body: { kind: dynamic, disable_collision_with: ["jaw_l"] },
            joint: { name: j_right, kind: prismatic, axis: [-1, 0, 0], mimic: { joint: "j_left", multiplier: -1.0, offset: 0mm } } }
    ] }
}
"#;

struct GripperModule;

impl ModuleResolver for GripperModule {
    fn load(&mut self, id: &str) -> Result<String, String> {
        if id == "gripper.bzi" {
            Ok(format(GRIPPER))
        } else {
            Err(format!("unexpected module {id}"))
        }
    }
}

#[test]
fn imported_grippers_keep_joints_and_collision_filters_instance_local() {
    let source = r#"bzi 1
use "./gripper.bzi" as g
body = box(80mm, 30mm, 10mm)
node { name: robot, source: body, rigid_body: { kind: static }, children: [
    node { assembly: g.gripper(15mm), prefix: "left_", translate: [40mm, 0, 0],
        joint: { name: left_mount, kind: fixed } },
    node { assembly: g.gripper(open = 20mm), prefix: "right_", translate: [-40mm, 0, 0],
        joint: { name: right_mount, kind: fixed } }
] }
node { assembly: g.gripper() }
"#;
    let source = format(source);
    let parsed = parse_recipe_bzi_with_modules_at(
        &source,
        "robot.bzi",
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &mut GripperModule,
    )
    .unwrap();
    let recipe = template(&parsed);
    assert_eq!(recipe["materials"].as_object().unwrap().len(), 1);
    let textures = recipe["textures"].as_object().unwrap();
    assert_eq!(textures.len(), 1);
    let coating = recipe["materials"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(
        coating["base_color_texture"]["texture"],
        textures.keys().next().unwrap().as_str()
    );
    assert_eq!(recipe["roots"][1]["name"], "assembly_0_palm");
    assert_eq!(
        recipe["roots"][1]["children"][0]["transform"]["translate"][0],
        0.01
    );
    let scene = parsed
        .compile(
            &source,
            &Default::default(),
            &Default::default(),
            &mut NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let robot = &scene[scene.roots[0]];
    assert_eq!(robot.children.len(), 2);
    let mut expected_pairs = Vec::new();
    for (i, (side, open, x)) in [("left", 0.015, 0.04), ("right", 0.02, -0.04)]
        .into_iter()
        .enumerate()
    {
        let palm = &scene[robot.children[i]];
        let authored = &recipe["roots"][0]["children"][i];
        assert_eq!(authored["name"], format!("{side}_palm"));
        assert_eq!(authored["transform"]["translate"][0], x);
        assert_eq!(authored["children"][0]["transform"]["translate"][0], open);
        assert_eq!(palm.joint.as_ref().unwrap().name, format!("{side}_mount"));
        let [l, r] = palm.children.as_slice() else {
            panic!("expected two jaws")
        };
        let left = scene[*l].joint.as_ref().unwrap();
        let right = scene[*r].joint.as_ref().unwrap();
        assert_eq!(left.name, format!("{side}_j_left"));
        assert_eq!(right.name, format!("{side}_j_right"));
        assert_eq!(right.mimic.as_ref().unwrap().joint, left.name);
        assert_eq!(right.mimic.as_ref().unwrap().multiplier, -1.0);
        assert_eq!(
            authored["children"][1]["rigid_body"]["disable_collision_with"],
            json!([format!("{side}_jaw_l")])
        );
        expected_pairs.push([*l, *r]);
    }
    let auto = &scene[scene.roots[1]];
    expected_pairs.push([auto.children[0], auto.children[1]]);
    assert_eq!(scene.collision_filter_pairs, expected_pairs);
    let span = parsed
        .source_map
        .get(&[
            PathSegment::Key("roots".into()),
            PathSegment::Index(0),
            PathSegment::Key("children".into()),
            PathSegment::Index(0),
            PathSegment::Key("name".into()),
        ])
        .unwrap()
        .span;
    let (module, local) = parsed.source_map.module_span(span).unwrap();
    assert_eq!(module, "gripper.bzi");
    assert_eq!(&format(GRIPPER)[local.start..local.end], "palm");
}

#[test]
fn assemblies_apply_caller_fields_to_single_roots_and_transform_multi_root_pivots() {
    let source = r#"bzi 1
body = box(10mm, 10mm, 10mm)
assembly single(width: qty<mm> = 4mm, height: length = width * 2) {
    let child = box(width, width, height)
    node { name: tip, source: child, rotate: [0, 0, 90deg] }
}
assembly pair() {
    roots [for i in 0..=1 { node { name: "marker_{i}", source: body } }]
}
node { name: base, source: body, children: [
    node { assembly: single(width = 3mm), attach: on_top, translate: [0, 0, 1mm] },
    node { assembly: pair(), transform: { translate: [-20mm, 0, 0], rotate: [0, 0, 45deg] } },
] }
root { assembly: pair() }
"#;
    let parsed = parse(source).unwrap();
    let recipe = template(&parsed);
    let single = &recipe["roots"][0]["children"][0];
    assert_eq!(single["name"], "assembly_0_tip");
    assert_eq!(single["transform"]["rotate_deg"], json!([0, 0, 90.0]));
    assert_eq!(single["transform"]["translate"], json!([0, 0, 0.001]));
    assert_eq!(single["attach"]["kind"], "on_top");
    let source_name = single["source"].as_str().unwrap();
    assert_eq!(
        recipe["defs"][source_name]["size"],
        json!([0.003, 0.003, 0.006])
    );
    let pivot = &recipe["roots"][0]["children"][1];
    assert!(pivot.get("source").is_none());
    assert_eq!(pivot["transform"]["translate"], json!([-0.02, 0, 0]));
    assert_eq!(pivot["children"][1]["name"], "assembly_1_marker_1");
    assert_eq!(
        recipe["roots"][1]["children"][1]["name"],
        "assembly_2_marker_1"
    );
    assert_eq!(template(&parse(&format(source)).unwrap()), recipe);
    for extra in ["attach: on_top", "joint: { name: anchor, kind: fixed }"] {
        let source = format!("{source}\nnode {{ assembly: pair(), {extra} }}");
        let error = parse(&source).unwrap_err();
        assert_eq!(error.code(), Some("bzi.assembly_roots"));
    }
}

#[test]
fn assemblies_reject_recursion_and_value_calls() {
    let recursive = r#"bzi 1
assembly outer() { node { assembly: inner() } }
assembly inner() { roots [node { assembly: outer() }] }
"#;
    assert_eq!(
        parse(recursive).unwrap_err().code(),
        Some("bzi.recursive_call")
    );

    let value_call = r#"bzi 1
assembly pivot() { node { name: center } }
let value = pivot()
"#;
    assert_eq!(
        parse(value_call).unwrap_err().code(),
        Some("bzi.assembly_placement")
    );
}

#[test]
fn nested_assemblies_resolve_references_at_the_enclosing_scope() {
    let source = r#"bzi 1
let body = box(10mm, 10mm, 10mm)
assembly finger() {
    node { name: tip, source: body, rigid_body: { kind: dynamic, mass: 10g, disable_collision_with: ["base"] },
        joint: { name: follower, kind: prismatic, mimic: { joint: "drive", offset: 0mm } } }
}
assembly tool() {
    node { name: housing, source: body, children: [
        node { name: motor, source: body, joint: { name: drive, kind: prismatic } },
        node { assembly: finger(), prefix: "finger_" },
    ] }
}
node { name: base, source: body, children: [
    node { "\u0061ssembly": tool(), "\u0070refix": "tool_" },
] }
"#;
    let recipe = template(&parse(source).unwrap());
    let children = &recipe["roots"][0]["children"][0]["children"];
    assert_eq!(children[0]["joint"]["name"], "tool_drive");
    assert_eq!(children[1]["name"], "tool_finger_tip");
    assert_eq!(children[1]["joint"]["name"], "tool_finger_follower");
    assert_eq!(children[1]["joint"]["mimic"]["joint"], "tool_drive");
    assert_eq!(
        children[1]["rigid_body"]["disable_collision_with"],
        json!(["base"])
    );
}

#[test]
fn zeros_ranges_and_escaped_braces_round_trip() {
    let source = r#"bzi 1
param x: length = 5mm [0mm..=10mm]
let grid = [[0, 10mm], [20mm, 0]]
let inferred = [[0, 0], [5mm, 8mm]]
let mixed = [0, 0.0, 5mm]
let records = [{ offset: 0 }, { offset: 2mm }]
fn choose(flag: bool) -> length {
    let y = if flag { 0 } else { 5mm }
    y
}
assert grid[0][0] == 0mm && grid[1][1] == 0mm
assert inferred[0][1] == 0mm && inferred[1][1] == 8mm
assert mixed[0] == 0mm && mixed[1] == 0mm
assert choose(true) == 0mm && choose(false) == 5mm && records[0].offset == 0mm
body = box(x, 10mm, 10mm)
for i in 0..=3 {
    node { name: "loop_{i}", source: body }
}
node { name: "M{4}_tol_{{±0.1}}", source: body }
for last in 9223372036854775807..=9223372036854775807 {
    node { name: "signed_{last}", source: body }
}
for last in 18446744073709551615..=18446744073709551615 {
    node { name: "unsigned_{last}", source: body }
}
"#;
    let original = template(&parse(source).unwrap());
    let formatted = format(source);
    assert!(formatted.contains("{{±0.1}}"));
    assert_eq!(template(&parse(&formatted).unwrap()), original);
    let roots = original["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 7);
    for (i, root) in roots[..4].iter().enumerate() {
        assert_eq!(root["name"], format!("loop_{i}"));
    }
    assert_eq!(roots[4]["name"], "M4_tol_{±0.1}");
    assert_eq!(roots[5]["name"], "signed_9223372036854775807");
    assert_eq!(roots[6]["name"], "unsigned_18446744073709551615");
    assert_eq!(original["params"]["x"]["min"], 0.0);
    assert_eq!(original["params"]["x"]["max"], 0.01);
    for name in ["stray }", "unclosed {"] {
        assert!(parse(&format!("bzi 1\nnode {{ name: \"{name}\" }}")).is_err());
    }
}

#[test]
fn inferred_full_turn_segments_form_a_divisible_chain() {
    let tolerance = 0.01;
    let mut source = format!("bzi 1\noption chord_tol = {tolerance}mm\n");
    for (i, needed) in [9, 13, 25, 49, 97, 193, 385, 769].into_iter().enumerate() {
        let radius = tolerance / (1.0 - (PI / (f64::from(needed) - 0.25)).cos());
        writeln!(source, "step{i} = cylinder({radius}mm, 10mm)").unwrap();
    }
    for (label, radius) in [("small", 10.35), ("large", 10.45)] {
        writeln!(source, "{label} = cylinder({radius}mm, 10mm)").unwrap();
    }
    let budget = baozi_model::ModelBudget::default().with_max_segments(2000);
    let recipe = template(
        &parse_recipe_bzi(&source, &budget, &Default::default(), &Default::default()).unwrap(),
    );
    let count = |name: &str| recipe["defs"][name]["segments"].as_u64().unwrap();
    let counts: Vec<_> = (0..8).map(|i| count(&format!("step{i}"))).collect();
    assert_eq!(counts, [12, 24, 48, 96, 192, 384, 768, 1536]);
    for (i, small) in counts.iter().enumerate() {
        assert_eq!(small % 12, 0);
        for large in &counts[i..] {
            assert_eq!(large % small, 0);
        }
    }
    assert_eq!(count("large") % count("small"), 0);
    assert_eq!(count("small") % 12, 0);
    let capped = budget.with_max_segments(399);
    let recipe = template(
        &parse_recipe_bzi(&source, &capped, &Default::default(), &Default::default()).unwrap(),
    );
    assert_eq!(recipe["defs"]["step7"]["segments"], 384);
}

#[test]
fn single_root_assembly_composes_caller_and_inner_transforms() {
    let source = r#"bzi 1
assembly inner_box() {
    let b = box(2mm, 10mm, 10mm)
    node { name: part_a, source: b, translate: [-10mm, 0mm, 0mm] }
}
node { assembly: inner_box(), prefix: "p_", translate: [-50mm, 0mm, 0mm] }
"#;
    let parsed = parse(source).unwrap();
    let recipe = template(&parsed);
    let pivot = &recipe["roots"][0];
    assert!(pivot.get("source").is_none());
    assert_eq!(pivot["transform"]["translate"], json!([-0.05, 0.0, 0.0]));
    let child = &pivot["children"][0];
    assert_eq!(child["name"], "p_part_a");
    assert_eq!(child["transform"]["translate"], json!([-0.01, 0.0, 0.0]));

    let compiled = baozi_model::compile_recipe(
        &parsed.resolved.recipe,
        &Default::default(),
        &baozi_model::CompileOptions::default(),
        &mut baozi_model::external::NoopAssetResolver,
        baozi_model::csg::CsgControl::default(),
    )
    .expect("compiled assembly");
    let scene = compiled.scene;
    let instance = &scene.mesh_instances[0];
    let mut world = scene[instance.node].transform.to_matrix();
    let mut cursor = scene[instance.node].parent;
    while let Some(parent) = cursor {
        world = scene[parent].transform.to_matrix() * world;
        cursor = scene[parent].parent;
    }
    let mesh = &scene[instance.mesh];
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for index in 0..mesh.primitives[0].positions.len() {
        let p = world.transform_point3_f64(mesh.primitives[0].positions.get_f64(index));
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
    }
    assert!((min_x - (-0.061)).abs() < 1e-6, "min_x={min_x}");
    assert!((max_x - (-0.059)).abs() < 1e-6, "max_x={max_x}");
}
