//! Delivered triangle, topology, and resource contracts for the UV atlas operator.

use std::collections::{BTreeMap, BTreeSet};

use baozi_core::CancellationToken;
use baozi_model::csg::CsgControl;
use baozi_model::material::{MaterialSlotId, OriginSet, UvScaleMode};
use baozi_model::math::Vec3D;
use baozi_model::mesh::{Corner, EdgeMarks, Face, FaceId, PolyMesh, VertId};
use baozi_model::ops::auto_uv::auto_uv;
use baozi_model::primitives::{make_box, make_cylinder};
use baozi_model::{ModelBudget, ModelErrorKind, ModelLedger};

fn polygon(vertices: &[u32]) -> Face {
    Face {
        corners: vertices
            .iter()
            .map(|&vertex| Corner {
                vertex: VertId(vertex),
                uv0: [0.; 2],
            })
            .collect(),
        meta: Default::default(),
    }
}

fn mesh(positions: Vec<Vec3D>, faces: &[&[u32]]) -> PolyMesh {
    PolyMesh::new(
        positions,
        faces.iter().map(|vertices| polygon(vertices)).collect(),
        Default::default(),
    )
    .unwrap()
}

fn delivered(mesh: &PolyMesh) -> Vec<([Corner; 3], MaterialSlotId)> {
    let mut out = Vec::new();
    for (i, face) in mesh.faces.iter().enumerate() {
        for triangle in mesh.triangulate_face(FaceId(i as u32)).unwrap() {
            out.push((
                triangle.map(|local| face.corners[local]),
                face.meta.material,
            ));
        }
    }
    out
}

fn unwrap(mesh: &mut PolyMesh, angle: f64) -> Vec<usize> {
    auto_uv(
        mesh,
        angle,
        128,
        4,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap()
}

#[test]
fn box_has_six_pixel_padded_islands_and_keeps_its_faces() {
    let source = make_box([2., 3., 4.]).unwrap();
    let mut mesh = source.clone();
    let ids = unwrap(&mut mesh, 45.0);
    let mut repeated = source.clone();
    assert_eq!(unwrap(&mut repeated, 45.0), ids);
    assert_eq!(repeated, mesh);
    assert_eq!(mesh.positions, source.positions);
    assert_eq!(mesh.half_edges(), source.half_edges());
    assert_eq!(mesh.edges(), source.edges());
    assert_eq!(mesh.faces.len(), 6);
    assert_eq!(ids, [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5]);
    let mut bounds = BTreeMap::new();
    for ((corners, _), island) in delivered(&mesh).into_iter().zip(ids) {
        let [[ax, ay], [bx, by], [cx, cy]] = corners.map(|c| c.uv0.map(f64::from));
        assert!((bx - ax) * (cy - ay) - (by - ay) * (cx - ax) > 0.);
        let (min, max) = bounds.entry(island).or_insert(([1_f32; 2], [0_f32; 2]));
        for Corner { uv0, .. } in corners {
            for axis in 0..2 {
                min[axis] = min[axis].min(uv0[axis]);
                max[axis] = max[axis].max(uv0[axis]);
            }
        }
    }
    for (&id, &(min, max)) in &bounds {
        assert!(min.into_iter().all(|v| v >= 4. / 128.));
        assert!(max.into_iter().all(|v| v <= 124. / 128.));
        for (_, &(other_min, other_max)) in bounds.range(..id) {
            assert!(
                (0..2).any(|i| (other_min[i] - max[i]).max(min[i] - other_max[i]) >= 8. / 128.)
            );
        }
    }
    for (before, after) in source.faces.iter().zip(mesh.faces) {
        let mut meta = before.meta.clone();
        meta.uv_basis = None;
        meta.uv_scale_mode = UvScaleMode::AttachedToLocal;
        assert_eq!(after.meta, meta);
    }
}

#[test]
fn warped_face_splits_on_its_inherited_diagonal_in_delivery_order() {
    let mut mesh = mesh(
        vec![
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 3.],
            [0., 2., 0.],
            [3., 0., 0.],
        ],
        &[&[0, 1, 2, 3], &[2, 1, 4]],
    );
    mesh.set_face_tessellation(FaceId(0), vec![[1, 2, 3], [0, 1, 3]])
        .unwrap();
    let tag = mesh.tags.intern("panel");
    let origin = mesh.origins.intern("panel_source");
    mesh.faces[0].meta.material = MaterialSlotId(17);
    mesh.faces[0].meta.smoothing_group = 2;
    mesh.faces[0].meta.tags.push(tag);
    mesh.faces[0].meta.origins = OriginSet::Assigned(vec![origin]);
    mesh.faces[1].meta.material = MaterialSlotId(3);
    let inherited = EdgeMarks::HARD | EdgeMarks::CONSTRUCTION;
    mesh.mark_edge_categories(VertId(1), VertId(3), inherited);
    mesh.mark_edge_categories(VertId(1), VertId(2), EdgeMarks::BOOLEAN_SEAM);
    let before = mesh.clone();
    let ids = unwrap(&mut mesh, 45.0);
    assert_eq!(ids, [0, 1, 2]);
    assert_eq!(mesh.positions, before.positions);
    assert_eq!(mesh.tags, before.tags);
    assert_eq!(mesh.origins, before.origins);
    let triangles = |mesh: &PolyMesh| {
        delivered(mesh)
            .into_iter()
            .map(|(corners, material)| (corners.map(|c| c.vertex), material))
            .collect::<Vec<_>>()
    };
    assert_eq!(triangles(&mesh), triangles(&before));
    assert_eq!(mesh.faces[0].meta, before.faces[0].meta);
    assert_eq!(mesh.faces[1].meta, before.faces[0].meta);
    assert_eq!(mesh.faces[2].meta, before.faces[1].meta);
    assert_eq!(
        mesh.edge_marks([VertId(1), VertId(3)]),
        inherited | EdgeMarks::TRIANGULATION_DIAGONAL
    );
    assert_eq!(
        mesh.edge_marks([VertId(1), VertId(2)]),
        EdgeMarks::BOOLEAN_SEAM
    );
    assert_eq!(mesh.edges().len(), before.edges().len() + 1);
}

#[test]
fn coplanar_seams_survive_even_with_an_alternate_growth_path() {
    let fan = mesh(
        vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ],
        &[&[0, 1, 2], &[0, 2, 3], &[0, 3, 4], &[0, 4, 1]],
    );
    assert_eq!(unwrap(&mut fan.clone(), 0.), [0, 0, 0, 0]);
    let mut marked = fan.clone();
    marked.mark_edge_categories(VertId(0), VertId(1), EdgeMarks::BOOLEAN_SEAM);
    let ids = unwrap(&mut marked, 0.);
    assert_ne!(ids[0], ids[3]);
    let mut discontinuous = fan;
    discontinuous.faces[3].corners[2].uv0 = [1., 0.];
    let ids = unwrap(&mut discontinuous, 0.);
    assert_ne!(ids[0], ids[3]);
}

#[test]
fn cylinder_keeps_the_uv_seam_on_shared_geometric_vertices() {
    let mut mesh = make_cylinder(1.0, 1.0, 2.0, 24).unwrap();
    let before = mesh.clone();
    let first = &before.faces[0];
    let last = &before.faces[23];
    let seam: Vec<_> = first
        .corners
        .iter()
        .filter_map(|a| {
            last.corners.iter().find(|b| b.vertex == a.vertex).map(|b| {
                assert_eq!([a.uv0[0], b.uv0[0]], [0.0, 1.0]);
                a.vertex
            })
        })
        .collect();
    assert_eq!(seam.len(), 2);

    unwrap(&mut mesh, 85.0);
    assert_eq!(mesh.positions, before.positions);
    assert_eq!(mesh.half_edges(), before.half_edges());
    assert_eq!(mesh.faces.len(), before.faces.len());
    mesh.validate_closed_manifold().unwrap();
    for vertex in seam {
        let uv = |face: &Face| {
            face.corners
                .iter()
                .find(|c| c.vertex == vertex)
                .unwrap()
                .uv0
        };
        assert_ne!(uv(&mesh.faces[0]), uv(&mesh.faces[23]));
    }
}

#[test]
fn ribbon_growth_obeys_both_seed_and_neighbor_normals() {
    for (angles, limit) in [([0., 20., 40.], 30.), ([0., -35., 35.], 45.)] {
        let mut positions = Vec::new();
        let (mut x, mut z) = (0., 0.);
        positions.extend([[x, 0., z], [x, 1., z]]);
        for angle in angles {
            let (sin, cos) = f64::to_radians(angle).sin_cos();
            x += cos;
            z += sin;
            positions.extend([[x, 0., z], [x, 1., z]]);
        }
        let mut ribbon = mesh(positions, &[&[0, 2, 3, 1], &[2, 4, 5, 3], &[4, 6, 7, 5]]);
        assert_eq!(unwrap(&mut ribbon, limit), [0, 0, 0, 0, 1, 1]);
        assert_eq!(ribbon.faces.len(), 3);
    }
}

#[test]
fn invalid_capacity_budget_and_cancellation_leave_input_untouched() {
    let mut mesh = make_box([1.; 3]).unwrap();
    let before = mesh.clone();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let tiny = ModelBudget {
        max_memory_bytes: 64,
        ..Default::default()
    };
    for (resolution, gutter, budget, control, kind) in [
        (
            8,
            2,
            ModelBudget::default(),
            CsgControl::default(),
            ModelErrorKind::InvalidRecipe,
        ),
        (
            8,
            4,
            ModelBudget::default(),
            CsgControl::default(),
            ModelErrorKind::InvalidRecipe,
        ),
        (
            128,
            4,
            tiny,
            CsgControl::default(),
            ModelErrorKind::BudgetExceeded,
        ),
        (
            128,
            4,
            ModelBudget::default(),
            CsgControl {
                cancel: Some(&cancel),
                deadline: None,
            },
            ModelErrorKind::Cancelled,
        ),
    ] {
        assert_eq!(
            auto_uv(
                &mut mesh,
                45.,
                resolution,
                gutter,
                &mut ModelLedger::new(&budget),
                control
            )
            .unwrap_err()
            .kind,
            kind
        );
        assert_eq!(mesh, before);
    }
}

#[test]
fn all_generated_triangles_have_compact_island_ids() {
    let mut cube = make_box([1.; 3]).unwrap();
    let labels = unwrap(&mut cube, 180.);
    let used: BTreeSet<_> = labels.iter().copied().collect();
    assert_eq!(labels.len(), delivered(&cube).len());
    assert_eq!(
        used.into_iter().collect::<Vec<_>>(),
        (0..=labels.into_iter().max().unwrap()).collect::<Vec<_>>()
    );
}

#[test]
fn a_dense_planar_grid_grows_one_chart_within_the_work_budget() {
    let side = 64u32;
    let stride = side + 1;
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for y in 0..=side {
        for x in 0..=side {
            positions.push([f64::from(x), f64::from(y), 0.0]);
            if x < side && y < side {
                let a = y * stride + x;
                faces.push(polygon(&[a, a + 1, a + stride + 1, a + stride]));
            }
        }
    }
    let mut mesh = PolyMesh::new(positions, faces, Default::default()).unwrap();
    let mut ledger = ModelLedger::new(&ModelBudget {
        max_triangles: 50_000,
        ..Default::default()
    });
    let islands = auto_uv(&mut mesh, 0., 256, 4, &mut ledger, CsgControl::default()).unwrap();
    assert_eq!(islands.len(), 2 * (side * side) as usize);
    assert!(islands.into_iter().all(|i| i == 0));
    assert_eq!(mesh.faces.len(), (side * side) as usize);
}

#[test]
fn rounded_slivers_do_not_fragment_the_flat_chart_of_a_subdivided_box() {
    let side = 5;
    let mut vertices = BTreeMap::new();
    let mut positions = Vec::new();
    let mut faces = Vec::new();
    for (axis, layer) in [(2, 0), (1, 0), (1, side), (0, 0), (0, side), (2, side)] {
        for v in 0..side {
            for u in 0..side {
                let mut corners = [[u, v], [u + 1, v], [u + 1, v + 1], [u, v + 1]].map(|[u, v]| {
                    let mut index = [0_u32; 3];
                    index[axis] = layer;
                    index[(axis + 1) % 3] = u;
                    index[(axis + 2) % 3] = v;
                    *vertices.entry(index).or_insert_with(|| {
                        let id = positions.len() as u32;
                        let mut point = index.map(f64::from);
                        if index == [2, 0, 0] {
                            point[1] = 1e-10;
                        }
                        positions.push(point);
                        id
                    })
                });
                if layer == 0 {
                    corners.swap(1, 3);
                }
                let [a, b, c, d] = corners;
                faces.extend([polygon(&[a, b, c]), polygon(&[a, c, d])]);
            }
        }
    }
    let mut mesh = PolyMesh::new(positions, faces, Default::default()).unwrap();
    mesh.validate_closed_manifold().unwrap();
    let labels = auto_uv(
        &mut mesh,
        90.,
        64,
        4,
        &mut ModelLedger::new(&Default::default()),
        CsgControl::default(),
    )
    .unwrap();
    let bottom = 2 * (side * side) as usize;
    assert_eq!(labels.len(), 6 * bottom);
    assert!(labels[..bottom].iter().all(|&island| island == 0));
    assert!(labels[bottom..].iter().all(|&island| island != 0));
    let islands = labels.into_iter().collect::<BTreeSet<_>>();
    assert!(islands.len() <= 8, "{islands:?}");
}
