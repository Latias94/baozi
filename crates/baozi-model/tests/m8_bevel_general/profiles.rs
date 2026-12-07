use std::f64::consts::FRAC_PI_2;

use baozi_model::ModelErrorKind;
use baozi_model::mesh::{EdgeId, PolyMesh};
use baozi_model::ops::{ShellDirection, make_shell};
use baozi_model::primitives::{extrude_profile, make_box, make_torus};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{EdgeSelector, SelectorAssertion};

use super::support::{
    assert_euler, bevel, close, face, face_points, incident_faces, ledger, point, polygon_mesh,
    rim, tag, tagged_faces, validate,
};

fn l_profile() -> Profile2D {
    Profile2D::from_loops(
        vec![[0., 0.], [6., 0.], [6., 2.], [2., 2.], [2., 6.], [0., 6.]],
        vec![],
    )
    .unwrap()
}

#[test]
fn extruded_l_bracket_accepts_a_concave_edge_a_reflex_rim_and_all_folds() {
    let source = extrude_profile(&l_profile(), 4.0, None, None).unwrap();
    let volume = validate(&source).signed_volume;
    let width = 0.2;
    for segments in [1, 2, 3, 4] {
        let concave = bevel(&source, &EdgeSelector::Concave, width, segments, 1).unwrap();
        let n = f64::from(segments);
        let arc_area = n * (FRAC_PI_2 / n).sin() * width * width / 2.0;
        close(
            validate(&concave).signed_volume,
            volume + 4.0 * (width * width - arc_area),
            1e-9,
        );

        let top = bevel(&source, &rim("cap_top"), width, segments, 6).unwrap();
        assert_euler(&top, 2);
        assert!(top.signed_volume() < volume);
        // The two top-face setbacks meet inside the original material at the reflex miter.
        assert!(top.positions.iter().any(|&[x, y, z]| {
            (x - (2.0 - width)).abs() < 1e-9 && y == 2.0 && (z - (2.0 - width)).abs() < 1e-9
        }));

        let all = bevel(&source, &EdgeSelector::All, width, segments, 18).unwrap();
        assert_euler(&all, 2);
        assert!(all.signed_volume() < volume);
        assert!(tagged_faces(&all, "bevel_corner").count() > 0);
    }
}

#[test]
fn a_torus_accepts_both_concave_edge_loops_without_closing_its_hole() {
    let source = make_torus(2.0, 0.5, 8, 6).unwrap();
    assert_euler(&source, 0);
    assert_eq!(EdgeSelector::Concave.select(&source).unwrap().len(), 16);
    for segments in [1, 3] {
        let out = bevel(&source, &EdgeSelector::Concave, 0.03, segments, 16).unwrap();
        assert_euler(&out, 0);
        assert!(out.signed_volume() > source.signed_volume());
        assert!(tagged_faces(&out, "bevel").count() >= 16 * segments as usize);
    }
}

fn plate(hole_count: usize) -> baozi_model::mesh::PolyMesh {
    let holes = [
        vec![[2.0, 2.0], [2.0, 4.0], [3.5, 4.0], [3.5, 2.0]],
        vec![[6.0, 3.0], [6.0, 5.0], [8.0, 5.0], [8.0, 3.0]],
    ];
    plate_with_holes(holes[..hole_count].to_vec())
}

fn plate_with_holes(holes: Vec<Vec<[f64; 2]>>) -> PolyMesh {
    let profile = Profile2D::from_loops(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]],
        holes,
    )
    .unwrap();
    let mut mesh = extrude_profile(&profile, 4.0, None, None).unwrap();
    let hole_wall = mesh.tags.intern("hole_wall");
    let side = mesh.tags.get("side").unwrap();
    for face in &mut mesh.faces {
        if face.meta.tags.contains(&side)
            && face.corners.iter().all(|corner| {
                let [x, _, z] = mesh.positions[corner.vertex.0 as usize];
                0.0 < x && x < 10.0 && 0.0 < z && z < 8.0
            })
        {
            face.meta.tags.push(hole_wall);
        }
    }
    mesh
}

fn plate_selectors() -> (EdgeSelector, EdgeSelector, EdgeSelector) {
    let top = rim("cap_top");
    let wall = tag("hole_wall");
    let outer = EdgeSelector::And(vec![top.clone(), EdgeSelector::Not(Box::new(wall.clone()))]);
    let inner = EdgeSelector::And(vec![top.clone(), wall]);
    (outer, inner, top)
}

#[test]
fn outer_and_hole_rims_rebuild_flat_regions_with_one_or_two_holes() {
    let (outer, inner, both) = plate_selectors();
    let width = 0.2;
    for hole_count in [1, 2] {
        let source = plate(hole_count);
        let euler = 2 - 2 * hole_count as isize;
        assert_euler(&source, euler);
        for (selector, count, cut_outer, cut_holes) in [
            (&outer, 4, true, false),
            (&inner, 4 * hole_count, false, true),
            (&both, 4 * (1 + hole_count), true, true),
        ] {
            for segments in [1, 3] {
                let out = bevel(&source, selector, width, segments, count).unwrap();
                assert_euler(&out, euler);
                let inset = if cut_outer { 2.0 * width } else { 0.0 };
                let enlarge = if cut_holes { 2.0 * width } else { 0.0 };
                let hole_area: f64 = [1.5, 2.0][..hole_count]
                    .iter()
                    .map(|&x_extent| (x_extent + enlarge) * (2.0 + enlarge))
                    .sum();
                let cap_area: f64 = tagged_faces(&out, "cap_top")
                    .map(|(id, face)| {
                        assert!(face_points(&out, face).all(|p| p[1] == 2.0));
                        out.face_area(id).unwrap()
                    })
                    .sum();
                close(cap_area, (10.0 - inset) * (8.0 - inset) - hole_area, 1e-8);
                assert!(out.signed_volume() < source.signed_volume());
            }
        }
        let err = bevel(&source, &both, 1.05, 3, 4 * (1 + hole_count)).unwrap_err();
        assert_eq!(
            err.kind,
            ModelErrorKind::InvalidRecipe,
            "holes={hole_count}: {err}"
        );

        let first = bevel(&source, &outer, width, 3, 4).unwrap();
        let cap = first.tags.get("cap_top").unwrap();
        let selected = tag("cap_top").select(&first).unwrap();
        let mut diagonals = 0;
        for (i, edge) in first.edges().iter().enumerate() {
            let id = EdgeId(i as u32);
            if !incident_faces(&first, id)
                .into_iter()
                .all(|id| first.faces[id.0 as usize].meta.tags.contains(&cap))
            {
                continue;
            }
            let ends = edge.vertices.map(|v| point(&first, v));
            let existed = source.edges().iter().any(|edge| {
                let old = edge.vertices.map(|v| point(&source, v));
                ends == old || ends == [old[1], old[0]]
            });
            if !existed {
                diagonals += 1;
                assert!(first.is_construction_edge(id), "cap diagonal {ends:?}");
                assert!(!selected.contains(&id), "selected cap diagonal {ends:?}");
            }
        }
        assert!(diagonals > 0);
        let chained = bevel(&first, &inner, width, 2, 4 * hole_count).unwrap();
        assert_euler(&chained, euler);
        assert!(chained.signed_volume() < first.signed_volume());
    }
}

fn diagonal_pits(lo: f64, n: usize, height: f64, start: usize) -> PolyMesh {
    let at = |x, y| y * (n + 1) + x;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    let coord = |i| lo + i as f64;
    for y in 0..=n {
        for x in 0..=n {
            positions.push([coord(x), coord(y), height]);
        }
    }
    let mut cap = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let ring = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            if x == y && (start..=start + 1).contains(&x) {
                let tip = positions.len();
                positions.push([coord(x) + 0.5, coord(y) + 0.5, height - 0.25]);
                for (a, b) in ring.into_iter().zip(ring.into_iter().cycle().skip(1)) {
                    faces.push(face([a, b, tip]));
                }
            } else {
                cap.push(faces.len());
                faces.push(face(ring));
            }
        }
    }
    let base = positions.len();
    for [x, y] in [[0, 0], [n, 0], [n, n], [0, n]] {
        positions.push([coord(x), coord(y), 0.0]);
    }
    faces.push(face((base..base + 4).rev()));
    let walls = faces.len();
    for i in 0..4 {
        let top = (0..=n).rev().map(|j| match i {
            0 => at(j, 0),
            1 => at(n, j),
            2 => at(n - j, n),
            _ => at(0, n - j),
        });
        faces.push(face([base + i, base + (i + 1) % 4].into_iter().chain(top)));
    }
    let mut mesh = polygon_mesh(positions, faces);
    let tag = mesh.tags.intern("cap_top");
    for i in cap {
        mesh.faces[i].meta.tags.push(tag);
    }
    let tag = mesh.tags.intern("wall_x_min");
    mesh.faces[walls + 3].meta.tags.push(tag);
    mesh
}

#[test]
fn distant_chamfers_preserve_the_shared_vertex_of_diagonal_pits() {
    let source = diagonal_pits(-2.0, 5, 1.0, 1);
    assert_euler(&source, 2);
    let selector = EdgeSelector::And(vec![tag("cap_top"), tag("wall_x_min")]);
    let out = bevel(&source, &selector, 0.05, 1, 5).unwrap();
    assert_euler(&out, 2);
    assert_eq!(
        out.positions.iter().filter(|&&p| p == [0., 0., 1.]).count(),
        1
    );
}

#[test]
fn rounding_the_box_edges_preserves_two_pinched_pit_loops() {
    let source = diagonal_pits(-3.0, 6, 2.0, 2);
    assert_euler(&source, 2);
    let selector = EdgeSelector::DihedralAngleGt(89.0);
    let out = bevel(&source, &selector, 0.125, 2, 32).unwrap();
    assert_euler(&out, 2);
    assert_eq!(
        out.positions.iter().filter(|&&p| p == [0., 0., 2.]).count(),
        1
    );
}

#[test]
fn bevel_rejects_genuinely_crossing_hole_boundaries() {
    let source = plate_with_holes(vec![
        vec![[2., 2.], [2., 4.], [4., 4.], [4., 2.]],
        vec![[4.25, 3.], [4.25, 5.], [6., 5.], [6., 3.]],
    ]);
    let (_, rims, _) = plate_selectors();
    validate(&bevel(&source, &rims, 0.1, 1, 8).unwrap());
    let error = bevel(&source, &rims, 0.15, 1, 8).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("crosses a hole"), "{error}");
}

#[test]
fn an_enclosure_accepts_vertical_fillets_then_a_rounded_top_rim() {
    let source = make_box([8.0, 4.0, 6.0]).unwrap();
    let vertical = EdgeSelector::Not(Box::new(EdgeSelector::Or(vec![
        tag("cap_top"),
        tag("cap_bottom"),
    ])));
    let sides = bevel(&source, &vertical, 0.6, 4, 4).unwrap();
    let out = bevel(&sides, &rim("cap_top"), 0.1, 3, 20).unwrap();
    assert_euler(&out, 2);
    assert_eq!(out.aabb(), source.aabb());
    assert!(out.signed_volume() < sides.signed_volume());
    assert_eq!(out, bevel(&sides, &rim("cap_top"), 0.1, 3, 20).unwrap());
}

#[test]
fn the_inner_cavity_of_a_shell_accepts_concave_fillets() {
    let box_mesh = make_box([6.0; 3]).unwrap();
    let shell = make_shell(
        &box_mesh,
        0.4,
        ShellDirection::Inward,
        None,
        &SelectorAssertion::ExactCount(0),
        &mut ledger(),
        None,
    )
    .unwrap();
    let inner = tag("shell_inner");
    assert_eq!(
        inner.select(&shell).unwrap(),
        EdgeSelector::Concave.select(&shell).unwrap()
    );
    let out = bevel(&shell, &inner, 0.15, 3, 12).unwrap();
    assert_euler(&out, 4);
    assert_eq!(out.aabb(), shell.aabb());
    assert!(out.signed_volume() > shell.signed_volume());
}
