use baozi_core::CancellationToken;

use crate::csg::CsgControl;
use crate::material::{FaceMeta, MaterialSlotId, OriginSet, TagInterner};
use crate::mesh::FaceId;
use crate::primitives::make_box;
use crate::{ModelBudget, ModelLedger};

use super::*;

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn make_tri(positions: &[Vec3D], vertices: [VertId; 3]) -> Face {
    Face {
        corners: vertices
            .map(|vertex| {
                let [x, y, _] = positions[vertex.0 as usize];
                Corner {
                    vertex,
                    uv0: [x as f32, y as f32],
                }
            })
            .to_vec(),
        meta: FaceMeta::default(),
    }
}

struct PatchFixture {
    mesh: PolyMesh,
    keys: Vec<FaceKey>,
    edge: Edge,
    boundary: VertId,
}

fn box_patch(extra_point: bool, depression: f64) -> PatchFixture {
    let cube = make_box([2.0; 3]).unwrap();
    let mut positions = cube.positions.clone();
    let mut faces = Vec::new();
    let mut keys = Vec::new();
    let mut split_edge = None;
    let mut boundary = None;
    for (i, face) in cube.faces.iter().enumerate() {
        let face_id = FaceId(i as u32);
        if !face
            .corners
            .iter()
            .all(|c| cube.positions[c.vertex.0 as usize][2] == 1.0)
        {
            for triangle in cube.triangulate_face(face_id).unwrap() {
                faces.push(make_tri(
                    &positions,
                    triangle.map(|j| face.corners[j].vertex),
                ));
                keys.push(FaceKey {
                    run: 0,
                    source: FaceId(i as u32),
                    logical: FaceId(i as u32),
                });
            }
            continue;
        }
        let a = VertId(positions.len() as u32);
        let b = VertId(a.0 + 1);
        let [u, v] = [face.corners[0].vertex, face.corners[1].vertex];
        let [p, q] = [u, v].map(|id| positions[id.0 as usize]);
        let at = |distance: f64, z: f64| {
            [
                (p[0] + q[0]) * distance * 0.5,
                (p[1] + q[1]) * distance * 0.5,
                z,
            ]
        };
        positions.extend([[0.0, 0.0, 1.0], at(2e-6, 1.0 - depression)]);
        let c = VertId(b.0 + 1);
        if extra_point {
            positions.push(at(5e-6, 1.0));
        }
        for side in 1..4 {
            let [u, v] = [side, (side + 1) % 4].map(|j| face.corners[j].vertex);
            faces.push(make_tri(&positions, [u, v, a]));
        }
        faces.extend([[v, a, b], [a, u, b]].map(|tri| make_tri(&positions, tri)));
        if extra_point {
            faces.extend([[u, v, c], [v, b, c], [b, u, c]].map(|tri| make_tri(&positions, tri)));
        } else {
            faces.push(make_tri(&positions, [u, v, b]));
        }
        keys.resize(
            faces.len(),
            FaceKey {
                run: 0,
                source: FaceId(i as u32),
                logical: FaceId(i as u32),
            },
        );
        split_edge = Some([a, b]);
        boundary = Some(u);
    }
    PatchFixture {
        mesh: PolyMesh::new(positions, faces, TagInterner::default()).unwrap(),
        keys,
        edge: split_edge.unwrap(),
        boundary: boundary.unwrap(),
    }
}

fn sanitize(fixture: &PatchFixture) -> Option<PolyMesh> {
    let mut ledger = ledger();
    let control = CsgControl::default();
    let (_, components) = fixture
        .mesh
        .validate_surface_mesh_with_scratch(&mut ledger, control, 0)
        .unwrap();
    let mut work = Work {
        ledger: &mut ledger,
        control,
    };
    sanitize_micro_edges(&fixture.mesh, &fixture.keys, components, &mut work)
        .unwrap()
        .map(|(mesh, _)| mesh)
}

#[test]
fn local_queue_handles_a_valence_three_vertex_and_edges_created_by_a_collapse() {
    let fixture = box_patch(true, 0.0);
    let [a, b] = fixture.edge;
    let cleaned = sanitize(&fixture).expect("homogeneous planar collapses");
    assert_eq!(cleaned.positions.len(), fixture.mesh.positions.len() - 2);
    assert_eq!(cleaned.faces.len(), fixture.mesh.faces.len() - 4);
    assert!(
        cleaned
            .positions
            .contains(&fixture.mesh.positions[a.0 as usize])
    );
    assert!(
        !cleaned
            .positions
            .contains(&fixture.mesh.positions[b.0 as usize])
    );
    assert_eq!(cleaned.signed_volume(), 8.0);
}

#[test]
fn feature_endpoint_is_pinned_and_moved_corners_get_the_affine_uv_at_the_keep_position() {
    let mut fixture = box_patch(false, 0.0);
    let [a, b] = fixture.edge;
    fixture.mesh.mark_edge_categories(
        b,
        fixture.boundary,
        EdgeMarks::HARD | EdgeMarks::CONSTRUCTION,
    );
    let cleaned = sanitize(&fixture).expect("collapse toward the feature endpoint");
    assert!(
        !cleaned
            .positions
            .contains(&fixture.mesh.positions[a.0 as usize])
    );
    let [kept, boundary] = [b, fixture.boundary].map(|v| {
        let point = fixture.mesh.positions[v.0 as usize];
        VertId(cleaned.positions.iter().position(|&p| p == point).unwrap() as u32)
    });
    assert!(
        cleaned
            .edge_marks([kept, boundary])
            .contains(EdgeMarks::HARD | EdgeMarks::CONSTRUCTION)
    );
    let [x, y, _] = cleaned.positions[kept.0 as usize];
    let mut kept_corners = 0;
    for corner in cleaned
        .faces
        .iter()
        .flat_map(|face| &face.corners)
        .filter(|corner| corner.vertex == kept)
    {
        assert_eq!(corner.uv0, [x as f32, y as f32]);
        kept_corners += 1;
    }
    assert_eq!(kept_corners, 4);
    fixture
        .mesh
        .mark_edge_categories(a, fixture.boundary, EdgeMarks::BOOLEAN_SEAM);
    assert!(sanitize(&fixture).is_none());
}

#[test]
fn deleted_triangles_must_share_every_attribute_and_the_uv_map() {
    for change in 0..6 {
        let mut fixture = box_patch(false, 0.0);
        let doomed = fixture
            .mesh
            .faces
            .iter()
            .position(|face| {
                fixture
                    .edge
                    .into_iter()
                    .all(|v| face.corners.iter().any(|c| c.vertex == v))
            })
            .unwrap();
        let triangle = &mut fixture.mesh.faces[doomed];
        match change {
            0 => triangle
                .meta
                .tags
                .push(fixture.mesh.tags.intern("only on deleted face")),
            1 => triangle.meta.origins = OriginSet::Assigned(Vec::new()),
            2 => triangle.meta.material = MaterialSlotId(5),
            3 => triangle.corners[0].uv0[0] += 0.125,
            4 => fixture.keys[doomed].run += 1,
            5 => fixture.keys[doomed].source.0 += 1,
            _ => unreachable!(),
        }
        assert!(
            sanitize(&fixture).is_none(),
            "allowed attribute loss in case {change}"
        );
    }
}

#[test]
fn collapse_preserves_a_one_ulp_uv_seam_between_incident_corners() {
    let original = box_patch(false, 0.0);
    assert!(sanitize(&original).is_some());
    let [a, b] = original.edge;
    let boundary = original.boundary;
    for seam_vertex in [b, boundary] {
        let mut fixture = box_patch(false, 0.0);
        let doomed = fixture
            .mesh
            .faces
            .iter_mut()
            .find(|face| {
                [a, b, boundary]
                    .into_iter()
                    .all(|v| face.corners.iter().any(|c| c.vertex == v))
            })
            .unwrap();
        let seam = doomed
            .corners
            .iter_mut()
            .find(|c| c.vertex == seam_vertex)
            .unwrap();
        let channel = seam.uv0.iter_mut().find(|v| **v != 0.0).unwrap();
        *channel = channel.next_up();
        assert!(
            sanitize(&fixture).is_none(),
            "lost the UV discontinuity at {seam_vertex:?}"
        );
    }
}

#[test]
fn full_link_condition_rejects_the_shared_opposite_edge_of_a_thin_tetrahedron() {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2e-6, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let triangles = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    let faces = triangles
        .map(|tri| make_tri(&positions, tri.map(VertId)))
        .to_vec();
    let mesh = PolyMesh::new(positions, faces, TagInterner::default()).unwrap();
    let mut ledger = ledger();
    mesh.validate_surface_mesh(&mut ledger, None).unwrap();
    let mut work = Work {
        ledger: &mut ledger,
        control: CsgControl::default(),
    };
    let local = LocalMesh::new(
        &mesh,
        &[FaceKey {
            run: 0,
            source: FaceId(0),
            logical: FaceId(0),
        }; 4],
        &Candidates::new(),
        &mut work,
    )
    .unwrap();
    let a = local.link(VertId(0), &mut work).unwrap();
    let b = local.link(VertId(1), &mut work).unwrap();
    assert_eq!(a.vertices.intersection(&b.vertices).count(), 2);
    assert!(!a.can_join(&b, [VertId(2), VertId(3)], &mut work).unwrap());
}

fn pierced_by_collapse() -> PatchFixture {
    let mut fixture = box_patch(false, 1e-12);
    let mut tip = fixture.mesh.positions[fixture.edge[1].0 as usize];
    tip[2] = 1.0 - 0.5e-12;
    let apex = fixture.mesh.positions.len() as u32;
    fixture.mesh.positions.extend([
        tip,
        [-0.05, -0.05, 1.3],
        [0.05, -0.05, 1.3],
        [0.0, 0.05, 1.3],
    ]);
    let triangles = [[0, 2, 1], [0, 3, 2], [0, 1, 3], [1, 2, 3]];
    for (i, tri) in triangles.into_iter().enumerate() {
        fixture.mesh.faces.push(make_tri(
            &fixture.mesh.positions,
            tri.map(|v| VertId(apex + v)),
        ));
        fixture.keys.push(FaceKey {
            run: 1,
            source: FaceId(i as u32),
            logical: FaceId(i as u32),
        });
    }
    fixture.mesh.rebuild_adjacency().unwrap();
    fixture
}

#[test]
fn local_collapse_is_rolled_back_when_the_result_intersects_a_separate_shell() {
    let fixture = pierced_by_collapse();
    let mut ledger = ledger();
    let control = CsgControl::default();
    let (_, components) = fixture
        .mesh
        .validate_surface_mesh_with_scratch(&mut ledger, control, 0)
        .unwrap();
    assert_eq!(components, 2);
    let mut work = Work {
        ledger: &mut ledger,
        control,
    };
    let mut candidates = Candidates::new();
    schedule(
        &fixture.mesh,
        fixture.edge,
        1e-5,
        &mut candidates,
        &mut work,
    )
    .unwrap();
    let mut local = LocalMesh::new(&fixture.mesh, &fixture.keys, &candidates, &mut work).unwrap();
    assert!(
        local
            .collapse(fixture.edge, 1e-5, &mut candidates, &mut work)
            .unwrap()
    );
    let (candidate, _) = local
        .rebuild(fixture.mesh.faces.len() - 2, &mut work)
        .unwrap();
    let error = work.validate_rebuild(&candidate, components).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("intersect"), "{error}");
    assert!(
        sanitize_micro_edges(&fixture.mesh, &fixture.keys, components, &mut work)
            .unwrap()
            .is_none()
    );
}

#[test]
fn validator_interruption_or_budget_error_is_never_treated_as_rollback() {
    let mesh = box_patch(false, 0.0).mesh;
    let token = CancellationToken::new();
    token.cancel();
    let mut ledger = ledger();
    let mut work = Work {
        ledger: &mut ledger,
        control: CsgControl {
            cancel: Some(&token),
            deadline: None,
        },
    };
    let error = accept_candidate(mesh.clone(), 1, &mut work).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);

    #[cfg(not(target_arch = "wasm32"))]
    {
        work.control = CsgControl {
            cancel: None,
            deadline: Some(std::time::Instant::now()),
        };
        let error = accept_candidate(mesh.clone(), 1, &mut work).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::DeadlineExceeded);
    }

    let work_budget = work.ledger.max_work_steps() - mesh.faces.len();
    work.ledger.charge_work(work_budget).unwrap();
    work.control = CsgControl::default();
    let error = accept_candidate(mesh, 1, &mut work).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert!(error.message.contains("work steps"), "{error}");
}
