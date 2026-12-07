use crate::mesh::VertId;
use crate::primitives::make_box;
use crate::{ModelBudget, ModelLedger};

use super::*;

#[test]
fn inherited_diagonal_keeps_a_disk_with_an_interior_vertex_triangulated() {
    let cube = make_box([2.0; 3]).unwrap();
    let mut positions = cube.positions;
    let center = VertId(positions.len() as u32);
    positions.push([-1.0, 0.0, 0.0]);
    let mut faces = Vec::new();
    let mut keys = Vec::new();
    for (index, face) in cube.faces.into_iter().enumerate() {
        let triangles = if index == 0 {
            let interior = Corner {
                vertex: center,
                uv0: face
                    .meta
                    .uv_basis
                    .unwrap()
                    .project(positions[center.0 as usize]),
            };
            (0..4)
                .map(|i| [face.corners[i], face.corners[(i + 1) % 4], interior])
                .collect::<Vec<_>>()
        } else {
            [[0, 1, 2], [0, 2, 3]]
                .map(|triangle| triangle.map(|i| face.corners[i]))
                .into()
        };
        for corners in triangles {
            faces.push(Face {
                corners: corners.into(),
                meta: face.meta.clone(),
            });
            keys.push(FaceKey {
                run: 0,
                source: FaceId(index as u32),
                logical: FaceId(index as u32),
            });
        }
    }
    let inherited = faces[0].corners[0].vertex;
    let mut raw = PolyMesh::new(positions, faces, cube.tags).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let control = crate::csg::CsgControl::default();
    let (_, components) = raw
        .validate_surface_mesh_with_scratch(&mut ledger, control, 0)
        .unwrap();
    let mut work = Work {
        ledger: &mut ledger,
        control,
    };

    let unmarked = coplanar_faces(raw.clone(), &keys, components, &mut work).unwrap();
    assert_eq!(unmarked.faces.len(), 6);
    assert!(!unmarked.positions.contains(&[-1.0, 0.0, 0.0]));
    assert!(unmarked.triangulation_diagonals().is_empty());

    raw.mark_edge_categories(inherited, center, EdgeMarks::TRIANGULATION_DIAGONAL);
    let recovered = coplanar_faces(raw, &keys, components, &mut work).unwrap();
    assert_eq!(recovered.faces.len(), 9);
    assert_eq!(recovered.positions[center.0 as usize], [-1.0, 0.0, 0.0]);
    assert_eq!(recovered.triangulation_diagonals().len(), 4);
    assert_eq!(
        recovered.edge_marks([inherited, center]),
        EdgeMarks::TRIANGULATION_DIAGONAL
    );
    assert!(
        recovered
            .triangulation_diagonals()
            .iter()
            .all(|edge| edge.contains(&center))
    );
}

#[test]
fn a_one_ulp_uv_seam_is_not_dissolved_or_marked_as_triangulation() {
    let cube = make_box([2.0; 3]).unwrap();
    let mut faces = Vec::new();
    let mut keys = Vec::new();
    for (index, mut face) in cube.faces.into_iter().enumerate() {
        if index == 0 {
            face.meta.uv_basis = None;
            for corner in &mut face.corners {
                corner.uv0 = corner.uv0.map(|x| x.abs() + 1.0);
            }
        }
        for local in [[0, 1, 2], [0, 2, 3]] {
            faces.push(Face {
                corners: local.map(|i| face.corners[i]).into(),
                meta: face.meta.clone(),
            });
            keys.push(FaceKey {
                run: 0,
                source: FaceId(index as u32),
                logical: FaceId(index as u32),
            });
        }
    }
    let [a, b] = [0, 2].map(|i| faces[0].corners[i].vertex);
    let first_uv = faces[0].corners[0].uv0;
    let mut second_uv = first_uv;
    second_uv[0] = second_uv[0].next_up();
    faces[1].corners[0].uv0 = second_uv;
    let raw = PolyMesh::new(cube.positions, faces, cube.tags).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget::default());
    let control = crate::csg::CsgControl::default();
    let (_, components) = raw
        .validate_surface_mesh_with_scratch(&mut ledger, control, 0)
        .unwrap();
    let mut work = Work {
        ledger: &mut ledger,
        control,
    };

    let recovered = coplanar_faces(raw, &keys, components, &mut work).unwrap();
    assert_eq!(recovered.faces.len(), 7);
    let edge = [a.min(b), a.max(b)];
    assert!(!recovered.triangulation_diagonals().contains(&edge));
    let [a_side, b_side] = recovered
        .edge_pair(recovered.edge_id(edge).unwrap())
        .unwrap();
    let actual = [a_side, b_side].map(|half| {
        recovered.faces[half.face.0 as usize]
            .corners
            .iter()
            .find(|corner| corner.vertex == a)
            .unwrap()
            .uv0
    });
    assert!(actual.contains(&first_uv) && actual.contains(&second_uv));
}
