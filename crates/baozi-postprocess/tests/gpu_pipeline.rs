use std::sync::Mutex;

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, FrontFaceWinding, Image, ImageData, InfluenceRows,
    LegacyMaterial, LogicalMesh, Material, PbrSpecularGlossiness, Primitive, Scene, SceneSpace,
    ShadingModel, TangentBasis, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind,
};
use baozi_postprocess::{
    ConvertMaterialsToMetallicRoughness, NarrowPositionsToF32, PassContext, Pipeline,
    PostProcessErrorKind, PostProcessPass, PostProcessProgress,
};

#[test]
fn gpu_preset_orders_triangulation_space_and_attribute_preparation() {
    for reverse in [false, true] {
        let mut scene = skinned_quad();
        let mut target = SceneSpace::GLTF;
        if reverse {
            target.front_face_winding = Some(FrontFaceWinding::Clockwise);
        }
        let events = Mutex::new(Vec::new());
        let progress = |event: PostProcessProgress<'_>| {
            events.lock().unwrap().push(event.pass.to_owned());
        };
        Pipeline::for_gpu(target)
            .run_with(
                &mut scene,
                &mut PassContext::default().with_progress(&progress),
            )
            .unwrap();
        assert_eq!(scene.space, target);
        let events = events.into_inner().unwrap();
        let first = if reverse {
            ["triangulate", "convert_space"]
        } else {
            ["convert_space", "triangulate"]
        };
        assert_eq!(&events[..2], &first);
        let has_precedence = |before, after| {
            let index = |name| events.iter().position(|event| event == name).unwrap();
            index(before) < index(after)
        };
        for (before, after) in [
            ("triangulate", "narrow_positions_to_f32"),
            ("convert_space", "narrow_positions_to_f32"),
            ("narrow_positions_to_f32", "generate_normals"),
            ("generate_normals", "generate_tangents"),
            ("generate_tangents", "unify_and_join_vertices"),
            ("unify_and_join_vertices", "limit_bone_weights"),
        ] {
            assert!(has_precedence(before, after), "{events:?}");
        }
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(primitive.face_count(), 2);
        let positions = primitive.positions.as_f32().unwrap();
        assert_eq!(positions.len(), 4);
        assert!(positions.iter().all(|[x, y, _]| *x <= 1.0 && *y <= 1.0));
        let normals = primitive.normals.as_ref().unwrap();
        assert_eq!(normals.domain, AttributeDomain::Vertex);
        assert_eq!(normals.values, [[0.0, 0.0, 1.0]; 4]);
        let tangents = primitive.tangents.as_ref().unwrap();
        assert_eq!(tangents.domain, AttributeDomain::Vertex);
        assert_eq!(tangents.basis, TangentBasis::MikkTSpaceUv(1));
        assert_eq!(tangents.values, [[1.0, 0.0, 0.0, 1.0]; 4]);
        for triangle in primitive.indices.as_ref().unwrap().as_chunks::<3>().0 {
            let [[ax, ay, _], [bx, by, _], [cx, cy, _]] =
                [triangle[0], triangle[1], triangle[2]].map(|index| positions[index as usize]);
            let signed_area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
            assert_eq!(signed_area, if reverse { -1.0 } else { 1.0 });
        }
        assert!(
            primitive
                .texcoords
                .iter()
                .all(|channel| channel.domain == AttributeDomain::Vertex)
        );
        let influences = primitive.influences.as_ref().unwrap();
        for vertex in 0..positions.len() {
            let (joints, weights) = influences.row(vertex).unwrap();
            assert_eq!(joints, [3, 4, 1, 2]);
            assert_eq!(weights, [8.0 / 23.0, 6.0 / 23.0, 5.0 / 23.0, 4.0 / 23.0]);
        }
    }
}

fn skinned_quad() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.space.unit_scale_to_meters = Some(0.01);
    let texture = add_texture(&mut scene);
    let mut material = Material::default();
    let mut normal_map = TextureBinding::new(TextureRole::Normal, texture);
    normal_map.uv_set = 1;
    material.bindings.push(normal_map);
    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        vec![
            [0.0_f64, 0.0, 0.0],
            [100.0, 0.0, 0.0],
            [100.0, 100.0, 0.0],
            [0.0, 100.0, 0.0],
        ]
        .into(),
    );
    primitive.material = Some(scene.add_material(material));
    primitive.polygon_face_sizes = Some(vec![4]);
    for uvs in [
        [[0.0, 0.0]; 4],
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    ] {
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(uvs.to_vec()),
        ));
    }
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 6, 12, 18, 24],
        [0, 1, 2, 3, 4, 1].repeat(4),
        [1.0, 2.0, 4.0, 8.0, 6.0, 3.0].repeat(4),
    ));
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.validate().unwrap();
    scene
}

fn add_texture(scene: &mut Scene) -> baozi_core::TextureId {
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "texture.png".into(),
        media_type: None,
    }));
    scene.add_texture(Texture::new(image))
}

#[test]
fn gpu_preset_converts_units_before_narrowing_without_triangulating_lines_or_points() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.space.unit_scale_to_meters = Some(0.001);
    let point = Primitive::new(TopologyKind::Points, vec![[1.0e40_f64, 0.0, 0.0]].into());
    let line = Primitive::new(
        TopologyKind::Lines,
        vec![[0.0_f64, 0.0, 0.0], [0.0, 1.0e40, 0.0]].into(),
    );
    scene.add_mesh(LogicalMesh::new(vec![point, line]));
    Pipeline::for_gpu(SceneSpace::GLTF).run(&mut scene).unwrap();
    for (primitive, topology, expected) in [
        (
            &scene.meshes[0].primitives[0],
            TopologyKind::Points,
            [1.0e37, 0.0, 0.0],
        ),
        (
            &scene.meshes[0].primitives[1],
            TopologyKind::Lines,
            [0.0, 1.0e37, 0.0],
        ),
    ] {
        assert_eq!(primitive.topology, topology);
        assert_eq!(primitive.face_count(), 1);
        assert_eq!(
            primitive.positions.as_f32().unwrap().last(),
            Some(&expected)
        );
        assert!(primitive.normals.is_none());
        assert!(primitive.tangents.is_none());
    }
}

#[test]
fn narrowing_validates_every_stream_before_committing_any_positions() {
    for invalid in [f64::MAX, -f64::MAX, f64::INFINITY, f64::NAN] {
        let mut scene = point_meshes(vec![[invalid, 0.0, 0.0]].into());
        let original_first = scene.meshes[0].clone();
        let error = NarrowPositionsToF32
            .run(&mut scene, &mut PassContext::default())
            .unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(message)
            if message.contains("meshes[1].primitives[0].positions[0]"))
        );
        assert_eq!(scene.meshes[0], original_first);
        assert_eq!(
            scene.meshes[1].primitives[0].positions.as_f64().unwrap()[0][0].to_bits(),
            invalid.to_bits()
        );
    }
    let mut scene = point_meshes(vec![[0.0_f32, f32::INFINITY, 0.0]].into());
    assert!(
        NarrowPositionsToF32
            .run(&mut scene, &mut PassContext::default())
            .is_err()
    );
    assert!(scene.meshes[0].primitives[0].positions.as_f64().is_some());
}

#[test]
fn narrowing_accepts_finite_rounding_and_preserves_other_streams() {
    let mut scene = point_meshes(vec![[7.0_f32, 8.0, 9.0]].into());
    scene.meshes[0].primitives[0].indices = Some(vec![0]);
    let original_second = scene.meshes[1].clone();
    NarrowPositionsToF32
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions.as_f32(),
        Some(&[[1.0 / 3.0, f32::MAX, -0.0]][..])
    );
    assert!(primitive.positions.as_f32().unwrap()[0][2].is_sign_negative());
    assert_eq!(primitive.indices.as_deref(), Some(&[0][..]));
    assert_eq!(scene.meshes[1], original_second);
}

fn point_meshes(second: baozi_core::Positions) -> Scene {
    let mut scene = Scene::new();
    for positions in [
        vec![[1.0_f64 / 3.0, f64::from(f32::MAX), -0.0]].into(),
        second,
    ] {
        scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            positions,
        )]));
    }
    scene
}

#[test]
fn specular_glossiness_fits_khronos_factors_and_retains_non_equivalent_textures() {
    let mut scene = Scene::new();
    let texture = add_texture(&mut scene);
    let mut diffuse = TextureBinding::new(TextureRole::Diffuse, texture);
    diffuse.strength = 0.75;
    let original = Material {
        shading_model: ShadingModel::PbrSpecularGlossiness,
        alpha_mode: AlphaMode::Mask { cutoff: 0.3 },
        pbr_specular_glossiness: Some(PbrSpecularGlossiness {
            diffuse: [0.5, 0.2, 0.1, 0.42],
            specular: [0.3, 0.2, 0.1],
            glossiness: 0.7,
        }),
        emissive: [0.5, 0.0, 0.0],
        bindings: vec![
            diffuse,
            TextureBinding::new(TextureRole::SpecularGlossiness, texture),
            TextureBinding::new(TextureRole::Normal, texture),
        ],
        ..Material::default()
    };
    let id = scene.add_material(original.clone());
    let unlit = Material {
        shading_model: ShadingModel::Unlit,
        ..original.clone()
    };
    let unlit_id = scene.add_material(unlit.clone());
    let pipeline = Pipeline::new().with(ConvertMaterialsToMetallicRoughness);
    let warnings = pipeline.run(&mut scene).unwrap();

    let converted = &scene[id];
    assert_eq!(converted.shading_model, ShadingModel::PbrMetallicRoughness);
    assert!(converted.pbr_specular_glossiness.is_none());
    let factors = converted.pbr_metallic_roughness.unwrap();
    close(factors.metallic, 0.4725164);
    close(factors.roughness, 0.3);
    for (actual, expected) in factors
        .base_color
        .into_iter()
        .zip([0.6686401, 0.29927546, 0.14465284, 0.42])
    {
        close(actual, expected);
    }
    assert_eq!(converted.alpha_mode, original.alpha_mode);
    assert_eq!(converted.emissive, original.emissive);
    assert_eq!(converted.bindings, original.bindings);
    assert_eq!(scene[unlit_id], unlit);
    assert_eq!(
        warnings
            .iter()
            .map(|warning| warning.code)
            .collect::<Vec<_>>(),
        [
            "material.specular_glossiness_approximation",
            "material.texture_conversion_unsupported",
            "material.texture_conversion_unsupported"
        ]
    );
    assert!(
        warnings[1].message.contains("materials[0].bindings[0]")
            && warnings[1].message.contains("Diffuse")
    );
    assert!(warnings[2].message.contains("SpecularGlossiness"));
    assert!(pipeline.run(&mut scene).unwrap().is_empty());
}

#[test]
fn legacy_material_maps_shininess_opacity_and_specular_without_relabeling_textures() {
    let mut scene = Scene::new();
    let texture = add_texture(&mut scene);
    let mut original = Material {
        shading_model: ShadingModel::LegacyPhong,
        legacy: Some(LegacyMaterial {
            diffuse: [0.25, 0.5, 0.75],
            specular: [0.04; 3],
            shininess: 30.0,
            opacity: 0.6,
            emissive: [1.5, 0.0, 0.0],
            optical_density: Some(1.25),
            ..LegacyMaterial::default()
        }),
        ..Material::default()
    };
    for role in [
        TextureRole::Diffuse,
        TextureRole::Specular,
        TextureRole::Opacity,
        TextureRole::Ambient,
        TextureRole::Shininess,
    ] {
        original.bindings.push(TextureBinding::new(role, texture));
    }
    let dielectric = scene.add_material(original.clone());
    original.legacy.as_mut().unwrap().specular = [1.5, 1.25, 1.0];
    original.alpha_mode = AlphaMode::Mask { cutoff: 0.4 };
    let conductor = scene.add_material(original.clone());
    let warnings = Pipeline::for_gpu(SceneSpace::GLTF).run(&mut scene).unwrap();
    let first = &scene[dielectric];
    assert_eq!(first.shading_model, ShadingModel::PbrMetallicRoughness);
    assert!(first.legacy.is_none());
    let factors = first.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.base_color, [0.25, 0.5, 0.75, 0.6]);
    assert_eq!(factors.metallic, 0.0);
    assert_eq!(factors.roughness, 0.25);
    assert_eq!(first.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(first.emissive, [1.5, 0.0, 0.0]);
    assert_eq!(first.ior, Some(1.25));
    let second = &scene[conductor];
    let factors = second.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.base_color, [1.0, 1.0, 1.0, 0.6]);
    assert_eq!(factors.metallic, 1.0);
    assert_eq!(second.alpha_mode, original.alpha_mode);
    assert_eq!(first.bindings, original.bindings);
    assert_eq!(second.bindings, original.bindings);
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning.code == "material.legacy_approximation")
            .count(),
        2
    );
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning.code == "material.texture_conversion_unsupported")
            .count(),
        10
    );
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
}
