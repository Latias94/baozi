//! Declarative sweep paths, scale knots and compiler admission.

use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::profile::Profile2D;
use baozi_model::recipe::{InstanceNode, NodeDef, PathSpec};
use baozi_model::{
    CompileOptions, CompiledModel, ModelBudget, ModelError, ModelErrorKind, Path3D, Recipe,
    RecipeBuilder, compile_recipe,
};
use serde_json::json;

fn line(ys: &[f64]) -> Path3D {
    Path3D::polyline(ys.iter().map(|&y| [0.0, y, 0.0]).collect(), false).unwrap()
}

fn sweep_recipe(
    path: impl Into<PathSpec>,
    scale_end: Option<f64>,
    profile_scale_curve: Option<Vec<[f64; 2]>>,
) -> Result<Recipe, ModelError> {
    RecipeBuilder::new()
        .define(
            "sweep",
            NodeDef::Sweep {
                profile: Profile2D::rect(1.0, 1.0).unwrap(),
                path: path.into(),
                scale_end,
                profile_scale_curve,
            },
        )
        .root(InstanceNode::new("sweep"))
        .build()
}

fn compile(recipe: &Recipe, max_segments: u32) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        &ModelBudget {
            max_segments,
            ..Default::default()
        },
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn triangles(model: &CompiledModel) -> usize {
    let mesh = &model.scene[model.scene.mesh_instances[0].mesh];
    mesh.primitives.iter().map(|p| p.corner_count() / 3).sum()
}

#[test]
fn path_wire_preserves_legacy_shape_and_rejects_mixed_fields() {
    let path = line(&[0.0, 4.0]);
    let legacy = serde_json::to_string(&path).unwrap();
    assert_eq!(
        serde_json::to_string(&PathSpec::from(path.clone())).unwrap(),
        legacy
    );
    assert_eq!(
        serde_json::from_str::<PathSpec>(&legacy).unwrap(),
        PathSpec::Polyline(path)
    );

    for wire in [
        json!({"kind":"arc", "center":[0,0,0], "radius":8, "normal":[0,0,1],
            "start_dir":[1,0,0], "angle_deg":90, "segments":8}),
        json!({"kind":"cubic_bezier", "p0":[0,0,0], "p1":[0,1,0], "p2":[0,2,0],
            "p3":[0,3,0], "segments":8}),
        json!({"kind":"catmull_rom", "control_points":[[0,0,0],[0,1,0]], "segments_per_span":8}),
    ] {
        let parsed = serde_json::from_value::<PathSpec>(wire.clone()).unwrap();
        let emitted = serde_json::to_value(&parsed).unwrap();
        assert_eq!(emitted["kind"], wire["kind"]);
        assert_eq!(serde_json::from_value::<PathSpec>(emitted).unwrap(), parsed);
        let mut mixed = wire;
        mixed["points"] = json!([[0, 0, 0], [0, 4, 0]]);
        assert!(serde_json::from_value::<PathSpec>(mixed).is_err());
    }
    for mixed in [
        json!({"points":[[0,0,0],[0,4,0]], "segments":8}),
        json!({"points":[[0,0,0],[0,4,0]], "kind":"polyline"}),
    ] {
        assert!(serde_json::from_value::<PathSpec>(mixed).is_err());
    }
}

#[test]
fn compiler_uses_the_callers_curve_segment_limit() {
    let segments = 513;
    let recipe = RecipeBuilder::new()
        .sweep(
            "sweep",
            Profile2D::rect(1.0, 1.0).unwrap(),
            PathSpec::CubicBezier {
                p0: [0.0, 0.0, 0.0],
                p1: [0.0, 513.0, 0.0],
                p2: [0.0, 1026.0, 0.0],
                p3: [0.0, 1539.0, 0.0],
                segments,
                up_hint: None,
                twist_deg: 0.0,
            },
            None,
        )
        .root(InstanceNode::new("sweep"))
        .build()
        .unwrap();
    let err = compile(&recipe, segments - 1).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.contains("segments"));
    assert_eq!(triangles(&compile(&recipe, segments).unwrap()), 8 * 513 + 4);
}

#[test]
fn scale_knots_insert_an_exact_midpoint_bulge() {
    let curve = vec![[0.0, 1.0], [0.5, 2.0], [1.0, 1.0]];
    let recipe = RecipeBuilder::new()
        .sweep_with_scale_curve(
            "sweep",
            Profile2D::rect(1.0, 1.0).unwrap(),
            line(&[0.0, 4.0]),
            curve.clone(),
        )
        .root(InstanceNode::new("sweep"))
        .build()
        .unwrap();
    let err = compile(&recipe, 1).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.contains("segments"));

    for (recipe, expected) in [
        (recipe, vec![(0.0, 0.5), (2.0, 1.0), (4.0, 0.5)]),
        (
            sweep_recipe(line(&[0.0, 1.0, 4.0]), None, Some(curve)).unwrap(),
            vec![(0.0, 0.5), (1.0, 0.75), (2.0, 1.0), (4.0, 0.5)],
        ),
    ] {
        let segments = (expected.len() - 1) as u32;
        let model = compile(&recipe, segments).unwrap();
        assert_eq!(triangles(&model), 8 * segments as usize + 4);
        let mesh = &model.scene[model.scene.mesh_instances[0].mesh];
        let mut seen = vec![false; expected.len()];
        for primitive in &mesh.primitives {
            for corner in 0..primitive.corner_count() {
                let [x, y, z] = primitive.positions.get_f64(primitive.vertex_index(corner));
                let station = expected.iter().position(|&(at, _)| y == at).unwrap();
                assert_eq!([x.abs(), z.abs()], [expected[station].1; 2]);
                seen[station] = true;
            }
        }
        assert!(seen.into_iter().all(|seen| seen));
    }
}

#[test]
fn closed_curve_merges_coincident_knots_and_welds_at_matching_endpoints() {
    let path = PathSpec::Arc {
        center: [-0.0; 3],
        radius: 8.0,
        normal: [-0.0, 0.0, 1.0],
        start_dir: [1.0, -0.0, 0.0],
        angle_deg: 360.0,
        segments: 16,
        up_hint: Some([0.0, 0.0, 1.0]),
        twist_deg: -0.0,
    };
    let recipe = sweep_recipe(
        path.clone(),
        None,
        Some(vec![[-0.0, 1.0], [0.5, 2.0], [1.0, 1.0 + 5e-10]]),
    )
    .unwrap();
    assert!(!serde_json::to_string(&recipe).unwrap().contains("-0.0"));
    assert_eq!(triangles(&compile(&recipe, 16).unwrap()), 8 * 16);

    let invalid = sweep_recipe(path, None, Some(vec![[0.25, 1.0], [0.75, 2.0]])).unwrap();
    let err = compile(&invalid, 16).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("matching endpoint scales"));
}

#[test]
fn large_circular_arc_reuses_the_midpoint_at_its_segment_limit() {
    let path = PathSpec::Arc {
        center: [0.0; 3],
        radius: 1_000.0,
        normal: [0.0, 0.0, 1.0],
        start_dir: [1.0, 0.0, 0.0],
        angle_deg: 360.0,
        segments: 64,
        up_hint: Some([0.0, 0.0, 1.0]),
        twist_deg: 0.0,
    };
    let recipe = sweep_recipe(path, None, Some(vec![[0., 1.], [0.5, 2.], [1., 1.]])).unwrap();
    assert_eq!(triangles(&compile(&recipe, 64).unwrap()), 8 * 64);
}

#[test]
fn sweep_rejects_invalid_scale_curves() {
    for (scale_end, knots) in [
        (None, vec![]),
        (None, vec![[0.5, 1.0], [0.5, 2.0]]),
        (None, vec![[0.5, 1.0], [0.25, 2.0]]),
        (None, vec![[-0.1, 1.0]]),
        (None, vec![[1.1, 1.0]]),
        (None, vec![[0.0, 0.0]]),
        (None, vec![[0.0, -1.0]]),
        (None, vec![[f64::NAN, 1.0]]),
        (None, vec![[0.0, f64::INFINITY]]),
        (Some(1.0), vec![[0.0, 1.0]]),
    ] {
        let result = sweep_recipe(line(&[0.0, 4.0]), scale_end, Some(knots.clone()))
            .and_then(|recipe| compile(&recipe, 4));
        assert_eq!(
            result.unwrap_err().kind,
            ModelErrorKind::InvalidRecipe,
            "{knots:?}"
        );
    }
}

#[test]
fn compiler_rejects_invalid_analytic_paths() {
    for wire in [
        json!({"kind":"arc", "center":[0,0,0], "radius":0, "normal":[0,0,1],
            "start_dir":[1,0,0], "angle_deg":90, "segments":8}),
        json!({"kind":"cubic_bezier", "p0":[0,0,0], "p1":[0,0,0], "p2":[0,0,0],
            "p3":[0,0,0], "segments":8}),
        json!({"kind":"catmull_rom", "control_points":[[0,0,0]], "segments_per_span":8}),
    ] {
        let path = serde_json::from_value::<PathSpec>(wire).unwrap();
        let recipe = sweep_recipe(path, None, None).unwrap();
        assert_eq!(
            compile(&recipe, 8).unwrap_err().kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}
