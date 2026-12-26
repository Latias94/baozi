//! Shell geometry and attribute contracts on materialized surfaces.

use std::f64::consts::TAU;

use baozi_model::material::{MaterialSlotId, OriginSet};
use baozi_model::math::{cross, dot, length, normalize, sub};
use baozi_model::mesh::{Corner, EdgeMarks, Face, FaceId, PolyMesh, VertId};
use baozi_model::ops::{Axis, ShellDirection, make_shell, slice_along_axis};
use baozi_model::primitives::{extrude_profile, make_box};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{FaceSelector, SelectorAssertion};
use baozi_model::{ModelError, ModelErrorKind, ModelLedger};

fn ledger() -> ModelLedger {
    ModelLedger::new(&Default::default())
}

fn shell(
    source: &PolyMesh,
    thickness: f64,
    direction: ShellDirection,
    opening: Option<&FaceSelector>,
) -> Result<PolyMesh, ModelError> {
    make_shell(
        source,
        thickness,
        direction,
        opening,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
}

fn assert_volume(mesh: &PolyMesh, expected: f64) {
    let actual = mesh
        .validate_surface_mesh(&mut ledger(), None)
        .unwrap()
        .signed_volume;
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn concave_l_bracket_has_exact_offsets_in_all_directions() {
    let source = extrude_profile(
        &Profile2D {
            outer: vec![[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]],
            holes: vec![],
        },
        2.,
        None,
        None,
    )
    .unwrap();
    let volume_at = |offset: f64| {
        let arm = 1. + 2. * offset;
        let span = 3. + 2. * offset;
        (2. * arm * span - arm * arm) * (2. + 2. * offset)
    };
    for (direction, outer, inner) in [
        (ShellDirection::Inward, 0., -0.25),
        (ShellDirection::Outward, 0.25, 0.),
        (ShellDirection::Centered, 0.125, -0.125),
    ] {
        let result = shell(&source, 0.25, direction, None).unwrap();
        assert_volume(&result, volume_at(outer) - volume_at(inner));
        assert_eq!(result.faces.len(), 2 * source.faces.len());
    }
}

#[test]
fn an_exact_acute_miter_can_exceed_three_wall_thicknesses() {
    let source = extrude_profile(
        &Profile2D::from_loops(vec![[0., 0.], [4., -1.], [4., 1.]], vec![]).unwrap(),
        2.,
        None,
        None,
    )
    .unwrap();
    let thickness = 0.01;
    let result = shell(&source, thickness, ShellDirection::Inward, None).unwrap();
    let n = source.positions.len();
    assert_eq!(result.positions[..n], source.positions);
    let tip = result.positions[n..]
        .iter()
        .min_by(|a, b| a[0].total_cmp(&b[0]))
        .unwrap();
    assert!(tip[0] > 3. * thickness);
    assert!((tip[0] - thickness * 17_f64.sqrt()).abs() < 1e-12);
    let inradius = 4. / (1. + 17_f64.sqrt());
    let cavity = 4. * (1. - thickness / inradius).powi(2) * (2. - 2. * thickness);
    assert_volume(&result, 8. - cavity);
}

#[test]
fn opening_a_concave_holed_cap_uses_both_perimeters_and_no_internal_diagonals() {
    let source = extrude_profile(
        &Profile2D {
            outer: vec![[0., 0.], [6., 0.], [6., 3.], [3., 3.], [3., 6.], [0., 6.]],
            holes: vec![vec![[1., 1.], [1., 2.], [2., 2.], [2., 1.]]],
        },
        2.,
        None,
        None,
    )
    .unwrap();
    let top = FaceSelector::Tag("cap_top".into());
    assert_eq!(top.select(&source).unwrap().len(), 10);
    assert!(source.construction_edges().is_empty());
    assert!(source.triangulation_diagonals().is_empty());
    let out = shell(&source, 0.25, ShellDirection::Inward, Some(&top)).unwrap();
    assert_volume(&out, 52. - 19. * 1.75);
    let rims = FaceSelector::Tag("shell_rim".into()).select(&out).unwrap();
    assert_eq!(rims.len(), 10);
    let mut seam_starts = 0;
    for id in rims {
        let face = &out.faces[id.0 as usize];
        assert_eq!(face.corners.len(), 4);
        assert_eq!(out.triangulate_face(id).unwrap().len(), 2);
        assert!(
            face.corners
                .iter()
                .all(|c| out.positions[c.vertex.0 as usize][1] == 1.)
        );
        seam_starts += usize::from(face.corners[0].uv0[0].abs() < 1e-6);
    }
    assert_eq!(seam_starts, 2);
}

#[test]
fn opening_checks_every_face_against_the_same_seed_plane() {
    let source = make_box([8., 2., 2.]).unwrap();
    let mut source = slice_along_axis(&source, Axis::X, 4, &mut ledger(), None).unwrap();
    for [x, y, _] in &mut source.positions {
        if *y > 0. {
            let i = (*x + 4.) / 2.;
            *y += 1.4e-10 * i * (i - 1.) / 2.;
        }
    }
    source.validate_surface_mesh(&mut ledger(), None).unwrap();
    let top = FaceSelector::Tag("cap_top".into());
    assert_eq!(top.select(&source).unwrap().len(), 4);
    let error = shell(&source, 0.25, ShellDirection::Inward, Some(&top)).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("coplanar"), "{error}");
}

fn cubes_at(offset: f64) -> PolyMesh {
    let mut a = make_box([2.; 3]).unwrap();
    let mut b = a.clone();
    for face in &mut a.faces {
        face.meta.material = MaterialSlotId(1);
    }
    let layer = a.positions.len() as u32;
    for face in &mut b.faces {
        for corner in &mut face.corners {
            corner.vertex.0 += layer;
        }
    }
    for p in &mut b.positions {
        p[0] += offset;
    }
    a.faces.extend(b.faces);
    a.positions.extend(b.positions);
    a.rebuild_adjacency().unwrap();
    a
}

#[test]
fn separate_components_can_mix_closed_walls_and_open_rims() {
    let source = cubes_at(5.);
    let part = FaceSelector::Material(MaterialSlotId(1));
    let opening = FaceSelector::And(vec![
        part.clone(),
        FaceSelector::Facing {
            dir: [0., 1., 0.],
            angle_tol_deg: 0.,
        },
    ]);
    let result = shell(&source, 0.25, ShellDirection::Inward, Some(&opening)).unwrap();
    assert_volume(&result, 16. - 1.5 * 1.5 * (1.5 + 1.75));
    let removed = shell(&source, 0.25, ShellDirection::Inward, Some(&part)).unwrap_err();
    assert_eq!(removed.kind, ModelErrorKind::InvalidRecipe);
    assert!(removed.message.contains("component"));
}

#[test]
fn outward_shells_reject_collision_between_components() {
    let source = cubes_at(2.25);
    let error = shell(&source, 0.25, ShellDirection::Outward, None).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("swept collision"));
}

fn staggered_cylinder(segments: u32) -> PolyMesh {
    let mut positions = Vec::new();
    for ring in 0..5 {
        let phase = if ring == 2 { 0.37 } else { 0. };
        for step in 0..segments {
            let (sin, cos) = (TAU * (f64::from(step) + phase) / f64::from(segments)).sin_cos();
            positions.push([cos, f64::from(ring) - 2., sin]);
        }
    }
    let polygon = |vertices: Vec<u32>, smoothing_group| Face {
        corners: vertices
            .into_iter()
            .map(|vertex| Corner {
                vertex: VertId(vertex),
                uv0: [0.; 2],
            })
            .collect(),
        meta: baozi_model::material::FaceMeta {
            smoothing_group,
            ..Default::default()
        },
    };
    let mut faces = vec![
        polygon((0..segments).collect(), 0),
        polygon((4 * segments..5 * segments).rev().collect(), 0),
    ];
    for ring in 0..4 {
        for j in 0..segments {
            let a = ring * segments + j;
            let b = ring * segments + (j + 1) % segments;
            faces.push(polygon(vec![a, a + segments, b + segments, b], 1));
        }
    }
    let mut mesh = PolyMesh::new(positions, faces, Default::default()).unwrap();
    for i in 2..mesh.faces.len() {
        mesh.set_face_tessellation(FaceId(i as u32), vec![[0, 1, 2], [0, 2, 3]])
            .unwrap();
    }
    mesh
}

#[test]
fn smooth_cylinder_bounds_the_qef_residual_and_rejects_it_at_a_hard_edge() {
    let segments = 12;
    let mut source = staggered_cylinder(segments);
    let thickness = 0.125;
    let out = shell(&source, thickness, ShellDirection::Inward, None).unwrap();
    let count = source.positions.len();
    let wall: Vec<_> = out.positions[..count]
        .iter()
        .zip(&out.positions[count..])
        .map(|(&outer, &inner)| sub(outer, inner))
        .collect();
    assert!(wall.iter().all(|&d| length(d) <= 3. * thickness));
    let mut max_error = 0.0_f64;
    for (i, face) in source.faces.iter().enumerate() {
        for triangle in source.triangulate_face(FaceId(i as u32)).unwrap() {
            let vertices = triangle.map(|corner| face.corners[corner].vertex.0 as usize);
            let [a, b, c] = vertices.map(|vertex| source.positions[vertex]);
            let normal = normalize(cross(sub(b, a), sub(c, a))).unwrap();
            for vertex in vertices {
                let actual = dot(wall[vertex], normal);
                assert!(actual > 0.);
                max_error = max_error.max((actual / thickness - 1.).abs());
            }
        }
    }
    assert!(max_error > 0.001 && max_error <= 0.05, "{max_error}");

    source.mark_edge_categories(
        VertId(2 * segments),
        VertId(2 * segments + 1),
        EdgeMarks::HARD,
    );
    let error = shell(&source, thickness, ShellDirection::Inward, None).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("no common intersection"));
}

#[test]
fn shell_preserves_origins_and_all_retained_edge_categories() {
    let mut source = make_box([2.; 3]).unwrap();
    let origin = source.origins.intern("stock");
    for face in &mut source.faces {
        face.meta.origins = OriginSet::Assigned(vec![origin]);
    }
    let [a, b] = source.edges()[0].vertices;
    let marks = EdgeMarks::HARD
        | EdgeMarks::BOOLEAN_SEAM
        | EdgeMarks::CONSTRUCTION
        | EdgeMarks::TRIANGULATION_DIAGONAL;
    source.mark_edge_categories(a, b, marks);
    let top = FaceSelector::Facing {
        dir: [0., 1., 0.],
        angle_tol_deg: 0.,
    };
    let out = shell(&source, 0.25, ShellDirection::Centered, Some(&top)).unwrap();
    assert_eq!(out.origins, source.origins);
    assert!(
        out.faces
            .iter()
            .all(|face| face.meta.origins == source.faces[0].meta.origins)
    );
    for layer in [0, source.positions.len() as u32] {
        assert_eq!(
            out.edge_marks([VertId(a.0 + layer), VertId(b.0 + layer)]),
            marks
        );
    }
}

#[test]
fn shell_rejects_offsets_that_round_away_in_realized_coordinates() {
    let mut source = make_box([2.; 3]).unwrap();
    for point in &mut source.positions {
        point[0] += 2.0_f64.powi(40);
    }
    let error = shell(&source, 1e-6, ShellDirection::Inward, None).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("cannot be resolved"));
}
