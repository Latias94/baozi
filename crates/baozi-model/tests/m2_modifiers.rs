//! Surface, provenance, and differential contracts for the Wave 2B modifiers.

use baozi_core::CancellationToken;
use baozi_model::material::MaterialSlotId;
use baozi_model::math::{dot, length, sub};
use baozi_model::mesh::{Corner, EdgeId, Face, FaceId, PolyMesh, VertId};
use baozi_model::ops::{
    Axis, DeformKind, ShellDirection, deform_sockets, make_deform, make_shell, slice_along_axis,
};
use baozi_model::primitives::make_box;
use baozi_model::selector::{FaceSelector, SelectorAssertion};
use baozi_model::socket::Socket;
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn ledger() -> ModelLedger {
    ModelLedger::new(&Default::default())
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-9, "{x} != {y}");
}
fn volume(mesh: &PolyMesh) -> f64 {
    mesh.validate_surface_mesh(&mut ledger(), None)
        .unwrap()
        .signed_volume
}
fn facing(dir: [f64; 3]) -> FaceSelector {
    FaceSelector::Facing {
        dir,
        angle_tol_deg: 0.,
    }
}
fn cube_shell(
    t: f64,
    d: ShellDirection,
    remove: Option<&FaceSelector>,
) -> Result<PolyMesh, baozi_model::ModelError> {
    make_shell(
        &make_box([2.; 3]).unwrap(),
        t,
        d,
        remove,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
}
#[test]
fn closed_shells_have_analytical_volumes_and_reject_collapse() {
    for (d, exterior, interior) in [
        (ShellDirection::Inward, 2_f64, 1.5_f64),
        (ShellDirection::Centered, 2.25, 1.75),
        (ShellDirection::Outward, 2.5, 2.),
    ] {
        let mesh = cube_shell(0.25, d, None).unwrap();
        near(volume(&mesh), exterior.powi(3) - interior.powi(3));
        assert_eq!(mesh.faces.len(), 12);
        assert_eq!(
            FaceSelector::Tag("shell_inner".into())
                .select(&mesh)
                .unwrap()
                .len(),
            6
        );
    }
    for t in [1., 1.1, 2., 0., f64::NAN] {
        assert_eq!(
            cube_shell(t, ShellDirection::Inward, None)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}
#[test]
fn open_cube_has_flush_metric_rims_and_exact_volume() {
    let top = facing([0., 1., 0.]);
    let mut cube = make_box([2.; 3]).unwrap();
    for (i, f) in cube.faces.iter_mut().enumerate() {
        f.meta.material = MaterialSlotId(i as u32);
    }
    let mesh = make_shell(
        &cube,
        0.25,
        ShellDirection::Inward,
        Some(&top),
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap();
    near(volume(&mesh), 8. - 1.5 * 1.5 * 1.75);
    let rim = FaceSelector::Tag("shell_rim".into()).select(&mesh).unwrap();
    assert_eq!(rim.len(), 4);
    assert_eq!(
        FaceSelector::Tag("shell_inner".into())
            .select(&mesh)
            .unwrap()
            .len(),
        5
    );
    for (i, id) in rim.into_iter().enumerate() {
        let f = &mesh.faces[id.0 as usize];
        let basis = f.meta.uv_basis.unwrap();
        for (j, c) in f.corners.iter().enumerate() {
            let p = mesh.positions[c.vertex.0 as usize];
            near(p[1], 1.);
            assert_eq!(basis.project(p), c.uv0);
            near(c.uv0[1].into(), if j < 2 { 0. } else { 0.25 });
        }
        near(f.corners[0].uv0[0].into(), 2. * i as f64);
        let h = mesh.half_edges().iter().find(|h| h.face == id).unwrap();
        let neighbor = mesh.half_edges()[h.twin.unwrap().0 as usize].face;
        assert_eq!(
            mesh.faces[neighbor.0 as usize].meta.material,
            f.meta.material
        );
    }
}
#[test]
fn openings_must_be_nonempty_proper_and_disjoint() {
    let run = |s| cube_shell(0.25, ShellDirection::Inward, Some(&s));
    assert_eq!(
        run(FaceSelector::All).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    assert_eq!(
        run(FaceSelector::Tag("missing".into())).unwrap_err().kind,
        ModelErrorKind::SelectorMismatch
    );
    assert_eq!(
        run(FaceSelector::Or(vec![
            facing([1., 0., 0.]),
            facing([0., 1., 0.])
        ]))
        .unwrap_err()
        .kind,
        ModelErrorKind::InvalidRecipe
    );
    let tube = run(FaceSelector::Or(vec![
        facing([0., 1., 0.]),
        facing([0., -1., 0.]),
    ]))
    .unwrap();
    near(volume(&tube), 8. - 1.5 * 1.5 * 2.);
}
#[test]
fn coplanar_support_constraints_preserve_logical_faces() {
    let mut cube = make_box([2.; 3]).unwrap();
    let face = cube.faces.pop().unwrap();
    let [a, b, c, d]: [_; 4] = face.corners.try_into().unwrap();
    for (i, corners) in [[a, b, c], [c, d, a]].into_iter().enumerate() {
        let mut meta = face.meta.clone();
        meta.material = MaterialSlotId((7 + i) as u32);
        cube.faces.push(Face {
            corners: corners.into(),
            meta,
        });
    }
    cube.rebuild_adjacency().unwrap();
    cube.mark_construction_edge(a.vertex, c.vertex);
    let mesh = make_shell(
        &cube,
        0.25,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
    .unwrap();
    near(volume(&mesh), 8. - 1.5_f64.powi(3));
    assert_eq!(mesh.faces.len(), 14);
    for slot in [7, 8] {
        assert_eq!(
            FaceSelector::Material(MaterialSlotId(slot))
                .select(&mesh)
                .unwrap()
                .len(),
            2
        );
    }
}
#[cfg(feature = "csg")]
#[test]
fn open_shell_supports_boolean_cut() {
    use baozi_model::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid};
    use baozi_model::math::{IDENTITY, translate};
    let mesh = cube_shell(0.25, ShellDirection::Inward, Some(&facing([0., 1., 0.]))).unwrap();
    let control = CsgControl {
        cancel: None,
        deadline: None,
    };
    let mut ledger = ledger();
    let shell = ManifoldSolid::from_mesh(&mesh, &IDENTITY, None, &mut ledger, control).unwrap();
    let cutter = ManifoldSolid::from_mesh(
        &make_box([1., 0.5, 0.5]).unwrap(),
        &translate([1., 0., 0.]),
        None,
        &mut ledger,
        control,
    )
    .unwrap();
    let cut = shell
        .boolean(
            &cutter,
            BooleanOp::Difference,
            CsgEngineKind::Exact,
            &mut ledger,
            control,
        )
        .unwrap();
    let surface = cut.reconstruct_surface(0.).unwrap();
    assert!(surface.boolean_seam_edge_count > 0);
    let mut v = 0.;
    for tri in &surface.triangles {
        let [a, b, c] = tri.vertices.map(|i| surface.positions[i as usize]);
        v += dot(a, baozi_model::math::cross(b, c)) / 6.;
    }
    near(v, volume(&mesh) - 0.25 * 0.5 * 0.5);
}
#[test]
fn slice_reuses_on_plane_edges_and_interpolates_each_faces_uvs() {
    let mut mesh = make_box([2.; 3]).unwrap();
    // A shear puts two complete original edges on x=0 and makes the caps cross it.
    for p in &mut mesh.positions {
        p[0] += p[1];
    }
    for (i, face) in mesh.faces.iter_mut().enumerate() {
        face.meta.material = MaterialSlotId(i as u32);
        face.meta.smoothing_group = i as u32;
        for c in &mut face.corners {
            c.uv0 = [
                10. * i as f32 + mesh.positions[c.vertex.0 as usize][0] as f32,
                i as f32,
            ];
        }
        face.meta.uv_basis = None;
    }
    let sliced = slice_along_axis(&mesh, Axis::X, 4, &mut ledger(), None).unwrap();
    near(volume(&sliced), 8.);
    assert_eq!(sliced.positions.len(), 16);
    assert_eq!(sliced.positions[..8], mesh.positions);
    let mut used = std::collections::BTreeSet::new();
    for f in &sliced.faces {
        let i = f.meta.material.0 as usize;
        assert_eq!(f.meta, mesh.faces[i].meta);
        for c in &f.corners {
            let x = sliced.positions[c.vertex.0 as usize][0];
            assert_eq!(c.uv0, [10. * i as f32 + x as f32, i as f32]);
            if c.vertex == VertId(8) {
                used.insert(i);
            }
        }
    }
    assert_eq!(used.len(), 2);
    let again = slice_along_axis(&sliced, Axis::X, 4, &mut ledger(), None).unwrap();
    assert_eq!(again, sliced);
}

fn box_with_non_affine_top_uvs(retain_basis: bool) -> PolyMesh {
    let mut mesh = make_box([2.; 3]).unwrap();
    let top = facing([0., 1., 0.]).select(&mesh).unwrap()[0];
    mesh.set_face_tessellation(top, vec![[0, 1, 2], [0, 2, 3]])
        .unwrap();
    let face = &mut mesh.faces[top.0 as usize];
    face.meta.material = MaterialSlotId(7);
    if !retain_basis {
        face.meta.uv_basis = None;
    }
    for (corner, u) in face.corners.iter_mut().zip([0., 0., 1., 0.]) {
        corner.uv0 = [u, 0.];
    }
    mesh
}

#[test]
fn slice_preserves_piecewise_uvs_at_the_source_diagonal() {
    for retain_basis in [false, true] {
        let source = box_with_non_affine_top_uvs(retain_basis);
        let sliced = slice_along_axis(&source, Axis::X, 2, &mut ledger(), None).unwrap();
        near(volume(&sliced), 8.);
        let center = sliced
            .positions
            .iter()
            .position(|&position| position == [0., 1., 0.])
            .unwrap();
        let at_center: Vec<_> = sliced
            .faces
            .iter()
            .filter(|face| face.meta.material == MaterialSlotId(7))
            .flat_map(|face| &face.corners)
            .filter(|corner| corner.vertex == VertId(center as u32))
            .collect();
        assert_eq!(at_center.len(), 4);
        assert!(at_center.iter().all(|corner| corner.uv0 == [0.5, 0.]));
        let diagonals: Vec<_> = sliced
            .edges()
            .iter()
            .enumerate()
            .filter(|(i, _)| sliced.is_construction_edge(EdgeId(*i as u32)))
            .collect();
        assert_eq!(diagonals.len(), 2);
        assert!(
            diagonals
                .iter()
                .all(|(_, edge)| edge.vertices.contains(&VertId(center as u32)))
        );
    }
}

#[test]
fn slice_distinguishes_nearby_vertices_from_exact_cut_planes() {
    let mut source = slice_along_axis(&rod(), Axis::X, 2, &mut ledger(), None).unwrap();
    let near_plane = 4e-10;
    for point in &mut source.positions {
        if point[0] == 0.0 {
            point[0] = near_plane;
        }
    }
    let sliced = slice_along_axis(&source, Axis::X, 2, &mut ledger(), None).unwrap();
    assert_eq!(sliced.positions[..source.positions.len()], source.positions);
    assert_eq!(sliced.positions[source.positions.len()..].len(), 4);
    assert!(
        sliced.positions[source.positions.len()..]
            .iter()
            .all(|point| point[0] == 0.0)
    );
    let deformed = make_deform(&source, twist(60.), Some(2), &mut ledger(), None).unwrap();
    assert!(volume(&deformed) > 0.0);
}

#[test]
fn slice_accepts_small_spans_but_rejects_unrepresentable_cut_planes() {
    let tiny = make_box([1e-17; 3]).unwrap();
    let sliced = slice_along_axis(&tiny, Axis::X, 2, &mut ledger(), None).unwrap();
    assert_eq!(sliced.positions.len(), 12);
    near(volume(&sliced) / volume(&tiny), 1.0);
    assert_eq!(
        make_deform(&tiny, bend(0.), Some(2), &mut ledger(), None).unwrap(),
        tiny
    );

    let mut narrow = rod();
    for point in &mut narrow.positions {
        point[0] = if point[0] < 0. {
            1.0
        } else {
            1.0_f64.next_up()
        };
    }
    let err = slice_along_axis(&narrow, Axis::X, 2, &mut ledger(), None).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("indistinguishable"));
}

fn rod() -> PolyMesh {
    make_box([8., 1., 1.]).unwrap()
}
fn bend(angle_deg: f64) -> DeformKind {
    DeformKind::Bend {
        axis: Axis::X,
        bend_axis: Axis::Z,
        angle_deg,
    }
}
fn twist(angle_deg: f64) -> DeformKind {
    DeformKind::Twist {
        axis: Axis::X,
        angle_deg,
    }
}
fn taper() -> DeformKind {
    DeformKind::Taper {
        axis: Axis::X,
        scale_start: [1.2, 0.8],
        scale_end: [0.5, 0.4],
    }
}

#[test]
fn identity_deformations_keep_original_geometry_and_corner_uvs_with_segments() {
    let source = box_with_non_affine_top_uvs(false);
    for kind in [
        bend(0.),
        twist(0.),
        DeformKind::Taper {
            axis: Axis::X,
            scale_start: [1.; 2],
            scale_end: [1.; 2],
        },
    ] {
        assert_eq!(
            make_deform(&source, kind, Some(2), &mut ledger(), None).unwrap(),
            source
        );
    }
}

#[test]
fn deform_orientation_survives_large_and_small_area_vectors() {
    for scale in [1e80, 1e-85] {
        let positions = vec![[0.; 3], [scale, 0., 0.], [0., scale, 0.], [0., 0., scale]];
        let faces = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
            .map(|triangle| Face {
                corners: triangle
                    .map(|vertex| Corner {
                        vertex: VertId(vertex),
                        uv0: [0.; 2],
                    })
                    .into(),
                meta: Default::default(),
            })
            .into();
        let source = PolyMesh::new(positions, faces, Default::default()).unwrap();
        let kind = DeformKind::Taper {
            axis: Axis::X,
            scale_start: [2.; 2],
            scale_end: [2.; 2],
        };
        let deformed = make_deform(&source, kind, None, &mut ledger(), None).unwrap();
        near(volume(&deformed) / volume(&source), 4.0);
    }
}

#[test]
fn signed_bends_and_twists_keep_slab_faces_and_uvs() {
    let source = rod();
    let sliced = slice_along_axis(&source, Axis::X, 16, &mut ledger(), None).unwrap();
    for kind in [bend(90.), bend(-90.), bend(180.), twist(90.), twist(180.)] {
        let mesh = make_deform(&source, kind, Some(16), &mut ledger(), None).unwrap();
        assert!(volume(&mesh) > 0.);
        assert_eq!(mesh.faces.len(), 66);
        assert_ne!(mesh.positions, sliced.positions);
        for (i, (f, s)) in mesh.faces.iter().zip(&sliced.faces).enumerate() {
            assert_eq!(f.corners, s.corners);
            assert_eq!(f.meta.uv_basis, None);
            assert_eq!(
                mesh.triangulate_face(FaceId(i as u32)).unwrap(),
                sliced.triangulate_face(FaceId(i as u32)).unwrap()
            );
        }
    }
    assert_eq!(
        make_deform(&source, bend(0.), None, &mut ledger(), None).unwrap(),
        source
    );
}
#[test]
fn deform_rejects_undersampling_and_singular_parameters() {
    for (kind, minimum) in [(bend(90.), 2), (twist(360.), 12)] {
        let err = make_deform(&rod(), kind, None, &mut ledger(), None).unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
        assert!(err.message.contains(&format!("{minimum} uniform segments")));
    }
    let wide = make_box([1., 8., 1.]).unwrap();
    assert_eq!(
        make_deform(&wide, bend(90.), Some(16), &mut ledger(), None)
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );
    for kind in [
        bend(360.),
        bend(f64::NAN),
        DeformKind::Bend {
            axis: Axis::X,
            bend_axis: Axis::X,
            angle_deg: 0.,
        },
        DeformKind::Taper {
            axis: Axis::Y,
            scale_start: [1., 1.],
            scale_end: [0., 1.],
        },
    ] {
        assert_eq!(
            make_deform(&rod(), kind, None, &mut ledger(), None)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
}
#[test]
fn nonuniform_taper_even_on_planar_faces_invalidates_projection() {
    let source = rod();
    let mesh = make_deform(&source, taper(), None, &mut ledger(), None).unwrap();
    assert!(volume(&mesh) > 0.);
    for (a, b) in source.faces.iter().zip(&mesh.faces) {
        assert!(a.meta.uv_basis.is_some());
        assert_eq!(b.meta.uv_basis, None);
        assert_eq!(a.corners, b.corners);
    }
    for (p, q) in source.positions.iter().zip(mesh.positions) {
        let [sy, sz] = if p[0] < 0. { [1.2, 0.8] } else { [0.5, 0.4] };
        assert_eq!(q, [p[0], sy * p[1], sz * p[2]]);
    }
}
#[test]
fn sockets_follow_signed_centerline_and_analytical_jacobian() {
    let bounds = rod().aabb().unwrap();
    let mut socket = Socket {
        name: "tip".into(),
        origin: [4., 0., 0.],
        up: [0., 1., 0.],
        forward: [1., 0., 0.],
    };
    for sign in [1., -1.] {
        let out = deform_sockets(&[socket.clone()], bounds, bend(sign * 90.))
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(out.name, "tip");
        let r = 16. / std::f64::consts::PI;
        near(length(sub(out.origin, [r - 4., sign * r, 0.])), 0.);
        near(length(sub(out.up, [-sign, 0., 0.])), 0.);
        near(length(sub(out.forward, [0., sign, 0.])), 0.);
    }
    socket.origin = [0.3, 0.25, -0.125];
    socket.up = [1., 0., 0.];
    socket.forward = [0., 1., 0.];
    for kind in [twist(90.), taper(), bend(-90.)] {
        let map = |s: &Socket| {
            deform_sockets(std::slice::from_ref(s), bounds, kind)
                .unwrap()
                .pop()
                .unwrap()
        };
        let frame = map(&socket);
        let mut lo = socket.clone();
        let mut hi = socket.clone();
        lo.origin[0] -= 1e-5;
        hi.origin[0] += 1e-5;
        let tangent = baozi_model::math::normalize(sub(map(&hi).origin, map(&lo).origin)).unwrap();
        near(dot(frame.up, tangent), 1.);
        near(dot(frame.up, frame.forward), 0.);
        near(length(frame.forward), 1.);
    }
    socket.origin = [0., 10., 0.];
    assert!(deform_sockets(&[socket], bounds, bend(90.)).is_err());
}
#[test]
fn modifiers_respect_budget_and_cancellation() {
    let tiny = ModelBudget {
        max_vertices: 8,
        ..Default::default()
    };
    let source = rod();
    assert_eq!(
        slice_along_axis(&source, Axis::X, 16, &mut ModelLedger::new(&tiny), None)
            .unwrap_err()
            .kind,
        ModelErrorKind::BudgetExceeded
    );
    assert_eq!(
        make_shell(
            &source,
            0.1,
            ShellDirection::Inward,
            None,
            &SelectorAssertion::None,
            &mut ModelLedger::new(&tiny),
            None
        )
        .unwrap_err()
        .kind,
        ModelErrorKind::BudgetExceeded
    );
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(
        make_deform(&source, bend(90.), Some(16), &mut ledger(), Some(&token))
            .unwrap_err()
            .kind,
        ModelErrorKind::Cancelled
    );
}

#[test]
fn shell_accepts_concave_and_disconnected_sources_and_rejects_nonplanar_faces() {
    use baozi_model::primitives::extrude_profile;
    use baozi_model::profile::Profile2D;
    let concave = extrude_profile(
        &Profile2D {
            outer: vec![[0., 0.], [3., 0.], [3., 1.], [1., 1.], [1., 3.], [0., 3.]],
            holes: vec![],
        },
        1.,
        None,
        None,
    )
    .unwrap();
    let mut bent = rod();
    bent.positions[0][1] += 0.1;
    for mesh in [&concave, &bent] {
        assert_eq!(
            slice_along_axis(mesh, Axis::X, 4, &mut ledger(), None)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    let sliced = slice_along_axis(&rod(), Axis::X, 2, &mut ledger(), None).unwrap();
    let mut pair = rod();
    let mut other = pair.clone();
    for p in &mut other.positions {
        p[1] += 3.;
    }
    for f in &mut other.faces {
        for c in &mut f.corners {
            c.vertex.0 += pair.positions.len() as u32;
        }
    }
    pair.faces.extend(other.faces);
    pair.positions.extend(other.positions);
    pair.rebuild_adjacency().unwrap();
    let shell = |mesh: &PolyMesh| {
        make_shell(
            mesh,
            0.1,
            ShellDirection::Inward,
            None,
            &Default::default(),
            &mut ledger(),
            None,
        )
    };
    let rod_wall = 8. - 7.8 * 0.8 * 0.8;
    for (mesh, expected) in [
        (&concave, 5. - 3.84 * 0.8),
        (&sliced, rod_wall),
        (&pair, 2. * rod_wall),
    ] {
        let wall = shell(mesh).unwrap();
        near(volume(&wall), expected);
        assert_eq!(wall.aabb(), mesh.aabb());
    }
    assert_eq!(
        shell(&bent).unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
}

fn pyramid(half_width: f64) -> PolyMesh {
    let positions = vec![
        [-half_width, -1., -1.],
        [half_width, -1., -1.],
        [half_width, 1., -1.],
        [-half_width, 1., -1.],
        [0., 0., 1.],
    ];
    let face = |ids: &[u32]| Face {
        corners: ids
            .iter()
            .map(|&v| Corner {
                vertex: VertId(v),
                uv0: [0.; 2],
            })
            .collect(),
        meta: Default::default(),
    };
    let mut faces = vec![face(&[3, 2, 1, 0])];
    for i in 0..4 {
        faces.push(face(&[i, (i + 1) % 4, 4]));
    }
    PolyMesh::new(positions, faces, Default::default()).unwrap()
}
#[test]
fn high_valence_offsets_require_all_incident_residuals_and_reject_pinched_rims() {
    let mut square = pyramid(1.);
    let shell = |mesh: &PolyMesh, selector: Option<&FaceSelector>| {
        make_shell(
            mesh,
            0.1,
            ShellDirection::Inward,
            selector,
            &Default::default(),
            &mut ledger(),
            None,
        )
    };
    assert!(volume(&shell(&square, None).unwrap()) > 0.);
    for i in [1, 3] {
        square.faces[i].meta.material = MaterialSlotId(2);
    }
    assert_eq!(
        shell(&square, Some(&FaceSelector::Material(MaterialSlotId(2))))
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );
    let err = shell(&pyramid(1.5), None).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("no common intersection"));
}
