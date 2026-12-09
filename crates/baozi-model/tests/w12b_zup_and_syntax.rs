//! BZI axis defaults and typed geometry and physics authoring.

#![forbid(unsafe_code)]

use baozi_core::{JointActuatorMode, SceneSpace};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::UpAxis;
use baozi_model::recipe::text::{
    NullResolver, ParsedBziRecipe, SourceResolver, TextCheckReport, TextError, TextPosition,
    check_recipe_bzi, format_recipe_bzi, format_source_bzi, format_template_bzi,
    parse_recipe_bzi_with_control,
};
use baozi_model::{CompiledModel, ModelError, Recipe};

const ENTRY: &str = r#"
use "./parts/drum.bzi" as drum
use "std/fasteners" as iso
use "std/profiles" as profiles
assert iso.bolt_clearance(4) == 4.5mm
let tab = profiles.mounting_tab(20mm, 10mm, 2mm)
body = drum.make()
node { source: body, name: drum, rigid_body: { kind: dynamic, mass: 1kg } }
"#;

struct DrumModule<'a>(&'a str);

impl SourceResolver for DrumModule<'_> {
    fn resolve(&self, id: &str) -> Result<Option<String>, ModelError> {
        Ok((id == "parts/drum.bzi").then(|| self.0.to_owned()))
    }
}

fn parse(source: &str, resolver: &dyn SourceResolver) -> Result<ParsedBziRecipe, TextError> {
    parse_recipe_bzi_with_control(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        resolver,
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

fn compile(parsed: &ParsedBziRecipe, source: &str) -> Result<CompiledModel, TextError> {
    parsed.compile(
        source,
        &Default::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

#[test]
fn imported_extrusion_uses_the_entry_default_z_axis() {
    let source = format!("bzi 1\n{ENTRY}");
    let module = DrumModule("bzi 1\npart make() -> shape { extrude(circle(10mm), 20mm) }\n");
    let report = check(&source, &module);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let parsed = parse(&source, &module).unwrap();
    assert_eq!(parsed.recipe().up_axis, UpAxis::PosZ);
    assert!(parsed.template_json.contains(r#""up_axis":"pos_z""#));
    let scene = compile(&parsed, &source).unwrap().scene;
    assert_eq!(scene.space, SceneSpace::BLENDER);
    let [ixx, iyy, izz, ixy, ixz, iyz] = scene[scene.roots[0]].rigid_body.unwrap().inertia_tensor;
    assert!(izz > 0.0 && izz < ixx && izz < iyy, "{:?}", [ixx, iyy, izz]);
    assert!((ixx - iyy).abs() < ixx * 1e-12);
    assert!(
        [ixy, ixz, iyz]
            .iter()
            .all(|value| value.abs() < ixx * 1e-12)
    );
}

#[test]
fn conflicting_module_axis_reports_the_authored_value_location() {
    let module = DrumModule("bzi 1\n# vertical datum\n  option up_axis = +Y\n");
    let source = "bzi 1\nuse \"./parts/drum.bzi\" as drum\n";
    let error = parse(source, &module).unwrap_err();
    assert_eq!(error.code(), Some("bzi.module_up_axis_mismatch"));
    assert_eq!(error.module_id(), Some("parts/drum.bzi"));
    assert_eq!(
        error.position,
        Some(TextPosition {
            line: 3,
            column: 20
        })
    );
    let report = check(source, &module);
    assert!(!report.passed());
    let diagnostic = &report.diagnostics[0];
    assert_eq!(diagnostic.code, "bzi.module_up_axis_mismatch");
    assert!(diagnostic.message.starts_with("parts/drum.bzi:3:20: "));
}

#[test]
fn matching_or_unspecified_module_axes_work_in_both_scene_spaces() {
    for (entry_option, axis, expected) in [
        ("", "+Z", UpAxis::PosZ),
        ("option up_axis = +Y\n", "+Y", UpAxis::PosY),
    ] {
        let source = format!("bzi 1\n{entry_option}{ENTRY}");
        let module = format!(
            "bzi 1\noption up_axis = {axis}\npart make() -> shape {{ extrude(circle(10mm), 20mm) }}\n"
        );
        let resolver = DrumModule(&module);
        let report = check(&source, &resolver);
        assert!(report.passed(), "{:?}", report.diagnostics);
        assert_eq!(
            parse(&source, &resolver).unwrap().recipe().up_axis,
            expected
        );
    }
}

#[test]
fn y_up_json_recipe_and_template_format_with_an_explicit_axis() {
    let json = r#"{"schema_version":1,"defs":{"body":{"op":"box","size":[1,2,3]}}}"#;
    let recipe = Recipe::from_json_bounded(json.as_bytes(), &Default::default()).unwrap();
    assert_eq!(recipe.up_axis, UpAxis::PosY);
    let expanded = format_recipe_bzi(&recipe, &Default::default(), &Default::default()).unwrap();
    let template = format_template_bzi(
        json,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    for source in [expanded, template] {
        assert!(
            source.starts_with("bzi 1\noption up_axis = +Y\n"),
            "{source}"
        );
        let parsed = parse(&source, &NullResolver).unwrap();
        assert_eq!(parsed.recipe().up_axis, UpAxis::PosY);
        assert_eq!(parsed.recipe().digest().unwrap(), recipe.digest().unwrap());
    }
}

#[test]
fn pendulum_geometry_and_physics_survive_formatting_and_compile_in_si() {
    let source = r#"bzi 1
material grip { static_friction: 1.1, dynamic_friction: 0.9, torsional_friction: 0.02, rolling_friction: 0.001 }
base = box(50mm, 50mm, 20mm)
shaft = cylinder(5mm, 20mm, circumscribed = true)
let cap = face_frame(shaft, top, allow_multi_region = true)
arm = shaft | define_sockets({ cap: cap })
root { source: base, name: pedestal, rigid_body: { kind: static }, children: [
    place { source: arm, name: link, material: grip, translate: [0, 0, 25mm],
        rigid_body: { kind: dynamic, mass: 250g },
        joint: { name: hinge, kind: revolute, axis: +Y, armature: 0.05kg*m2, damping: 0.2Nms/rad,
            limits: { lower: -90deg, upper: 90deg, velocity: 2.5rad/s },
            actuator: { mode: position, kp: 100Nm/rad, kd: 10Nms/rad, gear: -2.0, effort: 30Nm } },
        children: [node { name: tcp, site: true, translate: [0, 0, 50mm] }] },
] }
"#;
    let report = check(source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let formatted = format_source_bzi(source, &Default::default(), &Default::default()).unwrap();
    let parsed = parse(&formatted, &NullResolver).unwrap();
    let json: serde_json::Value = serde_json::from_str(&parsed.template_json).unwrap();
    assert_eq!(json["defs"]["shaft"]["circumscribed"], true);
    assert_eq!(
        json["defs"]["arm"]["operation"]["sockets"]["cap"]["allow_multi_region"],
        true
    );
    let model = compile(&parsed, &formatted).unwrap();
    let scene = model.scene;
    let physics = scene
        .materials
        .iter()
        .find(|m| m.name.as_deref() == Some("grip"))
        .unwrap()
        .physics
        .unwrap();
    assert_eq!(physics.static_friction, Some(1.1));
    assert_eq!(physics.dynamic_friction, Some(0.9));
    assert_eq!(physics.torsional_friction, Some(0.02));
    assert_eq!(physics.rolling_friction, Some(0.001));
    let link = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some("link"))
        .unwrap();
    assert!(link.rigid_body.unwrap().inertia_tensor[2] > 0.25 * 0.005_f64.powi(2) / 2.0);
    let joint = link.joint.as_ref().unwrap();
    assert_eq!(joint.armature, Some(0.05));
    assert_eq!(joint.damping, Some(0.2));
    assert_eq!(joint.limits.unwrap().velocity, Some(2.5));
    let actuator = joint.actuator.unwrap();
    assert_eq!(actuator.mode, JointActuatorMode::Position);
    assert_eq!(actuator.kp, Some(100.0));
    assert_eq!(actuator.kd, Some(10.0));
    assert_eq!(actuator.gear, Some(-2.0));
    assert_eq!(actuator.effort, Some(30.0));
    let tcp = scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some("tcp"))
        .unwrap();
    assert!(tcp.is_site && tcp.mesh_instances.is_empty());
    assert_eq!(tcp.local_transform_f64().to_matrix_f64()[3][2], 0.05);
    assert!((model.sockets["pedestal/@0/link/cap"].origin[2] - 0.035).abs() < 1e-14);
    let expanded =
        format_recipe_bzi(parsed.recipe(), &Default::default(), &Default::default()).unwrap();
    assert_eq!(
        parse(&expanded, &NullResolver)
            .unwrap()
            .recipe()
            .digest()
            .unwrap(),
        parsed.recipe().digest().unwrap()
    );
}

#[test]
fn joint_kind_controls_linear_and_angular_actuator_units() {
    let source = r#"bzi 1
base = box(40mm, 40mm, 10mm)
part = box(10mm, 10mm, 10mm)
let kp: qty<Nm/deg> = 3Nm/deg
let kd: rotational_damping = 2Nms/deg
root { source: base, rigid_body: { kind: static }, children: [
    node { source: part, translate: [0, 0, 15mm], rigid_body: { kind: dynamic, mass: 0.1kg },
        joint: { name: rail, actuator: { mode: position, kp: 0.2N/mm, kd: 6Ns/m, effort: 15N },
            kind: prismatic, armature: 250g, damping: 3Ns/m,
            limits: { lower: 0mm, upper: 40mm, velocity: 35mm/s } } },
    node { source: part, translate: [20mm, 0, 15mm], rigid_body: { kind: dynamic, mass: 0.1kg },
        joint: continuous { name: spin, armature: 50000000g*mm2,
            actuator: { mode: velocity, kp: kp, kd: kd, effort: 12Nm } } },
    node { source: part, translate: [-20mm, 0, 15mm], rigid_body: { kind: dynamic, mass: 0.1kg },
        joint: { name: legacy, kind: revolute, armature: 0.01,
            limits: { lower: 0deg, upper: 180deg, velocity: 180deg/s },
            actuator: { mode: torque, effort: 12 } } },
] }
"#;
    let report = check(source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let model = compile(&parse(source, &NullResolver).unwrap(), source).unwrap();
    let joint = |name| {
        model
            .scene
            .nodes
            .iter()
            .filter_map(|node| node.joint.as_ref())
            .find(|joint| joint.name == name)
            .unwrap()
    };
    let rail = joint("rail");
    assert_eq!(rail.armature, Some(0.25));
    assert_eq!(rail.damping, Some(3.0));
    assert_eq!(rail.limits.unwrap().velocity, Some(0.035));
    let actuator = rail.actuator.unwrap();
    assert_eq!(actuator.kp, Some(200.0));
    assert_eq!(actuator.kd, Some(6.0));
    assert_eq!(actuator.effort, Some(15.0));

    let spin = joint("spin");
    assert_eq!(spin.armature, Some(0.05));
    let actuator = spin.actuator.unwrap();
    assert_eq!(actuator.mode, JointActuatorMode::Velocity);
    let degrees_per_radian = 180.0 / std::f64::consts::PI;
    assert_eq!(actuator.kp, Some(3.0 * degrees_per_radian));
    assert_eq!(actuator.kd, Some(2.0 * degrees_per_radian));
    assert_eq!(actuator.effort, Some(12.0));

    let legacy = joint("legacy");
    assert_eq!(legacy.armature, Some(0.01));
    assert_eq!(legacy.limits.unwrap().velocity, Some(std::f64::consts::PI));
    assert_eq!(legacy.actuator.unwrap().effort, Some(12.0));
}

#[test]
fn check_rejects_wrong_joint_units_even_on_an_inactive_path() {
    for joint in [
        "name: wrong, kind: continuous, armature: 1kg",
        "name: wrong, kind: prismatic, armature: 1kg*m2",
        "name: wrong, kind: revolute, actuator: { mode: passive, effort: 1N }",
        "name: wrong, kind: prismatic, actuator: { mode: position, kp: 1Nm/deg }",
        "name: wrong, kind: continuous, actuator: { mode: velocity, kd: 1Ns/m }",
        "name: wrong, kind: continuous, actuator: { mode: torque, gear: 1Nm }",
    ] {
        let source = format!("bzi 1\nif false {{ node {{ joint: {{ {joint} }} }} }}\n");
        let report = check(&source, &NullResolver);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "bzi.dimension_mismatch"),
            "{joint}: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn material_friction_is_finite_and_nonnegative() {
    use baozi_model::material::MaterialDef;

    for invalid in [-0.1, f64::NAN, f64::INFINITY] {
        let mut torsional = MaterialDef::default();
        torsional.torsional_friction = Some(invalid);
        assert!(torsional.validate().is_err());

        let mut rolling = MaterialDef::default();
        rolling.rolling_friction = Some(invalid);
        assert!(rolling.validate().is_err());
    }
}

#[test]
fn invalid_joint_actuator_settings_point_to_the_joint() {
    for (kind, actuator, message) in [
        (
            "revolute",
            "mode: position, kp: 50 Nm/rad, kd: 5 Nms/rad, effort: 10 Nm, gear: 0",
            "gear must be finite and nonzero",
        ),
        (
            "revolute",
            "mode: position, kp: -50 Nm/rad",
            "kp must be finite and nonnegative",
        ),
        (
            "revolute",
            "mode: position, kd: -5 Nms/rad",
            "kd must be finite and nonnegative",
        ),
        (
            "revolute",
            "mode: torque, effort: -10 Nm",
            "effort must be finite and nonnegative",
        ),
        (
            "fixed",
            "mode: torque",
            "mode must be passive for a fixed joint",
        ),
    ] {
        let source = format!(
            r#"bzi 1
node {{ name: base, children: [
    {{ name: arm,
        joint: {{ name: hinge, kind: {kind},
            actuator: {{ {actuator} }},
        }},
    }},
] }}
"#
        );
        let report = check(&source, &NullResolver);
        assert!(!report.passed());
        let [diagnostic] = report.diagnostics.as_slice() else {
            panic!("{report:?}");
        };
        assert!(diagnostic.message.contains(message), "{diagnostic:?}");
        let span = diagnostic
            .span
            .expect("actuator error must have a source span");
        assert!(
            source[span.start..span.end].contains("name: hinge"),
            "{diagnostic:?}"
        );
        assert_eq!(diagnostic.location.unwrap().line, 4, "{diagnostic:?}");
        let error = parse(&source, &NullResolver).unwrap_err();
        assert_eq!(error.span, Some(span));
    }
}

#[test]
fn resolved_actuator_parameter_points_to_the_joint_in_a_group() {
    let source = r#"bzi 1
param ratio: float = 0.0
arm = group {children: [
    { name: link,
        joint: { name: hinge, kind: continuous, actuator: { mode: torque, gear: $ratio } } },
]}
node { source: arm }
"#;
    let report = check(source, &NullResolver);
    assert!(!report.passed());
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!("{report:?}");
    };
    assert!(
        diagnostic
            .message
            .contains("gear must be finite and nonzero")
    );
    let span = diagnostic.span.unwrap();
    assert!(source[span.start..span.end].contains("name: hinge"));
    assert_eq!(diagnostic.location.unwrap().line, 5);
    assert_eq!(parse(source, &NullResolver).unwrap_err().span, Some(span));
}

#[cfg(feature = "csg")]
#[test]
fn disconnected_coplanar_workplanes_require_their_own_opt_in() {
    let source = r#"bzi 1
slab = box(40mm, 20mm, 10mm)
notch = box(8mm, 22mm, 10mm) | translate(0, 0, 4mm)
fork = slab | difference(notch)
let cap = face_frame(fork, { and: [top, { in_box: { min: [-21mm, -11mm, 4.99mm], max: [21mm, 11mm, 5.01mm] } }] }, allow_multi_region = true)
with_socket = fork | define_sockets({ cap: cap })
finished = face_feature { source: with_socket,
    selector: { and: [top, { in_box: { min: [-21mm, -11mm, 4.99mm], max: [21mm, 11mm, 5.01mm] } }] }, allow_multi_region: true,
    operation: cut_extrude { profile: rect(4mm, 4mm), offset: [-12mm, 0], depth: 1mm } }
node { source: finished, name: fork, rigid_body: { kind: dynamic, density: 1000kg/m3 } }
"#;
    let report = check(source, &NullResolver);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let parsed = parse(source, &NullResolver).unwrap();
    let model = compile(&parsed, source).unwrap();
    let body = model.scene[model.scene.roots[0]].rigid_body.unwrap();
    assert!((body.mass_kg - 0.007024).abs() < 1e-12, "{}", body.mass_kg);
    let [x, y, z] = model.sockets["fork/cap"].origin;
    assert!(x.abs() < 1e-14 && y.abs() < 1e-14 && (z - 0.005).abs() < 1e-14);
    for flag in [", allow_multi_region = true", ", allow_multi_region: true"] {
        let without_opt_in = source.replace(flag, "");
        let parsed = parse(&without_opt_in, &NullResolver).unwrap();
        let error = compile(&parsed, &without_opt_in).unwrap_err();
        assert!(
            error.to_string().contains("2 disconnected regions"),
            "{error}"
        );
    }
}
