use baozi_core::*;
use baozi_postprocess::{
    BatchMaterials, OptimizeMeshes, PassContext, Pipeline, PostProcessErrorKind,
    PostProcessFlags as Flags, PostProcessPass, PostProcessProgress,
};

use super::animate_visibility;

fn translated(x: f32) -> Node {
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    node
}

fn triangle(material: MaterialId) -> Primitive {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    draw.material = Some(material);
    draw
}

fn attach(scene: &mut Scene, node: NodeId, draws: Vec<Primitive>) -> MeshInstanceId {
    let mesh = scene.add_mesh(LogicalMesh::new(draws));
    scene.add_mesh_instance(node, mesh).unwrap()
}

fn batch(scene: &mut Scene) {
    Pipeline::new()
        .with(BatchMaterials::default())
        .run(scene)
        .unwrap();
}

fn animate_translation(scene: &mut Scene, node: NodeId) {
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]]),
        )],
    ));
}

#[test]
fn bakes_sibling_affines_and_keeps_reflected_attributes_aligned() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let parent = scene.add_root_node(translated(10.0));
    let left = scene.add_child_node(parent, translated(2.0)).unwrap();
    let mut right = Node::new();
    right.transform = AuthoredTransform::Trs {
        translation: Vec3::new(8.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-2.0, 3.0, 1.0),
    };
    let right = scene.add_child_node(parent, right).unwrap();
    let mut draw = triangle(material);
    draw.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[1.0, 0.0, 1.0]; 3],
    });
    draw.tangents = Some(TangentAttribute {
        domain: AttributeDomain::Vertex,
        basis: TangentBasis::MikkTSpace(0),
        values: vec![[1.0, 0.0, 0.0, 1.0]; 3],
    });
    draw.bitangents = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 1.0, 0.0]; 3],
    });
    draw.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    let leader = attach(&mut scene, left, vec![draw.clone()]);
    draw.indices = Some(vec![0, 1, 2]);
    let absorbed = attach(&mut scene, right, vec![draw]);
    scene[absorbed].instance_transforms = Some(vec![AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 1.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }]);
    let leader_mesh = scene[leader].mesh;
    let absorbed_mesh = scene[absorbed].mesh;
    scene[leader_mesh].source_index = Some(0);
    scene[absorbed_mesh].source_index = Some(1);
    let bounds = scene.compute_bounds_f64();
    let mut context = PassContext::new().with_arena_remap(&scene);

    BatchMaterials::default()
        .run(&mut scene, &mut context)
        .unwrap();

    assert_eq!(scene[parent].children, [left, right]);
    assert_eq!(scene[parent].mesh_instances, [leader]);
    assert!(scene[left].mesh_instances.is_empty());
    assert!(scene[right].mesh_instances.is_empty());
    assert!(scene[leader].instance_transforms.is_none());
    assert_eq!(scene.compute_bounds_f64(), bounds);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.meshes[0].source_index, None);
    let remap = context.arena_remap().unwrap();
    assert_eq!(remap.mesh(leader_mesh), Some(Some(MeshId(0))));
    assert_eq!(remap.mesh(absorbed_mesh), Some(Some(MeshId(0))));
    assert_eq!(remap.node(left), None);

    let [output] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one draw")
    };
    assert_eq!(output.face_count(), 2);
    assert_eq!(output.indices.as_deref(), Some(&[0, 1, 2, 3, 5, 4][..]));
    let points = [
        [2.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [8.0, 3.0, 0.0],
        [6.0, 3.0, 0.0],
        [8.0, 6.0, 0.0],
    ];
    assert_eq!(output.positions.as_f32(), Some(points.as_slice()));
    assert_eq!(
        output.bounds,
        Some(Aabb::new([2.0, 0.0, 0.0].into(), [8.0, 6.0, 0.0].into()))
    );
    let normal = output.normals.as_ref().unwrap().values[3];
    let inv_length = 5.0_f32.sqrt().recip();
    assert!((normal[0] + inv_length).abs() < 1e-6);
    assert!((normal[2] - 2.0 * inv_length).abs() < 1e-6);
    assert_eq!(
        output.tangents.as_ref().unwrap().values[3],
        [-1.0, 0.0, 0.0, -1.0]
    );
    assert_eq!(
        output.bitangents.as_ref().unwrap().values[3],
        [0.0, 1.0, 0.0]
    );
    assert_eq!(
        output.texcoords[0].values,
        TexcoordValues::Vec2(vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [0.0, 0.0],
            [0.0, 1.0],
            [1.0, 0.0],
        ]),
    );
    scene.validate().unwrap();
}

#[test]
fn batches_static_roots_at_identity_without_disturbing_other_attachments() {
    for (x, occupied) in [(0.0, false), (0.0, true), (2.0, false), (2.0, true)] {
        let mut scene = Scene::new();
        let material = scene.add_material(Material::default());
        let left = scene.add_root_node(translated(x));
        let right = scene.add_root_node(translated(5.0));
        let physics = scene.add_root_node(translated(9.0));
        let keep = attach(&mut scene, left, vec![triangle(material)]);
        let proxy = attach(&mut scene, physics, vec![triangle(material)]);
        scene[proxy].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
        if occupied {
            let instance = attach(&mut scene, left, vec![triangle(material)]);
            scene[instance].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
        }
        let absorbed = attach(&mut scene, right, vec![triangle(material)]);
        if occupied {
            // Keep the visual placements movable while their owner also carries a collider.
            scene[keep].collision_role = GeometryRoleFlags::VISUAL;
            scene[absorbed].collision_role = GeometryRoleFlags::VISUAL;
        } else if x > 0.0 {
            // Standard BZI top-level nodes carry SOLID_DEFAULT (VISUAL | COLLIDER | STRUCTURAL_MASS).
            scene[keep].collision_role = GeometryRoleFlags::SOLID_DEFAULT;
            scene[absorbed].collision_role = GeometryRoleFlags::SOLID_DEFAULT;
        }
        scene[absorbed].instance_transforms = Some(vec![translated(1.0).transform]);
        let original = scene.clone();
        let bounds = scene.compute_bounds_f64();

        batch(&mut scene);

        let owner = if x == 0.0 && !occupied {
            assert_eq!(scene.roots, [left, right, physics]);
            left
        } else {
            let new_root = NodeId(3);
            assert_eq!(scene.roots, [left, right, physics, new_root]);
            new_root
        };
        assert_eq!(scene.nodes.len(), scene.roots.len());
        assert_eq!(scene[owner].transform, AuthoredTransform::IDENTITY);
        assert_eq!(scene[owner].mesh_instances, [keep]);
        assert_eq!(scene[keep].node, owner);
        assert!(scene[right].mesh_instances.is_empty());
        for id in [left, right, physics] {
            assert_eq!(
                scene[id].local_transform_f64(),
                original[id].local_transform_f64()
            );
        }
        assert_eq!(scene[physics].mesh_instances, [proxy]);
        assert_eq!(scene[scene[proxy].mesh], original[original[proxy].mesh]);
        if occupied {
            let [instance] = scene[left].mesh_instances.as_slice() else {
                panic!("expected the unbatched collider on its original root");
            };
            assert_eq!(scene[*instance].node, left);
            assert_eq!(
                scene[*instance].collision_role,
                GeometryRoleFlags::COLLIDER_ONLY
            );
            assert_eq!(
                scene[scene[*instance].mesh].primitives,
                [triangle(material)]
            );
        }
        let [draw] = scene[scene[keep].mesh].primitives.as_slice() else {
            panic!("expected one batched draw");
        };
        assert_eq!(draw.face_count(), 2);
        assert_eq!(draw.positions.get_f64(0), [f64::from(x), 0.0, 0.0]);
        assert_eq!(draw.positions.get_f64(3), [6.0, 0.0, 0.0]);
        assert_eq!(scene.compute_bounds_f64(), bounds);
        scene.validate().unwrap();
    }
}

fn unit_box(material: MaterialId) -> Primitive {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ]
        .into(),
    );
    draw.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    draw.material = Some(material);
    draw
}

#[test]
fn limits_batches_of_spread_cubes_and_keeps_an_oversized_placement() {
    let mut original = Scene::new();
    let material = original.add_material(Material::default());
    let mut cube = unit_box(material);
    let Positions::F32(points) = &mut cube.positions else {
        unreachable!()
    };
    for point in points {
        *point = point.map(|coordinate| coordinate * 0.25);
    }
    let mesh = original.add_mesh(LogicalMesh::new(vec![cube]));
    let parent = original.add_root_node(Node::new());
    for index in 0..20 {
        let child = original
            .add_child_node(parent, translated(0.5 * index as f32))
            .unwrap();
        original.add_mesh_instance(child, mesh).unwrap();
    }
    let mut oversized = Node::new();
    oversized.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 2.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(1.0, 1.0, 12.0),
    };
    let oversized = original.add_child_node(parent, oversized).unwrap();
    original.add_mesh_instance(oversized, mesh).unwrap();

    let pass = BatchMaterials::default();
    assert_eq!(pass.max_batch_extent, None);
    let mut unlimited = original.clone();
    pass.run(&mut unlimited, &mut PassContext::new()).unwrap();
    assert_eq!(unlimited.mesh_instances.len(), 1);
    assert_eq!(unlimited.meshes[0].primitives[0].face_count(), 21 * 12);

    let mut scene = original.clone();
    let pass = pass.with_max_batch_extent(Some(2.0));
    pass.run(&mut scene, &mut PassContext::new()).unwrap();

    assert_eq!(scene.mesh_instances.len(), 6);
    assert_eq!(scene.meshes.len(), 6);
    assert_eq!(scene[parent].mesh_instances.len(), 5);
    for (index, &id) in scene[parent].mesh_instances.iter().enumerate() {
        let [draw] = scene[scene[id].mesh].primitives.as_slice() else {
            panic!("expected one draw per batch");
        };
        let x = 2.0 * index as f32;
        assert_eq!(draw.face_count(), 4 * 12);
        assert_eq!(
            draw.bounds,
            Some(Aabb::new(
                Vec3::new(x, 0.0, 0.0),
                Vec3::new(x + 1.75, 0.25, 0.25)
            ))
        );
    }
    let [id] = scene[oversized].mesh_instances.as_slice() else {
        panic!("expected one placement on the original owner");
    };
    assert_eq!(scene[scene[*id].mesh], original[mesh]);
    assert_eq!(scene[oversized].transform, original[oversized].transform);
    assert_eq!(scene.compute_bounds_f64(), original.compute_bounds_f64());
    scene.validate().unwrap();

    let mut repeat = original;
    pass.run(&mut repeat, &mut PassContext::new()).unwrap();
    assert_eq!(scene, repeat);
}

#[test]
fn batch_extent_uses_exact_ancestor_and_instance_transforms() {
    let mut original = Scene::new();
    let material = original.add_material(Material::default());
    let mut link = Node::new();
    link.set_transform_f64(AuthoredTransform64::Trs {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.000_000_01, 1.0, 1.0],
    });
    let link = original.add_root_node(link);
    let parent = original.add_child_node(link, translated(5.0)).unwrap();
    for (x, offset) in [(0.0, None), (2.0, Some(translated(1.0).transform))] {
        let child = original.add_child_node(parent, translated(x)).unwrap();
        let id = attach(&mut original, child, vec![unit_box(material)]);
        original[id].instance_transforms = offset.map(|transform| vec![transform]);
    }

    for (limit, expected) in [(4.0, 2), (4.000_001, 1)] {
        let mut scene = original.clone();
        BatchMaterials::default()
            .with_max_batch_extent(Some(limit))
            .run(&mut scene, &mut PassContext::new())
            .unwrap();
        assert_eq!(scene.mesh_instances.len(), expected);
        if expected == 2 {
            assert_eq!(scene, original);
        }
        scene.validate().unwrap();
    }
}

#[test]
fn batch_extent_accounts_for_rounding_when_baking_positions() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let mut draw = triangle(material);
    draw.positions = vec![[1.5_f32, 0.0, 0.0], [3.0, 0.0, 0.0], [1.5, 1.0, 0.0]].into();
    for y in [0.0, 0.5] {
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(16_777_216.0, y, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let root = scene.add_root_node(node);
        attach(&mut scene, root, vec![draw.clone()]);
    }
    let original = scene.clone();
    let (min, max) = original.compute_bounds_f64().unwrap();
    assert_eq!(max[0] - min[0], 1.5);
    batch(&mut scene);
    assert_eq!(scene.mesh_instances.len(), 1);
    let (min, max) = scene.compute_bounds_f64().unwrap();
    assert_eq!(max[0] - min[0], 2.0);

    let mut scene = original.clone();
    BatchMaterials::default()
        .with_max_batch_extent(Some(1.5))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene, original);
}

#[test]
fn batch_extent_covers_all_draws_connected_by_material_merges() {
    let mut scene = Scene::new();
    let red = scene.add_material(Material::default());
    let blue = scene.add_material(Material::default());
    let parent = scene.add_root_node(Node::new());
    for (x, draws) in [
        (0.0, vec![triangle(red)]),
        (8.0, vec![triangle(red), triangle(blue)]),
        (16.0, vec![triangle(blue)]),
    ] {
        let child = scene.add_child_node(parent, translated(x)).unwrap();
        attach(&mut scene, child, draws);
    }

    BatchMaterials::default()
        .with_max_batch_extent(Some(9.0))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();

    assert_eq!(scene.mesh_instances.len(), 2);
    let [id] = scene[parent].mesh_instances.as_slice() else {
        panic!("expected only the first two placements to batch");
    };
    let draws = &scene[scene[*id].mesh].primitives;
    assert_eq!(
        draws.iter().map(Primitive::face_count).collect::<Vec<_>>(),
        [2, 1]
    );
    scene.validate().unwrap();
}

#[test]
fn batch_extent_splits_packed_decals_in_owner_attachment_order() {
    let mut scene = Scene::new();
    let mut material = Material::default();
    material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    material
        .metadata
        .insert("baozi:decal_atlas".into(), MetadataValue::Bool(true));
    let material = scene.add_material(material);
    let owner = scene.add_root_node(Node::new());
    let [a, b, c, d, e] = [2.0, 10.0, 0.0, 12.0, 14.0].map(|x| {
        let mut draw = triangle(material);
        let Positions::F32(points) = &mut draw.positions else {
            unreachable!();
        };
        for point in points {
            point[0] += x;
        }
        let id = attach(&mut scene, owner, vec![draw]);
        scene[id].collision_role = GeometryRoleFlags::DECAL_OVERLAY;
        id
    });
    scene[owner].mesh_instances = vec![c, b, a, e, d];

    BatchMaterials::default()
        .with_max_batch_extent(Some(3.0))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();

    assert_eq!(scene[owner].mesh_instances.len(), 4);
    let expected: [&[f64]; 4] = [&[0.0], &[10.0], &[2.0], &[14.0, 12.0]];
    for (&id, xs) in scene[owner].mesh_instances.iter().zip(expected) {
        let [draw] = scene[scene[id].mesh].primitives.as_slice() else {
            panic!("expected one draw per ordered batch");
        };
        let actual: Vec<_> = (0..draw.face_count())
            .map(|face| draw.positions.get_f64(draw.vertex_index(face * 3))[0])
            .collect();
        assert_eq!(actual.as_slice(), xs);
    }
    scene.validate().unwrap();
}

#[test]
fn rejects_invalid_batch_extents() {
    for value in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = BatchMaterials::default()
            .with_max_batch_extent(Some(value))
            .run(&mut Scene::new(), &mut PassContext::new())
            .unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains("extent"))
        );
    }
}

#[test]
fn colors_face_edge_and_corner_touching_boxes_into_vertex_disjoint_batches() {
    for (step, expected_batches) in [
        (Vec3::new(1.0, 0.0, 0.0), 2),
        (Vec3::new(1.0, 1.0, 0.0), 2),
        (Vec3::new(1.0, 1.0, 1.0), 2),
        (Vec3::new(2.0, 0.0, 0.0), 1),
    ] {
        let mut scene = Scene::new();
        let material = scene.add_material(Material::default());
        let cube = unit_box(material);
        let parent = scene.add_root_node(Node::new());
        for index in 0..4 {
            let mut node = Node::new();
            node.transform = AuthoredTransform::Trs {
                translation: step * index as f32,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            };
            let child = scene.add_child_node(parent, node).unwrap();
            attach(&mut scene, child, vec![cube.clone()]);
        }

        batch(&mut scene);

        assert_eq!(
            scene.mesh_instances.len(),
            expected_batches,
            "step {step:?}"
        );
        assert_eq!(scene.meshes.len(), expected_batches);
        for mesh in &scene.meshes {
            let [draw] = mesh.primitives.as_slice() else {
                panic!("expected one draw per batch");
            };
            // Keep each closed box intact, with no shared positions for the topology weld.
            let boxes = 4 / expected_batches;
            assert_eq!(draw.face_count(), boxes * cube.face_count());
            let vertices = draw.positions.as_f32().unwrap();
            assert_eq!(vertices.len(), boxes * 8);
            let unique: std::collections::HashSet<_> = vertices
                .iter()
                .map(|point| point.map(|v| if v == 0.0 { 0 } else { v.to_bits() }))
                .collect();
            assert_eq!(unique.len(), vertices.len());
            for (index, corners) in draw
                .indices
                .as_ref()
                .unwrap()
                .as_chunks::<36>()
                .0
                .iter()
                .enumerate()
            {
                assert!(
                    corners.iter().copied().eq(cube
                        .indices
                        .as_ref()
                        .unwrap()
                        .iter()
                        .map(|corner| corner + 8 * index as u32))
                );
            }
        }
        scene.validate().unwrap();
    }
}

#[test]
fn gltf_mesh_optimization_keeps_touching_collider_hulls_separate() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let material = scene.add_material(Material::default());
    let node = scene.add_root_node(Node::new());
    for offset in [0.0, 1.0] {
        let mut hull = unit_box(material);
        let Positions::F32(points) = &mut hull.positions else {
            unreachable!();
        };
        for point in points {
            point[0] += offset;
        }
        let instance = attach(&mut scene, node, vec![hull]);
        scene[instance].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
    }

    Pipeline::from_flags(
        Flags::GENERATE_NORMALS | Flags::UNIFY_AND_JOIN_VERTICES | Flags::OPTIMIZE_MESHES,
    )
    .with_target_space(SceneSpace::GLTF)
    .run(&mut scene)
    .unwrap();

    assert_eq!(scene[node].mesh_instances.len(), 2);
    for &id in &scene[node].mesh_instances {
        assert_eq!(scene[id].collision_role, GeometryRoleFlags::COLLIDER_ONLY);
        assert_eq!(scene[scene[id].mesh].primitives[0].face_count(), 12);
    }
}

#[test]
fn checks_all_materials_when_a_draw_would_connect_two_placement_components() {
    let mut scene = Scene::new();
    let [red, blue, green, yellow] =
        std::array::from_fn(|_| scene.add_material(Material::default()));
    let parent = scene.add_root_node(Node::new());
    let offset_draw = |material, x| {
        let mut draw = triangle(material);
        let Positions::F32(points) = &mut draw.positions else {
            unreachable!();
        };
        for point in points {
            point[0] += x;
        }
        draw
    };
    let mut coincident = offset_draw(yellow, 2.0);
    coincident.positions = coincident
        .positions
        .to_f64_vec()
        .into_iter()
        .map(|[x, y, _]| [x, y, -0.0])
        .collect::<Vec<_>>()
        .into();
    for draws in [
        vec![offset_draw(red, 0.0), offset_draw(green, 2.0)],
        vec![offset_draw(blue, 4.0), coincident],
        vec![offset_draw(red, 6.0), offset_draw(blue, 8.0)],
    ] {
        let node = scene.add_child_node(parent, Node::new()).unwrap();
        attach(&mut scene, node, draws);
    }

    batch(&mut scene);

    assert_eq!(scene.meshes.len(), 2);
    let draw_counts: Vec<_> = scene
        .meshes
        .iter()
        .map(|mesh| mesh.primitives.len())
        .collect();
    assert_eq!(draw_counts, [2, 3]);
    scene.validate().unwrap();
}

#[test]
fn retains_placements_when_baking_would_collapse_a_triangle() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let offset = 16_777_216.0;
    let parent = scene.add_root_node(translated(-offset));
    for x in [0.0, offset] {
        let child = scene.add_child_node(parent, translated(x)).unwrap();
        attach(&mut scene, child, vec![triangle(material)]);
    }
    let original = scene.clone();

    batch(&mut scene);

    assert_eq!(scene, original);
    assert_eq!(scene.compute_bounds_f64().unwrap().1[0], 1.0);
}

#[test]
fn keeps_root_shells_separate_when_translation_would_round_away_their_gap() {
    let mut scene = Scene::new();
    let first_material = scene.add_material(Material::default());
    let second_material = scene.add_material(Material::default());
    let boxes =
        [(first_material, -4.0, 0.0), (second_material, 0.25, 4.0)].map(|(material, min, max)| {
            let mut draw = unit_box(material);
            let Positions::F32(points) = &mut draw.positions else {
                unreachable!()
            };
            for point in points {
                point[0] = if point[0] == 0.0 { min } else { max };
            }
            draw
        });
    let translated = scene.add_root_node(translated(16_777_216.0));
    attach(&mut scene, translated, boxes.into());
    let distant = scene.add_root_node(Node::new());
    attach(&mut scene, distant, vec![unit_box(first_material)]);
    let original = scene.clone();

    batch(&mut scene);

    assert_eq!(scene, original);
}

#[test]
fn collects_nonadjacent_materials_without_mixing_roles_or_unrelated_meshes() {
    let mut scene = Scene::new();
    let red = scene.add_material(Material::default());
    let blue = scene.add_material(Material::default());
    let green = scene.add_material(Material::default());
    let isolated = scene.add_material(Material::default());
    let parent = scene.add_root_node(Node::new());
    let a = scene.add_child_node(parent, translated(0.0)).unwrap();
    let b = scene.add_child_node(parent, translated(2.0)).unwrap();
    let c = scene.add_child_node(parent, translated(4.0)).unwrap();
    let d = scene.add_child_node(parent, translated(6.0)).unwrap();
    attach(&mut scene, a, vec![triangle(red), triangle(blue)]);
    let overlay = attach(&mut scene, b, vec![triangle(red)]);
    scene[overlay].collision_role = GeometryRoleFlags::DECAL_OVERLAY;
    attach(&mut scene, c, vec![triangle(isolated)]);
    attach(&mut scene, d, vec![triangle(green), triangle(red)]);

    batch(&mut scene);

    assert_eq!(scene.mesh_instances.len(), 3);
    assert_eq!(
        scene[overlay].collision_role,
        GeometryRoleFlags::DECAL_OVERLAY
    );
    assert_eq!(scene[overlay].node, b);
    let isolated_mesh = scene[scene[c].mesh_instances[0]].mesh;
    assert_eq!(scene[isolated_mesh].primitives, [triangle(isolated)]);
    let joined = scene[scene[parent].mesh_instances[0]].mesh;
    let draws = &scene[joined].primitives;
    assert_eq!(
        draws
            .iter()
            .map(|p| (p.material.unwrap(), p.face_count()))
            .collect::<Vec<_>>(),
        [(red, 2), (blue, 1), (green, 1)]
    );
    assert_eq!(draws[2].positions.get_f64(0), [6.0, 0.0, 0.0]);
}

#[test]
fn keeps_physics_frames_distinct_from_animated_and_visibility_scopes() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let parent = scene.add_root_node(Node::new());
    let body = scene.add_child_node(parent, translated(1.0)).unwrap();
    scene[body].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let joint = scene.add_child_node(body, translated(2.0)).unwrap();
    scene[joint].joint = Some(KinematicJoint::new(
        "hinge",
        KinematicJointKind::Revolute,
        [0.0, 0.0, 1.0],
    ));
    let site = scene.add_child_node(parent, translated(3.0)).unwrap();
    scene[site].name = Some("tool center".into());
    scene[site].is_site = true;
    let below_site = scene.add_child_node(site, translated(0.25)).unwrap();
    let pivot = scene.add_child_node(parent, translated(4.0)).unwrap();
    scene[pivot].transform_pivot = true;
    let animated = scene.add_child_node(parent, translated(5.0)).unwrap();
    let first = scene.add_child_node(animated, translated(6.0)).unwrap();
    let second = scene.add_child_node(animated, translated(7.0)).unwrap();
    animate_translation(&mut scene, animated);
    let visibility = scene.add_child_node(parent, translated(8.0)).unwrap();
    animate_visibility(&mut scene, visibility);
    let filtered = scene.add_child_node(parent, translated(9.0)).unwrap();
    scene.collision_filter_pairs.push([body, filtered]);
    let ordinary = scene.add_child_node(parent, translated(10.0)).unwrap();
    let other_parent = scene.add_root_node(Node::new());
    let other = scene
        .add_child_node(other_parent, translated(11.0))
        .unwrap();
    for node in [
        body, joint, below_site, pivot, animated, first, second, visibility, filtered, ordinary,
        other,
    ] {
        attach(&mut scene, node, vec![triangle(material)]);
    }
    let original = scene.clone();

    batch(&mut scene);

    assert_eq!(scene, original);
}

fn weighted(material: MaterialId, x: f32, joint: u32) -> Primitive {
    let mut draw = triangle(material);
    if let Positions::F32(rows) = &mut draw.positions {
        for row in rows {
            row[0] += x;
        }
    }
    draw.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![joint; 3],
        vec![1.0; 3],
    ));
    draw
}

#[test]
fn batch_extent_bounds_skinned_placements_on_the_retained_owner() {
    let mut original = Scene::new();
    let material = original.add_material(Material::default());
    let joint = original.add_root_node(Node::new());
    let skin = original.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    for (node_x, mesh_x) in [(0.0, 0.0), (10.0, -8.0)] {
        let node = original.add_root_node(translated(node_x));
        let id = attach(&mut original, node, vec![weighted(material, mesh_x, 0)]);
        original[id].skin = Some(skin);
    }
    assert_eq!(
        original.compute_bounds_f64(),
        Some(([0.0; 3], [3.0, 1.0, 0.0]))
    );

    let mut scene = original.clone();
    BatchMaterials::default()
        .with_max_batch_extent(Some(3.0))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene, original);

    BatchMaterials::default()
        .with_max_batch_extent(Some(9.0))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(
        scene.compute_bounds_f64(),
        Some(([-8.0, 0.0, 0.0], [1.0, 1.0, 0.0]))
    );
    scene.validate().unwrap();
}

#[test]
fn coalesces_only_the_same_skin_in_bind_space_and_rebases_morph_references() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let joint = scene.add_root_node(translated(3.0));
    let end = scene.add_child_node(joint, translated(20.0)).unwrap();
    animate_translation(&mut scene, end);
    let palette = Skin::new(vec![joint, end], vec![Mat4::IDENTITY; 2]);
    let skin = scene.add_skin(palette.clone());
    let other_skin = scene.add_skin(palette);
    let a = scene.add_root_node(translated(10.0));
    let b = scene.add_root_node(translated(50.0));
    let c = scene.add_root_node(translated(90.0));
    let d = scene.add_root_node(translated(100.0));
    let e = scene.add_root_node(translated(120.0));
    let first = attach(&mut scene, a, vec![weighted(material, 0.0, 0)]);
    let second = attach(&mut scene, b, vec![weighted(material, 5.0, 1)]);
    let distinct = attach(&mut scene, c, vec![weighted(material, 8.0, 1)]);
    let mut unweighted = weighted(material, 10.0, 0);
    unweighted.influences.as_mut().unwrap().weights[0] = 0.0;
    let unweighted = attach(&mut scene, d, vec![unweighted]);
    for (instance, skin) in [
        (first, skin),
        (second, skin),
        (distinct, other_skin),
        (unweighted, skin),
    ] {
        scene[instance].skin = Some(skin);
    }
    let mut morph = triangle(material);
    morph.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[1.0, 0.0, 0.0]; 3]))),
    );
    let morph_instance = attach(&mut scene, e, vec![morph]);
    let morph_mesh = scene[morph_instance].mesh;
    scene[morph_mesh]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene[morph_mesh].default_morph_weights.push(0.0);
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance: morph_instance,
                target_index: 0,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )],
    ));
    let skins = scene.skins.clone();
    let end_node = scene[end].clone();
    let mut worlds = Vec::new();
    scene[skin]
        .compute_palette(&scene.compute_world_transforms(), None, &mut worlds)
        .unwrap();

    batch(&mut scene);

    assert_eq!(scene.skins, skins);
    assert_eq!(scene[end], end_node);
    assert_eq!(
        scene[AnimationClipId(0)].channels[0].target,
        AnimationTarget::NodeTranslation(end)
    );
    assert_eq!(scene.mesh_instances.len(), 4);
    assert_eq!(scene[MeshInstanceId(1)].skin, Some(other_skin));
    assert_eq!(scene[MeshInstanceId(2)].node, d);
    assert_eq!(
        scene[clip].channels[0].target,
        AnimationTarget::SparseMorphWeight {
            instance: MeshInstanceId(3),
            target_index: 0
        }
    );
    assert_eq!(scene[e].mesh_instances, [MeshInstanceId(3)]);
    let draw = &scene[scene[first].mesh].primitives[0];
    assert_eq!(draw.face_count(), 2);
    assert_eq!(draw.positions.get_f64(3), [5.0, 0.0, 0.0]);
    let rows = draw.influences.as_ref().unwrap();
    assert_eq!(rows.offsets, [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(rows.joints, [0, 0, 0, 1, 1, 1]);
    assert_eq!(rows.weights, [1.0; 6]);
    assert_eq!(
        draw.bounds,
        Some(Aabb::new(Vec3::ZERO, Vec3::new(6.0, 1.0, 0.0)))
    );
    assert_eq!(
        worlds[rows.joints[3] as usize].transform_point3_f64(draw.positions.get_f64(3)),
        [28.0, 0.0, 0.0]
    );
}

#[test]
fn batches_shared_mesh_occurrences_without_rewriting_other_owners() {
    let mut scene = Scene::new();
    let material = scene.add_material(Material::default());
    let parent = scene.add_root_node(Node::new());
    let left = scene.add_child_node(parent, translated(2.0)).unwrap();
    let right = scene.add_child_node(parent, translated(5.0)).unwrap();
    let standalone = scene.add_root_node(translated(12.0));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle(material)]));
    for node in [left, right, standalone] {
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    let bounds = scene.compute_bounds_f64();
    let source = scene[mesh].clone();
    let mut context = PassContext::new().with_arena_remap(&scene);
    BatchMaterials::default()
        .run(&mut scene, &mut context)
        .unwrap();
    scene.validate().unwrap();

    assert_eq!(scene.compute_bounds_f64(), bounds);
    assert_eq!(scene.meshes.len(), 2);
    let [placement] = scene[parent].mesh_instances.as_slice() else {
        panic!("expected one batched placement");
    };
    assert_eq!(scene[scene[*placement].mesh].primitives[0].face_count(), 2);
    let original = scene[scene[standalone].mesh_instances[0]].mesh;
    assert_eq!(scene[original], source);
    assert_eq!(
        context.arena_remap().unwrap().mesh(mesh),
        Some(Some(original))
    );
}

#[test]
fn order_sensitive_draws_keep_their_position_between_opaque_batches() {
    let mut scene = Scene::new();
    let a = scene.add_material(Material::default());
    let b = scene.add_material(Material::default());
    let mut blended = Material::default();
    blended.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let blend = scene.add_material(blended);
    let mesh = scene.add_mesh(LogicalMesh::new(
        [a, b, a, blend, a, b, a].map(triangle).into(),
    ));

    batch(&mut scene);

    assert_eq!(
        scene[mesh]
            .primitives
            .iter()
            .map(|p| (p.material.unwrap(), p.face_count()))
            .collect::<Vec<_>>(),
        [(a, 2), (b, 1), (blend, 1), (a, 2), (b, 1)]
    );
}

#[test]
fn gltf_target_enables_batching_through_the_existing_optimization_flag() {
    let mut original = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let material = original.add_material(Material::default());
    let parent = original.add_root_node(Node::new());
    for x in [1.0, 3.0] {
        let child = original.add_child_node(parent, translated(x)).unwrap();
        attach(&mut original, child, vec![triangle(material)]);
    }
    let optimization = Flags::OPTIMIZE_GRAPH | Flags::OPTIMIZE_MESHES;
    for (pipeline, expected) in [
        (
            Pipeline::from_flags(optimization).with_target_space(SceneSpace::GLTF),
            1,
        ),
        (Pipeline::from_flags(optimization), 2),
        (
            Pipeline::from_flags(Flags::OPTIMIZE_GRAPH).with_target_space(SceneSpace::GLTF),
            2,
        ),
        (Pipeline::new().with(OptimizeMeshes::default()), 2),
    ] {
        let mut scene = original.clone();
        let passes = std::sync::Mutex::new(Vec::new());
        let progress =
            |event: PostProcessProgress<'_>| passes.lock().unwrap().push(event.pass.to_owned());
        pipeline
            .run_with(&mut scene, &mut PassContext::new().with_progress(&progress))
            .unwrap();
        assert_eq!(scene.mesh_instances.len(), expected);
        assert_eq!(scene.compute_bounds_f64(), original.compute_bounds_f64());
        let passes = passes.into_inner().unwrap();
        let batch = passes.iter().position(|pass| pass == "batch_materials");
        if expected == 1 {
            let graph = passes
                .iter()
                .position(|pass| pass == "optimize_graph")
                .unwrap();
            assert_eq!(batch, Some(graph - 1));
            assert_eq!(passes[graph + 1], "optimize_meshes");
        } else {
            assert_eq!(batch, None);
        }
    }
}
