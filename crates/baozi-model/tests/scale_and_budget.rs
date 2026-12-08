use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::math::{invert_affine, scale};
use baozi_model::primitives::{make_box, make_cylinder, revolve_profile};
use baozi_model::recipe::{InstanceNode, NodeDef, TransformDef};
use baozi_model::{
    CompileOptions, ModelBudget, ModelError, ModelErrorKind, RecipeBuilder, compile_recipe,
};

fn compile_single(op: NodeDef, budget: &ModelBudget) -> Result<(), ModelError> {
    let recipe = RecipeBuilder::new()
        .box_part("unit", [1.0; 3])
        .define("part", op)
        .root(InstanceNode::new("part"))
        .build()?;
    compile_recipe(
        &recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )?;
    Ok(())
}

#[test]
fn micrometer_box_and_scaled_unit_cube_validate_and_compile() {
    let side: f64 = 1e-5;
    let small = make_box([side; 3]).unwrap();
    let mut scaled = make_box([1.0; 3]).unwrap();
    scaled.transform(&scale([side; 3])).unwrap();
    for mesh in [small, scaled] {
        let volume = mesh.validate_closed_manifold().unwrap().signed_volume;
        assert!((volume / side.powi(3) - 1.0).abs() < 1e-12);
    }

    let budget = ModelBudget::default();
    compile_single(NodeDef::Box { size: [side; 3] }, &budget).unwrap();
    compile_single(
        NodeDef::Transform {
            source: "unit".into(),
            transform: TransformDef {
                scale: [side; 3],
                ..TransformDef::default()
            },
        },
        &budget,
    )
    .unwrap();
}

#[test]
fn relative_thresholds_reject_negligible_volume_and_nearly_dependent_axes() {
    assert_eq!(
        make_box([1.0, 1.0, 1e-13]).unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
    let transform = [
        [1e6, 1e6, 0.0, 0.0],
        [0.0, 1e-7, 0.0, 0.0],
        [0.0, 0.0, 1e6, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    assert_eq!(
        invert_affine(&transform).unwrap_err().kind,
        ModelErrorKind::SingularTransform
    );
    assert_eq!(
        invert_affine(&scale([1.0, 0.0, 1.0])).unwrap_err().kind,
        ModelErrorKind::SingularTransform
    );
}

#[test]
fn cylinder_compiles_with_raised_segment_budget() {
    let segments = 513;
    assert_eq!(
        make_cylinder(1.0, 1.0, 2.0, segments).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    let budget = ModelBudget {
        max_segments: 1024,
        ..ModelBudget::default()
    };
    compile_single(
        NodeDef::Cylinder {
            radius_bottom: 1.0,
            radius_top: 1.0,
            height: 2.0,
            segments,
            circumscribed: false,
        },
        &budget,
    )
    .unwrap();
}

#[test]
fn revolution_compiles_with_raised_profile_budget() {
    let max_profile_points = ModelBudget::default().max_profile_points + 1;
    // Subdivide the axial edge so the profile exceeds the default limit while
    // the solid still has only two rings and two poles.
    let axial_points = max_profile_points - 3;
    let mut points_rz = vec![[0.0, -1.0], [1.0, -1.0], [1.0, 1.0]];
    points_rz.extend((0..axial_points).map(|i| [0.0, 1.0 - 2.0 * i as f64 / axial_points as f64]));
    let segments = 8;
    assert_eq!(
        revolve_profile(&points_rz, segments).unwrap_err().kind,
        ModelErrorKind::BudgetExceeded
    );
    let budget = ModelBudget {
        max_profile_points,
        ..ModelBudget::default()
    };
    compile_single(
        NodeDef::Revolve {
            points_rz,
            segments,
        },
        &budget,
    )
    .unwrap();
}
