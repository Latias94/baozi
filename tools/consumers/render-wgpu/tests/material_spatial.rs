mod common;
use baozi::*;
use baozi_asset_consumer::{Binding, Image, Influences, Sampler, Texture, UvStream};
use baozi_render_wgpu::{
    Control, Error,
    device::{Chunk, DeviceLimits, DevicePlan, IndexWidth, ScalarError, VERTEX_STRIDE},
    material::*,
    spatial::*,
};

#[test]
fn mask_uniform_preserves_inclusive_alpha_coverage() {
    let mut asset = common::asset(3);
    for (base_alpha, cutoff, expected) in [
        (Some(0.7), 0.7_f64.next_down(), 1.0_f32),
        (Some(0.7), 0.7, 1.0),
        (Some(0.7), 0.7_f64.next_up(), 1.0_f32.next_up()),
        (Some(0.75), 0.75, 1.0),
        (Some(0.7), 0.35, 0.5),
        (Some(0.7), 0.35_f64.next_up(), 0.5_f32.next_up()),
        (Some(0.7), 0.175, 0.25),
        // The exact product of F64 0.1 and 0.75 lies just below this cutoff.
        (Some(0.1), 0.07500000000000001, 0.75_f32.next_up()),
        (None, 1.0, 1.0),
        (None, 1.00000001, 1.0_f32.next_up()),
        (None, 1.5, 1.0_f32.next_up()),
        (None, 1e100, 1.0_f32.next_up()),
        (None, 0.50000001, 0.5_f32.next_up()),
        (Some(-0.0), -0.0, 0.0),
        (Some(0.0), 1e-50, 1.0_f32.next_up()),
        (None, 1e-50, f32::from_bits(1)),
        (
            Some(f64::from_bits(10)),
            f64::from_bits(7),
            0.7_f32.next_up(),
        ),
    ] {
        asset.materials[0].factors =
            MaterialFactors::empty().with_pbr_metallic_roughness(base_alpha.map(|alpha| {
                PbrMetallicRoughnessFactors::try_new([1.0; 3], alpha, 0.0, 1.0).unwrap()
            }));
        asset.materials[0].alpha_mode = AlphaMode::mask(cutoff).unwrap();
        let compiled = CompiledMaterial::compile(&asset, Some(0)).unwrap();
        assert_eq!(compiled.alpha_mode.mask_cutoff(), Some(cutoff));
        let cutoff_bits = u32::from_le_bytes(compiled.bytes[44..48].try_into().unwrap());
        assert_eq!(cutoff_bits, expected.to_bits(), "{base_alpha:?} / {cutoff}");
    }
}

#[test]
fn gltf_mask_cutoff_reaches_device_plan_after_detachment() {
    let alpha = 0.7_f64;
    for (cutoff, expected) in [(alpha, 1.0_f32), (alpha.next_up(), 1.0_f32.next_up())] {
        let asset = common::gltf_unlit_asset(alpha, Some(cutoff));
        let (_, detached_alpha) = asset.materials[0]
            .factors
            .pbr_metallic_roughness()
            .unwrap()
            .base_color();
        assert_eq!(detached_alpha.to_bits(), alpha.to_bits());
        let evaluation = common::evaluated(&asset);
        let plan = DevicePlan::prepare(
            &asset,
            &evaluation,
            &[],
            DeviceLimits::default(),
            Control::default(),
        )
        .unwrap();
        let compiled = &plan.materials()[0];
        assert_eq!(compiled.alpha_mode.mask_cutoff(), Some(cutoff));
        let cutoff_bits = u32::from_le_bytes(compiled.bytes[44..48].try_into().unwrap());
        assert_eq!(cutoff_bits, expected.to_bits());
        let chunk = &plan.chunks()[0];
        assert_eq!(mask_alpha_range(chunk, chunk.indices[0]), [1.0; 2]);
    }
}

fn mask_alpha_range(chunk: &Chunk, local: u32) -> [f32; 2] {
    let start = local as usize * VERTEX_STRIDE as usize;
    [12, 28].map(|lane| {
        let offset = start + lane;
        f32::from_le_bytes(chunk.vertices[offset..offset + 4].try_into().unwrap())
    })
}

#[test]
fn textured_mask_reuses_distinct_intervals_at_a_shared_first_corner() {
    let mut asset = common::asset(7);
    asset.materials[0].alpha_mode = AlphaMode::mask(0.75).unwrap();
    let texture = common::image(&mut asset, &[255; 4], 1, 1);
    asset.materials[0].bindings.push(common::binding(
        TextureRole::BaseColor,
        texture,
        0,
        TextureChannelSwizzle::RGBA,
        ColorInterpretation::LinearColor,
    ));
    let mut draws = asset.take_draws();
    let draw = &mut draws[0];
    draw.indices = [0, 1, 2, 0, 3, 4, 0, 5, 6].repeat(32);
    draw.uv_streams.push(UvStream {
        set: 0,
        domain: AttributeDomain::Vertex,
        values: vec![[0.25, 0.25]; 7],
    });
    let high = 0.75_f32.next_up();
    for (vertex, alpha) in draw
        .vertices
        .iter_mut()
        .zip([0.75, high, 0.75, 0.25, 0.5, 1.0, 0.5])
    {
        vertex.color = Some([1.0, 1.0, 1.0, f64::from(alpha)]);
    }
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &[],
        DeviceLimits {
            max_output_vertices: 9,
            ..Default::default()
        },
        Control::default(),
    )
    .unwrap();
    let chunk = &plan.chunks()[0];
    assert_eq!(chunk.vertex_sources, [0, 1, 2, 0, 3, 4, 0, 5, 6]);
    for (triangle, expected) in chunk
        .indices
        .chunks_exact(3)
        .zip([[0.75, high], [0.25, 0.75], [0.5, 1.0]].into_iter().cycle())
    {
        assert_eq!(mask_alpha_range(chunk, triangle[0]), expected);
    }
}

#[test]
fn mask_reuses_coverage_equivalent_first_corners() {
    for (cutoff, channels, alphas, bounds) in [
        (
            0.5,
            TextureChannelSwizzle::RGB,
            [0.75, 0.875, 0.8125, 1.0],
            [0.75; 2],
        ),
        (
            0.5,
            TextureChannelSwizzle::RGBA,
            [0.75, 0.0, 0.5, -0.0],
            [0.0, 0.75],
        ),
        (
            0.75,
            TextureChannelSwizzle::RGBA,
            [f64::from(0.75_f32.next_down()), 0.25, 0.5, 0.0],
            [0.0; 2],
        ),
        (
            0.0,
            TextureChannelSwizzle::RGBA,
            [0.5, 1.0, 0.75, 0.0],
            [1.0; 2],
        ),
        (
            1.0_f64.next_up(),
            TextureChannelSwizzle::RGBA,
            [0.5, 1.0, 0.75, 0.0],
            [1.0; 2],
        ),
    ] {
        let mut asset = common::asset(4);
        asset.materials[0].alpha_mode = AlphaMode::mask(cutoff).unwrap();
        let texture = common::image(&mut asset, &[255, 255, 255, 0], 1, 1);
        asset.materials[0].bindings.push(common::binding(
            TextureRole::BaseColor,
            texture,
            0,
            channels,
            ColorInterpretation::LinearColor,
        ));
        let mut draws = asset.take_draws();
        draws[0].indices = vec![0, 1, 2, 0, 2, 3];
        draws[0].uv_streams.push(UvStream {
            set: 0,
            domain: AttributeDomain::Vertex,
            values: vec![[0.25, 0.25]; 4],
        });
        for (vertex, alpha) in draws[0].vertices.iter_mut().zip(alphas) {
            vertex.color = Some([1.0, 1.0, 1.0, alpha]);
        }
        asset.replace_draws(draws).unwrap();
        let evaluation = common::evaluated(&asset);
        let plan = DevicePlan::prepare(
            &asset,
            &evaluation,
            &[],
            DeviceLimits {
                max_output_vertices: 4,
                max_chunks: 1,
                ..Default::default()
            },
            Control::default(),
        )
        .unwrap();
        let chunk = &plan.chunks()[0];
        assert_eq!(chunk.indices, [0, 1, 2, 0, 2, 3]);
        assert_eq!(mask_alpha_range(chunk, 0), bounds);
        assert_eq!(
            &chunk.vertices[3 * 64 + 60..4 * 64],
            &(alphas[3] as f32).to_le_bytes()
        );
    }
}

#[test]
fn mixed_mask_triangles_pack_alpha_ranges_at_the_first_corner() {
    let mut asset = common::asset(6);
    asset.materials[0].alpha_mode = AlphaMode::mask(0.51225).unwrap();
    let mut draws = asset.take_draws();
    let draw = &mut draws[0];
    let source_indices = [0, 1, 2, 3, 4, 5, 0, 4, 5, 0, 5, 4, 1, 2, 0];
    draw.indices = source_indices.to_vec();
    let alphas = [
        0.75,
        f64::from(0.75_f32.next_up()),
        0.75,
        0.25,
        f64::from(0.25_f32.next_down()),
        0.25,
    ];
    for (vertex, alpha) in draw.vertices.iter_mut().zip(alphas) {
        vertex.color = Some([1.0, 1.0, 1.0, alpha]);
    }
    draw.uv_streams = vec![UvStream {
        set: 3,
        domain: AttributeDomain::Vertex,
        values: (0..6).map(|i| [f64::from(i) / 8.0, -0.0]).collect(),
    }];
    draw.influences = Some(Influences {
        offsets: (0..=6).collect(),
        joints: (0..6).collect(),
        weights: vec![1.0; 6],
    });
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let ranges = [
        [0.75; 2],
        [0.25; 2],
        [0.25_f32.next_down(), 0.75],
        [0.25_f32.next_down(), 0.75],
        [0.75_f32.next_up(); 2],
    ];
    for index_width in [IndexWidth::U16, IndexWidth::U32] {
        let limits = DeviceLimits {
            index_width,
            ..DeviceLimits::default()
        };
        let prepare =
            |limits| DevicePlan::prepare(&asset, &evaluation, &[], limits, Control::default());
        let joined = prepare(limits).unwrap();
        assert_eq!(joined.chunks().len(), 1);
        let chunk = &joined.chunks()[0];
        assert_eq!(chunk.vertex_sources, [0, 1, 2, 3, 4, 5, 0]);
        assert_eq!(chunk.indices, [0, 1, 2, 3, 4, 5, 6, 4, 5, 6, 5, 4, 1, 2, 0]);
        let stride = VERTEX_STRIDE as usize;
        let duplicate = &chunk.vertices[6 * stride..7 * stride];
        assert_eq!(&chunk.vertices[..12], &duplicate[..12]);
        assert_eq!(&chunk.vertices[16..28], &duplicate[16..28]);
        assert_eq!(&chunk.vertices[32..stride], &duplicate[32..]);
        assert_eq!(&chunk.uv_bytes[..8], &chunk.uv_bytes[48..56]);
        let rows = chunk.influences.as_ref().unwrap();
        assert_eq!(rows.offsets, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(rows.joints[0], rows.joints[6]);
        assert_eq!(rows.weights[0], rows.weights[6]);
        let index_bytes = (source_indices.len() as u64 * index_width.bytes() + 3) & !3;
        assert_eq!(
            joined.gpu_bytes(),
            7 * (VERTEX_STRIDE + 8) + index_bytes + 32
        );
        assert!(matches!(
            prepare(DeviceLimits {
                max_output_vertices: 6,
                ..limits
            }),
            Err(Error::Limit {
                dimension: "output vertices",
                requested: 7,
                limit: 6,
            })
        ));

        let split = prepare(DeviceLimits {
            max_vertices_per_chunk: 6,
            max_output_vertices: 11,
            ..limits
        })
        .unwrap();
        assert_eq!(split.chunks().len(), 2);
        assert_eq!(split.chunks()[0].elements, 0..2);
        assert_eq!(split.chunks()[1].elements, 2..5);
        assert_eq!(split.chunks()[1].vertex_sources, [0, 4, 5, 1, 2]);
        for plan in [&joined, &split] {
            for chunk in plan.chunks() {
                let origin = &chunk.uniform_bytes()[12..16];
                let cutoff = &plan.materials()[chunk.compiled_material].bytes[44..48];
                assert_eq!(origin, cutoff);
                assert_eq!(
                    chunk
                        .indices
                        .iter()
                        .map(|&i| chunk.vertex_sources[i as usize])
                        .collect::<Vec<_>>(),
                    source_indices[chunk.elements.start * 3..chunk.elements.end * 3]
                );
                assert_eq!(
                    chunk
                        .indices
                        .chunks_exact(3)
                        .map(|triangle| mask_alpha_range(chunk, triangle[0]))
                        .collect::<Vec<_>>(),
                    ranges[chunk.elements.clone()]
                );
            }
        }
    }

    let mut draws = asset.take_draws();
    draws[0].indices = vec![0, 1, 2, 0, 1, 2, 3, 4, 0, 0, 4, 5];
    asset.replace_draws(draws).unwrap();
    let evaluation = common::evaluated(&asset);
    let plan = DevicePlan::prepare(
        &asset,
        &evaluation,
        &[],
        DeviceLimits {
            max_indices_per_chunk: 6,
            max_output_vertices: 7,
            ..Default::default()
        },
        Control::default(),
    )
    .unwrap();
    let second = &plan.chunks()[1];
    assert_eq!(second.vertex_sources, [3, 4, 0, 5]);
    assert_eq!(second.indices, [0, 1, 2, 2, 1, 3]);
    assert_eq!(mask_alpha_range(second, 2), [0.25_f32.next_down(), 0.75]);
}

#[test]
fn independent_numeric_brdf_emission_and_spatial_vectors() {
    assert!((srgb_to_linear(0.5) - 0.21404114048223255).abs() < 1e-15);
    let mr = mr_brdf([0.5; 3], 0.0, 1.0, 1.0, 1.0, 1.0, 1.0);
    assert!((mr[0] - 0.49 / std::f64::consts::PI).abs() < 1e-14);
    let coat = (1.0 - 0.5 * 0.04) * mr[0] + 0.5 * 0.04 / (4.0 * std::f64::consts::PI);
    assert!((coat - 0.15444395677637524).abs() < 1e-14);
    assert!((charlie_brdf(0.5, 0.5, 0.5, 1.0) - 0.17086246915557465).abs() < 1e-12);
    let integrals = [
        (64, 128, 0.35631054879613216),
        (128, 256, 0.3562942485648036),
        (256, 512, 0.356290425353786),
    ];
    let mut previous_error = f64::INFINITY;
    for (no_l_steps, phi_steps, expected) in integrals {
        let actual = sheen_albedo(0.5, 1.0, no_l_steps, phi_steps);
        assert!(
            (actual - expected).abs() < 1e-12,
            "{no_l_steps}x{phi_steps}: {actual} != {expected}"
        );
        let error = (actual - 0.356290425353786).abs();
        assert!(error < previous_error);
        previous_error = error;
    }
    assert_eq!(range_attenuation(2.0, Some(4.0)), 225.0 / 256.0);
    assert_eq!(spot_attenuation(0.75, 1.0, 0.5), 0.25);
    let asset = common::asset(3);
    let evaluation = common::evaluated(&asset);
    let mut world = IDENTITY;
    world[3][2] = 3.0;
    let camera = camera(
        &asset,
        &evaluation,
        CameraInput::Explicit {
            projection: CameraProjection::perspective(
                LocalAxes::STANDARD,
                std::f64::consts::FRAC_PI_2,
                Some(1.0),
                1.0,
                Some(10.0),
            )
            .unwrap(),
            world,
        },
        64,
        64,
    )
    .unwrap();
    let clip = project(camera.view_projection, [0.0, 0.0, 0.0, 1.0]);
    assert!((clip[2] / clip[3] - 20.0 / 27.0).abs() < 1e-12);
    world[0][0] = 2.0;
    assert!(matches!(
        camera_for_test(&asset, &evaluation, world),
        Err(Error::NonRigidSpatialPose { .. })
    ));
}

#[test]
fn camera_projection_uses_the_f64_range_until_uniform_upload() {
    let asset = common::asset(3);
    let evaluation = common::evaluated(&asset);
    let frame_for = |projection| {
        camera(
            &asset,
            &evaluation,
            CameraInput::Explicit {
                projection,
                world: IDENTITY,
            },
            64,
            64,
        )
    };
    let far = 1e308;
    let projection =
        CameraProjection::perspective(LocalAxes::STANDARD, 1.0, None, 10.0, Some(far)).unwrap();
    let frame = frame_for(projection).unwrap();
    assert_eq!(frame.view_projection[3][2], -10.0);
    let near_clip = project(frame.view_projection, [0.0, 0.0, -10.0, 1.0]);
    let far_clip = project(frame.view_projection, [0.0, 0.0, -far, 1.0]);
    assert_eq!(near_clip, [0.0, 0.0, 0.0, 10.0]);
    assert_eq!(far_clip, [0.0, 0.0, far, far]);

    let projection =
        CameraProjection::orthographic(LocalAxes::STANDARD, 1.0, 1.0, 1e-50, 10.0).unwrap();
    let frame = frame_for(projection).unwrap();
    assert!(matches!(
        uniform_scalar(frame.view_projection[3][2], 14),
        Err(Error::Scalar {
            kind: ScalarError::Underflow,
            ..
        })
    ));

    for (projection, reason) in [
        (
            CameraProjection::perspective(
                LocalAxes::STANDARD,
                std::f64::consts::PI.next_down(),
                Some(f64::MAX),
                1.0,
                None,
            )
            .unwrap(),
            "perspective horizontal scale underflow",
        ),
        (
            CameraProjection::orthographic(LocalAxes::STANDARD, 1.0, 1.0, f64::from_bits(1), 10.0)
                .unwrap(),
            "orthographic depth offset underflow",
        ),
    ] {
        assert!(matches!(
            frame_for(projection),
            Err(Error::InvalidAsset(actual)) if actual == reason
        ));
    }
}

fn camera_for_test(
    asset: &baozi_asset_consumer::ApplicationAsset,
    evaluation: &baozi_asset_consumer::EvaluatedAsset,
    world: baozi_asset_consumer::EvaluationMatrix,
) -> baozi_render_wgpu::Result<CameraFrame> {
    camera(
        asset,
        evaluation,
        CameraInput::Explicit {
            projection: CameraProjection::orthographic(LocalAxes::STANDARD, 2.0, 1.0, 1.0, 10.0)
                .unwrap(),
            world,
        },
        64,
        64,
    )
}

#[test]
fn uv1_affine_after_origin_mapping_and_unlit_inactive_closure() {
    let mut asset = common::asset(3);
    asset.images.push(Image {
        name: None,
        encoded_bytes: vec![].into(),
        media_type: None,
    });
    asset.textures.push(Texture {
        name: None,
        image: 0,
        sampler: 0,
    });
    asset.samplers.push(Sampler {
        name: None,
        is_implicit_default: false,
        state: SamplerState::CANONICAL_DEFAULT,
    });
    asset.materials[0].bindings.push(Binding {
        role: TextureRole::BaseColor,
        texture: 0,
        uv_set: 1,
        channel_mapping: TextureChannelSwizzle::RGBA,
        color_interpretation: ColorInterpretation::SrgbColor,
        transform: TextureTransform::try_new(
            Vec2::new(0.125, 0.25),
            std::f32::consts::FRAC_PI_2,
            Vec2::new(2.0, 0.5),
        )
        .unwrap(),
        strength: TextureStrength::try_new(0.25).unwrap(),
        blend: TextureBlendOperation::Replace,
        source_key: None,
    });
    asset.materials[0].bindings.push(Binding {
        role: TextureRole::Normal,
        texture: usize::MAX,
        uv_set: 0,
        channel_mapping: TextureChannelSwizzle::RGB,
        color_interpretation: ColorInterpretation::Data,
        transform: TextureTransform::IDENTITY,
        strength: TextureStrength::try_new(1.0).unwrap(),
        blend: TextureBlendOperation::Replace,
        source_key: None,
    });
    let compiled = CompiledMaterial::compile(&asset, Some(0)).unwrap();
    assert_eq!(compiled.active_uv_sets, vec![1]);
    assert!(compiled.slots[NORMAL].is_none());
    let uv = compiled.slots[BASE].unwrap().coordinate([0.25, 0.125]);
    assert!((uv[0] - 0.0625).abs() < 1e-6 && (uv[1] - 0.75).abs() < 1e-6);
    asset.space.uv_origin = UvOrigin::LowerLeft;
    let lower = CompiledMaterial::compile(&asset, Some(0)).unwrap().slots[BASE]
        .unwrap()
        .coordinate([0.25, 0.125]);
    assert!((lower[1] - 0.25).abs() < 1e-6);
    assert_eq!(compiled.bytes.len(), 560);
}

#[test]
fn bounded_sheen_table_agrees_with_independent_converged_reference() {
    let (bytes, work) =
        baozi_render_wgpu::renderer::sheen_table(2_097_152, baozi_render_wgpu::Control::default())
            .unwrap();
    assert_eq!(bytes.len(), 32 * 32 * 2);
    assert_eq!(work, 2_097_152);
    let energy = |x: usize| {
        let offset = (31 * 32 + x) * 2;
        half::f16::from_bits(u16::from_le_bytes([bytes[offset], bytes[offset + 1]])).to_f64()
    };
    let coordinate: f64 = (0.5 - 0.001) / 0.999 * 31.0;
    let left = coordinate.floor() as usize;
    let fraction = coordinate - left as f64;
    let interpolated = energy(left) * (1.0 - fraction) + energy(left + 1) * fraction;
    // Independent preparation's 256x512 midpoint integral, not this table's own sample.
    assert!((interpolated - 0.356290425353786).abs() < 0.003);
    // Independent NoL/azimuth midpoint calculation of the published fit. This
    // intentionally exceeds one; an energy clamp would hide its grazing behavior.
    let grazing = half::f16::from_bits(u16::from_le_bytes([bytes[0], bytes[1]])).to_f64();
    assert!((grazing - 4.497436310601021).abs() < 0.004);
    for pair in bytes.chunks_exact(2) {
        let energy = half::f16::from_bits(u16::from_le_bytes([pair[0], pair[1]])).to_f64();
        assert!(energy.is_finite() && energy >= 0.0);
    }
    for (steps, raw_expected) in [
        (64, 4.480886035754134),
        (128, 4.455474154669953),
        (256, 4.434474762298661),
    ] {
        let raw = sheen_albedo(0.001, 0.045, steps, steps * 2);
        assert!((raw - raw_expected).abs() < 1e-11);
        assert!(raw > 1.0);
    }
}

#[test]
fn bounded_sheen_scaling_has_nonnegative_symmetric_layer_weights() {
    let ev = 4.497436310601021;
    let el = 0.35631054879613216;
    for (color, expected_substrate) in [(0.0, 1.0), (0.25, 0.75), (1.0, 0.0)] {
        let forward = sheen_layer_weights(ev, el, color).unwrap();
        let reverse = sheen_layer_weights(el, ev, color).unwrap();
        assert_eq!(forward, reverse);
        assert!((forward.0 - 0.22234889633520205).abs() < 1e-15);
        assert_eq!(forward.1, expected_substrate);
    }
    let ordinary = sheen_layer_weights(0.25, 0.5, 0.5).unwrap();
    assert_eq!(ordinary, (1.0, 0.75));
    // Independent reciprocal after the raw grazing cell is quantized to R16F.
    let packed = sheen_layer_weights(4.49609375, 4.49609375, 1.0).unwrap();
    assert!((packed.0 - 0.22241529105125976).abs() < 1e-15);
    assert_eq!(packed.1, 0.0);
    assert!(sheen_layer_weights(f64::NAN, el, 1.0).is_err());
    assert!(sheen_layer_weights(ev, -0.1, 1.0).is_err());
    assert!(sheen_layer_weights(ev, el, 1.1).is_err());
    // Independent raw grazing BRDF; bounded scaling is a separate consumer policy.
    assert!((charlie_brdf(0.001, 0.001, 0.001, 0.045) - 5240.180562185577).abs() < 1e-8);
}

#[test]
fn zero_transmission_and_thickness_do_not_activate_bindings_or_image_uv_closure() {
    let mut asset = common::asset(3);
    asset.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    asset.materials[0].factors = asset.materials[0]
        .factors
        .with_transmission(Some(TransmissionFactors::try_new(0.0).unwrap()))
        .with_thickness(Some(ThicknessFactors::try_new(0.0).unwrap()));
    asset.images.push(Image {
        name: None,
        encoded_bytes: b"inactive undecodable payload".to_vec().into(),
        media_type: Some("image/png".into()),
    });
    asset.samplers.push(Sampler {
        name: None,
        is_implicit_default: false,
        state: SamplerState::CANONICAL_DEFAULT,
    });
    asset.textures.push(Texture {
        name: None,
        image: 0,
        sampler: 0,
    });
    asset.materials[0].bindings = [TextureRole::Transmission, TextureRole::Thickness]
        .into_iter()
        .map(|role| Binding {
            role,
            texture: 0,
            uv_set: 7,
            channel_mapping: TextureChannelSwizzle::RED,
            color_interpretation: ColorInterpretation::Data,
            transform: TextureTransform::IDENTITY,
            strength: TextureStrength::try_new(1.0).unwrap(),
            blend: TextureBlendOperation::Replace,
            source_key: None,
        })
        .collect();
    let original = asset.materials[0].factors;
    let compiled = CompiledMaterial::compile(&asset, Some(0)).unwrap();
    assert!(compiled.active_uv_sets.is_empty() && compiled.slots.iter().all(Option::is_none));
    let images = baozi_render_wgpu::images::PreparedImages::prepare(
        &asset,
        &[compiled],
        Default::default(),
        Default::default(),
    )
    .unwrap();
    assert!(images.variants().is_empty());
    assert_eq!(asset.materials[0].factors, original);
    assert_eq!(original.transmission().unwrap().factor(), 0.0);
    assert_eq!(original.thickness().unwrap().thickness(), 0.0);
    for factors in [
        original.with_transmission(Some(TransmissionFactors::try_new(0.25).unwrap())),
        original.with_thickness(Some(ThicknessFactors::try_new(0.25).unwrap())),
    ] {
        asset.materials[0].factors = factors;
        assert!(matches!(
            CompiledMaterial::compile(&asset, Some(0)),
            Err(Error::UnsupportedMaterial {
                feature: "transmission or thickness",
                ..
            })
        ));
    }
}
