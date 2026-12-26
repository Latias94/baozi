use baozi_core::*;
use baozi_postprocess::*;

#[path = "../postprocess/appearance_optimization.rs"]
mod appearance_optimization;
#[path = "../postprocess/batch_materials.rs"]
mod batch_materials;
#[path = "../postprocess/cleanup.rs"]
mod cleanup;
#[path = "../postprocess/decal_atlas.rs"]
mod decal_atlas;
#[path = "../postprocess/join_and_cache.rs"]
mod join_and_cache;
#[path = "../postprocess/optimize_graph.rs"]
mod optimize_graph;
#[path = "../postprocess/optimize_meshes.rs"]
mod optimize_meshes;
#[path = "../postprocess/pipeline.rs"]
mod pipeline;
#[path = "../postprocess/remap.rs"]
mod remap;
#[path = "../postprocess/split_bones.rs"]
mod split_bones;
#[path = "../postprocess/uv_and_tangents.rs"]
mod uv_and_tangents;

fn scene_with(primitive: Primitive) -> Scene {
    Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

fn animate_visibility(scene: &mut Scene, node: NodeId) {
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/nodes/{}/extensions/KHR_node_visibility/visible",
                node.0
            )),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![false, true]),
        )],
    ));
}

fn animate_transmission(scene: &mut Scene) -> MaterialId {
    let mut material = Material::default();
    material.transmission = Some(TransmissionFactors { factor: 0.0 });
    let material = scene.add_material(material);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/materials/{}/extensions/KHR_materials_transmission/transmissionFactor",
                material.0
            )),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 0.8]),
        )],
    ));
    material
}

fn polygon(positions: Vec<[f32; 3]>) -> Primitive {
    let count = positions.len() as u32;
    let mut primitive = Primitive::new(TopologyKind::Polygons, Positions::F32(positions));
    primitive.polygon_face_sizes = Some(vec![count]);
    primitive
}

#[test]
fn coordinate_presets_share_the_core_space_declarations() {
    let presets = [
        (
            Pipeline::for_gltf as fn(Pipeline) -> Pipeline,
            ConvertSpace::gltf(),
            SceneSpace::GLTF,
        ),
        (
            Pipeline::for_opengl,
            ConvertSpace::opengl(),
            SceneSpace::OPENGL,
        ),
        (Pipeline::for_wgpu, ConvertSpace::wgpu(), SceneSpace::WGPU),
        (
            Pipeline::for_vulkan,
            ConvertSpace::vulkan(),
            SceneSpace::VULKAN,
        ),
        (
            Pipeline::for_directx,
            ConvertSpace::directx(),
            SceneSpace::DIRECTX,
        ),
        (
            Pipeline::for_unity,
            ConvertSpace::unity(),
            SceneSpace::UNITY,
        ),
        (
            Pipeline::for_unreal,
            ConvertSpace::unreal(),
            SceneSpace::UNREAL,
        ),
        (
            Pipeline::for_blender,
            ConvertSpace::blender(),
            SceneSpace::BLENDER,
        ),
    ];
    for (configure, pass, expected) in presets {
        let mut flagged = Scene::default();
        let mut direct = Scene::default();
        configure(Pipeline::new()).run(&mut flagged).unwrap();
        pass.run(&mut direct, &mut PassContext::default()).unwrap();
        assert_eq!(flagged.space, expected);
        assert_eq!(direct.space, expected);
    }
}

#[test]
fn convert_space_rebases_the_mating_frame_and_scales_only_local_lengths() {
    use MetadataValue::{Array, Float, Int, Map, Uint, Vec2, Vec3};

    let coords = |xs: &[f64]| Array(xs.iter().copied().map(Float).collect());
    let footprint = |units| {
        Array(vec![Array(vec![
            coords(&[0., 0.]),
            coords(&[0.125 * units, 0.]),
            coords(&[0., 0.5 * units]),
        ])])
    };
    let key = "baozi_mating_relations_v1";
    let record = MetadataMap::from([
        ("reference_node".into(), Uint(3)),
        (
            "plane_point_local".into(),
            Array(vec![Int(0), Uint(0), Float(0.005)]),
        ),
        ("plane_normal_local".into(), Vec3([0.0, 0.0, 1.0])),
        ("u_axis_local".into(), Vec3([1.0, 0.0, 0.0])),
        ("v_axis_local".into(), Vec3([0.0, 1.0, 0.0])),
        ("footprint_min_uv".into(), Vec2([-0.25, -0.5])),
        ("footprint_max_uv".into(), coords(&[0.125, 1.0])),
        ("footprint_polygons_uv".into(), footprint(1.0)),
        ("expected_gap_meters".into(), Float(0.00025)),
        ("band_tolerance_meters".into(), Float(0.0002)),
    ]);
    for (pass, normal, u, v, point, units) in [
        (
            ConvertSpace::gltf(),
            [0., 1., 0.],
            [1., 0., 0.],
            [0., 0., -1.],
            [0., 0.005, 0.],
            1.,
        ),
        (
            ConvertSpace::unreal(),
            [0., 0., 1.],
            [0., -1., 0.],
            [-1., 0., 0.],
            [0., 0., 0.5],
            100.,
        ),
    ] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let records = Array(vec![Map(record.clone())]);
        scene.metadata.insert(key.into(), records.clone());
        scene.metadata.insert(
            "extras".into(),
            Map(MetadataMap::from([(key.into(), records)])),
        );
        pass.run(&mut scene, &mut PassContext::default()).unwrap();
        let Map(extras) = &scene.metadata["extras"] else {
            panic!("missing extras")
        };
        for value in [&scene.metadata[key], &extras[key]] {
            let Array(records) = value else {
                panic!("missing relations")
            };
            let Map(converted) = &records[0] else {
                panic!("missing relation")
            };
            for (field, expected) in [
                ("footprint_polygons_uv", footprint(units)),
                ("plane_point_local", coords(&point)),
                ("plane_normal_local", coords(&normal)),
                ("u_axis_local", coords(&u)),
                ("v_axis_local", coords(&v)),
            ] {
                assert_eq!(converted[field], expected, "{field}");
            }
            if units != 1.0 {
                assert_eq!(
                    converted["footprint_min_uv"],
                    coords(&[-0.25 * units, -0.5 * units])
                );
                assert_eq!(
                    converted["footprint_max_uv"],
                    coords(&[0.125 * units, units])
                );
            } else {
                assert_eq!(converted["footprint_min_uv"], record["footprint_min_uv"]);
                assert_eq!(converted["footprint_max_uv"], record["footprint_max_uv"]);
            }
            for field in [
                "reference_node",
                "expected_gap_meters",
                "band_tolerance_meters",
            ] {
                assert_eq!(converted[field], record[field]);
            }
        }
    }
}

#[test]
fn triangulation_keeps_corner_and_face_values() {
    let uvs = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
    for positions in [
        vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.001], [0., 2., 0.]],
        vec![[0., 0., 0.], [2., 0., 0.], [0.5, 0.5, 0.], [0., 2., 0.]],
    ] {
        let mut primitive = polygon(positions);
        primitive.smoothing_groups = Some(vec![8]);
        primitive.texcoords.push(TexcoordChannel {
            name: None,
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec2(uvs.to_vec()),
        });
        let mut scene = scene_with(primitive);
        Pipeline::new().with(Triangulate).run(&mut scene).unwrap();
        let result = &scene.meshes[0].primitives[0];
        assert_eq!(result.topology, TopologyKind::Triangles);
        assert_eq!(result.corner_count(), 6);
        assert_eq!(result.smoothing_groups, Some(vec![8, 8]));
        let [channel] = result.texcoords.as_slice() else {
            panic!("expected one UV channel after triangulation");
        };
        assert_eq!(channel.domain, AttributeDomain::Corner);
        assert_eq!(
            channel.values,
            TexcoordValues::Vec2(
                (0..result.corner_count())
                    .map(|corner| uvs[result.vertex_index(corner)])
                    .collect(),
            ),
        );
        scene.validate().unwrap();
    }
}

#[test]
fn tangent_generation_preserves_authored_morph_tangent_frames() {
    let mut primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        );
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 1.0, 0.0, 1.0]; 3],
            basis: TangentBasis::SignInW,
        });
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 3],
        });
        primitive.texcoords = vec![TexcoordChannel {
            domain: AttributeDomain::Vertex,
            name: None,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }];
        primitive
    };
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_normals(Some(MorphDelta::Dense(vec![[0.0, 1.0, -1.0]; 3]))),
    );
    let mut scene = scene_with(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);
    let original = scene.clone();
    let warnings = Pipeline::new()
        .with(GenerateTangents::default().with_overwrite(true))
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, original);
    assert_eq!(warnings.len(), 1);
}

#[test]
fn bounds_generation_keeps_f64_positions_when_the_cache_cannot_enclose_them() {
    let positions = Positions::F64(vec![[f64::from(f32::MAX) * 2.0, 0.0, 0.0]]);
    let mut scene = scene_with(Primitive::new(TopologyKind::Points, positions.clone()));
    let diagnostics = Pipeline::new()
        .with(GenerateBounds)
        .run(&mut scene)
        .unwrap();
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions, positions);
    assert_eq!(primitive.bounds, None);
    assert_eq!(scene.compute_bounds(), None);
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn bounds_generation_rejects_non_finite_positions_even_after_a_valid_point() {
    for invalid in [f64::NAN, f64::INFINITY] {
        let mut scene = scene_with(Primitive::new(
            TopologyKind::Points,
            vec![[0.0; 3], [invalid, 1.0, 1.0]].into(),
        ));
        let error = GenerateBounds
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    }
}

#[test]
fn smoothing_uses_coincident_vertices_and_the_crease_angle() {
    let input = scene_with(Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 0.],
            [0., 0., 1.],
            [1., 0., 0.],
        ]),
    ));
    let mut hard = input.clone();
    Pipeline::new()
        .with(GenerateNormals::new(NormalMode::Smooth {
            max_angle_radians: 80f32.to_radians(),
        }))
        .run(&mut hard)
        .unwrap();
    let mut soft = input;
    Pipeline::new()
        .with(GenerateNormals::new(NormalMode::Smooth {
            max_angle_radians: 95f32.to_radians(),
        }))
        .run(&mut soft)
        .unwrap();
    let hard = &hard.meshes[0].primitives[0]
        .normals
        .as_ref()
        .unwrap()
        .values;
    let soft = &soft.meshes[0].primitives[0]
        .normals
        .as_ref()
        .unwrap()
        .values;
    assert_eq!(hard[0], [0., 0., 1.]);
    assert_eq!(hard[3], [0., 1., 0.]);
    assert_eq!(soft[0], soft[3]);
    assert!((soft[0][1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-5);
}

#[test]
fn mikk_tangents_preserve_mirrored_uvs_and_recover_degenerate_uvs() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [2., 0., 0.],
            [3., 0., 0.],
            [2., 1., 0.],
        ]),
    );
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![
            [0., 0.],
            [1., 0.],
            [0., 1.],
            [0., 0.],
            [-1., 0.],
            [0., 1.],
            [0., 0.],
            [0., 0.],
            [0., 0.],
        ]),
    });
    let mut scene = scene_with(primitive);
    Pipeline::new()
        .with(GenerateNormals::new(NormalMode::Flat))
        .with(GenerateTangents::default())
        .run(&mut scene)
        .unwrap();
    let tangent = scene.meshes[0].primitives[0].tangents.as_ref().unwrap();
    assert_eq!(tangent.basis, TangentBasis::MikkTSpace(0));
    assert_eq!(tangent.values[0][3], -tangent.values[3][3]);
    for &[x, y, z, sign] in &tangent.values {
        assert!((x * x + y * y + z * z - 1.0).abs() < 1e-5);
        assert!(z.abs() < 1e-5);
        assert_eq!(sign.abs(), 1.0);
    }
}

#[test]
fn unification_preserves_vertex_deformation_across_corner_seams() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 1, 2]);
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Corner,
        values: TexcoordValues::Vec2(vec![
            [0., 0.],
            [1., 0.],
            [0., 1.],
            [0.5, 0.],
            [1., 0.],
            [0., 1.],
        ]),
    });
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 1, 2, 3],
        joints: vec![0, 1, 2],
        weights: vec![1.; 3],
    });
    primitive
        .morph_deltas
        .push(
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[0., 0., 2.]],
            })),
        );
    let mut scene = scene_with(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.);
    Pipeline::new()
        .with(UnifyAndJoinVertices)
        .run(&mut scene)
        .unwrap();
    let p = &scene.meshes[0].primitives[0];
    assert_eq!(p.indices.as_deref(), Some([0, 1, 2, 3, 1, 2].as_slice()));
    assert_eq!(p.texcoords[0].domain, AttributeDomain::Vertex);
    assert_eq!(
        p.influences.as_ref().unwrap().row(3).unwrap(),
        (&[0][..], &[1.][..])
    );
    let Some(MorphDelta::Sparse { indices, values }) = &p.morph_deltas[0].positions else {
        panic!("expected sparse deltas")
    };
    assert_eq!(indices, &[0, 3]);
    assert_eq!(values, &[[0., 0., 2.]; 2]);
}

#[test]
fn unification_welds_signed_zero_in_positions_and_morphs_after_conversion() {
    let coordinates = [[0., 0., 0.], [-0., 0., 0.], [1., 0., 0.]];
    for positions in [
        Positions::F32(coordinates.to_vec()),
        Positions::F64(coordinates.map(|point| point.map(f64::from)).to_vec()),
    ] {
        let mut primitive = Primitive::new(TopologyKind::Points, positions);
        primitive
            .morph_deltas
            .push(
                MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(vec![
                    [0., 0., 1.],
                    [-0., 0., 1.],
                    [0., 0., 1.],
                ]))),
            );
        let mut scene = scene_with(primitive);
        scene.meshes[0]
            .morph_targets
            .push(MorphTargetInfo::default());
        scene.meshes[0].default_morph_weights.push(0.);
        Pipeline::new()
            .with(ConvertSpace::wgpu())
            .with(UnifyAndJoinVertices)
            .run(&mut scene)
            .unwrap();
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 0, 1][..]));
        assert_eq!(primitive.positions.len(), 2);
    }
}

#[test]
fn sanitizing_directions_preserves_valid_rows_and_morphs() {
    let valid_normal = [1., 0., 0.];
    let valid_tangent = [0., 1., 0., -1.];
    let normal_delta = MorphDelta::Dense(vec![[0.25, 0., 0.]; 3]);
    let primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0., 0., 0.], [0., 1., 0.], [0., 0., 1.]]),
        );
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![valid_normal, [0.; 3], valid_normal],
        });
        primitive.tangents = Some(TangentAttribute {
            domain: AttributeDomain::Corner,
            values: vec![valid_tangent, [1., 0., 0., 0.], [f32::NAN, 0., 0., 1.]],
            basis: TangentBasis::MikkTSpace(0),
        });
        primitive.morph_deltas =
            vec![MorphTargetDeltas::default().with_normals(Some(normal_delta.clone()))];
        primitive
    };
    let mut scene = scene_with(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.);

    let warnings = Pipeline::new()
        .with(SanitizeInvalidData)
        .run(&mut scene)
        .unwrap();
    let primitive = &scene.meshes[0].primitives[0];
    let normals = primitive.normals.as_ref().unwrap();
    let tangents = primitive.tangents.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(normals.values, [valid_normal, [0., 1., 0.], valid_normal]);
    assert_eq!(tangents.values[0], valid_tangent);
    assert_eq!(tangents.values[1], [1., 0., 0., 1.]);
    let [tangent_x, tangent_y, tangent_z, sign] = tangents.values[2];
    let repaired = Vec3::new(tangent_x, tangent_y, tangent_z);
    assert!((repaired.length() - 1.).abs() < 1e-6);
    assert!(repaired.dot(Vec3::from(valid_normal)).abs() < 1e-6);
    assert_eq!(sign, 1.);
    assert_eq!(primitive.morph_deltas[0].normals, Some(normal_delta));
    assert_eq!(warnings.len(), 1);
}

#[test]
fn handedness_only_conversion_preserves_winding_while_scaling_and_flipping_uvs() {
    let mut scene = scene_with(polygon(vec![[0., 0., 0.], [100., 0., 0.], [0., 100., 0.]]));
    scene.space.unit_scale_to_meters = Some(0.01);
    scene.meshes[0].primitives[0]
        .texcoords
        .push(TexcoordChannel {
            name: None,
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec2(vec![[0., 0.25], [1., 0.25], [0., 0.75]]),
        });
    let destination = SceneSpace {
        handedness: Some(Handedness::LeftHanded),
        uv_origin: Some(UvOrigin::BottomLeft),
        ..SceneSpace::GLTF
    };
    Pipeline::new()
        .with(ConvertSpace::new(destination))
        .run(&mut scene)
        .unwrap();
    let p = &scene.meshes[0].primitives[0];
    assert_eq!(p.corner_count(), 3);
    assert_eq!([0, 1, 2].map(|corner| p.vertex_index(corner)), [0, 1, 2]);
    assert!((p.positions.get_f32(1)[0] + 1.0).abs() < 1e-6);
    assert_eq!(scene.space, destination);
    let TexcoordValues::Vec2(uv) = &p.texcoords[0].values else {
        panic!("expected 2D UVs")
    };
    assert_eq!(uv, &[[0., 0.75], [1., 0.75], [0., 0.25]]);
}

#[test]
fn converts_geometry_without_warning_about_visibility_animation() {
    let mut scene = scene_with(polygon(vec![[0.0; 3], [4.0, 0.0, 0.0], [0.0, 2.0, 0.0]]));
    scene.space.unit_scale_to_meters = Some(0.5);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();
    animate_visibility(&mut scene, node);
    scene.validate().unwrap();
    let animations = scene.animations.clone();

    let diagnostics = Pipeline::new()
        .with(ConvertSpace::gltf())
        .run(&mut scene)
        .unwrap();

    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(scene.space, SceneSpace::GLTF);
    let positions = &scene.meshes[0].primitives[0].positions;
    assert_eq!(
        positions.as_f32().unwrap(),
        &[[0.0; 3], [2.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(scene.animations, animations);
    scene.validate().unwrap();
}

#[test]
fn left_handed_targets_project_clockwise_and_keep_generated_frames_consistent() {
    let mut quad = polygon(vec![
        [-1., -1., 1.],
        [1., -1., 1.],
        [1., 1., 1.],
        [-1., 1., 1.],
    ]);
    quad.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Corner,
        values: TexcoordValues::Vec2(vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]),
    });
    let source = scene_with(quad);
    for target in [SceneSpace::DIRECTX, SceneSpace::UNITY, SceneSpace::UNREAL] {
        let front = target.front_axis.unwrap().as_vec3();
        let up = target.up_axis.unwrap().as_vec3();
        let eye = front * (10. / target.unit_scale_to_meters.unwrap() as f32);
        let camera_z = (Vec3::ZERO - eye).normalize_or_zero();
        let camera_x = up.cross(camera_z).normalize_or_zero();
        let camera_y = camera_z.cross(camera_x);
        let project = |point: Vec3| {
            let relative = point - eye;
            let depth = relative.dot(camera_z);
            assert!(depth > 0.);
            Vec2::new(
                relative.dot(camera_x) / depth,
                relative.dot(camera_y) / depth,
            )
        };

        let mut converted_first = source.clone();
        Pipeline::from_flags(
            PostProcessFlags::TRIANGULATE
                | PostProcessFlags::GENERATE_NORMALS
                | PostProcessFlags::GENERATE_TANGENTS,
        )
        .with_target_space(target)
        .run(&mut converted_first)
        .unwrap();
        let primitive = &converted_first.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(primitive.face_count(), 2);
        for face in 0..primitive.face_count() {
            let [first, second, third] = std::array::from_fn(|corner| {
                project(
                    primitive
                        .positions
                        .get_f32(primitive.vertex_index(face * 3 + corner))
                        .into(),
                )
            });
            let right = second - first;
            let left = third - first;
            assert!(right.x * left.y - right.y * left.x < 0., "{target:?}");
        }
        assert!(
            primitive
                .normals
                .as_ref()
                .unwrap()
                .values
                .iter()
                .all(|&value| Vec3::from(value) == front),
            "{target:?}"
        );
        assert!(
            primitive
                .tangents
                .as_ref()
                .unwrap()
                .values
                .iter()
                .all(|value| value[3] == 1.0),
            "{target:?}"
        );

        let mut generated_first = source.clone();
        Pipeline::new()
            .with(Triangulate)
            .with(GenerateNormals::default())
            .with(GenerateTangents::default())
            .with(ConvertSpace::new(target))
            .run(&mut generated_first)
            .unwrap();
        assert_eq!(
            *primitive, generated_first.meshes[0].primitives[0],
            "{target:?}"
        );
    }
}

#[test]
fn infacing_repair_preserves_an_outward_left_handed_shell() {
    let primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![
                [0., 0., 0.],
                [-1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
            ]),
        );
        primitive.indices = Some(vec![0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2]);
        primitive
    };
    let mut scene = scene_with(primitive.clone());
    scene.space = SceneSpace::DIRECTX;
    Pipeline::new()
        .with(FixInfacingNormals)
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.meshes[0].primitives[0], primitive);
}

#[test]
fn bone_weights_are_reduced_and_normalized() {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.; 3]; 2]));
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 6, 7],
        joints: vec![1, 1, 2, 3, 4, 5, 0],
        weights: vec![2., 5., 2., 6., 3., 4., 0.],
    });
    let mut scene = scene_with(primitive);
    let warnings = Pipeline::new()
        .with(LimitBoneWeights::default())
        .run(&mut scene)
        .unwrap();
    let influences = scene.meshes[0].primitives[0].influences.as_ref().unwrap();
    let (joints, weights) = influences.row(0).unwrap();
    assert_eq!(joints, &[1, 3, 5, 4]);
    assert_eq!(weights, &[0.35, 0.30, 0.20, 0.15]);
    assert_eq!(influences.row(1), Some((&[][..], &[][..])));
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].pass, "limit_bone_weights");
}

#[test]
fn zero_bone_weight_limit_is_invalid_even_for_empty_scenes() {
    let error = LimitBoneWeights::default()
        .with_max_weights(0)
        .run(&mut Scene::default(), &mut PassContext::default())
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
}

#[test]
fn explicit_target_uv_origin_takes_precedence_over_flip_uvs() {
    let flags = PostProcessFlags::CONVERT_SPACE | PostProcessFlags::FLIP_UVS;
    for (source, v) in [(SceneSpace::OPENGL, 0.75), (SceneSpace::GLTF, 0.25)] {
        let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
        primitive.texcoords.push(TexcoordChannel {
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.125, v]]),
            name: None,
        });
        for (pipeline, target_origin, target_v) in [
            (
                Pipeline::from_flags(flags).for_unity(),
                UvOrigin::BottomLeft,
                0.75,
            ),
            (Pipeline::from_flags(flags), UvOrigin::TopLeft, 0.25),
        ] {
            let mut scene = scene_with(primitive.clone());
            scene.space = source;
            let warnings = pipeline.run(&mut scene).unwrap();
            assert_eq!(scene.space.uv_origin, Some(target_origin));
            assert_eq!(
                scene.meshes[0].primitives[0].texcoords[0].values,
                TexcoordValues::Vec2(vec![[0.125, target_v]]),
            );
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0].pass, "flip_uvs");
        }
    }
}

#[test]
fn flip_uvs_remains_independent_without_an_explicit_target_uv_origin() {
    let flags = PostProcessFlags::FLIP_UVS;
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    primitive.texcoords.push(TexcoordChannel {
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.125, 0.25]]),
        name: None,
    });
    for pipeline in [
        Pipeline::from_flags(flags),
        Pipeline::from_flags(flags).with_target_space(SceneSpace {
            uv_origin: None,
            ..SceneSpace::UNITY
        }),
    ] {
        let mut scene = scene_with(primitive.clone());
        assert!(pipeline.run(&mut scene).unwrap().is_empty());
        assert_eq!(scene.space.uv_origin, Some(UvOrigin::BottomLeft));
        assert_eq!(
            scene.meshes[0].primitives[0].texcoords[0].values,
            TexcoordValues::Vec2(vec![[0.125, 0.75]]),
        );
    }
}

#[test]
fn reflecting_the_scene_keeps_an_unknown_tangent_payload() {
    let primitive = {
        let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
        primitive.tangents = Some(TangentAttribute {
            basis: TangentBasis::Unknown,
            domain: AttributeDomain::Vertex,
            values: vec![[1.0, 0.0, 0.0, 0.25]],
        });
        primitive
    };
    let mut scene = scene_with(primitive);
    Pipeline::new().for_directx().run(&mut scene).unwrap();
    assert_eq!(
        scene.meshes[0].primitives[0]
            .tangents
            .as_ref()
            .unwrap()
            .values,
        [[-1.0, 0.0, 0.0, 0.25]]
    );
}

#[test]
fn engine_builders_set_the_target_space() {
    type Engine = fn(Pipeline) -> Pipeline;
    let engines: [(Engine, SceneSpace); 7] = [
        (Pipeline::for_wgpu, SceneSpace::WGPU),
        (Pipeline::for_vulkan, SceneSpace::VULKAN),
        (Pipeline::for_opengl, SceneSpace::OPENGL),
        (Pipeline::for_directx, SceneSpace::DIRECTX),
        (Pipeline::for_unity, SceneSpace::UNITY),
        (Pipeline::for_unreal, SceneSpace::UNREAL),
        (Pipeline::for_blender, SceneSpace::BLENDER),
    ];
    for (configure, expected_space) in engines {
        let mut scene = scene_with(Primitive::new(
            TopologyKind::Points,
            vec![[1.0_f32, 2.0, 3.0]].into(),
        ));
        configure(Pipeline::new()).run(&mut scene).unwrap();
        assert_eq!(scene.space, expected_space);
    }
}

#[test]
fn tuned_presets_prepare_geometry_in_canonical_order() {
    let mut primitive = polygon(vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ]);
    primitive.indices = Some(vec![0, 1, 2, 0, 3, 1]);
    primitive.polygon_face_sizes = Some(vec![3, 3]);
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 3, 6, 9, 12],
        joints: [0, 1, 2].repeat(4),
        weights: [0.2, 0.5, 0.3].repeat(4),
    });
    primitive.texcoords.push(TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.0, -1.0]]),
    });
    for (pipeline, tangent_and_bounds, parts, smooth_crease) in [
        (Pipeline::realtime_fast().for_directx(), false, 1, false),
        (Pipeline::realtime_quality().for_unity(), true, 1, false),
        (
            Pipeline::max_quality()
                .for_unreal()
                .with_normal_angle(175_f32.to_radians())
                .with_max_bone_weights(2)
                .with_max_mesh_vertices(3),
            true,
            2,
            true,
        ),
    ] {
        let mut scene = scene_with(primitive.clone());
        pipeline.run(&mut scene).unwrap();
        assert_eq!(scene.meshes[0].primitives.len(), parts);
        let mut crease_normals = Vec::new();
        for result in &scene.meshes[0].primitives {
            assert_eq!(result.topology, TopologyKind::Triangles);
            assert_eq!(result.tangents.is_some(), tangent_and_bounds);
            assert_eq!(result.bounds.is_some(), tangent_and_bounds);
            let normals = result.normals.as_ref().unwrap();
            assert_eq!(normals.domain, AttributeDomain::Vertex);
            for corner in 0..result.corner_count() {
                let vertex = result.vertex_index(corner);
                if result.positions.get_f32(vertex) == [0.0; 3] {
                    crease_normals.push(Vec3::from(normals.values[vertex]));
                }
                let (joints, weights) = result.influences.as_ref().unwrap().row(vertex).unwrap();
                if smooth_crease {
                    assert_eq!(joints, [1, 2]);
                    assert_eq!(weights, [0.625, 0.375]);
                } else {
                    assert_eq!(joints, [0, 1, 2]);
                }
            }
        }
        assert_eq!(crease_normals.len(), 2);
        let dot = crease_normals[0].dot(crease_normals[1]);
        assert!((dot - if smooth_crease { 1.0 } else { 0.0 }).abs() < 1e-6);
    }
}

#[test]
fn invalid_pipeline_options_are_rejected_before_any_edits() {
    let scene = scene_with(polygon(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]));
    for (pipeline, expected) in [
        (
            Pipeline::realtime_fast()
                .for_unity()
                .with_normal_angle(f32::NAN),
            "normal smoothing angle",
        ),
        (
            Pipeline::realtime_fast()
                .for_unity()
                .with_max_bone_weights(0),
            "bone weight limit",
        ),
        (
            Pipeline::realtime_fast().for_unity().with_max_bones(0),
            "bone palette limit",
        ),
        (
            Pipeline::realtime_fast()
                .for_unity()
                .with_max_mesh_vertices(0),
            "mesh split limits",
        ),
    ] {
        let mut actual = scene.clone();
        let error = pipeline.run(&mut actual).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message.contains(expected))
        );
        assert_eq!(actual, scene, "{expected}");
    }
}

#[test]
fn invalid_space_mapping_is_rejected_before_winding_triangulation() {
    let scene = scene_with(polygon(vec![
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
    ]));
    let target = SceneSpace {
        front_face_winding: Some(FrontFaceWinding::Clockwise),
        ..scene.space
    };
    let pipeline =
        |space| Pipeline::from_flags(PostProcessFlags::TRIANGULATE).with_target_space(space);

    let mut converted = scene.clone();
    pipeline(target).run(&mut converted).unwrap();
    let primitive = &converted.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 2, 1, 0, 3, 2][..]));
    assert_eq!(converted.space, target);

    for (units, expected) in [
        (0.0, "unit scale must be positive and finite"),
        (
            f64::from_bits(1),
            "unit conversion ratio must be positive and finite",
        ),
    ] {
        let mut actual = scene.clone();
        let invalid_target = SceneSpace {
            unit_scale_to_meters: Some(units),
            ..target
        };
        let error = pipeline(invalid_target).run(&mut actual).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message) if message == expected)
        );
        assert_eq!(actual, scene, "{expected}");
    }
}

struct Rename;
impl PostProcessPass for Rename {
    fn name(&self) -> &'static str {
        "rename"
    }
    fn run(&self, scene: &mut Scene, _: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        scene.name = Some("custom".into());
        Ok(())
    }
}

#[test]
fn custom_passes_are_composable() {
    let mut scene = Scene::default();
    Pipeline::new().with(Rename).run(&mut scene).unwrap();
    assert_eq!(scene.name.as_deref(), Some("custom"));
    assert!(std::mem::size_of::<PostProcessError>() <= 24);
}

#[test]
fn strips_fans_and_concave_ngons_produce_the_expected_draw_counts() {
    let vertices = vec![
        [0., 0., 0.],
        [2., 0., 0.],
        [2., 2., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
    ];
    for (primitive, triangles) in [
        (polygon(vertices.clone()), 3),
        (
            Primitive::new(
                TopologyKind::TriangleStrip,
                Positions::F32(vertices.clone()),
            ),
            3,
        ),
        (
            Primitive::new(TopologyKind::TriangleFan, Positions::F32(vertices)),
            3,
        ),
    ] {
        let mut scene = scene_with(primitive);
        Pipeline::new().with(Triangulate).run(&mut scene).unwrap();
        assert_eq!(scene.meshes[0].primitives[0].corner_count(), triangles * 3);
    }
    let mut degenerate = scene_with(polygon(vec![[0.; 3]; 5]));
    let warnings = Pipeline::new()
        .with(Triangulate)
        .run(&mut degenerate)
        .unwrap();
    assert!(!warnings.is_empty());
    assert_eq!(degenerate.meshes[0].primitives[0].face_count(), 0);
}

#[test]
fn smoothing_honors_explicit_face_groups() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 0.],
            [0., 0., 1.],
            [1., 0., 0.],
        ]),
    );
    primitive.smoothing_groups = Some(vec![1, 2]);
    let mut scene = scene_with(primitive);
    let pass = GenerateNormals::new(NormalMode::Smooth {
        max_angle_radians: 2.0,
    });
    Pipeline::new().with(pass).run(&mut scene).unwrap();
    let normal = &scene.meshes[0].primitives[0]
        .normals
        .as_ref()
        .unwrap()
        .values;
    assert_eq!(normal[0], [0., 0., 1.]);
    assert_eq!(normal[3], [0., 1., 0.]);
}

#[test]
fn split_large_meshes_retains_all_draw_faces_under_u16_vertex_limit() {
    let vertices: Vec<_> = (0..65_538).map(|index| [index as f32, 0.0, 0.0]).collect();
    let mut scene = scene_with(Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vertices),
    ));
    Pipeline::new()
        .with(SplitLargeMeshes::default())
        .run(&mut scene)
        .unwrap();
    let chunks = &scene.meshes[0].primitives;
    assert_eq!(chunks.len(), 2);
    assert!(chunks.iter().all(|chunk| chunk.positions.len() <= 65_535));
    assert_eq!(
        chunks.iter().map(Primitive::corner_count).sum::<usize>(),
        65_538
    );
    assert_eq!(chunks[1].positions.get_f32(0), [65_535.0, 0.0, 0.0]);
}

#[test]
fn vertex_cache_reorder_improves_reuse_and_keeps_triangle_values() {
    let side = 16u32;
    let vertices = (0..side * side)
        .map(|i| [(i % side) as f32, (i / side) as f32, 0.0])
        .collect();
    let mut p = Primitive::new(TopologyKind::Triangles, Positions::F32(vertices));
    let cells = (side - 1).pow(2);
    p.indices = Some(
        (0..cells)
            .flat_map(|cell| {
                let cell = cell * 59 % cells;
                let base = cell / (side - 1) * side + cell % (side - 1);
                [
                    base,
                    base + 1,
                    base + side,
                    base + 1,
                    base + side + 1,
                    base + side,
                ]
            })
            .collect(),
    );
    fn misses(primitive: &Primitive) -> usize {
        let mut miss = 0;
        let mut cache = Vec::new();
        for &index in primitive.indices.as_ref().unwrap() {
            if let Some(pos) = cache.iter().position(|&cached| cached == index) {
                cache.remove(pos);
            } else {
                miss += 1;
            }
            cache.insert(0, index);
            cache.truncate(16);
        }
        miss
    }
    fn sorted_triangles(primitive: &Primitive) -> Vec<[[u32; 3]; 3]> {
        let mut triangles: Vec<_> = (0..primitive.face_count())
            .map(|face| {
                std::array::from_fn(|corner| {
                    primitive
                        .positions
                        .get_f32(primitive.vertex_index(face * 3 + corner))
                        .map(f32::to_bits)
                })
            })
            .collect();
        triangles.sort_unstable();
        triangles
    }
    let before = (misses(&p), sorted_triangles(&p));
    let mut scene = scene_with(p);
    Pipeline::new()
        .with(OptimizeVertexCache)
        .run(&mut scene)
        .unwrap();
    let prepared = &scene.meshes[0].primitives[0];
    assert_eq!(sorted_triangles(prepared), before.1);
    assert!(misses(prepared) < before.0);
}

#[test]
fn static_pretransform_preserves_placed_geometry_bounds() {
    let mut scene = scene_with(Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]),
    ));
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: [3., 7., 9.].into(),
            rotation: Quat::IDENTITY,
            scale: [2., 2., 2.].into(),
        };
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene.roots.push(NodeId(0));
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
        instance.skin = None;
        instance.morph_weights = None;
        instance.instance_transforms = None;
        instance.metadata = MetadataMap::new();
        instance
    });
    let bounds = scene.compute_bounds();
    Pipeline::new()
        .with(PreTransformVertices)
        .with(GenerateBounds)
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.compute_bounds(), bounds);
    let instance = &scene.mesh_instances[0];
    assert_eq!(
        scene.compute_world_transforms()[instance.node.index()],
        Mat4::IDENTITY
    );
    let baked = &scene[instance.mesh].primitives[0];
    assert_eq!(baked.positions.get_f32(1), [5., 7., 9.]);
    assert_eq!(baked.bounds, bounds);
}

#[test]
fn static_pretransform_clears_source_index_only_when_a_mesh_splits() {
    for (translations, expected) in [
        ([0.0, 1.0], &[None, None][..]),
        ([1.0, 2.0], &[None, None][..]),
        ([1.0, 1.0], &[Some(7)][..]),
    ] {
        let mut scene = scene_with(Primitive::new(
            TopologyKind::Points,
            vec![[0.0_f32; 3]].into(),
        ));
        scene.meshes[0].source_index = Some(7);
        for translation in translations {
            let mut node = Node::new();
            node.transform = AuthoredTransform::Trs {
                translation: [translation, 0.0, 0.0].into(),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            };
            let node = scene.add_root_node(node);
            scene.add_mesh_instance(node, MeshId(0)).unwrap();
        }
        let bounds = scene.compute_bounds();
        Pipeline::new()
            .with(PreTransformVertices)
            .run(&mut scene)
            .unwrap();
        assert_eq!(scene.compute_bounds(), bounds);
        assert!(
            scene
                .meshes
                .iter()
                .map(|mesh| mesh.source_index)
                .eq(expected.iter().copied())
        );
    }
}

#[test]
fn space_conversion_preserves_instanced_placements() {
    let mut scene = scene_with(Primitive::new(
        TopologyKind::Points,
        Positions::F32(vec![[1.0, 2.0, 3.0]]),
    ));
    scene.roots.push(NodeId(0));
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: [3.0, 2.0, 7.0].into(),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
        instance.skin = None;
        instance.morph_weights = None;
        instance.instance_transforms = Some(vec![
            AuthoredTransform::Trs {
                translation: [2.0, 4.0, 6.0].into(),
                rotation: Quat::IDENTITY,
                scale: [2.0, 3.0, 4.0].into(),
            },
            AuthoredTransform::Matrix(Mat4::from_trs(
                [5.0, 7.0, 11.0].into(),
                Quat::IDENTITY,
                Vec3::ONE,
            )),
        ]);
        instance.metadata = MetadataMap::new();
        instance
    });
    assert_eq!(
        scene.compute_bounds(),
        Aabb::try_from_f64_extrema([7.0, 11.0, 21.0], [9.0, 12.0, 25.0])
    );
    Pipeline::new()
        .with(ConvertSpace::unreal())
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        scene.compute_bounds(),
        Aabb::try_from_f64_extrema([2100.0, -900.0, 1100.0], [2500.0, -700.0, 1200.0])
    );
    let converted = scene.clone();
    Pipeline::new()
        .with(PreTransformVertices)
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, converted);
}

#[test]
fn static_pretransform_omits_unrepresentable_bounds_without_losing_f64_positions() {
    let mut scene = scene_with({
        let mut primitive = Primitive::new(
            TopologyKind::Points,
            Positions::F64(vec![[0.; 3], [1e38, 0., 0.]]),
        );
        primitive.bounds = Aabb::try_from_f64_extrema([0.; 3], [1e38, 0., 0.]);
        primitive
    });
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: [10.; 3].into(),
        };
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene.roots.push(NodeId(0));
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
        instance.skin = None;
        instance.morph_weights = None;
        instance.instance_transforms = None;
        instance.metadata = MetadataMap::new();
        instance
    });

    scene.validate().unwrap();
    Pipeline::new()
        .with(PreTransformVertices)
        .run(&mut scene)
        .unwrap();
    let baked = &scene[scene.mesh_instances[0].mesh].primitives[0];
    assert_eq!(baked.bounds, None);
    assert_eq!(
        baked.positions,
        Positions::F64(vec![[0.; 3], [1e38 * 10., 0., 0.]])
    );
}

#[test]
fn unit_conversion_updates_inverse_binds_and_cubic_derivatives() {
    let mut scene = Scene {
        space: SceneSpace {
            unit_scale_to_meters: Some(0.01),
            ..SceneSpace::GLTF
        },
        ..Default::default()
    };
    scene.nodes.push({
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: [100.0, 0.0, 0.0].into(),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        node.cameras = vec![CameraId(0)];
        node.lights = vec![LightId(0)];
        node
    });
    scene.roots.push(NodeId(0));
    scene.skins.push(Skin::new(
        vec![NodeId(0)],
        vec![Mat4::from_trs(
            [-200.0, 0.0, 0.0].into(),
            Quat::IDENTITY,
            Vec3::ONE,
        )],
    ));
    scene
        .cameras
        .push(Camera::new(CameraProjection::Perspective {
            yfov: 1.0,
            aspect_ratio: None,
            znear: 10.0,
            zfar: Some(800.0),
        }));
    scene.lights.push(Light::new(
        LightKind::Point { range: Some(450.0) },
        [0.0, 0.0, 1.0],
        3.0,
    ));
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![{
            let mut channel = AnimationChannel::new(
                AnimationTarget::NodeTranslation(NodeId(0)),
                AnimationInterpolation::CubicSpline,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![
                    [200.0, 0.0, 0.0],
                    [100.0, 0.0, 0.0],
                    [300.0, 0.0, 0.0],
                    [300.0, 0.0, 0.0],
                    [200.0, 0.0, 0.0],
                    [400.0, 0.0, 0.0],
                ]),
            );
            channel.extrapolation = AnimationExtrapolation::Clamp;
            channel
        }],
    ));
    Pipeline::new()
        .with(ConvertSpace::gltf())
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        scene.nodes[0]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        [1.0, 0.0, 0.0].into()
    );
    assert_eq!(
        scene.skins[0].inverse_bind_matrices[0].transform_point3(Vec3::ZERO),
        [-2.0, 0.0, 0.0].into()
    );
    assert_eq!(
        scene.animations[0].channels[0].values,
        AnimationValues::Vec3(vec![
            [2.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [4.0, 0.0, 0.0]
        ])
    );
    assert!(
        matches!(scene.cameras[0].projection, CameraProjection::Perspective { znear, zfar: Some(8.0), .. } if (znear - 0.1).abs() < 1e-6)
    );
    assert_eq!(scene.lights[0].kind, LightKind::Point { range: Some(4.5) });
    assert_eq!(scene.lights[0].color, [0.0, 0.0, 1.0]);
    assert_eq!(scene.lights[0].intensity, 3.0);
}

#[test]
fn cancellation_stops_before_editing_and_generated_bounds_enclose_f64_positions() {
    let precise = 1.0 + f64::from(f32::EPSILON) / 8.0;
    let p = Primitive::new(
        TopologyKind::Points,
        Positions::F64(vec![[precise, 0.0, 0.0]]),
    );
    let mut scene = scene_with(p);
    let cancelled = baozi_core::CancellationToken::new();
    cancelled.cancel();
    let mut context = PassContext::new().with_cancellation(cancelled.clone());
    let pipeline = Pipeline::new().with(GenerateBounds).with(Rename);
    let before = scene.clone();
    let error = pipeline.run_with(&mut scene, &mut context).unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, before);
    pipeline.run(&mut scene).unwrap();
    let bounds = scene.meshes[0].primitives[0].bounds.unwrap();
    assert!(f64::from(bounds.min.x) <= precise);
    assert!(f64::from(bounds.max.x) >= precise);
}

#[test]
fn optical_local_frames_follow_the_scene_basis() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        cameras: vec![Camera::default()],
        lights: vec![Light::default()],
        ..Default::default()
    };
    Pipeline::new()
        .with(ConvertSpace::wgpu())
        .run(&mut scene)
        .unwrap();
    let axes = scene.cameras[0].local_axes;
    assert_eq!(scene.lights[0].local_axes, axes);
    assert_eq!(axes.up, Axis::PosY);
    assert_eq!(axes.forward, Axis::PosZ);
    assert_eq!(axes.right, Axis::NegX);
}
