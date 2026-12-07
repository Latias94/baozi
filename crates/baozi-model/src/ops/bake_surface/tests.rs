use baozi_core::CancellationToken;

use crate::budget::ModelBudget;
use crate::mesh::{EdgeMarks, FaceId};
use crate::primitives::make_box;

use super::*;

fn wear() -> EdgeWearSpec {
    EdgeWearSpec {
        wear_color: [1.0; 3],
        wear_roughness: 0.5,
        wear_metallic: 1.0,
        dihedral_threshold_deg: 30.0,
        wear_width_m: 0.4,
        intensity: 0.5,
    }
}

#[test]
fn marked_edges_do_not_wear_even_when_convex() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let top = mesh
        .faces
        .iter()
        .position(|face| {
            face.corners
                .iter()
                .all(|corner| mesh.positions[corner.vertex.0 as usize][1] == 1.0)
        })
        .unwrap();
    mesh.set_face_tessellation(FaceId(top as u32), vec![[0, 1, 2], [0, 2, 3]])
        .unwrap();
    let sample = |mesh: &PolyMesh| {
        let control = CsgControl::default();
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let baker =
            SurfaceBaker::new(mesh, &[], Some(&wear()), None, &mut ledger, control).unwrap();
        baker
            .sample(
                0,
                [0.9, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0; 2],
                &mut ledger,
                control,
            )
            .unwrap()[0]
    };
    assert!((sample(&mesh) - 0.421875).abs() < 1e-6);
    let edge = mesh
        .edges()
        .iter()
        .find(|edge| {
            edge.vertices.iter().all(|id| {
                let [x, y, _] = mesh.positions[id.0 as usize];
                x == 1.0 && y == 1.0
            })
        })
        .unwrap()
        .vertices;
    for mark in [EdgeMarks::CONSTRUCTION, EdgeMarks::TRIANGULATION_DIAGONAL] {
        let mut marked = mesh.clone();
        marked.mark_edge_categories(edge[0], edge[1], mark);
        assert_eq!(sample(&marked), 0.0);
    }
}

#[test]
fn wear_build_and_traversal_obey_memory_work_and_cancellation() {
    let mesh = make_box([2.0; 3]).unwrap();
    let control = CsgControl::default();
    let mut no_scratch = ModelLedger::new(&ModelBudget {
        max_memory_bytes: 0,
        ..ModelBudget::default()
    });
    assert!(matches!(
        SurfaceBaker::new(&mesh, &[], Some(&wear()), None, &mut no_scratch, control),
        Err(error) if error.kind == ModelErrorKind::BudgetExceeded
    ));
    assert_eq!(no_scratch.usage().memory_bytes, 0);

    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let baker = SurfaceBaker::new(&mesh, &[], Some(&wear()), None, &mut ledger, control).unwrap();
    let one_step = || {
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        ledger
            .charge_bake_work(ledger.max_bake_compute_units() - 1)
            .unwrap();
        ledger
    };
    let normal = [0.0, 1.0, 0.0];
    assert_eq!(
        baker
            .sample(0, [3.0; 3], normal, [0; 2], &mut one_step(), control)
            .unwrap(),
        [0.0, 1.0]
    );
    assert!(matches!(
        baker.sample(0, [0.9, 1.0, 0.0], normal, [0; 2], &mut one_step(), control),
        Err(error) if error.kind == ModelErrorKind::BudgetExceeded
    ));

    let cancel = CancellationToken::new();
    cancel.cancel();
    let cancelled = CsgControl {
        cancel: Some(&cancel),
        deadline: None,
    };
    assert!(matches!(
        baker.sample(0, [0.9, 1.0, 0.0], normal, [0; 2], &mut ledger, cancelled),
        Err(error) if error.kind == ModelErrorKind::Cancelled
    ));
}
