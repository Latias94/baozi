use baozi::{
    ImportMode, ImportReport, Vec3,
    formats::gltf::{GltfImporter, GltfOptions, GltfSceneSelection},
    import::ImportErrorKind,
    scene::{
        AnimationTarget, AnimationValues, AttributeDomain, AuthoredTransform, ImageData, LightKind,
        MeshInstanceId, MorphDelta, NodeId, TexcoordValues, TopologyKind,
    },
};

use crate::support::{PARSER_LIMITS, assert_loaded_assets, importer, only_primitive, read_gltf};

fn gltf_seed(data: &[u8]) -> ImportReport {
    let report = read_gltf(data, ImportMode::Lenient)
        .expect("seed must import using the glTF fuzz target's input protocol");
    assert_eq!(report.format.id, "gltf");
    report
}

#[test]
fn compressed_seed_decodes_the_shared_view_and_indices_in_both_modes() {
    let seed = include_bytes!("../corpus/gltf_import/meshopt_interleaved.gltf");
    let strict = read_gltf(seed, ImportMode::Strict).unwrap();
    let lenient = gltf_seed(seed);
    assert_eq!(strict.scene, lenient.scene);
    assert!(strict.diagnostics.is_empty() && lenient.diagnostics.is_empty());
    assert_loaded_assets(&strict, &["fuzz.gltf"]);
    let primitive = only_primitive(&strict.scene);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0., 0., 1.]; 3]
    );
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
    );
}

#[test]
fn compressed_index_sequence_seed_decodes_filters_and_strip_winding() {
    let seed = include_bytes!("../corpus/gltf_import/meshopt_indices_filters.gltf");
    let strict = read_gltf(seed, ImportMode::Strict).unwrap();
    assert_eq!(strict.scene, gltf_seed(seed).scene);
    let primitive = only_primitive(&strict.scene);
    assert_eq!(primitive.topology, TopologyKind::TriangleStrip);
    assert_eq!(primitive.indices.as_deref(), Some([2, 0, 1].as_slice()));
    assert_eq!(primitive.positions.get_f32(0), [0.5, 0.0, 0.0]);
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 0.0, -1.0]; 3]
    );
}

#[test]
fn extension_seeds_keep_placements_variants_and_vrm_references() {
    let instances = read_gltf(
        include_bytes!("../corpus/gltf_import/instancing.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    let placements = instances.scene.mesh_instances[0]
        .instance_transforms
        .as_deref()
        .unwrap();
    let [
        AuthoredTransform::Trs {
            translation: first, ..
        },
        AuthoredTransform::Trs {
            translation: second,
            ..
        },
    ] = placements
    else {
        panic!("expected two GPU placements");
    };
    assert_eq!(first.to_array(), [1.0, 2.0, 3.0]);
    assert_eq!(second.to_array(), [-4.0, 5.0, 6.0]);

    let variants = read_gltf(
        include_bytes!("../corpus/gltf_import/material_variants.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    let [(variant, material)] = only_primitive(&variants.scene).material_variants.as_slice() else {
        panic!("expected one material variant");
    };
    assert_eq!(
        variants.scene.material_variants[variant.index()]
            .name
            .as_deref(),
        Some("Blue")
    );
    assert_eq!(variants.scene[*material].name.as_deref(), Some("Alternate"));

    let avatar = read_gltf(
        include_bytes!("../corpus/gltf_import/vrm_avatar.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    let vrm = avatar.scene.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("head"), Some(NodeId(1)));
    assert_eq!(
        vrm.spring_bone.as_ref().unwrap().springs[0].joints[0].drag_force,
        0.5
    );
    let expressions = vrm.avatar.as_ref().unwrap().expressions.as_ref().unwrap();
    assert_eq!(
        expressions.custom["extensions"].morph_target_binds[0].weight,
        0.5
    );
    assert!(expressions.custom["extras"].is_binary);
}

#[test]
fn scene_one_seed_selects_the_default_subtree_and_accepts_an_explicit_index() {
    let seed = include_bytes!("../corpus/gltf_import/scene_one_selection.gltf");
    let report = gltf_seed(seed);
    let scene = &report.scene;
    assert_eq!(scene.roots, [NodeId(0)]);
    let [root, leaf] = scene.nodes.as_slice() else {
        panic!("expected only the selected subtree");
    };
    assert!(scene.meshes.is_empty());
    assert_eq!(root.name.as_deref(), Some("Chosen"));
    assert_eq!(root.children, [NodeId(1)]);
    assert_eq!(leaf.name.as_deref(), Some("Leaf"));
    assert_eq!(leaf.parent, Some(NodeId(0)));
    for (node, expected) in [
        (root, Vec3::new(2.0, -3.0, 5.0)),
        (leaf, Vec3::new(0.0, 4.0, 0.0)),
    ] {
        let AuthoredTransform::Trs { translation, .. } = node.transform else {
            panic!("expected authored TRS");
        };
        assert_eq!(translation, expected);
    }
    assert_eq!(
        scene.compute_world_transforms()[1].transform_point3(Vec3::ZERO),
        Vec3::new(2.0, 1.0, 5.0)
    );
    assert!(report.diagnostics.is_empty());
    assert_loaded_assets(&report, &["fuzz.gltf"]);

    let selected = importer(GltfImporter::default(), PARSER_LIMITS)
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(0)))
        .read_bytes("fuzz.gltf", seed)
        .unwrap();
    assert_eq!(selected.scene.roots, [NodeId(0)]);
    assert_eq!(selected.scene.nodes.len(), 1);
    assert_eq!(selected.scene.nodes[0].name.as_deref(), Some("Omitted"));
}

#[test]
fn material_and_light_seed_retains_authored_lobes_and_emission() {
    let report = gltf_seed(include_bytes!(
        "../corpus/gltf_import/material_lobes_light.gltf"
    ));
    let scene = &report.scene;
    assert_eq!(
        (scene.nodes.len(), scene.materials.len(), scene.lights.len()),
        (1, 1, 1)
    );
    assert!(scene.textures.is_empty() && scene.images.is_empty());
    let primitive = only_primitive(scene);
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[1., 2., 0.], [3., 2., 0.], [1., 5., 0.]]
    );
    let material = scene.material(primitive.material.unwrap()).unwrap();
    assert_eq!(material.name.as_deref(), Some("Lobes"));
    assert!(material.bindings.is_empty());
    assert_eq!(material.emissive, [0.25, 0.5, 1.0]);
    assert_eq!(material.emissive_strength, 8.0);
    let coat = material.clearcoat.unwrap();
    assert_eq!([coat.factor, coat.roughness], [0.75, 0.125]);
    let sheen = material.sheen.unwrap();
    assert_eq!(sheen.color, [0.5, 0.25, 0.75]);
    assert_eq!(sheen.roughness, 0.625);

    let node = &scene.nodes[0];
    assert_eq!(node.name.as_deref(), Some("Lit"));
    assert_eq!(node.lights.len(), 1);
    let light = scene.light(node.lights[0]).unwrap();
    assert_eq!(light.kind, LightKind::Point { range: Some(8.0) });
    assert_eq!(light.color, [0.5; 3]);
    assert_eq!(light.intensity, 6.0);
    assert!(report.diagnostics.is_empty());
    assert_loaded_assets(&report, &["fuzz.gltf"]);
}

#[test]
fn quantized_seed_decodes_signed_components_with_four_byte_strides() {
    let report = gltf_seed(include_bytes!(
        "../corpus/gltf_import/quantized_attributes.gltfbin"
    ));
    let primitive = only_primitive(&report.scene);
    assert_eq!(report.scene.mesh_instances.len(), 1);
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert!(primitive.indices.is_none());
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[-3., 2., 1.], [5., 2., 1.], [-3., 6., 1.]]
    );
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex);
    assert_eq!(normals.values, [[-1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
    let [uv] = primitive.texcoords.as_slice() else {
        panic!("expected exactly one UV channel");
    };
    assert_eq!(uv.domain, AttributeDomain::Vertex);
    assert_eq!(
        uv.values,
        TexcoordValues::Vec2(vec![[-1., 1.], [0., -1.], [1., 0.]])
    );
    assert!(report.diagnostics.is_empty());
    assert_loaded_assets(&report, &["fuzz.gltf", "buffer.bin"]);
}

#[test]
fn implicit_zero_seed_materializes_positive_zero_and_implicit_alpha_without_sidecars() {
    let report = gltf_seed(include_bytes!(
        "../corpus/gltf_import/implicit_zero_attributes.gltf"
    ));
    let primitive = only_primitive(&report.scene);
    assert_eq!(primitive.topology, TopologyKind::Points);
    assert_eq!(primitive.face_count(), 3);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 0, 0][..]));
    let positions = primitive.positions.as_f32().unwrap();
    let [uv] = primitive.texcoords.as_slice() else {
        panic!("expected one UV channel");
    };
    let TexcoordValues::Vec2(uvs) = &uv.values else {
        panic!("expected two-dimensional UVs");
    };
    let [color] = primitive.colors.as_slice() else {
        panic!("expected one color channel");
    };
    assert_eq!(uv.domain, AttributeDomain::Vertex);
    assert_eq!(color.domain, AttributeDomain::Vertex);
    assert_eq!((positions.len(), uvs.len(), color.values.len()), (3, 3, 3));
    for vertex in 0..3 {
        assert_eq!(positions[vertex].map(f32::to_bits), [0; 3]);
        assert_eq!(uvs[vertex].map(f32::to_bits), [0; 2]);
        assert_eq!(
            color.values[vertex].map(f32::to_bits),
            [0, 0, 0, 1.0_f32.to_bits()]
        );
    }
    assert!(report.diagnostics.is_empty());
    assert_loaded_assets(&report, &["fuzz.gltf"]);
}

#[test]
fn triangle_seeds_agree_on_geometry_and_report_only_loaded_assets() {
    let strict = importer(GltfImporter::default(), PARSER_LIMITS).with_mode(ImportMode::Strict);
    for (seed, loaded, missing_bounds) in [
        (
            include_bytes!("../corpus/gltf_import/triangle.glb").as_slice(),
            ["fuzz.glb"].as_slice(),
            true,
        ),
        (
            include_bytes!("../corpus/gltf_import/triangle_data_uri.gltf").as_slice(),
            ["fuzz.gltf"].as_slice(),
            true,
        ),
        (
            include_bytes!("../corpus/gltf_import/triangle_external.gltfbin").as_slice(),
            ["fuzz.gltf", "buffer.bin"].as_slice(),
            false,
        ),
    ] {
        let report = gltf_seed(seed);
        let primitive = only_primitive(&report.scene);
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(
            primitive.positions.as_f32().unwrap(),
            [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
        );
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
        assert_loaded_assets(&report, loaded);
        if missing_bounds {
            let [warning] = report.diagnostics.as_slice() else {
                panic!("expected the missing POSITION bounds diagnostic");
            };
            assert_eq!(warning.code, "gltf-position-bounds");
            let error = strict.read_bytes(loaded[0], seed).unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains("missing min/max"))
            );
        } else {
            assert!(report.diagnostics.is_empty());
        }
    }
}

#[test]
fn lenient_mode_still_rejects_cycles_shared_children_and_misaligned_skin_data() {
    // Shift WEIGHTS_0 (FLOAT VEC4) from byteOffset 68 to 66 so total offset violates 4-byte FLOAT alignment.
    let misaligned_skin = include_str!("../corpus/gltf_import/skinned_data_uri.gltf").replacen(
        r#""byteOffset":68"#,
        r#""byteOffset":66"#,
        1,
    );
    for (seed, detail) in [
        (
            include_bytes!("../corpus/gltf_import/node_self_cycle.gltf").as_slice(),
            "cycle",
        ),
        (
            include_bytes!("../corpus/gltf_import/node_shared_child.gltf").as_slice(),
            "multiple incoming child links",
        ),
        (misaligned_skin.as_bytes(), "invalid accessor alignment"),
    ] {
        let error = read_gltf(seed, ImportMode::Lenient).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { message, .. } if message.contains(detail)),
            "{error:?}"
        );
    }
    let valid_skin = read_gltf(
        include_bytes!("../corpus/gltf_import/skinned_data_uri.gltf"),
        ImportMode::Lenient,
    )
    .unwrap();
    assert_eq!(valid_skin.scene.skins.len(), 1);
}

#[test]
fn aligned_skin_morph_animation_and_texture_seed_imports_without_recovery() {
    let seed = include_bytes!("../corpus/gltf_import/skinned_valid.gltf");
    let strict = read_gltf(seed, ImportMode::Strict).unwrap();
    let lenient = gltf_seed(seed);
    assert_eq!(strict.scene, lenient.scene);
    assert!(strict.diagnostics.is_empty() && lenient.diagnostics.is_empty());
    assert_loaded_assets(&strict, &["fuzz.gltf"]);
    let scene = &strict.scene;
    let primitive = only_primitive(scene);
    assert_eq!(primitive.face_count(), 2);
    assert_eq!(scene.meshes[0].default_morph_weights, [0.25]);
    assert_eq!(
        primitive.influences.as_ref().unwrap().row(0),
        Some(([0, 1, 0, 0].as_slice(), [0.75, 0.25, 0.0, 0.0].as_slice()))
    );
    assert_eq!(
        primitive.morph_deltas[0].positions,
        Some(MorphDelta::Dense(vec![
            [0.0; 3],
            [0.0, 0.0, 0.25],
            [0.0, 0.0, 0.5],
            [0.0; 3],
        ]))
    );
    let skin = &scene[scene.mesh_instances[0].skin.unwrap()];
    assert_eq!(skin.joints, [NodeId(0), NodeId(1)]);
    assert_eq!(skin.inverse_bind_matrices.len(), 2);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    assert!(clip.channels.iter().any(|channel| {
        channel.target == AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
            && channel.values
                == AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.25, 0.75],
                }
    }));
    assert!(
        matches!(&scene.images[0].data, ImageData::Encoded { bytes, .. } if bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    );
    assert_eq!(scene.materials[0].bindings.len(), 1);
}

#[test]
fn e3_seeds_import_vrm0_modern_pbr_and_xmp_in_strict_mode() {
    let vrm0 = read_gltf(
        include_bytes!("../corpus/gltf_import/vrm0_avatar.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    assert!(vrm0.diagnostics.is_empty());
    crate::support::assert_scene_reads(&vrm0.scene);
    assert_eq!(
        vrm0.scene.vrm.as_deref().unwrap().spec_version,
        baozi::scene::vrm::VrmSpecVersion::V0
    );

    let modern = read_gltf(
        include_bytes!("../corpus/gltf_import/materials_dispersion_diffuse_transmission.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    assert!(modern.diagnostics.is_empty());
    assert_eq!(modern.scene.materials[0].dispersion, Some(0.125));
    assert_eq!(
        modern.scene.materials[0]
            .diffuse_transmission
            .unwrap()
            .factor,
        0.5
    );

    let xmp = read_gltf(
        include_bytes!("../corpus/gltf_import/xmp_json_ld.gltf"),
        ImportMode::Strict,
    )
    .unwrap();
    assert!(xmp.diagnostics.is_empty());
    assert!(xmp.scene.metadata.contains_key("asset.KHR_xmp_json_ld"));
    assert!(xmp.scene.nodes[0].metadata.contains_key("KHR_xmp_json_ld"));
    assert!(xmp.scene.images[0].metadata.contains_key("KHR_xmp_json_ld"));
}
