use crate::material::MaterialSlotId;
use crate::math::Vec3D;
use crate::mesh::{Corner, Face, FaceId, VertId};
use crate::primitives::make_box;

use super::*;

fn atlas(charts: &[UvTriangle]) -> PolyMesh {
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for (i, triangle) in charts.iter().enumerate() {
        let start = positions.len() as u32;
        let x = 2. * i as f64;
        positions.extend([[x, 0., 0.], [x + 1., 0., 0.], [x, 1., 0.]]);
        let corners = triangle
            .iter()
            .enumerate()
            .map(|(i, &uv0)| Corner {
                uv0,
                vertex: VertId(start + i as u32),
            })
            .collect();
        faces.push(Face {
            corners,
            meta: Default::default(),
        });
    }
    PolyMesh::new(positions, faces, Default::default()).unwrap()
}

fn existing(mesh: &PolyMesh, gutter: u32) -> Option<Vec<usize>> {
    existing_at(mesh, 64, gutter)
}

fn existing_at(mesh: &PolyMesh, resolution: u32, gutter: u32) -> Option<Vec<usize>> {
    existing_islands(
        mesh,
        resolution,
        gutter,
        true,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap()
}

fn planar_strip() -> PolyMesh {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.125, 0.0],
        [0.0, 1.0, 0.0],
        [2.125, 0.0, 0.0],
        [2.125, 0.125, 0.0],
    ];
    let faces = [[0, 1, 2, 3], [1, 4, 5, 2]]
        .map(|vertices| Face {
            corners: vertices
                .map(|vertex| Corner {
                    vertex: VertId(vertex),
                    uv0: [0.0; 2],
                })
                .into(),
            meta: Default::default(),
        })
        .into();
    PolyMesh::new(positions, faces, Default::default()).unwrap()
}

fn face_uv_area(mesh: &PolyMesh, face: FaceId) -> f64 {
    mesh.triangulate_face(face)
        .unwrap()
        .into_iter()
        .map(|triangle| {
            let [first, second, third] = triangle.map(|local| {
                mesh.faces[face.0 as usize].corners[local]
                    .uv0
                    .map(f64::from)
            });
            orient_robust(first, second, third) * 0.5
        })
        .sum()
}

#[test]
fn explicit_packing_is_reusable_at_matching_bake_settings() {
    let source = make_box([2.0, 3.0, 4.0]).unwrap();
    let control = CsgControl::default();
    for (resolution, gutter) in [(64, 0), (67, 1), (128, 4), (129, 6), (128, 8)] {
        let mut mesh = source.clone();
        let mut ledger = ModelLedger::new(&Default::default());
        let islands = auto_uv(&mut mesh, 45.0, resolution, gutter, &mut ledger, control).unwrap();
        assert_eq!(islands, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5]);
        assert_eq!(existing_at(&mesh, resolution, gutter), Some(islands));
    }
}

#[test]
fn priority_seam_boosts_density_on_a_tiny_neighboring_coplanar_face() {
    let mut uniform = planar_strip();
    let mut weighted = uniform.clone();
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&Default::default());
    assert_eq!(
        auto_uv(&mut uniform, 0.0, 128, 4, &mut ledger, control).unwrap(),
        [0, 0, 0, 0]
    );
    let islands = auto_uv_weighted(
        &mut weighted,
        0.0,
        128,
        4,
        Some(&[1.0, 4.0]),
        &mut ledger,
        control,
    )
    .unwrap();
    assert_eq!(islands, [0, 0, 1, 1]);
    assert_eq!(existing_at(&weighted, 128, 4), Some(islands));
    assert_eq!(uniform.positions, weighted.positions);
    assert_eq!(uniform.half_edges(), weighted.half_edges());
    let density_squared =
        |mesh: &PolyMesh, face| face_uv_area(mesh, face) / mesh.face_area(face).unwrap();
    let baseline = density_squared(&uniform, FaceId(1));
    let unselected = density_squared(&weighted, FaceId(0));
    let selected = density_squared(&weighted, FaceId(1));
    assert!(unselected > 0.0 && selected > baseline * 4.0);
    assert!((selected / unselected - 16.0).abs() < 1e-4);

    let mut clamped = planar_strip();
    auto_uv_weighted(
        &mut clamped,
        0.0,
        128,
        4,
        Some(&[0.5, 8.0]),
        &mut ledger,
        control,
    )
    .unwrap();
    assert_eq!(clamped, weighted);
}

#[test]
fn priority_seams_fall_back_to_uniform_when_gutters_leave_room_for_one_island() {
    let mut mesh = planar_strip();
    let mut uniform = mesh.clone();
    let control = CsgControl::default();
    let mut ledger = ModelLedger::new(&Default::default());
    let islands = auto_uv_weighted(
        &mut mesh,
        0.0,
        64,
        31,
        Some(&[4.0, 1.0]),
        &mut ledger,
        control,
    )
    .unwrap();
    assert_eq!(islands, [0, 0, 0, 0]);
    auto_uv(&mut uniform, 0.0, 64, 31, &mut ledger, control).unwrap();
    assert_eq!(mesh, uniform);
    assert_eq!(existing(&mesh, 31), Some(islands));
}

#[test]
fn existing_uvs_allow_mirrored_charts_and_reject_mixed_winding() {
    let mut mesh = atlas(&[[[0.125, 0.125], [0.125, 0.875], [0.875, 0.125]]]);
    mesh.positions.push([1., 1., 0.]);
    mesh.faces.push(Face {
        corners: vec![
            mesh.faces[0].corners[2],
            mesh.faces[0].corners[1],
            Corner {
                vertex: VertId(3),
                uv0: [0.875, 0.875],
            },
        ],
        meta: Default::default(),
    });
    mesh.rebuild_adjacency().unwrap();
    assert_eq!(existing(&mesh, 4), Some(vec![0, 0]));
    let mut material_seam = mesh.clone();
    material_seam.faces[1].meta.material = MaterialSlotId(1);
    assert_eq!(existing(&material_seam, 0), None);
    assert_eq!(existing(&material_seam, 4), None);
    let islands = auto_uv(
        &mut material_seam,
        0.,
        64,
        4,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(islands, [0, 1]);
    assert_eq!(existing(&material_seam, 4), Some(islands));
    mesh.faces[1].corners[2].uv0 = [0.25, 0.25];
    assert_eq!(existing(&mesh, 4), None);
}

#[test]
fn existing_uvs_reject_zero_area_nonfinite_and_outer_gutter_loss() {
    for invalid in [
        [[0.; 2]; 3],
        [[0.25, 0.25], [0.375, 0.375], [0.5, 0.5]],
        [[0.25, 0.25], [0.5, 0.25], [0.25, f32::NAN]],
        [[0.25, 0.25], [0.5, 0.25], [0.25, f32::INFINITY]],
        [[0.0, 0.125], [0.5, 0.125], [0.25, 0.5]],
        [[0.0625_f32.next_down(), 0.125], [0.5, 0.125], [0.25, 0.5]],
        [[0.125, 0.125], [0.9375_f32.next_up(), 0.125], [0.25, 0.5]],
    ] {
        assert_eq!(existing(&atlas(&[invalid]), 4), None, "{invalid:?}");
    }
    let exact = [[0.0625, 0.125], [0.9375, 0.125], [0.25, 0.5]];
    assert_eq!(existing(&atlas(&[exact]), 4), Some(vec![0]));
}

#[test]
fn existing_uvs_keep_legacy_spacing_below_the_bake_resolution_range() {
    let first = [[0.125, 0.125], [0.375, 0.125], [0.375, 0.5]];
    let second = |x| [[x, 0.125], [0.875, 0.125], [x, 0.5]];
    let admits = |triangles: &[UvTriangle], gutter| existing_at(&atlas(triangles), 32, gutter);
    assert_eq!(admits(&[first, first], 0), None);
    assert_eq!(admits(&[first, second(0.25)], 0), None);
    assert_eq!(admits(&[first, second(0.375)], 0), Some(vec![0, 1]));
    assert_eq!(admits(&[first, second(0.5_f32.next_down())], 2), None);
    assert_eq!(admits(&[first, second(0.5)], 2), Some(vec![0, 1]));
}

#[test]
fn auto_uv_still_packs_into_one_pixel_with_zero_gutter() {
    let mut mesh = atlas(&[[[0.; 2]; 3]]);
    let mut ledger = ModelLedger::new(&Default::default());
    let islands = auto_uv(&mut mesh, 0.0, 1, 0, &mut ledger, CsgControl::default()).unwrap();
    assert_eq!(islands, [0]);
    assert_eq!(existing_at(&mesh, 1, 0), Some(islands));
}

#[test]
fn existing_uvs_can_prove_diagonal_euclidean_clearance() {
    let first = [[0.125, 0.125], [0.625, 0.125], [0.125, 0.625]];
    // The parallel hypotenuses have 14.14 or 9.90 pixels of clearance, with
    // overlapping bounding boxes. A four-pixel gutter requires a 12-pixel gap.
    let far = [[0.875, 0.875], [0.1875, 0.875], [0.875, 0.1875]];
    let close = [[0.875, 0.875], [0.34375, 0.625], [0.625, 0.34375]];
    assert_eq!(existing(&atlas(&[first, far]), 4), Some(vec![0, 1]));
    assert_eq!(existing(&atlas(&[first, close]), 4), None);
    assert_eq!(existing(&atlas(&[first, close]), 0), Some(vec![0, 1]));
}

#[test]
fn an_exact_diagonal_pixel_gap_is_accepted_down_to_its_boundary() {
    // The nearest pair is (40, 40) and (52, 56), exactly two 10-pixel gutters apart.
    let first = [
        [24. / 128., 24. / 128.],
        [40. / 128., 24. / 128.],
        [40. / 128., 40. / 128.],
    ];
    let second = |x| [[x, 56. / 128.], [68. / 128., 56. / 128.], [x, 72. / 128.]];
    let accepts = |x| existing_at(&atlas(&[first, second(x)]), 128, 10);
    let exact = 52.0_f32 / 128.0;
    assert_eq!(accepts(exact.next_down()), None);
    assert_eq!(accepts(exact), Some(vec![0, 1]));
    assert_eq!(accepts(exact.next_up()), Some(vec![0, 1]));

    // Here the closest point on the 3-4-5 edge lies in its interior.
    let first = [
        [12. / 64., 10. / 64.],
        [24. / 64., 19. / 64.],
        [12. / 64., 24. / 64.],
    ];
    let second = |y| {
        [
            [21. / 64., y],
            [24. / 64., 8. / 64.],
            [26. / 64., 10. / 64.],
        ]
    };
    let accepts = |y| existing(&atlas(&[first, second(y)]), 0);
    let exact = 6.75_f32 / 64.0;
    assert_eq!(accepts(exact.next_up()), None);
    assert_eq!(accepts(exact), Some(vec![0, 1]));
    assert_eq!(accepts(exact.next_down()), Some(vec![0, 1]));
}

#[test]
fn robust_orientation_preserves_tiny_area_after_pixel_scaling() {
    let tiny = 2.0_f64.powi(-60);
    for scale in [1.0, 63.0, 1024.0] {
        let [a, b, c] = [[0.75, 0.75], [0., 0.], [tiny, 0.]]
            .map(|point| point.map(|axis| f64::from(axis as f32) * scale));
        let area = 0.75 * tiny * scale * scale;
        assert_eq!(orient_robust(a, b, c), area);
        assert_eq!(orient_robust(b, a, c), -area);
        assert_eq!(orient_robust(a, b, a), 0.);
    }
}

#[test]
fn existing_uvs_reject_degenerate_delivered_coverage() {
    let mut mesh = atlas(&[[[0.125, 0.125], [0.875, 0.125], [0.875, 0.875]]]);
    mesh.positions[2] = [1., 1., 0.];
    mesh.positions.push([0., 1., 0.]);
    mesh.faces[0].corners.push(Corner {
        vertex: VertId(3),
        uv0: [0.125, 0.875],
    });
    mesh.rebuild_adjacency().unwrap();
    mesh.set_face_tessellation(FaceId(0), vec![[0, 1, 2], [0, 1, 2]])
        .unwrap();
    let error = existing_islands(
        &mesh,
        64,
        4,
        true,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::NonManifoldInput);
    assert!(error.message.contains("coverage"));
}

#[test]
fn sampling_clearance_increases_island_spacing_without_changing_the_outer_gutter() {
    let first = [[0.0625, 0.125], [0.375, 0.125], [0.375, 0.5]];
    let second = |x| [[x, 0.125], [0.875, 0.125], [x, 0.5]];
    let admits = |x, resolution| existing_at(&atlas(&[first, second(x)]), resolution, 4);
    assert_eq!(admits(0.5, 64), None);
    assert_eq!(admits(0.5625_f32.next_down(), 64), None);
    assert_eq!(admits(0.5625, 64), Some(vec![0, 1]));
    assert_eq!(admits(0.625, 67), None);
    assert_eq!(admits(0.640625, 67), Some(vec![0, 1]));
}

#[test]
fn split_warped_face_keeps_its_logical_group_and_corner_normals() {
    let mut mesh = atlas(&[[[0.; 2]; 3], [[0.; 2]; 3]]);
    mesh.positions[2] = [1., 1., 2.];
    let corner = VertId(mesh.positions.len() as u32);
    mesh.positions.push([0., 1., 0.]);
    mesh.faces[0].corners.push(Corner {
        vertex: corner,
        uv0: [0.; 2],
    });
    mesh.rebuild_adjacency().unwrap();
    mesh.set_face_tessellation(FaceId(0), vec![[1, 2, 3], [0, 1, 3]])
        .unwrap();
    mesh.set_corner_normal(FaceId(0), 1, [0.4, 0.2, 1.0])
        .unwrap();
    mesh.set_corner_normal(FaceId(1), 0, [-0.4, 0.2, 1.0])
        .unwrap();
    let warped = mesh.corner_normal(FaceId(0), 1).unwrap();
    let neighbor = mesh.corner_normal(FaceId(1), 0).unwrap();
    let mut ledger = ModelLedger::new(&Default::default());
    let control = CsgControl::default();
    assert_eq!(
        auto_uv(&mut mesh, 45., 64, 4, &mut ledger, control).unwrap(),
        [0, 1, 2]
    );
    assert_eq!(
        mesh.logical_face_ids(&mut ledger, control).unwrap(),
        [FaceId(0), FaceId(0), FaceId(2)]
    );
    assert_eq!(existing(&mesh, 4), Some(vec![0, 1, 2]));
    assert_eq!(mesh.corner_normal(FaceId(0), 0), Some(warped));
    assert_eq!(mesh.corner_normal(FaceId(1), 1), Some(warped));
    assert_eq!(mesh.corner_normal(FaceId(1), 0), None);
    assert_eq!(mesh.corner_normal(FaceId(2), 0), Some(neighbor));
    mesh.rebuild_adjacency().unwrap();
}

#[test]
fn charts_split_when_final_f32_projection_loses_triangle_area() {
    let mut mesh = atlas(&[[[0.; 2]; 3], [[0.; 2]; 3]]);
    mesh.positions[3] = [0., -1e-10, 1.];
    for (corner, vertex) in mesh.faces[1].corners.iter_mut().zip([1, 0, 3]) {
        corner.vertex = VertId(vertex);
    }
    mesh.positions.truncate(4);
    mesh.rebuild_adjacency().unwrap();
    let ids = auto_uv(
        &mut mesh,
        90.,
        64,
        4,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(ids, [0, 1]);
    assert_eq!(existing(&mesh, 4), Some(ids));
}

#[test]
fn nearly_flat_ribbon_splits_before_its_projection_overlaps() {
    let mut positions: Vec<Vec3D> = Vec::new();
    let mut faces = Vec::new();
    let radial = [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]];
    for step in 0..=6 {
        let [x, y] = radial[step % 4];
        let z = step as f64 * 0.125;
        positions.extend([[2. * x, 2. * y, z], [3. * x, 3. * y, z]]);
    }
    for i in 0..6_u32 {
        let a = 2 * i;
        let corners = [a, a + 1, a + 3, a + 2].map(|v| Corner {
            vertex: VertId(v),
            uv0: [0.; 2],
        });
        faces.push(Face {
            corners: corners.into(),
            meta: Default::default(),
        });
    }
    let mut mesh = PolyMesh::new(positions, faces, Default::default()).unwrap();
    for i in 0..6 {
        mesh.set_face_tessellation(FaceId(i), vec![[0, 1, 2], [0, 2, 3]])
            .unwrap();
    }
    let ids = auto_uv(
        &mut mesh,
        30.,
        64,
        4,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap();
    assert_ne!(ids[0], ids[8]);
    assert_eq!(existing(&mesh, 4), Some(ids));
}

#[test]
fn wrapped_ribbon_splits_at_coincident_disconnected_radial_edges() {
    let radial: [[f64; 2]; 4] = [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]];
    // A shallow rise moves the closing edge above the start in 3D. The first
    // delivered triangle is horizontal, so its chart projects those edges
    // onto exactly the same UV line.
    let heights = [
        [0., 0.],
        [0.0625, 0.],
        [0.125, 0.125],
        [0.1875, 0.1875],
        [0.25, 0.25],
    ];
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    for (i, [inner_z, outer_z]) in heights.into_iter().enumerate() {
        let [x, y] = radial[i % 4];
        positions.extend([[2. * x, 2. * y, inner_z], [3. * x, 3. * y, outer_z]]);
        uvs.extend(
            [2., 3.]
                .map(|radius| [(4. - radius * y) / 8., (4. + radius * x) / 8.].map(|uv| uv as f32)),
        );
    }
    let faces = (0..4_u32)
        .map(|i| {
            let a = 2 * i;
            Face {
                corners: [a, a + 1, a + 3, a + 2]
                    .map(|vertex| Corner {
                        vertex: VertId(vertex),
                        uv0: uvs[vertex as usize],
                    })
                    .into(),
                meta: Default::default(),
            }
        })
        .collect();
    let mut mesh = PolyMesh::new(positions, faces, Default::default()).unwrap();
    for i in 0..4 {
        mesh.set_face_tessellation(FaceId(i), vec![[0, 1, 2], [0, 2, 3]])
            .unwrap();
    }
    assert_eq!(existing(&mesh, 0), None);
    assert_eq!(existing(&mesh, 4), None);

    let mut ledger = ModelLedger::new(&Default::default());
    let control = CsgControl::default();
    let ids = auto_uv(&mut mesh, 30., 64, 4, &mut ledger, control).unwrap();
    assert_ne!(ids[0], ids[7]);
    assert_eq!(existing(&mesh, 4), Some(ids));
    let surface = surface::Surface::read(
        &mesh,
        &mut Work {
            ledger: &mut ledger,
            control,
            until_poll: 0,
        },
    )
    .unwrap();
    let start = surface.triangles[0].corners(&mesh);
    let end = surface.triangles[7].corners(&mesh);
    for a in start.iter().filter(|corner| corner.vertex.0 < 2) {
        for b in end.iter().filter(|corner| corner.vertex.0 >= 8) {
            assert_ne!(a.uv0, b.uv0);
        }
    }
}
