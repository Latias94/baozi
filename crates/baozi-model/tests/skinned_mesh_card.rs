use baozi_core::GeometryRoleFlags;
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::NodeDef;
use baozi_model::recipe::text::{
    NullResolver, TextCheckReport, TextDiagnosticSeverity, check_recipe_bzi, check_recipe_graph,
    parse_recipe_bzi,
};
use baozi_model::rig::{SkinBindDef, WeightStrategy};
use baozi_model::{
    CompiledModel, ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};

const SKIN: &str = "{ skeleton: rig, weights: { kind: rigid, joint: base } }";

const WRAPPED: &str = r#"
material paint { base_color: [0.2, 0.4, 0.8, 1.0] }
baked = card | bake_surface_maps(resolution = 64, gutter_px = 2)
painted = baked | paint_material(all, paint)
parts = group { children: [{ name: panel, source: painted }] }
wrapped = parts | transform(translate = [2mm, 0, 0]) | array_linear(1, [25mm, 0, 0])
"#;

const DIRECT: &str = "node { name: panel, source: card, skin: SKIN }";
const GROUP: &str = "node { name: arm, source: wrapped, skin: SKIN }";
const INHERITED: &str = "node { name: arm, source: body, skin: SKIN, children: [
    { name: socket_frame, children: [{ name: panel, source: card }] }
] }";

fn source(mode: &str, definitions: &str, root: &str) -> String {
    format!(
        r#"bzi 1
option up_axis = +Y
skeleton rig {{ joints: [{{ name: base }}] }}
body = box(20mm, 2mm, 20mm)
card = body | project_decal(
    top,
    planar {{ origin: [0mm, 1mm, 0mm], u_axis: [1, 0, 0], v_axis: [0, 0, -1],
        width: 20mm, height: 20mm, max_depth: 1mm, front_facing_only: true }},
    text {{ text: "OK" }}, 64, 2, mode = {mode}
)
{definitions}
{root}
"#,
    )
}

fn check(source: &str) -> TextCheckReport {
    check_with_budget(source, &ModelBudget::default())
}

fn check_with_budget(source: &str, budget: &ModelBudget) -> TextCheckReport {
    check_recipe_bzi(
        source,
        &Default::default(),
        budget,
        &Default::default(),
        &Default::default(),
        CsgControl::default(),
        &NullResolver,
    )
}

fn parse(source: &str) -> Recipe {
    parse_recipe_bzi(
        source,
        &Default::default(),
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .recipe()
    .clone()
}

fn compile(recipe: &Recipe) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &Default::default(),
        &Default::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn skin_bind() -> SkinBindDef {
    SkinBindDef {
        skeleton: Some("rig".into()),
        from_placement: None,
        skin_index: None,
        weights: WeightStrategy::Rigid {
            joint: "base".into(),
        },
    }
}

#[test]
fn check_reports_the_offending_skin_or_placement_span() {
    for (definitions, root, expected_span) in [
        ("", DIRECT, SKIN),
        (WRAPPED, GROUP, "{ name: panel, source: painted }"),
        ("", INHERITED, "{ name: panel, source: card }"),
    ] {
        let roots = format!("node {{ source: card }}\n{}", root.replace("SKIN", SKIN));
        assert_mesh_card_error(&source("mesh_card", definitions, &roots), expected_span);
    }
}

#[test]
fn projecting_a_mesh_card_onto_a_group_checks_the_members_skin() {
    let source = source("mesh_card", "", "node { name: arm, source: card }").replace(
        "card = body |",
        &format!(
            "parts = group {{ children: [{{ name: panel, source: body, skin: {SKIN} }}] }}\ncard = parts |"
        ),
    );
    assert_mesh_card_error(&source, SKIN);
}

fn assert_mesh_card_error(source: &str, expected_span: &str) {
    let report = check(source);
    assert!(!report.passed(), "{source}\n{report:?}");
    let diagnostic = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.severity == TextDiagnosticSeverity::Error)
        .unwrap();
    assert_eq!(diagnostic.code, "bzi.skinned_mesh_card", "{diagnostic:?}");
    let span = diagnostic.span.unwrap();
    assert_eq!(&source[span.start..span.end], expected_span);
    assert_eq!(span.start_position(source), diagnostic.location);
    assert!(
        diagnostic.message.contains("mode: texture_bake"),
        "{diagnostic:?}"
    );
}

#[test]
fn compile_reports_the_exact_visual_placement_path() {
    for (definitions, root, path) in [
        ("", DIRECT, "panel"),
        (WRAPPED, GROUP, "arm/@0/@0/panel"),
        ("", INHERITED, "arm/@0/socket_frame/@0/panel"),
    ] {
        let mut recipe = parse(&source(
            "mesh_card",
            definitions,
            &root.replace(", skin: SKIN", ""),
        ));
        recipe.roots[0].skin = Some(skin_bind());
        let error = check_recipe_graph(
            &recipe,
            &mut ModelLedger::new(&ModelBudget::default()),
            CsgControl::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("mesh_card"), "{error}");
        assert_eq!(error.node.as_deref(), Some("panel"), "{error}");
        let Err(error) = compile(&recipe) else {
            panic!("mesh card compiled on skinned placement {path}");
        };
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("mesh_card"), "{error}");
        assert_eq!(error.node.as_deref(), Some(path), "{error}");
    }
}

#[test]
fn children_of_a_skinned_link_part_inherit_its_skin() {
    let group = "parts = group { children: [{ name: arm, source: body, skin: SKIN,
        children: [{ name: panel, source: card }] }] }";
    let root = "node { name: link, source: parts, collision: body }";
    assert_mesh_card_error(
        &source("mesh_card", &group.replace("SKIN", SKIN), root),
        "{ name: panel, source: card }",
    );
    let mut recipe = parse(&source(
        "mesh_card",
        &group.replace(", skin: SKIN", ""),
        root,
    ));
    let NodeDef::Group { children } = recipe.defs.get_mut("parts").unwrap() else {
        panic!("expected group");
    };
    children[0].skin = Some(skin_bind());
    let Err(error) = compile(&recipe) else {
        panic!("mesh card compiled below skinned link part");
    };
    assert!(error.message.contains("mesh_card"), "{error}");
    assert_eq!(error.node.as_deref(), Some("link/@0/arm/@0/panel"));
}

#[test]
fn an_independent_child_link_can_deliver_an_unskinned_card() {
    let root = "node { name: arm, source: body, skin: SKIN, children: [
        { name: panel, source: card, collision: body }
    ] }";
    let recipe = source("mesh_card", "", &root.replace("SKIN", SKIN));
    let report = check(&recipe);
    assert!(report.passed(), "{report:?}");
    let scene = compile(&parse(&recipe)).unwrap().scene;
    assert_eq!(
        scene
            .mesh_instances
            .iter()
            .filter(|instance| instance.skin.is_some())
            .count(),
        1
    );
    assert!(scene.mesh_instances.iter().any(|instance| {
        instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY && instance.skin.is_none()
    }));
}

#[test]
fn unskinned_mesh_card_and_skinned_texture_bakes_are_delivered() {
    let unskinned = source("mesh_card", "", "node { name: panel, source: card }");
    let report = check(&unskinned);
    assert!(report.passed(), "{report:?}");
    let scene = compile(&parse(&unskinned)).unwrap().scene;
    assert!(scene.mesh_instances.iter().any(|instance| {
        instance.collision_role == GeometryRoleFlags::DECAL_OVERLAY && instance.skin.is_none()
    }));

    for mode in ["texture_bake", "atlas"] {
        let baked = source(mode, "", &INHERITED.replace("SKIN", SKIN));
        let report = check(&baked);
        assert!(report.passed(), "{mode}: {report:?}");
        let scene = compile(&parse(&baked)).unwrap().scene;
        assert_eq!(scene.skins.len(), 1);
        assert_eq!(scene.mesh_instances.len(), 2);
        assert!(
            scene
                .mesh_instances
                .iter()
                .all(|instance| instance.skin.is_some())
        );
        assert!(!scene.images.is_empty());
    }
}

#[test]
fn collision_proxy_and_collision_source_do_not_deliver_mesh_cards() {
    let source = source(
        "mesh_card",
        "proxy = card | collision_proxy(kind = box)",
        &"node { name: arm, source: proxy, collision: card, skin: SKIN }".replace("SKIN", SKIN),
    );
    let report = check(&source);
    assert!(report.passed(), "{report:?}");
    let scene = compile(&parse(&source)).unwrap().scene;
    assert!(
        scene
            .mesh_instances
            .iter()
            .any(|instance| instance.skin.is_some())
    );
    assert!(scene.mesh_instances.iter().any(|instance| {
        instance.collision_role == GeometryRoleFlags::COLLIDER_ONLY && instance.skin.is_none()
    }));
    assert!(
        scene
            .mesh_instances
            .iter()
            .all(|instance| { instance.collision_role != GeometryRoleFlags::DECAL_OVERLAY })
    );
}

#[test]
fn visual_traversal_preserves_cycle_and_depth_diagnostics() {
    let cycles = source(
        "mesh_card",
        "outer = group { children: [{ source: inner }] }\ninner = outer | transform(translate = [1mm, 0, 0])",
        &"node { source: outer, skin: SKIN }".replace("SKIN", SKIN),
    );
    let report = check(&cycles);
    assert!(!report.passed(), "{report:?}");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "bzi.definition_cycle"),
        "{report:?}"
    );

    let wrapped = source("mesh_card", WRAPPED, &GROUP.replace("SKIN", SKIN));
    let report = check_with_budget(&wrapped, &{
        let mut budget = ModelBudget::default();
        budget.max_depth = 5;
        budget
    });
    assert!(!report.passed(), "{report:?}");
    assert!(
        report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "bzi.budget_exceeded" && diagnostic.message.contains("nesting depth")
        }),
        "{report:?}"
    );
}

#[test]
fn visual_traversal_uses_recipe_graph_depth() {
    use std::fmt::Write;

    let mut groups = "part0 = body | transform(translate = [1mm, 0, 0])\n".to_owned();
    for index in 1..=35 {
        writeln!(
            groups,
            "part{index} = group {{ children: [{{ source: part{} }}] }}",
            index - 1
        )
        .unwrap();
    }
    let root = "node { source: card }\nnode { source: part35, skin: SKIN }";
    let recipe = source("mesh_card", &groups, &root.replace("SKIN", SKIN));
    let report = check(&recipe);
    assert!(report.passed(), "{report:?}");
}
