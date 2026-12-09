use baozi_core::{MeshInstanceId, Scene};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::recipe::text::{
    NullResolver, check_recipe_bzi, format_recipe_bzi, format_source_bzi, parse_recipe_bzi,
};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, Recipe, compile_recipe,
};

const LOCAL: &str = r#"bzi 1
body_mesh = box(2m, 1m, 1m)
skeleton rig { joints: [{ name: spine }] }
node { name: tunic, source: body_mesh, skin: { skeleton: rig, weights: {
    kind: transfer, source: body, max_distance: 20cm, source_regions: [chest],
} } }
node { name: body, source: body_mesh, skin: { skeleton: rig, weights: { kind: bone_heat } } }
"#;

#[test]
fn resolved_weight_strategies_round_trip_with_their_defaults() {
    let budget = ModelBudget::default();
    let parse = |source| {
        parse_recipe_bzi(source, &budget, &Default::default(), &Default::default()).unwrap()
    };
    let parsed = parse(LOCAL);
    let json = parsed.recipe().to_canonical_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&json).unwrap();
    let heat = &wire["roots"][1]["skin"]["weights"];
    assert_eq!(
        heat,
        &serde_json::json!({
            "kind": "bone_heat", "max_influences": 4, "diffusion": 1.0, "max_iterations": 200,
        })
    );
    let transfer = &wire["roots"][0]["skin"]["weights"];
    assert_eq!(transfer["max_distance"], 0.2);
    assert_eq!(transfer["max_influences"], 4);
    let recipe = Recipe::from_json_bounded(json.as_bytes(), &budget).unwrap();
    let canonical = format_recipe_bzi(&recipe, &budget, &Default::default()).unwrap();
    let readback = parse(&canonical);
    assert_eq!(readback.recipe().to_canonical_json().unwrap(), json);
    let digest = recipe.digest().unwrap();
    assert_eq!(readback.recipe().digest().unwrap(), digest);
    assert_eq!(
        format_recipe_bzi(readback.recipe(), &budget, &Default::default()).unwrap(),
        canonical,
    );
    let fmt = |source| format_source_bzi(source, &budget, &Default::default()).unwrap();
    assert_eq!(fmt(&fmt(LOCAL)), fmt(LOCAL));
    assert_eq!(
        check(LOCAL).lowered_digest.as_deref(),
        Some(digest.as_str())
    );
}

fn check(source: &str) -> baozi_model::recipe::text::TextCheckReport {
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

fn build(source: &str) -> Result<Scene, ModelError> {
    let budget = ModelBudget::default();
    let parsed =
        parse_recipe_bzi(source, &budget, &Default::default(), &Default::default()).unwrap();
    compile_recipe(
        parsed.recipe(),
        &budget,
        &CompileOptions::default(),
        &mut MemoryAssetResolver::new(),
        CsgControl::default(),
    )
    .map(|result| result.scene)
}

fn mesh(scene: &Scene, name: &str) -> MeshInstanceId {
    scene
        .mesh_instances_iter()
        .find(|(_, instance)| scene[instance.mesh].name.as_deref() == Some(name))
        .unwrap()
        .0
}

const BLENDED: &str = r#"bzi 1
body_mesh = box(2m, 2m, 2m)
patch = box(20cm, 20cm, 20cm)
skeleton rig { joints: [{ name: spine }, { name: arm, parent: spine }] }
node { name: front, source: patch, transform: { translate: [4.2m, 3.4m, 0.25m] }, skin: {
    skeleton: rig, weights: { kind: transfer, source: lining, max_influences: 1 },
} }
node { name: lining, source: patch, transform: { translate: [4.2m, 3.25m, 0.25m] }, skin: {
    skeleton: rig, weights: { kind: transfer, source: body, source_regions: [cap_top], max_distance: 36cm },
} }
node { name: body, source: body_mesh, transform: { translate: [4m, 2m, 0m] }, skin: {
    skeleton: rig, weights: { kind: axis_gradient, axis: [1, 0, 0], stops: [
        { coord: 3m, joint: spine }, { coord: 5m, joint: arm },
    ] },
} }
"#;

#[test]
fn forward_local_transfer_interpolates_barycentrically_in_bind_space() {
    let report = check(BLENDED);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let scene = build(BLENDED).unwrap();
    assert_eq!(scene.skins.len(), 1);
    assert!(
        scene
            .roots
            .iter()
            .filter_map(|&id| scene[id].name.as_deref())
            .eq(["front", "lining", "body"])
    );
    for name in ["lining", "front"] {
        let instance = mesh(&scene, name);
        assert_eq!(scene[instance].skin, scene[mesh(&scene, "body")].skin);
        for primitive in &scene[scene[instance].mesh].primitives {
            for i in 0..primitive.positions.len() {
                let [x, _, _] = primitive.positions.get_f64(i);
                let (joints, weights) = primitive.influences.as_ref().unwrap().row(i).unwrap();
                assert_eq!(weights.iter().sum::<f32>(), 1.0);
                assert_eq!(joints[0], 1);
                if name == "front" {
                    assert_eq!(weights, [1.0]);
                } else {
                    assert_eq!(joints, [1, 0]);
                    let arm = (x - 3.0) / 2.0;
                    assert!(
                        (f64::from(weights[0]) - arm).abs() < 1e-7,
                        "{x}: {weights:?}"
                    );
                    assert!((f64::from(weights[1]) - (1.0 - arm)).abs() < 1e-7);
                }
            }
        }
    }
    assert_eq!(scene, build(BLENDED).unwrap());
}

#[test]
fn unknown_regions_and_excessive_bind_distances_are_reported_at_the_target() {
    for (source, diagnostic) in [
        (
            BLENDED.replace("[cap_top]", "[cap_top, unknown_region]"),
            "source region \"unknown_region\"",
        ),
        (
            BLENDED.replace("[cap_top]", "[cap_bottom]"),
            "exceeding max_distance 0.36 m",
        ),
        (
            BLENDED.replace("36cm", "10cm"),
            "exceeding max_distance 0.1 m",
        ),
    ] {
        assert!(check(&source).passed());
        let error = build(&source).unwrap_err();
        assert!(error.message.contains(diagnostic), "{error}");
        assert!(error.to_string().contains("lining"), "{error}");
    }
}

#[test]
fn transfer_rejects_cycles_missing_sources_unskinned_sources_and_distinct_skins() {
    for (source, kind, diagnostic) in [
        (
            BLENDED.replace(
                "kind: transfer, source: body",
                "kind: transfer, source: front",
            ),
            ModelErrorKind::CycleDetected,
            "front -> lining -> front",
        ),
        (
            BLENDED.replace(
                "kind: transfer, source: body",
                "kind: transfer, source: missing",
            ),
            ModelErrorKind::UnknownReference,
            "unknown placement \"missing\"",
        ),
    ] {
        let report = check(&source);
        assert!(!report.passed());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|error| error.message.contains(diagnostic)),
            "{:?}",
            report.diagnostics
        );
        let error = build(&source).unwrap_err();
        assert_eq!(error.kind, kind, "{error}");
        assert!(error.message.contains(diagnostic), "{error}");
    }

    let (before, _) = BLENDED.split_once("node { name: body,").unwrap();
    let unskinned = format!("{before}node {{ name: body, source: body_mesh }}");
    let error = build(&unskinned).unwrap_err();
    assert!(
        error
            .message
            .contains("\"body\" is not a skinned placement"),
        "{error}"
    );

    let (before, body) = BLENDED.rsplit_once("node { name: body,").unwrap();
    let other_skin = format!("{before}node {{ name: other, children: [{{ name: body,{body}] }}");
    let error = build(&other_skin).unwrap_err();
    assert!(
        error.message.contains("\"body\" uses a different SkinId"),
        "{error}"
    );
}

#[test]
fn heat_rejects_an_exterior_only_palette_and_checks_static_settings() {
    let source = LOCAL.replace(
        "{ name: spine }",
        "{ name: spine, transform: { translate: [8m, 0, 0] } }",
    );
    let report = check(&source);
    assert!(report.passed(), "{:?}", report.diagnostics);
    let error = build(&source).unwrap_err();
    assert!(
        error.message.contains("component 0") && error.message.contains("unseeded"),
        "{error}"
    );

    for (original, replacement, field) in [
        ("20cm", "0m", "max_distance"),
        ("20cm", "-1m", "max_distance"),
        (
            "kind: transfer",
            "kind: transfer, max_influences: 5",
            "max_influences",
        ),
        (
            "kind: bone_heat",
            "kind: bone_heat, diffusion: 0",
            "diffusion",
        ),
        (
            "kind: bone_heat",
            "kind: bone_heat, max_iterations: 513",
            "max_iterations",
        ),
        (
            "kind: bone_heat",
            "kind: bone_heat, allowed_bones: [absent]",
            "absent",
        ),
    ] {
        let report = check(&LOCAL.replace(original, replacement));
        assert!(!report.passed());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|error| error.message.contains(field)),
            "{:?}",
            report.diagnostics
        );
    }
}
