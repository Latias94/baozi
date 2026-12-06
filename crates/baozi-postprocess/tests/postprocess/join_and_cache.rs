use baozi_core::{
    Aabb, AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, BlendMode, Material, MaterialVariant, MetadataValue,
    MorphDelta, MorphTargetDeltas, MorphTargetInfo, Positions, Primitive, TangentAttribute,
    TangentBasis, TopologyKind, TransmissionFactors, TypedAttribute,
};
use baozi_postprocess::{
    OptimizeVertexCache, PassContext, PostProcessBudget, PostProcessErrorKind, PostProcessPass,
    UnifyAndJoinVertices,
};

use super::scene_with;

#[test]
fn vertex_only_unification_rejects_invalid_draw_layouts() {
    let triangle = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]),
    );
    for (case, input) in [
        ("triangle index count", {
            let mut primitive = triangle.clone();
            primitive.indices = Some(vec![0, 1]);
            primitive
        }),
        ("strip index count", {
            let mut primitive = triangle.clone();
            primitive.topology = TopologyKind::TriangleStrip;
            primitive.indices = Some(vec![0, 1]);
            primitive
        }),
        ("polygon face sizes", {
            let mut primitive = triangle.clone();
            primitive.topology = TopologyKind::Polygons;
            primitive.polygon_face_sizes = Some(vec![4]);
            primitive
        }),
        ("out-of-range index", {
            let mut primitive = triangle.clone();
            primitive.indices = Some(vec![0, 1, 3]);
            primitive
        }),
        ("missing smoothing group", {
            let mut primitive = triangle.clone();
            primitive.smoothing_groups = Some(vec![]);
            primitive
        }),
        ("extra smoothing group", {
            let mut primitive = triangle;
            primitive.smoothing_groups = Some(vec![1, 2]);
            primitive
        }),
    ] {
        let mut scene = scene_with(input.clone());
        let error = UnifyAndJoinVertices
            .run(&mut scene, &mut PassContext::default())
            .expect_err(case);
        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
        assert_eq!(scene.meshes[0].primitives[0], input, "{case}");
    }
}

#[test]
fn vertex_only_unification_compacts_unused_rows_without_lowering_strips() {
    let mut scene = scene_with({
        let mut primitive = Primitive::new(
            TopologyKind::TriangleStrip,
            Positions::F32(vec![
                [80., 0., 0.],
                [0., 0., 0.],
                [-30., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
            ]),
        );
        primitive.indices = Some(vec![4, 5, 3, 1]);
        primitive.smoothing_groups = Some(vec![7, 11]);
        primitive.bounds = Some(Aabb::new([-30., 0., 0.].into(), [80., 1., 0.].into()));
        primitive
    });

    UnifyAndJoinVertices
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let result = &scene.meshes[0].primitives[0];
    assert_eq!(result.topology, TopologyKind::TriangleStrip);
    assert_eq!(result.indices.as_deref(), Some(&[2, 3, 1, 0][..]));
    assert_eq!(
        result.positions.as_f32().unwrap(),
        &[[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]
    );
    assert_eq!(result.smoothing_groups.as_deref(), Some(&[7, 11][..]));
    assert_eq!(result.bounds, None);
    scene.validate().unwrap();
}

#[test]
fn welding_enforces_context_limits_across_primitives_and_on_direct_unification() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0.; 3],
            [1., 0., 0.],
            [0., 1., 0.],
            [0.; 3],
            [-1., 0., 0.],
            [100.; 3],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 2, 4]);
    let source = scene_with(primitive.clone());
    let budget = PostProcessBudget {
        max_vertices: 4,
        max_indices: 6,
        max_memory_bytes: 64 * 1024,
        ..PostProcessBudget::default()
    };
    for (limit, message) in [
        (
            PostProcessBudget {
                max_vertices: 3,
                ..budget
            },
            "vertex limit",
        ),
        (
            PostProcessBudget {
                max_indices: 5,
                ..budget
            },
            "index limit",
        ),
        (
            PostProcessBudget {
                max_memory_bytes: 1,
                ..budget
            },
            "memory budget",
        ),
    ] {
        let mut scene = source.clone();
        let mut context = PassContext::new().with_budget(limit);
        let error = UnifyAndJoinVertices
            .run(&mut scene, &mut context)
            .unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::LimitExceeded(reason) if reason.contains(message))
        );
        assert_eq!(scene, source);
        let error =
            UnifyAndJoinVertices::unify_primitive(&primitive, 100, 100, &context).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::LimitExceeded(reason) if reason.contains(message))
        );
    }

    let mut scene = source.clone();
    let mut context = PassContext::new().with_budget(budget);
    let stats = UnifyAndJoinVertices
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    let output = &scene.meshes[0].primitives[0];
    assert_eq!(stats.primitives_updated, 1);
    assert_eq!(stats.vertices_merged, 1);
    assert_eq!(stats.vertices_removed_unreferenced, 1);
    assert_eq!(stats.vertices_split, 0);
    assert_eq!(stats.vertices_before, 6);
    assert_eq!(stats.vertices_after, 4);
    assert_eq!(output.indices.as_deref().unwrap(), &[0, 1, 2, 0, 2, 3]);
    assert_eq!(
        UnifyAndJoinVertices::unify_primitive(&primitive, 4, 6, &context).unwrap(),
        *output
    );
    scene.validate().unwrap();

    let mut two = source;
    two.meshes[0].primitives.push(primitive.clone());
    let mut context = PassContext::new().with_budget(PostProcessBudget {
        max_vertices: 7,
        max_indices: 12,
        ..budget
    });
    let error = UnifyAndJoinVertices
        .run(&mut two, &mut context)
        .unwrap_err();
    assert!(
        matches!(error.kind(), PostProcessErrorKind::LimitExceeded(reason) if reason.contains("vertex limit"))
    );
    assert_eq!(two.meshes[0].primitives, [output.clone(), primitive]);
}

#[test]
fn welding_reports_merges_even_when_corner_promotion_offsets_them() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0.; 3],
            [1., 0., 0.],
            [0., 1., 0.],
            [0.; 3],
            [-1., 0., 0.],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 2, 4]);
    let mut normals = vec![[0., 0., 1.]; 6];
    normals[4] = [0., 1., 0.];
    primitive.normals = Some(TypedAttribute::new(AttributeDomain::Corner, normals));
    let mut scene = scene_with(primitive);
    let mut context = PassContext::new();

    let stats = UnifyAndJoinVertices
        .run_with_stats(&mut scene, &mut context)
        .unwrap();

    assert_eq!(stats.primitives_updated, 1);
    assert_eq!(stats.vertices_before, 5);
    assert_eq!(stats.vertices_after, 5);
    assert_eq!(stats.vertices_merged, 1);
    assert_eq!(stats.vertices_split, 1);
    assert_eq!(stats.vertices_removed_unreferenced, 0);
    assert_eq!(
        scene.meshes[0].primitives[0].indices.as_deref().unwrap(),
        &[0, 1, 2, 0, 3, 4]
    );
    scene.validate().unwrap();
}

#[test]
fn welding_counts_distinct_source_to_output_relations_in_either_corner_order() {
    let x = [0., 0., 1.];
    let y = [0., 1., 0.];
    let mut stats = [[0; 5]; 2];
    for (order, (indices, normals)) in [([0, 0, 1, 1], [x, y, x, x]), ([1, 0, 0, 1], [x, x, y, x])]
        .into_iter()
        .enumerate()
    {
        let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.; 3]; 3].into());
        primitive.indices = Some(indices.to_vec());
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Corner,
            normals.to_vec(),
        ));
        let mut scene = scene_with(primitive);
        let outcome = UnifyAndJoinVertices
            .run_with_stats(&mut scene, &mut PassContext::new())
            .unwrap();
        stats[order] = [
            outcome.vertices_before,
            outcome.vertices_after,
            outcome.vertices_split,
            outcome.vertices_merged,
            outcome.vertices_removed_unreferenced,
        ];
        scene.validate().unwrap();
    }
    assert_eq!(stats, [[3, 2, 1, 1, 1]; 2]);
}

#[test]
fn unchanged_in_place_welding_does_not_reserve_an_owned_metadata_copy() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].into(),
    );
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.metadata.insert(
        "payload".into(),
        MetadataValue::String("a".repeat(32 * 1024)),
    );
    let mut scene = scene_with(primitive.clone());
    let mut context = PassContext::new().with_budget(PostProcessBudget {
        max_memory_bytes: 4096,
        ..PostProcessBudget::default()
    });
    let stats = UnifyAndJoinVertices
        .run_with_stats(&mut scene, &mut context)
        .unwrap();
    assert_eq!(stats.primitives_updated, 0);
    assert_eq!(scene.meshes[0].primitives[0], primitive);
    let error = UnifyAndJoinVertices::unify_primitive(&primitive, 3, 3, &context).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));

    primitive.indices = Some(vec![0, 1, 1]);
    let mut scene = scene_with(primitive.clone());
    let error = UnifyAndJoinVertices
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    assert_eq!(scene.meshes[0].primitives[0], primitive);
}

#[test]
fn unification_welds_large_sparse_morphs_without_losing_authored_rows() {
    const PAIRS: u32 = 32_768;
    const SPARSE_TARGETS: u32 = 128;

    let vertex_count = (2 * PAIRS) as usize;
    let zero = [0.; 3];
    let delta = [0., 0., 1.];
    let double_delta = [0., 0., 2.];
    let mut dense_values = vec![zero; vertex_count];
    dense_values[11] = delta;
    let mut morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(sparse_delta(
                &[1, 2, 3, 4, 8, 9],
                &[zero, delta, [-0., 0., 1.], delta, delta, double_delta],
            )))
            .with_normals(Some(sparse_delta(&[6], &[delta])))
            .with_tangents(Some(sparse_delta(&[7], &[delta]))),
        MorphTargetDeltas::default().with_positions(Some(sparse_delta(&[2, 3, 5], &[delta; 3]))),
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(dense_values))),
    ];
    let support = |target| {
        let start = 8 + 64 * target;
        (start..start + 64).step_by(4)
    };
    morph_deltas.extend((0..SPARSE_TARGETS).map(|target| {
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
            indices: support(target)
                .flat_map(|pair| [2 * pair, 2 * pair + 1])
                .collect(),
            values: vec![delta; 32],
        }))
    }));

    let target_count = morph_deltas.len();
    let mut scene = scene_with({
        let mut primitive = Primitive::new(
            TopologyKind::Points,
            Positions::F32(
                (0..PAIRS)
                    .flat_map(|pair| [[pair as f32, 0., 0.]; 2])
                    .collect(),
            ),
        );
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0., 0., 1.]; vertex_count],
        });
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[1., 0., 0., 1.]; vertex_count],
            basis: TangentBasis::SignInW,
        });
        primitive.morph_deltas = morph_deltas;
        primitive
    });
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets
        .resize(target_count, MorphTargetInfo::default());
    mesh.default_morph_weights.resize(target_count, 0.);

    UnifyAndJoinVertices
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let result = &scene.meshes[0].primitives[0];
    assert_eq!(result.positions.len(), PAIRS as usize + 5);
    let indices = result.indices.as_deref().unwrap();
    assert_eq!(indices.len(), vertex_count);
    assert_eq!(&indices[..12], &[0, 1, 2, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    for (pair, indices) in (6..PAIRS).zip(indices[12..].as_chunks::<2>().0) {
        assert_eq!(indices, &[pair + 5; 2]);
        assert_eq!(
            result.positions.get_f32((pair + 5) as usize),
            [pair as f32, 0., 0.]
        );
    }
    assert_eq!(
        result.morph_deltas[0],
        MorphTargetDeltas::default()
            .with_positions(Some(sparse_delta(
                &[1, 2, 3, 7, 8],
                &[zero, delta, delta, delta, double_delta]
            )))
            .with_normals(Some(sparse_delta(&[5], &[delta])))
            .with_tangents(Some(sparse_delta(&[6], &[delta])))
    );
    assert_eq!(
        result.morph_deltas[1].positions,
        Some(sparse_delta(&[2, 4], &[delta; 2]))
    );
    let mut dense_values = vec![zero; PAIRS as usize + 5];
    dense_values[10] = delta;
    assert_eq!(
        result.morph_deltas[2].positions,
        Some(MorphDelta::Dense(dense_values))
    );
    for (target, morph) in (0..SPARSE_TARGETS).zip(&result.morph_deltas[3..]) {
        let new_indices: Vec<_> = support(target).map(|pair| pair + 5).collect();
        assert_eq!(
            morph.positions,
            Some(sparse_delta(&new_indices, &[delta; 16]))
        );
    }
    scene.validate().unwrap();
}

fn sparse_delta(indices: &[u32], values: &[[f32; 3]]) -> MorphDelta {
    MorphDelta::Sparse {
        indices: indices.to_vec(),
        values: values.to_vec(),
    }
}

#[test]
fn cache_optimizer_resumes_the_high_valence_fan_before_disconnected_faces() {
    let input = interleaved_fan();
    let mut scene = scene_with(input.clone());

    OptimizeVertexCache
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let result = &scene.meshes[0].primitives[0];
    let faces = result.smoothing_groups.as_deref().unwrap();
    assert_eq!(&faces[..9], &[0, 7, 14, 21, 28, 35, 42, 49, 56]);
    let mut sorted_faces = faces.to_vec();
    sorted_faces.sort_unstable();
    assert!(sorted_faces.into_iter().eq(0..input.face_count() as u32));
    for (face, &source) in faces.iter().enumerate() {
        for corner in 0..3 {
            assert_eq!(
                result
                    .positions
                    .get_f32(result.vertex_index(face * 3 + corner)),
                input
                    .positions
                    .get_f32(input.vertex_index(source as usize * 3 + corner))
            );
        }
    }
    scene.validate().unwrap();
}

#[test]
fn cache_optimizer_remaps_fetch_without_reordering_order_sensitive_faces() {
    let input = interleaved_fan();
    let mut scene = scene_with(input.clone());
    let opaque = scene.add_material(Material::default());
    let mut blended_mat = Material::default();
    blended_mat.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let blended = scene.add_material(blended_mat);
    let mut transmissive_mat = Material::default();
    transmissive_mat.transmission = Some(TransmissionFactors { factor: 0.5 });
    let transmissive = scene.add_material(transmissive_mat);
    let variant = scene.add_material_variant(MaterialVariant::new("Blended"));

    for (label, material, variants) in [
        ("blended", blended, vec![]),
        ("transmissive", transmissive, vec![]),
        ("blended variant", opaque, vec![(variant, blended)]),
    ] {
        let draw = &mut scene.meshes[0].primitives[0];
        *draw = input.clone();
        draw.material = Some(material);
        draw.material_variants = variants;

        OptimizeVertexCache
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        let result = &scene.meshes[0].primitives[0];
        assert_eq!(result.smoothing_groups, input.smoothing_groups, "{label}");
        let indices = result.indices.as_deref().unwrap();
        assert_eq!(indices.len(), input.corner_count(), "{label}");
        assert_eq!(&indices[..3], &[0, 1, 2], "{label} fetch order");
        for (corner, &vertex) in indices.iter().enumerate() {
            assert_eq!(
                result.positions.get_f32(vertex as usize),
                input.positions.get_f32(input.vertex_index(corner)),
                "{label} corner {corner}"
            );
        }
        scene.validate().unwrap();
    }
}

#[test]
fn cache_optimizer_preserves_base_and_variant_order_for_animated_transmission() {
    let input = interleaved_fan();
    let mut scene = scene_with(input.clone());
    let mut zero_transmission = Material::default();
    zero_transmission.transmission = Some(TransmissionFactors { factor: 0.0 });
    let opaque = scene.add_material(zero_transmission.clone());
    let animated = scene.add_material(zero_transmission);
    let variant = scene.add_material_variant(MaterialVariant::new("Animated transmission"));
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/materials/{}/extensions/KHR_materials_transmission/transmissionFactor",
                animated.0
            )),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 0.8]),
        )],
    ));
    scene.meshes[0].primitives = [
        (animated, vec![]),
        (opaque, vec![(variant, animated)]),
        (opaque, vec![(variant, opaque)]),
    ]
    .into_iter()
    .map(|(material, variants)| {
        let mut draw = input.clone();
        draw.material = Some(material);
        draw.material_variants = variants;
        draw
    })
    .collect();
    scene.validate().unwrap();

    OptimizeVertexCache
        .run(&mut scene, &mut PassContext::default())
        .unwrap();

    let order_preserved: Vec<_> = scene.meshes[0]
        .primitives
        .iter()
        .map(|draw| draw.smoothing_groups == input.smoothing_groups)
        .collect();
    assert_eq!(
        order_preserved,
        [true, true, false],
        "base, variant, control"
    );
    for draw in &scene.meshes[0].primitives[..2] {
        assert_eq!(&draw.indices.as_deref().unwrap()[..3], &[0, 1, 2]);
    }
    scene.validate().unwrap();
}

fn interleaved_fan() -> Primitive {
    let hub = 162;
    let mut triangles = vec![[0, hub, 1]];
    for first in (2..hub).step_by(20) {
        for vertex in (first..first + 18).step_by(3) {
            triangles.push([vertex, vertex + 1, vertex + 2]);
        }
        triangles.push([hub, first + 18, first + 19]);
    }
    let positions: Vec<_> = (0..=hub)
        .map(|vertex| [vertex as f32, (vertex * vertex) as f32, 0.])
        .collect();
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(positions));
    primitive.indices = Some(triangles.iter().flatten().copied().collect());
    primitive.smoothing_groups = Some((0..triangles.len() as u32).collect());
    primitive
}
