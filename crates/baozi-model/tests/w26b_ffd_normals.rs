//! Free-form deformation and face-varying shading regression tests.

use baozi_model::csg::CsgControl;
use baozi_model::math::{Vec3D, add, dot, length, mul_scalar, normalize, sub};
use baozi_model::mesh::{FaceId, PolyMesh};
use baozi_model::ops::subdivide::{SubdivisionScheme, subdivide_with_control};
use baozi_model::ops::transfer_normals::transfer_normals;
use baozi_model::ops::{Axis, DeformKind, lattice_deform, lattice_deform_sockets, make_deform};
use baozi_model::primitives::make_box;
use baozi_model::selector::FaceSelector;
use baozi_model::socket::Socket;
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger, NormalTransferMode};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn refine(mesh: &PolyMesh, scheme: SubdivisionScheme) -> PolyMesh {
    subdivide_with_control(
        mesh,
        1,
        scheme,
        &[],
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap()
}

#[test]
fn twist_keeps_the_box_control_loops_for_catmull_clark() {
    let cube = make_box([2.0; 3]).unwrap();
    let warped = make_deform(
        &cube,
        DeformKind::Twist {
            axis: Axis::Y,
            angle_deg: 20.0,
        },
        None,
        &mut ledger(),
        None,
    )
    .unwrap();
    let refined = refine(&warped, SubdivisionScheme::CatmullClark);
    assert_eq!(refined.faces.len(), 24);
    assert_eq!(refined.edges().len(), 48);
    assert_eq!(refined.positions.len(), 26);
}

#[test]
fn segmented_taper_maps_authored_normals_at_original_and_inserted_corners() {
    let mut cube = make_box([2.0; 3]).unwrap();
    let face = FaceId(1);
    assert_eq!(cube.face_normal(face).unwrap(), [1.0, 0.0, 0.0]);
    for corner in 0..4 {
        cube.set_corner_normal(face, corner, [1.0, 0.3, 0.2])
            .unwrap();
    }
    let n = cube.corner_normal(face, 0).unwrap().map(f64::from);
    let tapered = make_deform(
        &cube,
        DeformKind::Taper {
            axis: Axis::Y,
            scale_start: [1.0, 1.0],
            scale_end: [1.5, 1.0],
        },
        Some(2),
        &mut ledger(),
        None,
    )
    .unwrap();
    let mut inserted = 0;
    for (i, face) in tapered.faces.iter().enumerate() {
        let is_right = face
            .corners
            .iter()
            .all(|c| tapered.positions[c.vertex.0 as usize][0] > 0.0);
        for (local, corner) in face.corners.iter().enumerate() {
            let value = tapered.corner_normal(FaceId(i as u32), local);
            if is_right {
                let y = tapered.positions[corner.vertex.0 as usize][1];
                let x = n[0] / (1.0 + 0.25 * (y + 1.0));
                let expected = normalize([x, n[1] - 0.25 * x, n[2]]).unwrap();
                near(value.unwrap().map(f64::from), expected, 1e-7);
                inserted += usize::from(y == 0.0);
            } else {
                assert_eq!(value, None);
            }
        }
    }
    assert_eq!(inserted, 4);
}

fn near(actual: Vec3D, expected: Vec3D, tolerance: f64) {
    assert!(
        length(sub(actual, expected)) <= tolerance,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn warped_quad_cage_matches_catmull_clark_control_and_limit_points() {
    let cube = make_box([2.0; 3]).unwrap();
    let mut offsets = [[0.0; 3]; 8];
    let lift = 0.36;
    offsets[7][1] = lift;
    let warped = lattice_deform(&cube, [2; 3], &offsets, false, &mut ledger(), None).unwrap();
    assert_eq!(warped.faces.len(), 6);
    assert_eq!(warped.edges().len(), 12);
    for (i, (before, after)) in cube.faces.iter().zip(&warped.faces).enumerate() {
        assert_eq!(before.corners, after.corners);
        assert_eq!(warped.triangulate_face(FaceId(i as u32)).unwrap().len(), 2);
    }
    assert_eq!(warped.positions[7], [1.0, 1.0 + lift, 1.0]);
    let refined = refine(&warped, SubdivisionScheme::CatmullClark);
    assert_eq!(
        (
            refined.positions.len(),
            refined.edges().len(),
            refined.faces.len()
        ),
        (26, 48, 24)
    );
    assert!(refined.faces.iter().all(|face| face.corners.len() == 4));
    for (i, parent) in warped.faces.iter().enumerate() {
        let face_point = 8 + 12 + i as u32;
        for (j, child) in refined.faces[4 * i..4 * i + 4].iter().enumerate() {
            let edge_point = |local: usize| 8 + warped.half_edges()[4 * i + local].edge.0;
            let expected = [
                parent.corners[j].vertex.0,
                edge_point(j),
                face_point,
                edge_point((j + 3) % 4),
            ];
            assert_eq!(
                child.corners.iter().map(|c| c.vertex.0).collect::<Vec<_>>(),
                expected
            );
        }
    }
    // At a valence-three cube corner the source vertex carries weight 5/12
    // in the first refinement and 3/8 in the exact limit.
    let first = 5.0 / 9.0;
    near(
        refined.positions[7],
        [first, first + 5.0 * lift / 12.0, first],
        1e-14,
    );
    let mut limit = mul_scalar(refined.positions[7], 9.0);
    let mut fan = 0;
    for face in &refined.faces {
        if let Some(j) = face.corners.iter().position(|c| c.vertex.0 == 7) {
            let point = |j: usize| refined.positions[face.corners[j % 4].vertex.0 as usize];
            limit = add(limit, add(mul_scalar(point(j + 1), 4.0), point(j + 2)));
            fan += 1;
        }
    }
    assert_eq!(fan, 3);
    near(
        mul_scalar(limit, 1.0 / 24.0),
        [0.5, 0.5 + 3.0 * lift / 8.0, 0.5],
        1e-14,
    );
}

#[test]
fn lattice_checks_shape_symmetry_identity_and_vertex_and_socket_jacobians() {
    let mut cube = make_box([2.0; 3]).unwrap();
    cube.set_corner_normal(FaceId(0), 0, [-1.0, 0.2, 0.0])
        .unwrap();
    let identity =
        lattice_deform(&cube, [2; 3], &[[0.0; 3]; 8], true, &mut ledger(), None).unwrap();
    assert_eq!(identity, cube);
    let mut symmetrical = [[0.0; 3]; 12];
    for (i, offset) in symmetrical.iter_mut().enumerate() {
        *offset = [
            (i % 3) as f64 * 0.2 - 0.2,
            if i >= 6 { 0.4 } else { 0.0 },
            0.0,
        ];
    }
    let warped = lattice_deform(&cube, [3, 2, 2], &symmetrical, true, &mut ledger(), None).unwrap();
    for i in [0, 2, 4, 6] {
        let [x, y, z] = warped.positions[i];
        assert_eq!([-x, y, z], warped.positions[i + 1]);
    }
    for index in [1, 3] {
        let mut bad = symmetrical;
        bad[index][0] += 0.05;
        let error = lattice_deform(&cube, [3, 2, 2], &bad, true, &mut ledger(), None).unwrap_err();
        assert!(error.message.contains("mirror_x"));
    }
    for (dims, offsets, message) in [
        ([7, 2, 2], &symmetrical[..], "dimensions"),
        ([3, 2, 2], &symmetrical[..11], "12 offsets"),
    ] {
        assert!(
            lattice_deform(&cube, dims, offsets, false, &mut ledger(), None)
                .unwrap_err()
                .message
                .contains(message)
        );
    }
    let mut flattened = cube.clone();
    for point in &mut flattened.positions {
        point[1] = 0.0;
    }
    assert!(
        lattice_deform(
            &flattened,
            [2; 3],
            &[[0.0; 3]; 8],
            false,
            &mut ledger(),
            None
        )
        .unwrap_err()
        .message
        .contains("positive finite spans")
    );
    for dx in [-2.0, -3.0] {
        let offsets =
            std::array::from_fn::<_, 8, _>(|i| [if i % 2 == 0 { 0.0 } else { dx }, 0.0, 0.0]);
        assert!(
            lattice_deform(&cube, [2; 3], &offsets, false, &mut ledger(), None)
                .unwrap_err()
                .message
                .contains("Jacobian")
        );
    }
    let socket = Socket {
        name: "mount".into(),
        origin: [0.25, 0.4, 0.5],
        up: [0.0, 0.0, 1.0],
        forward: [1.0, 0.0, 0.0],
    };
    let mapped = lattice_deform_sockets(
        std::slice::from_ref(&socket),
        cube.aabb().unwrap(),
        [3, 2, 2],
        &symmetrical,
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap();
    near(mapped[0].origin, [0.30, 0.7, 0.5], 1e-14);
    near(mapped[0].up, normalize([0.0, 0.2, 1.0]).unwrap(), 1e-14);
    near(mapped[0].forward, socket.forward, 1e-14);
    let n = cube.corner_normal(FaceId(0), 0).unwrap().map(f64::from);
    near(
        warped.corner_normal(FaceId(0), 0).unwrap().map(f64::from),
        normalize([n[0] / 1.2, n[1], -0.2 * n[1]]).unwrap(),
        1e-7,
    );
    let bowed = std::array::from_fn::<_, 12, _>(|i| [if i % 3 == 1 { 0.5 } else { 0.0 }, 0.0, 0.0]);
    lattice_deform(&cube, [3, 2, 2], &bowed, false, &mut ledger(), None).unwrap();
    let outside = Socket {
        origin: [4.0, 0.0, 0.0],
        ..socket
    };
    let error = lattice_deform_sockets(
        &[outside],
        cube.aabb().unwrap(),
        [3, 2, 2],
        &bowed,
        false,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap_err();
    assert!(error.message.contains("Jacobian"));
    assert_eq!(error.node.as_deref(), Some("mount"));
}

#[test]
fn six_point_axes_use_tensor_product_bernstein_weights_at_an_interior_socket() {
    let cube = make_box([2.0; 3]).unwrap();
    let mut offsets = [[0.0; 3]; 216];
    offsets[2 + 6 * (4 + 6)] = [0.7, 0.0, 0.0];
    let socket = Socket {
        name: "interior".into(),
        origin: [-0.5, 0.5, 0.0],
        up: [0.0, 1.0, 0.0],
        forward: [0.0, 0.0, 1.0],
    };
    let mapped = lattice_deform_sockets(
        &[socket],
        cube.aabb().unwrap(),
        [6; 3],
        &offsets,
        false,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap();
    let xyz = 10.0
        * 0.25_f64.powi(2)
        * 0.75_f64.powi(3)
        * 5.0
        * 0.75_f64.powi(4)
        * 0.25
        * 5.0
        * 0.5_f64.powi(5);
    near(mapped[0].origin, [-0.5 + 0.7 * xyz, 0.5, 0.0], 1e-14);
    let derivative_y = 0.7 * xyz * (4.0 / 0.75 - 1.0 / 0.25) / 2.0;
    near(
        mapped[0].up,
        normalize([derivative_y, 1.0, 0.0]).unwrap(),
        1e-14,
    );
}

fn transfer(
    source: &PolyMesh,
    mode: &NormalTransferMode,
    proxy: Option<&PolyMesh>,
    blend: f64,
    select: Option<&FaceSelector>,
) -> Result<PolyMesh, baozi_model::ModelError> {
    transfer_normals(
        source,
        mode,
        proxy,
        blend,
        select,
        &mut ledger(),
        CsgControl::default(),
    )
}

#[test]
fn ellipsoid_transfer_matches_gradient_and_blends_with_only_selected_face_normals() {
    let source = make_box([1.6, 2.3, 1.2]).unwrap();
    let center = [0.06, -0.07, 0.08];
    let radii: Vec3D = [0.8, 1.15, 0.61];
    let mode = NormalTransferMode::Sphere {
        center,
        radii: Some(radii),
    };
    assert_eq!(transfer(&source, &mode, None, 0.0, None).unwrap(), source);
    for blend in [0.5, 1.0] {
        let overlaid = transfer(&source, &mode, None, blend, Some(&FaceSelector::Top)).unwrap();
        let selected = FaceSelector::Top.select(&source).unwrap();
        assert_eq!(overlaid.faces, source.faces);
        assert_eq!(overlaid.positions, source.positions);
        for (index, face) in source.faces.iter().enumerate() {
            let id = FaceId(index as u32);
            let original = source.face_normal(id).unwrap();
            for (local, corner) in face.corners.iter().enumerate() {
                let actual = overlaid.corner_normal(id, local);
                if selected.contains(&id) {
                    let p = source.positions[corner.vertex.0 as usize];
                    let g = normalize(std::array::from_fn(|i| {
                        (p[i] - center[i]) / radii[i].powi(2)
                    }))
                    .unwrap();
                    let expected =
                        normalize(add(mul_scalar(original, 1.0 - blend), mul_scalar(g, blend)))
                            .unwrap();
                    near(actual.unwrap().map(f64::from), expected, 1e-5);
                } else {
                    assert_eq!(actual, None);
                }
            }
        }
    }
    for (mode, message) in [
        (
            NormalTransferMode::Sphere {
                center,
                radii: Some([1.0, 0.0, 1.0]),
            },
            "radii",
        ),
        (
            NormalTransferMode::Sphere {
                center: source.positions[0],
                radii: None,
            },
            "coincides",
        ),
    ] {
        let error = transfer(&source, &mode, None, 1.0, None).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains(message));
    }
    let mut opposite = source.clone();
    for (local, corner) in source.faces[0].corners.iter().enumerate() {
        let inward = normalize(source.positions[corner.vertex.0 as usize])
            .unwrap()
            .map(|x| -x as f32);
        opposite
            .set_corner_normal(FaceId(0), local, inward)
            .unwrap();
    }
    assert!(
        transfer(
            &opposite,
            &NormalTransferMode::Sphere {
                center: [0.0; 3],
                radii: None
            },
            None,
            0.5,
            None
        )
        .is_err()
    );
}

#[test]
fn nearest_surface_interpolates_proxy_normals_and_breaks_exact_ties_by_face_id() {
    // A thin handle around the mid-plane between the two walls of a box proxy.
    // The low-Y vertices lie exactly at y=0, where face -Y has the lower ID.
    let mut handle = make_box([8.0, 0.5, 0.6]).unwrap();
    handle
        .transform(&baozi_model::math::translate([0.0, 0.25, 0.0]))
        .unwrap();
    let mut proxy = make_box([12.0, 2.0, 8.0]).unwrap();
    let lower = FaceId(2);
    let upper = FaceId(3);
    assert_eq!(proxy.face_normal(lower).unwrap(), [0.0, -1.0, 0.0]);
    assert_eq!(proxy.face_normal(upper).unwrap(), [0.0, 1.0, 0.0]);
    // The two endpoint normals produce a linear field in x on the lower wall.
    for local in 0..4 {
        let x = proxy.positions[proxy.faces[2].corners[local].vertex.0 as usize][0];
        proxy
            .set_corner_normal(lower, local, [(x / 6.0 * 0.6) as f32, -0.8, 0.0])
            .unwrap();
    }
    let mode = NormalTransferMode::FromSurface {
        proxy: "shading_proxy".into(),
    };
    let projected = transfer(&handle, &mode, Some(&proxy), 1.0, None).unwrap();
    for (i, face) in projected.faces.iter().enumerate() {
        for (j, corner) in face.corners.iter().enumerate() {
            let [x, y, _] = handle.positions[corner.vertex.0 as usize];
            let expected = if y == 0.0 {
                normalize([x * 0.1, -0.8, 0.0]).unwrap()
            } else {
                [0.0, 1.0, 0.0]
            };
            near(
                projected
                    .corner_normal(FaceId(i as u32), j)
                    .unwrap()
                    .map(f64::from),
                expected,
                1e-6,
            );
        }
    }
}

#[test]
fn affine_reflection_preserves_the_corner_identity_and_transforms_its_normal_once() {
    use baozi_model::math::scale;

    let mut source = make_box([2.0; 3]).unwrap();
    let id = FaceId(0);
    let vertex = source.faces[0].corners[0].vertex;
    source.set_corner_normal(id, 0, [-1.0, 0.25, 0.55]).unwrap();
    let normal = source.corner_normal(id, 0).unwrap().map(f64::from);
    let mut edited = source.clone();
    edited.faces[0].corners.swap(0, 1);
    assert_eq!(edited.corner_normal(id, 0), None);
    assert!(
        edited
            .rebuild_adjacency()
            .unwrap_err()
            .message
            .contains("corner-normal")
    );
    edited.clear_corner_normals(id);
    edited.rebuild_adjacency().unwrap();
    let before = source.clone();
    assert!(source.transform(&scale([1.0, 0.0, 1.0])).is_err());
    assert_eq!(source, before);
    source.transform(&scale([-2.0, 0.5, 3.0])).unwrap();
    assert_eq!(source.faces[0].corners[3].vertex, vertex);
    assert_eq!(source.corner_normal(id, 0), None);
    let expected = normalize([-0.5 * normal[0], 2.0 * normal[1], normal[2] / 3.0]).unwrap();
    near(
        source.corner_normal(id, 3).unwrap().map(f64::from),
        expected,
        1e-7,
    );
    assert!(dot(source.face_normal(id).unwrap(), expected) > 0.0);
    source.validate_surface_mesh(&mut ledger(), None).unwrap();
}

#[test]
fn asymmetric_face_varying_stencils_keep_the_hard_seam_in_both_schemes() {
    let mut cube = make_box([1.5, 2.0, 2.5]).unwrap();
    let id = FaceId(0);
    let authored = [
        [-1.0, 0.30, -0.14],
        [-1.0, 0.1, 0.38],
        [-1.0, -0.45, 0.17],
        [-1.0, 0.12, -0.2],
    ]
    .map(|normal| normalize(normal).unwrap());
    let between = [
        cube.faces[0].corners[0].vertex,
        cube.faces[0].corners[1].vertex,
    ];
    let edge = cube
        .edges()
        .iter()
        .position(|edge| between.iter().all(|v| edge.vertices.contains(v)))
        .unwrap();
    let twin = cube
        .edge_half_edges(baozi_model::mesh::EdgeId(edge as u32))
        .unwrap()[1];
    let neighbor = cube.half_edges()[twin.0 as usize].face;
    let neighbor_normal = cube.face_normal(neighbor).unwrap();
    cube.mark_edge_categories(between[0], between[1], baozi_model::mesh::EdgeMarks::HARD);
    for (corner, n) in authored.into_iter().enumerate() {
        cube.set_corner_normal(id, corner, n.map(|v| v as f32))
            .unwrap();
        cube.set_corner_normal(neighbor, corner, neighbor_normal.map(|v| v as f32))
            .unwrap();
    }
    let average = |points: &[Vec3D]| normalize(points.iter().copied().fold([0.0; 3], add)).unwrap();
    let refined = refine(&cube, SubdivisionScheme::CatmullClark);
    let overrides = [
        authored[0],
        average(&authored[..2]),
        average(&authored),
        average(&[authored[0], authored[3]]),
    ];
    for (corner, expected) in overrides.into_iter().enumerate() {
        near(
            refined
                .corner_normal(FaceId(0), corner)
                .unwrap()
                .map(f64::from),
            expected,
            1e-7,
        );
    }
    let edge_vertex = refined.faces[0].corners[1].vertex;
    assert!(
        refined
            .faces
            .iter()
            .enumerate()
            .any(|(i, face)| face
                .corners
                .iter()
                .enumerate()
                .any(|(j, c)| c.vertex == edge_vertex
                    && refined
                        .corner_normal(FaceId(i as u32), j)
                        .is_some_and(|n| dot(n.map(f64::from), neighbor_normal) > 0.9999)))
    );
    for (tri, local) in cube.triangulate_face(id).unwrap().into_iter().enumerate() {
        let refined = refine(&cube, SubdivisionScheme::Loop);
        let [a, b, c] = local.map(|j| authored[j]);
        for (j, expected) in [a, average(&[a, b]), average(&[a, c])]
            .into_iter()
            .enumerate()
        {
            near(
                refined
                    .corner_normal(FaceId((4 * tri) as u32), j)
                    .unwrap()
                    .map(f64::from),
                expected,
                1e-7,
            );
        }
    }
}

#[cfg(feature = "csg")]
#[test]
fn difference_recovers_split_source_normals_and_inverts_cavity_normals() {
    use baozi_model::csg::{BooleanOp, CsgEngineKind, ManifoldSolid};
    use baozi_model::math::{IDENTITY, cross};

    let mut body = make_box([2.0; 3]).unwrap();
    let front = FaceId(5);
    assert_eq!(body.face_normal(front).unwrap(), [0.0, 0.0, 1.0]);
    let front_normal = |[x, y, _]: Vec3D| normalize([0.22 * x, 0.16 * y, 1.0]).unwrap();
    for corner in 0..4 {
        let p = body.positions[body.faces[5].corners[corner].vertex.0 as usize];
        body.set_corner_normal(front, corner, front_normal(p).map(|n| n as f32))
            .unwrap();
    }
    let cutter = transfer(
        &make_box([0.70, 0.54, 2.60]).unwrap(),
        &NormalTransferMode::Sphere {
            center: [0.0; 3],
            radii: None,
        },
        None,
        1.0,
        None,
    )
    .unwrap();
    let mut ledger = ledger();
    let control = CsgControl::default();
    let solid = |mesh: &PolyMesh, ledger: &mut ModelLedger| {
        ManifoldSolid::from_mesh(mesh, &IDENTITY, None, ledger, control).unwrap()
    };
    let body = solid(&body, &mut ledger);
    let cutter = solid(&cutter, &mut ledger);
    let difference = body
        .boolean(
            &cutter,
            BooleanOp::Difference,
            CsgEngineKind::Robust,
            &mut ledger,
            control,
        )
        .unwrap();
    let cavity = |p: Vec3D| p[0].abs() <= 0.3500001 && p[1].abs() <= 0.2700001;
    let normal_at = |p: Vec3D, geometric: Vec3D| {
        if geometric[2] > 0.99 {
            Some(front_normal(p))
        } else if cavity(p) && geometric[2].abs() < 1e-10 {
            Some(mul_scalar(normalize(p).unwrap(), -1.0))
        } else {
            None
        }
    };

    let surface = difference.reconstruct_surface(45.0).unwrap();
    let mut split = 0;
    let mut inward = 0;
    for triangle in &surface.triangles {
        let [a, b, c] = triangle.vertices.map(|v| surface.positions[v as usize]);
        let geometric = normalize(cross(sub(b, a), sub(c, a))).unwrap();
        for (p, actual) in [a, b, c].into_iter().zip(triangle.normals) {
            assert!(dot(geometric, actual.map(f64::from)) > 0.0);
            if let Some(expected) = normal_at(p, geometric) {
                near(actual.map(f64::from), expected, 1e-6);
                split += usize::from(cavity(p) && geometric[2] > 0.99);
                inward += usize::from(cavity(p) && geometric[2].abs() < 1e-10);
            }
        }
    }
    assert!(
        split >= 4 && inward >= 8,
        "missing split samples or cavity walls: {split}, {inward}"
    );

    let mesh = difference
        .to_poly_mesh(&IDENTITY, &mut ledger, control)
        .unwrap();
    let mut split = 0;
    let mut inward = 0;
    for (i, face) in mesh.faces.iter().enumerate() {
        let id = FaceId(i as u32);
        let geometric = mesh.face_normal(id).unwrap();
        for (j, corner) in face.corners.iter().enumerate() {
            let p = mesh.positions[corner.vertex.0 as usize];
            let actual = mesh.corner_normal(id, j);
            if let Some(expected) = normal_at(p, geometric) {
                near(actual.unwrap().map(f64::from), expected, 1e-6);
                split += usize::from(cavity(p) && geometric[2] > 0.99);
                inward += usize::from(cavity(p) && geometric[2].abs() < 1e-10);
            } else {
                assert_eq!(actual, None);
            }
        }
    }
    assert!(
        split >= 4 && inward >= 8,
        "missing recovered samples: {split}, {inward}"
    );
}
