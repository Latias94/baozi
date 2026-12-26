use baozi_core::AnimationTarget;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, TextCheckReport, TextDiagnosticSeverity, check_recipe_bzi, parse_recipe_bzi,
};
use baozi_model::{CompileOptions, CompiledModel, ModelBudget, ModelError, compile_recipe};

fn check(source: &str) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn build(source: &str) -> Result<CompiledModel, ModelError> {
    let budget = ModelBudget::default();
    let parsed = parse_recipe_bzi(source, &budget, &Default::default(), &Default::default())
        .expect("valid recipe syntax and expansion");
    compile_recipe(
        parsed.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn passes(source: &str) -> CompiledModel {
    let model = build(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
    let report = check(source);
    assert!(report.passed(), "{source}\n{:#?}", report.diagnostics);
    assert!(report.lowered_digest.is_some());
    model
}

fn fails(source: &str, message: &str) {
    let error = build(source).unwrap_err();
    assert!(error.message.contains(message), "{error}");
    let report = check(source);
    assert!(!report.passed(), "{source}");
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|d| d.severity == TextDiagnosticSeverity::Error && d.message.contains(message))
        .unwrap_or_else(|| panic!("{:#?}", report.diagnostics));
    assert!(
        diagnostic.span.is_some() && diagnostic.location.is_some(),
        "{diagnostic:?}"
    );
}

const RIG: &str = r#"bzi 1
body = box(1m, 1m, 1m)
skeleton rig { joints: [
    { name: head },
    { name: wing_l, parent: head, transform: { translate: [-1m, 0, 0] } },
    { name: wing_r, parent: head, transform: { translate: [1m, 0, 0] } }
] }
animation { target: head, timestamps: [0, 1], values: { translation: [[0,0,0], [0,1m,0]] } }
"#;
const LEFT: &str = "node { name: left, source: body, skin: { skeleton: rig, weights: { kind: bone_proximity, falloff: 2, max_influences: 1, allowed_bones: [wing_l] } } }";
const RIGHT: &str = "node { name: right, source: body, skin: { skeleton: rig, weights: { kind: bone_proximity, falloff: 2, max_influences: 1, allowed_bones: [wing_r] } } }";

#[test]
fn sibling_skin_bindings_share_bare_joint_targets() {
    for placements in [
        format!("{LEFT}\n{RIGHT}"),
        format!("node {{ children: [{LEFT}, {RIGHT}] }}"),
        format!("parts = group {{ children: [{LEFT}, {RIGHT}] }}\nnode {{ source: parts }}"),
        format!(
            "parts = group {{ children: [{LEFT}] }}\nnode {{ source: parts, children: [{RIGHT}] }}"
        ),
        format!(
            "parts = group {{ children: [{LEFT}, {RIGHT}] }}\nnode {{ source: parts, rigid_body: {{ kind: static }} }}"
        ),
    ] {
        let source = format!("{RIG}{placements}");
        let model = passes(&source);
        let scene = &model.scene;
        assert_eq!(scene.skins.len(), 1);
        assert_eq!(scene.mesh_instances.len(), 2);
        assert_eq!(scene.mesh_instances[0].skin, scene.mesh_instances[1].skin);
        let AnimationTarget::NodeTranslation(joint) = scene.animations[0].channels[0].target else {
            panic!("expected a joint translation");
        };
        assert!(scene.skins[0].joints.contains(&joint));
        assert_eq!(scene[joint].name.as_deref(), Some("head"));
        passes(&source.replace("target: head", "target: \"right/head\""));
    }
}

#[test]
fn repeated_group_members_share_a_link_rig_only_inside_that_link() {
    let member = LEFT.replace("name: left, ", "");
    let source = format!(
        "{RIG}parts = group {{ children: [{member}] }}\nrepeated = array_linear(parts, 3, [2m, 0, 0])\nnode {{ source: repeated, rigid_body: {{ kind: static }} }}"
    );
    let scene = passes(&source).scene;
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 3);
    fails(
        &source.replace(", rigid_body: { kind: static }", ""),
        "ambiguous joint target",
    );
    fails(
        &format!("{source}\nnode {{ source: parts, rigid_body: {{ kind: static }} }}"),
        "ambiguous joint target",
    );
}

#[test]
fn distinct_and_separately_placed_rigs_remain_ambiguous() {
    let skeleton = RIG
        .split_once("skeleton rig")
        .unwrap()
        .1
        .split_once("animation")
        .unwrap()
        .0;
    for placements in [
        format!(
            "skeleton other{skeleton}{LEFT}\n{}",
            RIGHT.replace("skeleton: rig", "skeleton: other")
        ),
        format!("node {{ children: [{LEFT}] }}\nnode {{ children: [{RIGHT}] }}"),
        format!(
            "node {{ children: [{LEFT}, {}] }}",
            RIGHT.replacen(
                "source: body,",
                "source: body, rigid_body: { kind: static },",
                1
            )
        ),
        format!(
            "node {{ source: body, children: [{LEFT}, {}] }}",
            RIGHT.replacen("source: body,", "source: body, attach: on_top(),", 1)
        ),
    ] {
        let source = format!("{RIG}{placements}");
        fails(&source, "ambiguous joint target");
        passes(&source.replace("target: head", "target: \"right/head\""));
    }
}

#[test]
fn movable_joints_require_rigid_endpoints() {
    for kind in ["revolute", "continuous", "prismatic"] {
        let source = format!(
            r#"bzi 1
body = box(10mm, 10mm, 10mm)
node {{ name: base, rigid_body: {{ kind: static, virtual_inertia: true }}, children: [
    node {{ name: moving, source: body, rigid_body: {{ kind: dynamic, mass_kg: 1 }}, joint: {{ name: hinge, kind: {kind} }} }}
] }}
"#
        );
        passes(&source);
        fails(
            &source.replace("rigid_body: { kind: static, virtual_inertia: true },", ""),
            "physics.joint_on_non_rigid_pivot",
        );
        fails(
            &source.replace("rigid_body: { kind: dynamic, mass_kg: 1 },", ""),
            "physics.joint_on_non_rigid_pivot",
        );
        let fixed = source
            .replace(&format!("kind: {kind}"), "kind: fixed")
            .replace("rigid_body: { kind: static, virtual_inertia: true },", "")
            .replace("rigid_body: { kind: dynamic, mass_kg: 1 },", "");
        passes(&fixed);
    }
}

#[test]
fn group_children_use_the_actual_parent_link() {
    let source = r#"bzi 1
body = box(10mm, 10mm, 10mm)
parts = group { children: [
    node { name: moving, source: body, rigid_body: { kind: dynamic, mass_kg: 1 }, joint: { name: hinge, kind: continuous } }
] }
node { name: base, source: parts, rigid_body: { kind: dynamic, virtual_inertia: true } }
"#;
    passes(source);
    fails(
        &source.replace(", rigid_body: { kind: dynamic, virtual_inertia: true }", ""),
        "physics.joint_on_non_rigid_pivot",
    );
}

#[test]
fn loft_ring_sizes_must_match_unless_resampled() {
    let source = r#"bzi 1
option up_axis = +Y
body = loft { sections: [
    { profile: rect(1m, 1m), transform: { translate: [0, 2m, 0] } },
    { profile: circle(400mm, 8), transform: { rotate_deg: [0, 18deg, 0] } }
] }
node { source: body }
"#;
    fails(source, "equal ring sizes without resampling");
    passes(&source.replace("loft {", "loft { resample_segments: 8,"));
    passes(
        &source
            .replace("circle(400mm, 8)", "rect(800mm, 800mm)")
            .replace("18deg", "0deg"),
    );
}

#[test]
fn implicit_uv0_repacking_rejects_bound_normal_maps() {
    let source = r#"bzi 1
texture bump = normal_map { width: 16, height: 16, height_source: { kind: diamond_knurl, cells_u: 2, cells_v: 2, depth_bp: 500 } }
material finish { normal_texture: { texture: bump } }
material plain {}
stock = box(20mm, 20mm, 20mm)
painted = stock | paint(all, finish)
baked = bake_surface_maps { source: painted, resolution: 128, gutter_px: 4 }
node { source: baked }
"#;
    fails(source, "cannot re-unwrap UV0 with a Normal texture binding");
    fails(
        &source.replace(
            "paint(all, finish)",
            "paint(top, finish, assertion = non_empty)",
        ),
        "cannot re-unwrap UV0 with a Normal texture binding",
    );
    passes(&source.replace("paint(all, finish)", "paint(all, plain)"));
    passes(&source.replace("paint(all, finish)", "paint(tag(\"missing\"), finish)"));
    passes(&source.replace(
        "paint(all, finish)",
        "paint(all, finish) | paint(all, plain)",
    ));
    passes(&source.replace("stock | paint", "stock | auto_uv(45deg, 128, 8) | paint"));
    passes(&source.replace(
        "paint(all, finish)",
        "paint(all, finish) | auto_uv(45deg, 128, 8)",
    ));
    passes(&source.replace(
        "node { source: baked }",
        "node { source: baked | auto_uv(45deg, 128, 8) }",
    ));
    passes(&source.replace("source: painted, resolution:", "source: stock, resolution:"));
}

#[test]
fn implicit_atlas_decals_reject_bound_normal_maps() {
    let recipe = |mode: &str, upstream: &str| {
        format!(
            r#"bzi 1
option up_axis = +Y
texture bump = normal_map {{ width: 16, height: 16, height_source: {{ kind: diamond_knurl, cells_u: 2, cells_v: 2, depth_bp: 500 }} }}
material finish {{ normal_texture: {{ texture: bump }} }}
stock = box(20mm, 20mm, 20mm)
painted = stock | paint(all, finish){upstream}
label = painted | project_decal(top,
    planar {{ origin: [0, 10mm, 0], u_axis: [1, 0, 0], v_axis: [0, 0, -1], width: 16mm, height: 16mm, max_depth: 1mm, front_facing_only: true }},
    text {{ text: "A" }}, 128, 4{mode})
node {{ source: label }}
"#
        )
    };
    for mode in [", mode = atlas", ", mode = texture_bake", ""] {
        let source = recipe(mode, "");
        fails(
            &source,
            "cannot re-unwrap UV0 with a Normal texture binding",
        );
        passes(&recipe(mode, " | auto_uv(45deg, 128, 4)"));
        passes(&source.replace("[0, 10mm, 0]", "[0, 50mm, 0]"));
    }
    passes(&recipe(", mode = mesh_card", ""));
}

#[test]
fn integer_bindings_interpolate_names_and_string_expressions() {
    let source = r#"bzi 1
let k = 3
let negative: int = -9223372036854775808
let large: uint = 18446744073709551615
let zero: int = 0
let label = "part_{k}"
assert label == "part_3"
assert "{negative}" == "-9223372036854775808"
assert "{large}" == "18446744073709551615"
assert "{zero}_{label}" == "0_part_3"
material "mat_{k}" {}
body_{k} = box(10mm, 10mm, 10mm)
node { name: "part_{k}", source: body_{k}, material: "mat_{k}" }
"#;
    let report = check(source);
    assert!(report.passed(), "{:#?}", report.diagnostics);
    let parsed = parse_recipe_bzi(
        source,
        &ModelBudget::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        report.lowered_digest,
        Some(parsed.recipe().digest().unwrap())
    );
    assert!(parsed.recipe().materials.contains_key("mat_3"));
    assert!(parsed.recipe().defs.contains_key("body_3"));
    assert_eq!(parsed.recipe().roots[0].name.as_deref(), Some("part_3"));
    assert_eq!(parsed.recipe().roots[0].material.as_deref(), Some("mat_3"));
    for value in ["true", "3.0", "3mm", "[3]"] {
        let invalid = format!("bzi 1\nlet k = {value}\nlet label = \"part_{{k}}\"\n");
        assert!(!check(&invalid).passed());
        assert!(
            parse_recipe_bzi(
                &invalid,
                &ModelBudget::default(),
                &Default::default(),
                &Default::default()
            )
            .is_err()
        );
    }
}
