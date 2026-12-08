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
fn exact_locals_validate_and_compose_with_legacy_parents() {
    let mut scene = Scene::new();
    let mut parent = Node::new();
    parent.transform = translation([0.0, 2.0, 0.0]);
    let parent = scene.add_root_node(parent);
    let mut node = Node::new();
    let exact = AuthoredTransform64::Trs {
        translation: [0.027, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };
    node.set_transform_f64(exact);
    let id = scene.add_child_node(parent, node).unwrap();
    scene.validate().unwrap();
    assert_eq!(scene[id].local_transform_f64(), exact);
    assert_eq!(scene[id].transform, translation([0.027, 0.0, 0.0]));
    assert_eq!(
        scene.compute_world_transforms_f64()[id.index()][3],
        [0.027, 2.0, 0.0, 1.0]
    );

    let mut matrix = exact.to_matrix_f64();
    matrix[0][3] = f64::EPSILON;
    scene[id].transform_f64 = Some(AuthoredTransform64::Matrix(matrix));
    assert!(matches!(scene.validate(), Err(ValidationError::InvalidTransform(node)) if node == id));
}

#[test]
fn world_transforms_follow_branches_from_multiple_roots_in_arena_order() {
    let scene = Scene {
        roots: vec![NodeId(3), NodeId(2)],
        nodes: vec![
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(3));
                node.transform = translation([1.0, 2.0, 3.0]);
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(3));
                node.transform = translation([-1.0, 1.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.transform = translation([0.0, 0.0, 7.0]);
                node
            },
            {
                let mut node = Node::new();
                node.children = vec![NodeId(0), NodeId(1)];
                node.transform = AuthoredTransform::Trs {
                    translation: [10.0, 0.0, 0.0].into(),
                    rotation: Quat::IDENTITY,
                    scale: [2.0, 3.0, 4.0].into(),
                };
                node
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
            {
                let mut node = Node::new();
                node.children = vec![NodeId(2), NodeId(u32::MAX)];
                node.transform = translation([10.0, 0.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(0));
                node.children = vec![NodeId(3)];
                node.transform = translation([100.0, 0.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.transform = translation([1.0, 0.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(0));
                node.transform = translation([2.0, 0.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.transform = translation([9.0, 0.0, 0.0]);
                node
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
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(1));
                node.children = vec![NodeId(1)];
                node.transform = translation([3.0, 0.0, 0.0]);
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(0));
                node.children = vec![NodeId(0)];
                node.transform = translation([0.0, 4.0, 0.0]);
                node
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
            {
                let mut node = Node::new();
                node.children = vec![NodeId(1)];
                node.transform = translation([10.0, 0.0, 0.0]);
                node.mesh_instances = vec![MeshInstanceId(0)];
                node.cameras = vec![CameraId(0)];
                node.lights = vec![LightId(0)];
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(0));
                node.transform = AuthoredTransform::Matrix(Mat4::IDENTITY);
                node
            },
        ],
        meshes: vec![LogicalMesh::new(vec![{
            let mut primitive = Primitive::new(
                TopologyKind::Points,
                vec![[16_777_216.25_f64, 2.0, 3.0]].into(),
            );
            primitive.material = Some(MaterialId(0));
            primitive.influences = Some(InfluenceRows {
                offsets: vec![0, 1],
                joints: vec![0],
                weights: vec![1.0],
            });
            primitive
        }])],
        mesh_instances: vec![{
            let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
            instance.instance_transforms = None;
            instance.skin = Some(SkinId(0));
            instance.morph_weights = None;
            instance.metadata = MetadataMap::new();
            instance
        }],
        materials: vec![{
            let mut material = Material::default();
            material.bindings.push({
                let mut binding = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
                binding.blend_op = TextureBlendOp::Multiply;
                binding.transform = TextureTransform::default();
                binding.uv_set = 0;
                binding.swizzle = TextureChannelSwizzle::RGBA;
                binding.color_interpretation = ColorInterpretation::SrgbColor;
                binding.strength = 1.0;
                binding
            });
            material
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
        .map(|data| {
            let mut image = Image::new(data);
            image.name = None;
            image.metadata = MetadataMap::new();
            image
        })
        .collect(),
        samplers: vec![{
            let mut sampler = Sampler::default();
            sampler.address_u = TextureAddressMode::ClampToEdge;
            sampler
        }],
        textures: vec![{
            let mut new_texture = Texture::new(ImageId(0));
            new_texture.sampler = Some(SamplerId(0));
            new_texture.name = Some("Base texture".into());
            new_texture.metadata = MetadataMap::new();
            new_texture
        }],
        skins: vec![{
            let mut skin = Skin::new(vec![NodeId(1)], vec![Mat4::IDENTITY]);
            skin.skeleton = Some(NodeId(0));
            skin
        }],
        cameras: vec![Camera::default()],
        lights: vec![{
            let mut light = Light::default();
            light.color = [0.25, 0.5, 1.0];
            light
        }],
        animations: vec![AnimationClip::new(
            1.25,
            vec![{
                let mut channel = AnimationChannel::new(
                    AnimationTarget::NodeTranslation(NodeId(0)),
                    AnimationInterpolation::Linear,
                    vec![0.0, 1.25],
                    AnimationValues::Vec3(vec![[10.0, 0.0, 0.0], [0.0, 0.0, 5.0]]),
                );
                channel.extrapolation = AnimationExtrapolation::Clamp;
                channel
            }],
        )],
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
        vrm: None,
        collision_filter_pairs: Vec::new(),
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
    scene.material_variants.push({
        let mut variant = MaterialVariant::default();
        variant.name = Some("Highlight".into());
        variant.metadata = MetadataMap::from([("authored".into(), MetadataValue::Bool(true))]);
        variant
    });
    scene.meshes[0].primitives[0].material_variants = vec![(MaterialVariantId(0), MaterialId(0))];
    scene.materials[0].shading_model = ShadingModel::Toon;
    scene.materials[0].toon = Some({
        let mut toon = ToonFactors::default();
        toon.outline_width = 0.25;
        toon
    });
    let validated = Validated::try_from(scene.clone()).unwrap();
    let json = serde_json::to_string(&validated).unwrap();
    assert_eq!(json, serde_json::to_string(&scene).unwrap());
    let encoded: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(encoded["materials"][0].get("physics").is_none());
    assert!(encoded["nodes"][0].get("rigid_body").is_none());
    assert!(encoded["nodes"][0].get("joint").is_none());
    assert!(encoded["mesh_instances"][0].get("collision_role").is_none());

    let decoded: Scene = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, scene);
    assert_eq!(Validated::try_from(decoded).unwrap(), validated);
}

#[cfg(feature = "serde")]
#[test]
fn tangent_basis_serializes_the_uv_set() {
    use baozi_core::TangentBasis;

    for (encoded, basis) in [
        (
            serde_json::json!({"MikkTSpace": 0}),
            TangentBasis::MikkTSpace(0),
        ),
        (
            serde_json::json!({"MikkTSpace": 3}),
            TangentBasis::MikkTSpace(3),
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
            {
                let mut node = Node::new();
                node.children = vec![NodeId(1)];
                node.transform = AuthoredTransform::Trs {
                    translation: [10.0, -8.0, 1.0].into(),
                    rotation: Quat::IDENTITY,
                    scale: [2.0, 3.0, 1.0].into(),
                };
                node
            },
            {
                let mut node = Node::new();
                node.parent = Some(NodeId(0));
                node.transform = translation([3.0, 2.0, -1.0]);
                node.mesh_instances = vec![MeshInstanceId(0)];
                node
            },
        ],
        meshes: vec![LogicalMesh::new(vec![super::triangle()])],
        mesh_instances: vec![{
            let mut instance = MeshInstance::new(MeshId(0), NodeId(1));
            instance.instance_transforms = None;
            instance.skin = None;
            instance.morph_weights = None;
            instance.metadata = MetadataMap::new();
            instance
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
fn scene_serde_preserves_material_variants_and_empty_placements() {
    let mut scene = populated_scene();
    scene
        .material_variants
        .push(MaterialVariant::new("alternate"));
    scene.meshes[0].primitives[0].material_variants = vec![(MaterialVariantId(0), MaterialId(0))];
    for transforms in [None, Some(Vec::new())] {
        let expected_bounds = transforms.is_none();
        scene.mesh_instances[0].instance_transforms = transforms;
        let encoded = serde_json::to_value(&scene).unwrap();
        let decoded: Scene = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, scene);
        decoded.validate().unwrap();
        assert_eq!(decoded.compute_bounds().is_some(), expected_bounds);
    }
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
