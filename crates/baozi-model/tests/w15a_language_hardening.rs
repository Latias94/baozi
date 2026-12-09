//! End-to-end checks for BZI dimension guards, modules, and authoring forms.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use baozi_model::csg::CsgControl;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, SourceResolver, TextCheckReport, TextDiagnosticSeverity,
    TextError, check_recipe_bzi, format_source_bzi, parse_recipe_bzi,
    parse_recipe_bzi_with_control,
};
use baozi_model::{ModelError, Recipe};
use serde_json::{Value, json};

fn parse(source: &str) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
}

fn check(source: &str, resolver: &dyn SourceResolver) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        resolver,
    )
}

fn template(parsed: &ParsedBziRecipe) -> Value {
    serde_json::from_str(&parsed.template_json).unwrap()
}

#[test]
fn radians_bridge_rotational_dynamics_with_exact_si_values() {
    let source = r#"bzi 1
let I: inertia = 2kg*m2
let alpha: angular_acceleration = 3rad/s2
let omega: angular_speed = 4rad/s
let tau: torque = I * (alpha / 1rad)
let P: power = tau * (omega / 1rad)
let rim: speed = (omega / 1rad) * 2m
assert tau == 6Nm && P == 24W && rim == 8m/s
body = box(1m, 1m, 1m)
node { source: body, children: [node { source: body, joint: {
    name: shaft, kind: revolute, limits: { lower: 0deg, upper: 1rad, effort: tau, velocity: omega }
} }] }
"#;
    let limits = &template(&parse(source).unwrap())["roots"][0]["children"][0]["joint"]["limits"];
    assert_eq!(limits["effort"], 6.0);
    assert_eq!(limits["velocity"], 4.0);

    for (bad, line) in [
        (source.replace("(alpha / 1rad)", "alpha"), 5),
        (source.replace("(omega / 1rad)", "omega"), 6),
        ("bzi 1\nlet theta: angle^2 = 1.0".to_owned(), 2),
    ] {
        let error = parse(&bad).unwrap_err();
        assert_eq!(error.code(), Some("bzi.dimension_mismatch"), "{error}");
        assert_eq!(error.position.unwrap().line, line, "{error}");
        assert!(error.error.message.contains("1rad"), "{error}");
        let report = check(&bad, &NullResolver);
        assert!(report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "bzi.dimension_mismatch" && diagnostic.message.contains("1rad")
        }));
    }
}

#[test]
fn dimension_type_division_requires_explicit_grouping() {
    for (ty, operator) in [("qty<kg / m * m2>", "*"), ("force / length / time", "/")] {
        let source = format!("bzi 1\nlet x: {ty} = 0");
        let error = parse(&source).unwrap_err();
        assert_eq!(
            error.code(),
            Some("bzi.ambiguous_dimension_type"),
            "{error}"
        );
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], operator);
        assert!(error.error.message.contains("parentheses"), "{error}");
        assert!(error.error.message.contains("negative exponent"), "{error}");
    }
    parse(
        r#"bzi 1
let density_type: qty<kg / (m * m2)> = 2kg/m3
let damping_type: qty<kg * m^-1 * s^-1> = 1kg / (1m * 1s)
let quotient_type: (force / length) / time = 1N / 1m / 1s
assert density_type == 2kg/m3 && damping_type * 1m * 1s == 1kg
"#,
    )
    .unwrap();
}

#[test]
fn mixed_division_and_multiplication_warn_only_for_ungrouped_quantities() {
    let source = r#"bzi 1
let span = 2m
let a = 10kg / span * 3m
let b = (10kg / span) * 3m
let c = 10kg / (span * 3m)
let d = 10.0 / 2.0 * 3.0
let e = 10kg / 2.0 * 3.0
let f = (10kg) / span * 2.0
let g = 10kg / 2.0 * span
"#;
    let report = check(source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let warnings: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|item| item.code == "bzi.ambiguous_division_chain")
        .collect();
    assert_eq!(
        warnings
            .iter()
            .map(|warning| warning.location.unwrap().line)
            .collect::<Vec<_>>(),
        [3, 8, 9]
    );
    assert!(warnings.iter().all(|warning| {
        warning.severity == TextDiagnosticSeverity::Warning
            && warning
                .hint
                .as_deref()
                .is_some_and(|hint| hint.contains("(a / b) * c") && hint.contains("a / (b * c)"))
    }));
    parse(source).unwrap();
}

#[test]
fn formatter_keeps_quantity_types_tight_and_idempotent() {
    let source = r#"bzi 1
let rho: qty < kg/m^3 > = 2kg/m3
fn f(x:qty<kg*m^2>, a:qty<rad/s^2>) -> qty < N*m > { x * a / 1rad }
let angular_impulse: qty< (N*m*s)/rad > = 1Nm * 1s / 1rad
let stiffness: qty < N/m > = 1N / 1m
let torque_per_angle: qty < (N*m)/rad > = 1Nm / 1rad
fn torque_from_inertia_and_angular_acceleration_with_an_explicit_dimension(
    x: qty<kg*m^2>, a: qty<rad/s^2>) -> qty<
    N*m> { f(x, a) }
let qty = 2
assert qty<3 && qty>1
"#;
    let format = |text| format_source_bzi(text, &Default::default(), &Default::default()).unwrap();
    let output = format(source);
    for expected in [
        "let rho: qty<kg / m^3> = 2kg/m3",
        "fn f(x: qty<kg * m^2>, a: qty<rad / s^2>) -> qty<N * m>",
        "let angular_impulse: qty<(N * m * s) / rad>",
        "let stiffness: qty<N / m>",
        "let torque_per_angle: qty<(N * m) / rad>",
        "assert qty < 3 && qty > 1",
    ] {
        assert!(output.contains(expected), "missing {expected:?}\n{output}");
    }
    assert!(!output.contains("qty<\n"), "{output}");
    assert_eq!(format(&output), output);
    assert_eq!(
        template(&parse(&output).unwrap()),
        template(&parse(source).unwrap())
    );
}

#[test]
fn bindings_fix_zero_to_float_and_keep_geometry_out_of_scene_roots() {
    let invalid = "bzi 1\nlet z = 0; let a = z + 5mm; let b = z + 3kg;";
    let report = check(invalid, &NullResolver);
    let mismatches: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == TextDiagnosticSeverity::Error)
        .collect();
    assert_eq!(mismatches.len(), 2, "{report:?}");
    assert!(mismatches.iter().all(|diagnostic| {
        diagnostic.code == "bzi.dimension_mismatch" && diagnostic.message.contains("float")
    }));
    let parsed = parse(
        r#"bzi 1
fn as_float(x: float) -> float { x }
let z = 0
assert as_float(z) == 0.0
let constrained = [0, 5mm]
assert constrained[0] == 0mm
let unplaced = box(1m, 1m, 1m)
let visible = box(2m, 1m, 1m)
node { source: visible }
"#,
    )
    .unwrap();
    assert_eq!(parsed.recipe().roots.len(), 1);
    for declarations in [
        "let x = 1\nx = box(1m, 1m, 1m)",
        "x = box(1m, 1m, 1m)\nlet x = 1",
    ] {
        let error = parse(&format!("bzi 1\n{declarations}")).unwrap_err();
        assert_eq!(error.code(), Some("bzi.duplicate_binding"), "{error}");
        assert_eq!(error.position.unwrap().line, 3);
    }
}

#[test]
fn a_bound_zero_vector_in_a_length_slot_has_a_unit_hint() {
    let source = "bzi 1\nlet z = [0, 0, 0]\nnode { translate: z }\n";
    let report = check(source, &NullResolver);
    let error = report
        .diagnostics
        .iter()
        .find(|item| item.severity == TextDiagnosticSeverity::Error)
        .unwrap();
    assert_eq!(error.code, "bzi.type_mismatch");
    assert_eq!(error.location.unwrap().line, 3);
    assert!(
        error
            .hint
            .as_deref()
            .is_some_and(|hint| hint.contains("[0mm, 0mm, 0mm]"))
    );
    assert!(
        check(
            &source.replace("[0, 0, 0]", "[0mm, 0mm, 0mm]"),
            &NullResolver
        )
        .passed()
    );

    let nonzero = check(&source.replace("[0, 0, 0]", "[1, 2, 3]"), &NullResolver);
    assert!(!nonzero.passed());
    assert!(nonzero.diagnostics.iter().all(|item| item.hint.is_none()));
}

struct UtilityModules {
    dependency: &'static str,
}

impl SourceResolver for UtilityModules {
    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        Ok(match id {
            "utility.bzi" => Some(
                "bzi 1\nuse \"./dependency.bzi\" as dep\noption up_axis = agnostic\n\
                 let width = dep.width\nassert width == 5mm, \"utility width\"\n",
            ),
            "dependency.bzi" => Some(self.dependency),
            _ => None,
        }
        .map(str::to_owned))
    }
}

#[test]
fn modules_check_assertions_in_dependency_order_under_both_root_axes() {
    let source = r#"bzi 1
option up_axis = +Y
use "std/fasteners" as fast
use "std/profiles" as profiles
use "./utility.bzi" as util
assert fast.bolt_clearance(3.0) == 3.4mm
let outline = profiles.mounting_tab(util.width * 4, 20mm, 1mm)
body = extrude(outline, util.width)
root { source: body }
"#;
    let modules = UtilityModules {
        dependency: "bzi 1\nlet width = 5mm\nassert width > 0mm, \"dependency width\"\n",
    };
    for (source, axis) in [
        (source.to_owned(), "pos_y"),
        (source.replace("+Y", "+Z"), "pos_z"),
    ] {
        let report = check(&source, &modules);
        assert!(
            report.passed() && report.lowered_digest.is_some(),
            "{report:?}"
        );
        let parsed = parse_recipe_bzi_with_control(
            &source,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            CsgControl::default(),
            &modules,
        )
        .unwrap();
        assert_eq!(template(&parsed)["up_axis"], axis);
    }
    let modules = UtilityModules {
        dependency: "bzi 1\nlet width = 1mm\nassert width == 5mm, \"dependency width\"\n",
    };
    let report = check(source, &modules);
    assert!(!report.passed() && report.lowered_digest.is_none());
    assert!(
        report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "bzi.assertion_failed"
                && diagnostic.message.contains("dependency.bzi:3:8")
                && diagnostic.message.contains("dependency width")
        }),
        "{report:?}"
    );
    let error = parse("bzi 1\noption up_axis = agnostic").unwrap_err();
    assert_eq!(error.code(), Some("bzi.invalid_option"));
    assert_eq!(
        error.error.message,
        "option up_axis = agnostic is only valid in imported modules, not entry files (entry files must use +Z or +Y)"
    );
}

#[test]
fn place_on_top_requires_a_world_axis_in_agnostic_modules() {
    struct MountModule(String);

    impl SourceResolver for MountModule {
        fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
            Ok((id == "mount.bzi").then(|| self.0.clone()))
        }
    }

    for expression in [
        "place_on_top(base, cap, 1mm)",
        "base | place_on_top(cap, 1mm)",
        "place_on_top { target: base, child: cap, gap: 1mm }",
    ] {
        let module = |axis| {
            MountModule(format!(
                "bzi 1\noption up_axis = {axis}\npart stack() -> shape {{\n    base = box(10mm, 10mm, 10mm)\n    cap = box(4mm, 4mm, 4mm)\n    {expression}\n}}\n"
            ))
        };
        let entry = "bzi 1\nuse \"./mount.bzi\" as mount\n";
        let report = check(entry, &module("agnostic"));
        assert!(!report.passed(), "{report:?}");
        assert!(
            report.diagnostics.iter().any(|item| {
                item.code == "bzi.agnostic_world_axis_op"
                    && item.severity == TextDiagnosticSeverity::Error
                    && item.message.starts_with("mount.bzi:6:")
                    && item.message.contains("attach_socket")
            }),
            "{report:?}"
        );
        for axis in ["+Y", "+Z"] {
            let source =
                format!("{entry}option up_axis = {axis}\nnode {{ source: mount.stack() }}\n");
            let parsed = parse_recipe_bzi_with_control(
                &source,
                &Default::default(),
                &Default::default(),
                &Default::default(),
                CsgControl::default(),
                &module(axis),
            )
            .unwrap();
            let compiled = parsed
                .compile(
                    &source,
                    &Default::default(),
                    &Default::default(),
                    &mut baozi_model::external::NoopAssetResolver,
                    CsgControl::default(),
                )
                .unwrap();
            assert_eq!(compiled.scene.mesh_instances.len(), 2);
        }
    }
}

const ASSEMBLY: &str = r#"bzi 1
body = box(1m, 1m, 1m)
assembly hand() {
    node { name: finger, source: body, children: [
        node { name: motor, source: body, joint: { name: drive, kind: prismatic } },
        node { name: pad, source: body,
            rigid_body: { kind: dynamic, disable_collision_with: ["finger", "base"] },
            joint: { name: follower, kind: prismatic, mimic: { joint: "ext_drive" } } },
    ] }
}
node { name: base, source: body, children: [
    node { assembly: hand(), prefix: "left_" },
    node { name: ext_motor, source: body, joint: { name: ext_drive, kind: prismatic } },
] }
"#;

#[test]
fn assembly_names_are_unique_and_references_keep_their_scope() {
    let recipe = template(&parse(ASSEMBLY).unwrap());
    let pad = &recipe["roots"][0]["children"][0]["children"][1];
    assert_eq!(
        pad["rigid_body"]["disable_collision_with"],
        json!(["left_finger", "base"])
    );
    assert_eq!(pad["joint"]["mimic"]["joint"], "ext_drive");

    for prefix in ["left-1.", "1left", "left side", "é_"] {
        let source = ASSEMBLY.replace("left_", prefix);
        let error = parse(&source).unwrap_err();
        assert_eq!(error.code(), Some("bzi.invalid_assembly_prefix"), "{error}");
        assert!(error.error.message.contains("[A-Za-z_][A-Za-z0-9_]*"));
    }
    for (field, name, source) in [
        (
            "node",
            "left_finger",
            ASSEMBLY.replace("ext_motor", "left_finger"),
        ),
        (
            "joint",
            "left_drive",
            ASSEMBLY
                .replace("name: ext_drive", "name: left_drive")
                .replace("joint: \"ext_drive\"", "joint: \"left_drive\""),
        ),
        (
            "node",
            "left_finger",
            format!(
                "{ASSEMBLY}\nstack = place_on_top(body, body, target_name = left_finger)\nroot {{ source: stack }}"
            ),
        ),
    ] {
        let error = parse(&source).unwrap_err();
        assert_eq!(error.code(), Some("bzi.duplicate_name"), "{error}");
        assert!(error.error.message.contains(field) && error.error.message.contains(name));
        assert!(error.position.unwrap().line > 1);
    }
    for (reference, source) in [
        (
            "disable_collision_with",
            ASSEMBLY.replace("\"base\"", "\"absent\""),
        ),
        (
            "mimic.joint",
            ASSEMBLY.replace("\"ext_drive\"", "\"absent\""),
        ),
    ] {
        let error = parse(&source).unwrap_err();
        assert_eq!(error.code(), Some("bzi.unknown_reference"), "{error}");
        assert!(error.error.message.contains(reference) && error.error.message.contains("absent"));
        let span = error.span.unwrap();
        assert_eq!(&source[span.start..span.end], "\"absent\"");
    }
}

#[test]
fn interpolated_assembly_names_must_be_openusd_identifiers() {
    let assembly = r#"bzi 1
body = box(1m, 1m, 1m)
assembly link(part_name: string, hinge_name: string) {
    node { name: "{part_name}", source: body, children: [
        node { name: end, source: body, joint: { name: "{hinge_name}", kind: fixed } },
    ] }
}
"#;
    let source = |part: &str, joint: &str, prefix: &str| {
        format!("{assembly}node {{ assembly: link({part:?}, {joint:?}), prefix: {prefix:?} }}")
    };
    let recipe = template(&parse(&source("mount_1", "hinge_2", "arm_")).unwrap());
    assert_eq!(recipe["roots"][0]["name"], "arm_mount_1");
    assert_eq!(
        recipe["roots"][0]["children"][0]["joint"]["name"],
        "arm_hinge_2"
    );
    for (part, joint, prefix, kind) in [
        ("", "hinge", "arm_", "node"),
        ("mount/link", "hinge", "arm_", "node"),
        ("mount", "", "arm_", "joint"),
        ("mount", "hinge.left", "arm_", "joint"),
        ("mount", "hinge:left", "", "joint"),
        ("1mount", "hinge", "", "node"),
    ] {
        let error = parse(&source(part, joint, prefix)).unwrap_err();
        assert_eq!(error.code(), Some("bzi.invalid_assembly_name"), "{error}");
        assert!(error.error.message.contains(kind), "{error}");
    }
}

#[test]
fn assembly_prefix_reaches_groups_and_named_pairs_through_wrappers() {
    let source = r#"bzi 1
body = box(10mm, 10mm, 10mm)
part jaws() -> shape {
    group { children: [
        { name: carrier, source: body, rigid_body: { kind: dynamic, mass: 1kg },
          joint: { name: drive, kind: prismatic } },
        { name: tip, source: body, translate: [20mm, 0mm, 0mm],
          rigid_body: { kind: dynamic, mass: 1kg, disable_collision_with: [carrier, rest, peg, base] },
          joint: { name: follower, kind: prismatic, mimic: { joint: drive } } },
    ] }
}
let center = frame(origin = [0mm, 0mm, 0mm], normal = +Z, up = +Y)
with_socket = body | define_sockets({ at_center: center })
stack = place_on_top(body, body, target_name = rest, child_name = cap)
mounted = attach_socket { target: stack | define_sockets({ at_center: center }), target_socket: named(at_center),
    child: with_socket, child_socket: named(at_center), target_name: cradle, child_name: peg }
assembly gripper() {
    group_part = jaws() | translate(0mm, 10mm, 0mm)
    node { name: head, source: group_part, rigid_body: { kind: dynamic, virtual_inertia: true },
        children: [node { source: mounted }] }
}
node { name: base, source: body, children: [
    node { assembly: gripper(), prefix: "a_" },
    node { assembly: gripper(), prefix: "b_", translate: [50mm, 0mm, 0mm] },
    node { source: mounted },
] }
"#;
    let report = check(source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let compiled = parse(source)
        .unwrap()
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut baozi_model::external::NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    let scene = compiled.scene;
    for prefix in ["a_", "b_"] {
        for name in ["carrier", "tip", "rest", "cap", "cradle", "peg"] {
            let unique = format!("{prefix}{name}");
            assert_eq!(
                scene
                    .nodes
                    .iter()
                    .filter(|node| node.name.as_deref() == Some(&unique))
                    .count(),
                1,
                "{unique}"
            );
        }
        let tip = format!("{prefix}tip");
        let follower = scene
            .nodes
            .iter()
            .find(|node| node.name.as_deref() == Some(&tip))
            .unwrap();
        assert_eq!(
            follower
                .joint
                .as_ref()
                .unwrap()
                .mimic
                .as_ref()
                .unwrap()
                .joint,
            format!("{prefix}drive")
        );
        for other in [
            format!("{prefix}carrier"),
            format!("{prefix}rest"),
            format!("{prefix}peg"),
            "base".into(),
        ] {
            assert!(
                scene.collision_filter_pairs.iter().any(|pair| {
                    let names = pair.map(|id| scene[id].name.as_deref().unwrap());
                    names.contains(&tip.as_str()) && names.contains(&other.as_str())
                }),
                "{tip} / {other}"
            );
        }
    }
    assert!(
        scene
            .nodes
            .iter()
            .any(|node| node.name.as_deref() == Some("rest"))
    );
}

#[cfg(feature = "csg")]
#[test]
fn assembly_prefix_preserves_names_through_group_difference() {
    let source = r#"bzi 1
body = box(10mm, 10mm, 10mm)
cutter = box(2mm, 2mm, 12mm)
parts = group { children: [{ name: carrier, source: body }] }
notched = difference(parts, cutter)
assembly unit() { node { source: notched } }
node { assembly: unit(), prefix: "a_" }
node { assembly: unit(), prefix: "b_", translate: [20mm, 0mm, 0mm] }
"#;
    let parsed = parse(source).unwrap();
    let compiled = parsed
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut baozi_model::external::NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap();
    let names: Vec<_> = compiled
        .scene
        .nodes
        .iter()
        .filter_map(|node| node.name.as_deref())
        .collect();
    assert_eq!(names, ["a_carrier", "b_carrier"]);
}

#[test]
fn nested_prefixes_reach_forward_defined_groups_and_keep_the_callers_joint() {
    let source = r#"bzi 1
assembly inner() { node { name: head, source: shared } }
assembly outer() { node { assembly: inner(), prefix: "inner_" } }
node { source: body, children: [
    node { assembly: outer(), prefix: "outer_", joint: { name: supplied, kind: fixed } },
    node { assembly: outer(), prefix: "", joint: { name: other, kind: fixed } },
] }
shared = group { children: [{ name: piece, source: body }] }
body = box(10mm, 10mm, 10mm)
"#;
    let parsed = template(&parse(source).unwrap());
    let children = parsed["roots"][0]["children"].as_array().unwrap();
    for (node, head, joint, piece) in [
        (
            &children[0],
            "outer_inner_head",
            "supplied",
            "outer_inner_piece",
        ),
        (&children[1], "inner_head", "other", "inner_piece"),
    ] {
        assert_eq!(node["name"], head);
        assert_eq!(node["joint"]["name"], joint);
        let source = node["source"].as_str().unwrap();
        assert_eq!(parsed["defs"][source]["children"][0]["name"], piece);
    }
    assert_eq!(parsed["defs"]["shared"]["children"][0]["name"], "piece");
}

const AUTHORING: &str = r#"bzi 1
let p = catmull_rom([[0,0,0], [0,20mm,0], [0,40mm,5mm]], false, 4)
fn curved() -> path { arc_path([0,0,0], 50mm, +Y, +X, 90deg, 8) }
part smooth() -> path { cubic_bezier([0,0,0], [0,20mm,0], [0,40mm,5mm], [0,60mm,5mm], 8) }
tube = sweep { profile: circle(1mm, 8), path: p }
arc = sweep { profile: circle(1mm, 8), path: curved() }
bezier = sweep { profile: circle(1mm, 8), path: smooth() }
let n: uint = 18446744073709551615
let m: int = -7
assert n % 2 == 1 && m % 3 == -1 && 8.5 % 2.0 == 0.5
assert 1 + 5 % 3 * 2 == 5
for i in 0..=5 { if i % 2 == 0 { node { name: "even_{i}", source: tube } } }
motion { kind: spin, target: even_0, axis: +Z, start_time: 0s, duration: 2s,
    start_angle_deg: 0deg, angle_deg: 90deg }
let t: time = 500ms
let times = [0s, t, 2s]
animation { target: even_2, timestamps: times, values: { translation: [[0,0,0], [1mm,0,0], [2mm,0,0]] } }
animation { target: even_4, timestamps: [0, 0.5, 2], values: { translation: [[0,0,0], [1mm,0,0], [2mm,0,0]] } }
texture noise = perlin_fbm { width: 4, height: 4, color_a: [0,0,0,1], color_b: [1,1,1,1],
    scale: 4, octaves: 2, persistence: 0.5, seed: 0 }
texture cells = normal_map { width: 4, height: 4, height_source: worley { cells: 4, jitter: 0.8, seed: 0 } }
texture knurl = normal_map { width: 4, height: 4, height_source: diamond_knurl { cells_u: 4, cells_v: 4, depth: 0.75 } }
material glowing { unlit: true }
"#;

#[test]
fn expressions_paths_times_and_texture_factors_survive_formatter_round_trip() {
    let parsed = parse(AUTHORING).unwrap();
    let recipe = template(&parsed);
    assert_eq!(recipe["defs"]["tube"]["path"]["kind"], "catmull_rom");
    assert_eq!(recipe["defs"]["arc"]["path"]["kind"], "arc");
    assert_eq!(recipe["defs"]["bezier"]["path"]["kind"], "cubic_bezier");
    let names: Vec<_> = parsed
        .recipe()
        .roots
        .iter()
        .filter_map(|node| node.name.as_deref())
        .collect();
    assert_eq!(names, ["even_0", "even_2", "even_4"]);
    assert_eq!(recipe["motions"][0]["start_time"], 0.0);
    assert_eq!(recipe["motions"][0]["duration"], 2.0);
    for animation in recipe["animations"].as_array().unwrap() {
        let times: Vec<_> = animation["timestamps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|time| time.as_f64().unwrap())
            .collect();
        assert_eq!(times, [0.0, 0.5, 2.0]);
    }
    assert_eq!(parsed.recipe().materials["glowing"].unlit, Some(true));
    assert_eq!(recipe["textures"]["noise"]["persistence_bp"], 500);
    assert_eq!(
        recipe["textures"]["cells"]["height_source"]["jitter_bp"],
        800
    );
    assert_eq!(
        recipe["textures"]["knurl"]["height_source"]["depth_bp"],
        750
    );
    assert_eq!(
        Recipe::from_json_bounded(parsed.template_json.as_bytes(), &Default::default())
            .unwrap()
            .textures,
        parsed.recipe().textures
    );
    let legacy = AUTHORING
        .replace("persistence: 0.5", "persistence_bp: 500")
        .replace("jitter: 0.8", "jitter_bp: 800")
        .replace("depth: 0.75", "depth_bp: 750");
    assert_eq!(template(&parse(&legacy).unwrap()), recipe);

    let format =
        |source| format_source_bzi(source, &Default::default(), &Default::default()).unwrap();
    let formatted = format(AUTHORING);
    assert!(formatted.contains("i % 2"));
    assert_eq!(format(&formatted), formatted);
    assert_eq!(template(&parse(&formatted).unwrap()), recipe);
}

#[test]
fn diagnostics_name_the_signature_field_or_allowed_values() {
    for expression in ["7 % 0", "7.5 % -0.0", "uint(7) % uint(0)"] {
        let error = parse(&format!("bzi 1\nlet bad = {expression}")).unwrap_err();
        assert_eq!(error.code(), Some("bzi.math_domain_error"), "{error}");
        assert!(error.error.message.contains("division by zero"), "{error}");
    }
    let error = parse("bzi 1\nlet bad = 7mm % 2mm").unwrap_err();
    assert_eq!(error.code(), Some("bzi.dimension_mismatch"));
    let error = parse("bzi 1\nlet bad = sin(2.0)").unwrap_err();
    assert!(
        error.error.message.contains("sin(angle) -> float"),
        "{error}"
    );
    assert!(error.error.message.contains("deg") && error.error.message.contains("rad"));
    let error = parse("bzi 1\nlet elapsed: time = 0.5").unwrap_err();
    assert!(error.error.message.contains("`s` or `ms`"), "{error}");

    for (original, invalid, expected) in [
        ("persistence: 0.5", "persistence: 0.0999", "0.1..=0.9"),
        ("jitter: 0.8", "jitter: 1.0001", "0..=1"),
        ("depth: 0.75", "depth: -0.0001", "0..=1"),
        ("octaves: 2", "octaves: 7", "1..=6"),
    ] {
        let report = check(&AUTHORING.replace(original, invalid), &NullResolver);
        assert!(
            report.diagnostics.iter().any(|diagnostic| {
                diagnostic
                    .message
                    .contains(invalid.split(':').next().unwrap())
                    && diagnostic.message.contains(expected)
            }),
            "{report:?}"
        );
    }
    let source = r#"bzi 1
texture bands = stripes { width: 4, height: 4, color_a: [0,0,0,1], color_b: [1,1,1,1], count: 2, axis: vertical }
"#;
    let error = parse(source).unwrap_err();
    assert_eq!(error.code(), Some("bzi.unknown_enum"));
    for text in ["axis", "vertical", "u, v"] {
        assert!(error.error.message.contains(text), "{error}");
    }
    let source = AUTHORING.replace("height_source: worley", "height_source: volcanic");
    let error = parse(&source).unwrap_err();
    assert_eq!(error.code(), Some("bzi.unknown_variant"));
    for text in ["`kind`", "volcanic", "worley", "diamond_knurl"] {
        assert!(error.error.message.contains(text), "{error}");
    }
    let span = error.span.unwrap();
    assert_eq!(&source[span.start..span.end], "volcanic");
}

#[test]
fn bare_material_texture_reference_suggests_the_binding_record() {
    let source = r#"bzi 1
texture cloth_tex = checker { width: 4, height: 4, color_a: [0,0,0,1], color_b: [1,1,1,1], tiles: [2,2] }
material cloth { base_color_texture: cloth_tex }
"#;
    let error = parse(source).unwrap_err();
    assert_eq!(error.code(), Some("bzi.type_mismatch"));
    assert!(
        error.error.message.contains("{ texture: cloth_tex }"),
        "{error}"
    );
}

#[test]
fn default_bzi_eval_budget_accepts_more_than_65536_steps() {
    let expression = std::iter::repeat_n("(i + i)", 16)
        .collect::<Vec<_>>()
        .join(" + ");
    let source =
        format!("bzi 1\nfor i in 0..256 {{ for j in 0..5 {{ let score = {expression} + j }} }}");
    let report = check(&source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    assert!(report.stats.eval_steps > 65_536);
}

#[cfg(feature = "csg")]
#[test]
fn face_selection_errors_point_to_the_frame_constructor() {
    let source = r#"bzi 1
body = box(1m, 1m, 1m)
let face = face_frame(body, tag("missing"))
let shifted = face | translate_frame(0mm, 0mm, 1mm)
cut = cut_on(body, shifted, rect(10mm, 10mm), 5mm)
root { source: cut }
"#;
    let error = parse(source)
        .unwrap()
        .compile(
            source,
            &Default::default(),
            &Default::default(),
            &mut baozi_model::external::NoopAssetResolver,
            CsgControl::default(),
        )
        .unwrap_err();
    assert_eq!(error.position.unwrap().line, 3, "{error}");
    let span = error.span.unwrap();
    assert_eq!(
        &source[span.start..span.end],
        "face_frame(body, tag(\"missing\"))"
    );
}
