use std::f64::consts::SQRT_2;

use baozi_model::csg::CsgControl;
use baozi_model::material::UvScaleMode;
use baozi_model::math::{Vec3D, add, dot, length, mul_scalar, rotate_deg, sub, transform_point};
use baozi_model::mesh::{EdgeId, FaceId, PolyMesh, VertId};
use baozi_model::ops::subdivide::{CreaseRule, SubdivisionScheme, subdivide_with_control};
use baozi_model::ops::{ShellDirection, make_shell};
use baozi_model::primitives::{extrude_profile, make_box, make_chamfered_box};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{EdgeSelector, SelectorAssertion};

use super::support::{
    bevel, close, face, face_points, incident_faces, ledger, point, rim, tag, tagged_faces,
    validate,
};

fn near(a: Vec3D, b: Vec3D) -> bool {
    length(sub(a, b)) < 1e-9
}

fn matches_segment(ends: [Vec3D; 2], [a, b]: [Vec3D; 2]) -> bool {
    (near(ends[0], a) && near(ends[1], b)) || (near(ends[1], a) && near(ends[0], b))
}

fn construction_segment(mesh: &PolyMesh, expected: [Vec3D; 2]) -> bool {
    mesh.edges().iter().enumerate().any(|(i, edge)| {
        mesh.is_construction_edge(EdgeId(i as u32))
            && matches_segment(edge.vertices.map(|v| point(mesh, v)), expected)
    })
}

#[test]
fn protected_s2_seams_are_clipped_to_the_finite_retained_cap() {
    for center_z in [-1.0, 0.0] {
        let mut mesh = make_box([4.0, 3.0, 4.0]).unwrap();
        let center = [0.0, 1.5, center_z];
        let center_id = mesh.positions.len();
        let (id, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
        let cap = mesh.faces.remove(id.0 as usize);
        let ids: Vec<_> = cap.corners.iter().map(|c| c.vertex.0 as usize).collect();
        let protected = *ids
            .iter()
            .find(|&&v| mesh.positions[v] == [-2.0, 1.5, -2.0])
            .unwrap();
        mesh.positions.push(center);
        for i in 0..4 {
            let mut side = face([ids[i], ids[(i + 1) % 4], center_id]);
            side.meta = cap.meta.clone();
            let basis = side.meta.uv_basis.unwrap();
            for corner in &mut side.corners {
                corner.uv0 = basis.project(point(&mesh, corner.vertex));
            }
            mesh.faces.push(side);
        }
        mesh.rebuild_adjacency().unwrap();
        mesh.mark_construction_edge(VertId(protected as u32), VertId(center_id as u32));
        for segments in [1, 2, 4] {
            let out = bevel(&mesh, &rim("cap_top"), 0.2, segments, 4).unwrap();
            validate(&out);
            let hit = [-2.0 + 0.4 / (center_z + 2.0), 1.5, -1.8];
            assert!(construction_segment(&out, [hit, center]));
            if center_z == -1.0 {
                let infinite_line_hit = [-1.8, 1.5, -1.9];
                assert!(!out.positions.iter().any(|&p| near(p, infinite_line_hit)));
            }
        }
    }
}

#[test]
fn the_split_box_preserves_its_trimmed_construction_diagonal() {
    let size = [4.0, 3.0, 2.0];
    let mut mesh = make_box(size).unwrap();
    let quad = mesh.faces.remove(0);
    let [a, b] = [quad.corners[0].vertex, quad.corners[2].vertex];
    for indices in [[0, 2, 3], [0, 1, 2]] {
        let mut tri = quad.clone();
        tri.corners = indices.map(|i| quad.corners[i]).to_vec();
        mesh.faces.push(tri);
    }
    mesh.rebuild_adjacency().unwrap();
    mesh.mark_construction_edge(a, b);
    let [a, b] = [point(&mesh, a), point(&mesh, b)];
    let inset = [0.05, 0.95].map(|t| add(a, mul_scalar(sub(b, a), t)));
    for segments in [1, 2, 4] {
        let out = bevel(&mesh, &EdgeSelector::All, 0.1, segments, 12).unwrap();
        let summary = validate(&out);
        assert!(construction_segment(&out, inset), "k={segments}");
        if segments == 1 {
            assert_eq!(summary.face_count, 27);
            let count = (0..out.edges().len())
                .filter(|&i| out.is_construction_edge(EdgeId(i as u32)))
                .count();
            assert_eq!(count, 1);
            close(
                summary.signed_volume,
                make_chamfered_box(size, 0.1).unwrap().signed_volume(),
                1e-10,
            );
        }
    }
}

#[test]
fn full_coplanar_support_includes_a_center_face_without_selected_vertices() {
    let mut mesh = make_box([1.0; 3]).unwrap();
    let (id, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
    let cap = mesh.faces.remove(id.0 as usize);
    let outer: Vec<_> = cap.corners.iter().map(|c| c.vertex.0 as usize).collect();
    let first_inner = mesh.positions.len();
    for &vertex in &outer {
        let [x, y, z] = mesh.positions[vertex];
        mesh.positions.push([0.98 * x, y, 0.98 * z]);
    }
    let inner = [0, 1, 2, 3].map(|i| first_inner + i);
    let mut replacement = vec![face(inner)];
    for i in 0..4 {
        let j = (i + 1) % 4;
        replacement.push(face([outer[i], outer[j], inner[j]]));
        replacement.push(face([outer[i], inner[j], inner[i]]));
    }
    for face in &mut replacement {
        face.meta = cap.meta.clone();
        let basis = face.meta.uv_basis.unwrap();
        for corner in &mut face.corners {
            corner.uv0 = basis.project(point(&mesh, corner.vertex));
        }
    }
    mesh.faces.extend(replacement);
    mesh.rebuild_adjacency().unwrap();
    validate(&mesh);
    let out = bevel(&mesh, &rim("cap_top"), 0.1, 1, 4).unwrap();
    validate(&out);
    let area: f64 = tagged_faces(&out, "cap_top")
        .map(|(id, face)| {
            for [x, y, z] in face_points(&out, face) {
                close(y, 0.5, 1e-10);
                assert!(x.abs().max(z.abs()) <= 0.4 + 1e-10);
            }
            out.face_area(id).unwrap()
        })
        .sum();
    close(area, 0.64, 1e-10);
}

#[test]
fn a_protected_coplanar_face_keeps_its_corner_order_and_tessellation() {
    let mut mesh = make_box([4.0, 2.0, 4.0]).unwrap();
    let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
    let cap = mesh.faces.remove(top.0 as usize);
    let (bottom, _) = tagged_faces(&mesh, "cap_bottom").next().unwrap();
    let bottom = mesh.faces.remove(bottom.0 as usize);
    let outer: [usize; 4] = std::array::from_fn(|i| cap.corners[i].vertex.0 as usize);
    let start = mesh.positions.len();
    for id in outer {
        let [x, y, z] = mesh.positions[id];
        mesh.positions.push([0.5 * x, y, 0.5 * z]);
    }
    let inner = [0, 1, 2, 3].map(|i| start + i);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let mut boundary = face([outer[i], outer[j], inner[j], inner[i]]);
        boundary.meta = cap.meta.clone();
        for corner in &mut boundary.corners {
            corner.uv0 = boundary
                .meta
                .uv_basis
                .unwrap()
                .project(point(&mesh, corner.vertex));
        }
        mesh.faces.push(boundary);
    }
    mesh.faces.push(bottom);
    let center_id = FaceId(mesh.faces.len() as u32);
    let mut center = face(inner);
    center.meta.tags = vec![mesh.tags.intern("original_center")];
    for (corner, uv) in center
        .corners
        .iter_mut()
        .zip([[0., 0.], [2., 0.], [3., 2.], [0., 2.]])
    {
        corner.uv0 = uv;
    }
    mesh.faces.push(center.clone());
    mesh.rebuild_adjacency().unwrap();
    let mut explicit = mesh.triangulate_face(center_id).unwrap();
    explicit.reverse();
    mesh.set_face_tessellation(
        center_id,
        explicit
            .iter()
            .map(|triangle| triangle.map(|i| i as u32))
            .collect(),
    )
    .unwrap();

    let out = bevel(&mesh, &rim("cap_top"), 0.25, 3, 4).unwrap();
    let (bottom_id, _) = tagged_faces(&out, "cap_bottom").next().unwrap();
    let (id, retained) = tagged_faces(&out, "original_center").next().unwrap();
    assert!(bottom_id < id);
    assert_eq!(retained.meta, center.meta);
    assert!(face_points(&mesh, &center).eq(face_points(&out, retained)));
    assert!(
        center
            .corners
            .iter()
            .map(|c| c.uv0)
            .eq(retained.corners.iter().map(|c| c.uv0))
    );
    assert_eq!(out.triangulate_face(id).unwrap(), explicit);
}

fn corner_uv_at(mesh: &PolyMesh, target: Vec3D) -> Vec<[f64; 2]> {
    let mut samples = Vec::new();
    for (id, cap) in tagged_faces(mesh, "cap_top") {
        for triangle in mesh.triangulate_face(id).unwrap() {
            let corners = triangle.map(|i| cap.corners[i]);
            let [a, b, c] = corners.map(|corner| point(mesh, corner.vertex));
            let [ab, ac, ap] = [sub(b, a), sub(c, a), sub(target, a)];
            let d = dot(ab, ab) * dot(ac, ac) - dot(ab, ac).powi(2);
            let u = (dot(ac, ac) * dot(ap, ab) - dot(ab, ac) * dot(ap, ac)) / d;
            let v = (dot(ab, ab) * dot(ap, ac) - dot(ab, ac) * dot(ap, ab)) / d;
            let weights = [1.0 - u - v, u, v];
            if weights.iter().all(|&w| w >= -1e-9) {
                samples.push(std::array::from_fn(|j| {
                    corners
                        .iter()
                        .zip(weights)
                        .map(|(c, w)| f64::from(c.uv0[j]) * w)
                        .sum()
                }));
            }
        }
    }
    assert!(!samples.is_empty(), "cap has a hole at {target:?}");
    samples
}

#[test]
fn an_authored_nonaffine_uv_diagonal_and_uv_island_survive_the_rim_cut() {
    for seam in [0.0, 10.0] {
        let mut mesh = make_box([2.0; 3]).unwrap();
        let (id, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
        let mut original = mesh.faces.remove(id.0 as usize);
        for (corner, uv) in
            original
                .corners
                .iter_mut()
                .zip([[0., 0.125], [1., 0.125], [3., 2.125], [0., 2.125]])
        {
            corner.uv0 = uv;
        }
        let [a, b, _, d] = std::array::from_fn(|i| point(&mesh, original.corners[i].vertex));
        for (indices, offset) in [([0, 1, 2], 0.0), ([0, 2, 3], seam)] {
            let mut tri = original.clone();
            tri.corners = indices
                .map(|i| {
                    let mut c = original.corners[i];
                    c.uv0[0] += offset;
                    c
                })
                .to_vec();
            mesh.faces.push(tri);
        }
        mesh.rebuild_adjacency().unwrap();
        let out = bevel(&mesh, &rim("cap_top"), 0.25, 2, 4).unwrap();
        validate(&out);
        for (u, v, expected_u) in [(0.75, 0.25, 1.25), (0.25, 0.75, 0.75 + f64::from(seam))] {
            let p = add(a, add(mul_scalar(sub(b, a), u), mul_scalar(sub(d, a), v)));
            for [actual_u, actual_v] in corner_uv_at(&out, p) {
                close(actual_u, expected_u, 1e-6);
                close(actual_v, 2.0 * v + 0.125, 1e-6);
            }
        }
        let center = add(a, mul_scalar(add(sub(b, a), sub(d, a)), 0.5));
        let samples = corner_uv_at(&out, center);
        for expected_u in [1.5, 1.5 + f64::from(seam)] {
            assert!(samples.iter().any(|&[u, _]| (u - expected_u).abs() < 1e-6));
        }
    }
}

#[test]
fn a_trimmed_polygon_preserves_its_authored_uv_tessellation() {
    let mut source = make_box([4.0, 2.0, 2.0]).unwrap();
    let (top, _) = tagged_faces(&source, "cap_top").next().unwrap();
    let original = source.triangulate_face(top).unwrap();
    let other_diagonal = if original[0].contains(&0) && original[0].contains(&2) {
        vec![[0, 1, 3], [1, 2, 3]]
    } else {
        vec![[0, 1, 2], [0, 2, 3]]
    };
    source.set_face_tessellation(top, other_diagonal).unwrap();
    let cap = &mut source.faces[top.0 as usize];
    cap.meta.uv_basis = None;
    for (corner, uv) in cap
        .corners
        .iter_mut()
        .zip([[0., 0.], [2., 0.], [3., 2.], [0., 2.]])
    {
        corner.uv0 = uv;
    }
    let out = bevel(&source, &rim("cap_top"), 0.2, 3, 4).unwrap();
    validate(&out);
    for p in [[0., 1., 0.], [0.9, 1., 0.3], [-0.7, 1., 0.3]] {
        let expected = corner_uv_at(&source, p)[0];
        for actual in corner_uv_at(&out, p) {
            close(actual[0], expected[0], 1e-6);
            close(actual[1], expected[1], 1e-6);
        }
    }
}

#[test]
fn merged_cap_uses_the_affine_map_validated_across_all_its_strips() {
    let xs = [0., 100., 101., 102.];
    let outline = xs
        .into_iter()
        .map(|x| [x, 0.])
        .chain(xs.into_iter().rev().map(|x| [x, 4.]))
        .collect();
    let profile = Profile2D::from_loops(outline, vec![]).unwrap();
    let mut mesh = extrude_profile(&profile, 4., None, None).unwrap();
    let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
    let mut cap = mesh.faces.remove(top.0 as usize);
    cap.meta.uv_basis = None;
    let left_face = mesh
        .faces
        .iter()
        .position(|f| face_points(&mesh, f).all(|p| p[0] == 0.))
        .unwrap();
    mesh.faces[left_face]
        .meta
        .tags
        .push(mesh.tags.intern("left"));
    let vertex = |p| mesh.positions.iter().position(|&q| p == q).unwrap();
    let mut replacement = Vec::new();
    for (strip, pair) in xs.windows(2).enumerate() {
        let [a, b] = [pair[0], pair[1]];
        let points = [[a, 2., 0.], [a, 2., 4.], [b, 2., 4.], [b, 2., 0.]];
        for triangle in [[0, 1, 2], [0, 2, 3]] {
            let mut piece = face(triangle.map(|i| vertex(points[i])));
            piece.meta = cap.meta.clone();
            for (corner, i) in piece.corners.iter_mut().zip(triangle) {
                corner.uv0[0] = match (strip, i) {
                    (1, 2 | 3) => 8e-6,
                    (2, _) => 0.5,
                    _ => 0.,
                };
            }
            replacement.push(piece);
        }
    }
    mesh.faces.extend(replacement);
    mesh.rebuild_adjacency().unwrap();

    let select = EdgeSelector::And(vec![tag("cap_top"), tag("left")]);
    let out = bevel(&mesh, &select, 0.1, 2, 1).unwrap();
    validate(&out);
    for z in [0., 4.] {
        for [u, _] in corner_uv_at(&out, [0.1, 2., z]) {
            close(u, 0., 1e-5);
        }
    }
    assert_eq!(tagged_faces(&out, "cap_top").count(), 2);
}

#[test]
fn a_protected_uv_island_keeps_the_thin_strip_next_to_the_bevel() {
    let mut mesh = make_box([4.; 3]).unwrap();
    for p in &mut mesh.positions {
        *p = add(*p, [2.; 3]);
    }
    let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
    let mut cap = mesh.faces.remove(top.0 as usize);
    cap.meta.uv_basis = None;
    let outer = std::array::from_fn::<_, 4, _>(|i| cap.corners[i].vertex.0 as usize);
    let start = mesh.positions.len();
    for id in outer {
        let [x, _, z] = mesh.positions[id];
        mesh.positions.push([
            if x == 0. { 1.25 } else { 2.75 },
            4.,
            if z == 0. { 1. } else { 2.5 },
        ]);
    }
    let inner = std::array::from_fn::<_, 4, _>(|i| start + i);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let mut surround = face([outer[i], outer[j], inner[j], inner[i]]);
        surround.meta = cap.meta.clone();
        mesh.faces.push(surround);
    }
    let mut island = face(inner);
    island.meta = cap.meta;
    for corner in &mut island.corners {
        corner.uv0[0] = 1.;
    }
    mesh.faces.push(island);
    mesh.rebuild_adjacency().unwrap();

    for power in [34, 48] {
        let width = 1. - 2_f64.powi(-power);
        let out = bevel(&mesh, &rim("cap_top"), width, 2, 4)
            .unwrap_or_else(|error| panic!("representable bevel at {width}: {error}"));
        validate(&out);
        let edge = out
            .edges()
            .iter()
            .position(|edge| {
                let ends = edge.vertices.map(|v| point(&out, v));
                ends == [[1.25, 4., 1.], [2.75, 4., 1.]] || ends == [[2.75, 4., 1.], [1.25, 4., 1.]]
            })
            .expect("the original UV island edge survives");
        let caps = incident_faces(&out, EdgeId(edge as u32)).map(|id| &out.faces[id.0 as usize]);
        assert!(
            caps.iter()
                .all(|f| face_points(&out, f).all(|p| p[1] == 4.))
        );
        assert!(caps.iter().any(|f| face_points(&out, f).any(|p| p[2] < 1.)));
        let mut uvs = caps.map(|f| f.corners[0].uv0[0]);
        uvs.sort_by(f32::total_cmp);
        assert_eq!(uvs, [0., 1.]);
    }
}

#[test]
fn sampling_next_to_a_uv_diagonal_uses_the_containing_triangle_in_both_corner_orders() {
    for rotate in [false, true] {
        let mut mesh = make_box([1.; 3]).unwrap();
        for p in &mut mesh.positions {
            *p = add(*p, [0.5; 3]);
            p[2] *= 1. + 2_f64.powi(-40);
        }
        let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
        let cap = &mut mesh.faces[top.0 as usize];
        cap.meta.uv_basis = None;
        for corner in &mut cap.corners {
            let [x, _, z] = mesh.positions[corner.vertex.0 as usize];
            corner.uv0 = [
                if x == 1. && z == 0. {
                    2_f32.powi(42)
                } else {
                    0.
                },
                0.,
            ];
        }
        if rotate {
            cap.corners.rotate_left(2);
            mesh.rebuild_adjacency().unwrap();
        }
        mesh.set_face_tessellation(top, vec![[0, 1, 2], [0, 2, 3]])
            .unwrap();

        let out = bevel(&mesh, &EdgeSelector::All, 0.25, 2, 12).unwrap();
        validate(&out);
        let target = [0.25, 1., 0.25];
        let mut seen = false;
        for (_, cap) in tagged_faces(&out, "cap_top") {
            for corner in &cap.corners {
                if point(&out, corner.vertex) == target {
                    seen = true;
                    assert_eq!(corner.uv0[0], 1., "rotate={rotate}");
                }
            }
        }
        assert!(seen, "missing inset corner at {target:?}");
    }
}

const L_LOOP: [[f64; 2]; 6] = [[0., 0.], [6., 0.], [6., 2.], [2., 2.], [2., 6.], [0., 6.]];
const L_TRIANGLES: [[usize; 3]; 4] = [[1, 3, 2], [0, 3, 1], [3, 0, 5], [3, 5, 4]];

fn l_bracket() -> PolyMesh {
    let profile = Profile2D::from_loops(L_LOOP.to_vec(), vec![]).unwrap();
    extrude_profile(&profile, 4.0, None, None).unwrap()
}

#[test]
fn adding_cap_material_keeps_both_original_uv_islands() {
    for reverse in [false, true] {
        let mut mesh = l_bracket();
        let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
        let mut cap = mesh.faces.remove(top.0 as usize);
        cap.meta.uv_basis = None;
        let vertices = L_LOOP.map(|[x, z]| {
            mesh.positions
                .iter()
                .position(|&p| p == [x, 2., z])
                .unwrap()
        });
        let mut replacement = L_TRIANGLES.map(|tri| face(tri.map(|i| vertices[i])));
        for (i, tri) in replacement.iter_mut().enumerate() {
            tri.meta = cap.meta.clone();
            for corner in &mut tri.corners {
                corner.uv0[0] = (i + 1) as f32;
            }
        }
        if reverse {
            replacement.reverse();
        }
        mesh.faces.extend(replacement);
        mesh.rebuild_adjacency().unwrap();

        let out = bevel(&mesh, &EdgeSelector::Concave, 0.25, 3, 1).unwrap();
        validate(&out);
        for (p, expected) in [([5., 2., 1.8], 1.), ([1.8, 2., 5.], 4.)] {
            for [u, _] in corner_uv_at(&out, p) {
                close(u, expected, 1e-6);
            }
        }
    }
}

#[test]
fn concave_uv_extrapolation_uses_the_same_nearest_edge_after_rotation() {
    let width = 0.25;
    let theta = std::f64::consts::FRAC_PI_2 * 31. / 64.;
    let target = [
        2. + width * (1. - theta.cos()),
        2.,
        2. + width * (1. - theta.sin()),
    ];
    for angle in [0., 44.] {
        let mut mesh = l_bracket();
        let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
        let cap = &mut mesh.faces[top.0 as usize];
        cap.meta.uv_basis = None;
        for corner in &mut cap.corners {
            let [x, _, _] = mesh.positions[corner.vertex.0 as usize];
            corner.uv0[0] = if x == 6. { 1. } else { 0. };
        }
        let local = L_LOOP.map(|[x, z]| {
            cap.corners
                .iter()
                .position(|c| mesh.positions[c.vertex.0 as usize] == [x, 2., z])
                .unwrap() as u32
        });
        mesh.set_face_tessellation(top, L_TRIANGLES.map(|tri| tri.map(|i| local[i])).to_vec())
            .unwrap();
        let rotation = rotate_deg([angle, 0., 0.]);
        mesh.transform(&rotation).unwrap();

        let out = bevel(&mesh, &EdgeSelector::Concave, width, 64, 1).unwrap();
        validate(&out);
        let mut seen = false;
        for (_, cap) in tagged_faces(&out, "cap_top") {
            for corner in &cap.corners {
                if near(
                    point(&out, corner.vertex),
                    transform_point(&rotation, target),
                ) {
                    seen = true;
                    close(f64::from(corner.uv0[0]), 0., 1e-6);
                }
            }
        }
        assert!(
            seen,
            "missing added cap corner at {target:?} (rotation={angle})"
        );
    }
}

#[test]
fn a_concave_fillet_extrapolates_authored_uvs_into_the_added_cap_area() {
    let mut mesh = l_bracket();
    let (top, _) = tagged_faces(&mesh, "cap_top").next().unwrap();
    let expected = |x: f64, z: f64| [2.0 * x + 3.0 * z + 0.125, x - 4.0 * z - 0.5];
    for corner in &mut mesh.faces[top.0 as usize].corners {
        let [x, _, z] = mesh.positions[corner.vertex.0 as usize];
        corner.uv0 = expected(x, z).map(|value| value as f32);
    }
    let out = bevel(&mesh, &EdgeSelector::Concave, 0.3, 3, 1).unwrap();
    validate(&out);
    let mut added = 0;
    for (_, cap) in tagged_faces(&out, "cap_top") {
        for corner in &cap.corners {
            let [x, _, z] = point(&out, corner.vertex);
            if x > 2.0 + 1e-9 && z > 2.0 + 1e-9 {
                added += 1;
                for (actual, expected) in corner.uv0.into_iter().zip(expected(x, z)) {
                    close(f64::from(actual), expected, 1e-6);
                }
            }
        }
    }
    assert!(added > 0);
}

#[test]
fn a_single_chamfer_preserves_the_m2_planar_uv_axis() {
    let mut source = make_box([2.0; 3]).unwrap();
    let side = source.tags.intern("negative_x");
    source.faces[0].meta.tags.push(side);
    let selection = EdgeSelector::And(vec![tag("negative_x"), tag("cap_top")]);
    let out = bevel(&source, &selection, 0.25, 1, 1).unwrap();
    let (_, strip) = tagged_faces(&out, "bevel").next().unwrap();
    assert_eq!(strip.meta.uv_scale_mode, UvScaleMode::AttachedToLocal);
    assert_eq!(strip.meta.smoothing_group, 0);
    assert!(strip.meta.uv_basis.is_some());
    let [a, b] = [[-1.0, 0.75, 1.0], [-0.75, 1.0, 1.0]].map(|p| {
        strip
            .corners
            .iter()
            .find(|c| near(point(&out, c.vertex), p))
            .unwrap()
            .uv0
    });
    close(f64::from(a[0] - b[0]).abs(), SQRT_2 / 4.0, 1e-7);
    close(f64::from(a[1]), f64::from(b[1]), 1e-7);
}

#[test]
fn sparse_smoothing_group_ids_leave_a_fresh_group_at_u32_max() {
    let mut source = make_box([2.0; 3]).unwrap();
    let groups = [1, 3, u32::MAX, 3, 0, 0];
    for (face, group) in source.faces.iter_mut().zip(groups) {
        face.meta.smoothing_group = group;
    }
    let out = bevel(&source, &EdgeSelector::All, 0.15, 3, 12).unwrap();
    validate(&out);
    assert!(
        out.faces[..6]
            .iter()
            .map(|f| f.meta.smoothing_group)
            .eq(groups)
    );
    for name in ["bevel", "bevel_corner"] {
        assert!(tagged_faces(&out, name).all(|(_, face)| {
            face.meta.smoothing_group == 2
                && face.meta.uv_basis.is_none()
                && face.meta.uv_scale_mode == UvScaleMode::AttachedToLocal
        }));
    }
}

#[test]
fn round_miters_only_mark_hard_edges_where_the_previous_seam_was_sharp() {
    let segments = 3;
    for (groups, sharp_miters) in [([0; 6], 4), ([7; 6], 0), ([8, 7, 7, 7, 7, 7], 2)] {
        let mut source = make_box([4.0; 3]).unwrap();
        for (face, group) in source.faces.iter_mut().zip(groups) {
            face.meta.smoothing_group = group;
        }
        let out = bevel(&source, &rim("cap_top"), 0.2, segments, 4).unwrap();
        validate(&out);
        assert_eq!(out.hard_edges().len(), sharp_miters * segments as usize);
        let strip_tag = out.tags.get("bevel").unwrap();
        for (i, edge) in out.edges().iter().enumerate() {
            if out.hard_edges().contains(&edge.vertices) {
                assert!(
                    incident_faces(&out, EdgeId(i as u32))
                        .iter()
                        .all(|face| { out.faces[face.0 as usize].meta.tags.contains(&strip_tag) })
                );
            }
        }
    }
}

#[test]
fn shell_copies_hard_fillet_miters_to_both_layers() {
    let cube = make_box([4.0; 3]).unwrap();
    let fillet = bevel(&cube, &rim("cap_top"), 0.4, 2, 4).unwrap();
    assert_eq!(fillet.hard_edges().len(), 8);
    let shell = make_shell(
        &fillet,
        0.05,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::ExactCount(0),
        &mut ledger(),
        None,
    )
    .unwrap();
    validate(&shell);
    assert_eq!(shell.hard_edges().len(), 16);
    let inner = shell.tags.get("shell_inner").unwrap();
    let mut inner_count = 0;
    for (i, edge) in shell.edges().iter().enumerate() {
        if shell.hard_edges().contains(&edge.vertices) {
            let faces = incident_faces(&shell, EdgeId(i as u32));
            let inside = faces.map(|id| shell.faces[id.0 as usize].meta.tags.contains(&inner));
            assert_eq!(inside[0], inside[1]);
            if inside[0] {
                inner_count += 1;
            } else {
                let outer = edge.vertices.map(|v| point(&shell, v));
                assert!(
                    fillet
                        .hard_edges()
                        .iter()
                        .any(|edge| { matches_segment(edge.map(|v| point(&fillet, v)), outer) })
                );
            }
        }
    }
    assert_eq!(inner_count, 8);
    assert_eq!(
        bevel(&shell, &tag("no_such_face"), 0.1, 3, 0).unwrap(),
        shell
    );
}

#[test]
fn a_bevel_trims_hard_subsegments_and_miters_even_with_equal_source_groups() {
    let cube = make_box([4.0; 3]).unwrap();
    let creases = [CreaseRule {
        selector: EdgeSelector::All,
        weight: 1.0,
        assertion: SelectorAssertion::ExactCount(12),
    }];
    let creased = subdivide_with_control(
        &cube,
        1,
        SubdivisionScheme::CatmullClark,
        &creases,
        true,
        &mut ledger(),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(creased.hard_edges().len(), 24);
    let out = bevel(&creased, &rim("cap_top"), 0.2, 3, 8).unwrap();
    validate(&out);
    let strips = out.tags.get("bevel").unwrap();
    let sharp_miters = out
        .edges()
        .iter()
        .enumerate()
        .filter(|(i, edge)| {
            out.hard_edges().contains(&edge.vertices)
                && incident_faces(&out, EdgeId(*i as u32))
                    .iter()
                    .all(|id| out.faces[id.0 as usize].meta.tags.contains(&strips))
        })
        .count();
    assert_eq!(sharp_miters, 12);
    for x in [-2.0, 2.0] {
        for z in [-2.0, 2.0] {
            for segment in [[[x, -2.0, z], [x, 0.0, z]], [[x, 0.0, z], [x, 1.8, z]]] {
                assert!(
                    out.hard_edges()
                        .iter()
                        .any(|edge| matches_segment(edge.map(|v| point(&out, v)), segment))
                );
            }
        }
    }
}
