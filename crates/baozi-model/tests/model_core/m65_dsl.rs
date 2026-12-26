use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use baozi_core::{LogicalMesh, TopologyKind};
use baozi_model::csg::{BooleanOp, CsgControl, CsgEngineKind};
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    ParsedBziRecipe, TextError, TextParseBudget, parse_recipe_bzi, parse_recipe_bzi_with_params,
};
use baozi_model::recipe::{NodeDef, ParamValue, PathSpec, TemplateBudget, TransformDef};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelErrorKind, Recipe};

fn parse_result(source: &str) -> Result<ParsedBziRecipe, TextError> {
    let budget = ModelBudget::default();
    parse_recipe_bzi(
        source,
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
}

fn parse(source: &str) -> ParsedBziRecipe {
    parse_result(source).unwrap_or_else(|error| panic!("{error}\n{source}"))
}

fn with_params(source: &str, values: &[(&str, ParamValue)]) -> ParsedBziRecipe {
    let budget = ModelBudget::default();
    let overrides = values
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect::<BTreeMap<_, _>>();
    parse_recipe_bzi_with_params(
        source,
        &overrides,
        &budget,
        &TextParseBudget::for_model(&budget),
        &TemplateBudget::default(),
    )
    .unwrap_or_else(|error| panic!("{error}\n{source}"))
}

fn compile(source: &str, parsed: &ParsedBziRecipe) -> Result<CompiledModel, TextError> {
    parsed.compile(
        source,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

type Triangle = [[f64; 3]; 3];

fn triangles(mesh: &LogicalMesh) -> Vec<Triangle> {
    mesh.primitives
        .iter()
        .flat_map(|primitive| {
            assert_eq!(primitive.topology, TopologyKind::Triangles);
            (0..primitive.corner_count()).step_by(3).map(move |corner| {
                [0, 1, 2].map(|offset| {
                    primitive
                        .positions
                        .get_f64(primitive.vertex_index(corner + offset))
                })
            })
        })
        .collect()
}

fn vertical_hits(mesh: &[Triangle], x: f64, z: f64) -> Vec<f64> {
    let mut heights = Vec::new();
    for &[origin, second, third] in mesh {
        let ux = second[0] - origin[0];
        let uz = second[2] - origin[2];
        let vx = third[0] - origin[0];
        let vz = third[2] - origin[2];
        let det = ux * vz - uz * vx;
        if det.abs() < 1e-15 {
            continue;
        }
        let dx = x - origin[0];
        let dz = z - origin[2];
        let u = (dx * vz - dz * vx) / det;
        let v = (ux * dz - uz * dx) / det;
        if u >= -1e-10 && v >= -1e-10 && u + v <= 1.0 + 1e-10 {
            heights.push(origin[1] + u * (second[1] - origin[1]) + v * (third[1] - origin[1]));
        }
    }
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|first, second| (*first - *second).abs() < 1e-8);
    heights
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-8, "{actual} != {expected}");
}

const FLANGE: &str = r#"bzi 1
option up_axis = +Y
param bolt_count: uint = 5 [4..12]
param with_boss: bool = true

fn bolt_angle(index: uint, count: uint) -> angle {
    360deg * index / count
}
part bolt(index: uint, count: uint) -> shape {
    let polar = bolt_angle(index, count)
    cylinder(3mm, 30mm, 24) | translate(31mm * cos(polar), 0, 31mm * sin(polar))
}

plate = cylinder(45mm, 10mm, 64)
stock = union(plate, if with_boss { cylinder(14mm, 12mm, 32) | translate(0, 9mm, 0) })
flange = stock | difference(for index in 0..bolt_count {
    bolt(index, bolt_count)
})
root {source: flange}
override bolt_count = uint(6)
"#;

fn flange_holes(mesh: &[Triangle]) -> usize {
    const SAMPLES: usize = 720;
    let open: Vec<_> = (0..SAMPLES)
        .map(|sample| {
            let theta = TAU * (sample as f64 + 0.37) / SAMPLES as f64;
            vertical_hits(mesh, 0.031 * theta.cos(), 0.031 * theta.sin()).is_empty()
        })
        .collect();
    let mut holes = 0;
    for sample in 0..SAMPLES {
        if open[sample] && !open[(sample + SAMPLES - 1) % SAMPLES] {
            let width = (0..SAMPLES)
                .take_while(|offset| open[(sample + offset) % SAMPLES])
                .count();
            assert!((19..=24).contains(&width), "opening spans {width} rays");
            let theta = TAU * (sample as f64 + 0.37 + (width - 1) as f64 / 2.0) / SAMPLES as f64;
            for radius in [0.025, 0.037] {
                let hits = vertical_hits(mesh, radius * theta.cos(), radius * theta.sin());
                assert_eq!(hits.len(), 2, "opening must be bounded radially");
                near(hits[0], -0.005);
                near(hits[1], 0.005);
            }
            holes += 1;
        }
    }
    holes
}

#[test]
fn flange_typed_overrides_change_through_hole_count_and_boss_independently() {
    let six = parse(FLANGE);
    let eight = with_params(FLANGE, &[("bolt_count", ParamValue::Uint(8))]);
    let flat = with_params(
        FLANGE,
        &[
            ("bolt_count", ParamValue::Uint(8)),
            ("with_boss", ParamValue::Bool(false)),
        ],
    );
    assert_eq!(six.param_overrides["bolt_count"], ParamValue::Uint(6));
    assert_eq!(eight.param_overrides["bolt_count"], ParamValue::Uint(8));
    assert_eq!(flat.param_overrides["with_boss"], ParamValue::Bool(false));
    assert_ne!(six.template_json, eight.template_json);
    assert_ne!(eight.template_json, flat.template_json);
    for (parsed, count, boss_height) in [(six, 6, 0.010), (eight, 8, 0.010), (flat, 8, 0.0)] {
        assert_eq!(
            parsed.resolved.resolved_params["bolt_count"],
            ParamValue::Uint(count)
        );
        let result = compile(FLANGE, &parsed);
        if !baozi_model::has_csg_backend() {
            assert_eq!(
                result.unwrap_err().error.kind,
                ModelErrorKind::CsgBackendUnavailable
            );
            continue;
        }
        let model = result.unwrap();
        assert_eq!(model.scene.mesh_instances.len(), 1);
        let mesh = triangles(&model.scene[model.scene.mesh_instances[0].mesh]);
        assert_eq!(flange_holes(&mesh), usize::try_from(count).unwrap());
        for index in 0..count {
            let theta = TAU * index as f64 / count as f64;
            assert!(vertical_hits(&mesh, 0.031 * theta.cos(), 0.031 * theta.sin()).is_empty());
        }
        let plate = vertical_hits(&mesh, 0.0227, 0.0018);
        let boss = vertical_hits(&mesh, 0.0013, 0.0017);
        assert_eq!(plate.len(), 2);
        assert_eq!(boss.len(), 2);
        near(plate[1] - plate[0], 0.010);
        near(boss[0], plate[0]);
        near(boss[1] - plate[1], boss_height);
    }
}

#[test]
fn typed_profile_and_two_path_constructors_build_hollow_sweeps_inside_a_part() {
    let source = r#"bzi 1
fn section(hollow: bool) -> profile {
    let rim = [[-8mm,-8mm], [8mm,-8mm], [8mm,8mm], [-8mm,8mm]]
    let bore = [[-4mm,-4mm], [-4mm,4mm], [4mm,4mm], [4mm,-4mm]]
    profile {outer: rim, holes: if hollow { [bore] } else { [] }}
}
fn straight() -> path {
    path {points: [[0,0,0], [100mm,0,0]], closed: false, up_hint: [0,1,0], twist_deg: 15deg}
}
fn circuit() -> path {
    path {
        points: [[200mm,0,0], [300mm,0,0], [300mm,0,100mm], [200mm,0,100mm]],
        closed: true, up_hint: [0,1,0], twist_deg: 0deg
    }
}
part tubing(cross_section: profile, open_path: path, closed_path: path) -> shape {
    tube = sweep {profile: cross_section, path: open_path}
    ring = sweep {profile: cross_section, path: closed_path}
    group {children: [{source: tube}, {source: ring}]}
}
filled = extrude {profile: section(false), height: 2mm}
twin = tubing(section(true), straight(), circuit())
root {source: twin}
"#;
    let parsed = parse(source);
    let NodeDef::Extrude { profile, .. } = &parsed.recipe().defs["filled"] else {
        panic!("expected filled extrusion");
    };
    assert!(profile.holes.is_empty());
    let mut sweeps = 0;
    for def in parsed.recipe().defs.values() {
        if let NodeDef::Sweep { profile, path, .. } = def {
            let PathSpec::Polyline(path) = path else {
                panic!("expected a sampled polyline");
            };
            sweeps += 1;
            assert_eq!(profile.outer.len(), 4);
            assert_eq!(profile.holes.len(), 1);
            assert_eq!(profile.holes[0].len(), 4);
            assert_eq!(path.up_hint, Some([0.0, 1.0, 0.0]));
            assert_eq!(path.points.len(), if path.closed { 4 } else { 2 });
            assert_eq!(path.twist_deg, if path.closed { 0.0 } else { 15.0 });
        }
    }
    assert_eq!(sweeps, 2);
    let model = compile(source, &parsed).unwrap();
    assert_eq!(model.scene.mesh_instances.len(), 2);
    let open = &model.scene[model.scene.mesh_instances[0].mesh];
    let along_tube: Vec<_> = triangles(open)
        .into_iter()
        .map(|triangle| triangle.map(|[x, y, z]| [y, x, z]))
        .collect();
    assert!(vertical_hits(&along_tube, 0.0007, 0.0009).is_empty());
    let wall = vertical_hits(&along_tube, 0.0055, 0.0006);
    assert_eq!(wall.len(), 2);
    near(wall[0], 0.0);
    near(wall[1], 0.1);
    let closed = &model.scene[model.scene.mesh_instances[1].mesh];
    assert_eq!(triangles(closed).len(), 64);
}

#[test]
fn hygiene_distinguishes_authored_names_sibling_loop_sites_and_call_sites() {
    let source = r#"bzi 1
part caps() -> shape {
    k0_cap = box(10mm, 1mm, 1mm)
    for index in -1..1 {
        cap = box(20mm, 1mm, 1mm)
    }
    for index in -1..1 {
        cap = box(30mm, 1mm, 1mm)
    }
    k0_cap
}
first = caps()
second = caps()
roots [{source: first}, {source: second}]
"#;
    let parsed = parse(source);
    let recipe = parsed.recipe();
    for owner in ["first", "second"] {
        let mut local_box = 0;
        let mut sibling_sites = BTreeMap::<_, BTreeSet<_>>::new();
        for (name, def) in &recipe.defs {
            if !name.starts_with(&format!("{owner}.__s")) {
                continue;
            }
            let NodeDef::Box { size } = def else { continue };
            if size[0] == 0.010 {
                local_box += 1;
                assert!(!name.contains("..__l"), "{name}");
                continue;
            }
            let (site, iteration) = name
                .split("..")
                .find(|component| component.starts_with("__l"))
                .and_then(|component| component.rsplit_once('_'))
                .unwrap_or_else(|| panic!("missing loop path in {name}"));
            let siblings = sibling_sites.entry(site).or_default();
            assert!(siblings.insert(iteration), "{name}");
            assert!(size[0] == 0.020 || size[0] == 0.030, "{name}");
        }
        assert_eq!(local_box, 1, "{owner}");
        assert_eq!(sibling_sites.len(), 2, "{owner}");
        for iterations in sibling_sites.values() {
            assert_eq!(*iterations, BTreeSet::from(["m1", "0"]));
        }
    }
    let again = parse(source);
    assert_eq!(
        recipe.to_canonical_json().unwrap(),
        again.recipe().to_canonical_json().unwrap()
    );
    assert_eq!(recipe.digest().unwrap(), again.recipe().digest().unwrap());
    for body in [
        "let bad__name = 1",
        "fn bad__name() -> int { 1 }",
        "part bad__name() -> shape { box(1mm,1mm,1mm) }",
        "part bad() -> shape { bad__name = box(1mm,1mm,1mm); bad__name }",
        "part bad() -> shape { material bad__name {}; box(1mm,1mm,1mm) }",
    ] {
        assert!(parse_result(&format!("bzi 1\n{body}")).is_err(), "{body}");
    }
}

#[test]
fn two_hundred_part_instantiations_share_the_exact_same_private_material() {
    let source = r#"bzi 1
part coated(blank: shape, tone: float) -> shape {
    material coat {base_color: [tone, 0.25, 0.5, 1]}
    blank | paint(all, coat)
}
blank = box(1mm, 1mm, 1mm)
for index in 0..200 {
    unit_{index} = coated(blank, 0.125)
}
"#;
    let parsed = parse(source);
    let recipe = parsed.recipe();
    assert_eq!(recipe.materials.len(), 1);
    let (name, material) = recipe.materials.first_key_value().unwrap();
    let hash = name.strip_prefix("~__mat__coated__coat__").unwrap();
    assert_eq!(hash.len(), 8);
    assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(material.base_color, [0.125, 0.25, 0.5, 1.0]);
    let references: Vec<_> = recipe
        .defs
        .values()
        .filter_map(|def| match def {
            NodeDef::PaintMaterial { material, .. } => Some(material),
            _ => None,
        })
        .collect();
    assert_eq!(references, vec![name; 200]);
    for index in 0..200 {
        assert!(recipe.defs.contains_key(&format!("unit_{index}")));
    }

    let extended = parse(&format!("{source}\nother = coated(blank, 0.75)"));
    let materials = &extended.recipe().materials;
    assert_eq!(materials.len(), 2);
    assert_eq!(&materials[name], material);
    assert!(
        materials
            .values()
            .any(|material| material.base_color == [0.75, 0.25, 0.5, 1.0])
    );
    let collision = format!("{source}\nmaterial \"{name}\" {{base_color: [0,0,0,1]}}");
    assert!(parse_result(&collision).unwrap_err().span.is_some());
}

#[test]
fn conditional_private_material_does_not_shift_authored_numeric_face_hits() {
    let source = r#"bzi 1
param include_private: bool = false
material "é" {base_color: [1,0,0,1]}
material "雪" {base_color: [0,1,0,1]}
part ornament() -> shape {
    material coat {base_color: [0,0,1,1]}
    box(5mm, 5mm, 5mm) | paint(all, coat)
}
blank = box(10mm, 10mm, 10mm)
top = paint(blank, {facing: {dir: [0,1,0], angle_tol_deg: 1deg}}, "é")
selected = paint_material {source: top, selector: {material: 1}, material: "雪", assertion: {exact_count: 1}}
root {source: selected}
if include_private {
    extra = ornament()
    root {source: extra, transform: {translate: [20mm,0,0]}}
}
"#;
    for enabled in [false, true] {
        let parsed = with_params(source, &[("include_private", ParamValue::Bool(enabled))]);
        let names: Vec<_> = parsed
            .recipe()
            .materials
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(names.len(), if enabled { 3 } else { 2 });
        if enabled {
            assert!(names[0].starts_with("~__mat__"), "{names:?}");
        }
        let model = compile(source, &parsed).unwrap();
        assert_eq!(
            model.scene.mesh_instances.len(),
            if enabled { 2 } else { 1 }
        );
        let mesh = &model.scene[model.scene.mesh_instances[0].mesh];
        let mut painted = 0;
        for primitive in &mesh.primitives {
            let name = primitive
                .material
                .and_then(|id| model.scene[id].name.as_deref());
            assert_ne!(name, Some("é"), "the selected face must be repainted");
            if name == Some("雪") {
                painted += primitive.corner_count() / 3;
            }
        }
        assert_eq!(painted, 2, "exactly one quad should change material");
    }
    let forbidden = r#"bzi 1
part invalid() -> shape {
    material coat {}
    box(1mm,1mm,1mm) | paint({material: 1}, coat)
}
out = invalid()
"#;
    assert!(parse_result(forbidden).is_err());
}

#[test]
fn differences_require_a_scalar_base_and_public_zero_cutter_aliases_are_explicit() {
    const BASE: &str = "bzi 1\nbase = box(2mm,2mm,2mm)\nlid = box(1mm,1mm,1mm)\n";
    let parsed = parse(&format!(
        "{BASE}out = difference(base, [])\nconditional = difference(if true {{base}} else{{lid}}, [])"
    ));
    assert_eq!(parsed.recipe().defs.len(), 4);
    for name in ["out", "conditional"] {
        let NodeDef::Transform { source, transform } = &parsed.recipe().defs[name] else {
            panic!("expected explicit identity for {name}");
        };
        assert_eq!(source, "base");
        assert_eq!(*transform, TransformDef::default());
    }
    for expression in [
        "difference(if false { lid }, base)",
        "difference(if true { lid }, base)",
        "difference([base], lid)",
        "difference(base, [[lid]])",
        "union([])",
        "intersect(if false { lid })",
    ] {
        let error = parse_result(&format!("{BASE}out = {expression}")).unwrap_err();
        assert!(error.span.is_some(), "{expression}: {error}");
    }
}

#[test]
fn boolean_sugar_flattens_once_and_forwards_engine_through_each_left_fold() {
    for (operation, op, arguments, expected_right) in [
        (
            "union",
            BooleanOp::Union,
            "[a,b], if true { c }",
            ["b", "c"],
        ),
        ("intersect", BooleanOp::Intersection, "a, [b,c]", ["b", "c"]),
        (
            "difference",
            BooleanOp::Difference,
            "a, for index in 0..1 { let ok = index == 0; assert ok; b, c }",
            ["b", "c"],
        ),
    ] {
        let parsed = parse(&format!(
            "bzi 1\na = box(3mm,3mm,3mm)\nb = box(2mm,2mm,2mm)\nc = box(1mm,1mm,1mm)\nout = {operation}({arguments}, engine: exact)"
        ));
        let mut name = "out";
        for expected in expected_right.into_iter().rev() {
            let NodeDef::Boolean {
                left,
                right,
                op: actual_op,
                engine,
            } = &parsed.recipe().defs[name]
            else {
                panic!("expected {operation} at {name}");
            };
            assert_eq!(*engine, Some(CsgEngineKind::Exact));
            assert_eq!(*actual_op, op);
            assert_eq!(right, expected);
            name = left;
        }
        assert_eq!(name, "a");
    }
}

#[test]
fn m6_contextual_keywords_suffixes_and_pipes_keep_canonical_identity() {
    let source = r#"bzi 1
option up_axis = +Y
param w: float = 80mm [80mm..300mm]
param n: uint = 1
[0..1]
param "x-y"
{type: string, default: z}
params
{two: {type: uint, default: 1}}
override two = uint
(2)
name = a
else = box(1,1,1)
for i in 0..1 { p = box
(1,1,1) }
for i in 0..1 { part{i} = box(1,1,1) }
for if in 1..2 { b = box([if,if,if]) }
for i in 0..2 { part_{i} = box($w, 1, 1) |
    mirror(x) }
for ix in -1..2 {
    signed_{ix} = box
        {size: [1,1,1]}
}
for wide in 9223372036854775808..9223372036854775809 {
    wide_{wide} = box(1,1,1)
}
trailing = box(1,1,1) |
    mirror(y)
leading = box(1,1,1)
// trivia before the leading pipe
    | mirror(y)
"#;
    let parsed = parse(source);
    let expected = Recipe::from_json_bounded(
        br#"{"schema_version":1,"name":"a","defs":{
            "else":{"op":"box","size":[1,1,1]},
            "p":{"op":"box","size":[1,1,1]},
            "part0":{"op":"box","size":[1,1,1]},
            "b":{"op":"box","size":[1,1,1]},
            "part_0.__pipe_0":{"op":"box","size":[0.08,1,1]},
            "part_0":{"op":"mirror","source":"part_0.__pipe_0","axis":"x"},
            "part_1.__pipe_0":{"op":"box","size":[0.08,1,1]},
            "part_1":{"op":"mirror","source":"part_1.__pipe_0","axis":"x"},
            "signed_-1":{"op":"box","size":[1,1,1]},
            "signed_0":{"op":"box","size":[1,1,1]},
            "signed_1":{"op":"box","size":[1,1,1]},
            "wide_9223372036854775808":{"op":"box","size":[1,1,1]},
            "trailing.__pipe_0":{"op":"box","size":[1,1,1]},
            "trailing":{"op":"mirror","source":"trailing.__pipe_0","axis":"y"},
            "leading.__pipe_0":{"op":"box","size":[1,1,1]},
            "leading":{"op":"mirror","source":"leading.__pipe_0","axis":"y"}
        }}"#,
        &ModelBudget::default(),
    )
    .unwrap();
    assert_eq!(
        parsed.recipe().to_canonical_json().unwrap(),
        expected.to_canonical_json().unwrap()
    );
    assert_eq!(
        parsed.recipe().digest().unwrap(),
        expected.digest().unwrap()
    );
    let values = &parsed.resolved.resolved_params;
    assert_eq!(values["n"], ParamValue::Uint(1));
    assert_eq!(values["x-y"], ParamValue::String("z".into()));
    assert_eq!(values["two"], ParamValue::Uint(2));
    assert_eq!(
        parse_result("bzi 1\nfor ix in -9223372036854775808..9223372036854775807 {}")
            .unwrap_err()
            .error
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    assert!(parse_result("bzi 1\nfor i in 0..1 {name = i}").is_err());
}

#[test]
fn version_first_and_scientific_overrides_preserve_all_float_bits() {
    assert!(parse("bzi 1").recipe().defs.is_empty());
    assert!(
        parse("\u{feff}# leading\r\n// more\r\nbzi 1")
            .recipe()
            .defs
            .is_empty()
    );
    assert_eq!(
        parse_result("\u{feff}// comment\nbzi 99\n🚀 @ ?")
            .unwrap_err()
            .error
            .kind,
        ModelErrorKind::UnsupportedSchemaVersion
    );
    for (kind, initial) in [("float", "0.0"), ("length", "0m"), ("angle", "0deg")] {
        for (literal, bits) in [("5e-324", 1), ("-0.0", 1_u64 << 63)] {
            let parsed = parse(&format!(
                "bzi 1\nparam gap: {kind} = {initial}\noverride gap = float({literal})"
            ));
            for value in [
                &parsed.param_overrides["gap"],
                &parsed.resolved.resolved_params["gap"],
            ] {
                let ParamValue::Float(value) = value else {
                    panic!("expected {kind} to be Float-backed");
                };
                assert_eq!(value.to_bits(), bits, "{kind} / {literal}");
            }
        }
    }
    assert!(parse_result("bzi 1\nparam gap: length = 0m\noverride gap = float(1e-400)").is_err());
}

#[test]
fn natural_values_and_legacy_slots_remain_separate() {
    let source = r#"bzi 1
param w: float = 80mm [80mm..300mm]
fn longer(width: length) -> length {
    let base = sqrt(width * width)
    (base + 20mm)
}
let width = longer(w)
let height: [length; 1] = [if false { 10mm } else{20mm} + 30mm]
let zero: [length; 3] = [0,0,0]
assert true || (1.0 / 0.0 > 0.0)
block = box($w, width, height[0]) | translate(zero) | rotate_x(-1e-14deg)
legacy = box($ # ignored right paren )
    (1m + // ignored right paren )
    1m), 1, 1)
"#;
    let parsed = parse(source);
    let NodeDef::Transform { transform, .. } = &parsed.recipe().defs["block"] else {
        panic!("expected rotation");
    };
    assert_eq!(transform.rotate_deg[0].to_bits(), (-1e-14_f64).to_bits());
    let mut boxes = parsed.recipe().defs.values().filter_map(|node| match node {
        NodeDef::Box { size } => Some(size),
        _ => None,
    });
    assert!(boxes.clone().any(|size| {
        (size[0] - 0.080).abs() < 1e-12
            && (size[1] - 0.100).abs() < 1e-12
            && (size[2] - 0.050).abs() < 1e-12
    }));
    assert!(boxes.any(|size| *size == [2.0, 1.0, 1.0]));
    for body in [
        "param w: length = 1m\nlet bad = $w + 1m",
        "param s: string = a\nparam other {type: string, default: b, description: $s}",
        "fn narrow(values: [length]) -> [length; 3] { values }",
        "fn geometry(values: [shape; 1]) -> int { 1 }",
        "let bad = 10mm + 1",
        "let bad = sin(30deg)\nblock = box(bad, 1m, 1m)",
        "fn ambiguous() -> length {\n1m\n- 2m\n}",
        "fn ambiguous() -> length {\n1m\n(2m)\n}",
        "param end: uint = 2\nfor index in -1..end {}",
    ] {
        assert!(parse_result(&format!("bzi 1\n{body}")).is_err(), "{body}");
    }
}

#[test]
fn bevel_edges_calls_match_the_record_and_recipe_v1() {
    for (segments, direct, piped) in [
        (
            1,
            "bevel_edges(body, convex, 3mm)",
            "body | bevel_edges(convex, 3mm)",
        ),
        (
            4,
            "bevel_edges(body, convex, 3mm, 4)",
            "body | bevel_edges(convex, 3mm, 4)",
        ),
    ] {
        let json = serde_json::json!({
            "schema_version": 1,
            "defs": {
                "body": {"op": "box", "size": [1, 1, 1]},
                "out": {"op": "bevel_edges", "source": "body", "selector": "convex",
                        "width": 0.003, "segments": segments}
            },
            "roots": [{"source": "out"}]
        });
        let expected =
            Recipe::from_json_bounded(json.to_string().as_bytes(), &ModelBudget::default())
                .unwrap();
        let canonical = expected.to_canonical_json().unwrap();
        let digest = expected.digest().unwrap();
        let record = format!(
            "bevel_edges {{source: body, selector: convex, width: 3mm, segments: {segments}}}"
        );
        for call in [record.as_str(), direct, piped] {
            let parsed = parse(&format!(
                "bzi 1\noption up_axis = +Y\nbody = box(1m, 1m, 1m)\nout = {call}\nroot {{source: out}}\n"
            ));
            assert_eq!(
                parsed.recipe().to_canonical_json().unwrap(),
                canonical,
                "{call}"
            );
            assert_eq!(parsed.recipe().digest().unwrap(), digest, "{call}");
        }
    }
}

#[test]
fn flattened_records_and_socket_pipes_lower_to_canonical_nodes() {
    let parsed = parse(
        r#"bzi 1
base = box(10mm,10mm,10mm)
cap = box(4mm,4mm,4mm)
flat = transform {source: base, translate: [2mm,0,0], scale: [2,3,4], rotate_deg: [0,0,90deg]}
twisted = deform {source: base, kind: twist, axis: y, angle_deg: 5deg, segments: 2}
top = base | place_on_top(cap, 2mm)
mounted = base | attach_socket {target_socket: anchor(top_center), child: cap, child_socket: anchor(bottom_center)}
root {source: flat, translate: [0,3mm,0]}
"#,
    );
    let defs = &parsed.recipe().defs;
    let NodeDef::Transform { source, transform } = &defs["flat"] else {
        panic!("expected flattened transform");
    };
    assert_eq!(source, "base");
    assert_eq!(transform.translate, [0.002, 0.0, 0.0]);
    assert_eq!(transform.scale, [2.0, 3.0, 4.0]);
    assert_eq!(transform.rotate_deg, [0.0, 0.0, 90.0]);
    assert!(matches!(defs["twisted"], NodeDef::Deform { .. }));
    let NodeDef::PlaceOnTop {
        target, child, gap, ..
    } = &defs["top"]
    else {
        panic!("expected place_on_top pipe");
    };
    assert_eq!(
        (target.as_str(), child.as_str(), *gap),
        ("base", "cap", 0.002)
    );
    let NodeDef::AttachSocket { target, child, .. } = &defs["mounted"] else {
        panic!("expected attach_socket pipe");
    };
    assert_eq!((target.as_str(), child.as_str()), ("base", "cap"));
    assert_eq!(
        parsed.recipe().roots[0].transform.translate,
        [0.0, 0.003, 0.0]
    );
    assert!(
        parse_result("bzi 1\nout = transform {source: base, scale: [1,1,1], transform: {}}")
            .is_err()
    );
}
