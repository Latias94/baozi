use std::collections::BTreeSet;

use baozi_model::material::{FaceMeta, TagInterner};
use baozi_model::math::{det3, scale};
use baozi_model::mesh::{Corner, Face, FaceId, PolyMesh, VertId};
use baozi_model::primitives::*;
use baozi_model::profile::Profile2D;
use baozi_model::selector::{AdjacentFaceMatch, EdgeSelector, FaceSelector, SelectorAssertion};
use baozi_model::socket::{Socket, SocketFrame, align_child_to_target};
use baozi_model::{ModelBudget, ModelErrorKind};

fn holed_profile() -> Profile2D {
    Profile2D::from_loops(
        vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
        vec![vec![[-1.0, -1.0], [-1.0, 1.0], [1.0, 1.0], [1.0, -1.0]]],
    )
    .unwrap()
}

#[test]
fn profile_hole_triangulation_covers_area_and_all_directed_boundaries() {
    let profile = holed_profile();
    let tri = profile.triangulate().unwrap();
    let mut directed = BTreeSet::new();
    let mut area = 0.0;
    for t in tri.triangles {
        let [a, b, c] = t.map(|i| tri.positions[i]);
        let signed = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(signed > 0.0);
        area += 0.5 * signed;
        for i in 0..3 {
            directed.insert((t[i], t[(i + 1) % 3]));
        }
    }
    assert!((area - 12.0).abs() < 1e-12);
    for start in [0, 4] {
        for i in 0..4 {
            assert!(directed.contains(&(start + i, start + (i + 1) % 4)));
        }
    }
}

#[test]
fn three_aligned_holes_pair_interior_bridge_edges() {
    let profile = Profile2D::from_loops(
        vec![[0., 0.], [30., 0.], [30., 30.], [0., 30.], [1., 13.]],
        vec![
            vec![[3., 15.], [7., 19.], [7., 16.], [3., 13.]],
            vec![[11., 13.], [11., 15.], [12., 13.], [12., 12.]],
            vec![[22., 12.], [22., 13.], [26., 11.], [24., 8.]],
        ],
    )
    .unwrap();
    // Earcut keeps the contour edges but leaves a bridge along y = 13 unpaired.
    let mesh = extrude_profile(&profile, 2., None, None).unwrap();
    let summary = mesh.validate_closed_manifold().unwrap();
    assert!((summary.signed_volume - 1729.).abs() < 1e-10);
}

#[test]
fn invalid_profiles_and_overlapping_corner_setbacks_are_rejected() {
    let crossed = Profile2D::from_loops(vec![[0., 0.], [2., 2.], [0., 2.], [2., 0.]], vec![]);
    assert_eq!(crossed.unwrap_err().kind, ModelErrorKind::InvalidProfile);
    let outside = Profile2D::from_loops(
        holed_profile().outer,
        vec![vec![[1., 1.], [1., 3.], [3., 3.], [3., 1.]]],
    );
    assert_eq!(outside.unwrap_err().kind, ModelErrorKind::InvalidProfile);
    let mut rectangle = Profile2D::rect(2., 2.).unwrap();
    assert_eq!(
        rectangle.fillet_corner(0, 2., 8).unwrap_err().kind,
        ModelErrorKind::InvalidBevel
    );
    rectangle.chamfer_corner(0, 1.2).unwrap();
    assert_eq!(
        rectangle.fillet_corner(2, 0.9, 8).unwrap_err().kind,
        ModelErrorKind::InvalidBevel
    );
    rectangle.validate(&ModelBudget::default()).unwrap();
    Profile2D::rounded_rect(4., 2., 0.5, 8)
        .unwrap()
        .triangulate()
        .unwrap();
}

#[test]
fn chamfered_box_has_exact_topology_and_volume() {
    let [x, y, z] = [4., 3., 2.];
    let c: f64 = 0.2;
    let mesh = make_chamfered_box([x, y, z], c).unwrap();
    let summary = mesh.validate_closed_manifold().unwrap();
    assert_eq!(mesh.faces.len(), 26);
    assert_eq!(
        mesh.faces.iter().filter(|f| f.corners.len() == 3).count(),
        8
    );
    assert_eq!(
        mesh.faces.iter().filter(|f| f.corners.len() == 4).count(),
        18
    );
    let volume = x * y * z - 2.0 * c * c * (x + y + z) + (16.0 / 3.0) * c.powi(3);
    assert!(
        (summary.signed_volume - volume).abs() < 1e-10,
        "{} != {volume}",
        summary.signed_volume
    );
    assert_eq!(
        make_chamfered_box([x, y, z], 1.).unwrap_err().kind,
        ModelErrorKind::InvalidBevel
    );
}

#[test]
fn primitives_are_closed_and_outward() {
    let meshes = [
        make_box([1., 2., 3.]),
        make_cylinder(1., 1., 2., 16),
        make_cylinder(1., 0., 2., 16),
        make_cylinder(0., 1., 2., 16),
        make_sphere(1., 16, 8),
        make_capsule(0.5, 2., 16, 6),
        make_torus(2., 0.5, 20, 12),
        extrude_profile(&holed_profile(), 2., None, None),
        extrude_profile(&Profile2D::rect(3., 4.).unwrap(), 2., Some(0.2), Some(0.3)),
        revolve_profile(&[[0., -1.], [1., -1.], [1., 1.], [0., 1.]], 16),
    ];
    for (i, mesh) in meshes.into_iter().enumerate() {
        mesh.unwrap_or_else(|e| panic!("primitive {i}: {e}"))
            .validate_closed_manifold()
            .unwrap_or_else(|e| panic!("primitive {i}: {e}"));
    }
}

fn face(indices: [u32; 3]) -> Face {
    Face {
        corners: indices
            .map(|i| Corner {
                vertex: VertId(i),
                uv0: [0.; 2],
            })
            .to_vec(),
        meta: FaceMeta::default(),
    }
}

#[test]
fn manifold_validation_rejects_pinches_and_inversion() {
    let positions = vec![
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [-1., 0., 0.],
        [0., -1., 0.],
        [0., 0., -1.],
    ];
    let faces = [
        [0, 2, 1],
        [0, 1, 3],
        [0, 3, 2],
        [1, 2, 3],
        [0, 4, 5],
        [0, 6, 4],
        [0, 5, 6],
        [4, 6, 5],
    ]
    .map(face)
    .to_vec();
    let pinch = PolyMesh::new(positions, faces, TagInterner::default()).unwrap();
    assert_eq!(
        pinch.validate_closed_manifold().unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
    let mut inverted = make_box([2.; 3]).unwrap();
    for face in &mut inverted.faces {
        face.corners.reverse();
    }
    inverted.rebuild_adjacency().unwrap();
    assert!(inverted.signed_volume() < 0.);
    assert_eq!(
        inverted.validate_closed_manifold().unwrap_err().kind,
        ModelErrorKind::NonManifoldInput
    );
    let mut reflected = make_box([2.; 3]).unwrap();
    reflected.transform(&scale([-1., 2., 0.5])).unwrap();
    reflected.validate_closed_manifold().unwrap();
}

#[test]
fn selectors_operate_on_logical_boundaries_without_diagonals() {
    let mesh = make_box([2.; 3]).unwrap();
    let face = FaceSelector::Facing {
        dir: [0., 1., 0.],
        angle_tol_deg: 0.1,
    }
    .select(&mesh)
    .unwrap();
    SelectorAssertion::expect_count(1)
        .check(face.len())
        .unwrap();
    assert_eq!(mesh.triangulate_face(FaceId(face[0].0)).unwrap().len(), 2);
    assert_eq!(EdgeSelector::All.select(&mesh).unwrap().len(), 12);
    assert_eq!(EdgeSelector::Convex.select(&mesh).unwrap().len(), 12);
    assert!(EdgeSelector::Concave.select(&mesh).unwrap().is_empty());
    for (match_mode, count) in [(AdjacentFaceMatch::Any, 4), (AdjacentFaceMatch::Both, 0)] {
        let edges = EdgeSelector::FaceTag {
            tag: "cap_top".into(),
            match_mode,
        }
        .select(&mesh)
        .unwrap();
        SelectorAssertion::expect_count(count)
            .check(edges.len())
            .unwrap();
    }
    assert_eq!(
        SelectorAssertion::expect_non_empty()
            .check(0)
            .unwrap_err()
            .kind,
        ModelErrorKind::SelectorMismatch
    );
    assert_eq!(
        SelectorAssertion::expect_count(2)
            .check(12)
            .unwrap_err()
            .kind,
        ModelErrorKind::SelectorMismatch
    );
}

#[test]
fn sockets_reject_invalid_axes_and_maintain_chirality() {
    for up in [[0.; 3], [0., 0., 2.]] {
        assert_eq!(
            SocketFrame::new([0.; 3], up, [0., 0., 1.])
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidSocket
        );
    }
    let socket = Socket {
        name: "mount".into(),
        origin: [1., 2., 3.],
        up: [0., 1., 0.],
        forward: [0., 0., 1.],
    };
    let reflected = socket.transform(&scale([-2., 1., 1.])).unwrap();
    assert_eq!(reflected.origin, [-2., 2., 3.]);
    assert!((det3(&reflected.frame().unwrap().matrix()) - 1.).abs() < 1e-12);
    let aligned = align_child_to_target(&socket.frame().unwrap(), &reflected.frame().unwrap());
    assert_eq!(socket.transform(&aligned).unwrap(), reflected);
}
