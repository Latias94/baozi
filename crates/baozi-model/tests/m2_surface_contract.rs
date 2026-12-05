use baozi_core::CancellationToken;
use baozi_model::math::{Vec3D, scale};
use baozi_model::mesh::{Face, FaceId, ManifoldSummary, PolyMesh, VertId};
use baozi_model::primitives::make_box;
use baozi_model::selector::{EdgeSelector, FaceSelector};
use baozi_model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger};

const WARPED_FACE: FaceId = FaceId(3);

fn validate(mesh: &PolyMesh) -> Result<ManifoldSummary, ModelError> {
    mesh.validate_surface_mesh(&mut ModelLedger::new(&ModelBudget::default()), None)
}

fn warped_cube() -> PolyMesh {
    let mut mesh = make_box([2.0; 3]).unwrap();
    mesh.positions[7][1] = 1.25;
    let error = mesh.triangulate_face(WARPED_FACE).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("not planar"));
    assert_eq!(validate(&mesh).unwrap_err(), error);
    let warp = mesh.faces[3]
        .corners
        .iter()
        .position(|corner| corner.vertex == VertId(7))
        .unwrap() as u32;
    let [a, b, c, d] = [0, 1, 2, 3].map(|offset| (warp + offset) % 4);
    mesh.set_face_tessellation(WARPED_FACE, vec![[a, b, c], [a, c, d]])
        .unwrap();
    mesh
}

fn two_cubes(inner_size: f64, offset: Vec3D, reverse: bool) -> PolyMesh {
    let mut outer = make_box([2.0; 3]).unwrap();
    append_cube(&mut outer, inner_size, offset, reverse);
    outer
}

fn append_cube(outer: &mut PolyMesh, inner_size: f64, offset: Vec3D, reverse: bool) {
    let inner = make_box([inner_size; 3]).unwrap();
    let start = outer.positions.len() as u32;
    outer.positions.extend(
        inner
            .positions
            .into_iter()
            .map(|point| std::array::from_fn(|axis| point[axis] + offset[axis])),
    );
    outer.faces.extend(inner.faces.into_iter().map(|mut face| {
        for corner in &mut face.corners {
            corner.vertex.0 += start;
        }
        if reverse {
            face.corners.reverse();
        }
        face
    }));
    outer.rebuild_adjacency().unwrap();
}

#[test]
fn warped_cube_uses_delivered_area_winding_and_volume() {
    let mut mesh = warped_cube();
    let summary = validate(&mesh).unwrap();
    assert_eq!((summary.face_count, summary.edge_count), (6, 12));
    assert!((summary.signed_volume - 25.0 / 3.0).abs() < 1e-12);
    assert!((mesh.signed_volume() - summary.signed_volume).abs() < 1e-12);
    assert!(
        FaceSelector::AreaGt(4.03)
            .select(&mesh)
            .unwrap()
            .contains(&WARPED_FACE)
    );
    assert!(
        !FaceSelector::Facing {
            dir: [0.0, 1.0, 0.0],
            angle_tol_deg: 6.0
        }
        .select(&mesh)
        .unwrap()
        .contains(&WARPED_FACE)
    );

    let before = mesh.triangulate_face(WARPED_FACE).unwrap();
    mesh.transform(&scale([-1.0, 1.0, 1.0])).unwrap();
    mesh.rebuild_adjacency().unwrap();
    assert_eq!(
        mesh.triangulate_face(WARPED_FACE).unwrap(),
        before
            .into_iter()
            .map(|[a, b, c]| [3 - a, 3 - c, 3 - b])
            .collect::<Vec<_>>()
    );
    assert!((validate(&mesh).unwrap().signed_volume - summary.signed_volume).abs() < 1e-12);
}

#[test]
fn invalid_or_stale_tessellations_fail_cleanly() {
    let mut mesh = warped_cube();
    let original = mesh.triangulate_face(WARPED_FACE).unwrap();
    for triangles in [
        vec![[0, 1, 2]],
        vec![[0, 1, 4], [0, 2, 3]],
        vec![[0, 0, 2], [0, 2, 3]],
    ] {
        assert_eq!(
            mesh.set_face_tessellation(WARPED_FACE, triangles)
                .unwrap_err()
                .kind,
            ModelErrorKind::NonManifoldInput
        );
    }
    assert_eq!(mesh.triangulate_face(WARPED_FACE).unwrap(), original);
    mesh.faces[3].corners.rotate_left(1);
    assert_eq!(
        mesh.triangulate_face(WARPED_FACE).unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
    assert_eq!(
        mesh.rebuild_adjacency().unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
    mesh.faces[3].corners.rotate_right(1);
    mesh.set_face_tessellation(WARPED_FACE, vec![[0, 2, 1], [0, 2, 3]])
        .unwrap();
    assert_eq!(
        validate(&mesh).unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
}

#[test]
fn intersections_between_closed_components_are_rejected() {
    for offset in [[1.0, 0.5, 0.25], [2.0, 0.0, 0.0], [2.0, 2.0, 2.0]] {
        let mesh = two_cubes(2.0, offset, false);
        mesh.validate_closed_manifold().unwrap();
        let error = validate(&mesh).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
        assert!(error.message.contains("faces "), "{error}");
    }
    assert!(
        (validate(&two_cubes(2.0, [2.0_f64.next_up(), 0.0, 0.0], false))
            .unwrap()
            .signed_volume
            - 16.0)
            .abs()
            < 1e-12
    );
}

#[test]
fn adjacent_triangles_cannot_overlap_past_their_edge() {
    use baozi_model::material::{FaceMeta, TagInterner};
    use baozi_model::mesh::Corner;

    let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]].map(|triangle| Face {
        corners: triangle
            .map(|vertex| Corner {
                vertex: VertId(vertex),
                uv0: [0.0; 2],
            })
            .to_vec(),
        meta: FaceMeta::default(),
    });
    let mesh = PolyMesh::new(
        vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.5, 0.5, 0.0],
        ],
        faces.to_vec(),
        TagInterner::default(),
    )
    .unwrap();
    let error = validate(&mesh).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("faces 0 and 1"), "{error}");
}

#[test]
fn nested_components_must_alternate_winding() {
    let mut cavity = two_cubes(1.0, [0.0; 3], true);
    assert!((validate(&cavity).unwrap().signed_volume - 7.0).abs() < 1e-12);
    append_cube(&mut cavity, 0.5, [0.0; 3], false);
    assert!((validate(&cavity).unwrap().signed_volume - 7.125).abs() < 1e-12);
    let positive_inner = validate(&two_cubes(1.0, [0.0; 3], false)).unwrap_err();
    assert_eq!(positive_inner.kind, ModelErrorKind::NonManifoldInput);
    assert!(positive_inner.message.contains("nesting depth 1"));
    let crossing_inner = validate(&two_cubes(1.0, [0.75, 0.0, 0.0], true)).unwrap_err();
    assert_eq!(crossing_inner.kind, ModelErrorKind::NonManifoldInput);
    assert!(crossing_inner.message.contains("faces "));
}

#[test]
fn intersections_and_nesting_work_at_small_coordinate_scales() {
    let scale = 1e-100;
    let shrink = |mut mesh: PolyMesh| {
        for point in &mut mesh.positions {
            *point = point.map(|axis| axis * scale);
        }
        mesh
    };
    let cavity = shrink(two_cubes(1.0, [0.0; 3], true));
    assert!((validate(&cavity).unwrap().signed_volume / scale.powi(3) - 7.0).abs() < 1e-12);
    let crossing = shrink(two_cubes(1.0, [0.75, 0.0, 0.0], true));
    let error = validate(&crossing).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("intersect"), "{error}");
}

#[test]
fn construction_edges_are_hidden_from_edge_selectors() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    assert_eq!(FaceSelector::All.select(&mesh).unwrap().len(), 6);
    assert_eq!(EdgeSelector::All.select(&mesh).unwrap().len(), 12);
    let mut triangles = Vec::new();
    for index in 0..mesh.faces.len() {
        let face = &mesh.faces[index];
        let local = mesh.triangulate_face(FaceId(index as u32)).unwrap();
        let [a, b] = local[0]
            .into_iter()
            .filter(|corner| local[1].contains(corner))
            .map(|corner| face.corners[corner].vertex)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        for local in local {
            triangles.push(Face {
                corners: local.map(|corner| face.corners[corner]).to_vec(),
                meta: face.meta.clone(),
            });
        }
        mesh.mark_construction_edge(b.max(a), a.min(b));
    }
    mesh.faces = triangles;
    mesh.rebuild_adjacency().unwrap();
    assert_eq!(mesh.edges().len(), 18);
    let edges = EdgeSelector::All.select(&mesh).unwrap();
    assert_eq!(edges.len(), 12);
    assert!(edges.into_iter().all(|id| !mesh.is_construction_edge(id)));
    validate(&mesh).unwrap();
}

#[test]
fn validation_checks_uvs_cancellation_and_work_budget() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    mesh.faces[0].corners[0].uv0[1] = f32::INFINITY;
    let error = validate(&mesh).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("UV"));
    mesh.faces[0].corners[0].uv0[1] = 0.0;

    let cancel = CancellationToken::new();
    cancel.cancel();
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_triangles: 1,
        ..Default::default()
    });
    assert_eq!(
        mesh.validate_surface_mesh(&mut ledger, Some(&cancel))
            .unwrap_err()
            .kind,
        ModelErrorKind::Cancelled
    );
    assert_eq!(ledger.max_work_steps(), 4_096);
    ledger.charge_work(ledger.max_work_steps() - 1).unwrap();
    assert_eq!(
        mesh.validate_surface_mesh(&mut ledger, None)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
}

#[cfg(feature = "csg")]
#[test]
fn csg_import_preserves_warped_face_triangles_and_provenance() {
    use baozi_model::csg::{CsgControl, ManifoldSolid};
    use baozi_model::math::{IDENTITY, cross, dot};

    let mesh = warped_cube();
    let solid = ManifoldSolid::from_mesh(
        &mesh,
        &IDENTITY,
        None,
        &mut ModelLedger::new(&ModelBudget::default()),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(solid.geometry_counts(), (8, 12));
    let surface = solid.reconstruct_surface(0.0).unwrap();
    let volume: f64 = surface
        .triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.vertices.map(|id| surface.positions[id as usize]);
            dot(a, cross(b, c)) / 6.0
        })
        .sum();
    assert_eq!(surface.triangles.len(), 12);
    assert!((volume - validate(&mesh).unwrap().signed_volume).abs() < 1e-12);
    let record = solid.provenance().runs.values().next().unwrap();
    let expected: Vec<_> = mesh
        .triangulate_face(WARPED_FACE)
        .unwrap()
        .into_iter()
        .map(|triangle| {
            triangle.map(|corner| mesh.positions[mesh.faces[3].corners[corner].vertex.0 as usize])
        })
        .collect();
    let actual: Vec<_> = record
        .leaf
        .triangles
        .iter()
        .filter(|triangle| triangle.face_id == WARPED_FACE)
        .map(|triangle| triangle.local_positions)
        .collect();
    assert_eq!(actual, expected);
}
