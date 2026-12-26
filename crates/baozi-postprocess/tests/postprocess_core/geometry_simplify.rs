//! Public API acceptance tests for endpoint-constrained mesh simplification.

use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    AttributeDomain, InfluenceRows, LogicalMesh, Mat4, Material, MeshId, MorphDelta,
    MorphTargetDeltas, MorphTargetInfo, Node, Positions, Primitive, Scene, Skin, TexcoordChannel,
    TexcoordValues, TopologyKind, TypedAttribute, Vec3,
};
use baozi_postprocess::{
    CancellationToken, PassContext, Pipeline, PostProcessDiagnostic, PostProcessDiagnosticSubject,
    PostProcessErrorKind, PostProcessFlags, PostProcessPass, PostProcessProgress, SimplifyMesh,
};

const GRID_CELLS: u32 = 8;
const OPEN_BORDERS_WITH_SEAMS: SimplifyMesh = SimplifyMesh::new(0.5).with_lock_borders(false);
type PositionEdge = [[u64; 3]; 2];

fn indexed_triangles(positions: Positions, indices: Vec<u32>) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions);
    primitive.indices = Some(indices);
    primitive
}

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn simplify(scene: &mut Scene, pass: SimplifyMesh) -> Vec<PostProcessDiagnostic> {
    scene.validate().expect("valid fixture");
    let warnings = Pipeline::new().with_simplify(pass).run(scene).unwrap();
    scene.validate().expect("valid simplified scene");
    warnings
}

fn grid<T>(cells: u32, point: impl Fn(u32, u32) -> [T; 3]) -> Primitive
where
    Positions: From<Vec<[T; 3]>>,
{
    let stride = cells + 1;
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for y in 0..stride {
        for x in 0..stride {
            positions.push(point(x, y));
            if x < cells && y < cells {
                let a = y * stride + x;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend([a, b, d, a, d, c]);
            }
        }
    }
    indexed_triangles(positions.into(), indices)
}

fn flat_patch(x_offset: f32) -> Primitive {
    grid(GRID_CELLS, |x, y| [x as f32 + x_offset, y as f32, 0.0])
}

fn draws_with_shared_positions(gap: u32) -> Vec<Primitive> {
    let cells = 2 * GRID_CELLS + gap;
    let source = grid(cells, |x, y| [x as f32 - GRID_CELLS as f32, y as f32, 0.0]);
    let indices = source.indices.as_deref().unwrap();
    [0, GRID_CELLS + gap]
        .into_iter()
        .map(|first_cell| {
            let start = (6 * first_cell) as usize;
            let end = (6 * (first_cell + GRID_CELLS)) as usize;
            let draw_indices = indices
                .chunks_exact((6 * cells) as usize)
                .flat_map(|row| row[start..end].iter().copied())
                .collect();
            indexed_triangles(source.positions.clone(), draw_indices)
        })
        .collect()
}

fn subdivided_sphere() -> Primitive {
    let mut positions = vec![
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let mut faces: Vec<_> = (0..4_u32)
        .flat_map(|a| {
            let b = (a + 1) % 4;
            [[a, b, 4], [b, a, 5]]
        })
        .collect();
    for _ in 0..3 {
        let mut midpoints = BTreeMap::new();
        faces = faces
            .into_iter()
            .flat_map(|[a, b, c]| {
                let mut midpoint = |a: u32, b: u32| {
                    *midpoints.entry((a.min(b), a.max(b))).or_insert_with(|| {
                        let point =
                            Vec3::from(positions[a as usize]) + positions[b as usize].into();
                        let index = positions.len() as u32;
                        positions.push(point.normalize_or_zero().to_array());
                        index
                    })
                };
                let ab = midpoint(a, b);
                let bc = midpoint(b, c);
                let ca = midpoint(c, a);
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    indexed_triangles(
        Positions::F32(positions),
        faces.into_iter().flatten().collect(),
    )
}

fn triangles(primitive: &Primitive) -> impl Iterator<Item = [usize; 3]> + '_ {
    (0..primitive.face_count())
        .map(|face| std::array::from_fn(|corner| primitive.vertex_index(face * 3 + corner)))
}

fn edge_incidence(primitive: &Primitive) -> BTreeMap<[usize; 2], [usize; 2]> {
    let mut counts = BTreeMap::<_, [usize; 2]>::new();
    for [a, b, c] in triangles(primitive) {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            assert_ne!(from, to, "triangle has a repeated vertex");
            let direction = usize::from(from > to);
            counts.entry([from.min(to), from.max(to)]).or_default()[direction] += 1;
        }
    }
    counts
}

fn position_edge(primitive: &Primitive, edge: [usize; 2]) -> PositionEdge {
    let mut edge = edge.map(|vertex| primitive.positions.get_f64(vertex).map(f64::to_bits));
    edge.sort_unstable();
    edge
}

fn border_edges(primitive: &Primitive) -> Vec<PositionEdge> {
    let mut edges: Vec<_> = edge_incidence(primitive)
        .into_iter()
        .filter(|(_, [forward, backward])| forward + backward == 1)
        .map(|(edge, _)| position_edge(primitive, edge))
        .collect();
    edges.sort_unstable();
    edges
}

fn seam_edges(primitive: &Primitive) -> Vec<(PositionEdge, usize)> {
    let mut edges: Vec<_> = edge_incidence(primitive)
        .into_iter()
        .filter(|(edge, _)| {
            edge.iter()
                .all(|&v| primitive.positions.get_f64(v)[0] == 0.0)
        })
        .map(|(edge, [forward, backward])| (position_edge(primitive, edge), forward + backward))
        .collect();
    edges.sort_unstable();
    edges
}

fn triangle_is_left(primitive: &Primitive, triangle: [usize; 3]) -> bool {
    let x = triangle.map(|vertex| primitive.positions.get_f64(vertex)[0]);
    let left = x.iter().any(|&value| value < 0.0);
    let right = x.iter().any(|&value| value > 0.0);
    assert_ne!(left, right, "triangle crosses or lies on the seam: {x:?}");
    left
}

#[test]
fn halves_a_closed_sphere_without_open_edges_or_inverted_faces() {
    let source = subdivided_sphere();
    let endpoints: BTreeSet<_> = source
        .positions
        .as_f32()
        .unwrap()
        .iter()
        .map(|point| point.map(f32::to_bits))
        .collect();
    let original_faces = source.face_count();
    let mut scene = scene_with(vec![source]);
    scene.validate().unwrap();
    Pipeline::new()
        .with_simplify_ratio(0.5)
        .run(&mut scene)
        .unwrap();
    scene.validate().unwrap();

    let mesh = &scene.meshes[0].primitives[0];
    assert_eq!(mesh.topology, TopologyKind::Triangles);
    assert!(
        mesh.face_count() * 2 <= original_faces,
        "{} -> {} triangles",
        original_faces,
        mesh.face_count()
    );
    let edges = edge_incidence(mesh);
    for (edge, degree) in &edges {
        assert_eq!(
            *degree,
            [1, 1],
            "edge {edge:?} must have two oppositely wound faces"
        );
    }
    let used: BTreeSet<_> = triangles(mesh).flatten().collect();
    assert_eq!(used.len(), mesh.positions.len(), "output must be compact");
    assert_eq!(
        used.len() + mesh.face_count(),
        edges.len() + 2,
        "Euler characteristic changed"
    );
    for point in mesh.positions.as_f32().unwrap() {
        assert!(
            endpoints.contains(&point.map(f32::to_bits)),
            "new endpoint {point:?}"
        );
    }
    for triangle in triangles(mesh) {
        let [a, b, c] = triangle.map(|vertex| Vec3::from(mesh.positions.get_f32(vertex)));
        assert!(
            (b - a).cross(c - a).dot(a + b + c) > 0.0,
            "inward or degenerate face {triangle:?}"
        );
    }
}

#[test]
fn keeps_split_uv_charts_and_their_boundary_segments() {
    let left = flat_patch(-(GRID_CELLS as f32));
    let right = flat_patch(0.0);
    let mut positions = left.positions.as_f32().unwrap().to_vec();
    let left_count = positions.len();
    positions.extend_from_slice(right.positions.as_f32().unwrap());
    let mut indices = left.indices.unwrap();
    indices.extend(
        right
            .indices
            .unwrap()
            .into_iter()
            .map(|i| i + left_count as u32),
    );
    let uv = |[x, y, _]: [f32; 3], left: bool| {
        let width = GRID_CELLS as f32;
        let offset = if left { 1.0 } else { 0.0 };
        [x / width + offset, y / width]
    };
    let uvs = positions
        .iter()
        .enumerate()
        .map(|(index, &point)| uv(point, index < left_count))
        .collect();
    let mut primitive = indexed_triangles(Positions::F32(positions), indices);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    let seam = seam_edges(&primitive);
    assert_eq!(seam.len(), 2 * GRID_CELLS as usize);
    assert!(seam.iter().all(|&(_, degree)| degree == 1));
    let original_faces = primitive.face_count();
    let mut scene = scene_with(vec![primitive]);
    simplify(&mut scene, OPEN_BORDERS_WITH_SEAMS);

    let output = &scene.meshes[0].primitives[0];
    assert!(output.face_count() < original_faces);
    assert_eq!(seam_edges(output), seam);
    let channel = &output.texcoords[0];
    assert_eq!(channel.domain, AttributeDomain::Vertex);
    let TexcoordValues::Vec2(values) = &channel.values else {
        panic!("expected two-component UVs")
    };
    for triangle in triangles(output) {
        let left = triangle_is_left(output, triangle);
        for vertex in triangle {
            assert_eq!(values[vertex], uv(output.positions.get_f32(vertex), left));
        }
    }
}

#[test]
fn keeps_an_authored_hard_normal_seam_on_shared_geometry() {
    let mut primitive = grid(GRID_CELLS * 2, |x, y| {
        let x = x as f32 - GRID_CELLS as f32;
        [x, y as f32, x.max(0.0)]
    });
    let normal = |left| {
        let diagonal = std::f32::consts::FRAC_1_SQRT_2;
        if left {
            [0.0, 0.0, 1.0]
        } else {
            [-diagonal, 0.0, diagonal]
        }
    };
    let normals = triangles(&primitive)
        .flat_map(|triangle| [normal(triangle_is_left(&primitive, triangle)); 3])
        .collect();
    primitive.normals = Some(TypedAttribute::new(AttributeDomain::Corner, normals));
    let seam = seam_edges(&primitive);
    assert_eq!(seam.len(), 2 * GRID_CELLS as usize);
    assert!(seam.iter().all(|&(_, degree)| degree == 2));
    let original_faces = primitive.face_count();
    let mut scene = scene_with(vec![primitive]);
    simplify(&mut scene, OPEN_BORDERS_WITH_SEAMS);

    let output = &scene.meshes[0].primitives[0];
    assert!(output.face_count() < original_faces);
    assert_eq!(seam_edges(output), seam);
    let normals = output.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Corner);
    for (triangle, authored) in triangles(output).zip(normals.values.as_chunks::<3>().0) {
        assert_eq!(*authored, [normal(triangle_is_left(output, triangle)); 3]);
    }
}

#[test]
fn simplifies_disjoint_draws_with_a_shared_position_table() {
    let mut scene = scene_with(draws_with_shared_positions(1));
    let original_faces = scene.meshes[0].primitives[0].face_count();

    simplify(&mut scene, OPEN_BORDERS_WITH_SEAMS);

    for output in &scene.meshes[0].primitives {
        assert!(output.face_count() < original_faces);
    }
}

#[test]
fn keeps_a_material_boundary_when_both_draws_reference_the_same_vertices() {
    let mut scene = scene_with(draws_with_shared_positions(0));
    let mut emissive = Material::default();
    emissive.emissive = [1.0, 0.0, 0.0];
    let materials = [
        scene.add_material(Material::default()),
        scene.add_material(emissive),
    ];
    let originals = &mut scene.meshes[0].primitives;
    for (primitive, material) in originals.iter_mut().zip(materials) {
        primitive.material = Some(material);
    }
    let seam = seam_edges(&originals[0]);
    assert_eq!(seam.len(), (2 * GRID_CELLS) as usize);
    assert_eq!(seam_edges(&originals[1]), seam);
    let original_faces = originals[0].face_count();
    simplify(&mut scene, OPEN_BORDERS_WITH_SEAMS);

    let outputs = &scene.meshes[0].primitives;
    assert_eq!(outputs.len(), 2);
    for material in materials {
        let output = outputs
            .iter()
            .find(|primitive| primitive.material == Some(material))
            .unwrap();
        assert!(output.face_count() < original_faces);
        assert_eq!(seam_edges(output), seam, "material {material:?}");
    }
}

#[test]
fn keeps_skin_rows_and_joint_discontinuities_with_seam_preservation_disabled() {
    let mut primitive = flat_patch(0.0);
    let joint_for = |x| u32::from(x > f64::from(GRID_CELLS / 2));
    let joints = (0..primitive.positions.len())
        .map(|vertex| joint_for(primitive.positions.get_f64(vertex)[0]))
        .collect();
    let vertex_count = primitive.positions.len();
    primitive.influences = Some(InfluenceRows::new(
        (0..=vertex_count as u32).collect(),
        joints,
        vec![1.0; vertex_count],
    ));
    let joint_boundary = |primitive: &Primitive| -> BTreeSet<_> {
        edge_incidence(primitive)
            .into_keys()
            .filter(|edge| {
                let [a, b] = edge.map(|vertex| joint_for(primitive.positions.get_f64(vertex)[0]));
                a != b
            })
            .map(|edge| position_edge(primitive, edge))
            .collect()
    };
    let boundary = joint_boundary(&primitive);
    assert!(!boundary.is_empty());
    let original_faces = primitive.face_count();
    let mut scene = scene_with(vec![primitive]);
    let root = scene.add_root_node(Node::new());
    let joints = (0..2)
        .map(|_| scene.add_child_node(root, Node::new()).unwrap())
        .collect();
    let skin = scene.add_skin(Skin::new(joints, vec![Mat4::IDENTITY; 2]));
    let instance = scene.add_mesh_instance(root, MeshId(0)).unwrap();
    scene[instance].skin = Some(skin);
    simplify(
        &mut scene,
        OPEN_BORDERS_WITH_SEAMS.with_preserve_seams(false),
    );

    let output = &scene.meshes[0].primitives[0];
    assert!(output.face_count() < original_faces);
    assert_eq!(joint_boundary(output), boundary);
    let rows = output.influences.as_ref().unwrap();
    for vertex in 0..output.positions.len() {
        let (joints, weights) = rows.row(vertex).unwrap();
        assert_eq!(joints, [joint_for(output.positions.get_f64(vertex)[0])]);
        assert_eq!(weights, [1.0]);
    }
    assert_eq!(scene[instance].skin, Some(skin));
}

#[test]
fn reports_morph_and_non_triangle_skips_and_reduces_static_triangles() {
    let mut morphed = flat_patch(0.0);
    morphed
        .morph_deltas
        .push(
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                indices: vec![0, 5],
                values: vec![[0.0, 0.0, 0.25], [0.0, 0.0, 0.5]],
            })),
        );
    let mut scene = scene_with(vec![morphed]);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.75);
    let original = scene.meshes[0].clone();

    let lines = Primitive::new(
        TopologyKind::Lines,
        Positions::F32(vec![[0.0; 3], [1.0; 3]]),
    );
    let static_triangles = flat_patch(0.0);
    let original_faces = static_triangles.face_count();
    let static_mesh = scene.add_mesh(LogicalMesh::new(vec![lines.clone(), static_triangles]));
    let warnings = simplify(&mut scene, SimplifyMesh::default());

    assert_eq!(scene.meshes[0], original);
    assert_eq!(scene[static_mesh].primitives[0], lines);
    assert!(scene[static_mesh].primitives[1].face_count() < original_faces);
    for code in [
        "simplify_mesh.morph_targets",
        "simplify_mesh.unsupported_topology",
    ] {
        assert!(
            warnings.iter().any(|warning| warning.code == code),
            "missing {code}: {warnings:?}"
        );
    }
}

#[test]
fn simplification_reports_reduced_partial_and_non_manifold_draws_in_one_mesh() {
    const TARGET: usize = 24;
    let small_grid = |offset: f32| grid(4, |x, y| [offset + x as f32, y as f32, 0.]);
    let mut non_manifold = small_grid(40.);
    let indices = non_manifold.indices.as_mut().unwrap();
    indices.extend_from_within(..3);
    let quad_positions = Positions::F32(vec![[0.; 3], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]);
    let mut polygon = Primitive::new(TopologyKind::Polygons, quad_positions.clone());
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut scene = scene_with(vec![
        small_grid(0.),
        flat_patch(20.),
        non_manifold,
        grid(1, |x, y| [60. + x as f32, y as f32, 0.]),
        Primitive::new(TopologyKind::Points, vec![[0.; 3]].into()),
        Primitive::new(TopologyKind::Lines, vec![[0.; 3], [1.; 3]].into()),
        polygon,
        Primitive::new(TopologyKind::TriangleStrip, quad_positions),
    ]);
    let before = scene.meshes[0].primitives.clone();
    let mut context = PassContext::new();
    let stats = SimplifyMesh::default()
        .with_target_triangles(Some(TARGET))
        .with_preserve_seams(false)
        .run_with_stats(&mut scene, &mut context)
        .unwrap();

    let after = &scene.meshes[0].primitives;
    assert_eq!(stats.primitives_simplified, 1);
    assert_eq!(stats.primitives_partial, 1);
    assert_eq!(stats.primitives_skipped, 5);
    assert_eq!(stats.primitives_unchanged, 1);
    assert_eq!(after[0].face_count(), TARGET);
    assert!((TARGET + 1..128).contains(&after[1].face_count()));
    assert_eq!(after[2..], before[2..]);
    assert_eq!(stats.triangles_before, 32 + 128 + 33 + 2 + 2);
    assert_eq!(
        stats.triangles_after,
        TARGET + after[1].face_count() + 33 + 2 + 2
    );
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|d| (d.code, d.subject))
            .collect::<Vec<_>>(),
        [
            ("simplify_mesh.target_unreached", 1),
            ("simplify_mesh.non_manifold", 2),
            ("simplify_mesh.unsupported_topology", 4),
            ("simplify_mesh.unsupported_topology", 5),
            ("simplify_mesh.unsupported_topology", 6),
            ("simplify_mesh.unsupported_topology", 7),
        ]
        .map(|(code, primitive)| (
            code,
            Some(PostProcessDiagnosticSubject::Primitive { mesh: 0, primitive })
        ))
    );
    scene.validate().unwrap();
}

#[test]
fn max_error_limits_endpoint_displacement_in_mesh_units() {
    let source = flat_patch(0.0);
    let original_faces = source.face_count();
    let original = scene_with(vec![source.clone()]);
    let bounds = original.compute_bounds().unwrap();
    for max_error in [0.0, 0.75, 1.0] {
        let mut scene = original.clone();
        let mut context = PassContext::new().with_max_diagnostics(0);
        let stats = SimplifyMesh::default()
            .with_target_ratio(0.125)
            .with_max_error(Some(max_error))
            .run_with_stats(&mut scene, &mut context)
            .unwrap();
        assert_eq!(context.dropped_diagnostics(), 1);
        let output = &scene.meshes[0].primitives[0];
        assert_eq!(stats.triangles_before, original_faces);
        assert_eq!(stats.triangles_after, output.face_count());
        if max_error < 1.0 {
            assert_eq!(stats.primitives_skipped, 1);
            assert_eq!(stats.primitives_partial, 0);
            assert_eq!(
                output.face_count(),
                original_faces,
                "the shortest edge has length one"
            );
        } else {
            assert_eq!(stats.primitives_skipped, 0);
            assert_eq!(stats.primitives_partial, 1);
            assert!(
                output.face_count() < original_faces,
                "unit-length collapses are allowed"
            );
        }
        assert_eq!(scene.compute_bounds(), Some(bounds));
        let surviving = output.positions.as_f32().unwrap();
        for &point in source.positions.as_f32().unwrap() {
            assert!(
                surviving
                    .iter()
                    .any(
                        |&endpoint| (Vec3::from(point) - Vec3::from(endpoint)).length()
                            <= max_error
                    ),
                "no surviving endpoint within {max_error} of {point:?}"
            );
        }
    }
}

#[test]
fn locks_each_open_border_segment_and_honors_an_explicit_triangle_target() {
    const TARGET: usize = 24;
    let source = flat_patch(0.0);
    let outline = border_edges(&source);
    assert_eq!(outline.len(), 4 * GRID_CELLS as usize);
    let original_faces = source.face_count();
    let original = scene_with(vec![source]);
    let mut locked = original.clone();
    let mut unlocked = original;
    let options = SimplifyMesh::default()
        .with_target_ratio(1.0)
        .with_target_triangles(Some(TARGET))
        .with_lock_borders(true)
        .with_preserve_seams(false);
    simplify(&mut locked, options);
    simplify(&mut unlocked, options.with_lock_borders(false));

    let locked = &locked.meshes[0].primitives[0];
    let unlocked = &unlocked.meshes[0].primitives[0];
    assert!(locked.face_count() < original_faces);
    assert_eq!(border_edges(locked), outline);
    assert!(
        (1..=TARGET).contains(&unlocked.face_count()),
        "{} triangles",
        unlocked.face_count()
    );
    assert_ne!(border_edges(unlocked), outline);
}

#[test]
fn invalid_options_fail_preflight_before_triangulation_or_progress() {
    let quad = Primitive::new(
        TopologyKind::TriangleFan,
        Positions::F32(vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]),
    );
    let original = scene_with(vec![quad]);
    original.validate().unwrap();
    let progress = |_: PostProcessProgress<'_>| panic!("invalid configuration reached execution");
    let ratios = [0.0, -0.5, 1.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    let errors = [-0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    let invalid_ratio = ratios.map(|value| {
        (
            "target_ratio",
            value,
            SimplifyMesh::default().with_target_ratio(value),
        )
    });
    let invalid_error = errors.map(|value| {
        (
            "max_error",
            value,
            SimplifyMesh::default().with_max_error(Some(value)),
        )
    });
    for (option, value, pass) in invalid_ratio.into_iter().chain(invalid_error) {
        let mut scene = original.clone();
        let mut context = PassContext::default().with_progress(&progress);
        let error = Pipeline::from_flags(PostProcessFlags::TRIANGULATE)
            .with_simplify(pass)
            .run_with(&mut scene, &mut context)
            .unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(reason) if reason.contains(option)),
            "{option}={value:?}: {error}"
        );
        assert_eq!(scene, original);
    }
}

#[test]
fn a_cancelled_token_stops_the_standalone_pass_before_any_edits() {
    let original = scene_with(vec![flat_patch(0.0)]);
    let mut scene = original.clone();
    let token = CancellationToken::new();
    token.cancel();
    let mut context = PassContext::default().with_cancellation(token);
    let error = SimplifyMesh::default()
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);
}

#[test]
fn simplifies_f64_grids_with_unrepresentable_f32_spacing_and_exact_borders() {
    for (origin, pitch) in [
        (2_f64.powi(40), 0.25),
        (2_f64.powi(600), 2_f64.powi(550)),
        (0.0, 2_f64.powi(-600)),
    ] {
        let source = grid(GRID_CELLS, |x, y| {
            [
                origin + f64::from(x) * pitch,
                origin + f64::from(y) * pitch,
                0.0,
            ]
        });
        assert_eq!(
            source.positions.get_f32(0),
            source.positions.get_f32(source.positions.len() - 1),
            "the fixture must lose its extent in f32"
        );
        let endpoints: BTreeSet<_> = source
            .positions
            .as_f64()
            .unwrap()
            .iter()
            .map(|point| point.map(f64::to_bits))
            .collect();
        let outline = border_edges(&source);
        let original_faces = source.face_count();
        let mut scene = scene_with(vec![source]);
        simplify(&mut scene, SimplifyMesh::default().with_lock_borders(true));

        let output = &scene.meshes[0].primitives[0];
        assert!(
            output.face_count() < original_faces,
            "no reduction at origin {origin:e}, pitch {pitch:e}"
        );
        let points = output
            .positions
            .as_f64()
            .expect("positions must retain F64 storage");
        assert!(
            points
                .iter()
                .all(|point| endpoints.contains(&point.map(f64::to_bits)))
        );
        assert_eq!(border_edges(output), outline);
        for triangle in triangles(output) {
            // Work in grid units so the orientation test itself neither overflows nor underflows.
            let [a, b, c] = triangle.map(|vertex| {
                let [x, y, _] = points[vertex];
                [(x - origin) / pitch, (y - origin) / pitch]
            });
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(area > 0.0, "inverted or degenerate F64 face {triangle:?}");
        }
    }
}
