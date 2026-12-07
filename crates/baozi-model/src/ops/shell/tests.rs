use std::time::Instant;

use super::{ShellDirection, make_shell, make_shell_with_control};
use crate::csg::CsgControl;
use crate::material::{MaterialSlotId, OriginSet};
use crate::math::{add, mul_scalar, sub};
use crate::mesh::{Corner, Face, FaceId, PolyMesh, VertId};
use crate::primitives::{make_box, make_sweep};
use crate::profile::Profile2D;
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelBudget, ModelErrorKind, ModelLedger, Path3D};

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
        None,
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
fn opening_selection_uses_the_implicit_origin() {
    let source = make_box([2.; 3]).unwrap();
    let top_of_stock = FaceSelector::And(vec![
        FaceSelector::Top,
        FaceSelector::FromPart("stock".into()),
    ]);
    let out = make_shell_with_control(
        &source,
        0.25,
        ShellDirection::Inward,
        Some(&top_of_stock),
        &SelectorAssertion::ExactCount(1),
        Some("stock"),
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap();
    let rims = FaceSelector::Tag("shell_rim".into()).select(&out).unwrap();
    assert_eq!(rims.len(), 4);
    assert!(
        out.faces
            .iter()
            .all(|face| face.meta.origins == OriginSet::Unassigned)
    );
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
    let closed = make_shell(
        &source,
        0.25,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
    .unwrap();
    let cap_normal = source.face_normal(FaceId(5)).unwrap();
    let i = center.0 as usize;
    assert_eq!(closed.positions[i], source.positions[i]);
    assert_eq!(
        closed.positions[source.positions.len() + i],
        sub(source.positions[i], mul_scalar(cap_normal, 0.25))
    );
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

#[test]
fn shell_preserves_hard_edges_on_both_retained_layers() {
    let mut base = make_box([2.; 3]).unwrap();
    let cap = base.faces.pop().unwrap();
    let [a, b, c, d]: [_; 4] = cap.corners.try_into().unwrap();
    let material = MaterialSlotId(7);
    let mut meta = cap.meta;
    meta.material = material;
    for corners in [[a, b, c], [c, d, a]] {
        base.faces.push(Face {
            corners: corners.into(),
            meta: meta.clone(),
        });
    }
    base.rebuild_adjacency().unwrap();
    base.mark_construction_edge(a.vertex, c.vertex);
    base.mark_construction_edge(b.vertex, c.vertex);

    // A wall edge, an opening boundary edge, and a diagonal inside the opening.
    let hard_edges = [
        [VertId(0), VertId(1)],
        [a.vertex, b.vertex],
        [a.vertex, c.vertex],
    ];
    let mut source = base.clone();
    for [a, b] in hard_edges {
        source.mark_hard_edge(a, b);
    }
    let opening = FaceSelector::Material(material);
    let shell = |mesh: &PolyMesh, opening: Option<&FaceSelector>, ledger: &mut ModelLedger| {
        make_shell(
            mesh,
            0.25,
            ShellDirection::Inward,
            opening,
            &SelectorAssertion::None,
            ledger,
            None,
        )
    };
    for opening in [None, Some(&opening)] {
        let mut base_ledger = ledger();
        let mut expected = shell(&base, opening, &mut base_ledger).unwrap();
        let retained_edges = if opening.is_some() {
            &hard_edges[..2]
        } else {
            &hard_edges[..]
        };
        let layer = base.positions.len() as u32;
        for &[a, b] in retained_edges {
            expected.mark_hard_edge(a, b);
            expected.mark_hard_edge(VertId(a.0 + layer), VertId(b.0 + layer));
        }

        let mut ledger = ledger();
        let mesh = shell(&source, opening, &mut ledger).unwrap();
        assert_eq!(mesh.hard_edges(), expected.hard_edges());
        assert_eq!(mesh, expected);
        assert_eq!(
            ledger.usage().memory_bytes,
            base_ledger.usage().memory_bytes + retained_edges.len() * 2 * 64
        );

        let mut tight = ModelLedger::new(&ModelBudget {
            max_memory_bytes: ledger.usage().memory_bytes - 1,
            ..Default::default()
        });
        assert_eq!(
            shell(&source, opening, &mut tight).unwrap_err().kind,
            ModelErrorKind::BudgetExceeded
        );
    }
}
