use baozi_core::*;
use baozi_postprocess::*;

fn scene_with(primitive: Primitive) -> Scene {
    Scene {
        meshes: vec![LogicalMesh {
            primitives: vec![primitive],
            ..Default::default()
        }],
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

fn polygon(positions: Vec<[f32; 3]>) -> Primitive {
    let count = positions.len() as u32;
    Primitive {
        polygon_face_sizes: Some(vec![count]),
        ..Primitive::new(TopologyKind::Polygons, Positions::F32(positions))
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
    let mut primitive = Primitive {
        tangents: Some(TangentAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 1.0, 0.0, 1.0]; 3],
            basis: TangentBasis::SignInW,
        }),
        normals: Some(TypedAttribute {
            domain: AttributeDomain::Vertex,
            values: vec![[0.0, 0.0, 1.0]; 3],
        }),
        texcoords: vec![TexcoordChannel {
            domain: AttributeDomain::Vertex,
            name: None,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }],
        ..Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        )
    };
    primitive.morph_deltas.push(MorphTargetDeltas {
        normals: Some(MorphDelta::Dense(vec![[0.0, 1.0, -1.0]; 3])),
        ..Default::default()
    });
    let mut scene = scene_with(primitive);
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);
    let original = scene.clone();
    let warnings = Pipeline::new()
        .with(GenerateTangents {
            overwrite: true,
            ..Default::default()
        })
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
    assert_eq!(tangent.basis, TangentBasis::MikkTSpace);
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
    primitive.morph_deltas.push(MorphTargetDeltas {
        positions: Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[0., 0., 2.]],
        }),
        ..Default::default()
    });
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
fn space_conversion_scales_and_reflects_without_losing_corner_order() {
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
    assert!((p.positions.get_f32(1)[0].abs() - 1.0).abs() < 1e-6);
    assert_eq!(scene.space, destination);
    let TexcoordValues::Vec2(uv) = &p.texcoords[0].values else {
        panic!("expected 2D UVs")
    };
    assert_eq!(
        uv[p.indices
            .as_ref()
            .unwrap()
            .iter()
            .position(|&i| i == 0)
            .unwrap()][1],
        0.75
    );
}

#[test]
fn bone_weights_are_reduced_and_normalized() {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.; 3]]));
    primitive.influences = Some(InfluenceRows {
        offsets: vec![0, 6],
        joints: (0..6).collect(),
        weights: vec![1., 5., 2., 6., 3., 4.],
    });
    let mut scene = scene_with(primitive);
    Pipeline::new()
        .with(LimitBoneWeights::default())
        .run(&mut scene)
        .unwrap();
    let (joints, weights) = scene.meshes[0].primitives[0]
        .influences
        .as_ref()
        .unwrap()
        .row(0)
        .unwrap();
    assert_eq!(joints, &[3, 1, 5, 4]);
    assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-6);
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
    scene.nodes.push(Node {
        transform: AuthoredTransform::Trs {
            translation: [3., 7., 9.].into(),
            rotation: Quat::IDENTITY,
            scale: [2., 2., 2.].into(),
        },
        mesh_instances: vec![MeshInstanceId(0)],
        ..Default::default()
    });
    scene.roots.push(NodeId(0));
    scene.mesh_instances.push(MeshInstance {
        node: NodeId(0),
        mesh: MeshId(0),
        skin: None,
        morph_weights: None,
        metadata: MetadataMap::new(),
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
fn unit_conversion_updates_inverse_binds_and_cubic_derivatives() {
    let mut scene = Scene {
        space: SceneSpace {
            unit_scale_to_meters: Some(0.01),
            ..SceneSpace::GLTF
        },
        ..Default::default()
    };
    scene.nodes.push(Node {
        transform: AuthoredTransform::Trs {
            translation: [100.0, 0.0, 0.0].into(),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        },
        cameras: vec![CameraId(0)],
        lights: vec![LightId(0)],
        ..Default::default()
    });
    scene.roots.push(NodeId(0));
    scene.skins.push(Skin {
        joints: vec![NodeId(0)],
        inverse_bind_matrices: vec![Mat4::from_trs(
            [-200.0, 0.0, 0.0].into(),
            Quat::IDENTITY,
            Vec3::ONE,
        )],
        ..Default::default()
    });
    scene.cameras.push(Camera {
        projection: CameraProjection::Perspective {
            yfov: 1.0,
            aspect_ratio: None,
            znear: 10.0,
            zfar: Some(800.0),
        },
        ..Default::default()
    });
    scene.lights.push(Light {
        kind: LightKind::Point { range: Some(450.0) },
        color: [0.0, 0.0, 1.0],
        intensity: 3.0,
        ..Default::default()
    });
    scene.animations.push(AnimationClip {
        duration: 1.0,
        channels: vec![AnimationChannel {
            target: AnimationTarget::NodeTranslation(NodeId(0)),
            interpolation: AnimationInterpolation::CubicSpline,
            extrapolation: AnimationExtrapolation::Clamp,
            timestamps: vec![0.0, 1.0],
            values: AnimationValues::Vec3(vec![
                [200.0, 0.0, 0.0],
                [100.0, 0.0, 0.0],
                [300.0, 0.0, 0.0],
                [300.0, 0.0, 0.0],
                [200.0, 0.0, 0.0],
                [400.0, 0.0, 0.0],
            ]),
        }],
        ..Default::default()
    });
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
    use std::sync::atomic::AtomicBool;
    let precise = 1.0 + f64::from(f32::EPSILON) / 8.0;
    let p = Primitive::new(
        TopologyKind::Points,
        Positions::F64(vec![[precise, 0.0, 0.0]]),
    );
    let mut scene = scene_with(p);
    let cancelled = AtomicBool::new(true);
    let mut context = PassContext::new(Some(&cancelled));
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
