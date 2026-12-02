use baozi_core::{
    AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, InfluenceRows,
    LogicalMesh, Mat4, Node, Primitive, Quat, Scene, Skin, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute, Vec3,
};
use baozi_eval::{
    BakeOptions, EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose,
    pack::{
        PackedIndices, PackedMesh, VertexAttributeSpec::*, VertexLayout, pack_evaluated_primitive,
        pack_primitive,
    },
};

fn points(count: usize) -> Primitive {
    Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]; count].into())
}

fn float_bytes(values: impl IntoIterator<Item = f32>) -> Vec<u8> {
    values.into_iter().flat_map(f32::to_le_bytes).collect()
}

#[test]
fn evaluated_packing_reverses_triangle_winding_under_reflection() {
    let mut triangle = Primitive::new(
        TopologyKind::Triangles,
        vec![[1.0_f32, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 1.0, 0.0]].into(),
    );
    triangle.indices = Some(vec![0, 1, 2]);
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![
        AuthoredTransform::default(),
        AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(-1.0, 1.0, 1.0),
        },
    ]);
    let evaluator = SceneEvaluator::new();
    let layout = VertexLayout::new([PositionF32]);
    let mut evaluated = EvaluatedPrimitive::default();
    for skinned in [false, true] {
        if skinned {
            let joint = scene.add_root_node(Node::new());
            let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
            scene[instance].skin = Some(skin);
            scene[mesh].primitives[0].influences = Some(InfluenceRows::new(
                vec![0, 1, 2, 3],
                vec![0; 3],
                vec![1.0; 3],
            ));
            // For skinned vertices the node transform is already factored out of the palette.
            scene[node].transform = scene[instance].instance_transforms.as_ref().unwrap()[1];
        }
        let pose = ScenePose::from_rest(&scene).unwrap();
        for (placement, x, indices) in [(0, 1.0, [0, 1, 2]), (1, -1.0, [0, 2, 1])] {
            for deform in [
                SceneEvaluator::deform_primitive_at,
                SceneEvaluator::deform_positions_at,
            ] {
                deform(
                    &evaluator,
                    &scene,
                    &pose,
                    instance,
                    placement,
                    0,
                    &mut evaluated,
                )
                .unwrap();
                let packed =
                    pack_evaluated_primitive(&scene[mesh].primitives[0], &evaluated, &layout)
                        .unwrap();
                assert_eq!(packed.indices, PackedIndices::U16(indices.to_vec()));
                assert_eq!(
                    packed.vertices,
                    float_bytes([x, 0.0, 0.0, 2.0 * x, 0.0, 0.0, x, 1.0, 0.0])
                );
            }
        }
    }
}

#[test]
fn rigid_fallback_triangles_share_winding_across_deformation_baking_and_packing() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let positions = [[1.0_f32, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 1.0, 0.0]];
    let primitives = [
        InfluenceRows::new(vec![0; 4], vec![], vec![]),
        InfluenceRows::new(vec![0, 1, 2, 3], vec![0; 3], vec![0.0; 3]),
    ]
    .map(|rows| {
        let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
        primitive.influences = Some(rows);
        primitive
    });
    let mesh = scene.add_mesh(LogicalMesh::new(primitives.into()));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let mirror = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    scene[node].transform = mirror;
    scene[instance].skin = Some(skin);
    let evaluator = SceneEvaluator::new();
    let layout = VertexLayout::new([PositionF32]);
    let mut evaluated = EvaluatedPrimitive::default();

    for (placement, reflected, indices, x) in [
        (AuthoredTransform::IDENTITY, true, [0_u16, 2, 1], -1.0),
        (mirror, false, [0, 1, 2], 1.0),
    ] {
        scene[instance].instance_transforms = Some(vec![placement]);
        let pose = ScenePose::from_rest(&scene).unwrap();
        let mut options = BakeOptions::default();
        options.max_indices = if reflected { 6 } else { 0 };
        let baked = evaluator.bake_pose_with(&scene, &pose, &options).unwrap();
        let baked_mesh = &baked[baked.mesh_instances[0].mesh];
        let expected_vertices = float_bytes([x, 0.0, 0.0, 2.0 * x, 0.0, 0.0, x, 1.0, 0.0]);

        for (index, source) in scene[mesh].primitives.iter().enumerate() {
            for deform in [
                SceneEvaluator::deform_primitive_at,
                SceneEvaluator::deform_positions_at,
            ] {
                deform(
                    &evaluator,
                    &scene,
                    &pose,
                    instance,
                    0,
                    index,
                    &mut evaluated,
                )
                .unwrap();
                assert_eq!(evaluated.reflected_placement, reflected);
                assert_eq!(evaluated.is_face_reflected(0), reflected);
                let packed = pack_evaluated_primitive(source, &evaluated, &layout).unwrap();
                assert_eq!(packed.indices, PackedIndices::U16(indices.to_vec()));
                assert_eq!(packed.vertices, expected_vertices);
                assert_eq!(
                    pack_primitive(&baked_mesh.primitives[index], &layout).unwrap(),
                    packed
                );
                assert_eq!(baked_mesh.primitives[index].indices.is_some(), reflected);
            }
        }
    }
}

#[test]
fn mixed_skinning_uses_rigid_winding_only_for_faces_with_no_weighted_vertices() {
    let mut scene = Scene::new();
    let mut node = Node::new();
    let mirror = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    node.transform = mirror;
    let node = scene.add_root_node(node);
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let mut faces = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
        ]
        .into(),
    );
    faces.influences = Some(InfluenceRows::new(
        vec![0, 0, 0, 0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mut polygons = faces.clone();
    polygons.topology = TopologyKind::Polygons;
    polygons.polygon_face_sizes = Some(vec![3, 3]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![faces, polygons]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![mirror, AuthoredTransform::IDENTITY]);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let evaluator = SceneEvaluator::new();
    let baked = evaluator.bake_pose(&scene, &pose).unwrap();
    let layout = VertexLayout::new([PositionF32]);
    let mut evaluated = EvaluatedPrimitive::default();
    for (placement, reflected, indices) in [
        (0, [false, true], [0, 1, 2, 3, 5, 4]),
        (1, [true, false], [0, 2, 1, 3, 4, 5]),
    ] {
        let baked_mesh = &baked[baked.mesh_instances[placement].mesh];
        for (index, source) in scene[mesh].primitives.iter().enumerate() {
            evaluator
                .deform_positions_at(&scene, &pose, instance, placement, index, &mut evaluated)
                .unwrap();
            assert_eq!(
                [0, 1].map(|face| evaluated.is_face_reflected(face)),
                reflected
            );
            let packed = pack_evaluated_primitive(source, &evaluated, &layout).unwrap();
            assert_eq!(packed.indices, PackedIndices::U16(indices.to_vec()));
            assert_eq!(
                pack_primitive(&baked_mesh.primitives[index], &layout).unwrap(),
                packed
            );
        }
    }
}

#[test]
fn evaluated_packing_reverses_mirrored_skin_polygons_without_reordering_vertices() {
    let mut polygon = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]
        .into(),
    );
    polygon.polygon_face_sizes = Some(vec![4]);
    polygon.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 4],
        vec![0; 4],
        vec![1.0; 4],
    ));
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![polygon]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    }]);
    scene.validate().unwrap();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut evaluated = EvaluatedPrimitive::default();
    SceneEvaluator::new()
        .deform_positions_at(&scene, &pose, instance, 0, 0, &mut evaluated)
        .unwrap();
    let packed = pack_evaluated_primitive(
        &scene[mesh].primitives[0],
        &evaluated,
        &VertexLayout::new([PositionF32]),
    )
    .unwrap();
    assert_eq!(packed.indices, PackedIndices::U16(vec![0, 3, 2, 1]));
    assert_eq!(
        packed.vertices,
        float_bytes([0.0, 0.0, 0.0, -1.0, 0.0, 0.0, -1.0, 1.0, 0.0, 0.0, 1.0, 0.0])
    );
}

#[test]
fn constructs_a_packed_mesh_from_owned_buffers() {
    let packed = PackedMesh::new(vec![1, 2, 3, 4, 5, 6], PackedIndices::U32(vec![1, 0]), 3, 2);
    assert_eq!(packed.vertices, [1, 2, 3, 4, 5, 6]);
    assert_eq!(packed.indices, PackedIndices::U32(vec![1, 0]));
    assert_eq!(packed.stride, 3);
    assert_eq!(packed.vertex_count, 2);
}

#[test]
fn index_width_uses_referenced_vertices_and_writes_little_endian_bytes() {
    let mut primitive = points(65_537);
    let layout = VertexLayout::new([PositionF32]);
    primitive.indices = Some(vec![256, 65_535, 0]);
    let narrow = pack_primitive(&primitive, &layout).unwrap().indices;
    assert_eq!(narrow, PackedIndices::U16(vec![256, 65_535, 0]));
    assert_eq!(narrow.to_le_bytes().unwrap(), [0, 1, 255, 255, 0, 0]);

    primitive.indices = Some(vec![65_536, 258, 0]);
    let wide = pack_primitive(&primitive, &layout).unwrap().indices;
    assert_eq!(wide, PackedIndices::U32(vec![65_536, 258, 0]));
    assert_eq!(
        wide.to_le_bytes().unwrap(),
        [0, 0, 1, 0, 2, 1, 0, 0, 0, 0, 0, 0]
    );
}

#[test]
fn index_only_packing_distinguishes_implicit_and_explicit_empty_streams() {
    let mut primitive = points(3);
    assert_eq!(
        PackedIndices::from_primitive(&primitive).unwrap(),
        PackedIndices::U16(vec![0, 1, 2])
    );

    primitive.indices = Some(Vec::new());
    let empty = PackedIndices::from_primitive(&primitive).unwrap();
    assert_eq!(empty, PackedIndices::U16(Vec::new()));
    assert!(empty.is_empty());
    assert!(empty.to_le_bytes().unwrap().is_empty());

    primitive.indices = Some(vec![3]);
    assert!(matches!(
        PackedIndices::from_primitive(&primitive),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn strips_reserve_the_maximum_index_for_primitive_restart() {
    let mut primitive = points(65_536);
    primitive.topology = TopologyKind::TriangleStrip;
    primitive.indices = Some(vec![0, 65_534, 2]);
    assert_eq!(
        PackedIndices::from_primitive(&primitive).unwrap(),
        PackedIndices::U16(vec![0, 65_534, 2])
    );
    primitive.indices = None;
    let PackedIndices::U32(indices) = PackedIndices::from_primitive(&primitive).unwrap() else {
        panic!("the u16 restart index must use a u32 index buffer");
    };
    assert_eq!(indices.len(), 65_536);
    assert_eq!(indices.last(), Some(&65_535));
}

#[test]
fn interleaves_attributes_in_layout_order_without_padding() {
    let mut primitive = Primitive::new(
        TopologyKind::Points,
        vec![[1.0_f32, -2.0, 3.0], [4.0, 5.0, -6.0]].into(),
    );
    let domain = AttributeDomain::Vertex;
    primitive.normals = Some(TypedAttribute::new(
        domain,
        vec![[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        domain,
        vec![[0.0, 1.0, 0.0, -1.0], [0.0, 0.0, 1.0, 1.0]],
        TangentBasis::SignInW,
    ));
    for coordinates in [vec![[8.0, 8.0]; 2], vec![[0.25, 0.75], [2.0, -1.0]]] {
        primitive.texcoords.push(TexcoordChannel::new(
            domain,
            TexcoordValues::Vec2(coordinates),
        ));
    }
    let near_half = 0.503_921_57_f32;
    primitive.colors.push(ColorChannel::new(
        domain,
        ColorInterpretation::SrgbColor,
        vec![[-0.5, 0.5, 1.5, near_half], [1.0, 0.0, 0.25, 0.75]],
    ));
    let layout = VertexLayout::new([
        PositionF32,
        TexcoordF32(1),
        ColorUnorm8(0),
        NormalF32,
        TangentF32,
        ColorF32(0),
    ]);

    let packed = pack_primitive(&primitive, &layout).unwrap();
    let mut expected = float_bytes([1.0, -2.0, 3.0, 0.25, 0.75]);
    expected.extend([0, 128, 255, 128]);
    expected.extend(float_bytes([
        1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, -0.5, 0.5, 1.5, near_half,
    ]));
    expected.extend(float_bytes([4.0, 5.0, -6.0, 2.0, -1.0]));
    expected.extend([255, 0, 64, 191]);
    expected.extend(float_bytes([
        0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.25, 0.75,
    ]));
    assert_eq!(packed.vertices, expected);
    assert_eq!(packed.vertex_count, 2);
    assert_eq!(packed.stride, 68);
    assert_eq!(layout.stride().unwrap(), 68);
}

#[test]
fn rejects_corner_and_face_domains_even_when_their_attributes_are_unselected() {
    let mut primitive = points(1);
    let layout = VertexLayout::new([PositionF32]);
    for domain in [AttributeDomain::Corner, AttributeDomain::Face] {
        primitive.normals = Some(TypedAttribute::new(domain, vec![[0.0, 0.0, 1.0]]));
        assert!(matches!(
            pack_primitive(&primitive, &layout),
            Err(EvalError::Unsupported(message)) if message.contains("UnifyAndJoinVertices")
        ));
        assert_eq!(
            PackedIndices::from_primitive(&primitive).unwrap(),
            PackedIndices::U16(vec![0])
        );
    }
}

#[test]
fn requires_the_requested_format_and_one_value_per_vertex() {
    let mut primitive = points(1);
    assert!(matches!(
        pack_primitive(&primitive, &VertexLayout::new([])),
        Err(EvalError::InvalidData(_))
    ));
    let layout = VertexLayout::new([TexcoordF32(0)]);
    assert!(matches!(
        pack_primitive(&primitive, &layout),
        Err(EvalError::InvalidData(_))
    ));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(Vec::new()),
    ));
    assert!(matches!(
        pack_primitive(&primitive, &layout),
        Err(EvalError::InvalidData(_))
    ));
    primitive.texcoords[0].values = TexcoordValues::Vec3(vec![[0.0, 0.0, 0.5]]);
    assert!(matches!(
        pack_primitive(&primitive, &layout),
        Err(EvalError::Unsupported(_))
    ));
}

#[test]
fn narrows_f64_positions_and_rejects_nonfinite_output() {
    let mut primitive = points(1);
    let layout = VertexLayout::new([PositionF32]);
    primitive.positions = vec![[1.0_f64 + 2.0_f64.powi(-25), -0.0, f64::MIN_POSITIVE]].into();
    assert_eq!(
        pack_primitive(&primitive, &layout).unwrap().vertices,
        [0, 0, 128, 63, 0, 0, 0, 128, 0, 0, 0, 0]
    );
    for value in [f64::MAX, f64::INFINITY, f64::NAN] {
        primitive.positions = vec![[value, 0.0, 0.0]].into();
        assert!(matches!(
            pack_primitive(&primitive, &layout),
            Err(EvalError::NonFinite(_))
        ));
    }
    primitive.positions = vec![[f32::NEG_INFINITY, 0.0, 0.0]].into();
    assert!(matches!(
        pack_primitive(&primitive, &layout),
        Err(EvalError::NonFinite(_))
    ));
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::Data,
        vec![[0.0, 0.0, f32::NAN, 1.0]],
    ));
    assert!(matches!(
        pack_primitive(&primitive, &VertexLayout::new([ColorUnorm8(0)])),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn packs_sparse_influences_in_csr_order_and_zero_fills_missing_lanes() {
    let mut primitive = points(3);
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 6, 6, 8],
        vec![255, 8, 4, 2, 65_535, 258, 7, 6],
        vec![0.0, 0.5, 1.0, 2.0, 0.125, 1.5, 0.25, 0.75],
    ));
    let layout = VertexLayout::new([
        JointsU8(0),
        WeightsUnorm8(0),
        JointsU16(1),
        WeightsF32(1),
        JointsU8(u32::MAX),
        WeightsUnorm8(u32::MAX),
    ]);
    let packed = pack_primitive(&primitive, &layout).unwrap();
    assert_eq!(packed.stride, 40);
    let mut first = vec![255, 8, 4, 2, 0, 128, 255, 255, 255, 255, 2, 1, 0, 0, 0, 0];
    first.extend(float_bytes([0.125, 1.5, 0.0, 0.0]));
    first.extend([0; 8]);
    assert_eq!(&packed.vertices[..40], first.as_slice());
    assert_eq!(&packed.vertices[40..80], &[0; 40]);
    assert_eq!(&packed.vertices[80..88], &[7, 6, 0, 0, 64, 191, 0, 0]);
    assert_eq!(&packed.vertices[88..], &[0; 32]);

    primitive.influences = None;
    assert_eq!(
        pack_primitive(&primitive, &layout).unwrap().vertices,
        [0; 120]
    );
}

#[test]
fn rejects_joint_width_overflow_and_invalid_weights() {
    let mut primitive = points(1);
    let u8_layout = VertexLayout::new([JointsU8(0)]);
    let u16_layout = VertexLayout::new([JointsU16(0)]);
    primitive.influences = Some(InfluenceRows::new(vec![0, 1], vec![256], vec![1.0]));
    assert!(matches!(
        pack_primitive(&primitive, &u8_layout),
        Err(EvalError::InvalidData(_))
    ));
    assert_eq!(
        pack_primitive(&primitive, &u16_layout).unwrap().vertices,
        [0, 1, 0, 0, 0, 0, 0, 0]
    );
    primitive.influences = Some(InfluenceRows::new(vec![0, 1], vec![65_536], vec![1.0]));
    assert!(matches!(
        pack_primitive(&primitive, &u16_layout),
        Err(EvalError::InvalidData(_))
    ));

    let weights = VertexLayout::new([WeightsUnorm8(0)]);
    primitive.influences = Some(InfluenceRows::new(vec![0, 1], vec![0], vec![-0.25]));
    assert!(matches!(
        pack_primitive(&primitive, &weights),
        Err(EvalError::InvalidData(_))
    ));
    primitive.influences = Some(InfluenceRows::new(vec![0, 1], vec![0], vec![f32::NAN]));
    assert!(matches!(
        pack_primitive(&primitive, &weights),
        Err(EvalError::NonFinite(_))
    ));
}

#[test]
fn rejects_malformed_influence_storage_even_for_a_missing_set() {
    let mut primitive = points(2);
    let layout = VertexLayout::new([WeightsF32(u32::MAX)]);
    for rows in [
        InfluenceRows::new(vec![0, 1], vec![0], vec![1.0]),
        InfluenceRows::new(vec![0, 0, 1, 1], vec![0], vec![1.0]),
        InfluenceRows::new(vec![1, 1, 1], vec![0], vec![1.0]),
        InfluenceRows::new(vec![0, 0, 0], vec![0], vec![1.0]),
        InfluenceRows::new(vec![0, 0, 1], vec![], vec![]),
        InfluenceRows::new(vec![0, 0, 1], vec![0], vec![]),
        InfluenceRows::new(vec![0, 0, 1], vec![0], vec![1.0, 0.0]),
        InfluenceRows::new(vec![0, 2, 1], vec![0], vec![1.0]),
    ] {
        primitive.influences = Some(rows);
        assert!(matches!(
            pack_primitive(&primitive, &layout),
            Err(EvalError::InvalidData(_))
        ));
    }
    primitive.influences = Some(InfluenceRows::new(vec![0, 0, 1], vec![0], vec![f32::NAN]));
    assert!(matches!(
        pack_primitive(&primitive, &layout),
        Err(EvalError::NonFinite(_))
    ));
}
