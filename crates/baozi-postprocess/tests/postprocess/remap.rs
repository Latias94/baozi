use baozi_core::*;
use baozi_postprocess::util::{
    references::{VrmProjectionRemap, remap_vrm_projection},
    remap::{Rows, VertexMap, VertexOrder, replace_corner_face_attributes},
    topology::replace_faces,
};
use baozi_postprocess::{
    GenerateNormals, NormalMode, PassContext, Pipeline, PostProcessErrorKind, Triangulate,
    UnifyAndJoinVertices,
};

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    Scene {
        meshes: vec![LogicalMesh::new(primitives)],
        space: SceneSpace::GLTF,
        ..Default::default()
    }
}

#[test]
fn public_remaps_reject_malformed_selections_and_face_layouts() {
    let original = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    let mut primitive = original.clone();
    let corners = [0, 1, 2];
    assert!(
        replace_faces(
            &mut primitive,
            TopologyKind::Polygons,
            Some(vec![4]),
            &corners,
            Rows::range(0..1),
            None
        )
        .is_err()
    );
    assert!(
        replace_faces(
            &mut primitive,
            TopologyKind::Triangles,
            None,
            &corners,
            Rows::range(0..0),
            None
        )
        .is_err()
    );
    assert!(
        replace_corner_face_attributes(&mut primitive, &corners, Rows::Contiguous(1, 0), None)
            .is_err()
    );
    assert_eq!(primitive, original);

    let overflow = Rows::TriangleCorners(&[usize::MAX]);
    assert_eq!(overflow.iter().next(), Some(usize::MAX));
    let bad_corners = VertexMap::Separate {
        vertices: &corners,
        corners: overflow,
    };
    assert!(
        bad_corners
            .remap(&primitive, Rows::range(0..1), None)
            .is_err()
    );
    let valid_rows = VertexMap::Separate {
        vertices: &corners,
        corners: Rows::Mapped(&corners),
    };
    assert!(
        valid_rows
            .remap(&primitive, Rows::Mapped(&[1]), None)
            .is_err()
    );
    assert!(
        valid_rows
            .remap(&primitive, Rows::range(0..1), Some(vec![0, 1, 3]))
            .is_err()
    );
    assert_eq!(
        valid_rows
            .remap(&primitive, Rows::range(0..1), None)
            .unwrap(),
        original
    );
}

#[test]
fn vertex_remap_with_context_preserves_deformation_rows_and_honors_cancellation() {
    let mut source = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]; 3]));
    source.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 1.0]; 3],
    });
    source.influences = Some(InfluenceRows::new(
        vec![0, 1, 1, 3],
        vec![0, 1, 2],
        vec![1.0, 0.25, 0.75],
    ));
    source.morph_deltas = vec![MorphTargetDeltas {
        positions: Some(MorphDelta::Dense(vec![[1.0; 3], [2.0; 3], [3.0; 3]])),
        normals: Some(MorphDelta::Sparse {
            indices: vec![1, 2],
            values: vec![[5.0; 3], [6.0; 3]],
        }),
        tangents: None,
    }];
    let vertices = [2, 0, 2, 1];
    let rows = Rows::Mapped(&vertices);
    let map = VertexMap::Separate {
        vertices: &vertices,
        corners: rows,
    };
    let token = CancellationToken::new();
    let context = PassContext::default().with_cancellation(token.clone());

    let output = map
        .remap_with_context(&source, rows, None, Some(&context))
        .unwrap();
    assert_eq!(output, map.remap(&source, rows, None).unwrap());
    assert_eq!(
        output.influences,
        Some(InfluenceRows::new(
            vec![0, 2, 3, 5, 5],
            vec![1, 2, 0, 1, 2],
            vec![0.25, 0.75, 1.0, 0.25, 0.75],
        ))
    );
    assert_eq!(
        output.morph_deltas,
        [MorphTargetDeltas {
            positions: Some(MorphDelta::Dense(vec![
                [3.0; 3], [1.0; 3], [3.0; 3], [2.0; 3]
            ])),
            normals: Some(MorphDelta::Sparse {
                indices: vec![0, 2, 3],
                values: vec![[6.0; 3], [6.0; 3], [5.0; 3]],
            }),
            tangents: None,
        }]
    );

    token.cancel();
    let error = map
        .remap_with_context(&source, rows, None, Some(&context))
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
}

#[test]
fn vrm_projection_remaps_only_the_selected_arena() {
    let initial = MetadataValue::Map(MetadataMap::from([
        ("moved".into(), MetadataValue::Uint(1)),
        ("removed".into(), MetadataValue::Uint(0)),
        ("out_of_range".into(), MetadataValue::Uint(u64::MAX)),
        ("raw".into(), MetadataValue::String("opaque".into())),
    ]));
    let projection: MetadataMap = ["nodes", "materials", "images", "other"]
        .into_iter()
        .map(|arena| (arena.into(), initial.clone()))
        .collect();
    let metadata_with = |projection| {
        MetadataMap::from([(
            "vrm".into(),
            MetadataValue::Map(MetadataMap::from([(
                "projection".into(),
                MetadataValue::Map(projection),
            )])),
        )])
    };
    for (arena, remap) in [
        ("nodes", VrmProjectionRemap::Nodes(&[None, Some(NodeId(2))])),
        (
            "materials",
            VrmProjectionRemap::Materials(&[None, Some(MaterialId(2))]),
        ),
        (
            "images",
            VrmProjectionRemap::Images(&[None, Some(ImageId(2))]),
        ),
    ] {
        let mut metadata = metadata_with(projection.clone());
        remap_vrm_projection(&mut metadata, remap);
        let mut expected = projection.clone();
        expected.insert(
            arena.into(),
            MetadataValue::Map(MetadataMap::from([
                ("moved".into(), MetadataValue::Uint(2)),
                ("raw".into(), MetadataValue::String("opaque".into())),
            ])),
        );
        assert_eq!(metadata, metadata_with(expected));
    }
}

#[test]
fn vertex_order_reuses_released_slots_and_checks_source_bounds() {
    let mut order = VertexOrder::new(3).unwrap();
    assert_eq!(order.index(2).unwrap(), 0);
    assert_eq!(order.index(2).unwrap(), 0);
    assert_eq!(order.index(1).unwrap(), 1);
    order.truncate(usize::MAX);
    assert_eq!(order.vertices(), &[2, 1]);
    assert!(order.index(3).is_err());
    order.truncate(1);
    assert_eq!(order.index(0).unwrap(), 1);
    assert_eq!(order.index(1).unwrap(), 2);
    assert_eq!(order.vertices(), &[2, 0, 1]);
}

#[test]
fn concave_quad_splits_from_its_reflex_corner_with_either_winding() {
    let points = [
        [-2.0, -2.0, 0.0],
        [2.0, -2.0, 0.0],
        [-1.0, -1.0, 0.0],
        [-2.0, 2.0, 0.0],
    ];
    for scale in [f64::from_bits(1), 1.0, f64::MAX / 2.0] {
        for (ring, triangles) in [
            ([0, 1, 2, 3], [2, 3, 0, 2, 0, 1]),
            ([0, 3, 2, 1], [2, 1, 0, 2, 0, 3]),
        ] {
            for rotation in 0..ring.len() {
                let mut ring = ring;
                ring.rotate_left(rotation);
                let mut scene = scene_with(vec![{
                    let mut primitive = Primitive::new(
                        TopologyKind::Polygons,
                        Positions::F64(
                            points
                                .map(|point| point.map(|value| value * scale))
                                .to_vec(),
                        ),
                    );
                    primitive.indices = Some(ring.to_vec());
                    primitive.polygon_face_sizes = Some(vec![4]);
                    primitive
                }]);

                let diagnostics = Pipeline::new().with(Triangulate).run(&mut scene).unwrap();
                assert!(diagnostics.is_empty());
                assert_eq!(
                    scene.meshes[0].primitives[0].indices.as_deref(),
                    Some(triangles.as_slice()),
                    "scale {scale:e}, ring {ring:?}"
                );
                scene.validate().unwrap();
            }
        }
    }
}

#[test]
fn strip_lowering_and_vertex_unification_remap_attributes_by_domain() {
    use AttributeDomain::{Corner, Face, Vertex};

    let tiny = f64::from_bits(1);
    let positions = [
        [0.0, -0.0, 0.0],
        [1.0, 0.0, tiny],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let corner_uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
    let vertex_uvs = [[0.0; 3], [1.0; 3], [2.0; 3], [3.0; 3]];
    let face_colors = [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
    let custom_rows = [[7, u32::MAX], [8, 0], [9, 1], [10, 2]];
    let primitive = {
        let mut primitive = Primitive::new(
            TopologyKind::TriangleStrip,
            Positions::F64(positions.to_vec()),
        );
        primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(0))];
        primitive.indices = Some(vec![2, 0, 1, 3]);
        primitive.tangents = Some(TangentAttribute {
            domain: Vertex,
            basis: TangentBasis::SignInW,
            values: vec![[1.0, 0.0, 0.0, -1.0]; 4],
        });
        primitive.texcoords = vec![
            TexcoordChannel {
                name: Some("vertices".into()),
                domain: Vertex,
                values: TexcoordValues::Vec3(vertex_uvs.to_vec()),
            },
            TexcoordChannel {
                name: Some("corners".into()),
                domain: Corner,
                values: TexcoordValues::Vec2(corner_uvs.to_vec()),
            },
        ];
        primitive.colors = vec![ColorChannel {
            name: Some("faces".into()),
            domain: Face,
            color_space: ColorInterpretation::SrgbColor,
            values: face_colors.to_vec(),
        }];
        primitive.smoothing_groups = Some(vec![4, 8]);
        primitive.custom_attributes = vec![CustomAttribute {
            name: "corner-pair".into(),
            domain: Corner,
            data: CustomAttributeData::U32(custom_rows.concat()),
            lanes: 2,
        }];
        primitive
    };
    let mut scene = scene_with(vec![primitive.clone()]);
    scene.material_variants.push(MaterialVariant::default());
    scene.materials.push(Material::default());
    let triangulate = Pipeline::new().with(Triangulate);

    let mut malformed = scene.clone();
    malformed.meshes[0].primitives[0].colors[0].values.pop();
    let before = malformed.clone();
    assert!(triangulate.run(&mut malformed).is_err());
    assert_eq!(malformed, before);

    triangulate.run(&mut scene).unwrap();
    let lowered = &scene.meshes[0].primitives[0];
    let corners = [0, 1, 2, 2, 1, 3];
    assert_eq!(lowered.material_variants, primitive.material_variants);
    assert_eq!(lowered.tangents, primitive.tangents);
    assert_eq!(lowered.colors, primitive.colors);
    assert_eq!(lowered.smoothing_groups, primitive.smoothing_groups);
    assert_eq!(lowered.texcoords[0], primitive.texcoords[0]);
    assert_eq!(
        lowered.texcoords[1].values,
        TexcoordValues::Vec2(corners.map(|row| corner_uvs[row]).to_vec())
    );
    assert_eq!(
        lowered.custom_attributes[0].data,
        CustomAttributeData::U32(corners.map(|row| custom_rows[row]).concat())
    );
    let lowered = lowered.clone();

    Pipeline::new()
        .with(UnifyAndJoinVertices)
        .run(&mut scene)
        .unwrap();
    let joined = &scene.meshes[0].primitives[0];
    assert_eq!(joined.material_variants, primitive.material_variants);
    assert_eq!(
        joined.indices.as_deref(),
        Some([0, 1, 2, 3, 4, 5].as_slice())
    );
    let source_vertices = [2, 0, 1, 1, 0, 3];
    assert_eq!(
        joined
            .positions
            .as_f64()
            .unwrap()
            .iter()
            .map(|point| point.map(f64::to_bits))
            .collect::<Vec<_>>(),
        source_vertices.map(|row| positions[row].map(f64::to_bits)),
    );
    assert_eq!(
        joined.texcoords[0],
        TexcoordChannel {
            values: TexcoordValues::Vec3(source_vertices.map(|row| vertex_uvs[row]).to_vec()),
            ..primitive.texcoords[0].clone()
        }
    );
    assert_eq!(
        joined.texcoords[1],
        TexcoordChannel {
            domain: Vertex,
            ..lowered.texcoords[1].clone()
        }
    );
    assert_eq!(
        joined.custom_attributes[0],
        CustomAttribute {
            domain: Vertex,
            ..lowered.custom_attributes[0].clone()
        }
    );
    assert_eq!(
        joined.colors[0],
        ColorChannel {
            domain: Vertex,
            values: face_colors
                .into_iter()
                .flat_map(|color| [color; 3])
                .collect(),
            ..primitive.colors[0].clone()
        }
    );
    assert_eq!(
        joined.tangents.as_ref().unwrap().basis,
        TangentBasis::SignInW
    );
    assert_eq!(joined.smoothing_groups, Some(vec![4, 8]));
    scene.validate().unwrap();
}

#[test]
fn normal_overwrite_preserves_the_vertex_basis_for_morph_deltas() {
    let triangle = |second, third| {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            Positions::F32(vec![[0.0; 3], second, third]),
        );
        primitive.smoothing_groups = Some(vec![1]);
        primitive.morph_deltas = vec![MorphTargetDeltas::default()];
        primitive
    };
    let mut authored = triangle([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    authored.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 1.0]; 3],
    });
    authored.morph_deltas[0].normals = Some(MorphDelta::Sparse {
        indices: vec![1],
        values: vec![[0.0, 1.0, -1.0]],
    });
    let mut untagged = triangle([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    untagged.smoothing_groups = None;
    for mode in [
        NormalMode::Flat,
        NormalMode::Smooth {
            max_angle_radians: std::f32::consts::PI,
        },
    ] {
        let mut scene = scene_with(vec![
            authored.clone(),
            triangle([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            triangle([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            untagged.clone(),
        ]);
        scene.meshes[0]
            .morph_targets
            .push(MorphTargetInfo::default());
        scene.meshes[0].default_morph_weights.push(0.0);
        scene.validate().unwrap();

        let diagnostics = Pipeline::new()
            .with(GenerateNormals {
                mode,
                overwrite: true,
            })
            .run(&mut scene)
            .unwrap();
        scene.validate().unwrap();
        let primitives = &scene.meshes[0].primitives;
        assert_eq!(primitives[0], authored);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].pass, "generate_normals");
        assert!(diagnostics[0].message.contains("morph"));
        let first = primitives[1].normals.as_ref().unwrap();
        let second = primitives[2].normals.as_ref().unwrap();
        assert_eq!(
            primitives[3].normals.as_ref().unwrap().values[0],
            [1.0, 0.0, 0.0]
        );
        if matches!(mode, NormalMode::Smooth { .. }) {
            let direction = first.values[0];
            assert_eq!(first.domain, AttributeDomain::Corner);
            assert_eq!(direction, second.values[0]);
            assert!(direction[0] == 0.0 && direction[1] > 0.0 && direction[2] > 0.0);
        } else {
            assert_eq!(first.domain, AttributeDomain::Face);
            assert_eq!(first.values, [[0.0, 0.0, 1.0]]);
            assert_eq!(second.values, [[0.0, 1.0, 0.0]]);
        }
    }
}
