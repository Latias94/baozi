use baozi_core::{
    AuthoredTransform, CancellationToken, LogicalMesh, Node, Primitive, Quat, Scene, TopologyKind,
    Vec3,
};
use baozi_eval::{
    EvalError,
    quality::{
        analyze_mesh_quality, analyze_scene_quality, analyze_scene_quality_with_cancellation,
    },
};

const CUBE: [[f64; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 1.0],
    [0.0, 1.0, 1.0],
];
const SIDES: [[u32; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 4, 7, 3],
    [1, 2, 6, 5],
];

fn cube(indexed: bool, reversed: bool, offset: f64) -> LogicalMesh {
    let points = CUBE.map(|point| point.map(|component| offset + component));
    let faces = SIDES.map(|mut face| {
        if reversed {
            face.reverse();
        }
        face
    });
    if indexed {
        let mut primitive = Primitive::new(TopologyKind::Polygons, points.to_vec().into());
        primitive.indices = Some(faces.into_iter().flatten().collect());
        primitive.polygon_face_sizes = Some(vec![4; 6]);
        LogicalMesh::new(vec![primitive])
    } else {
        LogicalMesh::new(
            faces
                .into_iter()
                .map(|[a, b, c, d]| {
                    Primitive::new(
                        TopologyKind::Triangles,
                        [a, b, c, a, c, d]
                            .map(|v| points[v as usize])
                            .to_vec()
                            .into(),
                    )
                })
                .collect(),
        )
    }
}

#[test]
fn cube_quality_matches_across_welded_polygon_and_unindexed_triangle_inputs() {
    for (indexed, vertices) in [(true, 8), (false, 36)] {
        for (reversed, volume) in [(false, 1.0), (true, -1.0)] {
            let report =
                analyze_mesh_quality(&cube(indexed, reversed, (1u64 << 42) as f64)).unwrap();
            assert_eq!(report.vertex_count, vertices);
            assert_eq!(report.triangle_count, 12);
            assert_eq!(report.surface_area, 6.0);
            assert_eq!(report.signed_volume, volume);
            assert!(report.is_watertight);
            assert_eq!(report.boundary_edges, 0);
            assert_eq!(report.non_manifold_edges, 0);
            assert_eq!(report.non_manifold_vertices, 0);
        }
    }
}

#[test]
fn padded_polygons_keep_their_non_degenerate_boundary_cycles() {
    let mut part = Primitive::new(TopologyKind::Polygons, CUBE.to_vec().into());
    part.indices = Some(vec![0, 1, 2, 2, 0]);
    part.polygon_face_sizes = Some(vec![5]);
    let report = analyze_mesh_quality(&LogicalMesh::new(vec![part])).unwrap();
    assert_eq!(report.triangle_count, 1);
    assert_eq!(report.surface_area, 0.5);
    assert_eq!(report.boundary_edges, 3);
    assert_eq!(report.degenerate_triangles, 0);

    let mut padded = cube(true, false, 0.0);
    let original = analyze_mesh_quality(&padded).unwrap();
    let first = &mut padded.primitives[0];
    first.indices.as_mut().unwrap().insert(2, SIDES[0][1]);
    first.polygon_face_sizes.as_mut().unwrap()[0] = 5;
    assert_eq!(analyze_mesh_quality(&padded).unwrap(), original);
    assert!(original.is_watertight);
}

#[test]
fn repeated_nonadjacent_vertices_preserve_distinct_cycles_and_their_shared_vertex_defect() {
    let mut part = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
        ]
        .into(),
    );
    part.indices = Some(vec![0, 1, 2, 0, 4, 3]);
    part.polygon_face_sizes = Some(vec![6]);
    let report = analyze_mesh_quality(&LogicalMesh::new(vec![part])).unwrap();
    assert_eq!(report.triangle_count, 2);
    assert_eq!(report.surface_area, 1.0);
    assert_eq!(report.boundary_edges, 6);
    assert_eq!(report.non_manifold_vertices, 1);
}

#[test]
fn distant_shells_keep_their_local_precision_independent_of_order() {
    let near = cube(true, false, 0.0).primitives.pop().unwrap();
    let mut distant = near.clone();
    distant.positions = CUBE
        .map(|[x, y, z]| [2.0f64.powi(54) + 4.0 * x, y, z])
        .to_vec()
        .into();
    for order in [[distant.clone(), near.clone()], [near, distant]] {
        let report = analyze_mesh_quality(&LogicalMesh::new(order.to_vec())).unwrap();
        assert!(report.is_watertight, "{report:?}");
        assert_eq!(report.surface_area, 24.0);
        assert_eq!(report.signed_volume, 5.0);
    }
}

#[test]
fn an_inverted_face_reports_winding_conflicts_on_a_watertight_shell() {
    let mut mesh = cube(true, false, 0.0);
    mesh.primitives[0].indices.as_mut().unwrap()[..4].reverse();
    let report = analyze_mesh_quality(&mesh).unwrap();
    assert!(report.is_watertight);
    assert_eq!(report.inconsistent_winding_edges, 4);
}

#[test]
fn concave_polygon_area_and_triangle_strip_winding_are_preserved() {
    let mut part = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0_f32, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 3.0, 0.0],
            [2.0, 3.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
        ]
        .into(),
    );
    part.polygon_face_sizes = Some(vec![8]);
    let report = analyze_mesh_quality(&LogicalMesh::new(vec![part])).unwrap();
    assert_eq!(report.surface_area, 7.0);
    assert_eq!(report.triangle_count, 6);
    assert_eq!(report.boundary_edges, 8);
    assert_eq!(report.non_manifold_vertices, 0);

    for (topology, rows) in [
        (TopologyKind::TriangleStrip, [0, 1, 3, 2]),
        (TopologyKind::TriangleFan, [0, 1, 2, 3]),
    ] {
        let square = Primitive::new(topology, rows.map(|row| CUBE[row]).to_vec().into());
        let report = analyze_mesh_quality(&LogicalMesh::new(vec![square])).unwrap();
        assert_eq!(report.surface_area, 1.0);
        assert_eq!(report.boundary_edges, 4);
        assert_eq!(report.non_manifold_vertices, 0);
    }
}

#[test]
fn a_bow_tie_vertex_three_face_edge_duplicate_and_collapse_are_counted() {
    let p = |indices: &[u32]| {
        let mut primitive = Primitive::new(TopologyKind::Triangles, CUBE.to_vec().into());
        primitive.indices = Some(indices.to_vec());
        analyze_mesh_quality(&LogicalMesh::new(vec![primitive])).unwrap()
    };
    let bow_tie = p(&[0, 1, 2, 0, 3, 4]);
    assert_eq!(bow_tie.boundary_edges, 6);
    assert_eq!(bow_tie.non_manifold_edges, 0);
    assert_eq!(bow_tie.non_manifold_vertices, 1);
    let three_faces = p(&[0, 1, 2, 1, 0, 4, 0, 1, 3]);
    assert_eq!(three_faces.non_manifold_edges, 1);
    assert_eq!(three_faces.non_manifold_vertices, 2);
    let defects = p(&[0, 1, 2, 2, 1, 0, 1, 1, 2]);
    assert_eq!(defects.duplicate_triangles, 1);
    assert_eq!(defects.degenerate_triangles, 1);
    assert!(!defects.is_watertight);
}

#[test]
fn scene_quality_counts_placements_and_preserves_precision_under_large_translation() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(cube(true, false, 0.0));
    let mut root = Node::new();
    root.transform = AuthoredTransform::Trs {
        translation: Vec3::new(1e25, 1e25, 1e25),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(2.0, 3.0, 4.0),
    };
    let node = scene.add_root_node(root);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    let report = analyze_scene_quality(&scene).unwrap();
    assert_eq!(report.vertex_count, 16);
    assert_eq!(report.triangle_count, 24);
    assert_eq!(report.surface_area, 104.0);
    assert_eq!(report.signed_volume, 48.0);
    assert!(report.is_watertight);
}

#[test]
fn scene_quality_honors_cancellation() {
    let mut scene = Scene::new();
    scene.add_mesh(cube(true, false, 0.0));
    let cancellation = CancellationToken::new();
    let report = analyze_scene_quality_with_cancellation(&scene, Some(&cancellation)).unwrap();
    assert_eq!(report, analyze_scene_quality(&scene).unwrap());
    cancellation.cancel();
    assert!(matches!(
        analyze_scene_quality_with_cancellation(&scene, Some(&cancellation)),
        Err(EvalError::Cancelled)
    ));
}

#[test]
fn polygon_boundary_with_a_collinear_vertex_is_not_a_degenerate_face() {
    let mut part = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0, 0.0, 0.0],
            [0.5, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]
        .into(),
    );
    part.polygon_face_sizes = Some(vec![5]);
    let report = analyze_mesh_quality(&LogicalMesh::new(vec![part])).unwrap();
    assert_eq!(report.degenerate_triangles, 0);
    assert_eq!(report.boundary_edges, 5);
    assert_eq!(report.surface_area, 1.0);
}

fn revolution(profile: &[(f64, f64)], closed_profile: bool) -> LogicalMesh {
    const SEGMENTS: u32 = 96;
    let mut points = Vec::new();
    let mut rings = Vec::new();
    for &(radius, height) in profile {
        let start = points.len() as u32;
        if radius == 0.0 {
            points.push([0.0, 0.0, height]);
            rings.push(vec![start; SEGMENTS as usize]);
        } else {
            for segment in 0..SEGMENTS {
                let angle = f64::from(segment) * std::f64::consts::TAU / f64::from(SEGMENTS);
                let (sin, cos) = angle.sin_cos();
                points.push([radius * cos, radius * sin, height]);
            }
            rings.push((start..start + SEGMENTS).collect::<Vec<_>>());
        }
    }
    let mut triangles = Vec::new();
    for row in 0..(rings.len() - usize::from(!closed_profile)) {
        let lower = &rings[row];
        let upper = &rings[(row + 1) % rings.len()];
        for segment in 0..SEGMENTS as usize {
            let next = (segment + 1) % SEGMENTS as usize;
            if lower[segment] != lower[next] {
                triangles.extend([lower[segment], lower[next], upper[next]]);
            }
            if upper[segment] != upper[next] {
                triangles.extend([lower[segment], upper[next], upper[segment]]);
            }
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.into());
    primitive.indices = Some(triangles);
    LogicalMesh::new(vec![primitive])
}

#[test]
fn sphere_and_torus_measurements_match_their_analytic_limits() {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    let mut meridian = vec![(0.0, -1.0)];
    for step in 1..64 {
        let angle = f64::from(step) * PI / 64.0 - FRAC_PI_2;
        meridian.push((angle.cos(), angle.sin()));
    }
    meridian.push((0.0, 1.0));
    let ring: Vec<_> = (0..64)
        .map(|step| {
            let angle = f64::from(step) * TAU / 64.0;
            (2.0 + 0.5 * angle.cos(), 0.5 * angle.sin())
        })
        .collect();

    for (mesh, area, volume) in [
        (revolution(&meridian, false), 4.0 * PI, 4.0 * PI / 3.0),
        (revolution(&ring, true), 4.0 * PI * PI, PI * PI),
    ] {
        let report = analyze_mesh_quality(&mesh).unwrap();
        assert!(report.is_watertight, "{report:?}");
        assert!(
            (report.surface_area / area - 1.0).abs() < 0.004,
            "{report:?}"
        );
        assert!(
            (report.signed_volume / volume - 1.0).abs() < 0.004,
            "{report:?}"
        );
    }
}
