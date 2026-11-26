use baozi_core::*;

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
        scene.nodes.push(Node {
            parent: index.checked_sub(1).map(NodeId),
            children: (index < 1023)
                .then(|| NodeId(index + 1))
                .into_iter()
                .collect(),
            transform: if index % 2 == 0 {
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
            },
            ..Node::default()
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
    primitive.morph_deltas.push(MorphTargetDeltas {
        positions: Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[100.0, 0.0, 0.0]],
        }),
        ..Default::default()
    });
    scene.meshes.push(LogicalMesh {
        primitives: vec![primitive],
        morph_targets: vec![MorphTargetInfo::default()],
        default_morph_weights: vec![0.5],
        ..Default::default()
    });
    scene.skins.push(Skin {
        joints: vec![NodeId(0)],
        inverse_bind_matrices: vec![Mat4::IDENTITY],
        ..Default::default()
    });
    scene.mesh_instances.push(MeshInstance {
        node: NodeId(1023),
        mesh: MeshId(0),
        skin: Some(SkinId(0)),
        morph_weights: Some(vec![1.0]),
        metadata: MetadataMap::new(),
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
fn bounds_reject_transformed_f64_overflow_in_validated_scene() {
    let scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![Node {
            transform: AuthoredTransform::Trs {
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: [2.0, 1.0, 1.0].into(),
            },
            mesh_instances: vec![MeshInstanceId(0)],
            ..Default::default()
        }],
        mesh_instances: vec![MeshInstance {
            node: NodeId(0),
            mesh: MeshId(0),
            skin: None,
            morph_weights: None,
            metadata: MetadataMap::new(),
        }],
        meshes: vec![LogicalMesh {
            primitives: vec![Primitive::new(
                TopologyKind::Points,
                Positions::F64(vec![[1.0, 2.0, 3.0], [f64::MAX, 0.0, 0.0]]),
            )],
            ..Default::default()
        }],
        ..Default::default()
    }
    .into_validated()
    .unwrap();
    assert_eq!(scene.compute_bounds(), None);
}

#[test]
fn validation_rejects_cycles_invalid_ids_and_attribute_layouts() {
    let mut scene = Scene::default();
    scene.nodes.push(Node {
        parent: Some(NodeId(0)),
        children: vec![NodeId(0)],
        ..Default::default()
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
        meshes: vec![LogicalMesh {
            primitives: vec![primitive],
            ..Default::default()
        }],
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
    scene.lights.push(Light {
        color: [0.0, 0.0, 1.0],
        intensity: 17.0,
        ..Default::default()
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
    scene.cameras.push(Camera {
        projection: CameraProjection::Perspective {
            yfov: 0.0,
            aspect_ratio: None,
            znear: 0.1,
            zfar: None,
        },
        ..Default::default()
    });
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidCamera(_))
    ));
    scene.cameras.clear();
    scene.nodes.push(Node::default());
    scene.roots.push(NodeId(0));
    scene.skins.push(Skin {
        joints: vec![NodeId(0)],
        inverse_bind_matrices: vec![],
        ..Default::default()
    });
    assert!(matches!(
        scene.validate(),
        Err(ValidationError::InvalidSkin(_))
    ));
    scene.skins.clear();
    scene.animations.push(AnimationClip {
        duration: 1.0,
        channels: vec![AnimationChannel {
            target: AnimationTarget::NodeTranslation(NodeId(0)),
            interpolation: AnimationInterpolation::Linear,
            extrapolation: AnimationExtrapolation::Clamp,
            timestamps: vec![0.0, 0.0],
            values: AnimationValues::Vec3(vec![[0.0; 3]; 2]),
        }],
        ..Default::default()
    });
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
        animations: vec![AnimationClip {
            duration: 1.0,
            channels: vec![AnimationChannel {
                target: AnimationTarget::NodeTranslation(NodeId(0)),
                interpolation: AnimationInterpolation::Linear,
                extrapolation: AnimationExtrapolation::Clamp,
                timestamps: vec![0.0, 1.0],
                values: AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
            }],
            ..Default::default()
        }],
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
            assert_eq!(<$math>::from(<$mint>::from(value)), value);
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
