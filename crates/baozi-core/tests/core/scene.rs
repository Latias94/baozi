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
    let scene = populated_scene();
    let validated = Validated::try_from(scene.clone()).unwrap();
    let json = serde_json::to_string(&validated).unwrap();
    assert_eq!(json, serde_json::to_string(&scene).unwrap());

    let decoded: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, scene);
    assert_eq!(Validated::try_from(decoded).unwrap(), validated);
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
    check(ImageId);
    check(SamplerId);
    check(TextureId);
    check(SkinId);
    check(CameraId);
    check(LightId);
    check(AnimationClipId);
}
