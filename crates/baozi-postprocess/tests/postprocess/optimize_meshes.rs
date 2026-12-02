use baozi_core::*;
use baozi_postprocess::{OptimizeMeshes, Pipeline, PostProcessErrorKind};

use super::{animate_transmission, animate_visibility};

fn triangle(x: f32) -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]].into(),
    )
}

fn mesh(primitives: Vec<Primitive>) -> LogicalMesh {
    LogicalMesh::new(primitives)
}

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    Scene {
        meshes: vec![mesh(primitives)],
        ..Default::default()
    }
}

fn root(scene: &mut Scene) -> NodeId {
    let id = NodeId(scene.nodes.len() as u32);
    scene.nodes.push(Node::default());
    scene.roots.push(id);
    id
}

fn attach(scene: &mut Scene, node: NodeId, mesh: MeshId) -> MeshInstanceId {
    let id = MeshInstanceId(scene.mesh_instances.len() as u32);
    scene[node].mesh_instances.push(id);
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(mesh, node);
        instance.skin = None;
        instance.morph_weights = None;
        instance.instance_transforms = None;
        instance.metadata = MetadataMap::new();
        instance
    });
    id
}

fn optimize(scene: &mut Scene, max_vertices: Option<usize>) {
    Pipeline::new()
        .with(OptimizeMeshes::default().with_max_vertices(max_vertices))
        .run(scene)
        .unwrap();
    scene.validate().unwrap();
}

#[test]
fn merges_adjacent_draws_up_to_the_vertex_cap_without_indexing_them() {
    let original = scene_with(vec![triangle(0.), triangle(2.), triangle(4.)]);
    for (cap, expected) in [
        (None, &[9][..]),
        (Some(9), &[9][..]),
        (Some(6), &[6, 3][..]),
        (Some(5), &[3, 3, 3][..]),
        (Some(1), &[3, 3, 3][..]),
    ] {
        let mut scene = original.clone();
        optimize(&mut scene, cap);
        let draws = &scene.meshes[0].primitives;
        assert_eq!(
            draws.iter().map(|p| p.positions.len()).collect::<Vec<_>>(),
            expected
        );
        assert!(draws.iter().all(|p| p.indices.is_none()));
        let positions = |scene: &Scene| {
            scene.meshes[0]
                .primitives
                .iter()
                .flat_map(|p| p.positions.as_f32().unwrap().iter().copied())
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&scene), positions(&original));
    }
}

#[test]
fn retains_f64_positions_and_remaps_mixed_draw_streams_in_corner_order() {
    let x = 1.0 + f64::EPSILON;
    let left = [[x, 0., 0.], [2., 0., 0.], [x, 1., 0.]];
    let middle = [[3., 0., 0.], [4., 0., 0.], [3., 1., 0.], [9., 0., 0.]];
    let right = [[5., 0., 0.], [6., 0., 0.], [5., 1., 0.]];
    let mut scene = scene_with(vec![
        Primitive::new(TopologyKind::Triangles, left.to_vec().into()),
        {
            let mut primitive = Primitive::new(TopologyKind::Triangles, middle.to_vec().into());
            primitive.indices = Some(vec![2, 0, 1]);
            primitive
        },
        Primitive::new(TopologyKind::Triangles, right.to_vec().into()),
        triangle(7.0),
    ]);
    optimize(&mut scene, Some(10));
    let [joined, narrow] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected the f64 draws to merge without the f32 draw");
    };
    assert_eq!(
        joined.positions.as_f64().unwrap(),
        [left.as_slice(), &middle, &right].concat()
    );
    assert_eq!(
        joined.indices.as_deref(),
        Some(&[0, 1, 2, 5, 3, 4, 7, 8, 9][..])
    );
    assert_eq!(*narrow, triangle(7.0));
}

fn typed_triangle(x: f32, group: u32) -> Primitive {
    let f64_x = f64::from(x) + f64::EPSILON;
    {
        let mut primitive = triangle(x);
        primitive.indices = Some(vec![2, 1, 0]);
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0., 0., 1.]; 3],
        });
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[1., 0., 0., 1.]; 3],
            basis: TangentBasis::MikkTSpace(0),
        });
        primitive.bitangents = Some(TypedAttribute {
            domain: AttributeDomain::Corner,
            values: vec![[0., 1., x]; 3],
        });
        primitive.texcoords = vec![
            TexcoordChannel {
                name: Some("uv".into()),
                domain: AttributeDomain::Corner,
                values: TexcoordValues::Vec2(vec![[x, 0.], [x, 1.], [x, 2.]]),
            },
            TexcoordChannel {
                name: None,
                domain: AttributeDomain::Vertex,
                values: TexcoordValues::Vec3(vec![[x, 0., 0.]; 3]),
            },
        ];
        primitive.colors = vec![ColorChannel {
            name: Some("paint".into()),
            domain: AttributeDomain::Face,
            color_space: ColorInterpretation::LinearColor,
            values: vec![[x, 0., 0., 1.]],
        }];
        primitive.custom_attributes = vec![
            CustomAttribute {
                name: "face-pair".into(),
                domain: AttributeDomain::Face,
                data: CustomAttributeData::F64(vec![f64_x, -f64_x]),
                lanes: 2,
            },
            CustomAttribute {
                name: "vertex-var".into(),
                domain: AttributeDomain::Vertex,
                data: CustomAttributeData::I32(vec![-1, 0, -2]),
                lanes: 1,
            },
            CustomAttribute {
                name: "corner-var".into(),
                domain: AttributeDomain::Corner,
                data: CustomAttributeData::U32(vec![1, 2, 3]),
                lanes: 1,
            },
            CustomAttribute {
                name: "face-tag".into(),
                domain: AttributeDomain::Face,
                data: CustomAttributeData::F32(vec![x]),
                lanes: 1,
            },
        ];
        primitive.smoothing_groups = Some(vec![group]);
        primitive.bounds =
            Aabb::try_from_f64_extrema([f64::from(x), 0., 0.], [f64::from(x + 1.), 1., 0.]);
        primitive
    }
}

#[test]
fn keeps_typed_domains_skin_rows_bounds_and_mixed_absolute_morphs() {
    let mut left = typed_triangle(1., 7);
    let mut right = typed_triangle(2., 8);
    left.influences = Some(InfluenceRows {
        offsets: vec![0, 1, 1, 3],
        joints: vec![1, 0, 1],
        weights: vec![1., 0.75, 0.25],
    });
    right.influences = Some(InfluenceRows {
        offsets: vec![0, 0, 1, 2],
        joints: vec![1, 0],
        weights: vec![1., 0.5],
    });
    let sparse = |indices, values| MorphDelta::Sparse { indices, values };
    left.morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[1., 2., 3.]; 3])))
            .with_normals(Some(sparse(vec![0], vec![[1., 0., 0.]])))
            .with_tangents(Some(sparse(vec![1], vec![[0., 0., 1.]]))),
    ];
    right.morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(sparse(vec![1], vec![[0.; 3]])))
            .with_normals(Some(MorphDelta::Dense(vec![[0., 0., 1.]; 3])))
            .with_tangents(Some(sparse(vec![2], vec![[1., 0., 0.]]))),
    ];
    let mut scene = scene_with(vec![left.clone(), right.clone()]);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default().with_mode(MorphMode::Absolute));
    scene.meshes[0].default_morph_weights = vec![0.25];
    let node = root(&mut scene);
    let other_joint = root(&mut scene);
    let instance = attach(&mut scene, node, MeshId(0));
    scene[instance].skin = Some(SkinId(0));
    scene
        .skins
        .push(Skin::new(vec![node, other_joint], vec![Mat4::IDENTITY; 2]));

    optimize(&mut scene, None);
    let [draw] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one skinned and morphed draw");
    };
    assert_eq!(draw.indices.as_deref(), Some(&[2, 1, 0, 5, 4, 3][..]));
    assert_eq!(draw.smoothing_groups.as_deref(), Some(&[7, 8][..]));
    assert_eq!(
        draw.bounds,
        Aabb::try_from_f64_extrema([1., 0., 0.], [3., 1., 0.])
    );
    assert_eq!(draw.normals.as_ref().unwrap().values, [[0., 0., 1.]; 6]);
    assert_eq!(
        draw.tangents.as_ref().unwrap().basis,
        TangentBasis::MikkTSpace(0)
    );
    assert_eq!(
        draw.bitangents.as_ref().unwrap().values,
        [[0., 1., 1.]; 3]
            .into_iter()
            .chain([[0., 1., 2.]; 3])
            .collect::<Vec<_>>()
    );
    assert_eq!(draw.texcoords[0].domain, AttributeDomain::Corner);
    assert_eq!(
        draw.texcoords[0].values,
        TexcoordValues::Vec2(vec![
            [1., 0.],
            [1., 1.],
            [1., 2.],
            [2., 0.],
            [2., 1.],
            [2., 2.]
        ])
    );
    assert_eq!(draw.texcoords[1].domain, AttributeDomain::Vertex);
    assert_eq!(
        draw.texcoords[1].values,
        TexcoordValues::Vec3(
            vec![[1., 0., 0.]; 3]
                .into_iter()
                .chain([[2., 0., 0.]; 3])
                .collect()
        )
    );
    assert_eq!(draw.colors[0].values, [[1., 0., 0., 1.], [2., 0., 0., 1.]]);
    let [face_pair, vertex_var, corner_var, face_tag] = draw.custom_attributes.as_slice() else {
        panic!("expected four custom channels");
    };
    let precise = 1.0 + f64::EPSILON;
    assert_eq!(face_pair.lanes, 2);
    assert_eq!(
        face_pair.data,
        CustomAttributeData::F64(vec![precise, -precise, 2., -2.])
    );
    assert_eq!(
        vertex_var.data,
        CustomAttributeData::I32(vec![-1, 0, -2, -1, 0, -2])
    );
    assert_eq!(
        corner_var.data,
        CustomAttributeData::U32(vec![1, 2, 3, 1, 2, 3])
    );
    assert_eq!(face_tag.data, CustomAttributeData::F32(vec![1., 2.]));
    assert_eq!(
        draw.influences.as_ref().unwrap(),
        &InfluenceRows {
            offsets: vec![0, 1, 1, 3, 3, 4, 5],
            joints: vec![1, 0, 1, 1, 0],
            weights: vec![1., 0.75, 0.25, 1., 0.5],
        }
    );
    let target = &draw.morph_deltas[0];
    assert_eq!(
        target.positions,
        Some(sparse(
            vec![0, 1, 2, 4],
            vec![[1., 2., 3.], [1., 2., 3.], [1., 2., 3.], [0.; 3]]
        ))
    );
    assert_eq!(
        target.normals,
        Some(sparse(
            vec![0, 3, 4, 5],
            vec![[1., 0., 0.], [0., 0., 1.], [0., 0., 1.], [0., 0., 1.]]
        ))
    );
    assert_eq!(
        target.tangents,
        Some(sparse(vec![1, 5], vec![[0., 0., 1.], [1., 0., 0.]]))
    );
    assert_eq!(scene[instance].skin, Some(SkinId(0)));
    assert_eq!(scene.meshes[0].default_morph_weights, [0.25]);
}

#[test]
fn rejects_incompatible_signatures_and_distinct_metadata() {
    let mut left = typed_triangle(0., 1);
    left.metadata.insert(
        "source".into(),
        MetadataValue::Array(vec![MetadataValue::Float(0.0)]),
    );
    let changes: [fn(&mut Primitive); 12] = [
        |p| p.normals.as_mut().unwrap().domain = AttributeDomain::Corner,
        |p| p.tangents.as_mut().unwrap().basis = TangentBasis::SignInW,
        |p| p.bitangents = None,
        |p| p.texcoords[0].name = None,
        |p| p.texcoords[0].values = TexcoordValues::Vec3(vec![[0.; 3]; 3]),
        |p| p.texcoords.swap(0, 1),
        |p| p.colors[0].color_space = ColorInterpretation::SrgbColor,
        |p| p.custom_attributes[0].data = CustomAttributeData::F32(vec![0.; 2]),
        |p| {
            p.custom_attributes[0].lanes = 1;
            p.custom_attributes[0].data = CustomAttributeData::F64(vec![0.]);
        },
        |p| {
            p.influences = Some(InfluenceRows {
                offsets: vec![0; 4],
                joints: Vec::new(),
                weights: Vec::new(),
            });
        },
        |p| p.smoothing_groups = None,
        |p| {
            p.metadata.insert(
                "source".into(),
                MetadataValue::Array(vec![MetadataValue::Float(-0.0)]),
            );
        },
    ];
    for change in changes {
        let mut right = left.clone();
        change(&mut right);
        let mut scene = scene_with(vec![left.clone(), right]);
        optimize(&mut scene, None);
        assert_eq!(scene.meshes[0].primitives.len(), 2);
    }
}

#[test]
fn keeps_draw_boundaries_when_morph_semantics_differ() {
    let mut left = triangle(0.);
    left.morph_deltas = vec![
        MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![[1., 0., 0.]; 3]))),
    ];
    let mut right = triangle(2.);
    right.morph_deltas = vec![MorphTargetDeltas::default()];
    let mut scene = scene_with(vec![left, right]);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights = vec![0.5];
    let original = scene.clone();

    optimize(&mut scene, None);
    assert_eq!(scene, original);
}

#[test]
fn material_changes_and_sortable_draws_keep_their_original_boundaries() {
    let mut scene = scene_with(vec![
        triangle(0.),
        triangle(2.),
        triangle(4.),
        triangle(6.),
        triangle(8.),
        triangle(10.),
        triangle(12.),
        triangle(14.),
    ]);
    scene.materials = vec![Material::default(), {
        let mut material = Material::default();
        material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
        material
    }];
    scene.material_variants.push(MaterialVariant::default());
    let draws = &mut scene.meshes[0].primitives;
    draws[1].material = Some(MaterialId(0));
    draws[3].material = Some(MaterialId(1));
    draws[4].material = Some(MaterialId(1));
    draws[5].material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
    draws[6].material_variants = draws[5].material_variants.clone();
    let before = draws.clone();

    optimize(&mut scene, None);
    assert_eq!(scene.meshes[0].primitives, before);
}

#[test]
fn mesh_placement_merging_keeps_interleaved_and_reversed_draw_order() {
    let mut scene = Scene {
        meshes: (0..3).map(|_| mesh(vec![triangle(0.0)])).collect(),
        ..Default::default()
    };
    let a = root(&mut scene);
    let b = root(&mut scene);
    attach(&mut scene, a, MeshId(0));
    attach(&mut scene, b, MeshId(1));
    attach(&mut scene, a, MeshId(2));
    let original = scene.clone();
    optimize(&mut scene, None);
    assert_eq!(scene, original);

    scene[a].mesh_instances.reverse();
    let original = scene.clone();
    optimize(&mut scene, None);
    assert_eq!(scene, original);
}

#[test]
fn combines_static_placements_and_remaps_surviving_instances_and_animation_targets() {
    let points = |x| Primitive::new(TopologyKind::Points, vec![[x, 0.0, 0.0]].into());
    let mut morph = triangle(10.0);
    morph.morph_deltas = vec![MorphTargetDeltas::default()];
    let label = MetadataMap::from([("source".into(), MetadataValue::String("assembly".into()))]);
    let mut scene = Scene {
        meshes: vec![
            mesh(vec![points(-1.0), triangle(0.0)]),
            mesh(vec![triangle(2.0)]),
            mesh(vec![triangle(4.0), points(6.0)]),
            mesh(vec![triangle(8.0)]),
            {
                let mut mesh = mesh(vec![morph]);
                mesh.morph_targets = vec![MorphTargetInfo::default()];
                mesh.default_morph_weights = vec![0.0];
                mesh
            },
        ],
        ..Default::default()
    };
    let static_node = root(&mut scene);
    let morph_node = root(&mut scene);
    let offset = AuthoredTransform::Trs {
        translation: [2.0, 4.0, 6.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    for mesh_id in [MeshId(0), MeshId(1), MeshId(2)] {
        scene[mesh_id].name = Some("assembly".into());
        scene[mesh_id].metadata = label.clone();
        let instance = attach(&mut scene, static_node, mesh_id);
        scene[instance].metadata = label.clone();
        scene[instance].instance_transforms = Some(vec![offset]);
    }
    let animated = attach(&mut scene, morph_node, MeshId(4));
    let channel = |target, values| {
        let mut channel =
            AnimationChannel::new(target, AnimationInterpolation::Step, vec![0.], values);
        channel.extrapolation = AnimationExtrapolation::Clamp;
        channel
    };
    scene.animations = vec![
        {
            let mut clip = AnimationClip::default();
            clip.channels = vec![channel(
                AnimationTarget::MeshInstanceMorphWeights(animated),
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.5],
                },
            )];
            clip
        },
        {
            let mut clip = AnimationClip::default();
            clip.channels = vec![channel(
                AnimationTarget::SparseMorphWeight {
                    instance: animated,
                    target_index: 0,
                },
                AnimationValues::Scalar(vec![0.5]),
            )];
            clip
        },
    ];
    let bounds = scene.compute_bounds();

    let mut capped = scene.clone();
    optimize(&mut capped, Some(8));
    assert_eq!(capped[static_node].mesh_instances.len(), 2);
    assert_eq!(capped.meshes[0].primitives[1].positions.len(), 6);

    optimize(&mut scene, None);
    assert_eq!(scene.compute_bounds(), bounds);
    assert_eq!(scene.meshes.len(), 3);
    assert_eq!(scene.mesh_instances.len(), 2);
    assert_eq!(scene[static_node].mesh_instances, [MeshInstanceId(0)]);
    assert_eq!(scene[morph_node].mesh_instances, [MeshInstanceId(1)]);
    assert_eq!(
        scene[MeshInstanceId(0)].instance_transforms,
        Some(vec![offset])
    );
    assert_eq!(scene[MeshInstanceId(0)].metadata, label);
    assert_eq!(scene[MeshInstanceId(1)].mesh, MeshId(2));
    assert_eq!(scene[MeshId(0)].metadata, label);
    assert_eq!(scene[MeshId(1)].primitives, [triangle(8.)]);
    let [before, joined, after] = scene[MeshId(0)].primitives.as_slice() else {
        panic!("expected the two point draws to frame the merged triangles");
    };
    assert_eq!(*before, points(-1.));
    assert_eq!(joined.positions.len(), 9);
    assert_eq!(joined.positions.get_f32(0), [0., 0., 0.]);
    assert_eq!(joined.positions.get_f32(3), [2., 0., 0.]);
    assert_eq!(joined.positions.get_f32(6), [4., 0., 0.]);
    assert_eq!(*after, points(6.));
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(1))
    );
    assert_eq!(
        scene.animations[1].channels[0].target,
        AnimationTarget::SparseMorphWeight {
            instance: MeshInstanceId(1),
            target_index: 0
        }
    );
}

fn attached_pair() -> Scene {
    let mut scene = Scene {
        meshes: vec![mesh(vec![triangle(0.)]), mesh(vec![triangle(2.)])],
        ..Default::default()
    };
    let node = root(&mut scene);
    attach(&mut scene, node, MeshId(0));
    attach(&mut scene, node, MeshId(1));
    scene
}

#[test]
fn merges_ordinary_attachments_with_disjoint_smoothing_groups() {
    let mut scene = attached_pair();
    scene.materials = vec![Material::default(), Material::default()];
    scene.material_variants.push(MaterialVariant::default());
    let variant = (MaterialVariantId(0), MaterialId(1));
    for (mesh, group) in scene.meshes.iter_mut().zip([7, 8]) {
        let draw = &mut mesh.primitives[0];
        draw.material = Some(MaterialId(0));
        draw.material_variants = vec![variant];
        draw.smoothing_groups = Some(vec![group]);
    }
    let bounds = scene.compute_bounds();

    optimize(&mut scene, None);
    assert_eq!(scene.compute_bounds(), bounds);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 1);
    let [draw] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected one triangle draw");
    };
    assert_eq!(draw.material, Some(MaterialId(0)));
    assert_eq!(draw.material_variants, [variant]);
    assert_eq!(draw.smoothing_groups, Some(vec![7, 8]));
    let merged = scene.clone();
    optimize(&mut scene, None);
    assert_eq!(scene, merged);
}

#[test]
fn retains_shared_animated_skinned_and_placement_sensitive_meshes() {
    let changes: [fn(&mut Scene); 8] = [
        |scene| {
            let node = root(scene);
            attach(scene, node, MeshId(0));
        },
        |scene| {
            for instance in &mut scene.mesh_instances {
                instance.instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
            }
        },
        |scene| scene.mesh_instances[1].instance_transforms = Some(Vec::new()),
        |scene| {
            let parent = root(scene);
            scene.roots.remove(0);
            scene[parent].children.push(NodeId(0));
            scene.nodes[0].parent = Some(parent);
            scene.animations.push({
                let mut clip = AnimationClip::default();
                clip.channels = vec![{
                    let mut channel = AnimationChannel::new(
                        AnimationTarget::NodeTranslation(parent),
                        AnimationInterpolation::Step,
                        vec![0.],
                        AnimationValues::Vec3(vec![[1., 0., 0.]]),
                    );
                    channel.extrapolation = AnimationExtrapolation::Clamp;
                    channel
                }];
                clip
            });
        },
        |scene| {
            scene
                .skins
                .push(Skin::new(vec![NodeId(0)], vec![Mat4::IDENTITY]));
            scene.mesh_instances[0].skin = Some(SkinId(0));
        },
        |scene| {
            for mesh in &mut scene.meshes {
                mesh.primitives[0].smoothing_groups = Some(vec![7]);
            }
        },
        |scene| scene.meshes[1].name = Some("other".into()),
        |scene| {
            scene.mesh_instances[1]
                .metadata
                .insert("asset".into(), MetadataValue::Uint(1));
        },
    ];
    for change in changes {
        let mut scene = attached_pair();
        change(&mut scene);
        let original = scene.clone();
        optimize(&mut scene, None);
        assert_eq!(scene, original);
    }
}

#[test]
fn merges_mesh_placements_with_node_visibility_animation() {
    let mut scene = attached_pair();
    let node = NodeId(0);
    animate_visibility(&mut scene, node);
    let animations = scene.animations.clone();

    let diagnostics = Pipeline::new()
        .with(OptimizeMeshes::default())
        .run(&mut scene)
        .unwrap();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(scene[node].mesh_instances, [MeshInstanceId(0)]);
    let [joined] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected the two triangle draws to merge");
    };
    assert_eq!(joined.face_count(), 2);
    assert_eq!(joined.positions.get_f32(3), [2.0, 0.0, 0.0]);
    assert_eq!(scene.animations, animations);
    scene.validate().unwrap();
}

#[test]
fn preserves_draw_boundaries_for_animated_transmission() {
    let mut scene = attached_pair();
    let material = animate_transmission(&mut scene);
    for mesh in &mut scene.meshes {
        mesh.primitives[0].material = Some(material);
    }
    let before = scene.clone();

    let diagnostics = Pipeline::new()
        .with(OptimizeMeshes::default())
        .run(&mut scene)
        .unwrap();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(scene, before);
}

#[test]
fn diagnoses_pointer_targets_and_skips_mesh_and_primitive_rewrites() {
    let mut scene = attached_pair();
    scene.meshes[0].primitives.push(triangle(4.));
    scene.animations.push({
        let mut clip = AnimationClip::default();
        clip.channels = vec![{
            let mut channel = AnimationChannel::new(
                AnimationTarget::Pointer("/meshes/0/primitives/1".into()),
                AnimationInterpolation::Step,
                vec![0.],
                AnimationValues::Scalar(vec![1.]),
            );
            channel.extrapolation = AnimationExtrapolation::Clamp;
            channel
        }];
        clip
    });
    let original = scene.clone();
    let diagnostics = Pipeline::new()
        .with(OptimizeMeshes::default())
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, original);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].pass, "optimize_meshes");
    assert!(diagnostics[0].message.contains("opaque animation"));
}

#[test]
fn rejects_zero_limits_and_malformed_input_before_merging() {
    let mut scene = attached_pair();
    let original = scene.clone();
    let error = Pipeline::new()
        .with(OptimizeMeshes::default().with_max_vertices(Some(0)))
        .run(&mut scene)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert_eq!(scene, original);

    let mut invalid = scene_with(vec![triangle(0.), triangle(2.)]);
    invalid.meshes[0].primitives[0].indices = Some(vec![0, 1, 4]);
    let original = invalid.clone();
    let error = Pipeline::new()
        .with(OptimizeMeshes::default())
        .run(&mut invalid)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::Validation(ValidationError::InvalidIndex { .. })
    ));
    assert_eq!(invalid, original);
}
