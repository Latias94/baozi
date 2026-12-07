#![cfg(feature = "csg")]
//! Closed polygon recovery and CSG re-entry through the public solid API.

use std::collections::BTreeSet;

use baozi_model::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid};
use baozi_model::material::{MaterialSlotId, OriginSet, UvScaleMode};
use baozi_model::math::{
    IDENTITY, Mat4D, Vec3D, invert_affine, length, mul, normalize, scale, sub, transform_point,
    translate,
};
use baozi_model::mesh::{EdgeMarks, Face, FaceId, PolyMesh, VertId};
use baozi_model::primitives::make_box;
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger, NormalWeighting};

const CONTROL: CsgControl<'static> = CsgControl {
    cancel: None,
    deadline: None,
};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn solid(mesh: &PolyMesh, placement: &Mat4D, ledger: &mut ModelLedger) -> ManifoldSolid {
    ManifoldSolid::from_mesh(mesh, placement, None, ledger, CONTROL).unwrap()
}

fn boolean(
    a: &ManifoldSolid,
    b: &ManifoldSolid,
    op: BooleanOp,
    ledger: &mut ModelLedger,
) -> ManifoldSolid {
    a.boolean(b, op, CsgEngineKind::Exact, ledger, CONTROL)
        .unwrap()
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} != {expected}"
    );
}

#[test]
fn recovery_keeps_placed_winding_uv_policy_and_face_attributes() {
    let mut ledger = ledger();
    let mut source = make_box([2.0, 3.0, 4.0]).unwrap();
    let zeta = source.origins.intern("zeta");
    let alpha = source.origins.intern("alpha");
    for (i, face) in source.faces.iter_mut().enumerate() {
        face.meta.tags = vec![source.tags.intern(format!("authored_{i}"))];
        face.meta.origins = match i {
            0 => OriginSet::Assigned(Vec::new()),
            1 => OriginSet::Unassigned,
            _ => OriginSet::Assigned(vec![zeta, alpha]),
        };
        face.meta.smoothing_group = if i == 0 { 0 } else { 7 };
        if i.is_multiple_of(2) {
            face.meta.uv_scale_mode = UvScaleMode::WorldTexelDensity;
        } else {
            // The stored local UV differs from the optional projection basis.
            for corner in &mut face.corners {
                corner.uv0[0] += 0.25;
            }
        }
    }
    let run = mul(&translate([3.0, -2.0, 1.0]), &scale([-0.5, 2.0, 1.5]));
    let external = mul(&translate([-4.0, 5.0, 1.0]), &scale([-2.0, 1.5, 0.5]));
    let effective = mul(&external, &run);
    let inverse = invert_affine(&effective).unwrap();
    let mut stock = solid(&source, &run, &mut ledger);
    stock.apply_material_override(MaterialSlotId(42));
    let recovered = stock.to_poly_mesh(&external, &mut ledger, CONTROL).unwrap();
    assert_eq!(recovered.faces.len(), 6);
    assert_eq!(
        recovered.origins.names().collect::<Vec<_>>(),
        ["alpha", "zeta"]
    );
    let summary = recovered.validate_surface_mesh(&mut ledger, None).unwrap();
    near(summary.signed_volume, 2.0 * 9.0 * 3.0, 1e-10);
    for face in &recovered.faces {
        let tag = recovered.tags.resolve(face.meta.tags[0]).unwrap();
        let i: usize = tag.strip_prefix("authored_").unwrap().parse().unwrap();
        let source_face = &source.faces[i];
        assert_eq!(face.meta.material, MaterialSlotId(42));
        assert_eq!(face.meta.smoothing_group == 0, i == 0);
        assert_eq!(face.meta.uv_scale_mode, source_face.meta.uv_scale_mode);
        match (&face.meta.origins, i) {
            (OriginSet::Assigned(ids), 0) => assert!(ids.is_empty()),
            (OriginSet::Unassigned, 1) => (),
            (OriginSet::Assigned(ids), 2..) => assert_eq!(
                ids.iter()
                    .map(|&id| recovered.origins.resolve(id).unwrap())
                    .collect::<Vec<_>>(),
                ["alpha", "zeta"],
            ),
            _ => panic!("incorrect provenance for source face {i}"),
        }
        let source_basis = source_face.meta.uv_basis.unwrap();
        for corner in &face.corners {
            let world = recovered.positions[corner.vertex.0 as usize];
            let local = transform_point(&inverse, world);
            if face.meta.uv_scale_mode == UvScaleMode::WorldTexelDensity {
                let expected = source_basis.project_transformed(local, &effective);
                assert_eq!(corner.uv0, expected);
                assert_eq!(face.meta.uv_basis.unwrap().project(world), expected);
            } else {
                let original = source_face
                    .corners
                    .iter()
                    .find(|c| length(sub(source.positions[c.vertex.0 as usize], local)) < 1e-10)
                    .unwrap();
                assert_eq!(corner.uv0, original.uv0);
            }
        }
    }
}

#[test]
fn clipping_and_reentry_preserve_feature_marks_on_surviving_segments() {
    let mut ledger = ledger();
    let mut source = make_box([4.0; 3]).unwrap();
    let at = |p: Vec3D| VertId(source.positions.iter().position(|&v| v == p).unwrap() as u32);
    let [a, b] = [at([-2.0, -2.0, 2.0]), at([2.0, -2.0, 2.0])];
    let authored = EdgeMarks::HARD | EdgeMarks::BOOLEAN_SEAM | EdgeMarks::CONSTRUCTION;
    source.mark_edge_categories(a, b, authored);
    let stock = solid(&source, &IDENTITY, &mut ledger);
    let cutter_mesh = make_box([2.0, 8.0, 8.0]).unwrap();
    let cutter = solid(&cutter_mesh, &translate([2.0, 0.0, 0.0]), &mut ledger);
    let cut = boolean(&stock, &cutter, BooleanOp::Difference, &mut ledger);
    let mut recovered = cut.to_poly_mesh(&IDENTITY, &mut ledger, CONTROL).unwrap();
    for _ in 0..2 {
        let mut marked_length = 0.0;
        let mut new_cut_length = 0.0;
        for edge in recovered.edges() {
            let points = edge.vertices.map(|v| recovered.positions[v.0 as usize]);
            let marks = recovered.edge_marks(edge.vertices);
            if points.iter().all(|v| v[1] == -2.0 && v[2] == 2.0) {
                assert!(marks.contains(authored));
                marked_length += length(sub(points[1], points[0]));
            }
            if points.iter().all(|v| v[0] == 1.0)
                && (points[0][1] == points[1][1] && points[0][1].abs() == 2.0
                    || points[0][2] == points[1][2] && points[0][2].abs() == 2.0)
            {
                assert!(marks.contains(EdgeMarks::BOOLEAN_SEAM | EdgeMarks::HARD));
                new_cut_length += length(sub(points[1], points[0]));
            }
        }
        near(marked_length, 3.0, 1e-10);
        near(new_cut_length, 16.0, 1e-10);
        recovered = solid(&recovered, &IDENTITY, &mut ledger)
            .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
            .unwrap();
    }
}

#[test]
fn recovery_keeps_source_face_boundaries_and_inherited_tessellation_diagonals() {
    let mut ledger = ledger();
    let mut cube = make_box([2.0; 3]).unwrap();
    let split = cube.faces.pop().unwrap();
    let split_diagonal = [0, 2].map(|i| split.corners[i].vertex);
    for triangle in [[0, 1, 2], [0, 2, 3]] {
        cube.faces.push(Face {
            corners: triangle.map(|i| split.corners[i]).into(),
            meta: split.meta.clone(),
        });
    }
    cube.rebuild_adjacency().unwrap();
    let tessellated_diagonal = [1, 3].map(|i| cube.faces[0].corners[i].vertex);
    cube.set_face_tessellation(FaceId(0), vec![[0, 1, 3], [1, 2, 3]])
        .unwrap();
    for [a, b] in [split_diagonal, tessellated_diagonal] {
        cube.mark_edge_categories(a, b, EdgeMarks::TRIANGULATION_DIAGONAL);
    }

    let imported = solid(&cube, &IDENTITY, &mut ledger);
    let run = imported.provenance().runs.values().next().unwrap();
    let split: Vec<_> = run
        .leaf
        .triangles
        .iter()
        .filter(|t| t.face_id.0 >= 5)
        .collect();
    assert_eq!(split.len(), 2);
    assert_ne!(split[0].face_id, split[1].face_id);
    assert_eq!(split[0].logical_face_id, split[1].logical_face_id);

    let recovered = imported
        .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
        .unwrap();
    assert_eq!(recovered.faces.len(), cube.faces.len());
    assert_eq!(recovered.triangulation_diagonals().len(), 2);
    for (diagonal, polygon_boundary) in [(split_diagonal, true), (tessellated_diagonal, false)] {
        let mut edge = diagonal.map(|v| {
            let point = cube.positions[v.0 as usize];
            VertId(
                recovered
                    .positions
                    .iter()
                    .position(|&p| p == point)
                    .unwrap() as u32,
            )
        });
        edge.sort_unstable();
        assert_eq!(
            recovered.edge_marks(edge),
            EdgeMarks::TRIANGULATION_DIAGONAL
        );
        assert_eq!(
            recovered.edges().iter().any(|e| e.vertices == edge),
            polygon_boundary
        );
        let mut uses = 0;
        for (i, face) in recovered.faces.iter().enumerate() {
            for triangle in recovered.triangulate_face(FaceId(i as u32)).unwrap() {
                let vertices = triangle.map(|i| face.corners[i].vertex);
                uses += usize::from(edge.iter().all(|v| vertices.contains(v)));
            }
        }
        assert_eq!(uses, 2);
    }
}

#[test]
fn holed_caps_keep_only_internal_triangulation_diagonals_and_one_logical_normal_key() {
    let mut ledger = ledger();
    let mut outside = make_box([6.0, 4.0, 6.0]).unwrap();
    let mut inside = make_box([2.0, 8.0, 2.0]).unwrap();
    for face in outside.faces.iter_mut().chain(&mut inside.faces) {
        face.meta.smoothing_group = 1;
    }
    let body = solid(&outside, &IDENTITY, &mut ledger);
    let tool = solid(&inside, &IDENTITY, &mut ledger);
    let pierced = boolean(&body, &tool, BooleanOp::Difference, &mut ledger);
    let mesh = pierced
        .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
        .unwrap();
    let cap = |face: usize| {
        mesh.faces[face]
            .corners
            .iter()
            .all(|c| mesh.positions[c.vertex.0 as usize][1] == 2.0)
    };
    let mut cap_area = 0.0;
    for (i, face) in mesh.faces.iter().enumerate().filter(|(i, _)| cap(*i)) {
        assert_eq!(face.corners.len(), 3);
        cap_area += mesh.face_area(FaceId(i as u32)).unwrap();
    }
    near(cap_area, 32.0, 1e-9);
    assert!(!mesh.triangulation_diagonals().is_empty());
    let mut cap_diagonals = 0;
    for (index, edge) in mesh.edges().iter().enumerate() {
        let faces = mesh
            .edge_half_edges(baozi_model::mesh::EdgeId(index as u32))
            .unwrap();
        let both_on_cap = faces
            .iter()
            .all(|id| cap(mesh.half_edges()[id.0 as usize].face.0 as usize));
        let marks = mesh.edge_marks(edge.vertices);
        if both_on_cap {
            assert_eq!(marks, EdgeMarks::TRIANGULATION_DIAGONAL);
            cap_diagonals += 1;
        }
        if marks.contains(EdgeMarks::TRIANGULATION_DIAGONAL) {
            assert!(!marks.contains(EdgeMarks::BOOLEAN_SEAM));
        }
    }
    assert!(cap_diagonals > 0);
    assert_eq!(
        mesh.faces
            .iter()
            .map(|f| f.meta.smoothing_group)
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
    mesh.validate_surface_mesh(&mut ledger, None).unwrap();

    let reentered = solid(&mesh, &IDENTITY, &mut ledger);
    let run = reentered.provenance().runs.values().next().unwrap();
    let top_triangles: Vec<_> = run
        .leaf
        .triangles
        .iter()
        .filter(|t| cap(t.face_id.0 as usize))
        .collect();
    assert!(top_triangles.len() > 2);
    assert_eq!(
        top_triangles
            .iter()
            .map(|t| t.logical_face_id)
            .collect::<BTreeSet<_>>()
            .len(),
        1
    );
    assert!(
        top_triangles
            .iter()
            .map(|t| t.face_id)
            .collect::<BTreeSet<_>>()
            .len()
            > 2
    );
    assert_eq!(
        pierced.reconstruct_surface(180.0).unwrap(),
        pierced
            .reconstruct_surface_with_weighting(180.0, NormalWeighting::TriangleArea)
            .unwrap()
    );
    let weighted = NormalWeighting::FaceWeighted;
    let expected = normalize([(24.0_f64 / 32.0).powi(2), 1.0, (24.0_f64 / 32.0).powi(2)]).unwrap();
    for solid in [&pierced, &reentered] {
        let surface = solid
            .reconstruct_surface_with_weighting(180.0, weighted)
            .unwrap();
        let mut count = 0;
        for tri in &surface.triangles {
            for (i, &v) in tri.vertices.iter().enumerate() {
                if surface.positions[v as usize] == [3.0, 2.0, 3.0] {
                    let actual = tri.normals[i].map(f64::from);
                    assert!(
                        length(sub(actual, expected)) < 1e-6,
                        "{actual:?} != {expected:?}"
                    );
                    count += 1;
                }
            }
        }
        assert!(count >= 3);
    }
}

#[test]
fn recovery_rejects_an_empty_boolean_result() {
    let mut ledger = ledger();
    let mesh = make_box([2.0; 3]).unwrap();
    let a = solid(&mesh, &IDENTITY, &mut ledger);
    let b = solid(&mesh, &translate([8.0, 0.0, 0.0]), &mut ledger);
    let empty = boolean(&a, &b, BooleanOp::Intersection, &mut ledger);
    let err = empty
        .to_poly_mesh(&IDENTITY, &mut ledger, CONTROL)
        .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::NonManifoldInput);
    assert!(
        empty
            .reconstruct_surface(45.0)
            .unwrap()
            .triangles
            .is_empty()
    );
}

#[test]
fn recovery_of_a_cut_open_shell_preserves_triangle_winding_at_export_precision() {
    use baozi_model::math::{cross, dot};
    use baozi_model::ops::{ShellDirection, make_shell};
    use baozi_model::selector::{FaceSelector, SelectorAssertion};

    let mut ledger = ledger();
    let block = make_box([2.0; 3]).unwrap();
    let tray = make_shell(
        &block,
        0.25,
        ShellDirection::Inward,
        Some(&FaceSelector::Facing {
            dir: [0.0, 1.0, 0.0],
            angle_tol_deg: 1.0,
        }),
        &SelectorAssertion::ExactCount(1),
        &mut ledger,
        None,
    )
    .unwrap();
    let blade = make_box([0.4, 12.0, 1.5]).unwrap();
    let a = solid(&tray, &IDENTITY, &mut ledger);
    let b = solid(&blade, &IDENTITY, &mut ledger);
    let cut = boolean(&a, &b, BooleanOp::Difference, &mut ledger);
    let stable = |points: [Vec3D; 3]| {
        let normal = |[a, b, c]: [Vec3D; 3]| cross(sub(b, a), sub(c, a));
        dot(
            normal(points),
            normal(points.map(|p| p.map(|v| f64::from(v as f32)))),
        ) > 0.0
    };
    let surface = cut.reconstruct_surface(45.0).unwrap();
    assert!(
        surface
            .triangles
            .iter()
            .all(|t| stable(t.vertices.map(|v| surface.positions[v as usize])))
    );
    let recovered = cut.to_poly_mesh(&IDENTITY, &mut ledger, CONTROL).unwrap();
    assert!(recovered.faces.iter().any(|face| face.corners.len() > 3));
    let mut ordinal = 0;
    for (index, face) in recovered.faces.iter().enumerate() {
        for triangle in recovered.triangulate_face(FaceId(index as u32)).unwrap() {
            let points = triangle.map(|i| recovered.positions[face.corners[i].vertex.0 as usize]);
            assert!(
                stable(points),
                "triangle {ordinal} of face {index} with {} corners: {points:?}",
                face.corners.len()
            );
            ordinal += 1;
        }
    }
}

#[test]
fn import_reports_loss_of_protected_micro_faces_and_feature_edges() {
    use baozi_model::math::{add, mul_scalar};
    use baozi_model::mesh::Corner;

    let mut mesh = make_box([2.0; 3]).unwrap();
    let face = mesh.faces.pop().unwrap();
    let first = mesh.positions[face.corners[0].vertex.0 as usize];
    let opposite = mesh.positions[face.corners[2].vertex.0 as usize];
    let center = add(first, mul_scalar(sub(opposite, first), 1e-13));
    let center_id = VertId(mesh.positions.len() as u32);
    mesh.positions.push(center);
    for side in 0..4 {
        mesh.faces.push(Face {
            corners: vec![
                face.corners[side],
                face.corners[(side + 1) % 4],
                Corner {
                    vertex: center_id,
                    uv0: face.meta.uv_basis.unwrap().project(center),
                },
            ],
            meta: face.meta.clone(),
        });
    }
    mesh.rebuild_adjacency().unwrap();
    for face in &mut mesh.faces {
        face.meta.tags.clear();
    }
    mesh.validate_surface_mesh(&mut ledger(), None).unwrap();
    let mut work = ledger();
    let far = solid(
        &make_box([1.0; 3]).unwrap(),
        &translate([40., 0., 0.]),
        &mut work,
    );
    let tag = mesh.tags.intern("micro");
    let origin = mesh.origins.intern("panel");
    let index = mesh.faces.len() - 4;
    let unprotected = mesh.faces[index].meta.clone();
    for field in 0..4 {
        let mut protected = mesh.clone();
        let meta = &mut protected.faces[index].meta;
        *meta = unprotected.clone();
        match field {
            0 => meta.tags.push(tag),
            1 => meta.material = MaterialSlotId(2),
            2 => meta.origins = OriginSet::Assigned(vec![origin]),
            3 => protected.mark_edge_categories(face.corners[0].vertex, center_id, EdgeMarks::HARD),
            _ => unreachable!(),
        }
        let error = ManifoldSolid::from_mesh(&protected, &IDENTITY, None, &mut work, CONTROL)
            .and_then(|stock| {
                stock.boolean(
                    &far,
                    BooleanOp::Difference,
                    CsgEngineKind::Exact,
                    &mut work,
                    CONTROL,
                )
            })
            .unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::CsgError);
        assert!(
            error.message.contains(if field == 3 {
                "protected edge"
            } else {
                "protected face"
            }),
            "{error}"
        );
    }
}

#[test]
fn disjoint_difference_recovers_six_faces_from_a_rotated_placed_box() {
    use baozi_model::math::rotate_deg;
    use baozi_model::selector::{FaceSelector, SelectorAssertion};

    let mut work = ledger();
    let mat = mul(&translate([16., 0., 0.]), &rotate_deg([13., 15., 18.]));
    let body = solid(&make_box([0.2, 0.3, 0.4]).unwrap(), &mat, &mut work);
    let far = solid(
        &make_box([1.0; 3]).unwrap(),
        &translate([40., 0., 0.]),
        &mut work,
    );
    let cut = boolean(&body, &far, BooleanOp::Difference, &mut work);
    let recovered = cut.to_poly_mesh(&IDENTITY, &mut work, CONTROL).unwrap();
    SelectorAssertion::ExactCount(6)
        .check(FaceSelector::All.select(&recovered).unwrap().len())
        .unwrap();
}

#[test]
fn cut_on_a_source_triangulation_diagonal_selects_the_entire_seam() {
    use baozi_model::selector::EdgeSelector;

    let mut work = ledger();
    let mut body = make_box([2.0; 3]).unwrap();
    let top = body
        .faces
        .iter()
        .position(|f| {
            f.corners
                .iter()
                .all(|c| body.positions[c.vertex.0 as usize][1] == 1.)
        })
        .unwrap();
    let corners = &body.faces[top].corners;
    let [x, _, z] = body.positions[corners[0].vertex.0 as usize];
    let diagonal = if x == z { [0, 2] } else { [1, 3] };
    let triangles = if diagonal == [0, 2] {
        vec![[0, 1, 2], [0, 2, 3]]
    } else {
        vec![[0, 1, 3], [1, 2, 3]]
    };
    let [a, b] = diagonal.map(|i| corners[i].vertex);
    body.set_face_tessellation(FaceId(top as u32), triangles)
        .unwrap();
    body.mark_edge_categories(a, b, EdgeMarks::TRIANGULATION_DIAGONAL);
    let mut tool = make_box([4., 6., 8.]).unwrap();
    for (mesh, name) in [(&mut body, "body"), (&mut tool, "tool")] {
        let origin = mesh.origins.intern(name);
        for face in &mut mesh.faces {
            face.meta.origins = OriginSet::Assigned(vec![origin]);
        }
    }
    let body = solid(&body, &IDENTITY, &mut work);
    let placement = [
        [1., 0., 1., 2.],
        [0., 1., 0., 0.],
        [-1., 0., 1., -2.],
        [0., 0., 0., 1.],
    ];
    let tool = solid(&tool, &placement, &mut work);
    let cut = boolean(&body, &tool, BooleanOp::Difference, &mut work);
    let mut recovered = cut.to_poly_mesh(&IDENTITY, &mut work, CONTROL).unwrap();
    let selected = EdgeSelector::OnSeam {
        a: "body".into(),
        b: "tool".into(),
    }
    .select(&recovered)
    .unwrap();
    assert_eq!(
        selected,
        EdgeSelector::BooleanSeam.select(&recovered).unwrap()
    );
    let mut total_length = 0.;
    for id in &selected {
        let edge = recovered.edges()[id.0 as usize].vertices;
        assert!(
            !recovered
                .edge_marks(edge)
                .contains(EdgeMarks::TRIANGULATION_DIAGONAL)
        );
        let [a, b] = edge.map(|v| recovered.positions[v.0 as usize]);
        assert!(a[0] == a[2] && b[0] == b[2]);
        total_length += length(sub(a, b));
    }
    near(total_length, 4. + 4. * 2.0_f64.sqrt(), 1e-12);
    let [a, b] = recovered.edges()[selected[0].0 as usize].vertices;
    recovered.mark_edge_categories(a, b, EdgeMarks::TRIANGULATION_DIAGONAL);
    assert_eq!(
        selected,
        EdgeSelector::BooleanSeam.select(&recovered).unwrap()
    );
    assert_eq!(
        selected,
        EdgeSelector::OnSeam {
            a: "body".into(),
            b: "tool".into()
        }
        .select(&recovered)
        .unwrap()
    );
}

#[test]
fn world_texel_density_composes_shear_and_scale_across_csg_reentry() {
    let mut work = ledger();
    let mut source = make_box([2., 3., 4.]).unwrap();
    for face in &mut source.faces {
        face.meta.uv_scale_mode = UvScaleMode::WorldTexelDensity;
    }
    let mut shear = IDENTITY;
    shear[0][1] = 0.75;
    shear[1][2] = 0.5;
    let scale = scale([0.5, 2., 4.]);
    let composed = mul(&scale, &shear);
    let direct = solid(&source, &composed, &mut work);
    let after_shear = solid(&source, &shear, &mut work)
        .to_poly_mesh(&IDENTITY, &mut work, CONTROL)
        .unwrap();
    let reentered = solid(&after_shear, &scale, &mut work);
    let samples = |solid: &ManifoldSolid| {
        let surface = solid.reconstruct_surface(0.).unwrap();
        surface
            .triangles
            .into_iter()
            .flat_map(|tri| {
                tri.vertices
                    .map(|v| surface.positions[v as usize].map(f64::to_bits))
                    .into_iter()
                    .zip(
                        tri.uv0
                            .map(|uv| uv.map(|v| if v == 0. { 0 } else { v.to_bits() })),
                    )
            })
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(samples(&reentered), samples(&direct));
}
