use baozi_core::*;

fn translation(x: f32, y: f32, z: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, y, z),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

#[test]
fn effective_visibility_follows_ancestors_and_leaves_transforms_and_cameras_intact() {
    assert!(Node::default().visible);
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let mut hidden = Node::new();
    hidden.visible = false;
    hidden.transform = translation(1.0, 2.0, 3.0);
    let hidden = scene.add_child_node(root, hidden).unwrap();
    let child = scene.add_child_node(hidden, Node::new()).unwrap();
    let sibling = scene.add_child_node(root, Node::new()).unwrap();
    let camera = scene.add_camera(Camera::default());
    scene[child].cameras.push(camera);

    assert_eq!(
        scene.compute_effective_visibility(),
        [true, false, false, true]
    );
    assert!(!scene.is_node_visible(child));
    assert!(scene.is_node_visible(sibling));
    assert!(!scene.is_node_visible(NodeId(u32::MAX)));
    assert!(scene[child].visible);
    assert_eq!(scene[child].cameras, [camera]);
    assert_eq!(
        scene.compute_world_transforms()[child],
        scene[hidden].transform.to_matrix()
    );
    assert_eq!(
        scene
            .inspect_features()
            .entities(SceneFeature::NodeVisibility),
        [FeatureEntity::Node(hidden)],
    );
}

#[cfg(feature = "serde")]
#[test]
fn node_visibility_defaults_to_true_for_older_serialized_nodes() {
    let mut node = Node::new();
    node.visible = false;
    let mut serialized = serde_json::to_value(&node).unwrap();
    assert_eq!(
        serde_json::from_value::<Node>(serialized.clone()).unwrap(),
        node
    );
    serialized.as_object_mut().unwrap().remove("visible");
    assert_eq!(
        serde_json::from_value::<Node>(serialized).unwrap(),
        Node::new()
    );
}

#[test]
fn builders_link_arenas_and_placements_in_authored_order() {
    let mut scene = Scene::new();
    let mut root_node = Node::new();
    root_node.transform = translation(2.0, 0.0, 0.0);
    let root = scene.add_root_node(root_node);
    let mut child_node = Node::new();
    child_node.transform = translation(0.0, 3.0, 0.0);
    let child = scene.add_child_node(root, child_node).unwrap();

    let image = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: [255; 4].into(),
    }));
    let sampler = scene.add_sampler(Sampler::default());
    let mut texture = Texture::new(image);
    texture.sampler = Some(sampler);
    let texture = scene.add_texture(texture);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    assert_eq!(
        material.binding(TextureRole::BaseColor),
        material.bindings.first()
    );
    let material = scene.add_material(material);
    let variant = scene.add_material_variant(MaterialVariant::new("alternate"));

    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    primitive.material = Some(material);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0; 2]]),
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let empty = scene.add_mesh(LogicalMesh::default());
    let unplaced = scene.add_mesh(LogicalMesh::default());
    let instance = scene.add_mesh_instance(child, mesh).unwrap();
    scene[instance].instance_transforms =
        Some(vec![translation(0.0, 0.0, 7.0), translation(0.0, 0.0, 9.0)]);
    let hidden = scene.add_mesh_instance(child, empty).unwrap();
    scene[hidden].instance_transforms = Some(Vec::new());

    scene.add_skin(Skin::new(vec![root], vec![Mat4::IDENTITY]));
    scene.add_animation(AnimationClip::new(0.0, Vec::new()));
    let camera = scene.add_camera(Camera::default());
    let light = scene.add_light(Light::default());
    scene[root].cameras.push(camera);
    scene[child].lights.push(light);

    assert!(scene.add_child_node(NodeId(u32::MAX), Node::new()).is_err());
    assert!(scene.add_mesh_instance(child, MeshId(u32::MAX)).is_err());
    assert_eq!(scene.roots, [root]);
    assert_eq!(scene[root].children, [child]);
    assert_eq!(scene[child].parent, Some(root));
    assert_eq!(scene[child].mesh_instances, [instance, hidden]);
    assert_eq!(
        scene.nodes_iter().map(|(id, _)| id).collect::<Vec<_>>(),
        [root, child]
    );
    assert_eq!(scene.material_variants_iter().next().unwrap().0, variant);
    assert_eq!(scene.validate(), Ok(()));

    let worlds = scene.compute_world_transforms();
    assert_eq!(worlds.get(child), Some(worlds[child]));
    assert_eq!(
        worlds[child].transform_point3(Vec3::ZERO),
        Vec3::new(2.0, 3.0, 0.0)
    );
    let placements: Vec<_> = scene.placements_with_unplaced(&worlds).collect();
    assert_eq!(placements.len(), 3);
    assert_eq!(placements[0].instance, Some(instance));
    assert_eq!(placements[1].node, Some(child));
    assert_eq!(placements[2].mesh, unplaced);
    assert_eq!(placements[2].node, None);
    assert_eq!(placements[2].transform, Mat4::IDENTITY);
    let origins: Vec<_> = scene
        .placements(&worlds)
        .map(|placement| placement.transform.transform_point3(Vec3::ZERO).to_array())
        .collect();
    assert_eq!(origins, [[2.0, 3.0, 7.0], [2.0, 3.0, 9.0]]);
}

#[test]
fn palette_uses_override_worlds_and_reuses_output() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let mut child = Node::new();
    child.transform = translation(2.0, 0.0, 0.0);
    let joint = scene.add_child_node(root, child).unwrap();
    let worlds = scene.compute_world_transforms_with(&[translation(6.0, 0.0, 0.0)]);
    assert_eq!(
        worlds[joint].transform_point3(Vec3::ZERO),
        Vec3::new(8.0, 0.0, 0.0)
    );

    let mut skin = Skin::new(vec![joint], vec![translation(-1.0, 0.0, 0.0).to_matrix()]);
    let mesh_world_inverse = Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(0.5, 2.0, 3.0));
    let mut palette = Vec::with_capacity(4);
    let storage = palette.as_ptr();
    skin.compute_palette(&worlds, Some(mesh_world_inverse), &mut palette)
        .unwrap();
    assert_eq!(palette.as_ptr(), storage);
    assert_eq!(
        palette[0].transform_point3(Vec3::ZERO),
        Vec3::new(3.5, 0.0, 0.0)
    );

    skin.joints.push(root);
    assert_eq!(
        skin.compute_palette(&worlds, None, &mut palette),
        Err(ValidationError::InvalidSkinPalette)
    );
    assert!(palette.is_empty());
    skin.joints = vec![NodeId(u32::MAX)];
    assert!(matches!(
        skin.compute_palette(&worlds, None, &mut palette),
        Err(ValidationError::InvalidId { .. })
    ));
    assert!(palette.is_empty());
}

#[test]
fn primitive_queries_keep_corner_parity_and_index_width() {
    let mut primitive = Primitive::new(TopologyKind::TriangleStrip, vec![[0.0_f32; 3]; 4].into());
    assert_eq!(primitive.indices_u16(), None);
    assert_eq!(primitive.triangle_corners(0), Some([0, 1, 2]));
    assert_eq!(primitive.triangle_corners(1), Some([2, 1, 3]));
    assert_eq!(primitive.triangle_corners(usize::MAX), None);
    primitive.indices = Some(vec![0, 1, 2, u32::from(u16::MAX)]);
    assert_eq!(primitive.indices_u16(), Some(vec![0, 1, 2, u16::MAX]));
    primitive.indices.as_mut().unwrap()[3] += 1;
    assert_eq!(primitive.indices_u16(), None);
    assert!(primitive.is_vertex_domain());
    primitive.normals = Some(TypedAttribute::new(AttributeDomain::Corner, Vec::new()));
    assert!(!primitive.is_vertex_domain());
}

#[test]
fn arena_ids_check_integer_conversions_and_display_the_numeric_index() {
    let id = NodeId::try_from(42_usize).unwrap();
    assert_eq!(id, NodeId::from(42_u32));
    assert_eq!(u32::from(id), 42);
    assert_eq!(id.to_string(), "42");
    if let Some(overflow) = (u32::MAX as usize).checked_add(1) {
        assert!(NodeId::try_from(overflow).is_err());
    }
}
