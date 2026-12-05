use std::time::Instant;

use super::{ShellDirection, make_shell, make_shell_with_control};
use crate::csg::CsgControl;
use crate::material::MaterialSlotId;
use crate::math::{add, mul_scalar};
use crate::mesh::{Corner, Face, FaceId, VertId};
use crate::primitives::{make_box, make_sweep};
use crate::profile::Profile2D;
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelErrorKind, ModelLedger, Path3D};

fn ledger() -> ModelLedger {
    ModelLedger::new(&Default::default())
}

#[test]
fn absent_opening_selector_checks_zero_matches() {
    let source = make_box([2.; 3]).unwrap();
    let shell = |assertion| {
        make_shell(
            &source,
            0.25,
            ShellDirection::Inward,
            None,
            &assertion,
            &mut ledger(),
            None,
        )
    };
    assert!(shell(SelectorAssertion::ExactCount(0)).is_ok());
    for assertion in [
        SelectorAssertion::ExactCount(1),
        SelectorAssertion::NonEmpty,
    ] {
        assert_eq!(
            shell(assertion).unwrap_err().kind,
            ModelErrorKind::SelectorMismatch
        );
    }
}

#[test]
fn expired_deadline_interrupts_shell() {
    let source = make_box([2.; 3]).unwrap();
    let err = make_shell_with_control(
        &source,
        0.25,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::None,
        &mut ledger(),
        CsgControl {
            cancel: None,
            deadline: Some(Instant::now()),
        },
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::DeadlineExceeded);
}

#[test]
fn triangulated_sweep_cap_has_one_rectangular_rim() {
    let path = Path3D::polyline(vec![[0., 0., 0.], [0., 2., 0.]], false).unwrap();
    let source = make_sweep(
        &Profile2D::rect(2., 2.).unwrap(),
        &path,
        None,
        MaterialSlotId(0),
        &mut ledger(),
        None,
    )
    .unwrap();
    let cap = FaceSelector::Tag("sweep_cap_end".into());
    let mesh = make_shell(
        &source,
        0.25,
        ShellDirection::Inward,
        Some(&cap),
        &SelectorAssertion::ExactCount(2),
        &mut ledger(),
        None,
    )
    .unwrap();
    assert!(cap.select(&mesh).unwrap().is_empty());
    let rims = FaceSelector::Tag("shell_rim".into()).select(&mesh).unwrap();
    assert_eq!(rims.len(), 4);
    let mut arc_starts = Vec::new();
    for id in rims {
        let face = &mesh.faces[id.0 as usize];
        assert_eq!(face.corners.len(), 4);
        for corner in &face.corners {
            assert!((mesh.positions[corner.vertex.0 as usize][1] - 2.).abs() < 1e-9);
        }
        arc_starts.push(face.corners[0].uv0[0]);
    }
    arc_starts.sort_by(f32::total_cmp);
    assert_eq!(arc_starts, [0., 2., 4., 6.]);
    let volume = mesh
        .validate_surface_mesh(&mut ledger(), None)
        .unwrap()
        .signed_volume;
    assert!((volume - (8. - 1.5 * 1.5 * 1.75)).abs() < 1e-9);
}

#[test]
fn opening_discards_vertices_inside_a_triangulated_cap() {
    let mut source = make_box([2.; 3]).unwrap();
    let cap = source.faces.pop().unwrap();
    let center = VertId(source.positions.len() as u32);
    let position = cap.corners.iter().fold([0.; 3], |sum, corner| {
        add(sum, source.positions[corner.vertex.0 as usize])
    });
    source.positions.push(mul_scalar(position, 0.25));
    let material = MaterialSlotId(7);
    let mut meta = cap.meta;
    meta.material = material;
    for (i, &a) in cap.corners.iter().enumerate() {
        let b = cap.corners[(i + 1) % cap.corners.len()];
        source.faces.push(Face {
            corners: vec![
                a,
                b,
                Corner {
                    vertex: center,
                    uv0: meta
                        .uv_basis
                        .unwrap()
                        .project(source.positions[center.0 as usize]),
                },
            ],
            meta: meta.clone(),
        });
        source.mark_construction_edge(a.vertex, center);
    }
    source.rebuild_adjacency().unwrap();
    let mesh = make_shell(
        &source,
        0.25,
        ShellDirection::Inward,
        Some(&FaceSelector::Material(material)),
        &SelectorAssertion::ExactCount(4),
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(mesh.positions.len(), 16);
    assert_eq!(
        FaceSelector::Tag("shell_rim".into())
            .select(&mesh)
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn shell_keeps_explicit_diagonal_and_corner_uvs_on_both_walls() {
    let mut source = make_box([2.; 3]).unwrap();
    let id = FaceId(0);
    let default = source.triangulate_face(id).unwrap();
    let explicit = if default
        .iter()
        .all(|tri| tri.contains(&0) && tri.contains(&2))
    {
        vec![[0, 1, 3], [1, 2, 3]]
    } else {
        vec![[0, 1, 2], [0, 2, 3]]
    };
    let face = &mut source.faces[0];
    face.meta.uv_basis = None;
    for (corner, u) in face.corners.iter_mut().zip([0., 0., 1., 0.]) {
        corner.uv0 = [u, 0.];
    }
    source.set_face_tessellation(id, explicit.clone()).unwrap();
    let mesh = make_shell(
        &source,
        0.25,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
    .unwrap();
    let inner = FaceId(1);
    assert!(mesh.has_tessellation(id));
    assert!(mesh.has_tessellation(inner));
    let triangles: Vec<_> = explicit.iter().map(|tri| tri.map(|i| i as usize)).collect();
    assert_eq!(mesh.triangulate_face(id).unwrap(), triangles);
    let reversed: Vec<_> = triangles
        .iter()
        .map(|&[a, b, c]| [3 - a, 3 - c, 3 - b])
        .collect();
    assert_eq!(mesh.triangulate_face(inner).unwrap(), reversed);
    assert_eq!(mesh.faces[0], source.faces[0]);
    for (actual, original) in mesh.faces[1]
        .corners
        .iter()
        .zip(source.faces[0].corners.iter().rev())
    {
        assert_eq!(
            actual.vertex.0,
            original.vertex.0 + source.positions.len() as u32
        );
        assert_eq!(actual.uv0, original.uv0);
    }
}
