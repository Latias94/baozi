use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, BlendMode, CustomAttribute, CustomAttributeData, Image,
    ImageData, LogicalMesh, Material, MaterialVariant, Primitive, Scene, SceneSpace,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    TransmissionFactors,
};
use baozi_postprocess::{
    CancellationToken, OptimizeOverdraw, PassContext, Pipeline, PostProcessErrorKind,
    PostProcessPass,
};

#[test]
fn nested_opaque_shells_shade_fewer_samples_and_keep_face_and_corner_rows() {
    let input = nested_shells();
    let mut scene = scene_with(vec![input.clone()]);
    let mut second = scene.clone();
    let pipeline = Pipeline::new().with(OptimizeOverdraw::default());
    pipeline.run(&mut scene).unwrap();
    pipeline.run(&mut second).unwrap();
    assert_eq!(scene, second);

    let output = &scene.meshes[0].primitives[0];
    assert_eq!(shaded_samples(&input), 75);
    assert_eq!(shaded_samples(output), 25);
    assert_eq!(output.positions, input.positions);

    let groups = output.smoothing_groups.as_deref().unwrap();
    let mut sorted = groups.to_vec();
    sorted.sort_unstable();
    assert_eq!(&sorted, input.smoothing_groups.as_ref().unwrap());
    let TexcoordValues::Vec2(before_uvs) = &input.texcoords[0].values else {
        panic!("expected corner UVs");
    };
    let TexcoordValues::Vec2(after_uvs) = &output.texcoords[0].values else {
        panic!("expected corner UVs");
    };
    let before_indices = input.indices.as_deref().unwrap();
    let after_indices = output.indices.as_deref().unwrap();
    for (face, &group) in groups.iter().enumerate() {
        let source = 3 * (group as usize - 1);
        let destination = 3 * face;
        assert_eq!(
            after_indices[destination..destination + 3],
            before_indices[source..source + 3]
        );
        assert_eq!(
            after_uvs[destination..destination + 3],
            before_uvs[source..source + 3]
        );
    }
}

#[test]
fn measured_cache_budget_can_reject_a_geometrically_better_order() {
    let mut points = vec![
        [0., 1., 0.],
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 0., 2.],
        [1., 0., 2.],
        [0., 1., 2.],
    ];
    for _ in 0..6 {
        points.extend([[0., 0., 1.], [1., 0., 1.], [0., 1., 1.]]);
    }
    let mut indices = vec![0, 1, 2, 3, 4, 5, 3, 4, 0];
    // The front cluster reuses a back vertex. Sorting six independent middle triangles
    // between the front and back clusters evicts that shared vertex.
    indices.extend(6..points.len() as u32);
    let mut input = Primitive::new(TopologyKind::Triangles, points.into());
    input.indices = Some(indices.clone());
    let before = cache_misses(&indices);

    let mut strict = scene_with(vec![input.clone()]);
    OptimizeOverdraw::default()
        .with_threshold(1.0)
        .run(&mut strict, &mut PassContext::default())
        .unwrap();
    assert_eq!(strict.meshes[0].primitives[0], input);

    let mut relaxed = scene_with(vec![input]);
    let pass = OptimizeOverdraw::default();
    pass.run(&mut relaxed, &mut PassContext::default()).unwrap();
    let output = relaxed.meshes[0].primitives[0].indices.as_deref().unwrap();
    assert_eq!(&output[..3], &[3, 4, 5]);
    let after = cache_misses(output);
    assert_eq!(after, before + 1);
    assert!((after as f64) <= before as f64 * f64::from(pass.threshold));
    relaxed.validate().unwrap();
}

#[test]
fn an_order_sensitive_base_or_variant_preserves_the_entire_draw() {
    let mut scene = scene_with(Vec::new());
    let opaque = scene.add_material(Material::default());
    let mut blended_mat = Material::default();
    blended_mat.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let blended = scene.add_material(blended_mat);
    let mut transmissive_mat = Material::default();
    transmissive_mat.transmission = Some(TransmissionFactors { factor: 0.5 });
    let transmissive = scene.add_material(transmissive_mat);
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "transmission.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut textured_mat = Material::default();
    textured_mat
        .bindings
        .push(TextureBinding::new(TextureRole::Transmission, texture));
    let textured = scene.add_material(textured_mat);
    let first = scene.add_material_variant(MaterialVariant::new("First"));
    let second = scene.add_material_variant(MaterialVariant::new("Second"));
    let assignments = [
        (Some(blended), vec![(first, opaque)]),
        (Some(transmissive), vec![]),
        (Some(textured), vec![]),
        (Some(opaque), vec![(first, opaque), (second, blended)]),
        (Some(opaque), vec![(first, transmissive)]),
        (None, vec![(first, textured)]),
        (Some(opaque), vec![(first, opaque)]),
    ];
    let input: Vec<_> = assignments
        .into_iter()
        .map(|(base, variants)| {
            let mut draw = nested_shells();
            draw.material = base;
            draw.material_variants = variants;
            draw
        })
        .collect();
    scene.meshes[0].primitives.clone_from(&input);
    Pipeline::new()
        .with(OptimizeOverdraw::default())
        .run(&mut scene)
        .unwrap();
    let (control, skipped) = scene.meshes[0].primitives.split_last().unwrap();
    assert_eq!(skipped, &input[..input.len() - 1]);
    assert_eq!(shaded_samples(control), 25);
}

#[test]
fn overdraw_optimizer_preserves_base_and_variant_order_for_animated_transmission() {
    let mut scene = scene_with(Vec::new());
    let mut zero_transmission = Material::default();
    zero_transmission.transmission = Some(TransmissionFactors { factor: 0.0 });
    let opaque = scene.add_material(zero_transmission.clone());
    let animated = scene.add_material(zero_transmission);
    let variant = scene.add_material_variant(MaterialVariant::new("Animated transmission"));
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::Pointer(format!(
                    "/materials/{}/extensions/KHR_materials_transmission/transmissionFactor",
                    animated.0
                )),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0, 0.8]),
            ),
            AnimationChannel::new(
                AnimationTarget::Pointer(format!(
                    "/materials/{}/extensions/KHR_materials_emissive_strength/emissiveStrength",
                    opaque.0
                )),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![1.0, 2.0]),
            ),
        ],
    ));
    let input: Vec<_> = [
        (Some(animated), vec![]),
        (None, vec![(variant, animated)]),
        (Some(opaque), vec![(variant, opaque)]),
    ]
    .into_iter()
    .map(|(material, variants)| {
        let mut draw = nested_shells();
        draw.material = material;
        draw.material_variants = variants;
        draw
    })
    .collect();
    scene.meshes[0].primitives.clone_from(&input);

    Pipeline::new()
        .with(OptimizeOverdraw::default())
        .run(&mut scene)
        .unwrap();

    let output = &scene.meshes[0].primitives;
    let samples: Vec<_> = output.iter().map(shaded_samples).collect();
    assert_eq!(samples, [75, 75, 25], "base, variant, control");
    assert_eq!(output[..2], input[..2]);
}

#[test]
fn invalid_thresholds_fail_preflight_and_a_cancelled_pass_leaves_the_draw_untouched() {
    let initial = scene_with(vec![nested_shells()]);
    for threshold in [0.99, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let err = OptimizeOverdraw::default()
            .with_threshold(threshold)
            .validate(&initial)
            .unwrap_err();
        assert!(matches!(err.kind(), PostProcessErrorKind::Invalid(_)));
    }
    OptimizeOverdraw::default()
        .with_threshold(1.0)
        .validate(&initial)
        .unwrap();

    let token = CancellationToken::new();
    token.cancel();
    let mut scene = initial.clone();
    let mut context = PassContext::default().with_cancellation(token);
    let err = OptimizeOverdraw::default()
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(err.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, initial);
}

#[test]
fn structural_errors_leave_connectivity_and_attributes_untouched() {
    let mut bad_index = nested_shells();
    *bad_index.indices.as_mut().unwrap().last_mut().unwrap() = u32::MAX;
    let mut bad_face_rows = nested_shells();
    bad_face_rows.custom_attributes.push(CustomAttribute::new(
        "face_id",
        AttributeDomain::Face,
        1,
        CustomAttributeData::U32(vec![1]),
    ));
    for draw in [bad_index, bad_face_rows] {
        let before = scene_with(vec![draw]);
        let mut scene = before.clone();
        OptimizeOverdraw::default()
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert_eq!(scene, before);
    }
}

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn nested_shells() -> Primitive {
    // Each face is an independent cache-friendly quad. All three shells face outward.
    let quads = [
        [[-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]],
        [
            [1., -1., -1.],
            [-1., -1., -1.],
            [-1., 1., -1.],
            [1., 1., -1.],
        ],
        [[1., -1., 1.], [1., -1., -1.], [1., 1., -1.], [1., 1., 1.]],
        [
            [-1., -1., -1.],
            [-1., -1., 1.],
            [-1., 1., 1.],
            [-1., 1., -1.],
        ],
        [[-1., 1., 1.], [1., 1., 1.], [1., 1., -1.], [-1., 1., -1.]],
        [
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., -1., 1.],
            [-1., -1., 1.],
        ],
    ];
    let mut points = Vec::new();
    let mut indices = Vec::new();
    for radius in [1.0_f64, 2.0, 3.0] {
        for quad in quads {
            let first = points.len() as u32;
            points.extend(quad.map(|point| point.map(|component| component * radius)));
            indices.extend([0, 1, 2, 0, 2, 3].map(|local| first + local));
        }
    }
    let mut draw = Primitive::new(TopologyKind::Triangles, points.into());
    draw.smoothing_groups = Some((1..=indices.len() as u32 / 3).collect());
    draw.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(
            (0..indices.len())
                .map(|corner| [corner as f32, 0.])
                .collect(),
        ),
    ));
    draw.indices = Some(indices);
    draw
}

fn shaded_samples(draw: &Primitive) -> usize {
    // Orthographic camera at +Z. Sample within all shells and away from their diagonals.
    let mut shaded = 0;
    let edge = |a: [f64; 3], b: [f64; 3], [x, y]: [f64; 2]| {
        (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
    };
    for x in 0..5 {
        for y in 0..5 {
            let sample = [f64::from(x) * 0.35 - 0.7, f64::from(y) * 0.35 - 0.64];
            let mut depth = f64::NEG_INFINITY;
            for triangle in draw.indices.as_deref().unwrap().as_chunks::<3>().0 {
                let a = draw.positions.get_f64(triangle[0] as usize);
                let b = draw.positions.get_f64(triangle[1] as usize);
                let c = draw.positions.get_f64(triangle[2] as usize);
                let [wa, wb, wc] = [edge(b, c, sample), edge(c, a, sample), edge(a, b, sample)];
                if wa > 0.0 && wb > 0.0 && wc > 0.0 {
                    let z = (wa * a[2] + wb * b[2] + wc * c[2]) / (wa + wb + wc);
                    if z > depth {
                        depth = z;
                        shaded += 1;
                    }
                }
            }
        }
    }
    shaded
}

fn cache_misses(indices: &[u32]) -> usize {
    let mut cache = Vec::with_capacity(16);
    let mut misses = 0;
    for &vertex in indices {
        if let Some(hit) = cache.iter().position(|&entry| entry == vertex) {
            cache.remove(hit);
        } else {
            misses += 1;
            if cache.len() == 16 {
                cache.remove(0);
            }
        }
        cache.push(vertex);
    }
    misses
}
