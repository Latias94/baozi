use baozi_core::*;

fn translation(position: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: position.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn world_origins(scene: &Scene) -> Vec<[f32; 3]> {
    scene
        .compute_world_transforms()
        .into_iter()
        .map(|world| world.transform_point3(Vec3::ZERO).to_array())
        .collect()
}

#[test]
fn world_transforms_follow_branches_from_multiple_roots_in_arena_order() {
    let scene = Scene {
        roots: vec![NodeId(3), NodeId(2)],
        nodes: vec![
            Node {
                parent: Some(NodeId(3)),
                transform: translation([1.0, 2.0, 3.0]),
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(3)),
                transform: translation([-1.0, 1.0, 0.0]),
                ..Default::default()
            },
            Node {
                transform: translation([0.0, 0.0, 7.0]),
                ..Default::default()
            },
            Node {
                children: vec![NodeId(0), NodeId(1)],
                transform: AuthoredTransform::Trs {
                    translation: [10.0, 0.0, 0.0].into(),
                    rotation: Quat::IDENTITY,
                    scale: [2.0, 3.0, 4.0].into(),
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    scene.validate().unwrap();
    assert_eq!(
        world_origins(&scene),
        [
            [12.0, 6.0, 12.0],
            [8.0, 3.0, 0.0],
            [0.0, 0.0, 7.0],
            [10.0, 0.0, 0.0],
        ]
    );
}

#[test]
fn world_transforms_use_the_traversed_path_when_parent_links_are_stale() {
    let scene = Scene {
        roots: vec![NodeId(0), NodeId(1), NodeId(0), NodeId(u32::MAX)],
        nodes: vec![
            Node {
                children: vec![NodeId(2), NodeId(u32::MAX)],
                transform: translation([10.0, 0.0, 0.0]),
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(0)),
                children: vec![NodeId(3)],
                transform: translation([100.0, 0.0, 0.0]),
                ..Default::default()
            },
            Node {
                transform: translation([1.0, 0.0, 0.0]),
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(0)),
                transform: translation([2.0, 0.0, 0.0]),
                ..Default::default()
            },
            Node {
                transform: translation([9.0, 0.0, 0.0]),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    assert_eq!(
        world_origins(&scene),
        [
            [10.0, 0.0, 0.0],
            [100.0, 0.0, 0.0],
            [11.0, 0.0, 0.0],
            [102.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
        ]
    );
}

#[test]
fn world_transforms_visit_each_node_once_in_a_reachable_cycle() {
    let scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![
            Node {
                parent: Some(NodeId(1)),
                children: vec![NodeId(1)],
                transform: translation([3.0, 0.0, 0.0]),
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(0)),
                children: vec![NodeId(0)],
                transform: translation([0.0, 4.0, 0.0]),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    assert_eq!(world_origins(&scene), [[3.0, 0.0, 0.0], [3.0, 4.0, 0.0]]);
}

fn populated_scene() -> Scene {
    Scene {
        name: Some("Rigged point".into()),
        space: SceneSpace::UNREAL,
        roots: vec![NodeId(0)],
        nodes: vec![
            Node {
                children: vec![NodeId(1)],
                transform: translation([10.0, 0.0, 0.0]),
                mesh_instances: vec![MeshInstanceId(0)],
                cameras: vec![CameraId(0)],
                lights: vec![LightId(0)],
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(0)),
                transform: AuthoredTransform::Matrix(Mat4::IDENTITY),
                ..Default::default()
            },
        ],
        meshes: vec![LogicalMesh {
            primitives: vec![Primitive {
                material: Some(MaterialId(0)),
                influences: Some(InfluenceRows {
                    offsets: vec![0, 1],
                    joints: vec![0],
                    weights: vec![1.0],
                }),
                ..Primitive::new(
                    TopologyKind::Points,
                    vec![[16_777_216.25_f64, 2.0, 3.0]].into(),
                )
            }],
            ..Default::default()
        }],
        mesh_instances: vec![MeshInstance {
            node: NodeId(0),
            mesh: MeshId(0),
            instance_transforms: None,
            skin: Some(SkinId(0)),
            morph_weights: None,
            metadata: MetadataMap::new(),
        }],
        materials: vec![Material {
            bindings: vec![TextureBinding {
                texture: TextureId(0),
                role: TextureRole::BaseColor,
                blend_op: TextureBlendOp::Multiply,
                transform: TextureTransform::default(),
                uv_set: 0,
                swizzle: TextureChannelSwizzle::RGBA,
                color_interpretation: ColorInterpretation::SrgbColor,
                strength: 1.0,
            }],
            ..Default::default()
        }],
        material_variants: Vec::new(),
        images: [
            ImageData::Encoded {
                bytes: [0x89, 0x50, 0x4e, 0x47].into(),
                media_type: Some("image/png".into()),
                uri: Some("base.png".into()),
            },
            ImageData::Pixels {
                width: 1,
                height: 1,
                format: PixelFormat::Rgba8,
                bytes: [15, 31, 63, 255].into(),
            },
            ImageData::External {
                uri: "auxiliary.webp".into(),
                media_type: Some("image/webp".into()),
            },
        ]
        .into_iter()
        .map(|data| Image {
            name: None,
            data,
            metadata: MetadataMap::new(),
        })
        .collect(),
        samplers: vec![Sampler {
            address_u: TextureAddressMode::ClampToEdge,
            ..Default::default()
        }],
        textures: vec![Texture {
            image: ImageId(0),
            sampler: Some(SamplerId(0)),
            name: Some("Base texture".into()),
            metadata: MetadataMap::new(),
        }],
        skins: vec![Skin {
            joints: vec![NodeId(1)],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
            skeleton: Some(NodeId(0)),
            ..Default::default()
        }],
        cameras: vec![Camera::default()],
        lights: vec![Light {
            color: [0.25, 0.5, 1.0],
            ..Default::default()
        }],
        animations: vec![AnimationClip {
            duration: 1.25,
            channels: vec![AnimationChannel {
                target: AnimationTarget::NodeTranslation(NodeId(0)),
                interpolation: AnimationInterpolation::Linear,
                extrapolation: AnimationExtrapolation::Clamp,
                timestamps: vec![0.0, 1.25],
                values: AnimationValues::Vec3(vec![[10.0, 0.0, 0.0], [0.0, 0.0, 5.0]]),
            }],
            ..Default::default()
        }],
        metadata: MetadataMap::from([(
            "vendor: extension".into(),
            MetadataValue::Array(vec![
                MetadataValue::Bytes(vec![0, 255]),
                MetadataValue::Map(MetadataMap::from([(
                    "nested key".into(),
                    MetadataValue::Uint(u64::MAX),
                )])),
            ]),
        )]),
    }
}

#[test]
fn all_arena_mut_getters_edit_existing_assets_and_reject_missing_ids() {
    let mut scene = populated_scene();
    scene.material_variants.push(MaterialVariant::default());
    macro_rules! check {
        ($get_mut:ident, $id:ident) => {
            let id = $id(0);
            scene
                .$get_mut(id)
                .unwrap()
                .metadata
                .insert("edited".into(), MetadataValue::Bool(true));
            assert_eq!(scene[id].metadata["edited"], MetadataValue::Bool(true));
            assert!(scene.$get_mut($id(u32::MAX)).is_none());
        };
    }
    check!(node_mut, NodeId);
    check!(mesh_mut, MeshId);
    check!(mesh_instance_mut, MeshInstanceId);
    check!(material_mut, MaterialId);
    check!(material_variant_mut, MaterialVariantId);
    assert_eq!(
        scene.material_variant(MaterialVariantId(0)),
        Some(&scene[MaterialVariantId(0)])
    );
    check!(image_mut, ImageId);
    check!(sampler_mut, SamplerId);
    check!(texture_mut, TextureId);
    check!(skin_mut, SkinId);
    check!(camera_mut, CameraId);
    check!(light_mut, LightId);
    check!(animation_mut, AnimationClipId);
}

#[test]
fn validated_scene_conversion_checks_integrity_and_returns_owned_scene() {
    let scene = populated_scene();
    let validated = Validated::try_from(scene.clone()).unwrap();
    let mut editable = Scene::from(validated);
    assert_eq!(editable, scene);

    editable.roots[0] = NodeId(u32::MAX);
    assert_eq!(
        Validated::try_from(editable),
        Err(ValidationError::InvalidId {
            arena: "node",
            id: u32::MAX,
        })
    );
}

#[cfg(feature = "serde")]
#[test]
fn populated_scene_round_trips_with_all_image_representations_and_nested_metadata() {
    let mut scene = populated_scene();
    scene.mesh_instances[0].instance_transforms = Some(vec![
        translation([1.0, 2.0, 3.0]),
        AuthoredTransform::Matrix(Mat4::IDENTITY),
    ]);
    scene.material_variants.push(MaterialVariant {
        name: Some("Highlight".into()),
        metadata: MetadataMap::from([("authored".into(), MetadataValue::Bool(true))]),
    });
    scene.meshes[0].primitives[0].material_variants = vec![(MaterialVariantId(0), MaterialId(0))];
    scene.materials[0].shading_model = ShadingModel::Toon;
    scene.materials[0].toon = Some(ToonFactors {
        outline_width: 0.25,
        ..ToonFactors::default()
    });
    let validated = Validated::try_from(scene.clone()).unwrap();
    let json = serde_json::to_string(&validated).unwrap();
    assert_eq!(json, serde_json::to_string(&scene).unwrap());

    let decoded: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, scene);
    assert_eq!(Validated::try_from(decoded).unwrap(), validated);
}

#[cfg(feature = "serde")]
#[test]
fn tangent_basis_keeps_legacy_and_explicit_uv_encodings() {
    use baozi_core::TangentBasis;

    for (encoded, basis) in [
        (serde_json::json!("MikkTSpace"), TangentBasis::MikkTSpace),
        (
            serde_json::json!({"MikkTSpaceUv": 0}),
            TangentBasis::MikkTSpaceUv(0),
        ),
        (
            serde_json::json!({"MikkTSpaceUv": 3}),
            TangentBasis::MikkTSpaceUv(3),
        ),
    ] {
        assert_eq!(
            serde_json::from_value::<TangentBasis>(encoded.clone()).unwrap(),
            basis
        );
        assert_eq!(serde_json::to_value(basis).unwrap(), encoded);
    }
}

#[test]
fn instance_placements_compose_with_the_node_world_transform() {
    let mut scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![
            Node {
                children: vec![NodeId(1)],
                transform: AuthoredTransform::Trs {
                    translation: [10.0, -8.0, 1.0].into(),
                    rotation: Quat::IDENTITY,
                    scale: [2.0, 3.0, 1.0].into(),
                },
                ..Default::default()
            },
            Node {
                parent: Some(NodeId(0)),
                transform: translation([3.0, 2.0, -1.0]),
                mesh_instances: vec![MeshInstanceId(0)],
                ..Default::default()
            },
        ],
        meshes: vec![LogicalMesh {
            primitives: vec![super::triangle()],
            ..Default::default()
        }],
        mesh_instances: vec![MeshInstance {
            node: NodeId(1),
            mesh: MeshId(0),
            instance_transforms: None,
            skin: None,
            morph_weights: None,
            metadata: MetadataMap::new(),
        }],
        ..Default::default()
    };
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::new([16.0, -2.0, 0.0].into(), [20.0, 1.0, 0.0].into()))
    );

    scene.mesh_instances[0].instance_transforms = Some(vec![
        translation([5.0, 1.0, 2.0]),
        AuthoredTransform::Matrix(Mat4::from_trs(
            [8.0, -2.0, 4.0].into(),
            Quat::IDENTITY,
            [-1.0, 1.0, 1.0].into(),
        )),
    ]);
    scene.validate().unwrap();
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::new([26.0, -8.0, 2.0].into(), [32.0, 4.0, 4.0].into()))
    );

    scene.mesh_instances[0].instance_transforms = Some(Vec::new());
    scene.validate().unwrap();
    assert_eq!(scene.compute_bounds(), None);

    scene.nodes[1].mesh_instances.clear();
    scene.mesh_instances.clear();
    assert_eq!(
        scene.compute_bounds(),
        Some(Aabb::new(Vec3::ZERO, [2.0, 1.0, 0.0].into()))
    );
}

#[test]
fn invalid_or_unrepresentable_later_placements_prevent_bounds() {
    let mut scene = populated_scene();
    assert!(scene.compute_bounds().is_some());
    scene.mesh_instances[0].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: [f32::MAX, 1.0, 1.0].into(),
        },
    ]);
    scene.validate().unwrap();
    assert_eq!(scene.compute_bounds(), None);

    let instance = &mut scene.mesh_instances[0];
    let transforms = instance.instance_transforms.as_mut().unwrap();
    transforms[1] = translation([f32::INFINITY, 0.0, 0.0]);
    assert_eq!(
        scene.validate(),
        Err(ValidationError::InvalidInstanceTransform {
            instance: 0,
            transform: 1,
        })
    );
    assert_eq!(scene.compute_bounds(), None);
}

#[cfg(feature = "serde")]
#[test]
fn scene_serde_distinguishes_missing_and_empty_instance_transforms() {
    let scene = populated_scene();
    let mut legacy = serde_json::to_value(&scene).unwrap();
    legacy.as_object_mut().unwrap().remove("material_variants");
    legacy["meshes"][0]["primitives"][0]
        .as_object_mut()
        .unwrap()
        .remove("material_variants");
    legacy["mesh_instances"][0]
        .as_object_mut()
        .unwrap()
        .remove("instance_transforms");
    let decoded: Scene = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(decoded, scene);
    assert!(decoded.compute_bounds().is_some());

    legacy["mesh_instances"][0]["instance_transforms"] = serde_json::json!([]);
    let decoded: Scene = serde_json::from_value(legacy).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.compute_bounds(), None);
    assert_eq!(
        serde_json::to_value(decoded).unwrap()["mesh_instances"][0]["instance_transforms"],
        serde_json::json!([])
    );
}

#[test]
fn positions_take_ownership_and_widen_without_losing_precision() {
    let source = vec![[0.1_f32, -2.0, 3.0]];
    let allocation = source.as_ptr();
    let positions = Positions::from(source);
    assert_eq!(positions.as_f32().unwrap().as_ptr(), allocation);
    assert_eq!(positions.to_f64_vec(), [[f64::from(0.1_f32), -2.0, 3.0]]);

    let precise = [16_777_216.25_f64, -2.0, 3.0];
    let source = vec![precise];
    let allocation = source.as_ptr();
    let positions = Positions::from(source);
    assert_eq!(positions.as_f64().unwrap().as_ptr(), allocation);
    assert_eq!(positions.to_f64_vec(), [precise]);
}

#[test]
fn checked_vertex_lookup_handles_indexed_and_unindexed_corners() {
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]; 3].into());
    assert_eq!(primitive.try_vertex_index(2), Some(2));
    assert_eq!(primitive.try_vertex_index(3), None);

    primitive.indices = Some(vec![2, 3, 0]);
    assert_eq!(primitive.try_vertex_index(0), Some(2));
    assert_eq!(primitive.try_vertex_index(1), None);
    assert_eq!(primitive.try_vertex_index(3), None);

    primitive.indices = Some(Vec::new());
    assert_eq!(primitive.try_vertex_index(0), None);
}

#[test]
fn authored_transform_validity_checks_trs_and_affine_matrices() {
    let trs = |rotation| AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation,
        scale: Vec3::ONE,
    };
    assert!(trs([0.0, 0.0, 2.0, 2.0].into()).is_valid());
    assert!(!trs([0.0; 4].into()).is_valid());
    assert!(!trs([0.0, 0.0, 0.0, f32::NAN].into()).is_valid());

    assert!(AuthoredTransform::Matrix(Mat4::IDENTITY).is_valid());
    let mut columns = Mat4::IDENTITY.to_cols_array_2d();
    columns[0][3] = 0.5;
    assert!(!AuthoredTransform::Matrix(Mat4::from_cols_array_2d(columns)).is_valid());
    columns[0][3] = 0.0;
    columns[3][0] = f32::INFINITY;
    assert!(!AuthoredTransform::Matrix(Mat4::from_cols_array_2d(columns)).is_valid());
}

#[cfg(feature = "bytemuck")]
#[test]
fn all_arena_ids_have_the_pod_representation_of_u32() {
    fn check<Id: bytemuck::Pod + PartialEq + std::fmt::Debug>(make: impl Fn(u32) -> Id) {
        let value = 0x0102_0304;
        assert_eq!(bytemuck::cast::<u32, Id>(value), make(value));
        assert_eq!(Id::zeroed(), make(0));
    }

    check(NodeId);
    check(MeshId);
    check(MeshInstanceId);
    check(MaterialId);
    check(MaterialVariantId);
    check(ImageId);
    check(SamplerId);
    check(TextureId);
    check(SkinId);
    check(CameraId);
    check(LightId);
    check(AnimationClipId);
}
