use baozi_core::{Primitive, TopologyKind};
use baozi_eval::{
    EvalError,
    meshlets::{Meshlet, MeshletConfig, MeshletMesh, build_meshlets},
};

fn source_triangles(mesh: &MeshletMesh, meshlet: &Meshlet) -> Vec<[u32; 3]> {
    let vertex_start = meshlet.vertex_offset as usize;
    let triangle_start = meshlet.triangle_offset as usize;
    mesh.triangles[triangle_start..triangle_start + meshlet.triangle_count as usize]
        .iter()
        .map(|triangle| triangle.map(|index| mesh.vertices[vertex_start + usize::from(index)]))
        .collect()
}

#[test]
fn local_triangle_indices_resolve_to_the_original_winding() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.indices = Some(vec![2, 0, 1]);

    let result = build_meshlets(&primitive, MeshletConfig::default()).unwrap();
    let [meshlet] = result.meshlets.as_slice() else {
        panic!("one triangle should produce one meshlet");
    };
    assert_eq!(meshlet.vertex_count, 3);
    assert_eq!(meshlet.triangle_count, 1);
    assert_eq!(source_triangles(&result, meshlet), [[2, 0, 1]]);
}

#[test]
fn cone_weight_prefers_an_aligned_neighbor_over_a_closer_backface() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -0.25, 0.0],
            [0.0, 8.0, 0.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 1, 3, 0, 1, 4]);
    let config = MeshletConfig::default()
        .with_max_vertices(4)
        .with_max_triangles(2)
        .with_cone_weight(0.0);
    let by_distance = build_meshlets(&primitive, config).unwrap();
    assert_eq!(
        source_triangles(&by_distance, &by_distance.meshlets[0]),
        [[0, 1, 2], [0, 1, 3]]
    );

    let config = config.with_cone_weight(1.0);
    let by_normal = build_meshlets(&primitive, config).unwrap();
    assert_eq!(
        source_triangles(&by_normal, &by_normal.meshlets[0]),
        [[0, 1, 2], [0, 1, 4]]
    );
}

fn difference(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn norm([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

fn face_normal([a, b, c]: [[f64; 3]; 3]) -> [f64; 3] {
    let [x, y, z] = difference(b, a);
    let [u, v, w] = difference(c, a);
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

#[test]
fn rounded_bounds_cover_the_source_box_and_never_cull_a_front_face() {
    let base = 16_777_216.0;
    let faces = [
        [[base, 0.0, 0.0], [base + 2.0, 0.0, 0.0], [base, 2.0, 0.0]],
        [[base, 0.0, 4.0], [base + 2.0, 0.0, 4.0], [base, 2.0, 5.0]],
        [
            [base + 1.0, 1.0, 1.0],
            [base + 2.0, 1.0, 2.0],
            [base + 1.0, 2.0, 1.0],
        ],
    ];
    let positions: Vec<_> = faces.into_iter().flatten().collect();
    let primitive = Primitive::new(TopologyKind::Triangles, positions.clone().into());
    let mesh = build_meshlets(&primitive, MeshletConfig::default()).unwrap();
    let [bounds] = mesh.bounds.as_slice() else {
        panic!("these three triangles should share one bounds row");
    };
    let center = bounds.center.map(f64::from);
    let radius = f64::from(bounds.radius);
    for axis in 0..3 {
        let min = positions
            .iter()
            .map(|point| point[axis])
            .fold(f64::INFINITY, f64::min);
        let max = positions
            .iter()
            .map(|point| point[axis])
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(center[axis] - radius <= min && center[axis] + radius >= max);
    }
    assert!(
        positions
            .iter()
            .all(|&p| norm(difference(p, center)) <= radius)
    );

    let axis = bounds.cone_axis.map(f64::from);
    let apex = bounds.cone_apex.map(f64::from);
    let cutoff = f64::from(bounds.cone_cutoff);
    assert!(cutoff < 1.0);
    let normals = faces.map(face_normal);
    assert!(
        faces
            .iter()
            .zip(normals)
            .all(|(face, normal)| dot(difference(apex, face[0]), normal) <= 0.0)
    );

    let mut perspective_rejections = 0;
    let mut orthographic_rejections = 0;
    for x in -8..=8 {
        for y in -8..=8 {
            for z in -8..=8 {
                let view = [f64::from(x), f64::from(y), f64::from(z)];
                if dot(view, axis) > cutoff * norm(view) {
                    orthographic_rejections += 1;
                    assert!(normals.iter().all(|&normal| dot(normal, view) >= 0.0));
                }
                let camera = [base + view[0], view[1], view[2]];
                let toward_apex = difference(apex, camera);
                if dot(toward_apex, axis) > cutoff * norm(toward_apex) {
                    perspective_rejections += 1;
                    assert!(
                        faces.iter().zip(normals).all(|(face, normal)| {
                            dot(difference(camera, face[0]), normal) <= 0.0
                        })
                    );
                }
            }
        }
    }
    assert!(perspective_rejections > 0 && orthographic_rejections > 0);
}

fn assert_partition(mesh: &MeshletMesh, config: MeshletConfig, mut expected: Vec<[u32; 3]>) {
    let mut actual = Vec::new();
    let mut vertex_offset = 0;
    let mut triangle_offset = 0;
    assert_eq!(mesh.meshlets.len(), mesh.bounds.len());
    for meshlet in &mesh.meshlets {
        assert_eq!(meshlet.vertex_offset as usize, vertex_offset);
        assert_eq!(meshlet.triangle_offset as usize, triangle_offset);
        let vertex_count = meshlet.vertex_count as usize;
        let triangle_count = meshlet.triangle_count as usize;
        assert!((1..=config.max_vertices).contains(&vertex_count));
        assert!((1..=config.max_triangles).contains(&triangle_count));

        let mut vertices = mesh.vertices[vertex_offset..vertex_offset + vertex_count].to_vec();
        vertices.sort_unstable();
        vertices.dedup();
        assert_eq!(vertices.len(), vertex_count);
        let mut used = vec![false; vertex_count];
        for &triangle in &mesh.triangles[triangle_offset..triangle_offset + triangle_count] {
            for local in triangle {
                used[usize::from(local)] = true;
            }
        }
        assert!(used.into_iter().all(|used| used));

        actual.extend(source_triangles(mesh, meshlet));
        vertex_offset += vertex_count;
        triangle_offset += triangle_count;
    }
    assert_eq!(vertex_offset, mesh.vertices.len());
    assert_eq!(triangle_offset, mesh.triangles.len());
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn lists_strips_and_fans_preserve_the_oriented_triangle_multiset() {
    let positions = vec![
        [0.0_f32, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
    ];
    use TopologyKind::{TriangleFan, TriangleStrip, Triangles};
    let cases = [
        (Triangles, None, vec![[0, 1, 2], [3, 4, 5]]),
        (
            Triangles,
            Some(vec![0, 1, 2, 1, 2, 4, 0, 1, 2, 3, 3, 5]),
            vec![[0, 1, 2], [1, 2, 4], [0, 1, 2], [3, 3, 5]],
        ),
        (
            TriangleStrip,
            None,
            vec![[0, 1, 2], [2, 1, 3], [2, 3, 4], [4, 3, 5]],
        ),
        (
            TriangleStrip,
            Some(vec![3, 0, 4, 4, 2, 1]),
            vec![[3, 0, 4], [4, 0, 4], [4, 4, 2], [2, 4, 1]],
        ),
        (
            TriangleFan,
            None,
            vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 5]],
        ),
        (
            TriangleFan,
            Some(vec![3, 0, 4, 5, 2, 1]),
            vec![[3, 0, 4], [3, 4, 5], [3, 5, 2], [3, 2, 1]],
        ),
    ];
    let config = MeshletConfig::default()
        .with_max_vertices(4)
        .with_max_triangles(2);
    for (topology, indices, expected) in cases {
        let mut primitive = Primitive::new(topology, positions.clone().into());
        primitive.indices = indices;
        assert_partition(
            &build_meshlets(&primitive, config).unwrap(),
            config,
            expected,
        );
    }
}

#[test]
fn default_limits_split_on_vertices_and_triangles_independently() {
    let config = MeshletConfig::default();
    assert_eq!((config.max_vertices, config.max_triangles), (64, 124));
    let positions = (0_u32..66)
        .map(|i| [f64::from(i / 3), f64::from(i % 3), 0.0])
        .collect::<Vec<_>>();
    let separate = Primitive::new(TopologyKind::Triangles, positions.into());
    let mesh = build_meshlets(&separate, config).unwrap();
    assert_eq!(mesh.meshlets.len(), 2);
    assert_partition(
        &mesh,
        config,
        (0..22).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(),
    );

    let mut reused = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    reused.indices = Some([0, 1, 2].repeat(125));
    let mesh = build_meshlets(&reused, config).unwrap();
    assert_eq!(mesh.meshlets.len(), 2);
    assert_partition(&mesh, config, vec![[0, 1, 2]; 125]);
}

#[test]
fn the_full_byte_index_range_is_repeatable_across_threads() {
    let positions = (0_u32..256)
        .map(|i| [f64::from(i), f64::from(i % 7), 0.0])
        .collect::<Vec<_>>();
    let source = Primitive::new(TopologyKind::TriangleFan, positions.into());
    let config = MeshletConfig::default()
        .with_max_vertices(256)
        .with_max_triangles(254)
        .with_cone_weight(0.75);
    let mesh = std::thread::scope(|scope| {
        let worker = scope.spawn(|| build_meshlets(&source, config).unwrap());
        let mesh = build_meshlets(&source, config).unwrap();
        assert_eq!(mesh, worker.join().unwrap());
        mesh
    });
    assert_eq!(mesh.meshlets.len(), 1);
    assert!(
        mesh.triangles
            .iter()
            .any(|triangle| triangle.contains(&u8::MAX))
    );
    assert_partition(&mesh, config, (1..255).map(|i| [0, i, i + 1]).collect());
}

#[test]
fn cones_remain_useful_for_planar_and_tiny_well_conditioned_faces() {
    for scale in [1.0, 1e-230] {
        let source = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f64; 3], [scale, 0.0, 0.0], [0.0, scale, scale]].into(),
        );
        let mesh = build_meshlets(&source, MeshletConfig::default()).unwrap();
        let bounds = mesh.bounds[0];
        let axis = bounds.cone_axis.map(f64::from);
        assert!(bounds.radius > 0.0);
        assert!(bounds.cone_cutoff < 1e-5);
        assert!(dot(axis, [0.0, -1.0, 1.0]) > 1.4);
        let apex = bounds.cone_apex.map(f64::from);
        assert!(dot(apex, [0.0, -1.0, 1.0]) <= 0.0);
    }
}

#[test]
fn plane_between_f32_rows_keeps_the_rounded_apex_behind_it() {
    let plane = 1.0 + 3.0 * 2.0_f64.powi(-25);
    assert!(f64::from(plane as f32) > plane);
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, plane], [1.0, 0.0, plane], [0.0, 1.0, plane]].into(),
    );
    let mesh = build_meshlets(&primitive, MeshletConfig::default()).unwrap();
    let bounds = mesh.bounds[0];
    assert!(bounds.cone_cutoff < 1e-5);
    assert!(f64::from(bounds.cone_apex[2]) <= plane);
}

#[test]
fn ambiguous_or_degenerate_cones_keep_the_sphere_and_open_the_cone() {
    let beyond_f32 = (-f64::from(f32::MAX)).next_down();
    let cases = [
        vec![[1.0_f64, 2.0, 3.0]; 3],
        vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1e-12, 0.0]],
        vec![
            [0.0, 0.0, beyond_f32],
            [1.0, 0.0, beyond_f32],
            [0.0, 1.0, beyond_f32],
        ],
        vec![
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0; 3],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
        ],
        vec![
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0; 3],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.05],
        ],
        vec![
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1000.0, 0.0, 0.0],
            [2000.0, 0.0, 0.0],
            [3000.0, 0.0, 0.0],
        ],
    ];
    for positions in cases {
        let primitive = Primitive::new(TopologyKind::Triangles, positions.clone().into());
        let mesh = build_meshlets(&primitive, MeshletConfig::default()).unwrap();
        let [bounds] = mesh.bounds.as_slice() else {
            panic!("expected one meshlet");
        };
        assert_eq!(bounds.cone_cutoff, 1.0);
        assert_eq!(bounds.cone_axis, [0.0; 3]);
        assert_eq!(bounds.cone_apex, bounds.center);
        let center = bounds.center.map(f64::from);
        assert!(
            positions
                .iter()
                .all(|&point| norm(difference(point, center)) <= f64::from(bounds.radius))
        );
    }
}

#[test]
fn handles_empty_streams_and_checked_input() {
    let config = MeshletConfig::default();
    let mut primitive = Primitive::default();
    assert_eq!(
        build_meshlets(&primitive, config).unwrap(),
        MeshletMesh::default()
    );
    primitive.positions = vec![[f32::NAN; 3]; 3].into();
    primitive.indices = Some(Vec::new());
    assert_eq!(
        build_meshlets(&primitive, config).unwrap(),
        MeshletMesh::default()
    );

    for invalid in [
        config.with_max_vertices(2),
        config.with_max_vertices(257),
        config.with_max_triangles(0),
        config.with_cone_weight(f32::NAN),
        config.with_cone_weight(1.5),
    ] {
        assert!(matches!(
            build_meshlets(&primitive, invalid),
            Err(EvalError::InvalidData(_))
        ));
    }

    primitive.topology = TopologyKind::Polygons;
    assert!(
        matches!(build_meshlets(&primitive, config), Err(EvalError::Unsupported(message)) if message.contains("Triangulate"))
    );
    primitive.topology = TopologyKind::Lines;
    assert!(matches!(
        build_meshlets(&primitive, config),
        Err(EvalError::Unsupported(_))
    ));
    for topology in [
        TopologyKind::Triangles,
        TopologyKind::TriangleStrip,
        TopologyKind::TriangleFan,
    ] {
        primitive.topology = topology;
        primitive.indices = Some(vec![0, 1]);
        assert!(matches!(
            build_meshlets(&primitive, config),
            Err(EvalError::InvalidData(_))
        ));
    }

    primitive.topology = TopologyKind::Triangles;
    primitive.indices = Some(vec![3, 1, 2]);
    assert!(matches!(
        build_meshlets(&primitive, config),
        Err(EvalError::InvalidData(_))
    ));
    primitive.indices = Some(vec![0, 1, 2]);
    assert!(matches!(
        build_meshlets(&primitive, config),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn sphere_detects_bounds_outside_gpu_range_without_overflowing_on_the_limit() {
    let max = f64::from(f32::MAX);
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-max, 0.0, 0.0], [max, 0.0, 0.0], [0.0; 3]].into(),
    );
    let config = MeshletConfig::default();
    let mesh = build_meshlets(&primitive, config).unwrap();
    assert_eq!(mesh.bounds[0].center, [0.0; 3]);
    assert_eq!(mesh.bounds[0].radius, f32::MAX);

    primitive.positions = vec![[-max, 0.0, 0.0], [max, 0.0, 0.0], [0.0, max, 0.0]].into();
    let mesh = build_meshlets(&primitive, config).unwrap();
    assert_eq!(mesh.bounds[0].radius, f32::MAX);
    assert_eq!(mesh.bounds[0].center, [0.0; 3]);

    // An acute triangle whose box center and all axis-extrema midpoints need a radius > MAX.
    primitive.positions = vec![
        [max, 0.0, 0.0],
        [-0.6 * max, 0.79 * max, 0.0],
        [-0.6 * max, -0.79 * max, 0.0],
    ]
    .into();
    let mesh = build_meshlets(&primitive, config).unwrap();
    assert_eq!(mesh.bounds[0].center, [0.0; 3]);
    assert_eq!(mesh.bounds[0].radius, f32::MAX);

    // Translating the acute triangle can also rule out the origin as a candidate.
    let points: Vec<_> = primitive
        .positions
        .as_f64()
        .unwrap()
        .iter()
        .map(|&[x, y, z]| [x, y + 0.3 * max, z])
        .collect();
    primitive.positions = points.clone().into();
    let bounds = build_meshlets(&primitive, config).unwrap().bounds[0];
    let [x, y, z] = bounds.center.map(f64::from);
    assert!(bounds.radius.is_finite());
    for [a, b, c] in points {
        assert!((a - x).hypot(b - y).hypot(c - z) <= f64::from(bounds.radius));
    }

    primitive.positions = vec![[-max, -max, 0.0], [max, max, 0.0], [0.0; 3]].into();
    assert!(matches!(
        build_meshlets(&primitive, config),
        Err(EvalError::NonFinite(_))
    ));
    primitive.positions = vec![[f64::MAX, 0.0, 0.0]; 3].into();
    assert!(matches!(
        build_meshlets(&primitive, config),
        Err(EvalError::NonFinite(_))
    ));
}
