use baozi_core::CancellationToken;
use baozi_model::material::{MaterialSlotId, PlanarUvBasis};
use baozi_model::math::{cross, dot, length, normalize, sub, translate};
use baozi_model::mesh::{EdgeId, FaceId, PolyMesh};
use baozi_model::ops::bevel_edges::make_bevel_edges;
use baozi_model::primitives::{
    extrude_profile, make_box, make_chamfered_box, make_cylinder, make_torus,
};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{AdjacentFaceMatch, EdgeSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}
fn bevel(
    source: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    count: usize,
) -> Result<PolyMesh, baozi_model::ModelError> {
    make_bevel_edges(
        source,
        selector,
        width,
        1,
        &SelectorAssertion::ExactCount(count),
        &mut ledger(),
        None,
    )
}
fn tag(name: &str) -> EdgeSelector {
    EdgeSelector::FaceTag {
        tag: name.into(),
        match_mode: AdjacentFaceMatch::Any,
    }
}
fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    length(sub(a, b)) < 1e-10
}

#[test]
fn full_box_matches_analytical_faces_normals_volume_and_uvs() {
    for size in [[1.; 3], [4., 3., 2.]] {
        let mut source = make_box(size).unwrap();
        for (i, face) in source.faces.iter_mut().enumerate() {
            face.meta.material = MaterialSlotId(i as u32 + 1);
            face.meta.smoothing_group = 17;
        }
        let c: f64 = 0.2;
        let out = bevel(&source, &EdgeSelector::All, c, 12).unwrap();
        let reference = make_chamfered_box(size, c).unwrap();
        let [x, y, z] = size;
        let volume = x * y * z - 2. * c * c * (x + y + z) + 16. / 3. * c.powi(3);
        let summary = out.validate_closed_manifold().unwrap();
        assert_eq!(
            (summary.vertex_count, summary.edge_count, summary.face_count),
            (24, 48, 26)
        );
        assert!((summary.signed_volume - volume).abs() < 1e-10);
        for (i, face) in out.faces.iter().enumerate() {
            let n = out.face_normal(FaceId(i as u32)).unwrap();
            let matched = reference
                .faces
                .iter()
                .enumerate()
                .find(|(j, _)| near(n, reference.face_normal(FaceId(*j as u32)).unwrap()))
                .unwrap()
                .1;
            assert_eq!(face.corners.len(), matched.corners.len());
            for corner in &face.corners {
                let p = out.positions[corner.vertex.0 as usize];
                assert!(
                    matched
                        .corners
                        .iter()
                        .any(|c| near(p, reference.positions[c.vertex.0 as usize]))
                );
                assert_eq!(corner.uv0, face.meta.uv_basis.unwrap().project(p));
            }
            if i < 6 {
                assert_eq!(face.meta, source.faces[i].meta);
            } else {
                let label = if face.corners.len() == 3 {
                    "bevel_corner"
                } else {
                    "bevel"
                };
                assert_eq!(
                    face.meta.tags,
                    [
                        out.tags.get(label).unwrap(),
                        out.tags.get("bevel_face").unwrap()
                    ]
                );
                assert_eq!(face.meta.smoothing_group, 0);
                let basis = face.meta.uv_basis.unwrap();
                assert!(near(cross(basis.u_axis, basis.v_axis), n));
                let material = (0..6)
                    .filter(|&j| dot(n, source.face_normal(FaceId(j)).unwrap()) > 1e-8)
                    .map(|j| source.faces[j as usize].meta.material)
                    .min()
                    .unwrap();
                assert_eq!(face.meta.material, material);
            }
        }
    }
}

#[test]
fn full_box_keeps_the_absolute_m2_chamfer_uv_frames() {
    let source = make_box([2.; 3]).unwrap();
    for w in [0.2, 0.25] {
        let d = 1.0 - w;
        // The origin and directed first edge when each M2 cut was made.
        let cuts = [
            ([-1., -d, -1.], [1., 0., 0.]),
            ([-1., -1., -d], [0., 1., 0.]),
            ([-1., -d, 1.], [0., 0., -1.]),
            ([1., -1., -d], [-1., 1., -1.]),
            ([1., -d, 1.], [-1., -1., 0.]),
            ([-1., 1., -d], [1., 0., 0.]),
            ([-1., d, 1.], [1., 1., 0.]),
            ([1., d, 1.], [0., 0., -1.]),
            ([-1., -d, 1.], [1., -1., -1.]),
            ([-d, 1., 1.], [-1., -1., -1.]),
            ([d, 1., 1.], [0., -1., 0.]),
            ([d, 1., d], [-1., 0., 0.]),
        ];
        let corners = [
            ([-d, -d, -1.], [0., -1., 1.]),
            ([d, -d, -1.], [1., 0., 1.]),
            ([-d, d, -1.], [-1., 0., 1.]),
            ([d, d, -1.], [0., 1., 1.]),
            ([-d, -1., d], [0., 1., 1.]),
            ([d, -1., d], [1., 1., 0.]),
            ([-1., d, d], [1., 0., 1.]),
            ([1., d, d], [-1., 1., 0.]),
        ];
        let out = bevel(&source, &EdgeSelector::All, w, 12).unwrap();
        for (i, (origin, u)) in cuts.into_iter().chain(corners).enumerate() {
            let (vertices, normal) = if i < 12 {
                let [a, b] = source.edges()[i]
                    .vertices
                    .map(|v| source.positions[v.0 as usize]);
                let axes: Vec<_> = (0..3).filter(|&j| a[j] == b[j]).collect();
                let vertices = [a, b]
                    .into_iter()
                    .flat_map(|p| {
                        axes.iter().map(move |&j| {
                            std::array::from_fn(
                                |axis| if axis == j { p[axis] } else { p[axis] * d },
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                let normal = std::array::from_fn(|j| if a[j] == b[j] { a[j] } else { 0. });
                (vertices, normal)
            } else {
                let p = source.positions[i - 12];
                let vertices = (0..3)
                    .map(|axis| std::array::from_fn(|j| if j == axis { p[j] } else { p[j] * d }))
                    .collect::<Vec<_>>();
                (vertices, p)
            };
            let u_axis = normalize(u).unwrap();
            let basis = PlanarUvBasis {
                origin,
                u_axis,
                v_axis: cross(normalize(normal).unwrap(), u_axis),
                texels_per_meter: 1.0,
            };
            let face = out
                .faces
                .iter()
                .find(|face| {
                    face.corners.len() == vertices.len()
                        && face.corners.iter().all(|c| {
                            let p = out.positions[c.vertex.0 as usize];
                            vertices.iter().any(|&q| near(p, q))
                        })
                })
                .unwrap();
            for p in vertices {
                let c = face
                    .corners
                    .iter()
                    .find(|c| near(out.positions[c.vertex.0 as usize], p))
                    .unwrap();
                let expected = basis.project(p);
                assert!(
                    c.uv0
                        .into_iter()
                        .zip(expected)
                        .all(|(actual, expected)| { (actual - expected).abs() <= f32::EPSILON }),
                    "w={w}, cut={i}, {p:?}: {:?} != {expected:?}",
                    c.uv0
                );
            }
        }
    }
}

#[test]
fn skew_pyramid_corner_axes_lie_in_its_newell_plane() {
    let mut pyramid = make_cylinder(1., 0., 2., 5).unwrap();
    let apex = pyramid.positions.iter_mut().find(|p| p[1] > 0.).unwrap();
    apex[0] += 0.3;
    apex[2] += 0.11;
    let out = bevel(&pyramid, &EdgeSelector::All, 0.05, 10).unwrap();
    let tag = out.tags.get("bevel_corner").unwrap();
    let (index, cap) = out
        .faces
        .iter()
        .enumerate()
        .find(|(_, face)| face.corners.len() == 5 && face.meta.tags.contains(&tag))
        .unwrap();
    let normal = out.face_normal(FaceId(index as u32)).unwrap();
    let basis = cap.meta.uv_basis.unwrap();
    assert!(dot(basis.u_axis, normal).abs() < 1e-12);
    assert!(dot(basis.v_axis, normal).abs() < 1e-12);
}

#[test]
fn rim_and_isolated_edge_terminate_on_unselected_faces() {
    let mut source = make_box([2.; 3]).unwrap();
    let rim = bevel(&source, &tag("cap_top"), 0.25, 4).unwrap();
    assert_eq!(rim.faces.len(), 10);
    for &p in source.positions.iter().filter(|p| p[1] < 0.) {
        assert!(rim.positions.contains(&p));
    }
    assert!(
        rim.positions
            .iter()
            .filter(|p| p[1] == 1.)
            .all(|p| (p[0].abs() - 0.75).abs() < 1e-12 && (p[2].abs() - 0.75).abs() < 1e-12)
    );
    let side = source.tags.intern("one_side");
    source.faces[0].meta.tags.push(side);
    let one = EdgeSelector::And(vec![tag("cap_top"), tag("one_side")]);
    let out = bevel(&source, &one, 0.25, 1).unwrap();
    assert_eq!(out.faces.len(), 7);
    assert!((out.signed_volume() - (8. - 0.25 * 0.25)).abs() < 1e-10);
    // The two incident faces shrink and both end faces become pentagons.
    assert_eq!(out.faces.iter().filter(|f| f.corners.len() == 5).count(), 2);
}

#[test]
fn an_untouched_face_keeps_its_explicit_uv_diagonal() {
    let mut source = make_box([2.; 3]).unwrap();
    let bottom = source.tags.get("cap_bottom").unwrap();
    let index = source
        .faces
        .iter()
        .position(|face| face.meta.tags.contains(&bottom))
        .unwrap();
    let id = FaceId(index as u32);
    let default = source.triangulate_face(id).unwrap();
    let explicit = if default.iter().any(|t| t.contains(&0) && t.contains(&2)) {
        vec![[0, 1, 3], [1, 2, 3]]
    } else {
        vec![[0, 1, 2], [0, 2, 3]]
    };
    source.set_face_tessellation(id, explicit.clone()).unwrap();
    let face = &mut source.faces[index];
    face.meta.uv_basis = None;
    for (corner, u) in face.corners.iter_mut().zip([0., 0., 1., 0.]) {
        corner.uv0 = [u, 0.];
    }

    let out = bevel(&source, &tag("cap_top"), 0.25, 4).unwrap();
    assert_eq!(
        out.triangulate_face(id).unwrap(),
        explicit
            .into_iter()
            .map(|triangle| triangle.map(|corner| corner as usize))
            .collect::<Vec<_>>()
    );
    for (before, after) in source.faces[index]
        .corners
        .iter()
        .zip(&out.faces[index].corners)
    {
        assert_eq!(before.uv0, after.uv0);
        assert_eq!(
            source.positions[before.vertex.0 as usize],
            out.positions[after.vertex.0 as usize]
        );
    }
}

#[test]
fn isolated_bevel_keeps_relative_clearance_on_unselected_edges() {
    let mut source = make_box([1.; 3]).unwrap();
    let side = source.tags.intern("one_side");
    source.faces[0].meta.tags.push(side);
    let one = EdgeSelector::And(vec![tag("cap_top"), tag("one_side")]);
    bevel(&source, &one, 0.9998, 1).unwrap();
    let err = bevel(&source, &one, 0.99995, 1).unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    assert!(err.message.contains("insufficient clearance"));
    assert!(err.message.contains("at vertex ["));
    assert!(err.message.contains("shortest adjacent edge is 1 m"));
}

#[test]
fn oblique_edge_has_metric_setback_on_both_faces() {
    let mut source = make_box([2.; 3]).unwrap();
    let mut shear = baozi_model::math::IDENTITY;
    shear[0][1] = 0.7;
    source.transform(&shear).unwrap();
    let side = source.tags.intern("one_side");
    source.faces[0].meta.tags.push(side);
    let one = EdgeSelector::And(vec![tag("cap_top"), tag("one_side")]);
    let edge = &source.edges()[one.select(&source).unwrap()[0].0 as usize];
    let [p, q] = edge.vertices.map(|v| source.positions[v.0 as usize]);
    let axis = normalize(sub(p, q)).unwrap();
    let out = bevel(&source, &one, 0.15, 1).unwrap();
    for c in &out.faces.last().unwrap().corners {
        assert!(
            (length(cross(sub(out.positions[c.vertex.0 as usize], p), axis)) - 0.15).abs() < 1e-12
        );
    }
}

#[test]
fn high_valence_corner_supports_skewed_insets() {
    let mut pyramid = make_cylinder(1., 0., 2., 5).unwrap();
    let out = bevel(&pyramid, &EdgeSelector::All, 0.05, 10).unwrap();
    assert!(out.faces.iter().any(
        |f| f.meta.tags.contains(&out.tags.get("bevel_corner").unwrap()) && f.corners.len() == 5
    ));
    let apex = pyramid.positions.iter_mut().find(|p| p[1] > 0.).unwrap();
    apex[0] += 0.3;
    let skewed = bevel(&pyramid, &EdgeSelector::All, 0.05, 10).unwrap();
    let summary = skewed.validate_surface_mesh(&mut ledger(), None).unwrap();
    assert!(summary.signed_volume < pyramid.signed_volume());
    let corner_tag = skewed.tags.get("bevel_corner").unwrap();
    let (index, _) = skewed
        .faces
        .iter()
        .enumerate()
        .find(|(_, f)| f.meta.tags.contains(&corner_tag) && f.corners.len() == 5)
        .unwrap();
    assert_eq!(
        skewed.triangulate_face(FaceId(index as u32)).unwrap().len(),
        3
    );
    assert_eq!(
        bevel(&pyramid, &EdgeSelector::All, 2.0, 10)
            .unwrap_err()
            .kind,
        ModelErrorKind::InvalidRecipe
    );
}

#[test]
fn input_domain_is_checked_even_for_an_empty_selection() {
    let source = make_box([2.; 3]).unwrap();
    assert_eq!(
        bevel(&source, &EdgeSelector::Concave, 0.1, 0).unwrap(),
        source
    );
    assert_eq!(
        bevel(&source, &EdgeSelector::Concave, 0.1, 1)
            .unwrap_err()
            .kind,
        ModelErrorKind::SelectorMismatch
    );
    let mut warped = source.clone();
    warped.positions[0][1] += 0.3;
    let mut second = source.clone();
    second.transform(&translate([4., 0., 0.])).unwrap();
    let mut positions = source.positions.clone();
    positions.extend(second.positions);
    let mut faces = source.faces.clone();
    for mut face in second.faces {
        for c in &mut face.corners {
            c.vertex.0 += 8;
        }
        faces.push(face);
    }
    let disjoint = PolyMesh::new(positions, faces, source.tags.clone()).unwrap();
    let empty = tag("no_such_face");
    assert_eq!(
        bevel(&warped, &empty, 0.1, 0).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    let torus = make_torus(2., 0.5, 8, 6).unwrap();
    for valid in [&disjoint, &torus] {
        assert_eq!(bevel(valid, &empty, 0.1, 0).unwrap(), *valid);
    }
    assert_eq!(
        bevel(&torus, &EdgeSelector::Concave, 0.1, 0)
            .unwrap_err()
            .kind,
        ModelErrorKind::SelectorMismatch
    );
    let out = bevel(&disjoint, &EdgeSelector::All, 0.1, 24).unwrap();
    let summary = out.validate_surface_mesh(&mut ledger(), None).unwrap();
    let expected = 2.0 * make_chamfered_box([2.; 3], 0.1).unwrap().signed_volume();
    assert!((summary.signed_volume - expected).abs() < 1e-10);
}

#[test]
fn flat_edges_are_checked_after_the_selector_assertion() {
    let size = [4., 3., 2.];
    let source = make_box(size).unwrap();
    let mut faces = source.faces.clone();
    let mut a = faces.remove(0);
    let mut b = a.clone();
    a.corners.remove(1);
    b.corners.remove(3); // shared diagonal 0--2
    faces.extend([a, b]);
    let mut split = PolyMesh::new(source.positions, faces, source.tags).unwrap();
    assert_eq!(
        bevel(&split, &EdgeSelector::All, 0.1, 12).unwrap_err().kind,
        ModelErrorKind::SelectorMismatch
    );
    assert_eq!(
        bevel(&split, &EdgeSelector::All, 0.1, 13).unwrap_err().kind,
        ModelErrorKind::InvalidRecipe
    );
    let flat = EdgeSelector::Not(Box::new(EdgeSelector::Convex))
        .select(&split)
        .unwrap()[0];
    let [a, b] = split.edges()[flat.0 as usize].vertices;
    split.mark_construction_edge(a, b);
    let full = bevel(&split, &EdgeSelector::All, 0.1, 12).unwrap();
    assert_eq!(full.faces.len(), 27);
    assert!(
        (full.signed_volume() - make_chamfered_box(size, 0.1).unwrap().signed_volume()).abs()
            < 1e-10
    );
    let out = bevel(&split, &tag("cap_top"), 0.1, 4).unwrap();
    assert_eq!(
        (0..out.edges().len())
            .filter(|&i| out.is_construction_edge(EdgeId(i as u32)))
            .count(),
        1
    );
}

#[test]
fn rejects_bad_width_segments_clearance_and_honors_cancellation() {
    let source = make_box([2.; 3]).unwrap();
    for width in [0., -1., f64::NAN, f64::INFINITY, 1., 2.] {
        assert_eq!(
            bevel(&source, &EdgeSelector::All, width, 12)
                .unwrap_err()
                .kind,
            ModelErrorKind::InvalidRecipe
        );
    }
    for segments in [0, 65] {
        let err = make_bevel_edges(
            &source,
            &EdgeSelector::All,
            0.1,
            segments,
            &SelectorAssertion::None,
            &mut ledger(),
            None,
        )
        .unwrap_err();
        assert_eq!(err.kind, ModelErrorKind::InvalidRecipe);
    }
    for segments in [2, 3] {
        let out = make_bevel_edges(
            &source,
            &EdgeSelector::All,
            0.1,
            segments,
            &SelectorAssertion::ExactCount(12),
            &mut ledger(),
            None,
        )
        .unwrap();
        let summary = out.validate_surface_mesh(&mut ledger(), None).unwrap();
        assert!(summary.signed_volume < 8.0);
        assert!(summary.signed_volume > make_chamfered_box([2.; 3], 0.1).unwrap().signed_volume());
        let strip_tag = out.tags.get("bevel").unwrap();
        let strips: Vec<_> = out
            .faces
            .iter()
            .filter(|f| f.meta.tags.contains(&strip_tag))
            .collect();
        assert_eq!(strips.len(), 12 * segments as usize);
        assert!(strips.iter().all(|f| f.meta.smoothing_group > 0));
    }
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(
        make_bevel_edges(
            &source,
            &EdgeSelector::All,
            0.1,
            1,
            &SelectorAssertion::None,
            &mut ledger(),
            Some(&token)
        )
        .unwrap_err()
        .kind,
        ModelErrorKind::Cancelled
    );
}

#[test]
fn extruded_profile_top_rim_matches_analytical_extrusion() {
    let rect = Profile2D::rect(4., 3.).unwrap();
    let source = extrude_profile(&rect, 2., None, None).unwrap();
    let rim = bevel(&source, &tag("cap_top"), 0.2, 4).unwrap();
    let expected = extrude_profile(&rect, 2., Some(0.2), None).unwrap();
    assert_eq!(rim.positions.len(), expected.positions.len());
    for &point in &rim.positions {
        assert!(expected.positions.iter().any(|&p| near(p, point)));
    }
}

#[test]
fn output_geometry_is_billed_to_the_ledger() {
    let source = make_box([1.; 3]).unwrap();
    let mut exact = ModelLedger::new(&ModelBudget {
        max_vertices: 24,
        ..ModelBudget::default()
    });
    let out = make_bevel_edges(
        &source,
        &EdgeSelector::All,
        0.1,
        1,
        &SelectorAssertion::ExactCount(12),
        &mut exact,
        None,
    )
    .unwrap();
    assert_eq!(out.positions.len(), 24);
    assert_eq!(exact.usage().vertices, 24);

    let mut limited = ModelLedger::new(&ModelBudget {
        max_vertices: 23,
        ..ModelBudget::default()
    });
    let err = make_bevel_edges(
        &source,
        &EdgeSelector::All,
        0.1,
        1,
        &SelectorAssertion::ExactCount(12),
        &mut limited,
        None,
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
}

#[test]
fn segment_budget_is_checked_before_validating_the_surface() {
    let mut source = make_box([1.; 3]).unwrap();
    source.faces[0].corners[0].uv0[0] = f32::NAN;
    let mut limited = ModelLedger::new(&ModelBudget {
        max_segments: 0,
        ..ModelBudget::default()
    });
    let err = make_bevel_edges(
        &source,
        &EdgeSelector::All,
        0.1,
        1,
        &SelectorAssertion::None,
        &mut limited,
        None,
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.starts_with("segments:"));
}

#[test]
fn empty_selection_bills_the_returned_clone() {
    let source = make_box([1.; 3]).unwrap();
    let mut limited = ModelLedger::new(&ModelBudget {
        max_vertices: 0,
        ..ModelBudget::default()
    });
    let err = make_bevel_edges(
        &source,
        &EdgeSelector::Concave,
        0.1,
        1,
        &SelectorAssertion::ExactCount(0),
        &mut limited,
        None,
    )
    .unwrap_err();
    assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
    assert!(err.message.starts_with("vertices:"));
}

#[test]
fn source_tag_storage_is_billed_for_empty_and_nonempty_selections() {
    let source = make_box([1.; 3]).unwrap();
    for (selector, count) in [(EdgeSelector::Concave, 0), (EdgeSelector::All, 12)] {
        let assertion = SelectorAssertion::ExactCount(count);
        let mut baseline = ledger();
        make_bevel_edges(&source, &selector, 0.1, 1, &assertion, &mut baseline, None).unwrap();
        let limit = baseline.usage().memory_bytes + 1024;
        let mut long_name = source.clone();
        long_name.tags.intern("x".repeat(2048));
        let mut many_tags = source.clone();
        let tag = many_tags.tags.get("cap_top").unwrap();
        many_tags.faces[0].meta.tags.extend([tag; 1024]);
        for tagged in [long_name, many_tags] {
            let mut limited = ModelLedger::new(&ModelBudget {
                max_memory_bytes: limit,
                ..ModelBudget::default()
            });
            let err = make_bevel_edges(&tagged, &selector, 0.1, 1, &assertion, &mut limited, None)
                .unwrap_err();
            assert_eq!(err.kind, ModelErrorKind::BudgetExceeded);
            assert!(err.message.starts_with("memory bytes:"));
        }
    }
}
