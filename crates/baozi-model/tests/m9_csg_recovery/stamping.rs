use crate::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid};
use crate::material::{MaterialSlotId, OriginSet};
use crate::math::{IDENTITY, cross, dot, scale, translate};
use crate::mesh::PolyMesh;
use crate::primitives::make_box;
use crate::{ModelBudget, ModelErrorKind, ModelLedger};

const CONTROL: CsgControl<'static> = CsgControl {
    cancel: None,
    deadline: None,
};

fn cut(a: &ManifoldSolid, b: &ManifoldSolid, ledger: &mut ModelLedger) -> ManifoldSolid {
    a.boolean(
        b,
        BooleanOp::Difference,
        CsgEngineKind::Exact,
        ledger,
        CONTROL,
    )
    .unwrap()
}

fn names(mesh: &PolyMesh, origins: &OriginSet) -> Vec<String> {
    let OriginSet::Assigned(ids) = origins else {
        panic!("expected explicit provenance")
    };
    ids.iter()
        .map(|&id| mesh.origins.resolve(id).unwrap().to_owned())
        .collect()
}

#[test]
fn stamping_nested_and_reentered_operands_unions_names_without_touching_originless_faces() {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let mut stock = make_box([8.0, 4.0, 6.0]).unwrap();
    let z = stock.origins.intern("legacy_z");
    let a = stock.origins.intern("legacy_a");
    stock.faces[0].meta.origins = OriginSet::Assigned(Vec::new());
    stock.faces[0].meta.material = MaterialSlotId(2);
    stock.faces[1].meta.origins = OriginSet::Assigned(vec![z, a, z]);
    stock.faces[1].meta.material = MaterialSlotId(3);
    let unstamped =
        ManifoldSolid::from_mesh(&stock, &IDENTITY, None, &mut ledger, CONTROL).unwrap();
    let mut body = unstamped.clone();
    body.stamp_origin("body", &mut ledger, CONTROL).unwrap();
    assert!(
        unstamped
            .provenance()
            .runs
            .values()
            .all(|run| run.origin_names.is_empty())
    );
    let tool = make_box([1.0, 6.0, 1.0]).unwrap();
    let mut first_tool = ManifoldSolid::from_mesh(
        &tool,
        &translate([-2.0, 0.0, 0.0]),
        Some(MaterialSlotId(4)),
        &mut ledger,
        CONTROL,
    )
    .unwrap();
    let mut second_tool = ManifoldSolid::from_mesh(
        &tool,
        &translate([2.0, 0.0, 0.0]),
        Some(MaterialSlotId(5)),
        &mut ledger,
        CONTROL,
    )
    .unwrap();
    first_tool
        .stamp_origin("first_tool", &mut ledger, CONTROL)
        .unwrap();
    second_tool
        .stamp_origin("detail", &mut ledger, CONTROL)
        .unwrap();
    let mut first_cut = cut(&body, &first_tool, &mut ledger);
    first_cut
        .stamp_origin("assembly", &mut ledger, CONTROL)
        .unwrap();
    first_cut
        .stamp_origin("assembly", &mut ledger, CONTROL)
        .unwrap();
    let nested = cut(&first_cut, &second_tool, &mut ledger);
    let polygons = nested
        .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
        .unwrap();
    assert_eq!(
        polygons.origins.names().collect::<Vec<_>>(),
        [
            "assembly",
            "body",
            "detail",
            "first_tool",
            "legacy_a",
            "legacy_z"
        ]
    );
    let mut materials = [0; 6];
    for face in &polygons.faces {
        let expected: &[&str] = match face.meta.material.0 {
            0 => &["assembly", "body"],
            2 => &[],
            3 => &["assembly", "body", "legacy_a", "legacy_z"],
            4 => &["assembly", "first_tool"],
            5 => &["detail"],
            _ => unreachable!(),
        };
        assert_eq!(names(&polygons, &face.meta.origins), expected);
        materials[face.meta.material.0 as usize] += 1;
    }
    assert!(
        materials
            .into_iter()
            .enumerate()
            .all(|(id, count)| id == 1 || count > 0)
    );

    let mut reentered =
        ManifoldSolid::from_mesh(&polygons, &IDENTITY, None, &mut ledger, CONTROL).unwrap();
    reentered
        .stamp_origin("later", &mut ledger, CONTROL)
        .unwrap();
    let reentered = reentered
        .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
        .unwrap();
    for face in &reentered.faces {
        let actual = names(&reentered, &face.meta.origins);
        if face.meta.material == MaterialSlotId(2) {
            assert!(actual.is_empty());
        } else {
            assert!(actual.iter().any(|name| name == "later"));
        }
    }
}

#[test]
fn a_rejected_stamp_does_not_partially_change_run_records() {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let mesh = make_box([3.0; 3]).unwrap();
    let first = ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger, CONTROL).unwrap();
    let second = first.transform(&translate([1.0, 0.0, 0.0])).unwrap();
    let mut both = cut(&first, &second, &mut ledger);
    let mut budget = ModelBudget {
        max_memory_bytes: 0,
        ..ModelBudget::default()
    };
    // Admit exactly one run's allocation so the failure happens after staging a change.
    let mut one_run = first.clone();
    let mut trial = ModelLedger::new(&ModelBudget::default());
    one_run.stamp_origin("body", &mut trial, CONTROL).unwrap();
    budget.max_memory_bytes = trial.usage().memory_bytes;
    let mut tight = ModelLedger::new(&budget);
    let error = both.stamp_origin("body", &mut tight, CONTROL).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(
        both.provenance()
            .runs
            .values()
            .all(|run| run.origin_names.is_empty())
    );
}

#[test]
fn raw_visitation_has_outward_reflected_winding_and_observes_cancellation() {
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let mesh = make_box([2.0; 3]).unwrap();
    let solid =
        ManifoldSolid::from_mesh(&mesh, &scale([-0.5, 1.0, 1.0]), None, &mut ledger, CONTROL)
            .unwrap();
    let mat = scale([-2.0, 3.0, 0.5]);
    let mut count = 0;
    let mut volume = 0.0;
    solid
        .visit_raw_triangles(&mat, &mut ledger, CONTROL, |[a, b, c]| {
            count += 1;
            volume += dot(a, cross(b, c)) / 6.0;
        })
        .unwrap();
    assert_eq!(count, 12);
    assert!((volume - 12.0).abs() < 1e-10);

    let cancel = baozi_core::CancellationToken::new();
    let control = CsgControl {
        cancel: Some(&cancel),
        deadline: None,
    };
    let error = solid
        .visit_raw_triangles(&mat, &mut ledger, control, |_| cancel.cancel())
        .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
}
