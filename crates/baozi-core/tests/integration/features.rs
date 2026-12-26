use baozi_core::*;

fn nested_metadata() -> MetadataMap {
    MetadataMap::from([(
        "extras".into(),
        MetadataValue::Array(vec![MetadataValue::Map(MetadataMap::from([(
            "nested".into(),
            MetadataValue::Null,
        )]))]),
    )])
}

#[test]
fn audits_all_features_and_filters_only_whitelisted_ones() {
    use SceneFeature::*;

    let mut scene = Scene::new();
    scene.metadata = nested_metadata();
    let first_node = scene.add_root_node(Node::new());
    let second_node = scene.add_root_node(Node::new());
    scene.roots.reverse();
    scene[second_node].metadata = nested_metadata();

    let camera = scene.add_camera(Camera::default());
    let unused_camera = scene.add_camera(Camera::default());
    scene[unused_camera].metadata = nested_metadata();
    scene[first_node].cameras.push(camera);
    scene[second_node].cameras.push(camera);
    let light = scene.add_light(Light::default());
    let unused_light = scene.add_light(Light::default());
    scene[unused_light].metadata = nested_metadata();
    scene[second_node].lights.push(light);
    scene[first_node].lights.push(light);

    let external = scene.add_image(Image::new(ImageData::External {
        uri: "sidecar.png".into(),
        media_type: None,
    }));
    let encoded = scene.add_image(Image::new(ImageData::Encoded {
        bytes: vec![1].into(),
        media_type: None,
        uri: Some("provenance.png".into()),
    }));
    let raw = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: vec![255; 4].into(),
    }));
    scene[raw].metadata = nested_metadata();
    let sampler = scene.add_sampler(Sampler::default());
    scene[sampler].metadata = nested_metadata();
    let texture = scene.add_texture(Texture::new(encoded));
    scene[texture].metadata = nested_metadata();
    let mut binding = TextureBinding::new(TextureRole::BaseColor, texture);
    binding.transform.offset = Vec2::new(0.5, 0.0);
    let mut mat = Material::default();
    mat.pbr_specular_glossiness = Some(Default::default());
    mat.legacy = Some(Default::default());
    mat.emissive = [0.25, 0.0, 0.0];
    mat.ior = Some(1.5);
    mat.specular = Some(Default::default());
    mat.clearcoat = Some(Default::default());
    mat.transmission = Some(Default::default());
    mat.volume = Some(Default::default());
    mat.sheen = Some(Default::default());
    mat.anisotropy = Some(Default::default());
    mat.iridescence = Some(Default::default());
    mat.dispersion = Some(0.1);
    mat.diffuse_transmission = Some(DiffuseTransmissionFactors::new(0.5, [1.0; 3]));
    mat.toon = Some(Default::default());
    mat.bindings.push(binding);
    mat.metadata = nested_metadata();
    let material = scene.add_material(mat);
    let variant = scene.add_material_variant(MaterialVariant::new("A"));
    let unused_variant = scene.add_material_variant(MaterialVariant::new("B"));
    scene[unused_variant].metadata = nested_metadata();

    let mut primitive = Primitive::new(
        TopologyKind::TriangleFan,
        vec![[0.0_f64, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Face,
        vec![[0.0, 0.0, 1.0]],
    ));
    primitive.bitangents = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 1.0, 0.0]; 3],
    ));
    primitive.texcoords = vec![
        TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(vec![[0.0; 2]; 3]),
        ),
        TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; 3]),
        ),
    ];
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Face,
        ColorInterpretation::LinearColor,
        vec![[1.0; 4]],
    ));
    primitive.custom_attributes.push(CustomAttribute::new(
        "_DATA",
        AttributeDomain::Vertex,
        1,
        CustomAttributeData::U32(vec![1, 2, 3]),
    ));
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    primitive.material_variants.push((variant, material));
    primitive.morph_deltas.push(MorphTargetDeltas::default());
    primitive.metadata = nested_metadata();
    let mut mesh = LogicalMesh::new(vec![primitive.clone(), primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let mesh = scene.add_mesh(mesh);
    let unused_mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        Positions::F64(vec![[0.0; 3]; 3]),
    )]));
    let skin = scene.add_skin(Skin::new(vec![first_node], vec![Mat4::IDENTITY]));
    let unused_skin = scene.add_skin(Skin::new(vec![second_node], vec![Mat4::IDENTITY]));
    scene[unused_skin].metadata = nested_metadata();
    let instance = scene.add_mesh_instance(second_node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].morph_weights = Some(vec![0.5]);
    scene[instance].instance_transforms = Some(Vec::new());
    scene[instance].metadata = nested_metadata();

    let first_clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(first_node),
                AnimationInterpolation::CubicSpline,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3]; 6]),
            ),
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(instance),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 1.0],
                },
            ),
            AnimationChannel::new(
                AnimationTarget::Pointer("/some/property".into()),
                AnimationInterpolation::CubicSpline,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0; 6]),
            ),
        ],
    ));
    scene[first_clip].metadata = nested_metadata();
    let second_clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeEulerRotation {
                    node: second_node,
                    order: EulerOrder::Xyz,
                },
                AnimationInterpolation::Bezier,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3]; 6]),
            ),
            AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance,
                    target_index: 0,
                },
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Scalar(vec![0.0, 1.0]),
            ),
        ],
    ));
    scene.validate().unwrap();

    let mesh_entity = FeatureEntity::Mesh(mesh);
    let instance_entity = FeatureEntity::MeshInstance(instance);
    let material_entity = FeatureEntity::Material(material);
    let first_clip_entity = FeatureEntity::AnimationClip(first_clip);
    let second_clip_entity = FeatureEntity::AnimationClip(second_clip);
    let expected: &[(SceneFeature, &[FeatureEntity])] = &[
        (
            PositionsF64,
            &[mesh_entity, FeatureEntity::Mesh(unused_mesh)],
        ),
        (NonTriangleTopology, &[mesh_entity]),
        (NonVertexNormals, &[mesh_entity]),
        (NonVertexTangents, &[mesh_entity]),
        (NonVertexColors, &[mesh_entity]),
        (NonVertexTexcoords, &[mesh_entity]),
        (MultipleTexcoordSets, &[mesh_entity]),
        (VertexColors, &[mesh_entity]),
        (CustomAttributes, &[mesh_entity]),
        (MorphTargets, &[mesh_entity, instance_entity]),
        (
            Skinning,
            &[
                mesh_entity,
                instance_entity,
                FeatureEntity::Skin(skin),
                FeatureEntity::Skin(unused_skin),
            ],
        ),
        (GpuInstancing, &[instance_entity]),
        (
            Cameras,
            &[
                FeatureEntity::Node(first_node),
                FeatureEntity::Node(second_node),
                FeatureEntity::Camera(camera),
                FeatureEntity::Camera(unused_camera),
            ],
        ),
        (
            Lights,
            &[
                FeatureEntity::Node(first_node),
                FeatureEntity::Node(second_node),
                FeatureEntity::Light(light),
                FeatureEntity::Light(unused_light),
            ],
        ),
        (
            MaterialVariants,
            &[
                mesh_entity,
                FeatureEntity::MaterialVariant(variant),
                FeatureEntity::MaterialVariant(unused_variant),
            ],
        ),
        (PbrSpecularGlossiness, &[material_entity]),
        (LegacyMaterial, &[material_entity]),
        (Emissive, &[material_entity]),
        (Ior, &[material_entity]),
        (Dispersion, &[material_entity]),
        (Specular, &[material_entity]),
        (Clearcoat, &[material_entity]),
        (Transmission, &[material_entity]),
        (DiffuseTransmission, &[material_entity]),
        (Volume, &[material_entity]),
        (Sheen, &[material_entity]),
        (Anisotropy, &[material_entity]),
        (Iridescence, &[material_entity]),
        (Toon, &[material_entity]),
        (TextureTransforms, &[material_entity]),
        (ExternalImages, &[FeatureEntity::Image(external)]),
        (EncodedImages, &[FeatureEntity::Image(encoded)]),
        (RawImages, &[FeatureEntity::Image(raw)]),
        (NodeAnimations, &[first_clip_entity, second_clip_entity]),
        (MorphAnimations, &[first_clip_entity, second_clip_entity]),
        (PointerAnimations, &[first_clip_entity]),
        (CubicSplineAnimations, &[first_clip_entity]),
        (
            Metadata,
            &[
                FeatureEntity::Scene,
                FeatureEntity::Node(second_node),
                mesh_entity,
                instance_entity,
                material_entity,
                FeatureEntity::Skin(unused_skin),
                FeatureEntity::Image(raw),
                first_clip_entity,
                FeatureEntity::Camera(unused_camera),
                FeatureEntity::Light(unused_light),
                FeatureEntity::MaterialVariant(unused_variant),
                FeatureEntity::Sampler(sampler),
                FeatureEntity::Texture(texture),
            ],
        ),
    ];
    let report = scene.inspect_features();
    assert_eq!(report.iter().collect::<Vec<_>>(), expected);
    assert_eq!(scene.inspect_features(), report);

    let assert_unsupported =
        |caps: &SceneCapabilities, expected: &[(SceneFeature, &[FeatureEntity])]| {
            let unsupported = scene.check_capabilities(caps);
            assert_eq!(
                unsupported
                    .iter()
                    .map(|usage| (usage.feature, usage.entities.as_slice()))
                    .collect::<Vec<_>>(),
                expected
            );
        };
    assert_unsupported(&SceneCapabilities::new(), expected);
    let caps = SceneCapabilities::new()
        .with(Cameras)
        .with_all([Lights, MorphTargets, Cameras]);
    let remaining = expected
        .iter()
        .copied()
        .filter(|(feature, _)| !matches!(feature, Cameras | Lights | MorphTargets))
        .collect::<Vec<_>>();
    assert_unsupported(&caps, &remaining);
}

#[test]
fn morph_target_metadata_uses_its_mesh_id_without_a_placement() {
    let mut scene = Scene::new();
    let mut annotated_mesh = LogicalMesh::default();
    annotated_mesh.morph_targets.extend(
        std::iter::repeat_with(|| MorphTargetInfo::default().with_metadata(nested_metadata()))
            .take(2),
    );
    annotated_mesh.default_morph_weights = vec![0.0; 2];
    let mesh = scene.add_mesh(annotated_mesh);
    scene.validate().unwrap();
    let report = scene.inspect_features();
    assert_eq!(
        report.entities(SceneFeature::Metadata),
        &[FeatureEntity::Mesh(mesh)]
    );
    assert_eq!(
        report.entities(SceneFeature::MorphTargets),
        &[FeatureEntity::Mesh(mesh)]
    );
    assert!(report.entities(SceneFeature::Skinning).is_empty());
}

#[test]
fn material_texture_roles_and_shading_models_can_author_a_feature_without_factors() {
    use SceneFeature as Feature;
    use TextureRole as Role;

    let mut scene = Scene::new();
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "map.png".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let bindings = [
        (Role::BaseColor, None),
        (
            Role::SpecularGlossiness,
            Some(Feature::PbrSpecularGlossiness),
        ),
        (Role::Glossiness, Some(Feature::PbrSpecularGlossiness)),
        (Role::Ambient, Some(Feature::LegacyMaterial)),
        (Role::Shininess, Some(Feature::LegacyMaterial)),
        (Role::Emissive, Some(Feature::Emissive)),
        (Role::Specular, Some(Feature::Specular)),
        (Role::SpecularFactor, Some(Feature::Specular)),
        (Role::SpecularColor, Some(Feature::Specular)),
        (Role::Clearcoat, Some(Feature::Clearcoat)),
        (Role::ClearcoatRoughness, Some(Feature::Clearcoat)),
        (Role::ClearcoatNormal, Some(Feature::Clearcoat)),
        (Role::Transmission, Some(Feature::Transmission)),
        (Role::Thickness, Some(Feature::Volume)),
        (Role::SheenColor, Some(Feature::Sheen)),
        (Role::SheenRoughness, Some(Feature::Sheen)),
        (Role::Anisotropy, Some(Feature::Anisotropy)),
        (Role::Iridescence, Some(Feature::Iridescence)),
        (Role::IridescenceThickness, Some(Feature::Iridescence)),
        (Role::ShadeColor, Some(Feature::Toon)),
        (Role::ShadingShift, Some(Feature::Toon)),
        (Role::Matcap, Some(Feature::Toon)),
        (Role::Rim, Some(Feature::Toon)),
        (Role::OutlineWidth, Some(Feature::Toon)),
        (Role::UvAnimationMask, Some(Feature::Toon)),
        (
            Role::DiffuseTransmission,
            Some(Feature::DiffuseTransmission),
        ),
        (
            Role::DiffuseTransmissionColor,
            Some(Feature::DiffuseTransmission),
        ),
    ];
    let materials = bindings.map(|(role, expected)| {
        let mut mat = Material::default();
        mat.bindings.push(TextureBinding::new(role, texture));
        let id = scene.add_material(mat);
        (id, expected)
    });
    let models = [
        (
            ShadingModel::PbrSpecularGlossiness,
            Feature::PbrSpecularGlossiness,
        ),
        (ShadingModel::LegacyPhong, Feature::LegacyMaterial),
        (ShadingModel::Unlit, Feature::Unlit),
        (ShadingModel::Toon, Feature::Toon),
    ];
    let model_materials = models.map(|(shading_model, expected)| {
        let mut mat = Material::default();
        mat.shading_model = shading_model;
        let id = scene.add_material(mat);
        (id, Some(expected))
    });
    let mut legacy_mat = Material::default();
    legacy_mat.legacy = Some(LegacyMaterial {
        optical_density: Some(1.5),
        emissive: [0.5, 0.0, 0.0],
        ..LegacyMaterial::default()
    });
    let legacy = scene.add_material(legacy_mat);
    let mut gain_mat = Material::default();
    gain_mat.emissive_strength = 0.0;
    let gain = scene.add_material(gain_mat);
    scene.validate().unwrap();

    let report = scene.inspect_features();
    let features_for = |id| {
        report
            .iter()
            .filter_map(|(feature, entities)| {
                entities
                    .contains(&FeatureEntity::Material(id))
                    .then_some(feature)
            })
            .collect::<Vec<_>>()
    };
    for (material, feature) in materials.into_iter().chain(model_materials) {
        assert_eq!(features_for(material), feature.as_slice(), "{material}");
    }
    assert_eq!(
        features_for(legacy),
        &[Feature::LegacyMaterial, Feature::Emissive, Feature::Ior]
    );
    assert_eq!(features_for(gain), &[Feature::Emissive]);
}

#[test]
fn presets_allow_only_their_documented_feature_sets() {
    use SceneFeature::*;

    let scene = Scene::new();
    assert!(scene.inspect_features().is_empty());
    assert!(
        scene
            .check_capabilities(&SceneCapabilities::new())
            .is_empty()
    );
    let static_pbr = SceneCapabilities::basic_pbr_static();
    let skinned_pbr = SceneCapabilities::realtime_skinned_pbr();
    for feature in [Emissive, EncodedImages, RawImages] {
        assert!(static_pbr.supports(feature));
        assert!(skinned_pbr.supports(feature));
    }
    for feature in [Skinning, NodeAnimations] {
        assert!(!static_pbr.supports(feature));
        assert!(skinned_pbr.supports(feature));
    }
    for feature in [
        PositionsF64,
        NonTriangleTopology,
        NonVertexNormals,
        VertexColors,
        MultipleTexcoordSets,
        MorphTargets,
        MorphAnimations,
        CubicSplineAnimations,
        GpuInstancing,
        PointerAnimations,
        Cameras,
        Lights,
        Clearcoat,
        Transmission,
        Unlit,
        ExternalImages,
        Metadata,
    ] {
        assert!(!static_pbr.supports(feature));
        assert!(!skinned_pbr.supports(feature));
    }
}

#[cfg(feature = "serde")]
#[test]
fn report_serializes_with_feature_keys_and_tagged_arena_ids() {
    let mut scene = Scene::new();
    scene.metadata = nested_metadata();
    scene.add_camera(Camera::default());
    assert_eq!(
        serde_json::to_value(scene.inspect_features()).unwrap(),
        serde_json::json!({
            "cameras": [{"kind": "camera", "id": 0}],
            "metadata": [{"kind": "scene"}]
        })
    );
}
