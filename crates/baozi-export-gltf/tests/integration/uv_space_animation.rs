use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationExtrapolation,
    AnimationInterpolation, AnimationPointerValue, AnimationTarget, AnimationValues,
    AttributeDomain, Image, ImageData, LogicalMesh, Material, Primitive, Scene, SceneSpace,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TextureTransform,
    TopologyKind, UvOrigin, Vec2,
};
use baozi_eval::SceneEvaluator;
use baozi_postprocess::{ConvertSpace, FlipUVs, PassContext, PostProcessPass};

fn textured_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "normal.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut binding = TextureBinding::new(TextureRole::Normal, texture);
    binding.transform = TextureTransform {
        offset: Vec2::new(0.125, -0.25),
        rotation: 0.5,
        scale: Vec2::new(1.25, 0.5),
        pivot: Vec2::ZERO,
    };
    let mut material = Material::default();
    material.bindings.push(binding);
    let material = scene.add_material(material);
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    primitive.material = Some(material);
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.25, 0.375]]),
    });
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene
}

fn channel(
    property: &str,
    interpolation: AnimationInterpolation,
    values: AnimationValues,
) -> AnimationChannel {
    let mut channel = AnimationChannel::new(
        AnimationTarget::Pointer(format!(
            "/materials/0/normalTexture/extensions/KHR_texture_transform/{property}"
        )),
        interpolation,
        vec![1.0, 3.0],
        values,
    );
    channel.extrapolation = AnimationExtrapolation::SourceDefault;
    channel
}

fn evaluated_transform(scene: &Scene, clip: AnimationClipId, time: f64) -> TextureTransform {
    let mut transform = scene.materials[0].bindings[0].transform;
    let samples = SceneEvaluator::new()
        .evaluate_pointers_at(scene, clip, time)
        .unwrap();
    for (pointer, value) in samples {
        match (pointer.property_name(), value) {
            ("offset", AnimationPointerValue::Vec2(value)) => transform.offset = value.into(),
            ("scale", AnimationPointerValue::Vec2(value)) => transform.scale = value.into(),
            ("rotation", AnimationPointerValue::Scalar(value)) => transform.rotation = value,
            _ => panic!("unexpected pointer sample {pointer}: {value:?}"),
        }
    }
    transform
}

fn first_uv(scene: &Scene) -> Vec2 {
    let TexcoordValues::Vec2(uvs) = &scene.meshes[0].primitives[0].texcoords[0].values else {
        panic!("expected 2D texture coordinates");
    };
    uvs[0].into()
}

fn flip(uv: Vec2) -> Vec2 {
    Vec2::new(uv.x, 1.0 - uv.y)
}

fn assert_reflected_samples(source: &Scene, converted: &Scene, clip: AnimationClipId) {
    for time in [0.0, 1.0, 1.375, 2.0, 2.5, 3.0, 3.5] {
        let from = evaluated_transform(source, clip, time);
        let to = evaluated_transform(converted, clip, time);
        assert_eq!(to.pivot, Vec2::ZERO);
        assert_eq!(to.scale, from.scale);
        assert_eq!(to.rotation, -from.rotation);
        let expected = flip(from.apply(first_uv(source)));
        let actual = to.apply(first_uv(converted));
        assert!(
            (actual - expected).length() < 1e-6,
            "clip {clip:?} at {time}"
        );
    }
}

#[test]
fn flip_preserves_horizontal_offset_keys_with_zero_authored_rotation() {
    let mut source = textured_scene();
    let transform = &mut source.materials[0].bindings[0].transform;
    transform.offset = Vec2::ZERO;
    transform.rotation = 0.0;
    let clip = source.add_animation(AnimationClip::new(
        3.0,
        vec![channel(
            "offset",
            AnimationInterpolation::Linear,
            AnimationValues::Vec2(vec![[0.0, 0.0], [0.5, 0.0]]),
        )],
    ));
    source.validate().unwrap();

    let mut converted = source.clone();
    let target = SceneSpace {
        uv_origin: Some(UvOrigin::BottomLeft),
        ..source.space
    };
    let mut ctx = PassContext::default();
    ConvertSpace::new(target)
        .run(&mut converted, &mut ctx)
        .unwrap();
    assert!(ctx.into_diagnostics().is_empty());
    converted.validate().unwrap();
    assert_eq!(
        evaluated_transform(&converted, clip, 0.0).offset,
        Vec2::new(0.0, 0.5)
    );
    assert_eq!(
        evaluated_transform(&converted, clip, 2.0).offset,
        Vec2::new(0.25, 0.5)
    );
    assert_reflected_samples(&source, &converted, clip);
}

#[test]
fn uv_origin_conversion_preserves_evaluated_texture_transform_animation() {
    use AnimationInterpolation::{CubicSpline, Step};

    let mut source = textured_scene();
    let step = source.add_animation(AnimationClip::new(
        3.0,
        vec![
            channel(
                "offset",
                Step,
                AnimationValues::Vec2(vec![[0.25, 0.5], [0.0, -0.25]]),
            ),
            channel(
                "scale",
                Step,
                AnimationValues::Vec2(vec![[2.0, 0.75], [0.5, -0.25]]),
            ),
            channel("rotation", Step, AnimationValues::Scalar(vec![0.25, 0.75])),
        ],
    ));
    let cubic_offset = source.add_animation(AnimationClip::new(
        3.0,
        vec![channel(
            "offset",
            CubicSpline,
            AnimationValues::Vec2(vec![
                [0.0; 2],
                [0.25, 0.5],
                [-0.25, 0.25],
                [0.0, -0.5],
                [0.0, -0.25],
                [0.0; 2],
            ]),
        )],
    ));
    let cubic_scale = source.add_animation(AnimationClip::new(
        3.0,
        vec![channel(
            "scale",
            CubicSpline,
            AnimationValues::Vec2(vec![
                [0.0; 2],
                [2.0, 0.75],
                [0.0, 0.25],
                [0.0, -0.5],
                [0.5, -0.25],
                [0.0; 2],
            ]),
        )],
    ));
    source.validate().unwrap();

    for pass in [&ConvertSpace::opengl() as &dyn PostProcessPass, &FlipUVs] {
        let mut converted = source.clone();
        let mut ctx = PassContext::default();
        pass.run(&mut converted, &mut ctx).unwrap();
        assert!(ctx.into_diagnostics().is_empty());
        converted.validate().unwrap();
        assert_eq!(converted.space.uv_origin, Some(UvOrigin::BottomLeft));
        assert_eq!(first_uv(&converted), flip(first_uv(&source)));
        assert_eq!(converted[cubic_scale].channels.len(), 2);
        for clip in [step, cubic_offset, cubic_scale] {
            assert_reflected_samples(&source, &converted, clip);
        }

        let reflected = converted.clone();
        ConvertSpace::gltf()
            .run(&mut converted, &mut PassContext::default())
            .unwrap();
        assert_eq!(converted.space, source.space);
        for clip in [step, cubic_offset, cubic_scale] {
            assert_reflected_samples(&reflected, &converted, clip);
        }
    }
}

#[test]
fn coupled_rotation_reports_the_offset_limit_and_remains_evaluable() {
    use AnimationInterpolation::{Bezier, Linear};

    let mut source = textured_scene();
    let clip = source.add_animation(AnimationClip::new(
        3.0,
        vec![
            channel(
                "offset",
                Linear,
                AnimationValues::Vec2(vec![[0.25, 0.5], [0.0, -0.25]]),
            ),
            channel(
                "scale",
                Linear,
                AnimationValues::Vec2(vec![[2.0, 0.75], [0.5, -0.25]]),
            ),
            channel(
                "rotation",
                Bezier,
                AnimationValues::Scalar(vec![0.0, 0.25, -0.5, 1.0, 0.75, 0.0]),
            ),
        ],
    ));
    let mut converted = source.clone();
    let mut ctx = PassContext::default();
    ConvertSpace::opengl()
        .run(&mut converted, &mut ctx)
        .unwrap();
    converted.validate().unwrap();
    let diagnostics = ctx.into_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "space.uv_animation_pointer");
    assert!(diagnostics[0].message.contains("exact UV offset curve"));
    let default = evaluated_transform(&converted, clip, 0.0);
    let expected = flip(evaluated_transform(&source, clip, 0.0).apply(first_uv(&source)));
    assert!((default.apply(first_uv(&converted)) - expected).length() < 1e-6);
    for time in [1.0, 2.0, 3.0] {
        let from = evaluated_transform(&source, clip, time);
        let to = evaluated_transform(&converted, clip, time);
        assert_eq!(to.scale, from.scale);
        assert_eq!(to.rotation, -from.rotation);
        assert_eq!(to.pivot, Vec2::ZERO);
        let expected = Vec2::new(
            default.offset.x + from.offset.x - source.materials[0].bindings[0].transform.offset.x,
            default.offset.y - from.offset.y + source.materials[0].bindings[0].transform.offset.y,
        );
        assert!((to.offset - expected).length() < 1e-6);
    }
}
