use baozi_core::{
    AttributeDomain, CustomAttribute, CustomAttributeData, GeometryRoleFlags, Image, ImageData,
    LogicalMesh, Material, MaterialId, MaterialVariant, MorphDelta, MorphTargetDeltas,
    MorphTargetInfo, Node, Positions, Primitive, Scene, SceneSpace, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    TypedAttribute, UvOrigin,
};
use baozi_postprocess::{
    FixInfacingNormals, GenerateBakedTextureTangents, GenerateNormals, GenerateTangents,
    NormalMode, PassContext, Pipeline, PostProcessBudget, PostProcessDiagnosticSubject,
    PostProcessErrorKind, PostProcessPass, Severity,
};

fn framed_triangle() -> Scene {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]]),
    );
    let domain = AttributeDomain::Vertex;
    primitive.normals = Some(TypedAttribute::new(domain, vec![[0., 1., 0.]; 3]));
    primitive.tangents = Some(TangentAttribute::new(
        domain,
        vec![[0., 0., 1., -1.]; 3],
        TangentBasis::SignInW,
    ));
    primitive.bitangents = Some(TypedAttribute::new(domain, vec![[-1., 0., 0.]; 3]));
    primitive.texcoords.push(TexcoordChannel::new(
        domain,
        TexcoordValues::Vec2(vec![[0., 0.], [1., 0.], [0., 1.]]),
    ));
    Scene {
        meshes: vec![LogicalMesh::new(vec![primitive])],
        space: SceneSpace::GLTF,
        ..Scene::default()
    }
}

fn degenerate_uv_scene() -> Scene {
    let mut scene = framed_triangle();
    let draw = &mut scene.meshes[0].primitives[0];
    draw.tangents = None;
    draw.bitangents = None;
    draw.texcoords[0].values = TexcoordValues::Vec2(vec![[0.0; 2]; 3]);
    scene
}

#[test]
fn collider_only_meshes_keep_their_frames_without_reporting_fallbacks() {
    let mut scene = degenerate_uv_scene();
    let original = scene.meshes[0].clone();
    let collider = baozi_core::MeshId(0);
    let shared = scene.add_mesh(original.clone());
    let unplaced = scene.add_mesh(original.clone());
    let root = scene.add_root_node(Node::new());
    for mesh in [collider, shared] {
        let instance = scene.add_mesh_instance(root, mesh).unwrap();
        scene[instance].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
    }
    let instance = scene.add_mesh_instance(root, shared).unwrap();
    scene[instance].collision_role = GeometryRoleFlags::VISUAL;

    for budget in [
        PostProcessBudget::default(),
        PostProcessBudget {
            max_memory_bytes: 32_768,
            ..Default::default()
        },
    ] {
        let mut scene = scene.clone();
        let mut context = PassContext::new().with_budget(budget);
        let stats = GenerateTangents::default()
            .run_with_stats(&mut scene, &mut context)
            .unwrap();

        assert_eq!(scene[collider], original);
        assert_eq!(stats.primitives_unchanged, 1);
        assert_eq!(stats.primitives_updated, 2);
        assert!(scene[shared].primitives[0].tangents.is_some());
        assert!(scene[unplaced].primitives[0].tangents.is_some());
        assert_eq!(
            context
                .diagnostics()
                .iter()
                .map(|d| d.subject)
                .collect::<Vec<_>>(),
            [
                Some(PostProcessDiagnosticSubject::Primitive {
                    mesh: shared.index(),
                    primitive: 0
                }),
                Some(PostProcessDiagnosticSubject::Primitive {
                    mesh: unplaced.index(),
                    primitive: 0
                }),
            ]
        );
    }
}

#[test]
fn baked_texture_tangents_report_fallbacks_only_for_tangent_maps_or_zero_normals() {
    let mut scene = degenerate_uv_scene();
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "map.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let [base_color, normal, clearcoat, anisotropy] = [
        TextureRole::BaseColor,
        TextureRole::Normal,
        TextureRole::ClearcoatNormal,
        TextureRole::Anisotropy,
    ]
    .map(|role| {
        let mut material = Material::default();
        material.bindings.push(TextureBinding::new(role, texture));
        scene.add_material(material)
    });
    let variant = scene.add_material_variant(MaterialVariant::new("Alternate finish"));
    let untextured = scene.meshes[0].primitives[0].clone();
    let mut color_only = untextured.clone();
    color_only.material = Some(base_color);
    let mut zero_normal = untextured.clone();
    zero_normal.normals.as_mut().unwrap().values[0] = [0.0; 3];
    let mut mapped = untextured.clone();
    mapped.material = Some(normal);
    let variant_mapped = [clearcoat, anisotropy].map(|material| {
        let mut draw = color_only.clone();
        draw.material_variants.push((variant, material));
        draw
    });
    scene.meshes[0].primitives = vec![untextured, color_only, zero_normal, mapped];
    scene.meshes[0].primitives.extend(variant_mapped);
    let mut context = PassContext::new();

    GenerateBakedTextureTangents
        .run(&mut scene, &mut context)
        .unwrap();

    assert!(
        scene.meshes[0]
            .primitives
            .iter()
            .all(|draw| draw.tangents.is_some())
    );
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|d| {
                assert!(d.message.contains("used 3 fallback tangents"), "{d:?}");
                d.subject
            })
            .collect::<Vec<_>>(),
        [2, 3, 4, 5].map(|primitive| {
            Some(PostProcessDiagnosticSubject::Primitive { mesh: 0, primitive })
        })
    );
}

#[test]
fn replacing_normals_clears_the_old_tangent_frame_for_regeneration() {
    let mut scene = framed_triangle();
    let authored = scene.clone();
    Pipeline::new()
        .with(GenerateNormals::default())
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene, authored);

    let mut context = PassContext::new();
    let pass = GenerateNormals::new(NormalMode::Flat).with_overwrite(true);
    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 1);
    assert_eq!(stats.primitives_skipped, 0);
    assert_eq!(stats.primitives_unchanged, 0);

    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.normals,
        Some(TypedAttribute::new(
            AttributeDomain::Face,
            vec![[0., 0., 1.]]
        ))
    );
    assert!(primitive.tangents.is_none());
    assert!(primitive.bitangents.is_none());
    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 0);
    assert_eq!(stats.primitives_unchanged, 1);

    Pipeline::new()
        .with(GenerateTangents::default())
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        scene.meshes[0].primitives[0].tangents,
        Some(TangentAttribute::new(
            AttributeDomain::Corner,
            vec![[1., 0., 0., -1.]; 3],
            TangentBasis::MikkTSpace(0),
        ))
    );
}

#[test]
fn replacing_normals_preserves_frames_used_by_tangent_morphs() {
    let mut scene = framed_triangle();
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.);
    mesh.primitives[0].morph_deltas.push(
        MorphTargetDeltas::default()
            .with_tangents(Some(MorphDelta::Dense(vec![[0.25, 0., 0.]; 3]))),
    );
    let authored = scene.clone();

    let diagnostics = Pipeline::new()
        .with(GenerateNormals::default().with_overwrite(true))
        .run(&mut scene)
        .unwrap();

    assert_eq!(scene, authored);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].pass, "generate_normals");
    assert_eq!(
        diagnostics[0].subject,
        Some(PostProcessDiagnosticSubject::Primitive {
            mesh: 0,
            primitive: 0,
        })
    );
    assert!(diagnostics[0].message.contains("authored morph tangents"));
}

#[test]
fn material_aware_tangents_overwrite_uv1_frames_and_report_protected_primitives() {
    let mut scene = framed_triangle();
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "normal.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material_with = |bindings: &[(TextureRole, u32)]| {
        let mut material = Material::default();
        for &(role, uv_set) in bindings {
            let mut binding = TextureBinding::new(role, texture);
            binding.uv_set = uv_set;
            material.bindings.push(binding);
        }
        scene.add_material(material)
    };
    let normal_uv0 = material_with(&[(TextureRole::Normal, 0)]);
    let coat_uv1 = material_with(&[(TextureRole::ClearcoatNormal, 1)]);
    let anisotropy_uv1 = material_with(&[(TextureRole::Anisotropy, 1)]);
    let mixed_uvs = material_with(&[(TextureRole::Normal, 0), (TextureRole::Anisotropy, 1)]);
    let variant = scene.add_material_variant(MaterialVariant::new("Alternate finish"));

    let mut base = scene.meshes[0].primitives[0].clone();
    base.material = Some(coat_uv1);
    base.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0., 0., 1.]; 3],
    ));
    base.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        vec![[1., 0., 0., -1.]; 3],
        TangentBasis::MikkTSpace(0),
    ));
    base.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0., 0.], [0., 1.], [1., 0.]]),
    ));
    let mut variant_only = base.clone();
    variant_only.material = None;
    variant_only
        .material_variants
        .push((variant, anisotropy_uv1));

    let mut conflict = base.clone();
    conflict.material_variants.push((variant, normal_uv0));
    let mut same_material_conflict = base.clone();
    same_material_conflict.material = Some(mixed_uvs);
    let mut missing_uv = base.clone();
    missing_uv.texcoords.truncate(1);
    let mut protected = base.clone();
    protected.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_tangents(Some(MorphDelta::Dense(vec![[0.25, 0., 0.]; 3]))),
    );
    let points = Primitive::new(TopologyKind::Points, vec![[0.; 3]].into());
    scene.meshes[0].primitives = vec![
        base,
        variant_only,
        conflict,
        missing_uv,
        same_material_conflict,
        points,
    ];
    let mut morph_mesh = LogicalMesh::new(vec![protected]);
    morph_mesh.morph_targets.push(MorphTargetInfo::default());
    morph_mesh.default_morph_weights.push(0.);
    scene.add_mesh(morph_mesh);
    let authored = scene.clone();

    let mut context = PassContext::new();
    let pass = GenerateTangents::default().with_material_uvs();
    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_unchanged, 7);
    assert_eq!(scene, authored);
    assert!(context.diagnostics().is_empty());

    let pass = pass.with_overwrite(true);
    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 2);
    assert_eq!(stats.tangents_modified, 2);
    assert_eq!(stats.primitives_skipped, 4);
    assert_eq!(stats.primitives_unchanged, 1);
    let primitives = &scene.meshes[0].primitives;
    for primitive in &primitives[..2] {
        assert_eq!(
            primitive.tangents.as_ref().unwrap(),
            &TangentAttribute::new(
                AttributeDomain::Corner,
                vec![[0., 1., 0., 1.]; 3],
                TangentBasis::MikkTSpace(1),
            )
        );
        assert!(primitive.bitangents.is_none());
    }
    assert_eq!(primitives[2..], authored.meshes[0].primitives[2..]);
    assert_eq!(scene.meshes[1], authored.meshes[1]);
    assert_eq!(
        context
            .diagnostics()
            .iter()
            .map(|d| (d.code, d.subject))
            .collect::<Vec<_>>(),
        [
            ("generate_tangents.conflicting_uv_sets", 0, 2),
            ("generate_tangents.missing_uvs", 0, 3),
            ("generate_tangents.conflicting_uv_sets", 0, 4),
            ("generate_tangents.morph_directions", 1, 0),
        ]
        .map(|(code, mesh, primitive)| (
            code,
            Some(PostProcessDiagnosticSubject::Primitive { mesh, primitive })
        ))
    );

    let mut silent = PassContext::new().with_max_diagnostics(0);
    let stats = pass.run_with_stats(&mut scene, &mut silent).unwrap();
    assert_eq!(stats.primitives_updated, 0);
    assert_eq!(stats.primitives_skipped, 4);
    assert_eq!(stats.primitives_unchanged, 3);
    assert_eq!(silent.dropped_diagnostics(), 4);
}

#[test]
fn tangent_stats_distinguish_uv_origin_inference_from_a_tangent_frame_edit() {
    let mut scene = framed_triangle();
    let pass = GenerateTangents::default().with_overwrite(true);
    let mut context = PassContext::new();
    assert_eq!(
        pass.run_with_stats(&mut scene, &mut context)
            .unwrap()
            .tangents_modified,
        1
    );
    let authored = scene.meshes.clone();
    scene.space.uv_origin = None;

    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_updated, 1);
    assert_eq!(stats.tangents_modified, 0);
    assert_eq!(scene.meshes, authored);
    assert_eq!(scene.space.uv_origin, Some(UvOrigin::TopLeft));

    let stats = pass.run_with_stats(&mut scene, &mut context).unwrap();
    assert_eq!(stats.primitives_unchanged, 1);
    assert_eq!(stats.primitives_updated, 0);
}

#[test]
fn tangent_budget_checks_temporary_geometry_even_when_output_would_not_grow() {
    let mut source = framed_triangle();
    let pass = GenerateTangents::default().with_overwrite(true);
    pass.run_with_stats(&mut source, &mut PassContext::new())
        .unwrap();
    let budget = PostProcessBudget {
        max_memory_bytes: 3 * size_of::<[f32; 4]>(),
        ..PostProcessBudget::default()
    };
    let check = |source: &Scene, budget| {
        let mut scene = source.clone();
        let mut context = PassContext::new().with_budget(budget);
        let error = pass.run_with_stats(&mut scene, &mut context).unwrap_err();
        assert!(matches!(
            error.kind(),
            PostProcessErrorKind::LimitExceeded(_)
        ));
        assert_eq!(&scene, source);
    };
    check(&source, budget);
    check(
        &source,
        PostProcessBudget {
            max_memory_bytes: 512,
            ..budget
        },
    );
    // This error takes priority over the invalid vertex reference when preparation is over budget.
    source.meshes[0].primitives[0].indices = Some(vec![0, 1, 3]);
    check(&source, budget);
}

#[test]
fn normal_and_tangent_passes_report_unhandled_connected_triangle_topologies() {
    let primitive = |topology, positions| Primitive::new(topology, Positions::F32(positions));
    let triangle = vec![[0.; 3], [1., 0., 0.], [0., 1., 0.]];
    let mut scene = Scene::default();
    scene.add_mesh(LogicalMesh::new(vec![
        primitive(TopologyKind::Points, vec![[0.; 3]]),
        primitive(TopologyKind::Lines, vec![[0.; 3], [1., 0., 0.]]),
        primitive(TopologyKind::TriangleStrip, vec![]),
        primitive(TopologyKind::TriangleStrip, triangle.clone()),
        primitive(TopologyKind::TriangleFan, triangle),
    ]));
    let source = scene.clone();
    let mut normals = PassContext::new();
    let normal_stats = GenerateNormals::default()
        .run_with_stats(&mut scene, &mut normals)
        .unwrap();
    let mut tangents = PassContext::new();
    let tangent_stats = GenerateTangents::default()
        .run_with_stats(&mut scene, &mut tangents)
        .unwrap();
    let mut repair = PassContext::new();
    let repair_stats = FixInfacingNormals
        .run_with_stats(&mut scene, &mut repair)
        .unwrap();
    assert_eq!(normal_stats.primitives_unchanged, 3);
    assert_eq!(normal_stats.primitives_skipped, 2);
    assert_eq!(tangent_stats.primitives_unchanged, 3);
    assert_eq!(tangent_stats.primitives_skipped, 2);
    assert_eq!(repair_stats.shells_skipped_geometry, 2);
    assert_eq!(scene, source);
    for context in [normals, tangents, repair] {
        assert_eq!(context.diagnostics().len(), 2);
        for (index, diagnostic) in context.diagnostics().iter().enumerate() {
            assert_eq!(diagnostic.severity, Severity::Warning);
            assert_eq!(
                diagnostic.subject,
                Some(PostProcessDiagnosticSubject::Primitive {
                    mesh: 0,
                    primitive: index + 3
                })
            );
        }
    }
}

#[test]
fn infacing_repair_flips_a_material_split_shell_and_keeps_corner_data_local() {
    let [a, b, c, d] = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let tangents = [[1., 0., 0.], [0., diagonal, -diagonal]];
    let tangent_at = |part: usize, row: u32| {
        let [x, y, z] = tangents[part];
        let sign = if row.is_multiple_of(2) { 1. } else { -1. };
        [x, y, z, sign]
    };
    let parts = [
        (
            [a, b, c, d],
            [0, 1, 2, 0, 3, 1],
            [[0., 0., 1.], [0., 1., 0.]],
        ),
        (
            [c, d, a, b],
            [2, 0, 1, 3, 1, 0],
            [[1., 0., 0.], [-1., -1., -1.]],
        ),
    ];
    let primitives = parts
        .into_iter()
        .enumerate()
        .map(|(part, (positions, inward, normals))| {
            let mut primitive =
                Primitive::new(TopologyKind::Triangles, Positions::F32(positions.to_vec()));
            primitive.material = Some(MaterialId::new(part as u32));
            primitive.indices = Some(inward.to_vec());
            primitive.smoothing_groups = Some(vec![3, 7]);
            primitive.normals = Some(TypedAttribute::new(AttributeDomain::Face, normals.to_vec()));
            primitive.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Corner,
                TexcoordValues::Vec2((0..6).map(|row| [part as f32, row as f32]).collect()),
            ));
            primitive.tangents = Some(TangentAttribute::new(
                AttributeDomain::Corner,
                (0..6).map(|row| tangent_at(part, row)).collect(),
                TangentBasis::SignInW,
            ));
            primitive.custom_attributes.push(CustomAttribute {
                name: "corner_id".into(),
                domain: AttributeDomain::Corner,
                lanes: 1,
                data: CustomAttributeData::U32((0..6).map(|row| 10 * part as u32 + row).collect()),
            });
            primitive
        })
        .collect();
    let mut scene = Scene {
        meshes: vec![LogicalMesh::new(primitives)],
        materials: vec![Material::default(); 2],
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    let repair = Pipeline::new().with(FixInfacingNormals);

    let mut separate_meshes = scene.clone();
    let second = separate_meshes.meshes[0].primitives.pop().unwrap();
    separate_meshes.meshes.push(LogicalMesh::new(vec![second]));
    let separate_authored = separate_meshes.clone();
    repair.run(&mut separate_meshes).unwrap();
    assert_eq!(separate_meshes, separate_authored);

    let second_uvs = &mut scene.meshes[0].primitives[1].texcoords[0].values;
    let authored_uvs = second_uvs.clone();
    let TexcoordValues::Vec2(second_uvs) = second_uvs else {
        panic!("expected two-component texture coordinates");
    };
    second_uvs.pop();
    let malformed = scene.clone();
    assert!(matches!(
        repair.run(&mut scene).unwrap_err().kind(),
        PostProcessErrorKind::Invalid(message) if message == "attribute length does not match its domain"
    ));
    assert_eq!(scene, malformed);
    scene.meshes[0].primitives[1].texcoords[0].values = authored_uvs;

    repair.run(&mut scene).unwrap();

    let corner_order = [0, 2, 1, 3, 5, 4];
    let outward = [[0, 2, 1, 0, 1, 3], [2, 1, 0, 3, 0, 1]];
    for (part, (primitive, outward)) in scene.meshes[0].primitives.iter().zip(outward).enumerate() {
        assert_eq!(primitive.material, Some(MaterialId::new(part as u32)));
        assert_eq!(primitive.indices.as_deref(), Some(outward.as_slice()));
        assert_eq!(primitive.positions, Positions::F32(parts[part].0.to_vec()));
        assert_eq!(
            primitive.smoothing_groups.as_deref(),
            Some([3, 7].as_slice())
        );
        assert_eq!(
            primitive.normals.as_ref().unwrap().values,
            parts[part].2.map(|normal| normal.map(|value| -value))
        );
        assert_eq!(
            primitive.texcoords[0].values,
            TexcoordValues::Vec2(corner_order.map(|row| [part as f32, row as f32]).to_vec())
        );
        assert_eq!(
            primitive.tangents.as_ref().unwrap().values,
            corner_order.map(|row| {
                let [x, y, z, sign] = tangent_at(part, row);
                [x, y, z, -sign]
            })
        );
        assert_eq!(
            primitive.custom_attributes[0].data,
            CustomAttributeData::U32(corner_order.map(|row| 10 * part as u32 + row).to_vec())
        );
    }
    let repaired = scene.clone();
    repair.run(&mut scene).unwrap();
    assert_eq!(scene, repaired);
}
