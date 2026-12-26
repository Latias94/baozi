use std::collections::HashSet;

use baozi_core::*;

fn named_node(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

#[test]
fn canonical_paths_follow_authored_siblings_and_do_not_collide_with_literal_names() {
    let mut scene = Scene::new();
    let root_later = scene.add_root_node(named_node("Root"));
    let root_first = scene.add_root_node(named_node("Root"));
    let bone_later = scene
        .add_child_node(root_first, named_node("Bone"))
        .unwrap();
    let anonymous_later = scene.add_child_node(root_first, Node::new()).unwrap();
    let bone_first = scene
        .add_child_node(root_first, named_node("Bone"))
        .unwrap();
    let anonymous_first = scene.add_child_node(root_first, named_node("")).unwrap();
    let literal_node = scene
        .add_child_node(root_first, named_node("node"))
        .unwrap();
    let literal_node_again = scene
        .add_child_node(root_first, named_node("node"))
        .unwrap();
    let literal_duplicate = scene
        .add_child_node(root_first, named_node("Bone#1"))
        .unwrap();
    let literal_anonymous = scene
        .add_child_node(root_first, named_node("#node-0"))
        .unwrap();
    let separators = scene
        .add_child_node(root_first, named_node("骨/hand#%"))
        .unwrap();
    let literal_escape = scene
        .add_child_node(root_first, named_node("骨%2Fhand#%"))
        .unwrap();
    let leaf = scene
        .add_child_node(bone_first, named_node("Leaf"))
        .unwrap();
    scene.roots.swap(0, 1);
    scene[root_first].children[..4].rotate_left(2);
    scene.validate().unwrap();

    let paths = scene.canonical_node_paths();
    assert_eq!(
        paths.iter().collect::<HashSet<_>>().len(),
        scene.nodes.len()
    );
    for (node, path) in [
        (root_later, "/Root#2"),
        (root_first, "/Root#1"),
        (bone_later, "/Root#1/Bone#2"),
        (anonymous_later, "/Root#1/#node-1"),
        (bone_first, "/Root#1/Bone#1"),
        (anonymous_first, "/Root#1/#node-0"),
        (literal_node, "/Root#1/node#1"),
        (literal_node_again, "/Root#1/node#2"),
        (literal_duplicate, "/Root#1/Bone%231"),
        (literal_anonymous, "/Root#1/%23node-0"),
        (separators, "/Root#1/骨%2Fhand%23%25"),
        (literal_escape, "/Root#1/骨%252Fhand%23%25"),
        (leaf, "/Root#1/Bone#1/Leaf"),
    ] {
        assert_eq!(paths[node.index()], path);
    }
    assert_eq!(paths, scene.clone().canonical_node_paths());
}

#[test]
fn canonical_paths_skip_broken_links_and_give_unreachable_nodes_unique_fallbacks() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(named_node("Root"));
    let first = scene.add_child_node(root, named_node("Child")).unwrap();
    let second = scene.add_child_node(root, named_node("Child")).unwrap();
    let other = scene.add_root_node(named_node("Other"));
    let stale = scene.add_child_node(root, named_node("Stale")).unwrap();
    let cycle_first = scene.add_root_node(named_node("Cycle"));
    let cycle_second = scene.add_root_node(named_node("Cycle"));
    let literal_fallback = scene.add_root_node(named_node("#unreachable-5"));
    let missing = NodeId(u32::MAX);
    scene.roots = vec![missing, root, root, other, literal_fallback, stale];
    scene[root].children = vec![missing, first, first, second, stale, cycle_first];
    scene[other].children.push(second);
    scene[stale].parent = Some(other);
    scene[cycle_first].parent = Some(cycle_second);
    scene[cycle_first].children.push(cycle_second);
    scene[cycle_second].parent = Some(cycle_first);
    scene[cycle_second].children.push(cycle_first);

    assert!(scene.validate().is_err());
    assert_eq!(
        scene.canonical_node_paths(),
        [
            "/Root",
            "/Root/Child#1",
            "/Root/Child#2",
            "/Other",
            "/#unreachable-4",
            "/#unreachable-5",
            "/#unreachable-6",
            "/%23unreachable-5",
        ]
    );
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn canonical_paths_do_not_recurse_on_deep_hierarchies() {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(|| {
            let depth = 4096;
            let mut scene = Scene::new();
            let mut node = scene.add_root_node(named_node("x"));
            for _ in 1..depth {
                node = scene.add_child_node(node, named_node("x")).unwrap();
            }
            let paths = scene.canonical_node_paths();
            assert_eq!(paths.len(), depth);
            assert_eq!(paths[node.index()], "/x".repeat(depth));
        })
        .unwrap()
        .join()
        .unwrap();
}

fn rigged_scene(name: &str, offset: f32) -> Scene {
    let mut scene = Scene::new();
    scene.name = Some(name.into());
    scene.space = SceneSpace::GLTF;
    let mut root_node = named_node("Rig");
    root_node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(offset, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let root = scene.add_root_node(root_node);
    let joint = scene.add_child_node(root, named_node("Joint")).unwrap();
    let body = scene.add_child_node(root, named_node("Body")).unwrap();
    let second_root = scene.add_root_node(named_node("Copy"));
    scene.roots.swap(0, 1);
    scene[root].children.swap(0, 1);

    let camera = scene.add_camera(Camera::default());
    let light = scene.add_light(Light::default());
    scene[root].cameras.push(camera);
    scene[root].lights.push(light);
    scene[joint].cameras.push(camera);
    scene[joint].lights.push(light);

    let image = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: [255; 4].into(),
    }));
    let sampler = scene.add_sampler(Sampler::default());
    let mut texture = Texture::new(image);
    texture.sampler = Some(sampler);
    let sampled = scene.add_texture(texture);
    let implicit = scene.add_texture(Texture::new(image));
    let mut base = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    base.bindings = vec![
        TextureBinding::new(TextureRole::BaseColor, sampled),
        TextureBinding::new(TextureRole::Emissive, implicit),
    ];
    let mut alternate = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    alternate.bindings = vec![TextureBinding::new(TextureRole::BaseColor, sampled)];
    let base = scene.add_material(base);
    let alternate = scene.add_material(alternate);
    let variant = scene.add_material_variant(MaterialVariant::new("alternate"));

    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    primitive.material = Some(base);
    primitive.material_variants.push((variant, alternate));
    primitive.influences = Some(InfluenceRows::new(vec![0, 2], vec![1, 0], vec![0.3, 0.7]));
    primitive.morph_deltas = vec![MorphTargetDeltas::default(); 2];
    primitive
        .metadata
        .insert("primitive-tag".into(), MetadataValue::Uint(3));
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets = vec![MorphTargetInfo::default(); 2];
    mesh.default_morph_weights = vec![0.25, 0.5];
    let mesh = scene.add_mesh(mesh);
    let instance = scene.add_mesh_instance(body, mesh).unwrap();
    let copy = scene.add_mesh_instance(second_root, mesh).unwrap();
    let mut skin = Skin::new(vec![joint, root], vec![Mat4::IDENTITY; 2]);
    skin.skeleton = Some(root);
    let skin = scene.add_skin(skin);
    scene[instance].skin = Some(skin);
    scene[copy].skin = Some(skin);
    scene[instance].morph_weights = Some(vec![0.5, 0.25]);
    scene[copy].instance_transforms = Some(vec![AuthoredTransform::default()]);

    let channel = |target, values| {
        AnimationChannel::new(
            target,
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            values,
        )
    };
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            channel(
                AnimationTarget::NodeTranslation(joint),
                AnimationValues::Vec3(vec![[offset; 3]; 2]),
            ),
            channel(
                AnimationTarget::NodeRotation(root),
                AnimationValues::Quat(vec![[0.0, 0.0, 0.0, 1.0]; 2]),
            ),
            channel(
                AnimationTarget::NodeScale(body),
                AnimationValues::Vec3(vec![[1.0; 3]; 2]),
            ),
            channel(
                AnimationTarget::NodeEulerRotation {
                    node: joint,
                    order: EulerOrder::Xyz,
                },
                AnimationValues::Vec3(vec![[0.0; 3]; 2]),
            ),
            channel(
                AnimationTarget::MeshInstanceMorphWeights(instance),
                AnimationValues::MorphWeights {
                    target_count: 2,
                    values: vec![0.25, 0.5, 0.75, 1.0],
                },
            ),
            channel(
                AnimationTarget::SparseMorphWeight {
                    instance: copy,
                    target_index: 1,
                },
                AnimationValues::Scalar(vec![0.25, 0.75]),
            ),
        ],
    ));
    scene.validate().unwrap();
    scene
}

#[test]
fn append_preserves_both_geometry_allocations() {
    let mut target = rigged_scene("Existing", 2.0);
    let source = rigged_scene("Incoming", 7.0);
    let original = target.meshes[0].primitives[0]
        .positions
        .as_f32()
        .unwrap()
        .as_ptr();
    let incoming = source.meshes[0].primitives[0]
        .positions
        .as_f32()
        .unwrap()
        .as_ptr();
    let map = target.append(source).unwrap();
    assert_eq!(
        target.meshes[0].primitives[0]
            .positions
            .as_f32()
            .unwrap()
            .as_ptr(),
        original
    );
    assert_eq!(
        target[map[MeshId(0)]].primitives[0]
            .positions
            .as_f32()
            .unwrap()
            .as_ptr(),
        incoming
    );
}

#[test]
fn append_rebases_all_arenas_and_preserves_shared_skin_animation_and_appearance() {
    let original = rigged_scene("Existing", 2.0);
    let source = rigged_scene("Incoming", 7.0);
    let mut assembled = original.clone();
    let map = assembled.append_cloned(&source).unwrap();
    assembled.validate().unwrap();

    assert_eq!(map.nodes, [NodeId(4), NodeId(5), NodeId(6), NodeId(7)]);
    assert_eq!(map.meshes, [MeshId(1)]);
    assert_eq!(map.mesh_instances, [MeshInstanceId(2), MeshInstanceId(3)]);
    assert_eq!(map.materials, [MaterialId(2), MaterialId(3)]);
    assert_eq!(map.material_variants, [MaterialVariantId(1)]);
    assert_eq!(map.textures, [TextureId(2), TextureId(3)]);
    assert_eq!(map.images, [ImageId(1)]);
    assert_eq!(map.samplers, [SamplerId(1)]);
    assert_eq!(map.skins, [SkinId(1)]);
    assert_eq!(map.cameras, [CameraId(1)]);
    assert_eq!(map.lights, [LightId(1)]);
    assert_eq!(map.animations, [AnimationClipId(1)]);
    assert_eq!(map[NodeId(0)], NodeId(4));

    assert_eq!(assembled.name, original.name);
    assert_eq!(
        assembled.roots,
        [NodeId(3), NodeId(0), NodeId(7), NodeId(4)]
    );
    assert_eq!(assembled.nodes[..original.nodes.len()], original.nodes);
    assert_eq!(assembled.meshes[..original.meshes.len()], original.meshes);
    assert_eq!(
        assembled.animations[..original.animations.len()],
        original.animations
    );
    let [root, joint, body, second_root] = map.nodes[..] else {
        panic!()
    };
    let [instance, copy] = map.mesh_instances[..] else {
        panic!()
    };
    assert_eq!(assembled[root].children, [body, joint]);
    assert_eq!(assembled[joint].parent, Some(root));
    assert_eq!(assembled[body].mesh_instances, [instance]);
    assert_eq!(assembled[second_root].mesh_instances, [copy]);
    for node in [root, joint] {
        assert_eq!(assembled[node].cameras, map.cameras);
        assert_eq!(assembled[node].lights, map.lights);
    }
    let mesh = map.meshes[0];
    let skin = map.skins[0];
    for (id, node) in [(instance, body), (copy, second_root)] {
        assert_eq!(assembled[id].node, node);
        assert_eq!(assembled[id].mesh, mesh);
        assert_eq!(assembled[id].skin, Some(skin));
    }
    assert_eq!(assembled[skin].joints, [joint, root]);
    assert_eq!(assembled[skin].skeleton, Some(root));
    let mut assembled_palette = Vec::new();
    let mut source_palette = Vec::new();
    assembled[skin]
        .compute_palette(
            &assembled.compute_world_transforms(),
            None,
            &mut assembled_palette,
        )
        .unwrap();
    source[SkinId(0)]
        .compute_palette(
            &source.compute_world_transforms(),
            None,
            &mut source_palette,
        )
        .unwrap();
    assert_eq!(assembled_palette, source_palette);

    let primitive = &assembled[mesh].primitives[0];
    let original_primitive = &source[MeshId(0)].primitives[0];
    assert_eq!(primitive.material, Some(map.materials[0]));
    assert_eq!(
        primitive.material_variants,
        [(map.material_variants[0], map.materials[1])]
    );
    assert_eq!(primitive.influences, original_primitive.influences);
    assert_eq!(primitive.metadata, original_primitive.metadata);
    assert_eq!(
        assembled[map.materials[0]].bindings[0].texture,
        map.textures[0]
    );
    assert_eq!(
        assembled[map.materials[0]].bindings[1].texture,
        map.textures[1]
    );
    assert_eq!(
        assembled[map.materials[1]].bindings[0].texture,
        map.textures[0]
    );
    assert_eq!(assembled[map.textures[0]].image, map.images[0]);
    assert_eq!(assembled[map.textures[1]].image, map.images[0]);
    assert_eq!(assembled[map.textures[0]].sampler, Some(map.samplers[0]));
    assert_eq!(assembled[map.textures[1]].sampler, None);
    let clip = &assembled[map.animations[0]];
    for ((rebased, authored), target) in clip
        .channels
        .iter()
        .zip(&source[AnimationClipId(0)].channels)
        .zip([
            AnimationTarget::NodeTranslation(joint),
            AnimationTarget::NodeRotation(root),
            AnimationTarget::NodeScale(body),
            AnimationTarget::NodeEulerRotation {
                node: joint,
                order: EulerOrder::Xyz,
            },
            AnimationTarget::MeshInstanceMorphWeights(instance),
            AnimationTarget::SparseMorphWeight {
                instance: copy,
                target_index: 1,
            },
        ])
    {
        let mut expected = authored.clone();
        expected.target = target;
        assert_eq!(rebased, &expected);
    }
}

#[test]
fn append_merges_arbitrary_metadata_without_overwriting_existing_values() {
    let mut target = rigged_scene("Existing", 2.0);
    let mut source = rigged_scene("Incoming", 7.0);
    let shared = MetadataValue::Array(vec![MetadataValue::Bytes(vec![1, 2])]);
    target.metadata.insert("shared".into(), shared.clone());
    target
        .metadata
        .insert("app.owner".into(), MetadataValue::String("left".into()));
    source.metadata.insert("shared".into(), shared.clone());
    let extras = MetadataValue::Map(MetadataMap::from([(
        "extras".into(),
        MetadataValue::Map(MetadataMap::from([("vrm".into(), MetadataValue::Uint(2))])),
    )]));
    source.metadata.insert("gltf.scene".into(), extras.clone());

    target.append_cloned(&source).unwrap();
    assert_eq!(
        target.metadata,
        MetadataMap::from([
            ("app.owner".into(), MetadataValue::String("left".into())),
            ("gltf.scene".into(), extras),
            ("shared".into(), shared),
        ])
    );

    source.metadata.insert("shared".into(), MetadataValue::Null);
    let before = target.clone();
    assert!(matches!(
        target.append_cloned(&source),
        Err(ValidationError::ConflictingSceneMetadata(key)) if key.as_ref() == "shared"
    ));
    assert_eq!(target, before);
}

#[test]
fn append_does_not_reinterpret_authored_space_or_heal_invalid_input_ids() {
    let original = rigged_scene("Existing", 2.0);
    let mut source = rigged_scene("Incoming", 7.0);
    let mut empty = Scene::new();
    empty.append_cloned(&source).unwrap();
    assert_eq!(empty, source);

    let mut target = original.clone();
    for space in [
        SceneSpace::WGPU,
        SceneSpace {
            unit_scale_to_meters: Some(0.01),
            ..SceneSpace::GLTF
        },
        SceneSpace::UNKNOWN,
    ] {
        source.space = space;
        assert_eq!(
            target.append_cloned(&source),
            Err(ValidationError::IncompatibleSceneSpace)
        );
        assert_eq!(target, original);
    }
    source.space = original.space;
    let invalid_image = ImageId(1);
    source[TextureId(0)].image = invalid_image;
    let expected = Err(ValidationError::InvalidId {
        arena: "image",
        id: invalid_image.0,
    });
    assert_eq!(target.append_cloned(&source), expected);
    assert_eq!(target, original);

    target[TextureId(0)].image = invalid_image;
    let invalid_original = target.clone();
    assert_eq!(target.append_cloned(&original), expected);
    assert_eq!(target, invalid_original);
}

fn scene_with_opaque_pointer() -> Scene {
    let mut pointer = rigged_scene("Pointer", 7.0);
    pointer.add_animation(AnimationClip::new(
        0.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/application/0/phase".into()),
            AnimationInterpolation::Step,
            vec![0.0],
            AnimationValues::Scalar(vec![0.5]),
        )],
    ));
    pointer
}

fn pointer_channel(path: &str, values: AnimationValues) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(path.into()),
        AnimationInterpolation::Step,
        vec![0.0],
        values,
    )
}

#[test]
fn visibility_pointers_validate_step_samples_and_follow_scene_composition() {
    const PATH: &str = "/nodes/0/extensions/KHR_node_visibility/visible";
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    scene[root].visible = false;
    let child = scene.add_child_node(root, Node::new()).unwrap();
    let clip = scene.add_animation(AnimationClip::new(
        0.0,
        vec![pointer_channel(PATH, AnimationValues::Bool(vec![true]))],
    ));
    scene.validate().unwrap();
    let pointer = GltfAnimationPointer::parse(PATH).unwrap();
    assert_eq!(pointer.to_string(), PATH);
    assert_eq!(pointer.host(), GltfPointerHost::Node(root));
    let value = pointer.base_value(&scene).unwrap();
    assert_eq!(value.as_bool(), Some(false));
    assert_eq!(value.as_slice(), &[0.0]);
    assert_eq!(AnimationPointerValue::Bool(true).as_slice(), &[1.0]);
    for (path, interpolation, values) in [
        (
            PATH,
            AnimationInterpolation::Linear,
            AnimationValues::Bool(vec![false]),
        ),
        (
            PATH,
            AnimationInterpolation::Step,
            AnimationValues::Bool(vec![]),
        ),
        (
            PATH,
            AnimationInterpolation::Step,
            AnimationValues::Scalar(vec![0.0]),
        ),
        (
            "/application/opacity",
            AnimationInterpolation::Step,
            AnimationValues::Bool(vec![false]),
        ),
        (
            "/nodes/1/extensions/KHR_node_visibility/visible",
            AnimationInterpolation::Step,
            AnimationValues::Bool(vec![true, false]),
        ),
    ] {
        let mut invalid = scene.clone();
        let channel = &mut invalid[clip].channels[0];
        channel.target = AnimationTarget::Pointer(path.into());
        channel.interpolation = interpolation;
        channel.values = values;
        assert_eq!(
            invalid.validate(),
            Err(ValidationError::InvalidAnimation(0))
        );
    }

    let mut combined = Scene::new();
    combined.add_root_node(Node::new());
    let map = combined.append(scene).unwrap();
    assert_eq!(
        combined.compute_effective_visibility(),
        [true, false, false]
    );
    let remapped = pointer.with_host(GltfPointerHost::Node(map[root])).unwrap();
    assert_eq!(
        combined[map[clip]].channels[0].target,
        AnimationTarget::Pointer(remapped.to_string())
    );
    let animations = combined.extract_animations().unwrap();
    assert_eq!(combined.clone().into_animations().unwrap(), animations);
    assert_eq!(
        animations.compute_effective_visibility(),
        [true, false, false]
    );
    assert_eq!(animations.animations, combined.animations);

    let extracted = combined.extract_subtree(map[child]).unwrap();
    assert_eq!(combined.into_subtree(map[child]).unwrap(), extracted);
    assert!(!extracted[root].visible && extracted[child].visible);
    assert_eq!(extracted.compute_effective_visibility(), [false, false]);
    assert_eq!(
        extracted[clip].channels[0].target,
        AnimationTarget::Pointer(PATH.into())
    );
}

#[test]
fn known_animation_pointers_require_existing_hosts_and_matching_values() {
    let material = "/materials/0/pbrMetallicRoughness/baseColorFactor";
    let camera = "/cameras/0/perspective/yfov";
    let light = "/extensions/KHR_lights_punctual/lights/0/color";
    let channels = vec![
        pointer_channel(material, AnimationValues::Vec4(vec![[1.0; 4]])),
        pointer_channel(camera, AnimationValues::Scalar(vec![1.0])),
        pointer_channel(light, AnimationValues::Vec3(vec![[1.0; 3]])),
    ];
    let mut scene = rigged_scene("Pointers", 0.0);
    let clip = scene.add_animation(AnimationClip::new(0.0, channels));
    scene.validate().unwrap();
    for (channel, arena, path) in [
        (0, "material", material),
        (1, "camera", camera),
        (2, "light", light),
    ] {
        let mut missing_host = scene.clone();
        missing_host[clip].channels[channel].target =
            AnimationTarget::Pointer(path.replace("/0/", "/99/"));
        assert_eq!(
            missing_host.validate(),
            Err(ValidationError::InvalidId { arena, id: 99 })
        );

        let mut wrong_type = scene.clone();
        // Quaternions have four components, but a glTF pointer to a vec4 requires Vec4 samples.
        wrong_type[clip].channels[channel].values =
            AnimationValues::Quat(vec![[0.0, 0.0, 0.0, 1.0]]);
        assert_eq!(
            wrong_type.validate(),
            Err(ValidationError::InvalidAnimation(clip.index()))
        );
    }
}

#[test]
fn known_animation_pointers_follow_append_and_extraction_remaps() {
    let mut incoming = rigged_scene("Pointers", 1.0);
    let channels = [
        "/materials/0/pbrMetallicRoughness/roughnessFactor",
        "/cameras/0/perspective/yfov",
        "/extensions/KHR_lights_punctual/lights/0/intensity",
    ];
    let clip = incoming.add_animation(AnimationClip::new(
        0.0,
        channels
            .iter()
            .map(|path| pointer_channel(path, AnimationValues::Scalar(vec![0.5])))
            .collect(),
    ));
    let initial = rigged_scene("Destination", 0.0);
    let mut combined = initial.clone();
    let map = combined.append_cloned(&incoming).unwrap();
    let mut moved = initial;
    moved.append(incoming).unwrap();
    assert_eq!(moved, combined);
    let targets = |scene: &Scene, clip: AnimationClipId| {
        scene[clip]
            .channels
            .iter()
            .map(|channel| channel.target.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        targets(&combined, map[clip]),
        [map[MaterialId(0)].0, map[CameraId(0)].0, map[LightId(0)].0,]
            .into_iter()
            .zip(channels)
            .map(|(id, path)| AnimationTarget::Pointer(path.replace("/0/", &format!("/{id}/"))))
            .collect::<Vec<_>>()
    );

    let root = map[NodeId(0)];
    let extracted = combined.extract_subtree(root).unwrap();
    assert_eq!(combined.clone().into_subtree(root).unwrap(), extracted);
    assert_eq!(
        targets(&extracted, AnimationClipId(1)),
        channels.map(|path| AnimationTarget::Pointer(path.into()))
    );
    let body_only = combined.extract_subtree(map[NodeId(2)]).unwrap();
    assert_eq!(
        targets(&body_only, AnimationClipId(1)),
        [AnimationTarget::Pointer(channels[0].into())]
    );

    let animations = combined.extract_animations().unwrap();
    assert_eq!(combined.into_animations().unwrap(), animations);
    assert_eq!(animations.animations.len(), 2);
    assert!(
        animations
            .animations
            .iter()
            .flat_map(|clip| &clip.channels)
            .all(|channel| !matches!(channel.target, AnimationTarget::Pointer(_)))
    );
}

#[test]
fn append_rejects_opaque_references_on_either_side_without_edits() {
    let original = rigged_scene("Existing", 2.0);
    let with_reference = scene_with_opaque_pointer();
    with_reference.validate().unwrap();
    for (receiver, incoming) in [(&original, &with_reference), (&with_reference, &original)] {
        let mut target = receiver.clone();
        assert!(matches!(
            target.append_cloned(incoming),
            Err(ValidationError::UnsupportedSceneReference(_))
        ));
        assert_eq!(&target, receiver);
    }
}

#[test]
fn appending_with_an_entity_free_scene_preserves_provenance() {
    let mut target = Scene::new();
    target.name = Some("Collection".into());
    target.space = SceneSpace::GLTF;
    let empty = target.clone();
    let mut source = rigged_scene("Document", 0.0);
    source[NodeId(0)].source_index = Some(4);
    source[AnimationClipId(0)].source_index = Some(2);
    source[AnimationClipId(0)].unique_source_name = Some("Idle".into());
    target.append(source).unwrap();
    target.append_cloned(&empty).unwrap();
    assert_eq!(target.name.as_deref(), Some("Collection"));
    assert_eq!(target[NodeId(0)].source_index, Some(4));
    assert_eq!(target[AnimationClipId(0)].source_index, Some(2));
    assert_eq!(
        target[AnimationClipId(0)].unique_source_name.as_deref(),
        Some("Idle")
    );
}

#[test]
fn texture_and_mesh_instance_queries_borrow_in_arena_order_and_check_missing_ids() {
    let mut scene = rigged_scene("Queries", 0.0);
    let [sampled, implicit] = &scene[MaterialId(0)].bindings[..] else {
        panic!()
    };
    let first = scene.resolve_texture_binding(sampled).unwrap();
    let second = scene.resolve_texture_binding(implicit).unwrap();
    assert!(std::ptr::eq(first.texture, &scene[TextureId(0)]));
    assert!(std::ptr::eq(second.texture, &scene[TextureId(1)]));
    assert!(std::ptr::eq(first.image, &scene[ImageId(0)]));
    assert!(std::ptr::eq(first.image, second.image));
    assert!(std::ptr::eq(first.sampler.unwrap(), &scene[SamplerId(0)]));
    assert!(second.sampler.is_none());
    let binding = *sampled;
    let missing_texture = TextureBinding::new(TextureRole::BaseColor, TextureId(u32::MAX));
    assert!(scene.resolve_texture_binding(&missing_texture).is_none());
    scene[TextureId(0)].image = ImageId(u32::MAX);
    assert!(scene.resolve_texture_binding(&binding).is_none());
    scene[TextureId(0)].image = ImageId(0);
    scene[TextureId(0)].sampler = Some(SamplerId(u32::MAX));
    assert!(scene.resolve_texture_binding(&binding).is_none());

    let unused = scene.add_mesh(LogicalMesh::default());
    let unrelated = scene.add_mesh(LogicalMesh::default());
    let intervening = scene.add_mesh_instance(NodeId(0), unrelated).unwrap();
    let hidden = scene.add_mesh_instance(NodeId(2), MeshId(0)).unwrap();
    scene[hidden].instance_transforms = Some(Vec::new());
    let rows: Vec<_> = scene.mesh_instances_for_mesh(MeshId(0)).collect();
    assert_eq!(
        rows.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [MeshInstanceId(0), MeshInstanceId(1), hidden]
    );
    assert!(std::ptr::eq(rows[2].1, &scene[hidden]));
    assert!(scene.mesh_instances_for_mesh(unused).next().is_none());
    let missing_mesh = MeshId(u32::MAX);
    scene[intervening].mesh = missing_mesh;
    assert!(scene.mesh_instances_for_mesh(missing_mesh).next().is_none());
}

fn translated_worlds(scene: &Scene, clip: AnimationClipId) -> WorldTransforms {
    let mut locals: Vec<_> = scene.nodes.iter().map(|node| node.transform).collect();
    for channel in &scene[clip].channels {
        if let (AnimationTarget::NodeTranslation(node), AnimationValues::Vec3(keys)) =
            (&channel.target, &channel.values)
            && let AuthoredTransform::Trs { translation, .. } = &mut locals[node.index()]
        {
            *translation = Vec3::from(keys[1]);
        }
    }
    scene.compute_world_transforms_with(&locals)
}

#[test]
fn extract_subtree_keeps_compacted_assets_and_animated_external_joint_ancestors() {
    let mut scene = rigged_scene("Dependency and unrelated data", 2.0);
    let map = scene.append(rigged_scene("Visible subtree", 7.0)).unwrap();
    let body = map[NodeId(2)];
    let dependency = NodeId(1);
    let joint = scene
        .add_child_node(dependency, named_node("External joint"))
        .unwrap();
    let child = scene
        .add_child_node(body, named_node("Visible child"))
        .unwrap();
    let skin = map[SkinId(0)];
    scene[skin].joints[0] = joint;
    scene[skin].joints[1] = NodeId(0);
    scene[skin].skeleton = Some(dependency);
    scene[body].cameras.push(map[CameraId(0)]);
    scene[child].lights.push(map[LightId(0)]);
    let second_placement = scene.add_mesh_instance(child, map[MeshId(0)]).unwrap();
    scene[second_placement].skin = Some(skin);
    scene.add_animation(AnimationClip::new(
        0.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeScale(map[NodeId(3)]),
            AnimationInterpolation::Step,
            vec![0.0],
            AnimationValues::Vec3(vec![[1.0; 3]]),
        )],
    ));
    let extracted = scene.extract_subtree(body).unwrap();
    extracted.validate().unwrap();

    let retained = [NodeId(0), dependency, map[NodeId(0)], body, joint, child];
    let source_worlds = scene.compute_world_transforms();
    let output_worlds = extracted.compute_world_transforms();
    let animated_source = translated_worlds(&scene, AnimationClipId(0));
    let animated_output = translated_worlds(&extracted, AnimationClipId(0));
    assert_eq!(extracted.roots, [NodeId(0), NodeId(2)]);
    assert_eq!(extracted.nodes.len(), retained.len());
    for (id, source) in retained.into_iter().enumerate() {
        let id = NodeId::try_from(id).unwrap();
        assert_eq!(extracted[id].name, scene[source].name);
        assert_eq!(output_worlds[id], source_worlds[source]);
        assert_eq!(animated_output[id], animated_source[source]);
    }
    assert_eq!(extracted[NodeId(3)].cameras, [CameraId(0)]);
    assert_eq!(extracted[NodeId(5)].lights, [LightId(0)]);
    for id in [NodeId(0), NodeId(1), NodeId(2), NodeId(4)] {
        assert!(extracted[id].cameras.is_empty());
        assert!(extracted[id].lights.is_empty());
        assert!(extracted[id].mesh_instances.is_empty());
    }
    assert_eq!(extracted.cameras.len(), 1);
    assert_eq!(extracted.lights.len(), 1);
    assert_eq!(extracted.animations.len(), 2);
    assert_eq!(extracted[AnimationClipId(0)].channels.len(), 3);
    let targets: Vec<_> = extracted[AnimationClipId(1)]
        .channels
        .iter()
        .map(|channel| channel.target.clone())
        .collect();
    assert_eq!(
        targets,
        [
            AnimationTarget::NodeRotation(NodeId(2)),
            AnimationTarget::NodeScale(NodeId(3)),
            AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0)),
        ]
    );

    assert_eq!(extracted.meshes.len(), 1);
    assert_eq!(extracted.skins.len(), 1);
    assert_eq!(extracted.mesh_instances.len(), 2);
    for instance in &extracted.mesh_instances {
        assert_eq!(instance.mesh, MeshId(0));
        assert_eq!(instance.skin, Some(SkinId(0)));
    }
    assert_eq!(extracted[SkinId(0)].joints, [NodeId(4), NodeId(0)]);
    assert_eq!(extracted[SkinId(0)].skeleton, Some(NodeId(1)));
    assert_eq!(extracted.materials.len(), 2);
    assert_eq!(extracted.material_variants.len(), 1);
    assert_eq!(extracted.textures.len(), 2);
    assert_eq!(extracted.images.len(), 1);
    assert_eq!(extracted.samplers.len(), 1);
    let primitive = &extracted[MeshId(0)].primitives[0];
    assert_eq!(primitive.material, Some(MaterialId(0)));
    assert_eq!(
        primitive.material_variants,
        [(MaterialVariantId(0), MaterialId(1))]
    );
    let binding = &extracted[MaterialId(1)].bindings[0];
    let resolved = extracted.resolve_texture_binding(binding).unwrap();
    assert!(std::ptr::eq(resolved.image, &extracted[ImageId(0)]));
    assert!(std::ptr::eq(
        resolved.sampler.unwrap(),
        &extracted[SamplerId(0)]
    ));
}

#[test]
fn extract_animations_keeps_morph_binding_stubs_without_render_payloads() {
    let mut scene = rigged_scene("Animation library", 2.0);
    let map = scene.append(rigged_scene("Animated rig", 7.0)).unwrap();
    scene[AnimationClipId(0)].channels.clear();
    scene[map[MeshId(0)]].name = Some("Morph driver".into());
    scene[map[MeshId(0)]].morph_targets[1].name = Some("Brow".into());
    scene[map.mesh_instances[0]].collision_role = baozi_core::CollisionRole::Collision;
    let extracted = scene.extract_animations().unwrap();
    extracted.validate().unwrap();

    assert_eq!(extracted.space, scene.space);
    assert_eq!(
        extracted.canonical_node_paths(),
        scene.canonical_node_paths()
    );
    assert_eq!(
        extracted.compute_world_transforms(),
        scene.compute_world_transforms()
    );
    assert_eq!(extracted.skins, scene.skins);
    assert_eq!(extracted.animations.len(), 2);
    assert!(extracted[AnimationClipId(0)].channels.is_empty());
    assert_eq!(extracted.meshes.len(), 1);
    assert_eq!(extracted.mesh_instances.len(), 2);
    let stub = &extracted[MeshId(0)];
    let source = &scene[map[MeshId(0)]];
    assert_eq!(stub.name, source.name);
    assert_eq!(stub.morph_targets, source.morph_targets);
    assert_eq!(stub.default_morph_weights, source.default_morph_weights);
    assert!(stub.primitives.is_empty());
    assert!(!source.primitives.is_empty());
    for (source_id, (id, instance)) in extracted.mesh_instances_iter().enumerate() {
        let original = &scene[map.mesh_instances[source_id]];
        assert_eq!(instance.mesh, MeshId(0));
        assert_eq!(instance.node, original.node);
        assert_eq!(instance.morph_weights, original.morph_weights);
        assert_eq!(instance.skin, original.skin);
        assert_eq!(instance.collision_role, original.collision_role);
        assert!(instance.instance_transforms.is_none());
        assert_eq!(extracted[instance.node].mesh_instances, [id]);
    }
    assert_eq!(
        extracted[AnimationClipId(1)].channels[4].target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    assert_eq!(
        extracted[AnimationClipId(1)].channels[5].target,
        AnimationTarget::SparseMorphWeight {
            instance: MeshInstanceId(1),
            target_index: 1
        }
    );
    assert!(
        extracted
            .nodes
            .iter()
            .all(|node| node.cameras.is_empty() && node.lights.is_empty())
    );
    assert!(
        extracted.images.is_empty()
            && extracted.textures.is_empty()
            && extracted.samplers.is_empty()
    );
    assert!(extracted.materials.is_empty() && extracted.material_variants.is_empty());
    assert!(extracted.cameras.is_empty() && extracted.lights.is_empty());
}

#[test]
fn extraction_rejects_invalid_roots_and_opaque_scene_index_data() {
    let scene = rigged_scene("Existing", 2.0);
    let missing = NodeId(u32::MAX);
    assert_eq!(
        scene.extract_subtree(missing),
        Err(ValidationError::InvalidId {
            arena: "node",
            id: missing.0
        })
    );
    let scene = scene_with_opaque_pointer();
    assert!(matches!(
        scene.extract_subtree(NodeId(0)),
        Err(ValidationError::UnsupportedSceneReference(_))
    ));
    assert!(matches!(
        scene.extract_animations(),
        Err(ValidationError::UnsupportedSceneReference(_))
    ));
}
