use baozi_core::CancellationToken;
use baozi_model::material::{MaterialSlotId, OriginSet, UvScaleMode};
use baozi_model::math::{
    Vec3D, add, cross, length, mul_scalar, rotate_deg, scale, sub, transform_point,
};
use baozi_model::mesh::{Corner, EdgeMarks, Face, FaceId, PolyMesh, VertId};
use baozi_model::ops::face_ops::{extrude_faces, inset_faces};
use baozi_model::primitives::{extrude_profile, make_box};
use baozi_model::profile::Profile2D;
use baozi_model::selector::{FaceSelector, SelectorAssertion};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn ledger() -> ModelLedger {
    ModelLedger::new(&ModelBudget::default())
}

fn tag(name: &str) -> FaceSelector {
    FaceSelector::Tag(name.into())
}

fn faces(mesh: &PolyMesh, name: &str) -> Vec<FaceId> {
    tag(name).select(mesh).unwrap()
}

fn volume(mesh: &PolyMesh) -> f64 {
    mesh.validate_surface_mesh(&mut ledger(), None)
        .unwrap()
        .signed_volume
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

#[test]
fn inset_uses_true_metric_setback_on_an_oblique_plane() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let rotation = rotate_deg([27.0, 13.0, 42.0]);
    mesh.transform(&rotation).unwrap();
    let top = faces(&mesh, "cap_top")[0];
    let out = inset_faces(
        &mesh,
        &tag("cap_top"),
        0.25,
        0.5,
        false,
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap();
    let cap = &out.faces[top.0 as usize];
    let inverse = baozi_model::math::invert_affine(&rotation).unwrap();
    for corner in &cap.corners {
        let [x, y, z] = transform_point(&inverse, out.positions[corner.vertex.0 as usize]);
        near(x.abs(), 0.75);
        near(y, 0.5);
        near(z.abs(), 0.75);
    }
    near(volume(&out), 8.0 - 0.5 * (4.0 + 3.0 + 2.25) / 3.0);
    let wall_ids = faces(&out, "inset_wall");
    assert_eq!(wall_ids.len(), 4);
    for (edge, id) in wall_ids.into_iter().enumerate() {
        let wall = &out.faces[id.0 as usize];
        let [a, b, c, d]: [_; 4] = wall.corners.as_slice().try_into().unwrap();
        near(f64::from(a.uv0[0]), 2.0 * edge as f64);
        near(f64::from(b.uv0[0] - a.uv0[0]), 2.0);
        near(f64::from(c.uv0[0] - d.uv0[0]), 1.5);
        for corner in [c, d] {
            assert!((f64::from(corner.uv0[1]) - 0.25_f64.hypot(0.5)).abs() < 1e-7);
        }
        for [p, q] in [[a, b], [c, d]] {
            assert!(
                out.edge_marks([p.vertex, q.vertex])
                    .contains(EdgeMarks::HARD)
            );
        }
        let tris = out.triangulate_face(id).unwrap();
        let diagonal: Vec<_> = tris[0]
            .iter()
            .filter(|i| tris[1].contains(i))
            .map(|&i| wall.corners[i].vertex)
            .collect();
        assert!(
            out.edge_marks([diagonal[0], diagonal[1]])
                .contains(EdgeMarks::TRIANGULATION_DIAGONAL)
        );
    }
}

#[test]
fn inset_intersects_the_offset_lines_at_an_acute_corner() {
    let source = extrude_profile(
        &Profile2D::from_loops(vec![[0., 0.], [1., 0.], [1., 1e-5]], vec![]).unwrap(),
        2.,
        None,
        None,
    )
    .unwrap();
    let distance = 1e-7;
    let out = inset_faces(
        &source,
        &tag("cap_top"),
        distance,
        0.,
        false,
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap();
    let cap = &out.faces[faces(&out, "inset_cap")[0].0 as usize];
    let tip = cap
        .corners
        .iter()
        .map(|c| out.positions[c.vertex.0 as usize])
        .min_by(|a, b| a[0].total_cmp(&b[0]))
        .unwrap();
    near(tip[0], distance * (1. + 1e-5_f64.hypot(1.)) / 1e-5);
    assert!((tip[2] - distance).abs() < 1e-15);
    near(volume(&out), 1e-5);
}

fn split_top() -> (PolyMesh, FaceId) {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let top = faces(&mesh, "cap_top")[0];
    let [a, b, c, d]: [_; 4] = mesh.faces[top.0 as usize]
        .corners
        .as_slice()
        .try_into()
        .unwrap();
    mesh.faces[top.0 as usize].corners = vec![a, b, c];
    mesh.faces.push(Face {
        corners: vec![a, c, d],
        meta: mesh.faces[top.0 as usize].meta.clone(),
    });
    mesh.rebuild_adjacency().unwrap();
    (mesh, top)
}

#[test]
fn coplanar_faces_share_an_inset_unless_individual() {
    let (mut mesh, first) = split_top();
    let second = mesh.faces.len() - 1;
    let origins = ["first", "second"].map(|name| mesh.origins.intern(name));
    for (i, id) in [first.0 as usize, second].into_iter().enumerate() {
        let face = &mut mesh.faces[id];
        face.meta.material = MaterialSlotId(i as u32 + 2);
        face.meta.smoothing_group = i as u32 + 7;
        face.meta.origins = OriginSet::Assigned(vec![origins[i]]);
        face.corners[0].uv0 = [i as f32, 11.0];
    }
    let [a, _, c] = std::array::from_fn(|i| mesh.faces[first.0 as usize].corners[i].vertex);
    let marks = EdgeMarks::HARD | EdgeMarks::CONSTRUCTION | EdgeMarks::BOOLEAN_SEAM;
    mesh.mark_edge_categories(a, c, marks);
    let grouped = inset_faces(
        &mesh,
        &tag("cap_top"),
        0.125,
        0.0,
        false,
        &SelectorAssertion::ExactCount(2),
        &mut ledger(),
        None,
    )
    .unwrap();
    let separate = inset_faces(
        &mesh,
        &tag("cap_top"),
        0.125,
        0.0,
        true,
        &SelectorAssertion::ExactCount(2),
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(faces(&grouped, "inset_wall").len(), 4);
    assert_eq!(faces(&separate, "inset_wall").len(), 6);
    let cap = &grouped.faces[first.0 as usize];
    let [a, _, c] = std::array::from_fn(|i| cap.corners[i].vertex);
    assert_eq!(
        [a, c],
        [
            grouped.faces[second].corners[0].vertex,
            grouped.faces[second].corners[1].vertex
        ]
    );
    assert!(grouped.edge_marks([a, c]).contains(marks));
    for id in [first.0 as usize, second] {
        let old = &mesh.faces[id];
        let new = &grouped.faces[id];
        for (a, b) in old.corners.iter().zip(&new.corners) {
            assert_eq!(a.uv0, b.uv0);
        }
        let mut expected = old.meta.clone();
        expected.tags.push(grouped.tags.get("inset_cap").unwrap());
        assert_eq!(new.meta, expected);
    }
    let owned_walls = FaceSelector::And(vec![
        tag("inset_wall"),
        FaceSelector::FromPart("second".into()),
    ]);
    for id in owned_walls.select(&grouped).unwrap() {
        let wall = &grouped.faces[id.0 as usize];
        assert_eq!(wall.meta.material, MaterialSlotId(3));
        assert_eq!(wall.meta.smoothing_group, 8);
    }
    assert_eq!(owned_walls.select(&grouped).unwrap().len(), 2);
}

#[test]
fn planar_inset_splits_the_two_sectors_of_a_pinched_boundary() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let top = faces(&mesh, "cap_top")[0].0 as usize;
    let face = mesh.faces.remove(top);
    let [a, b, c, d] = std::array::from_fn(|i| face.corners[i]);
    let inner = [a, b, c, d].map(|c| {
        let [x, y, z] = mesh.positions[c.vertex.0 as usize];
        [x * 0.5, y, z * 0.5]
    });
    let mut corner = |position| {
        let vertex = VertId(mesh.positions.len() as u32);
        mesh.positions.push(position);
        Corner {
            vertex,
            uv0: [0.0; 2],
        }
    };
    let [w, x, y, z] = inner.map(&mut corner);
    let e = corner([0.0, 1.0, 0.0]);
    let first = mesh.faces.len();
    let panels = [
        vec![a, b, x, w],
        vec![b, c, y, x],
        vec![c, d, z, y],
        vec![d, a, w, z],
        vec![w, x, e],
        vec![x, y, e],
        vec![y, z, e],
        vec![z, w, e],
    ];
    for (i, corners) in panels.into_iter().enumerate() {
        let mut meta = face.meta.clone();
        if [0, 5].contains(&i) {
            meta.tags.clear();
        }
        mesh.faces.push(Face { corners, meta });
    }
    mesh.rebuild_adjacency().unwrap();
    let inset = inset_faces(
        &mesh,
        &tag("cap_top"),
        0.03125,
        0.0,
        false,
        &SelectorAssertion::ExactCount(6),
        &mut ledger(),
        None,
    )
    .unwrap();
    let left = inset.faces[first + 1].corners[3].vertex;
    let right = inset.faces[first + 4].corners[1].vertex;
    assert_ne!(left, right);
    assert_ne!(
        inset.positions[left.0 as usize],
        inset.positions[right.0 as usize]
    );
    assert_eq!(faces(&inset, "inset_wall").len(), 9);
    near(volume(&inset), 8.0);
}

#[test]
fn individual_extrusion_creates_walls_on_both_sides_of_a_shared_edge() {
    let (mesh, _) = split_top();
    for (individual, walls) in [(false, 4), (true, 6)] {
        let out = extrude_faces(
            &mesh,
            &tag("cap_top"),
            0.5,
            0.75,
            individual,
            &SelectorAssertion::ExactCount(2),
            &mut ledger(),
            None,
        )
        .unwrap();
        assert_eq!(faces(&out, "extrude_wall").len(), walls);
        near(
            volume(&out),
            8.0 + 2.0 * (1.0 + 0.75 + 0.75_f64.powi(2)) / 3.0,
        );
    }
}

#[test]
fn scale_only_extrusion_shrinks_a_planar_cap_without_changing_volume() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let rotation = rotate_deg([27.0, 13.0, 42.0]);
    mesh.transform(&rotation).unwrap();
    let out = extrude_faces(
        &mesh,
        &tag("cap_top"),
        0.0,
        0.75,
        false,
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap();
    let cap = faces(&out, "extrude_cap")[0];
    let inverse = baozi_model::math::invert_affine(&rotation).unwrap();
    for corner in &out.faces[cap.0 as usize].corners {
        let [x, y, z] = transform_point(&inverse, out.positions[corner.vertex.0 as usize]);
        near(x.abs(), 0.75);
        near(y, 1.0);
        near(z.abs(), 0.75);
    }
    assert_eq!(faces(&out, "extrude_wall").len(), 4);
    near(volume(&out), 8.0);
}

#[test]
fn extrusion_resolves_cap_scale_independently_of_a_long_normal_move() {
    let mut mesh = make_box([2.; 3]).unwrap();
    for p in &mut mesh.positions {
        *p = add(*p, [2.0_f64.powi(40), 0., 2.0_f64.powi(40)]);
    }
    let error = extrude_faces(
        &mesh,
        &tag("cap_top"),
        8192.,
        1. - 2.0_f64.powi(-15),
        false,
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("cannot be resolved"), "{error}");
}

#[test]
fn extrusion_scales_a_triangulated_cap_with_a_vertex_at_its_centroid() {
    let mut mesh = make_box([2.; 3]).unwrap();
    let top = faces(&mesh, "cap_top")[0];
    let face = mesh.faces[top.0 as usize].clone();
    let center = Corner {
        vertex: VertId(mesh.positions.len() as u32),
        uv0: [0.; 2],
    };
    mesh.positions.push([0., 1., 0.]);
    for i in 0..face.corners.len() {
        let triangle = Face {
            corners: vec![
                face.corners[i],
                face.corners[(i + 1) % face.corners.len()],
                center,
            ],
            meta: face.meta.clone(),
        };
        if i == 0 {
            mesh.faces[top.0 as usize] = triangle;
        } else {
            mesh.faces.push(triangle);
        }
    }
    mesh.rebuild_adjacency().unwrap();
    let rotation = rotate_deg([27., 13., 42.]);
    mesh.transform(&rotation).unwrap();
    let out = extrude_faces(
        &mesh,
        &tag("cap_top"),
        0.5,
        0.75,
        false,
        &SelectorAssertion::ExactCount(4),
        &mut ledger(),
        None,
    )
    .unwrap();
    near(
        length(sub(
            out.positions[center.vertex.0 as usize],
            transform_point(&rotation, [0., 1.5, 0.]),
        )),
        0.,
    );
    near(volume(&out), 8. + 0.5 * (4. + 3. + 2.25) / 3.);
}

#[test]
fn planar_face_operation_walls_keep_world_texel_density() {
    let mut mesh = make_box([2.; 3]).unwrap();
    let top = faces(&mesh, "cap_top")[0];
    let meta = &mut mesh.faces[top.0 as usize].meta;
    let tangents = Some([[1., 0., 0.], [0., 0., -1.]]);
    meta.uv_scale_mode = UvScaleMode::WorldTexelDensity;
    meta.uv_metric_tangents = tangents;
    let selector = tag("cap_top");
    let assertion = SelectorAssertion::ExactCount(1);
    for (name, out) in [
        (
            "inset_wall",
            inset_faces(
                &mesh,
                &selector,
                0.25,
                0.5,
                false,
                &assertion,
                &mut ledger(),
                None,
            ),
        ),
        (
            "extrude_wall",
            extrude_faces(
                &mesh,
                &selector,
                0.5,
                0.75,
                false,
                &assertion,
                &mut ledger(),
                None,
            ),
        ),
    ] {
        let mut out = out.unwrap();
        let walls = faces(&out, name);
        assert_eq!(walls.len(), 4);
        assert_eq!(out.faces[top.0 as usize].meta.uv_metric_tangents, tangents);
        for &id in &walls {
            let wall = &out.faces[id.0 as usize];
            assert_eq!(wall.meta.uv_scale_mode, UvScaleMode::WorldTexelDensity);
            assert_eq!(wall.meta.uv_metric_tangents, None);
            let basis = wall.meta.uv_basis.unwrap();
            for c in &wall.corners {
                assert_eq!(basis.project(out.positions[c.vertex.0 as usize]), c.uv0);
            }
        }
        out.transform(&scale([2., 3., 4.])).unwrap();
        for id in walls {
            let [a, b, _, d]: [Corner; 4] = out.faces[id.0 as usize]
                .corners
                .as_slice()
                .try_into()
                .unwrap();
            let base = sub(
                out.positions[b.vertex.0 as usize],
                out.positions[a.vertex.0 as usize],
            );
            let ramp = sub(
                out.positions[d.vertex.0 as usize],
                out.positions[a.vertex.0 as usize],
            );
            near(f64::from(b.uv0[0] - a.uv0[0]), length(base));
            let width = length(cross(base, ramp)) / length(base);
            assert!((f64::from(d.uv0[1]) - width).abs() < 1e-6);
        }
    }
}

#[test]
fn face_operation_bills_only_new_categories_on_a_marked_rim() {
    let mut mesh = make_box([2.; 3]).unwrap();
    let extrude = |mesh: &PolyMesh| {
        let mut budget = ledger();
        let result = extrude_faces(
            mesh,
            &tag("cap_top"),
            0.25,
            1.,
            false,
            &SelectorAssertion::None,
            &mut budget,
            None,
        )
        .unwrap();
        (result, budget.usage().memory_bytes)
    };
    let (_, unmarked_bytes) = extrude(&mesh);
    let top = &mesh.faces[faces(&mesh, "cap_top")[0].0 as usize];
    let [a, b] = [0, 1].map(|i| top.corners[i].vertex);
    mesh.mark_edge_categories(a, b, EdgeMarks::BOOLEAN_SEAM);
    let (out, marked_bytes) = extrude(&mesh);
    assert_eq!(out.boolean_seam_edges().len(), 2);
    assert_eq!(marked_bytes - unmarked_bytes, 2 * 64);
}

fn asymmetric_ring() -> PolyMesh {
    let outer = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
    let hole = vec![[0.0, -0.5], [0.0, 0.5], [1.0, 0.5], [1.0, -0.5]];
    let profile = Profile2D::from_loops(outer, vec![hole]).unwrap();
    extrude_profile(&profile, 2.0, None, None).unwrap()
}

#[test]
fn grouped_face_operations_preserve_a_hole_and_subtract_its_moment() {
    let mesh = asymmetric_ring();
    let top = tag("cap_top");
    let inset = inset_faces(
        &mesh,
        &top,
        0.25,
        0.0,
        false,
        &SelectorAssertion::NonEmpty,
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(faces(&inset, "inset_wall").len(), 8);
    let area: f64 = faces(&inset, "inset_cap")
        .into_iter()
        .map(|f| inset.face_area(f).unwrap())
        .sum();
    near(area, 3.5 * 3.5 - 1.5 * 1.5);
    near(volume(&inset), 30.0);

    let extruded = extrude_faces(
        &mesh,
        &top,
        0.5,
        0.75,
        false,
        &SelectorAssertion::NonEmpty,
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(faces(&extruded, "extrude_wall").len(), 8);
    let center_x = -0.5 / 15.0;
    for id in faces(&extruded, "extrude_cap") {
        for (old, new) in mesh.faces[id.0 as usize]
            .corners
            .iter()
            .zip(&extruded.faces[id.0 as usize].corners)
        {
            let [x, _, z] = mesh.positions[old.vertex.0 as usize];
            let expected = [center_x + 0.75 * (x - center_x), 1.5, 0.75 * z];
            near(
                length(sub(extruded.positions[new.vertex.0 as usize], expected)),
                0.0,
            );
        }
    }
    near(
        volume(&extruded),
        30.0 + 7.5 * (1.0 + 0.75 + 0.75_f64.powi(2)) / 3.0,
    );
}

fn warped_box() -> (PolyMesh, FaceId) {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let id = faces(&mesh, "cap_top")[0];
    let v = mesh.faces[id.0 as usize].corners[0].vertex;
    mesh.positions[v.0 as usize][1] += 0.25;
    mesh.set_face_tessellation(id, vec![[0, 1, 3], [1, 2, 3]])
        .unwrap();
    (mesh, id)
}

#[test]
fn curved_extrusion_uses_delivered_area_normal_and_keeps_the_cap_tessellation() {
    let (mesh, top) = warped_box();
    assert!(
        inset_faces(
            &mesh,
            &tag("cap_top"),
            0.125,
            0.0,
            false,
            &SelectorAssertion::None,
            &mut ledger(),
            None,
        )
        .is_err()
    );
    let out = extrude_faces(
        &mesh,
        &tag("cap_top"),
        0.5,
        1.0,
        false,
        &SelectorAssertion::ExactCount(1),
        &mut ledger(),
        None,
    )
    .unwrap();
    assert_eq!(out.triangulate_face(top).unwrap(), [[0, 1, 3], [1, 2, 3]]);
    assert_eq!(faces(&out, "extrude_wall").len(), 4);
    let old = &mesh.faces[top.0 as usize];
    let points: [Vec3D; 4] =
        std::array::from_fn(|i| mesh.positions[old.corners[i].vertex.0 as usize]);
    let area = add(
        cross(sub(points[1], points[0]), sub(points[3], points[0])),
        cross(sub(points[2], points[1]), sub(points[3], points[1])),
    );
    let expected = mul_scalar(area, 0.5 / length(area));
    for (old, new) in old.corners.iter().zip(&out.faces[top.0 as usize].corners) {
        let actual = sub(
            out.positions[new.vertex.0 as usize],
            mesh.positions[old.vertex.0 as usize],
        );
        near(length(sub(actual, expected)), 0.0);
    }
}

#[test]
fn extrusion_rejects_an_obstacle_crossed_only_during_motion() {
    let mesh = make_box([14.0, 10.5, 2.0]).unwrap();
    let cap = FaceSelector::Or(vec![
        tag("cap_top"),
        FaceSelector::InBox {
            min: [7.0, -5.25, -1.0],
            max: [7.0, 5.25, 1.0],
        },
    ]);
    let extrude = |mesh: &PolyMesh| {
        extrude_faces(
            mesh,
            &cap,
            2.5,
            0.5,
            false,
            &SelectorAssertion::ExactCount(2),
            &mut ledger(),
            None,
        )
    };
    // The two cap faces shrink toward [6, 7, 0]. They pass through this
    // obstacle between its clear initial and final configurations.
    let mut obstacle = make_box([0.0625; 3]).unwrap();
    for p in &mut obstacle.positions {
        *p = add(*p, [6.6875, 5.625, 0.0]);
    }
    let out = extrude(&mesh).unwrap();
    volume(&with_obstacle(out, obstacle.clone()));
    let initial = with_obstacle(mesh, obstacle);
    volume(&initial);
    let error = extrude(&initial).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("swept collision"), "{error}");
}

fn with_obstacle(mut mesh: PolyMesh, obstacle: PolyMesh) -> PolyMesh {
    let first = mesh.positions.len() as u32;
    mesh.positions.extend(obstacle.positions);
    for mut face in obstacle.faces {
        for corner in &mut face.corners {
            corner.vertex.0 += first;
        }
        face.meta.tags.clear();
        mesh.faces.push(face);
    }
    mesh.rebuild_adjacency().unwrap();
    mesh
}

#[test]
fn whole_shell_and_unrepresentable_offsets_are_rejected() {
    let mut mesh = make_box([2.0; 3]).unwrap();
    let error = extrude_faces(
        &mesh,
        &FaceSelector::All,
        0.25,
        1.0,
        false,
        &SelectorAssertion::None,
        &mut ledger(),
        None,
    )
    .unwrap_err();
    assert!(error.message.contains("no boundary"));
    for p in &mut mesh.positions {
        *p = add(*p, [1e12; 3]);
    }
    let top = tag("cap_top");
    for error in [
        inset_faces(
            &mesh,
            &top,
            1e-5,
            0.0,
            false,
            &SelectorAssertion::None,
            &mut ledger(),
            None,
        )
        .unwrap_err(),
        extrude_faces(
            &mesh,
            &top,
            1e-5,
            1.0,
            false,
            &SelectorAssertion::None,
            &mut ledger(),
            None,
        )
        .unwrap_err(),
        extrude_faces(
            &mesh,
            &top,
            0.0,
            1.0 - 1e-5,
            false,
            &SelectorAssertion::None,
            &mut ledger(),
            None,
        )
        .unwrap_err(),
    ] {
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("cannot be resolved"));
    }
}

#[test]
fn empty_face_selection_returns_the_validated_mesh_with_its_attributes() {
    let mut mesh = make_box([2.; 3]).unwrap();
    let top = faces(&mesh, "cap_top")[0];
    mesh.set_face_tessellation(top, vec![[0, 1, 3], [1, 2, 3]])
        .unwrap();
    let edge = [1, 3].map(|i| mesh.faces[top.0 as usize].corners[i].vertex);
    mesh.mark_edge_categories(edge[0], edge[1], EdgeMarks::BOOLEAN_SEAM);
    let missing = tag("missing");
    let inset = |mesh: &PolyMesh, assertion| {
        inset_faces(
            mesh,
            &missing,
            0.25,
            0.,
            false,
            &assertion,
            &mut ledger(),
            None,
        )
    };
    assert_eq!(
        inset(&mesh, SelectorAssertion::ExactCount(0)).unwrap(),
        mesh
    );
    assert_eq!(
        inset(&mesh, SelectorAssertion::NonEmpty).unwrap_err().kind,
        ModelErrorKind::SelectorMismatch
    );
    mesh.positions[0] = [f64::NAN, 0., 0.];
    assert_eq!(
        inset(&mesh, SelectorAssertion::ExactCount(0))
            .unwrap_err()
            .kind,
        ModelErrorKind::NonManifoldInput
    );
}

#[test]
fn face_operations_honor_selector_assertions_cancellation_and_prebilling() {
    let mesh = make_box([2.0; 3]).unwrap();
    let top = tag("cap_top");
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = inset_faces(
        &mesh,
        &top,
        0.25,
        0.0,
        false,
        &SelectorAssertion::None,
        &mut ledger(),
        Some(&cancel),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::Cancelled);
    let error = extrude_faces(
        &mesh,
        &top,
        0.25,
        1.0,
        false,
        &SelectorAssertion::ExactCount(2),
        &mut ledger(),
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::SelectorMismatch);
    let budget = ModelBudget {
        max_vertices: mesh.positions.len(),
        ..ModelBudget::default()
    };
    let mut limited = ModelLedger::new(&budget);
    let error = extrude_faces(
        &mesh,
        &top,
        0.25,
        1.0,
        false,
        &SelectorAssertion::None,
        &mut limited,
        None,
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    assert_eq!(limited.usage().vertices, 0);
}
