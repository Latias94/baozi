use baozi::SharedBytes;
use baozi::scene::{
    AlphaMode, AttributeDomain, AuthoredTransform, Axis, ColorChannel, ColorInterpretation, Image,
    ImageData, ImageId, InfluenceRows, LocalAxes, Material, MipmapFilter, MorphDelta, MorphMode,
    MorphTargetDeltas, MorphTargetInfo, Node, NodeId, PbrMetallicRoughness, PixelFormat, Positions,
    Sampler, SamplerId, Scene, ShadingModel, Skin, SkinId, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, TexelFilter, Texture, TextureAddressMode, TextureBinding,
    TextureBlendOp, TextureChannel, TextureChannelSwizzle, TextureId, TextureRole,
    TextureTransform,
};
use baozi::{Mat4, Quat, Vec3};
use baozi_asset_consumer::evaluate;
use baozi_render_wgpu::{CameraInput, RenderSettings, RenderedFrame};

use super::{camera, center, common, directional, factors, quad};

#[test]
fn png_and_lossless_webp_survive_strict_meshopt_glb_with_identical_gpu_readback() {
    use baozi::export::formats::GltfCompression;
    use baozi::image_codec::TextureTranscoder;
    use baozi::{ExportMode, Exporter, ImportMode, Importer, Pipeline};

    let mut source = quad();
    let settings = camera(&mut source);
    channels(
        &mut source,
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    factors(&mut source.materials[0], [1.0; 4]);
    texture(&mut source, 4, 4, &[110, 48, 202, 255].repeat(16));
    let mut base = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
    base.uv_set = 1;
    source.materials[0].bindings = vec![base];

    let renderer = common::renderer();
    let expected = renderer.render(&source, None, 0.0, settings).unwrap();
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let exporter = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(GltfCompression::Meshopt);
    for (codec, mime) in [
        (TextureTranscoder::png(), "image/png"),
        (TextureTranscoder::webp(), "image/webp"),
    ] {
        let mut scene = source.clone();
        Pipeline::new()
            .with(codec.into_pass())
            .run(&mut scene)
            .unwrap();
        let (bytes, _) = exporter.export_to_bytes("textured.glb", &scene).unwrap();
        let report = importer.read_bytes("textured.glb", &bytes).unwrap();
        assert!(report.diagnostics.is_empty());
        let ImageData::Encoded { media_type, .. } = &report.scene.images[0].data else {
            panic!("expected a GLB image");
        };
        assert_eq!(media_type.as_deref(), Some(mime));
        let actual = renderer.render(&report.scene, None, 0.0, settings).unwrap();
        assert_eq!(expected.draw_ids, actual.draw_ids);
        assert_eq!(expected.linear_rgba, actual.linear_rgba);
    }
}

#[test]
fn openusd_textured_surfaces_match_gpu_readback_in_every_encoding() {
    use baozi::Pipeline;
    use baozi::image_codec::TextureTranscoder;

    let mut source = quad();
    let settings = RenderSettings {
        width: 48,
        height: 48,
        camera: CameraInput::Eye([0.0, 0.0, 2.0]),
    };
    source.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    source.materials[0].pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color: [0.5, 0.75, 1.0, 0.75],
        metallic: 0.75,
        roughness: 0.75,
    });
    source.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.375 };
    directional(&mut source, LocalAxes::default());
    channels(
        &mut source,
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    texture(
        &mut source,
        2,
        2,
        &[
            160, 128, 96, 255, 160, 128, 96, 255, 160, 128, 96, 0, 160, 128, 96, 0,
        ],
    );
    source.textures[0].sampler = None;
    source.samplers.clear();
    let mut base = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
    base.uv_set = 1;
    base.transform.offset = [0.125, 0.0].into();
    base.strength = 0.5;
    source.materials[0].bindings.push(base);
    let packed_image = source.add_image(Image::new(ImageData::Pixels {
        width: 2,
        height: 2,
        format: PixelFormat::Rgba8,
        bytes: SharedBytes::from([0, 160, 32, 255, 0, 255, 240, 255].repeat(2)),
    }));
    let packed_texture = source.add_texture(Texture::new(packed_image));
    let mut packed = TextureBinding::new(TextureRole::MetallicRoughness, packed_texture);
    packed.uv_set = 1;
    source.materials[0].bindings.push(packed);
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(&mut source)
        .unwrap();
    let renderer = common::renderer();
    let expected = renderer.render(&source, None, 0.0, settings).unwrap();
    let probes = [(17, 17), (30, 17), (24, 30)];
    let pixels = |frame: &RenderedFrame| probes.map(|(x, y)| frame.pixel(x, y).unwrap());
    let [left, right, cutout] = pixels(&expected);
    assert!(expected.draws[0].visible_pixels > 100);
    assert_eq!([left[3], right[3]], [1.0; 2]);
    assert!((left[0] - right[0]).abs() > 0.01);
    assert_eq!(cutout, [0.0; 4]);
    let actual = openusd_roundtrips(&source).map(|(file, scene)| {
        let actual = renderer.render(&scene, None, 0.0, settings).unwrap();
        (
            file,
            pixels(&actual),
            expected.draw_ids == actual.draw_ids,
            expected.linear_rgba == actual.linear_rgba,
        )
    });
    assert!(
        actual
            .iter()
            .all(|(_, _, coverage, color)| *coverage && *color),
        "expected sampled pixels {:?}, got {actual:?}",
        pixels(&expected),
    );
}

#[test]
fn openusd_material_subsets_shade_distinct_visible_pixels_in_every_encoding() {
    let mut source = quad();
    let settings = RenderSettings {
        width: 48,
        height: 48,
        camera: CameraInput::Eye([0.0, 0.0, 2.0]),
    };
    source.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    factors(&mut source.materials[0], [1.0, 0.0, 0.0, 1.0]);
    let green = source.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.0, 1.0, 0.0, 1.0],
        metallic: 0.0,
        roughness: 1.0,
    }));
    directional(&mut source, LocalAxes::default());
    let parts = &mut source.meshes[0].primitives;
    let mut right = parts[0].clone();
    right.material = Some(green);
    for (part, offset) in [(&mut parts[0], -0.5), (&mut right, 0.5)] {
        let Positions::F32(points) = &mut part.positions else {
            unreachable!();
        };
        for point in points {
            point[0] = point[0] * 0.5 + offset;
        }
    }
    parts.push(right);

    let renderer = common::renderer();
    let probes = |frame: &RenderedFrame| [18, 30].map(|x| frame.pixel(x, 24).unwrap());
    let expected = renderer.render(&source, None, 0.0, settings).unwrap();
    let [red, green] = probes(&expected);
    assert!(red[0] - red[1] > 0.1 && green[1] - green[0] > 0.1);
    for (file, scene) in openusd_roundtrips(&source) {
        assert_eq!(scene.meshes[0].primitives.len(), 2, "{file}");
        let actual = renderer.render(&scene, None, 0.0, settings).unwrap();
        assert_eq!(actual.draws.len(), 2, "{file}");
        assert!(
            actual.draws.iter().all(|draw| draw.visible_pixels > 0),
            "{file}"
        );
        assert_eq!(probes(&actual), [red, green], "{file}");
    }
}

fn openusd_roundtrips(source: &Scene) -> [(&'static str, Scene); 3] {
    use baozi::{AssetPath, ExportMode, Exporter, ImportMode, Importer, MemoryAssetIo};

    let importer = Importer::default().with_mode(ImportMode::Strict);
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    ["scene.usda", "scene.usdc", "scene.usdz"].map(|file| {
        let (assets, report) = exporter.export_to_memory(file, source).unwrap();
        assert!(
            report.diagnostics.is_empty(),
            "{file}: {:?}",
            report.diagnostics
        );
        let path = AssetPath::new(file).unwrap();
        let mut io = MemoryAssetIo::new();
        io.insert(path.clone(), assets.primary);
        for (name, data) in assets.sidecars {
            io.insert(AssetPath::new(&name).unwrap(), data);
        }
        let readback = importer.read_asset(&io, &path).unwrap();
        assert!(
            readback.diagnostics.is_empty(),
            "{file}: {:?}",
            readback.diagnostics
        );
        (file, readback.scene)
    })
}

#[test]
fn uv1_transform_swizzle_vertex_color_and_transfer_reach_sampled_pixels() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    texture(
        &mut scene,
        2,
        2,
        &[
            255, 0, 0, 255, 128, 64, 192, 255, 0, 255, 0, 255, 0, 0, 255, 255,
        ],
    );
    channels(&mut scene, [[0.25, 0.25]; 4]);
    scene.meshes[0].primitives[0].colors.push(ColorChannel {
        name: Some("COLOR_0".into()),
        domain: AttributeDomain::Vertex,
        color_space: ColorInterpretation::LinearColor,
        values: vec![[0.5, 1.0, 0.25, 1.0]; 4],
    });
    factors(&mut scene.materials[0], [0.5, 1.0, 1.0, 1.0]);
    let mut base = binding(
        TextureRole::BaseColor,
        TextureChannelSwizzle::Three([
            TextureChannel::Blue,
            TextureChannel::Red,
            TextureChannel::One,
        ]),
        ColorInterpretation::SrgbColor,
    );
    base.transform.offset = [0.5, 0.0].into();
    base.strength = 0.5;
    scene.materials[0].bindings = vec![base];
    let renderer = common::renderer();
    let srgb = renderer.render(&scene, None, 0.0, settings).unwrap();
    // sRGB 192 -> 0.527115; sRGB 128 -> 0.215861. Apply base, vertex and binding factors.
    center(&srgb, [0.065_889_4, 0.107_930_3, 0.125, 1.0], 0.001);
    scene.materials[0].bindings[0].color_interpretation = ColorInterpretation::LinearColor;
    let linear = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&linear, [24.0 / 255.0, 64.0 / 255.0, 0.125, 1.0], 0.001);
    assert_eq!(srgb.draw_ids, linear.draw_ids);
}

#[test]
fn uv_transforms_change_normal_map_lighting_without_changing_coverage() {
    let mut scene = quad();
    let settings = camera(&mut scene);
    channels(&mut scene, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    texture(&mut scene, 1, 1, &[255, 128, 255, 255]);
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    factors(&mut scene.materials[0], [0.5, 0.5, 0.5, 1.0]);
    directional(
        &mut scene,
        LocalAxes {
            right: Axis::NegZ,
            up: Axis::PosY,
            forward: Axis::NegX,
        },
    );
    let normal = binding(
        TextureRole::Normal,
        TextureChannelSwizzle::RGB,
        ColorInterpretation::Data,
    );
    scene.materials[0].bindings = vec![normal];
    let renderer = common::renderer();
    let lit = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert!(lit.pixel(16, 16).unwrap()[0] > 0.10);
    scene.materials[0].bindings[0].transform = TextureTransform {
        scale: [-1.0, 1.0].into(),
        offset: [1.0, 0.0].into(),
        ..TextureTransform::IDENTITY
    };
    let mirrored = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&mirrored, [0.0, 0.0, 0.0, 1.0], 0.0001);
    assert_eq!(lit.draw_ids, mirrored.draw_ids);

    scene.materials[0].bindings[0].transform = TextureTransform {
        rotation: std::f32::consts::FRAC_PI_2,
        ..TextureTransform::IDENTITY
    };
    let rotated_fallback = renderer.render(&scene, None, 0.0, settings).unwrap();
    scene.meshes[0].primitives[0].tangents = Some(TangentAttribute {
        domain: AttributeDomain::Vertex,
        basis: TangentBasis::SignInW,
        values: vec![[1.0, 0.0, 0.0, 1.0]; 4],
    });
    let rotated_authored = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(rotated_authored.draw_ids, lit.draw_ids);
    let rotated = rotated_fallback.pixel(16, 16).unwrap();
    assert!(lit.pixel(16, 16).unwrap()[0] - rotated[0] > 0.10);
    center(&rotated_authored, rotated, 0.001);
}

#[test]
fn normal_mapping_uses_mikk_tangents_for_the_selected_uv_set() {
    let (mut scene, settings) = bitangent_probe();
    // A constant UV stream makes the shader's derivative frame unavailable.
    channels(&mut scene, [[0.25, 0.5]; 4]);
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .basis = TangentBasis::MikkTSpace(1);
    let renderer = common::renderer();
    let matching = renderer.render(&scene, None, 0.0, settings).unwrap();
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .basis = TangentBasis::MikkTSpace(0);
    let mismatched = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(matching.draw_ids, mismatched.draw_ids);
    assert!(matching.pixel(16, 16).unwrap()[0] - mismatched.pixel(16, 16).unwrap()[0] > 0.10);
}

#[test]
fn baking_uvs_preserves_existing_and_singular_normal_map_frames() {
    use baozi::{Pipeline, PostProcessFlags as Flags};

    let (mut scene, settings) = bitangent_probe();
    channels(&mut scene, [[0.25, 0.5]; 4]);
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .basis = TangentBasis::MikkTSpace(1);
    scene.materials[0].bindings[0].transform.offset = [0.25, 0.0].into();
    let mut color = binding(
        TextureRole::BaseColor,
        TextureChannelSwizzle::RGB,
        ColorInterpretation::LinearColor,
    );
    color.transform.offset = [0.0, 0.25].into();
    scene.materials[0].bindings.push(color);
    let renderer = common::renderer();
    let before = renderer.render(&scene, None, 0.0, settings).unwrap();
    let pipeline = Pipeline::from_flags(
        Flags::BAKE_TEXTURE_TRANSFORMS | Flags::GENERATE_TANGENTS | Flags::UNIFY_AND_JOIN_VERTICES,
    );
    pipeline.run(&mut scene).unwrap();
    assert_eq!(scene.materials[0].bindings[0].uv_set, 1);
    assert_eq!(scene.materials[0].bindings[1].uv_set, 2);
    assert_eq!(
        scene.materials[0].bindings[1].transform,
        TextureTransform::IDENTITY
    );
    let after = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert!(before.draw_ids == after.draw_ids);
    center(&after, before.pixel(16, 16).unwrap(), 0.001);

    let (mut scene, settings) = bitangent_probe();
    scene.meshes[0].primitives[0].tangents = None;
    scene.materials[0].bindings[0].transform.scale = [0.0, 1.0].into();
    let before = renderer.render(&scene, None, 0.0, settings).unwrap();
    pipeline.run(&mut scene).unwrap();
    assert_eq!(scene.materials[0].bindings[0].transform.scale.x, 0.0);
    let after = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert!(before.draw_ids == after.draw_ids);
    center(&after, before.pixel(16, 16).unwrap(), 0.001);
}

#[test]
fn tangent_sign_changes_normal_map_lighting_in_gpu_readback() {
    use baozi::postprocess::{GenerateTangents, Pipeline, UnifyAndJoinVertices};

    let (mut scene, settings) = bitangent_probe();
    let renderer = common::renderer();
    let positive = renderer.render(&scene, None, 0.0, settings).unwrap();
    let authored = scene.meshes[0].primitives[0].tangents.clone();
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let reflected = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(reflected.draw_ids, positive.draw_ids);
    center(&reflected, positive.pixel(16, 16).unwrap(), 0.002);
    scene.nodes[0].transform = AuthoredTransform::IDENTITY;
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .values
        .fill([1.0, 0.0, 0.0, -1.0]);
    let negative = renderer.render(&scene, None, 0.0, settings).unwrap();
    scene.meshes[0].primitives[0].tangents = None;
    let fallback = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(positive.draw_ids, negative.draw_ids);
    assert_eq!(negative.draw_ids, fallback.draw_ids);
    let bright = positive.pixel(16, 16).unwrap()[0];
    let dark = negative.pixel(16, 16).unwrap()[0];
    assert!(
        bright - dark > 0.10,
        "positive w: {bright}, negative w: {dark}"
    );
    center(&positive, fallback.pixel(16, 16).unwrap(), 0.001);
    let mut generated = scene.clone();
    Pipeline::new()
        .with(GenerateTangents::default().with_uv_set(1))
        .with(UnifyAndJoinVertices)
        .run(&mut generated)
        .unwrap();
    let generated = renderer.render(&generated, None, 0.0, settings).unwrap();
    center(&generated, positive.pixel(16, 16).unwrap(), 0.001);

    scene.meshes[0].primitives[0].tangents = authored;
    scene.materials[0].bindings[0].transform = TextureTransform {
        scale: [1.0, -1.0].into(),
        offset: [0.0, 1.0].into(),
        ..TextureTransform::IDENTITY
    };
    let mirrored_uv = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&mirrored_uv, negative.pixel(16, 16).unwrap(), 0.001);
    scene.meshes[0].primitives[0]
        .tangents
        .as_mut()
        .unwrap()
        .values
        .fill([0.0, 0.0, 1.0, -1.0]);
    let invalid = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&invalid, mirrored_uv.pixel(16, 16).unwrap(), 0.001);
}

#[test]
fn authored_generated_and_fbx_tangents_render_identically_after_glb_roundtrip() {
    use baozi::image_codec::TextureTranscoder;
    use baozi::postprocess::{
        ConvertSpace, GenerateTangents, Pipeline, Triangulate, UnifyAndJoinVertices,
    };
    use baozi::{ExportMode, Exporter, ImportMode, Importer};

    let (mut authored, settings) = bitangent_probe();
    authored.materials[0].bindings[0].uv_set = 0;
    let uv = &mut authored.meshes[0].primitives[0].texcoords;
    uv.remove(0);
    uv[0].name = Some("TEXCOORD_0".into());
    authored.lights[0].local_axes.right = Axis::NegX;
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(&mut authored)
        .unwrap();
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let mut fbx = importer
        .read_bytes("tangent-frame.fbx", include_bytes!("tangent-frame.fbx"))
        .unwrap()
        .into_scene();
    let imported = &fbx.meshes[0].primitives[0];
    assert!(imported.bitangents.is_some());
    assert_eq!(
        imported.tangents.as_ref().unwrap().basis,
        TangentBasis::SignInW
    );
    Pipeline::new()
        .with(ConvertSpace::gltf())
        .with(Triangulate)
        .run(&mut fbx)
        .unwrap();

    let mut from_fbx = authored.clone();
    let mut primitive = fbx.meshes.swap_remove(0).primitives.swap_remove(0);
    primitive.material = authored.meshes[0].primitives[0].material;
    from_fbx.meshes[0].primitives[0] = primitive;
    let mut generated = authored.clone();
    generated.meshes[0].primitives[0].tangents = None;
    Pipeline::new()
        .with(GenerateTangents::default())
        .with(UnifyAndJoinVertices)
        .run(&mut generated)
        .unwrap();

    let renderer = common::renderer();
    let expected = renderer.render(&authored, None, 0.0, settings).unwrap();
    for (source, policy) in [
        (authored, ExportMode::Strict),
        (generated, ExportMode::Strict),
        (from_fbx, ExportMode::Lenient),
    ] {
        let (bytes, _) = Exporter::default()
            .with_mode(policy)
            .export_to_bytes("tangents.glb", &source)
            .unwrap();
        let roundtrip = importer
            .read_bytes("tangents.glb", &bytes)
            .unwrap()
            .into_scene();
        let tangents = roundtrip.meshes[0].primitives[0].tangents.as_ref().unwrap();
        assert_eq!(tangents.basis, TangentBasis::SignInW);
        assert!(tangents.values.iter().all(|tangent| tangent[3] == 1.0));
        let actual = renderer.render(&roundtrip, None, 0.0, settings).unwrap();
        assert_eq!(actual.draw_ids, expected.draw_ids);
        assert_eq!(actual.linear_rgba, expected.linear_rgba);
    }
}

#[test]
fn morphed_tangent_shades_in_the_blended_skin_frame() {
    let (mut scene, settings) = bitangent_probe();
    let mut joints = Vec::new();
    for (x_scale, y_scale, z_scale) in [(1.0, 0.75, 0.5), (3.0, 1.25, -1.5)] {
        let id = NodeId(scene.nodes.len().try_into().unwrap());
        joints.push(id);
        scene.roots.push(id);
        scene.nodes.push({
            let mut node = Node::new();
            node.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
                [0.0, -x_scale, 0.0, 0.0],
                [y_scale, 0.0, 0.0, 0.0],
                [0.0, 0.0, z_scale, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]));
            node
        });
    }
    scene.skins.push(Skin::new(joints, vec![Mat4::IDENTITY; 2]));
    scene.mesh_instances[0].skin = Some(SkinId(0));
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets
        .push(MorphTargetInfo::default().with_mode(MorphMode::Absolute));
    mesh.default_morph_weights = vec![1.0];
    mesh.primitives[0].morph_deltas.push(
        MorphTargetDeltas::default()
            .with_normals(Some(MorphDelta::Dense(vec![[1.0, 0.0, 1.0]; 4])))
            .with_tangents(Some(MorphDelta::Sparse {
                indices: vec![0, 1, 2, 3],
                values: vec![[0.0, 1.0, 0.0]; 4],
            })),
    );
    mesh.primitives[0].influences = Some(InfluenceRows {
        offsets: vec![0, 2, 4, 6, 8],
        joints: [0, 1].repeat(4),
        weights: vec![0.5; 8],
    });

    let sampled = evaluate(&scene, None, 0.0).unwrap();
    let inv_length = 17.0_f32.sqrt().recip();
    common::near(
        sampled.draws[0].normals.as_ref().unwrap()[0],
        [0.0, -inv_length, -4.0 * inv_length],
        0.00001,
    );
    common::near(
        sampled.draws[0].tangents.as_ref().unwrap()[0],
        [1.0, 0.0, 0.0, -1.0],
        0.00001,
    );
    let renderer = common::renderer();
    // The blended skin matrix has negative determinant (z' = -0.5 * z), so the reflected
    // single-sided quad now faces -Z: back-face culled from +Z and visible from -Z.
    let culled = renderer.render(&scene, None, 0.0, settings).unwrap();
    assert_eq!(culled.draws[0].visible_pixels, 0);
    assert_eq!(culled.pixel(16, 16).unwrap()[0], 0.0);
    let back_camera = common::camera(
        &mut scene,
        [0.0, 0.0, -2.0],
        LocalAxes {
            right: Axis::NegX,
            up: Axis::PosY,
            forward: Axis::PosZ,
        },
        1.0,
    );
    let front_settings = RenderSettings {
        camera: CameraInput::Node(back_camera),
        ..settings
    };
    let morphed = renderer.render(&scene, None, 0.0, front_settings).unwrap();
    scene.meshes[0].default_morph_weights[0] = 0.0;
    let rest = renderer.render(&scene, None, 0.0, front_settings).unwrap();
    assert!(morphed.draws[0].visible_pixels > 0);
    assert_eq!(morphed.draw_ids, rest.draw_ids);
    let bright = morphed.pixel(16, 16).unwrap()[0];
    let dark = rest.pixel(16, 16).unwrap()[0];
    assert!(bright - dark > 0.07, "morphed: {bright}, rest: {dark}");
}

fn bitangent_probe() -> (Scene, RenderSettings) {
    let mut scene = quad();
    let settings = camera(&mut scene);
    channels(&mut scene, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    texture(&mut scene, 1, 1, &[128, 255, 255, 255]);
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    factors(&mut scene.materials[0], [0.5, 0.5, 0.5, 1.0]);
    directional(
        &mut scene,
        LocalAxes {
            right: Axis::PosX,
            up: Axis::PosZ,
            forward: Axis::NegY,
        },
    );
    scene.materials[0].bindings = vec![binding(
        TextureRole::Normal,
        TextureChannelSwizzle::RGB,
        ColorInterpretation::Data,
    )];
    scene.meshes[0].primitives[0].tangents = Some(TangentAttribute {
        domain: AttributeDomain::Vertex,
        basis: TangentBasis::SignInW,
        values: vec![[1.0, 0.0, 0.0, 1.0]; 4],
    });
    (scene, settings)
}

#[test]
fn sampler_magnification_changes_subtexel_interpolation() {
    // Allow the 8-bit subtexel precision used by llvmpipe and final half-float rounding.
    const INTERPOLATED_UNORM8_TOLERANCE: f32 = 0.5 / 255.0 + 0.00025;
    let mut scene = quad();
    let settings = camera(&mut scene);
    channels(&mut scene, [[0.375, 0.5]; 4]);
    texture(&mut scene, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
    factors(&mut scene.materials[0], [1.0; 4]);
    scene.materials[0].bindings = vec![binding(
        TextureRole::BaseColor,
        TextureChannelSwizzle::RGBA,
        ColorInterpretation::LinearColor,
    )];
    let renderer = common::renderer();
    let nearest = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(&nearest, [1.0, 0.0, 0.0, 1.0], 0.0001);
    scene.samplers[0].magnification = TexelFilter::Linear;
    let linear = renderer.render(&scene, None, 0.0, settings).unwrap();
    center(
        &linear,
        [0.75, 0.0, 0.25, 1.0],
        INTERPOLATED_UNORM8_TOLERANCE,
    );
    assert_eq!(nearest.draw_ids, linear.draw_ids);

    // Raw R and RG input follows texture channel semantics, including constant alpha.
    for (format, raw, expected) in [
        (PixelFormat::R8, &[255, 0][..], [0.75, 0.0, 0.0, 1.0]),
        (
            PixelFormat::Rg8,
            &[255, 0, 0, 255][..],
            [0.75, 0.25, 0.0, 1.0],
        ),
    ] {
        scene.images[0].data = ImageData::Pixels {
            width: 2,
            height: 1,
            format,
            bytes: SharedBytes::from(raw),
        };
        let frame = renderer.render(&scene, None, 0.0, settings).unwrap();
        center(&frame, expected, INTERPOLATED_UNORM8_TOLERANCE);
    }
}

fn channels(scene: &mut Scene, uv: [[f32; 2]; 4]) {
    scene.meshes[0].primitives[0].texcoords = vec![
        TexcoordChannel {
            name: Some("TEXCOORD_0".into()),
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0; 2]; 4]),
        },
        TexcoordChannel {
            name: Some("TEXCOORD_1".into()),
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(uv.to_vec()),
        },
    ];
}

fn texture(scene: &mut Scene, width: u32, height: u32, rgba: &[u8]) {
    scene.images.push({
        let mut image = Image::new(ImageData::Pixels {
            width,
            height,
            format: PixelFormat::Rgba8,
            bytes: SharedBytes::from(rgba),
        });
        image.name = None;
        image.metadata = Default::default();
        image
    });
    scene.samplers.push({
        let mut sampler = Sampler::default();
        sampler.magnification = TexelFilter::Nearest;
        sampler.minification = TexelFilter::Nearest;
        sampler.mipmap = MipmapFilter::None;
        sampler.address_u = TextureAddressMode::ClampToEdge;
        sampler.address_v = TextureAddressMode::ClampToEdge;
        sampler
    });
    scene.textures.push({
        let mut texture = Texture::new(ImageId(0));
        texture.sampler = Some(SamplerId(0));
        texture.name = None;
        texture.metadata = Default::default();
        texture
    });
}

fn binding(
    role: TextureRole,
    swizzle: TextureChannelSwizzle,
    color_interpretation: ColorInterpretation,
) -> TextureBinding {
    {
        let mut binding = TextureBinding::new(role, TextureId(0));
        binding.uv_set = 1;
        binding.swizzle = swizzle;
        binding.color_interpretation = color_interpretation;
        binding.strength = 1.0;
        binding.transform = TextureTransform::IDENTITY;
        binding.blend_op = TextureBlendOp::Replace;
        binding
    }
}
