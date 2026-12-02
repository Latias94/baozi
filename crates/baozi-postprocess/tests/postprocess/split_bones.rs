use baozi_core::vrm::{
    VrmAvatar, VrmData, VrmExpression, VrmExpressions, VrmMorphTargetBind, VrmSpecVersion,
};
use baozi_core::*;
use baozi_postprocess::{Pipeline, PostProcessErrorKind, SplitByBoneCount};

use super::{animate_transmission, animate_visibility};

fn influences(rows: &[&[(u32, f32)]]) -> InfluenceRows {
    let mut result = InfluenceRows {
        offsets: vec![0],
        joints: Vec::new(),
        weights: Vec::new(),
    };
    for row in rows {
        for &(joint, weight) in *row {
            result.joints.push(joint);
            result.weights.push(weight);
        }
        result.offsets.push(result.joints.len() as u32);
    }
    result
}

fn metadata(label: &str) -> MetadataMap {
    MetadataMap::from([("source".into(), MetadataValue::String(label.into()))])
}

fn skin(joints: &[u32], bind_offset: f32) -> Skin {
    {
        let mut new_skin = Skin::new(
            joints.iter().copied().map(NodeId).collect(),
            joints
                .iter()
                .enumerate()
                .map(|(slot, _)| {
                    Mat4::from_trs(
                        [bind_offset + slot as f32, 0.0, 0.0].into(),
                        Quat::IDENTITY,
                        Vec3::ONE,
                    )
                })
                .collect(),
        );
        new_skin.name = Some("rig".into());
        new_skin.skeleton = Some(NodeId(0));
        new_skin.metadata = metadata("skin");
        new_skin
    }
}

fn scene_with(mesh: LogicalMesh, skins: Vec<Skin>) -> Scene {
    Scene {
        roots: vec![NodeId(0)],
        nodes: std::iter::once({
            let mut node = Node::new();
            node.children = (1..10).map(NodeId).collect();
            node
        })
        .chain((1..10).map(|_| {
            let mut node = Node::new();
            node.parent = Some(NodeId(0));
            node
        }))
        .collect(),
        meshes: vec![mesh],
        skins,
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

fn attach(scene: &mut Scene, node: NodeId, skin: Option<SkinId>) -> MeshInstanceId {
    let id = MeshInstanceId(scene.mesh_instances.len() as u32);
    scene[node].mesh_instances.push(id);
    scene.mesh_instances.push({
        let mut new_instance = MeshInstance::new(MeshId(0), node);
        new_instance.skin = skin;
        new_instance.instance_transforms = None;
        new_instance.morph_weights = None;
        new_instance.metadata = metadata("instance");
        new_instance
    });
    id
}

fn effective_influences(
    primitive: &Primitive,
    skin: &Skin,
    vertex: usize,
) -> Vec<(NodeId, Mat4, f32)> {
    let (joints, weights) = primitive.influences.as_ref().unwrap().row(vertex).unwrap();
    joints
        .iter()
        .zip(weights)
        .filter(|&(_, &weight)| weight > 0.0)
        .map(|(&joint, &weight)| {
            let joint = joint as usize;
            (
                skin.joints[joint],
                skin.inverse_bind_matrices[joint],
                weight,
            )
        })
        .collect()
}

#[test]
fn partitions_indexed_draws_and_preserves_geometry_and_bindings() {
    let positions = vec![
        [0.0, 0.0, 1e-12],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [1.0, 1.0, 0.0],
        [32.0, 32.0, 32.0],
    ];
    let corner_uv = vec![[0., 0.], [1., 0.], [0., 1.], [2., 0.], [3., 0.], [2., 1.]];
    let relative: Vec<_> = (0..6).map(|vertex| [vertex as f32, 0., 0.]).collect();
    let primitive = {
        let mut new_primitive = Primitive::default();
        new_primitive.positions = Positions::F64(positions.clone());
        new_primitive.indices = Some(vec![2, 0, 1, 2, 4, 3]);
        new_primitive.influences = Some(influences(&[
            &[(4, 0.25), (8, 0.0), (1, 0.75)],
            &[(1, 1.0)],
            &[(4, 1.0)],
            &[(6, 0.625), (4, 0.375)],
            &[(6, 1.0)],
            &[(5, 1.0)],
        ]));
        new_primitive.texcoords = vec![TexcoordChannel {
            name: Some("uv".into()),
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec2(corner_uv.clone()),
        }];
        new_primitive.smoothing_groups = Some(vec![7, 11]);
        new_primitive.custom_attributes = vec![CustomAttribute {
            name: "face_id".into(),
            domain: AttributeDomain::Face,
            lanes: 1,
            data: CustomAttributeData::U32(vec![101, 103]),
        }];
        new_primitive.material = Some(MaterialId(0));
        new_primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
        new_primitive.morph_deltas = vec![
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(relative.clone()))),
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                indices: vec![0, 2, 4, 5],
                values: vec![[10., 0., 0.], [12., 0., 0.], [14., 0., 0.], [15., 0., 0.]],
            })),
        ];
        new_primitive.metadata = metadata("primitive");
        new_primitive
    };
    let authored = {
        let mut new_mesh = LogicalMesh::new(vec![primitive.clone()]);
        new_mesh.name = Some("body".into());
        new_mesh.morph_targets = vec![
            MorphTargetInfo::default(),
            MorphTargetInfo::default()
                .with_name(Some("pose".into()))
                .with_mode(MorphMode::Absolute)
                .with_metadata(metadata("morph")),
        ];
        new_mesh.default_morph_weights = vec![0.25, 0.5];
        new_mesh.metadata = metadata("mesh");
        new_mesh
    };
    let original_skin = skin(&[1, 3, 5, 7, 9, 2, 4, 6, 8], -5.0);
    let mut scene = scene_with(authored.clone(), vec![original_skin.clone()]);
    scene.materials = vec![Material::default(); 2];
    scene.material_variants.push(MaterialVariant::default());
    attach(&mut scene, NodeId(0), Some(SkinId(0)));
    scene.validate().unwrap();

    Pipeline::new()
        .with(SplitByBoneCount::default().with_max_bones(2))
        .run(&mut scene)
        .unwrap();

    assert_eq!(scene.meshes.len(), 2);
    assert_eq!(scene.skins.len(), 2);
    let ids = &scene[NodeId(0)].mesh_instances;
    assert_eq!(ids.len(), 2);
    for (face, (&id, (vertices, slots, absolute))) in ids
        .iter()
        .zip([
            ([2, 0, 1], [1, 4], [[12., 0., 0.], [10., 0., 0.]]),
            ([2, 4, 3], [4, 6], [[12., 0., 0.], [14., 0., 0.]]),
        ])
        .enumerate()
    {
        let placement = &scene[id];
        let palette = &scene[placement.skin.unwrap()];
        assert_eq!(palette.joints, slots.map(|slot| original_skin.joints[slot]));
        assert_eq!(
            palette.inverse_bind_matrices,
            slots.map(|slot| original_skin.inverse_bind_matrices[slot])
        );
        assert_eq!(palette.skeleton, original_skin.skeleton);
        assert_eq!(palette.name, original_skin.name);
        assert_eq!(palette.metadata, original_skin.metadata);

        let mesh = &scene[placement.mesh];
        assert_eq!(mesh.name, authored.name);
        assert_eq!(mesh.default_morph_weights, authored.default_morph_weights);
        assert_eq!(mesh.morph_targets, authored.morph_targets);
        assert_eq!(mesh.metadata, authored.metadata);
        let [part] = mesh.primitives.as_slice() else {
            panic!("expected one triangle primitive in the palette group");
        };
        assert_eq!(part.topology, TopologyKind::Triangles);
        assert_eq!(part.indices.as_deref(), Some([0, 1, 2].as_slice()));
        assert_eq!(
            part.positions.as_f64().unwrap(),
            vertices.map(|vertex| positions[vertex])
        );
        assert_eq!(part.material, primitive.material);
        assert_eq!(part.material_variants, primitive.material_variants);
        assert_eq!(part.metadata, primitive.metadata);
        assert_eq!(
            part.smoothing_groups.as_deref(),
            Some(&[7, 11][face..=face])
        );
        assert_eq!(
            part.texcoords[0],
            TexcoordChannel {
                values: TexcoordValues::Vec2(corner_uv[face * 3..face * 3 + 3].to_vec()),
                ..primitive.texcoords[0].clone()
            }
        );
        assert_eq!(
            part.custom_attributes[0],
            CustomAttribute {
                data: CustomAttributeData::U32(vec![[101, 103][face]]),
                ..primitive.custom_attributes[0].clone()
            }
        );
        assert_eq!(
            part.morph_deltas[0].positions,
            Some(MorphDelta::Dense(
                vertices.map(|vertex| relative[vertex]).to_vec()
            ))
        );
        assert_eq!(
            part.morph_deltas[1].positions,
            Some(MorphDelta::Sparse {
                indices: vec![0, 1],
                values: absolute.to_vec(),
            })
        );
        for (new_vertex, source_vertex) in vertices.into_iter().enumerate() {
            assert_eq!(
                effective_influences(part, palette, new_vertex),
                effective_influences(&primitive, &original_skin, source_vertex)
            );
        }
    }
    scene.validate().unwrap();
}

#[test]
fn compacts_a_mostly_unused_palette_without_adding_draws() {
    for (row, slot) in [(&[(7, 1.0)][..], 7), (&[(7, 0.0)][..], 0)] {
        let triangle = |rows| {
            let mut primitive =
                Primitive::new(TopologyKind::Triangles, Positions::F32(vec![[0.; 3]; 3]));
            primitive.influences = rows;
            primitive
        };
        let original = skin(&[1, 3, 5, 7, 9, 2, 4, 6, 8], -5.0);
        let mut scene = scene_with(
            LogicalMesh::new(vec![triangle(Some(influences(&[row; 3]))), triangle(None)]),
            vec![original.clone()],
        );
        let instance = attach(&mut scene, NodeId(0), Some(SkinId(0)));
        scene.validate().unwrap();

        Pipeline::new()
            .with(SplitByBoneCount::default().with_max_bones(1))
            .run(&mut scene)
            .unwrap();

        assert_eq!(scene.meshes.len(), 1);
        assert_eq!(scene.skins.len(), 1);
        assert_eq!(scene.mesh_instances.len(), 1);
        let replacement = &scene[instance];
        let palette = &scene[replacement.skin.unwrap()];
        assert_eq!(palette.joints, [original.joints[slot]]);
        assert_eq!(
            palette.inverse_bind_matrices,
            [original.inverse_bind_matrices[slot]]
        );
        let draws = &scene[replacement.mesh].primitives;
        assert_eq!(draws.len(), 2);
        assert!(draws[1].influences.is_none());
        let mapped = draws[0].influences.as_ref().unwrap();
        if slot == 0 {
            assert_eq!(mapped.offsets, [0, 0, 0, 0]);
            assert!(mapped.joints.is_empty());
            assert!(mapped.weights.is_empty());
        } else {
            assert_eq!(mapped.joints, [0, 0, 0]);
            assert_eq!(mapped.weights, [1.0; 3]);
        }
        scene.validate().unwrap();
    }
}

#[test]
fn shares_split_geometry_across_skins_and_fans_out_morph_channels() {
    let triangle = {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F32(vec![[0.; 3]; 6]));
        primitive.influences = Some(influences(&[
            &[(1, 1.0)],
            &[(1, 1.0)],
            &[(1, 1.0)],
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(0, 1.0)],
        ]));
        primitive.morph_deltas = vec![MorphTargetDeltas::default(); 2];
        primitive
    };
    let line = {
        let mut primitive = Primitive::new(
            TopologyKind::Lines,
            Positions::F32(vec![[0.; 3], [1., 0., 0.]]),
        );
        primitive.influences = Some(influences(&[&[(2, 1.0)][..]; 2]));
        primitive.morph_deltas = vec![MorphTargetDeltas::default(); 2];
        primitive
    };
    let original_mesh = {
        let mut mesh = LogicalMesh::new(vec![triangle, line.clone()]);
        mesh.morph_targets = vec![MorphTargetInfo::default(); 2];
        mesh.default_morph_weights = vec![0.25, 0.0];
        mesh
    };
    let original_skins = vec![skin(&[1, 2, 3], -7.0), skin(&[4, 5, 6], 13.0)];
    let mut scene = scene_with(original_mesh.clone(), original_skins.clone());
    let first_node = NodeId(0);
    let second_node = NodeId(7);
    let a = attach(&mut scene, first_node, Some(SkinId(0)));
    let b = attach(&mut scene, second_node, Some(SkinId(1)));
    let rigid = attach(&mut scene, first_node, None);
    scene[a].morph_weights = Some(vec![0.5, 0.25]);
    scene[a].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        AuthoredTransform::Trs {
            translation: [2.0, 3.0, 4.0].into(),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        },
    ]);
    let mut expression = VrmExpression::default();
    expression
        .morph_target_binds
        .push(VrmMorphTargetBind::new(second_node, 1, 0.75));
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expression);
    let mut avatar = VrmAvatar::new("1.0");
    avatar.expressions = Some(expressions);
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));
    let grouped = {
        let mut channel = AnimationChannel::new(
            AnimationTarget::MeshInstanceMorphWeights(a),
            AnimationInterpolation::CubicSpline,
            vec![0.0, 1.0],
            AnimationValues::MorphWeights {
                target_count: 2,
                values: (0..12).map(|index| index as f32 * 0.25).collect(),
            },
        );
        channel.extrapolation = AnimationExtrapolation::SourceDefault;
        channel
    };
    let sparse = {
        let mut channel = AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance: b,
                target_index: 1,
            },
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.2, 0.8]),
        );
        channel.extrapolation = AnimationExtrapolation::Repeat;
        channel
    };
    scene.animations.push({
        let mut new_clip = AnimationClip::new(1.0, vec![grouped.clone(), sparse.clone()]);
        new_clip.name = Some("expression".into());
        new_clip.metadata = metadata("clip");
        new_clip
    });
    scene.validate().unwrap();
    let before = scene.clone();

    let pipeline = Pipeline::new().with(SplitByBoneCount::default().with_max_bones(1));
    pipeline.run(&mut scene).unwrap();

    let remapped_rigid = MeshInstanceId(6);
    assert_eq!(scene[remapped_rigid], before[rigid]);
    assert_eq!(scene[scene[remapped_rigid].mesh], original_mesh);
    assert_eq!(scene.meshes.len(), 4);
    assert_eq!(scene.skins.len(), 6);
    assert_eq!(scene.mesh_instances.len(), 7);
    assert_eq!(scene.vrm, before.vrm);
    assert_eq!(scene.nodes.len(), before.nodes.len());
    assert_eq!(scene.roots, before.roots);
    assert_eq!(scene[first_node].children, before[first_node].children);
    assert_eq!(scene[second_node].parent, before[second_node].parent);
    assert_eq!(
        scene[first_node].mesh_instances.last(),
        Some(&remapped_rigid)
    );
    let a_parts = &scene[first_node].mesh_instances[..3];
    let b_parts = &scene[second_node].mesh_instances;
    assert_eq!(
        a_parts,
        &[MeshInstanceId(0), MeshInstanceId(1), MeshInstanceId(2)]
    );
    assert_eq!(
        b_parts,
        &[MeshInstanceId(3), MeshInstanceId(4), MeshInstanceId(5)]
    );
    assert_eq!(scene.animations[0].channels.len(), 6);
    assert_eq!(scene.animations[0].name, before.animations[0].name);
    assert_eq!(scene.animations[0].duration, before.animations[0].duration);
    assert_eq!(scene.animations[0].metadata, before.animations[0].metadata);
    for (part, (&a_part, &b_part)) in a_parts.iter().zip(b_parts).enumerate() {
        assert_eq!(scene[a_part].mesh, scene[b_part].mesh);
        let mesh = &scene[scene[a_part].mesh];
        assert_eq!(
            mesh.default_morph_weights,
            original_mesh.default_morph_weights
        );
        for (source, id, original, channel, target) in [
            (
                a,
                a_part,
                &original_skins[0],
                &grouped,
                AnimationTarget::MeshInstanceMorphWeights(a_part),
            ),
            (
                b,
                b_part,
                &original_skins[1],
                &sparse,
                AnimationTarget::SparseMorphWeight {
                    instance: b_part,
                    target_index: 1,
                },
            ),
        ] {
            let instance = &scene[id];
            let palette = &scene[instance.skin.unwrap()];
            assert_eq!(instance.node, before[source].node);
            assert_eq!(instance.metadata, before[source].metadata);
            assert_eq!(
                instance.instance_transforms,
                before[source].instance_transforms
            );
            assert_eq!(instance.morph_weights, before[source].morph_weights);
            let mut expected = channel.clone();
            expected.target = target;
            assert!(scene.animations[0].channels.contains(&expected));
            if part == 2 {
                assert_eq!(mesh.primitives.as_slice(), std::slice::from_ref(&line));
                assert_eq!(palette, original);
            } else {
                let slot = 1 - part;
                assert_eq!(palette.joints, [original.joints[slot]]);
                assert_eq!(
                    palette.inverse_bind_matrices,
                    [original.inverse_bind_matrices[slot]]
                );
                let primitive = &mesh.primitives[0];
                assert_eq!(primitive.topology, TopologyKind::Triangles);
                assert_eq!(primitive.face_count(), 1);
                assert!(primitive.indices.is_none());
                assert_eq!(primitive.influences.as_ref().unwrap().joints, [0, 0, 0]);
            }
        }
    }
    scene.validate().unwrap();
    let once = scene.clone();
    pipeline.run(&mut scene).unwrap();
    assert_eq!(scene, once);
}

fn two_triangles() -> Scene {
    let primitive = {
        let mut primitive =
            Primitive::new(TopologyKind::Triangles, Positions::F32(vec![[0.; 3]; 6]));
        primitive.influences = Some(influences(&[
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(1, 1.0)],
            &[(2, 1.0)],
        ]));
        primitive
    };
    let mut scene = scene_with(
        LogicalMesh::new(vec![primitive]),
        vec![skin(&[1, 2, 3], -5.0)],
    );
    attach(&mut scene, NodeId(0), Some(SkinId(0)));
    scene
}

#[test]
fn mesh_size_splitting_cannot_bypass_the_joint_limit_for_strips_and_fans() {
    use baozi_postprocess::PostProcessFlags;
    for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
        let mut scene = two_triangles();
        let primitive = &mut scene.meshes[0].primitives[0];
        primitive.topology = topology;
        primitive.positions = vec![[0.0_f32; 3]; 4].into();
        primitive.influences = Some(influences(&[
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(1, 1.0)],
            &[(1, 1.0)],
        ]));
        Pipeline::from_flags(PostProcessFlags::SPLIT_LARGE_MESHES)
            .with_max_bones(2)
            .with_max_mesh_vertices(3)
            .run(&mut scene)
            .unwrap();
        let instance = &scene.mesh_instances[0];
        assert_eq!(scene[instance.skin.unwrap()].joints.len(), 2);
        let draws = &scene[instance.mesh].primitives;
        assert_eq!(draws.len(), 2);
        assert!(
            draws
                .iter()
                .all(|draw| draw.topology == TopologyKind::Triangles && draw.face_count() == 1)
        );
    }
}

#[test]
fn palette_packing_keeps_a_whole_draw_when_it_fits_on_its_own() {
    let triangle = |joints: &[&[(u32, f32)]]| {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.; 3]; joints.len()]),
        );
        primitive.influences = Some(influences(joints));
        primitive
    };
    let a = &[(0, 1.0)][..];
    let b = &[(1, 1.0)][..];
    let c = &[(2, 1.0)][..];
    let mut scene = scene_with(
        LogicalMesh::new(vec![triangle(&[a; 3]), triangle(&[b, b, b, c, c, c])]),
        vec![skin(&[1, 2, 3], 0.0)],
    );
    attach(&mut scene, NodeId(0), Some(SkinId(0)));
    Pipeline::new().with_max_bones(2).run(&mut scene).unwrap();
    let face_counts: Vec<_> = scene
        .mesh_instances
        .iter()
        .flat_map(|instance| &scene[instance.mesh].primitives)
        .map(Primitive::face_count)
        .collect();
    assert_eq!(face_counts, [1, 2]);
}

#[test]
fn reports_when_a_transparent_draw_needs_separate_palette_fragments() {
    for animated in [false, true] {
        let mut scene = two_triangles();
        let material = if animated {
            animate_transmission(&mut scene)
        } else {
            let mut material = Material::default();
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
            scene.add_material(material)
        };
        let primitive = &mut scene.meshes[0].primitives[0];
        primitive.material = Some(material);
        primitive.influences = Some(influences(&[
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(0, 1.0)],
            &[(1, 1.0)],
            &[(1, 1.0)],
            &[(1, 1.0)],
        ]));
        let diagnostics = Pipeline::new().with_max_bones(1).run(&mut scene).unwrap();
        assert_eq!(scene.mesh_instances.len(), 2);
        assert!(
            scene
                .mesh_instances
                .iter()
                .all(|instance| scene[instance.skin.unwrap()].joints.len() == 1)
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("transparent fragments"))
        );
    }
}

#[test]
fn max_quality_limits_the_default_palette_and_fans_out_morph_targets() {
    let mut positions = Vec::new();
    let mut rows = InfluenceRows {
        offsets: vec![0],
        joints: Vec::new(),
        weights: Vec::new(),
    };
    for joint in 0..65 {
        let x = joint as f32 * 2.0;
        positions.extend([[x, 0.0_f32, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]]);
        for _ in 0..3 {
            rows.joints.push(joint);
            rows.weights.push(1.0);
            rows.offsets.push(rows.joints.len() as u32);
        }
    }
    let count = positions.len();
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.influences = Some(rows);
    primitive.morph_deltas = vec![
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 1.0]; count]))),
    ];
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets = vec![MorphTargetInfo::default()];
    mesh.default_morph_weights = vec![0.0];
    let mut scene = Scene {
        meshes: vec![mesh],
        nodes: vec![Node::default(); 66],
        roots: (0..66).map(NodeId).collect(),
        skins: vec![skin(&(1..66).collect::<Vec<_>>(), 0.0)],
        space: SceneSpace::GLTF,
        ..Default::default()
    };
    let original = attach(&mut scene, NodeId(0), Some(SkinId(0)));
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![{
            let mut channel = AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(original),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 0.75],
                },
            );
            channel.extrapolation = AnimationExtrapolation::Clamp;
            channel
        }],
    ));

    Pipeline::max_quality().run(&mut scene).unwrap();

    assert_eq!(scene.mesh_instances.len(), 2);
    assert_eq!(scene.animations[0].channels.len(), 2);
    for (index, instance) in scene.mesh_instances.iter().enumerate() {
        assert_eq!(scene[instance.skin.unwrap()].joints.len(), [64, 1][index]);
        let draw = &scene[instance.mesh].primitives[0];
        assert_eq!(draw.face_count(), [64, 1][index]);
        assert_eq!(
            draw.morph_deltas[0].positions,
            Some(MorphDelta::Dense(vec![
                [0.0, 0.0, 1.0];
                draw.positions.len()
            ]))
        );
        let channel = &scene.animations[0].channels[index];
        assert_eq!(
            channel.target,
            AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(index as u32))
        );
        assert_eq!(
            channel.values,
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![0.0, 0.75]
            }
        );
    }
}

#[test]
fn rejects_invalid_options_and_a_triangle_that_cannot_fit() {
    assert_eq!(SplitByBoneCount::default().max_bones, 64);
    let mut scene = two_triangles();
    scene.validate().unwrap();
    let before = scene.clone();
    for (pipeline, message) in [
        (
            Pipeline::new().with(SplitByBoneCount::default().with_max_bones(0)),
            "bone palette limit must be positive",
        ),
        (
            Pipeline::new().for_unity().with_max_bones(0),
            "bone palette limit must be positive",
        ),
        (
            Pipeline::new().with(SplitByBoneCount::default().with_max_bones(2)),
            "triangle 1 requires 3 joints",
        ),
    ] {
        let error = pipeline.run(&mut scene).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(text) if text.contains(message))
        );
        assert_eq!(scene, before);
    }
}

#[test]
fn rejects_invalid_instance_links_before_committing_splits() {
    let mut original = two_triangles();
    let mesh = &mut original.meshes[0];
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let primitive = &mut mesh.primitives[0];
    primitive.morph_deltas.push(MorphTargetDeltas::default());
    primitive.influences.as_mut().unwrap().joints[3..].fill(1);
    original.validate().unwrap();
    let pipeline = Pipeline::new().with(SplitByBoneCount::default().with_max_bones(1));

    for id in [MeshInstanceId(1), MeshInstanceId(u32::MAX)] {
        for animation in [
            None,
            Some((
                AnimationTarget::MeshInstanceMorphWeights(id),
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0],
                },
            )),
            Some((
                AnimationTarget::SparseMorphWeight {
                    instance: id,
                    target_index: 0,
                },
                AnimationValues::Scalar(vec![0.0]),
            )),
        ] {
            let mut scene = original.clone();
            if let Some((target, values)) = animation {
                scene.animations.push({
                    let mut clip = AnimationClip::default();
                    clip.channels = vec![{
                        let mut channel = AnimationChannel::new(
                            target,
                            AnimationInterpolation::Step,
                            vec![0.0],
                            values,
                        );
                        channel.extrapolation = AnimationExtrapolation::Clamp;
                        channel
                    }];
                    clip
                });
            } else {
                scene.nodes[0].mesh_instances.push(id);
            }

            let before = scene.clone();
            let error = pipeline.run(&mut scene).unwrap_err();
            assert!(matches!(
                error.kind(),
                PostProcessErrorKind::Validation(ValidationError::InvalidId {
                    arena: "mesh instance", id: rejected,
                }) if *rejected == id.0
            ));
            assert_eq!(scene, before);
        }
    }
}

#[test]
fn rejects_malformed_influences_in_a_whole_unindexed_draw() {
    let mut scene = two_triangles();
    let rows = scene.meshes[0].primitives[0].influences.as_mut().unwrap();
    rows.joints.fill(0);
    rows.offsets.push(u32::MAX);
    let before = scene.clone();

    let error = Pipeline::new()
        .with(SplitByBoneCount::default().with_max_bones(1))
        .run(&mut scene)
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::Validation(ValidationError::InvalidInfluences)
    ));
    assert_eq!(scene, before);
}

#[test]
fn splits_bone_palettes_with_node_visibility_animation() {
    let mut scene = two_triangles();
    scene.meshes[0].primitives[0].influences = Some(influences(&[
        &[(0, 1.0)],
        &[(0, 1.0)],
        &[(0, 1.0)],
        &[(1, 1.0)],
        &[(1, 1.0)],
        &[(2, 1.0)],
    ]));
    let node = NodeId(0);
    animate_visibility(&mut scene, node);
    scene.validate().unwrap();
    let animations = scene.animations.clone();

    let diagnostics = Pipeline::new()
        .with(SplitByBoneCount::default().with_max_bones(2))
        .run(&mut scene)
        .unwrap();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(scene.meshes.len(), 2);
    let [first, second] = scene[node].mesh_instances[..] else {
        panic!("expected two split draws");
    };
    assert_eq!(scene[scene[first].skin.unwrap()].joints, [NodeId(1)]);
    assert_eq!(
        scene[scene[second].skin.unwrap()].joints,
        [NodeId(2), NodeId(3)]
    );
    assert_eq!(scene.animations, animations);
    scene.validate().unwrap();
}

#[test]
fn skips_required_splits_when_an_opaque_target_may_reference_the_arenas() {
    let mut scene = two_triangles();
    scene.animations.push({
        let mut clip = AnimationClip::default();
        clip.channels = vec![{
            let mut channel = AnimationChannel::new(
                AnimationTarget::Pointer("/meshes/0/primitives/0/extras/weight".into()),
                AnimationInterpolation::Step,
                vec![0.0],
                AnimationValues::Scalar(vec![0.5]),
            );
            channel.extrapolation = AnimationExtrapolation::Clamp;
            channel
        }];
        clip
    });
    scene.validate().unwrap();
    let before = scene.clone();
    let diagnostics = Pipeline::new()
        .with(SplitByBoneCount::default().with_max_bones(2))
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, before);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].pass, "split_by_bone_count");
    assert!(diagnostics[0].message.contains("opaque animation"));

    let diagnostics = Pipeline::new()
        .with(SplitByBoneCount::default())
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, before);
    assert!(diagnostics.is_empty());
}
