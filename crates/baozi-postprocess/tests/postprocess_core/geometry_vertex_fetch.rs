use std::collections::VecDeque;
use std::mem::size_of;

use baozi_core::{
    Aabb, AttributeDomain, CustomAttribute, CustomAttributeData, InfluenceRows, LogicalMesh,
    MorphDelta, MorphTargetDeltas, MorphTargetInfo, Positions, Primitive, Scene, SceneSpace,
    TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_postprocess::{
    CancellationToken, OptimizeVertexFetch, PassContext, PostProcessErrorKind, PostProcessPass,
};

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    Scene {
        meshes: vec![LogicalMesh::new(primitives)],
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

fn optimize(scene: &mut Scene) {
    OptimizeVertexFetch
        .run(scene, &mut PassContext::default())
        .unwrap();
    scene.validate().unwrap();
}

fn assert_same_corner_positions(before: &Primitive, after: &Primitive) {
    assert_eq!(before.corner_count(), after.corner_count());
    for corner in 0..before.corner_count() {
        assert_eq!(
            before.positions.get_f64(before.vertex_index(corner)),
            after.positions.get_f64(after.vertex_index(corner)),
            "corner {corner}"
        );
    }
}

fn position_fetch_misses(indices: &[u32]) -> usize {
    const LINE_BYTES: usize = 64;
    const CACHE_LINES: usize = 4;
    const ROW_BYTES: usize = size_of::<[f32; 3]>();

    // Model a small LRU cache over a line-aligned, tightly packed position stream.
    let mut cache = VecDeque::with_capacity(CACHE_LINES);
    let mut misses = 0;
    for &vertex in indices {
        let start = vertex as usize * ROW_BYTES;
        let end = start + ROW_BYTES - 1;
        for line in start / LINE_BYTES..=end / LINE_BYTES {
            if let Some(slot) = cache.iter().position(|&resident| resident == line) {
                cache.remove(slot);
            } else {
                misses += 1;
                if cache.len() == CACHE_LINES {
                    cache.pop_front();
                }
            }
            cache.push_back(line);
        }
    }
    misses
}

#[test]
fn lowers_fetch_misses_on_scrambled_triangles_without_changing_corner_order() {
    const VERTICES: u32 = 128;
    let scramble = |row: u32| (row % 8) * (VERTICES / 8) + row / 8;
    let mut positions = vec![[0.0; 3]; VERTICES as usize];
    for row in 0..VERTICES {
        positions[scramble(row) as usize] = [(row / 2) as f32, (row % 2) as f32, 0.0];
    }
    let draw_order: Vec<_> = (0..VERTICES - 2)
        .step_by(2)
        .flat_map(|row| [row, row + 1, row + 2, row + 2, row + 1, row + 3])
        .collect();
    let mut original = Primitive::new(TopologyKind::Triangles, Positions::F32(positions));
    original.indices = Some(draw_order.iter().copied().map(scramble).collect());
    let mut scene = scene_with(vec![original.clone()]);

    optimize(&mut scene);

    let result = &scene.meshes[0].primitives[0];
    let indices = result.indices.as_deref().unwrap();
    assert_eq!(indices, draw_order);
    assert!(result.positions.as_f32().is_some());
    assert_same_corner_positions(&original, result);
    let before = position_fetch_misses(original.indices.as_deref().unwrap());
    let after = position_fetch_misses(indices);
    assert_eq!(after, 24);
    assert!(
        after * 2 < before,
        "fetch misses fell from {before} to {after}"
    );
}

#[test]
fn preserves_vertex_payloads_and_unused_rows_in_first_use_order() {
    let positions = [
        [-10.0, 0.0, 0.0],
        [1.0_f64.next_up(), 0.0, 0.0],
        [40.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [30.0, 0.0, 0.0],
    ];
    let normals: [_; 7] = std::array::from_fn(|row| [row as f32, 0.0, 1.0]);
    let uvs: [_; 7] = std::array::from_fn(|row| [row as f32 / 8.0, 0.5]);
    let deltas: [_; 7] = std::array::from_fn(|row| [0.0, row as f32, 0.0]);
    let mut original = Primitive::new(TopologyKind::Triangles, Positions::F64(positions.to_vec()));
    original.indices = Some(vec![4, 1, 5, 5, 1, 3]);
    original.bounds = Some(Aabb::new([-10.0, 0.0, 0.0].into(), [40.0, 1.0, 0.0].into()));
    original.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: normals.to_vec(),
    });
    original.texcoords = vec![
        TexcoordChannel::new(AttributeDomain::Vertex, TexcoordValues::Vec2(uvs.to_vec())),
        TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec3((0..6).map(|corner| [corner as f32, 0.0, 1.0]).collect()),
        ),
    ];
    original.smoothing_groups = Some(vec![9, 3]);
    original.custom_attributes = vec![CustomAttribute::new(
        "face_tags",
        AttributeDomain::Face,
        2,
        CustomAttributeData::U32(vec![28, 29, 7, 8]),
    )];
    original.influences = Some(InfluenceRows::new(
        vec![0, 1, 1, 3, 4, 6, 6, 7],
        vec![8, 2, 5, 1, 6, 4, 7],
        vec![1.0, 0.25, 0.75, 1.0, 0.75, 0.25, 1.0],
    ));
    original.morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(deltas.to_vec())))
            .with_normals(Some(MorphDelta::Sparse {
                indices: vec![0, 2, 3, 4],
                values: vec![[10.0; 3], [20.0; 3], [30.0; 3], [50.0; 3]],
            }))
            .with_tangents(None),
    ];
    let mut scene = scene_with(vec![original.clone()]);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);

    optimize(&mut scene);

    let order = [4, 1, 5, 3, 0, 2, 6];
    let mut expected = original;
    expected.indices = Some(vec![0, 1, 2, 2, 1, 3]);
    expected.positions = Positions::F64(order.map(|vertex| positions[vertex]).to_vec());
    expected.normals.as_mut().unwrap().values = order.map(|vertex| normals[vertex]).to_vec();
    expected.texcoords[0].values = TexcoordValues::Vec2(order.map(|vertex| uvs[vertex]).to_vec());
    expected.influences = Some(InfluenceRows::new(
        vec![0, 2, 2, 2, 3, 4, 6, 7],
        vec![6, 4, 1, 8, 2, 5, 7],
        vec![0.75, 0.25, 1.0, 1.0, 0.25, 0.75, 1.0],
    ));
    expected.morph_deltas[0].positions = Some(MorphDelta::Dense(
        order.map(|vertex| deltas[vertex]).to_vec(),
    ));
    expected.morph_deltas[0].normals = Some(MorphDelta::Sparse {
        indices: vec![0, 3, 4, 5],
        values: vec![[50.0; 3], [30.0; 3], [10.0; 3], [20.0; 3]],
    });
    assert_eq!(scene.meshes[0].primitives[0], expected);

    optimize(&mut scene);
    assert_eq!(scene.meshes[0].primitives[0], expected);
}

#[test]
fn preserves_explicit_topology_and_polygon_face_sizes() {
    let indices = [4, 2, 5, 2, 0, 4, 3];
    let remapped = [0, 1, 2, 1, 3, 0, 4];
    let polygon_sizes = [3, 4];
    for (topology, corners, sizes) in [
        (TopologyKind::Points, 5, None),
        (TopologyKind::Lines, 6, None),
        (TopologyKind::LineLoop, 5, None),
        (TopologyKind::LineStrip, 5, None),
        (TopologyKind::Triangles, 6, None),
        (TopologyKind::TriangleStrip, 5, None),
        (TopologyKind::TriangleFan, 5, None),
        (TopologyKind::Polygons, 7, Some(polygon_sizes.as_slice())),
    ] {
        let positions = (0..6).map(|row| [row as f32, 0.0, 0.0]).collect();
        let mut original = Primitive::new(topology, Positions::F32(positions));
        original.indices = Some(indices[..corners].to_vec());
        original.polygon_face_sizes = sizes.map(<[u32]>::to_vec);
        let mut scene = scene_with(vec![original.clone()]);

        optimize(&mut scene);

        let result = &scene.meshes[0].primitives[0];
        assert_eq!(result.topology, topology);
        assert_eq!(result.polygon_face_sizes.as_deref(), sizes);
        assert_eq!(result.indices.as_deref(), Some(&remapped[..corners]));
        assert_same_corner_positions(&original, result);
    }
}

#[test]
fn skips_unindexed_empty_and_already_ordered_streams() {
    let unindexed = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    let mut empty_indices = unindexed.clone();
    empty_indices.indices = Some(Vec::new());
    let mut already_ordered = unindexed.clone();
    already_ordered.indices = Some(vec![0, 1, 0]);
    let mut scene = scene_with(vec![
        unindexed,
        empty_indices,
        already_ordered,
        Primitive::default(),
    ]);
    let original = scene.clone();

    optimize(&mut scene);

    assert_eq!(scene, original);
}

#[test]
fn rejects_out_of_bounds_indices_without_editing_the_primitive() {
    for indices in [[0, 1, 3], [2, 1, 3]] {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F32(vec![[0.0; 3]; 3]));
        primitive.indices = Some(indices.to_vec());
        let mut scene = scene_with(vec![primitive]);
        let original = scene.clone();

        let error = OptimizeVertexFetch
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();

        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
        assert_eq!(scene, original);
    }
}

#[test]
fn returns_cancelled_without_editing_the_scene() {
    let mut primitive = Primitive::new(
        TopologyKind::Points,
        Positions::F32(vec![[0.0; 3], [1.0; 3]]),
    );
    primitive.indices = Some(vec![1, 0]);
    let mut scene = scene_with(vec![primitive]);
    let original = scene.clone();
    let token = CancellationToken::new();
    token.cancel();
    let mut context = PassContext::default().with_cancellation(token);

    let error = OptimizeVertexFetch
        .run(&mut scene, &mut context)
        .unwrap_err();

    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);
}
