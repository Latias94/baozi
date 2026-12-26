use baozi_core::*;

#[path = "../core/scene.rs"]
mod scene;
#[path = "../core/validation.rs"]
mod validation;

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    )
}

#[test]
fn math_uses_column_major_transforms_and_preserves_array_components() {
    let transform = Mat4::from_trs(
        [3.0, -2.0, 9.0].into(),
        Quat::IDENTITY,
        [2.0, 3.0, 4.0].into(),
    );
    let point = Vec3::new(1.0, 1.0, 1.0);
    assert_eq!(transform.transform_point3(point), Vec3::new(5.0, 1.0, 13.0));
    assert_eq!(transform.transform_vector3(point), Vec3::new(2.0, 3.0, 4.0));
    let restored = transform
        .inverse()
        .unwrap()
        .transform_point3(transform.transform_point3(point));
    assert!((restored - point).length() < 1e-5);
    assert_eq!(
        Vec3::new(1.0, 0.0, 0.0).cross(Vec3::new(0.0, 1.0, 0.0)),
        Vec3::new(0.0, 0.0, 1.0)
    );
    assert_eq!(Vec3::ZERO.normalize_or_zero(), Vec3::ZERO);
    assert!(
        Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::ZERO)
            .inverse()
            .is_none()
    );

    let rotated = Mat4::from_trs(
        [5.0, 7.0, 11.0].into(),
        Quat::from_xyzw(0.0, 0.0, 2.0, 2.0),
        [2.0, 3.0, 4.0].into(),
    );
    assert_eq!(
        rotated.transform_point3([1.0, 1.0, 1.0].into()),
        [2.0, 9.0, 15.0].into()
    );
}

#[test]
fn quaternion_operations_cover_non_unit_and_extreme_magnitudes() {
    let rotation = Quat::from_xyzw(1.0, -2.0, 3.0, 4.0);
    assert_eq!(rotation.length_squared(), 30.0);
    assert_eq!(rotation.length(), 30.0_f32.sqrt());
    assert_eq!(rotation.dot(Quat::from_xyzw(2.0, 3.0, 5.0, 7.0)), 39.0);
    assert_eq!(rotation.conjugate(), [-1.0, 2.0, -3.0, 4.0].into());
    assert!((rotation.normalize().unwrap().length() - 1.0).abs() < 1e-6);
    let product = rotation * rotation.inverse().unwrap();
    assert!(product.dot(Quat::IDENTITY) > 1.0 - 1e-6);
    assert!(product.to_array()[..3].iter().all(|part| part.abs() < 1e-6));

    let tiny = Quat::from_xyzw(f32::from_bits(1), 0.0, 0.0, 0.0);
    let huge = Quat::from_xyzw(f32::MAX, -f32::MAX, 0.0, 0.0);
    assert_eq!(tiny.normalize(), Some([1.0, 0.0, 0.0, 0.0].into()));
    assert!(tiny.inverse().is_none());
    assert_eq!(
        huge.normalize(),
        Some(
            [
                std::f32::consts::FRAC_1_SQRT_2,
                -std::f32::consts::FRAC_1_SQRT_2,
                0.0,
                0.0
            ]
            .into()
        )
    );
    for invalid in [
        Quat::from([0.0; 4]),
        Quat::from_xyzw(0.0, 0.0, 0.0, f32::NAN),
        Quat::from_xyzw(f32::INFINITY, 0.0, 0.0, 1.0),
    ] {
        assert!(invalid.normalize().is_none());
        assert!(invalid.inverse().is_none());
        assert_eq!(invalid.normalize_or_identity(), Quat::IDENTITY);
    }
}

#[test]
fn quaternion_slerp_takes_the_short_arc_and_stays_normalized() {
    let turn = Quat::from_xyzw(0.0, 0.0, 3.0, 0.0);
    let halfway = Quat::IDENTITY.slerp(turn, 0.5);
    let angle = std::f32::consts::FRAC_1_SQRT_2;
    assert_eq!(halfway, [0.0, 0.0, angle, angle].into());
    assert_eq!(halfway.slerp(-halfway, 0.5), halfway);
    let almost_identity = Quat::from_xyzw(0.0, 0.0, -0.0002, -1.0);
    let nearby = Quat::IDENTITY.slerp(almost_identity, 0.5);
    assert!((nearby.z - 0.0001).abs() < 1e-7);
    assert!((nearby.length() - 1.0).abs() < 1e-6);
}

#[test]
fn quaternion_slerp_extrapolates_tiny_arcs_at_constant_angular_speed() {
    for (start, end, magnitude) in [
        (
            Quat::IDENTITY,
            Quat::from_xyzw(0.0, 0.0, 2.0_f32.powi(-80), 1.0),
            2.0_f32.powi(80),
        ),
        (
            Quat::from_xyzw(0.0, 0.0, 20_000.0, 20_001.0),
            Quat::from_xyzw(0.0, 0.0, 20_001.0, 20_002.0),
            1e9,
        ),
    ] {
        let [_, _, start_z, start_w] = start.to_array().map(f64::from);
        let [_, _, end_z, end_w] = end.to_array().map(f64::from);
        let start_angle = start_z.atan2(start_w);
        let arc = (start_w * end_z - start_z * end_w).atan2(start_z * end_z + start_w * end_w);
        for factor in [-magnitude, magnitude] {
            let (sin, cos) = (start_angle + f64::from(factor) * arc).sin_cos();
            let expected = [0.0, 0.0, sin, cos];
            let actual = start.slerp(end, factor).to_array().map(f64::from);
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(actual, expected)| (actual - expected).abs() < 1e-6),
                "factor {factor}: got {actual:?}, expected {expected:?}"
            );
        }
    }
}

#[test]
fn quaternion_slerp_returns_normalized_endpoints_without_flipping_their_signs() {
    let start = Quat::from_xyzw(0.0, 0.0, 3.0, 4.0);
    let end = Quat::from_xyzw(0.0, 0.0, -5.0, -12.0);
    assert_eq!(start.slerp(end, 0.0), [0.0, 0.0, 0.6, 0.8].into());
    assert_eq!(
        start.slerp(end, 1.0),
        [0.0, 0.0, -5.0 / 13.0, -12.0 / 13.0].into()
    );
}

#[test]
fn aabb_operations_enclose_finite_points_and_round_outward() {
    let first = Vec3::new(4.0, 5.0, 6.0);
    let second = Vec3::new(-2.0, 1.0, -3.0);
    let bounds = Aabb::new([-2.0, 1.0, -3.0].into(), first);
    assert_eq!(Aabb::from_points([first, second]), Some(bounds));
    assert_eq!(Aabb::new(first, first).extend_point(second), bounds);
    assert_eq!(
        Aabb::new(first, first).union(Aabb::new(second, second)),
        bounds
    );
    assert_eq!(bounds.center(), [1.0, 3.0, 1.5].into());
    assert_eq!(bounds.extents(), [6.0, 4.0, 9.0].into());
    assert!(bounds.is_valid());
    assert!(!Aabb::new(first, second).is_valid());
    assert!(Aabb::from_points([]).is_none());
    assert!(Aabb::from_points([first, [f32::NAN, 0.0, 0.0].into()]).is_none());
    assert_eq!(
        Aabb::new([f32::MAX; 3].into(), [f32::MAX; 3].into()).center(),
        [f32::MAX; 3].into()
    );

    let between = (1.0 + f64::from(1.0_f32.next_up())) / 2.0;
    let wide = f64::from(f32::MAX);
    let bounds = Aabb::try_from_f64_extrema([-wide, between, 0.0], [wide, between, 0.0]).unwrap();
    assert_eq!(bounds.min, [-f32::MAX, 1.0, 0.0].into());
    assert_eq!(bounds.max, [f32::MAX, 1.0_f32.next_up(), 0.0].into());
    assert!(Aabb::try_from_f64_extrema([-wide.next_up(); 3], [wide; 3]).is_none());
    assert!(Aabb::try_from_f64_extrema([0.0; 3], [wide.next_up(); 3]).is_none());
    assert!(Aabb::try_from_f64_extrema([between; 3], [1.0; 3]).is_none());
    assert!(Aabb::try_from_f64_extrema([0.0; 3], [f64::NAN; 3]).is_none());
}

#[test]
fn inverse_rejects_linearly_dependent_rows() {
    for columns in [
        [
            [-2.0, -1.0, -5.0, 0.0],
            [-2.0, -2.0, -8.0, 0.0],
            [-2.0, 2.0, 4.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
        [
            [96_156.0, 389_799.0, -219_848.0, 1_705_249.0],
            [268_579.0, 51_227.0, -175_814.0, 773_888.0],
            [-376_708.0, 109_354.0, 216_765.0, -482_176.0],
            [-457_603.0, -305_908.0, -332_665.0, -709_997.0],
        ],
    ] {
        let inverse = Mat4::from_cols_array_2d(columns).inverse();
        assert!(inverse.is_none(), "computed inverse: {inverse:?}");
    }
}

#[test]
fn inverse_accepts_widely_scaled_axes_and_large_affine_translation() {
    let small = 2.0_f32.powi(-90);
    let large = 2.0_f32.powi(90);
    let translation = 2.0_f32.powi(110);
    let matrix = Mat4::from_cols_array_2d([
        [large, large, 0.0, 0.0],
        [small, -small, 0.0, 0.0],
        [0.0, 0.0, 2.0, 0.0],
        [translation, translation, 0.0, 1.0],
    ]);
    let expected = Mat4::from_cols_array_2d([
        [0.5 / large, 0.5 / small, 0.0, 0.0],
        [0.5 / large, -0.5 / small, 0.0, 0.0],
        [0.0, 0.0, 0.5, 0.0],
        [-translation / large, 0.0, 0.0, 1.0],
    ]);
    assert_eq!(matrix.inverse(), Some(expected));
}

#[test]
fn world_transforms_and_base_bounds_include_instanced_deformed_meshes() {
    let mut scene = Scene::default();
    for index in 0..1024u32 {
        scene.nodes.push({
            let mut node = Node::default();
            node.parent = index.checked_sub(1).map(NodeId);
            node.children = (index < 1023)
                .then(|| NodeId(index + 1))
                .into_iter()
                .collect();
            node.transform = if index % 2 == 0 {
                AuthoredTransform::Trs {
                    translation: [1.0, 0.0, 0.0].into(),
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                }
            } else {
                AuthoredTransform::Matrix(Mat4::from_trs(
                    [1.0, 0.0, 0.0].into(),
                    Quat::IDENTITY,
                    Vec3::ONE,
                ))
            };
            node
        });
    }
    scene.roots.push(NodeId(0));
    scene.nodes[1023].mesh_instances.push(MeshInstanceId(0));
    let mut primitive = triangle();
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0, 0, 0],
        weights: vec![1.0; 3],
    });
    primitive
        .morph_deltas
        .push(
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[100.0, 0.0, 0.0]],
            })),
        );
    scene.meshes.push({
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.morph_targets = vec![MorphTargetInfo::default()];
        mesh.default_morph_weights = vec![0.5];
        mesh
    });
    scene
        .skins
        .push(Skin::new(vec![NodeId(0)], vec![Mat4::IDENTITY]));
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(1023));
        instance.instance_transforms = None;
        instance.skin = Some(SkinId(0));
        instance.morph_weights = Some(vec![1.0]);
        instance.metadata = MetadataMap::new();
        instance
    });
    scene.validate().unwrap();
    assert_eq!(
        scene.compute_world_transforms()[1023].transform_point3(Vec3::ZERO),
        Vec3::new(1024.0, 0.0, 0.0)
    );
    let bounds = scene.compute_bounds().unwrap();
    assert_eq!(bounds.min, [1024.0, 0.0, 0.0].into());
    assert_eq!(bounds.max, [1026.0, 1.0, 0.0].into());
}

#[test]
fn world_transforms_follow_the_first_listed_path_to_a_shared_node() {
    let node = |offset, parent, children| {
        let mut node = Node::new();
        node.parent = parent;
        node.children = children;
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(offset, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        node
    };
    let scene = Scene {
        roots: vec![NodeId(1), NodeId(0)],
        nodes: vec![
            node(100.0, None, vec![NodeId(4)]),
            node(10.0, None, vec![NodeId(3), NodeId(2)]),
            node(200.0, Some(NodeId(1)), vec![NodeId(4)]),
            node(20.0, Some(NodeId(1)), vec![NodeId(4)]),
            node(3.0, Some(NodeId(0)), vec![]),
        ],
        ..Default::default()
    };
    let worlds = scene.compute_world_transforms();
    assert_eq!(
        worlds[4].transform_point3(Vec3::ZERO),
        Vec3::new(33.0, 0.0, 0.0)
    );
}

#[test]
fn bounds_reject_transformed_f64_overflow_in_validated_scene() {
    let scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![{
            let mut node = Node::new();
            node.transform = AuthoredTransform::Trs {
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: [2.0, 1.0, 1.0].into(),
            };
            node.mesh_instances = vec![MeshInstanceId(0)];
            node
        }],
        mesh_instances: vec![{
            let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
            instance.instance_transforms = None;
            instance.skin = None;
            instance.morph_weights = None;
            instance.metadata = MetadataMap::new();
            instance
        }],
        meshes: vec![LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            Positions::F64(vec![[1.0, 2.0, 3.0], [f64::MAX, 0.0, 0.0]]),
        )])],
        ..Default::default()
    }
    .into_validated()
    .unwrap();
    assert_eq!(scene.compute_bounds(), None);
}

#[test]
fn validation_rejects_cycles_invalid_ids_and_attribute_layouts() {
    let mut scene = Scene::default();
    scene.nodes.push({
        let mut node = Node::new();
        node.parent = Some(NodeId(0));
        node.children = vec![NodeId(0)];
        node
    });
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::CycleDetected(_))
    ));
    scene.nodes[0].parent = Some(NodeId(17));
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidId { .. })
    ));

    let mut primitive = triangle();
    primitive.indices = Some(vec![0, 1]);
    scene = Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        ..Default::default()
    };
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::TopologyMismatch { .. })
    ));
    scene.meshes[0].primitives[0].indices = Some(vec![0, 1, 9]);
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidIndex { .. })
    ));
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Corner,
        values: vec![[0.0, 0.0, 1.0]],
    });
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::AttributeLengthMismatch(_))
    ));
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.normals = None;
    primitive.positions = Positions::F64(vec![[f64::INFINITY, 0.0, 0.0]; 3]);
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::NonFiniteValue(_))
    ));
}

#[test]
fn validates_skin_animation_light_camera_and_keeps_linear_rgb_unchanged() {
    let mut scene = Scene::default();
    scene.lights.push({
        let mut light = Light::default();
        light.color = [0.0, 0.0, 1.0];
        light.intensity = 17.0;
        light
    });
    scene.metadata.insert(
        "vendor data".into(),
        MetadataValue::Array(vec![
            MetadataValue::Map(MetadataMap::from([(
                "flag".into(),
                MetadataValue::Bool(true),
            )])),
            MetadataValue::Null,
        ]),
    );
    scene.validate().unwrap();
    assert_eq!(scene.lights[0].color, [0.0, 0.0, 1.0]);
    assert_eq!(scene.lights[0].intensity, 17.0);
    assert_eq!(
        scene.metadata["vendor data"],
        MetadataValue::Array(vec![
            MetadataValue::Map(MetadataMap::from([(
                "flag".into(),
                MetadataValue::Bool(true)
            )])),
            MetadataValue::Null
        ])
    );
    scene.lights[0].intensity = -1.0;
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidLight(_))
    ));
    scene.lights[0].intensity = 1.0;
    scene
        .cameras
        .push(Camera::new(CameraProjection::Perspective {
            yfov: 0.0,
            aspect_ratio: None,
            znear: 0.1,
            zfar: None,
        }));
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidCamera(_))
    ));
    scene.cameras.clear();
    scene.nodes.push(Node::default());
    scene.roots.push(NodeId(0));
    scene.skins.push(Skin::new(vec![NodeId(0)], vec![]));
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidSkin(_))
    ));
    scene.skins.clear();
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![{
            let mut channel = AnimationChannel::new(
                AnimationTarget::NodeTranslation(NodeId(0)),
                AnimationInterpolation::Linear,
                vec![0.0, 0.0],
                AnimationValues::Vec3(vec![[0.0; 3]; 2]),
            );
            channel.extrapolation = AnimationExtrapolation::Clamp;
            channel
        }],
    ));
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidAnimation(_))
    ));
}

#[test]
fn animated_trs_channels_require_an_authored_trs_transform() {
    let mut scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![Node::default()],
        animations: vec![AnimationClip::new(
            1.0,
            vec![{
                let mut channel = AnimationChannel::new(
                    AnimationTarget::NodeTranslation(NodeId(0)),
                    AnimationInterpolation::Linear,
                    vec![0.0, 1.0],
                    AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
                );
                channel.extrapolation = AnimationExtrapolation::Clamp;
                channel
            }],
        )],
        ..Default::default()
    };
    scene.validate().unwrap();
    let channel = scene.animations[0].channels[0].clone();
    scene.animations[0].channels.push(channel);
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidAnimation(_))
    ));
    scene.animations[0].channels.pop();
    scene.nodes[0].transform = AuthoredTransform::Matrix(Mat4::IDENTITY);
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidAnimation(_))
    ));
}

#[cfg(any(
    feature = "mint",
    feature = "glam",
    feature = "bytemuck",
    feature = "serde"
))]
#[test]
fn all_five_math_types_round_trip_through_each_enabled_integration() {
    macro_rules! check {
        ($value:expr, $math:ty, $mint:ty, $glam:ty) => {{
            let value: $math = $value;
            #[cfg(feature = "mint")]
            {
                fn into_mint<T: mint::IntoMint>(value: T) -> T::MintType {
                    value.into()
                }
                let converted: $mint = into_mint(value);
                assert_eq!(<$math>::from(converted), value);
            }
            #[cfg(feature = "glam")]
            assert_eq!(<$math>::from(<$glam>::from(value)), value);
            #[cfg(feature = "bytemuck")]
            assert_eq!(
                *bytemuck::from_bytes::<$math>(bytemuck::bytes_of(&value)),
                value
            );
            #[cfg(feature = "serde")]
            assert_eq!(
                serde_json::from_str::<$math>(&serde_json::to_string(&value).unwrap()).unwrap(),
                value
            );
        }};
    }
    check!(Vec2::new(5.5, -2.0), Vec2, mint::Vector2<f32>, glam::Vec2);
    check!(
        Vec3::new(5.5, -2.0, 9.0),
        Vec3,
        mint::Vector3<f32>,
        glam::Vec3
    );
    check!(
        Vec4::new(5.5, -2.0, 9.0, 7.0),
        Vec4,
        mint::Vector4<f32>,
        glam::Vec4
    );
    check!(
        Quat::from_xyzw(0.0, 3.0, 2.0, 1.0),
        Quat,
        mint::Quaternion<f32>,
        glam::Quat
    );
    check!(
        Mat4::from([
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0]
        ]),
        Mat4,
        mint::ColumnMatrix4<f32>,
        glam::Mat4
    );
}

#[cfg(any(feature = "mint", feature = "glam"))]
#[test]
fn math_integrations_map_distinct_components_and_columns() {
    let quaternion = Quat::from_xyzw(1.0, 2.0, 3.0, 4.0);
    let matrix = Mat4::from_cols_array_2d([
        [1.0, 2.0, 3.0, 4.0],
        [5.0, 6.0, 7.0, 8.0],
        [9.0, 10.0, 11.0, 12.0],
        [13.0, 14.0, 15.0, 16.0],
    ]);
    #[cfg(feature = "mint")]
    {
        let quaternion = mint::Quaternion::from(quaternion);
        let matrix = mint::ColumnMatrix4::from(matrix);
        assert_eq!(quaternion.s, 4.0);
        assert_eq!(quaternion.v.y, 2.0);
        assert_eq!(matrix.x.y, 2.0);
        assert_eq!(matrix.y.x, 5.0);
    }
    #[cfg(feature = "glam")]
    {
        let quaternion = glam::Quat::from(quaternion);
        let matrix = glam::Mat4::from(matrix);
        assert_eq!(quaternion.w, 4.0);
        assert_eq!(quaternion.y, 2.0);
        assert_eq!(matrix.x_axis.y, 2.0);
        assert_eq!(matrix.y_axis.x, 5.0);
    }
}
