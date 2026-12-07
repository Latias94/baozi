use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_4, SQRT_2, TAU};

use baozi_model::ModelErrorKind;
use baozi_model::math::{add, cross, dot, length, sub, translate};
use baozi_model::mesh::{FaceId, PolyMesh, VertId};
use baozi_model::ops::{Axis, DeformKind, make_deform};
use baozi_model::primitives::{extrude_profile, make_box, make_cylinder};
use baozi_model::profile::Profile2D;
use baozi_model::selector::EdgeSelector;

use super::support::{
    append_faces, assert_euler, bevel, close, face, face_points, ledger, point, polygon_mesh, rim,
    select_edges, tag, tagged_faces, triangles, validate,
};

#[test]
fn single_pyramid_chamfer_trims_the_entire_convex_vertex_fan() {
    let mut pyramid = polygon_mesh(
        vec![
            [0.0; 3],
            [4.0, 0.0, 4.0],
            [0.0, 4.0, 4.0],
            [-4.0, 0.0, 4.0],
            [0.0, -4.0, 4.0],
        ],
        vec![
            face([1, 2, 3, 4]),
            face([0, 2, 1]),
            face([0, 3, 2]),
            face([0, 4, 3]),
            face([0, 1, 4]),
        ],
    );
    let selected = select_edges(&mut pyramid, |ends| ends == [[0.0; 3], [4.0, 0.0, 4.0]]);
    let out = bevel(&pyramid, &selected, (3.0_f64 / 2.0).sqrt(), 1, 1).unwrap();
    close(validate(&out).signed_volume, 235.0 / 6.0, 1e-10);
    assert!(out.positions.iter().all(|&[x, _, z]| x - z <= -1.0 + 1e-10));
    assert!(out.positions.contains(&[-0.5, 0.0, 0.5]));
}

#[test]
fn asymmetric_pyramid_corner_respects_all_three_chamfer_planes() {
    let mut pyramid = polygon_mesh(
        vec![
            [0.0; 3],
            [4.0, 0.0, 4.0],
            [0.0, 4.0, 4.0],
            [-2.0, 0.0, 4.0],
            [0.0, -4.0, 4.0],
        ],
        vec![
            face([1, 2, 3, 4]),
            face([0, 2, 1]),
            face([0, 3, 2]),
            face([0, 4, 3]),
            face([0, 1, 4]),
        ],
    );
    let selected = select_edges(&mut pyramid, |[a, b]| a == [0.0; 3] && b[1] >= 0.0);
    let normals = [1, 2, 3, 4].map(|id| pyramid.face_normal(FaceId(id)).unwrap());
    for width in [0.1, 0.25, 1.0] {
        let out = bevel(&pyramid, &selected, width, 1, 3)
            .unwrap_or_else(|err| panic!("width {width}: {err}"));
        assert_euler(&out, 2);
        let caps: Vec<_> = tagged_faces(&out, "bevel_corner").collect();
        let [(id, cap)] = caps[..] else {
            panic!("expected one logical corner cap");
        };
        assert_eq!(cap.corners.len(), 4);
        assert_eq!(out.triangulate_face(id).unwrap().len(), 2);
        for (a, b) in [(3, 0), (0, 1), (1, 2)] {
            let sum = add(normals[a], normals[b]);
            let distance = -width * length(cross(normals[a], normals[b]));
            for &p in &out.positions {
                assert!(dot(sum, p) <= distance + 1e-10, "{width}: {p:?}");
            }
        }
    }
}

#[test]
fn two_unequal_tetrahedron_chamfers_trim_at_the_stricter_cut_plane() {
    let mut tetrahedron = polygon_mesh(
        vec![[0.0; 3], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0], [4.0, 0.0, -4.0]],
        vec![
            face([0, 1, 2]),
            face([0, 3, 1]),
            face([0, 2, 3]),
            face([1, 3, 2]),
        ],
    );
    let selected = select_edges(&mut tetrahedron, |[a, b]| a == [0.0; 3] && b[2] == 0.0);
    let out = bevel(&tetrahedron, &selected, 1.0, 1, 2).unwrap();
    // Keeping the shorter S2 intercept would leave another (1 - 1/√2)^2 / 6 ≈ 0.014298.
    close(
        validate(&out).signed_volume,
        9.0 - 2.0 * SQRT_2 / 3.0,
        1e-10,
    );
    for &[x, y, z] in &out.positions {
        assert!(z - y <= -1.0 + 1e-10 && x - (SQRT_2 - 1.0) * z >= 1.0 - 1e-10);
    }
}

#[test]
fn a_short_positive_selected_rail_keeps_all_44_box_triangles() {
    let width = 0.49999;
    let source = make_box([1.0; 3]).unwrap();
    let out = bevel(&source, &EdgeSelector::All, width, 1, 12).unwrap();
    validate(&out);
    assert_eq!(triangles(&out), 44);

    let (_, strip) = tagged_faces(&out, "bevel")
        .find(|(_, face)| {
            face_points(&out, face).all(|[_, y, z]| (y + z + 1.0 - width).abs() < 1e-12)
        })
        .unwrap();
    for (support, transverse) in [(1, 2), (2, 1)] {
        let rail: Vec<_> = face_points(&out, strip)
            .filter(|p| p[support] == -0.5)
            .collect();
        let [a, b] = rail[..] else {
            panic!("expected two endpoints on each support plane");
        };
        close(length(sub(b, a)), 1.0 - 2.0 * width, 1e-12);
        for point in rail {
            close(point[transverse] + 0.5, width, 1e-12);
        }
    }
}

#[test]
fn translated_bevel_checks_the_materialized_setback() {
    let source = make_box([8.0; 3]).unwrap();
    let mut far = source.clone();
    far.transform(&translate([(1_u64 << 50) as f64 + 16.0; 3]))
        .unwrap();
    validate(&far);
    validate(&bevel(&source, &EdgeSelector::All, 0.3, 1, 12).unwrap());
    validate(&bevel(&far, &EdgeSelector::All, 0.25, 1, 12).unwrap());
    assert_eq!(
        bevel(&far, &EdgeSelector::All, 0.3, 1, 12)
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );

    let mut long = make_box([(1_u64 << 42) as f64; 3]).unwrap();
    long.transform(&translate([((1_u64 << 50) + (1_u64 << 44)) as f64; 3]))
        .unwrap();
    validate(&long);
    assert_eq!(
        bevel(&long, &EdgeSelector::All, 0.3, 1, 12)
            .expect_err("0.3 rounds to 0.25 on the long translated box")
            .kind,
        ModelErrorKind::InvalidRecipe
    );
}

#[test]
fn needle_rim_offsets_intersect_at_positive_widths() {
    for height in [1e-6, 1e-5, 1e-4] {
        let profile =
            Profile2D::from_loops(vec![[0.0, 0.0], [100.0, 0.0], [100.0, height]], vec![]).unwrap();
        let source = extrude_profile(&profile, 2.0, None, None).unwrap();
        let width = height / 10.0;
        let out = bevel(&source, &rim("cap_top"), width, 2, 3)
            .unwrap_or_else(|err| panic!("profile height {height}: {err}"));
        assert_euler(&out, 2);
        assert!(out.signed_volume() < source.signed_volume());
        let expected = width * (100.0 + 100.0_f64.hypot(height)) / height;
        let tip = tagged_faces(&out, "cap_top")
            .flat_map(|(_, face)| face_points(&out, face))
            .min_by(|a, b| a[0].total_cmp(&b[0]))
            .unwrap();
        close(tip[0], expected, 1e-10);
        close(tip[2], width, 1e-13);
    }
}

#[test]
fn shallow_concave_fan_keeps_the_same_corner_across_fold_depths() {
    let corner = [-4.875, -4.875, 2.0];
    for depth in [4.8e-12, 5.0e-12] {
        let mut source = make_box([9.75, 9.75, 4.0]).unwrap();
        let top = source.faces.pop().unwrap();
        let center = source.positions.len();
        source.positions.push([0.0, 0.0, 2.0 - depth]);
        for (a, b) in top.corners.iter().zip(top.corners.iter().cycle().skip(1)) {
            source
                .faces
                .push(face([a.vertex.0 as usize, b.vertex.0 as usize, center]));
        }
        source.rebuild_adjacency().unwrap();
        let selected = select_edges(&mut source, |ends| ends == [corner, [4.875, -4.875, 2.0]]);
        let out = bevel(&source, &selected, 0.2, 1, 1)
            .unwrap_or_else(|err| panic!("fold depth {depth}: {err}"));
        assert_euler(&out, 2);
        assert!(out.positions.contains(&corner), "fold depth {depth}");
        assert!(
            tagged_faces(&out, "bevel_corner")
                .any(|(_, face)| face_points(&out, face).any(|p| p == corner)),
            "fold depth {depth}"
        );
    }
}

#[test]
fn an_odd_high_valence_corner_carries_a_nonplanar_pentagon_tessellation() {
    let mut source = make_cylinder(1.0, 0.0, 2.0, 5).unwrap();
    let apex = source.positions.iter_mut().find(|p| p[1] > 0.0).unwrap();
    apex[0] += 0.3;
    for segments in [1, 3] {
        let out = bevel(&source, &EdgeSelector::All, 0.05, segments, 10).unwrap();
        assert_euler(&out, 2);
        let (id, cap) = tagged_faces(&out, "bevel_corner")
            .find(|(_, face)| face.corners.len() == 5)
            .expect("expected the pentagonal apex cap");
        let triangles = out.triangulate_face(id).unwrap();
        assert_eq!(triangles.len(), 3);
        let [a, b, c] = triangles[0].map(|i| point(&out, cap.corners[i].vertex));
        let normal = cross(sub(b, a), sub(c, a));
        assert!(
            face_points(&out, cap).any(|p| dot(normal, sub(p, a)).abs() > 1e-7 * length(normal))
        );
        assert!(out.signed_volume() < source.signed_volume());
    }
}

#[test]
fn the_shallow_128_sided_cone_keeps_its_apex_after_beveling_a_perimeter() {
    const N: usize = 128;
    let mut positions = vec![[0.0; 3]];
    for z in [1e-8, 2.0] {
        positions.extend((0..N).map(|i| {
            let angle = TAU * i as f64 / N as f64;
            [angle.cos(), angle.sin(), z]
        }));
    }
    let mut faces = Vec::new();
    for i in 0..N {
        faces.push(face([0, 1 + (i + 1) % N, 1 + i]));
    }
    for i in 0..N {
        let a = 1 + i;
        let b = 1 + (i + 1) % N;
        faces.push(face([a, b, b + N, a + N]));
    }
    faces.push(face(N + 1..=2 * N));
    let mut source = polygon_mesh(positions, faces);
    let cap = source.tags.intern("cone_cap");
    for face in &mut source.faces[..N] {
        face.meta.tags.push(cap);
    }
    for i in 0..N {
        let a = source.face_normal(FaceId(i as u32)).unwrap();
        let b = source.face_normal(FaceId(((i + 1) % N) as u32)).unwrap();
        assert!(length(sub(a, b)) < 1e-9);
    }
    assert_euler(&source, 2);
    let out = bevel(&source, &rim("cone_cap"), 0.05, 1, N).unwrap();
    assert_euler(&out, 2);
    assert!(
        out.positions.contains(&[0.0; 3]),
        "bevel flattened the shallow cone"
    );
    assert!(tagged_faces(&out, "cone_cap").any(|(_, face)| {
        face_points(&out, face).any(|p| p == [0.0; 3])
            && face_points(&out, face).any(|p| p[2] > 5e-9)
    }));
}

#[test]
fn bevel_rejects_a_touched_twisted_face_and_copies_an_untouched_tessellation() {
    let mut cube = make_box([2.0; 3]).unwrap();
    cube.faces[0].corners[0].uv0 = [0.3125, -0.625];
    let mut source = make_deform(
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
    let warp = source.tags.intern("warped_face");
    source.faces[0].meta.tags.push(warp);
    assert_eq!(
        bevel(&source, &tag("warped_face"), 0.1, 2, 4)
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );

    let mut straight = make_box([2.0; 3]).unwrap();
    straight.transform(&translate([5.0, 0.0, 0.0])).unwrap();
    let straight_tag = source.tags.intern("straight_component");
    for face in &mut straight.faces {
        face.meta.tags.push(straight_tag);
    }
    let n = source.positions.len() as u32;
    let twisted_faces = source.faces.len();
    source.positions.extend(straight.positions);
    append_faces(&mut source.faces, straight.faces, n, false);
    source.rebuild_adjacency().unwrap();
    let out = bevel(&source, &tag("straight_component"), 0.1, 2, 12).unwrap();
    assert_euler(&out, 4);
    for index in 0..twisted_faces {
        let id = FaceId(index as u32);
        let (before, after) = (&source.faces[index], &out.faces[index]);
        assert_eq!(before.meta, after.meta);
        assert_eq!(
            source.triangulate_face(id).unwrap(),
            out.triangulate_face(id).unwrap()
        );
        assert!(face_points(&source, before).eq(face_points(&out, after)));
        assert!(
            before
                .corners
                .iter()
                .map(|c| c.uv0)
                .eq(after.corners.iter().map(|c| c.uv0))
        );
    }
}

#[test]
fn two_skew_fillet_rails_can_meet_via_a_transition_patch() {
    let mut tetrahedron = polygon_mesh(
        vec![
            [0.0; 3],
            [8.0, 0.0, 0.0],
            [0.0, 8.0, 0.0],
            [8.0, -8.0, -8.0],
        ],
        vec![
            face([0, 1, 2]),
            face([0, 3, 1]),
            face([0, 2, 3]),
            face([1, 3, 2]),
        ],
    );
    let selected = select_edges(&mut tetrahedron, |[a, b]| a == [0.0; 3] && b[2] == 0.0);
    for segments in [2, 3] {
        let out = bevel(&tetrahedron, &selected, 1.0, segments, 2).unwrap();
        assert_euler(&out, 2);
        assert!(out.signed_volume() < tetrahedron.signed_volume());
        assert_eq!(tagged_faces(&out, "bevel").count(), segments as usize * 2);

        let layers: Vec<[VertId; 2]> =
            (0..=segments)
                .map(|j| {
                    let t = f64::from(j) / f64::from(segments);
                    [
                        (0, FRAC_PI_4, FRAC_1_SQRT_2),
                        (1, 3.0 * FRAC_PI_4, -FRAC_1_SQRT_2),
                    ]
                    .map(|(axis, angle, terminal)| {
                        let radius = 1.0 / (angle / 2.0).tan();
                        let (sin, cos) = (t * angle).sin_cos();
                        let across = 1.0 - radius * sin;
                        let z = radius * (cos - 1.0);
                        // The endpoints on the common horizontal face meet at station 1.
                        // The far rails end on the tetrahedron face x + y - z = 8.
                        let start = 1.0 + t * (terminal - 1.0);
                        let end = 8.0 - across + z;
                        let [near, far] = [start, end].map(|along| {
                            let mut p = [across, across, z];
                            p[axis] = along;
                            vertex_at(&out, p)
                        });
                        assert_ne!(near, far);
                        assert!(
                            out.edges().iter().any(|edge| edge.vertices.contains(&near)
                                && edge.vertices.contains(&far))
                        );
                        near
                    })
                })
                .collect();
        for [a, b] in [layers[0], layers[segments as usize]] {
            assert_eq!(a, b);
        }
        for [a, b] in &layers[1..layers.len() - 1] {
            assert_ne!(a, b);
        }
        let patches: Vec<_> = tagged_faces(&out, "bevel_corner").collect();
        assert_eq!(patches.len(), segments as usize);
        for (j, rails) in layers.windows(2).enumerate() {
            let [a, b] = rails[0];
            let [next_a, next_b] = rails[1];
            let mut expected = vec![a, b, next_b, next_a];
            expected.dedup();
            assert!(
                patches.iter().any(|(_, face)| {
                    let mut vertices: Vec<_> = face.corners.iter().map(|c| c.vertex).collect();
                    let Some(start) = vertices.iter().position(|&v| v == a) else {
                        return false;
                    };
                    vertices.rotate_left(start);
                    if vertices == expected {
                        return true;
                    }
                    vertices[1..].reverse();
                    vertices == expected
                }),
                "missing transition face for layers {j} and {}",
                j + 1
            );
        }
    }
}

fn vertex_at(mesh: &PolyMesh, position: [f64; 3]) -> VertId {
    let (id, _) = mesh
        .positions
        .iter()
        .enumerate()
        .find(|&(_, &point)| length(sub(point, position)) < 1e-10)
        .unwrap_or_else(|| panic!("missing rail endpoint {position:?}"));
    VertId(id as u32)
}
