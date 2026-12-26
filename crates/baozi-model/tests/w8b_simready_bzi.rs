#![forbid(unsafe_code)]

use std::f64::consts::FRAC_1_SQRT_2;

use baozi_core::{RigidBodyKind, RigidBodyPhysics, Scene};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::TemplateBudget;
use baozi_model::recipe::text::{TextParseBudget, format_recipe_bzi, parse_recipe_bzi};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};
use serde_json::{Value, json};

fn compile(recipe: &Recipe) -> Result<Scene, ModelError> {
    compile_recipe(
        recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .map(|compiled| compiled.scene)
}

fn parse(source: &str) -> Recipe {
    parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap()
    .resolved
    .recipe
}

#[test]
fn sourceless_wrist_pivot_has_positive_virtual_inertia_and_round_trips() {
    let source = r#"bzi 1
housing = box(20mm, 20mm, 20mm)
node { source: housing, name: shoulder, rigid_body: { kind: static }, children: [
    node { name: wrist_pitch, translate: [0, 0, 40mm],
        rigid_body: { kind: dynamic, virtual_inertia: true },
        joint: { kind: revolute, name: pitch, axis: [0, 1, 0] }, children: [
        node { source: housing, name: wrist_roll, translate: [0, 0, 30mm],
            rigid_body: { kind: dynamic, mass_kg: 1 },
            joint: { kind: continuous, name: roll } }
    ] }
] }
"#;
    let recipe = parse(source);
    let formatted = format_recipe_bzi(
        &recipe,
        &ModelBudget::default(),
        &TextParseBudget::default(),
    )
    .unwrap();
    assert_eq!(
        parse(&formatted).digest().unwrap(),
        recipe.digest().unwrap()
    );
    let scene = compile(&recipe).unwrap();
    scene.validate().unwrap();
    let pivot = &scene[scene[scene.roots[0]].children[0]];
    assert!(pivot.mesh_instances.is_empty());
    assert_eq!(pivot.children.len(), 1);
    let physics = pivot.rigid_body.unwrap();
    assert_eq!(physics.kind, RigidBodyKind::Dynamic);
    assert!(physics.virtual_inertia);
    assert_eq!(physics.mass_kg, 1e-4);
    assert_eq!(physics.center_of_mass, [0.0; 3]);
    assert_eq!(physics.inertia_tensor, [1e-8, 1e-8, 1e-8, 0.0, 0.0, 0.0]);
    assert!(RigidBodyPhysics::inertia_is_positive_definite(
        physics.inertia_tensor
    ));

    let unmarked = parse(&source.replace(", virtual_inertia: true", ""));
    let error = compile(&unmarked).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("no child geometry"), "{error}");
}

fn gripper(kind: &str, mimic: Value) -> Value {
    json!({
        "schema_version": 1,
        "defs": { "jaw": { "op": "box", "size": [0.02, 0.02, 0.04] } },
        "roots": [{ "name": "base", "rigid_body": {"kind": "static", "virtual_inertia": true}, "children": [
            { "name": "right_jaw", "source": "jaw", "rigid_body": {"kind": "dynamic", "mass_kg": 1}, "joint": {
                "name": "right_jaw_joint", "kind": kind, "mimic": mimic
            } },
            { "name": "left_jaw", "source": "jaw", "rigid_body": {"kind": "dynamic", "mass_kg": 1}, "joint": {
                "name": "left_jaw_joint", "kind": kind
            } }
        ] }]
    })
}

fn from_json(input: &Value) -> Recipe {
    Recipe::from_json_bounded(&serde_json::to_vec(input).unwrap(), &ModelBudget::default()).unwrap()
}

#[test]
fn recipe_json_mimic_converts_offsets_and_checks_forward_references() {
    for (kind, alias, authored, offset) in [
        ("prismatic", "offset_m", 0.005, 0.005),
        ("revolute", "offset_deg", 15.0, 15.0_f64.to_radians()),
        ("continuous", "offset_deg", 15.0, 15.0_f64.to_radians()),
    ] {
        for field in ["offset", alias] {
            let recipe = from_json(&gripper(
                kind,
                json!({ "joint": "left_jaw_joint", "multiplier": -1.0, (field): authored }),
            ));
            let canonical = recipe
                .to_canonical_json_bounded(&ModelBudget::default())
                .unwrap();
            let canonical: Value = serde_json::from_str(&canonical).unwrap();
            assert_eq!(
                canonical["roots"][0]["children"][0]["joint"]["mimic"]["offset"],
                authored
            );
            let scene = compile(&from_json(&canonical)).unwrap();
            let follower = &scene[scene[scene.roots[0]].children[0]];
            let mimic = follower.joint.as_ref().unwrap().mimic.as_ref().unwrap();
            assert_eq!(mimic.joint, "left_jaw_joint");
            assert_eq!(mimic.multiplier, -1.0);
            assert_eq!(mimic.offset, offset);
        }
    }
    let recipe = from_json(&gripper("prismatic", json!({ "joint": "left_jaw_joint" })));
    let scene = compile(&recipe).unwrap();
    let follower = &scene[scene[scene.roots[0]].children[0]];
    let mimic = follower.joint.as_ref().unwrap().mimic.as_ref().unwrap();
    assert_eq!((mimic.multiplier, mimic.offset), (1.0, 0.0));
}

#[test]
fn recipe_rejects_mismatched_and_duplicate_mimic_offsets() {
    for (kind, fields) in [
        ("revolute", json!({"offset_m":0})),
        ("continuous", json!({"offset_m":1})),
        ("prismatic", json!({"offset_deg":0})),
        ("prismatic", json!({"offset":0,"offset_m":0})),
        ("revolute", json!({"offset":1,"offset_deg":1})),
        ("continuous", json!({"offset_deg":1,"offset_m":1})),
    ] {
        let mut mimic = fields;
        mimic["joint"] = json!("left_jaw_joint");
        let bytes = serde_json::to_vec(&gripper(kind, mimic)).unwrap();
        let error = Recipe::from_json_bounded(&bytes, &ModelBudget::default()).unwrap_err();
        assert!(error.message.contains("offset"), "{error}");
    }
}

#[test]
fn recipe_lowers_joint_references_in_the_joint_kind_units() {
    for (kind, value, expected) in [
        ("revolute", 30.0, 30_f64.to_radians()),
        ("continuous", -15.0, (-15_f64).to_radians()),
        ("prismatic", 0.02, 0.02),
    ] {
        let mut input = gripper(kind, json!({ "joint": "left_jaw_joint" }));
        input["roots"][0]["children"][0]["joint"]["qpos0"] = json!(value);
        let scene = compile(&from_json(&input)).unwrap();
        let follower = &scene[scene[scene.roots[0]].children[0]];
        assert_eq!(follower.joint.as_ref().unwrap().qpos0, Some(expected));
    }
}

#[test]
fn recipe_json_mimic_rejects_missing_leaders_and_cycles() {
    let missing = gripper("prismatic", json!({ "joint": "missing_joint" }));
    let error = compile(&from_json(&missing)).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::SceneValidation);
    assert!(
        error.message.contains("leader joint does not exist"),
        "{error}"
    );

    let mut cycle = gripper("prismatic", json!({ "joint": "left_jaw_joint" }));
    cycle["roots"][0]["children"][1]["joint"]["mimic"] = json!({ "joint": "right_jaw_joint" });
    let error = compile(&from_json(&cycle)).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::SceneValidation);
    assert!(error.message.contains("dependency cycle"), "{error}");
}

#[test]
fn bzi_joint_reference_and_mimic_preserve_units_through_canonical_formatting() {
    for (kind, units, offset) in [
        ("prismatic", "0mm", 0.0),
        ("prismatic", "5mm", 0.005),
        ("revolute", "15deg", 15.0_f64.to_radians()),
        ("continuous", "15deg", 15.0_f64.to_radians()),
    ] {
        let source = format!(
            r#"bzi 1
node {{ name: base, rigid_body: {{ kind: static, virtual_inertia: true }}, children: [
    node {{ name: follower, rigid_body: {{ kind: dynamic, virtual_inertia: true }}, joint: {{ name: coupled, kind: {kind}, qpos0: {units}, mimic: {{ joint: "drive", offset: {units} }} }} }},
    node {{ name: leader, rigid_body: {{ kind: dynamic, virtual_inertia: true }}, joint: {{ name: drive, kind: {kind} }} }}
] }}
"#,
        );
        let recipe = parse(&source);
        let authored = recipe.roots[0].children[0]
            .joint
            .as_ref()
            .unwrap()
            .mimic
            .as_ref()
            .unwrap();
        let formatted =
            format_recipe_bzi(&recipe, &Default::default(), &Default::default()).unwrap();
        assert_eq!(
            parse(&formatted).digest().unwrap(),
            recipe.digest().unwrap()
        );
        let scene = compile(&recipe).unwrap();
        let follower = &scene[scene[scene.roots[0]].children[0]];
        let follower = follower.joint.as_ref().unwrap();
        assert_eq!(follower.qpos0, Some(offset));
        let mimic = follower.mimic.as_ref().unwrap();
        assert_eq!(mimic.joint, "drive");
        assert_eq!(mimic.multiplier, 1.0);
        assert_eq!(mimic.offset, offset);
        assert_eq!(authored.joint, mimic.joint);
    }
}

#[test]
fn collision_filters_resolve_later_roots_and_deduplicate_reciprocal_names() {
    let source = r#"bzi 1
stock = box(10mm, 10mm, 10mm)
node { source: stock, name: collar,
    rigid_body: { kind: dynamic, mass: 1kg, disable_collision_with: ["housing", "housing"] } }
node { source: stock, name: housing,
    rigid_body: { kind: static, disable_collision_with: ["collar"] } }
"#;
    let recipe = parse(source);
    let formatted = format_recipe_bzi(&recipe, &Default::default(), &Default::default()).unwrap();
    let scene = compile(&parse(&formatted)).unwrap();
    assert_eq!(
        scene.collision_filter_pairs,
        [[scene.roots[0], scene.roots[1]]]
    );

    let missing = source.replace("\"housing\"", "\"missing\"");
    let parse_error = parse_recipe_bzi(
        &missing,
        &ModelBudget::default(),
        &TextParseBudget::default(),
        &TemplateBudget::default(),
    )
    .unwrap_err();
    assert_eq!(parse_error.error.kind, ModelErrorKind::UnknownReference);
    assert!(
        parse_error.error.message.contains("disable_collision_with")
            && parse_error.error.message.contains("missing"),
        "{parse_error}"
    );

    let self_ref = source.replace("\"housing\"", "\"collar\"");
    let error = compile(&parse(&self_ref)).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("disable_collision_with"), "{error}");
    assert!(error.message.contains("itself"), "{error}");
}

#[test]
fn six_socket_mounted_joints_keep_socket_axes_and_f64_offsets() {
    let mut child = String::new();
    for i in (1..=6).rev() {
        let source = if i == 4 { "tilted" } else { "straight" };
        let twist = if i == 5 { ", twist: 45deg" } else { "" };
        child = format!(
            r#"node {{ source: {source}, name: link_{i},
            attach: {{ kind: socket, parent_socket: named(outlet), child_socket: named(inlet){twist} }},
            rigid_body: {{ kind: dynamic, mass_kg: 1 }},
            joint: {{ kind: revolute, name: j{i}, axis: [1, 0, 0] }}, children: [{child}] }}"#
        );
    }
    let source = format!(
        r#"bzi 1
stock = box(4mm, 4mm, 20mm)
straight = stock | define_sockets {{ sockets: [
    {{ name: inlet, origin: [0, 0, 1mm], up: [0, 1, 0], forward: [0, 0, 1] }},
    {{ name: outlet, origin: [0, 0, 21mm], up: [0, 1, 0], forward: [0, 0, 1] }}
] }}
tilted = stock | define_sockets {{ sockets: [
    {{ name: inlet, origin: [0, 0, 1mm], up: [0, 1, 0], forward: [0, 0, 1] }},
    {{ name: outlet, origin: [0, 0, 21mm], up: [0, 1, 1], forward: [0, -1, 1] }}
] }}
node {{ source: straight, name: base, rigid_body: {{ kind: static }}, children: [{child}] }}
"#
    );
    let recipe = parse(&source);
    let formatted = format_recipe_bzi(&recipe, &Default::default(), &Default::default()).unwrap();
    assert_eq!(
        parse(&formatted).digest().unwrap(),
        recipe.digest().unwrap()
    );
    let scene = compile(&recipe).unwrap();
    let transforms = scene.compute_world_transforms_f64();
    let s = FRAC_1_SQRT_2;
    let positions = [
        [0.0, 0.0, 0.021],
        [0.0, 0.0, 0.041],
        [0.0, 0.0, 0.061],
        [0.0, 0.0, 0.081],
        [0.0, 0.0, 0.101],
        [0.0, -0.020 * s, 0.101 + 0.020 * s],
    ];
    let mut parent = scene.roots[0];
    for (index, position) in positions.into_iter().enumerate() {
        let id = scene[parent].children[0];
        let joint = scene[id].joint.as_ref().unwrap();
        assert_eq!(joint.name, format!("j{}", index + 1));
        assert_eq!(joint.axis, [1.0, 0.0, 0.0]);
        let frame = transforms[id.index()];
        let (axis, forward) = if index < 4 {
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        } else {
            ([s, 0.5, 0.5], [0.0, -s, s])
        };
        for (column, expected) in [(0, axis), (2, forward), (3, position)] {
            for (actual, expected) in frame[column][..3].iter().zip(expected) {
                assert!((actual - expected).abs() < 2e-15, "{joint:?}: {frame:?}");
            }
        }
        parent = id;
    }
    assert!(scene[parent].children.is_empty());
}
