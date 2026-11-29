use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Camera, CameraProjection, ColorChannel,
    ColorInterpretation, Image, ImageData, InfluenceRows, LogicalMesh, Material, MeshInstanceId,
    MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, PbrMetallicRoughness, Primitive, Quat,
    Scene, SceneSpace, Skin, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole,
    TopologyKind, TypedAttribute, Vec3,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_export::{
    ExportErrorKind, ExportMode, ExportOptions, ExportedAssets, Exporter,
    formats::{UsdEncoding, UsdOptions},
};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

const OUTPUTS: [&str; 3] = ["stage.usda", "stage.usdc", "stage.usdz"];
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn triangle_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let surface = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![surface]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[test]
fn standalone_usda_encodes_a_triangle() {
    let scene = triangle_scene();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let (assets, report) = exporter.export_to_memory("triangle.usda", &scene).unwrap();
    assert_eq!(report.format.id, "usd");
    assert!(report.diagnostics.is_empty());
    assert!(assets.primary.starts_with(b"#usda 1.0"));
    assert!(
        String::from_utf8(assets.primary)
            .unwrap()
            .contains("def Mesh")
    );
}

fn readback(assets: ExportedAssets) -> Scene {
    let path = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary);
    for (name, data) in assets.sidecars {
        io.insert(AssetPath::new(&name).unwrap(), data);
    }
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    assert_eq!(report.format.id, "usd");
    assert!(
        report.diagnostics.is_empty(),
        "{path}: {:?}",
        report.diagnostics
    );
    report.scene
}

#[test]
fn all_encodings_preserve_subsets_textures_units_and_camera() {
    let mut scene = triangle_scene();
    scene.space = SceneSpace {
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::BLENDER
    };
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: PNG.into(),
        media_type: Some("image/png".into()),
        uri: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut surface = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0; 4],
        metallic: 0.25,
        roughness: 0.5,
    });
    surface
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    surface.name = Some("Paint".into());
    let paint = scene.add_material(surface);
    let red = scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0, 0.0, 0.0, 1.0],
        metallic: 0.0,
        roughness: 0.75,
    }));
    let parts = &mut scene.meshes[0].primitives;
    parts[0].material = Some(paint);
    let uvs = vec![[0.125, 0.25], [1.0, 0.0], [0.0, 1.0]];
    parts[0].texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs.clone()),
    ));
    let mut other = parts[0].clone();
    other.positions = vec![[1.0_f32, 1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]].into();
    other.material = Some(red);
    parts.push(other);
    let camera = scene.add_camera(Camera::new(CameraProjection::Orthographic {
        xmag: 4.0,
        ymag: 2.0,
        znear: 0.25,
        zfar: 100.0,
    }));
    scene.nodes[0].cameras.push(camera);
    let exporter = Exporter::default().with_mode(ExportMode::Strict);

    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(assets.sidecars.len(), usize::from(!name.ends_with(".usdz")));
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        if !assets.sidecars.is_empty() {
            assert_native_sidecar_transactions(&exporter, &scene, &assets);
        }
        let restored = readback(assets);
        assert_eq!(restored.space, scene.space);
        assert_eq!(restored.compute_bounds(), scene.compute_bounds());
        assert_eq!(restored.meshes[0].primitives.len(), 2);
        assert_eq!(restored.cameras[0].projection, scene.cameras[0].projection);
        let parts = &restored.meshes[0].primitives;
        let at_corner = |corner| {
            parts
                .iter()
                .find(|part| part.positions.as_f32().unwrap().contains(&corner))
                .unwrap()
        };
        let textured = at_corner([0.0; 3]);
        let red = &restored[at_corner([1.0, 1.0, 0.0]).material.unwrap()];
        assert_eq!(
            red.pbr_metallic_roughness.unwrap().base_color,
            [1.0, 0.0, 0.0, 1.0]
        );
        assert!(red.binding(TextureRole::BaseColor).is_none());
        let material = &restored[textured.material.unwrap()];
        let binding = material.binding(TextureRole::BaseColor).unwrap();
        assert_eq!(material.pbr_metallic_roughness.unwrap().metallic, 0.25);
        let mapped = &textured.texcoords[binding.uv_set as usize];
        let TexcoordValues::Vec2(values) = &mapped.values else {
            panic!("expected float2 UVs")
        };
        assert!(values.contains(&uvs[0]));
        let ImageData::Encoded { bytes, .. } = &restored[restored[binding.texture].image].data
        else {
            panic!("expected the actual texture bytes")
        };
        assert_eq!(&**bytes, PNG);
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn assert_native_sidecar_transactions(exporter: &Exporter, scene: &Scene, assets: &ExportedAssets) {
    use std::{
        fs, io,
        time::{Duration, SystemTime},
    };

    let folder = tempfile::tempdir().unwrap();
    let primary = folder.path().join(&assets.primary_name);
    let [(name, bytes)] = assets.sidecars.as_slice() else {
        panic!("expected one texture sidecar");
    };
    let sidecar = folder.path().join(name);
    fs::write(&sidecar, bytes).unwrap();
    let stamp = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&sidecar)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(stamp))
        .unwrap();
    let modified = fs::metadata(&sidecar).unwrap().modified().unwrap();
    exporter.export_to_file(&primary, scene).unwrap();
    assert_eq!(fs::read(&primary).unwrap(), assets.primary);
    assert_eq!(
        modified,
        fs::metadata(&sidecar).unwrap().modified().unwrap()
    );

    fs::write(&primary, b"current USD layer").unwrap();
    fs::write(&sidecar, b"current texture").unwrap();
    let error = exporter.export_to_file(&primary, scene).unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::Asset { name: asset, source }
        if asset == name && source.kind() == io::ErrorKind::AlreadyExists)
    );
    assert_eq!(fs::read(&primary).unwrap(), b"current USD layer");
    assert_eq!(fs::read(&sidecar).unwrap(), b"current texture");
    assert_eq!(folder.path().read_dir().unwrap().count(), 2);
}

#[test]
fn skeletal_and_morph_motion_roundtrips_at_keys_and_between_them() {
    let mut scene = triangle_scene();
    let mut parent = Node::new();
    parent.transform = translation(3.0);
    let parent = scene.add_root_node(parent);
    let mut joint = Node::new();
    joint.transform = translation(2.0);
    let joint = scene.add_child_node(parent, joint).unwrap();
    let skin = scene.add_skin(Skin::new(vec![joint], vec![translation(-4.0).to_matrix()]));
    scene.mesh_instances[0].skin = Some(skin);
    let mesh = &mut scene.meshes[0];
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.25);
    let part = &mut mesh.primitives[0];
    part.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    part.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    part.morph_deltas.push(MorphTargetDeltas {
        positions: Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[2.0, 0.0, 0.0]],
        }),
        normals: Some(MorphDelta::Sparse {
            indices: vec![0],
            values: vec![[0.5, 1.0, 0.0]],
        }),
        ..MorphTargetDeltas::default()
    });
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(parent),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[3.0, 0.0, 0.0], [5.0, 0.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0)),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 1.0],
                },
            ),
        ],
    ));
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for is_skinned in [true, false] {
        if !is_skinned {
            scene.mesh_instances[0].skin = None;
            scene.skins.clear();
            scene.meshes[0].primitives[0].influences = None;
        }
        for name in OUTPUTS {
            let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
            assert!(report.diagnostics.is_empty());
            let restored = readback(assets);
            assert_eq!(restored.mesh_instances[0].skin.is_some(), is_skinned);
            for time in [None, Some(0.0), Some(0.25), Some(0.5), Some(1.0)] {
                let actual = deformed(&restored, time);
                let expected = deformed(&scene, time);
                assert_eq!(actual.positions, expected.positions, "{name} {time:?}");
                let normals = actual.normals.unwrap();
                assert_eq!(normals, expected.normals.unwrap(), "{name} {time:?}");
                assert_eq!(&normals[1..], &[[0.0, 0.0, 1.0]; 2]);
                assert_eq!(normals[0][0] > 0.0, time != Some(0.0));
            }
        }
    }
}

fn translation(x: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        scale: Vec3::ONE,
        rotation: Quat::IDENTITY,
    }
}

fn deformed(scene: &Scene, time: Option<f64>) -> EvaluatedPrimitive {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(scene).unwrap();
    if let Some(time) = time {
        evaluator
            .evaluate_clip(scene, AnimationClipId(0), time, &mut pose)
            .unwrap();
    }
    let mut geometry = EvaluatedPrimitive::default();
    evaluator
        .deform_primitive_at(scene, &pose, MeshInstanceId(0), 0, 0, &mut geometry)
        .unwrap();
    geometry
}

#[test]
fn joint_labels_accept_empty_text_and_times_stay_with_their_trs_property() {
    let mut scene = triangle_scene();
    let mut joint = Node::new();
    joint.name = Some(String::new());
    let joint = scene.add_root_node(joint);
    let skin = scene.add_skin(Skin::new(vec![joint], vec![baozi_core::Mat4::IDENTITY]));
    scene.mesh_instances[0].skin = Some(skin);
    scene.meshes[0].primitives[0].normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    scene.meshes[0].primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(joint),
                AnimationInterpolation::Linear,
                vec![0.0, 0.3, 1.0],
                AnimationValues::Vec3(vec![[0.0; 3], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeScale(joint),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[1.0; 3], [2.0; 3]]),
            ),
        ],
    ));
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        let restored = readback(assets);
        assert_eq!(
            restored[restored.skins[0].joints[0]].name.as_deref(),
            Some("")
        );
        for time in [Some(0.2), Some(0.3), Some(0.7)] {
            let actual = deformed(&restored, time).positions;
            let expected = deformed(&scene, time).positions;
            for (actual, expected) in actual.iter().flatten().zip(expected.iter().flatten()) {
                assert!((actual - expected).abs() <= 1e-6, "{name} {time:?}");
            }
        }
    }
    scene.animations[0].channels[1].values = AnimationValues::Vec3(vec![[1.0; 3], [1.1; 3]]);
    let error = exporter.export_to_memory(OUTPUTS[0], &scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "usd.skel_scale_precision",
            ..
        }
    ));
}

#[test]
fn strict_rejects_unrepresentable_topology_before_writing_and_lenient_reports_it() {
    let mut scene = triangle_scene();
    scene.meshes[0].primitives[0] =
        Primitive::new(TopologyKind::Points, vec![[1.0_f32, 2.0, 3.0]].into());
    let mut bytes = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_writer("stage.usda", &scene, &mut bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "usd.topology",
            ..
        }
    ));
    assert!(bytes.is_empty());
    for name in OUTPUTS {
        let (assets, report) = Exporter::default().export_to_memory(name, &scene).unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|warning| warning.code == "usd.topology")
        );
        assert!(readback(assets).meshes.is_empty());
    }
}

#[test]
fn strict_rejects_unrepresentable_labels_but_lenient_writes_valid_labels() {
    for kind in ["node", "uv", "color"] {
        let mut scene = triangle_scene();
        let primitive = &mut scene.meshes[0].primitives[0];
        match kind {
            "uv" => {
                let mut channel = TexcoordChannel::new(
                    AttributeDomain::Vertex,
                    TexcoordValues::Vec2(vec![[0.0; 2]; 3]),
                );
                channel.name = Some("Front\0Panel".into());
                primitive.texcoords.push(channel);
            }
            "color" => {
                let mut channel = ColorChannel::new(
                    AttributeDomain::Vertex,
                    ColorInterpretation::LinearColor,
                    vec![[1.0; 4]; 3],
                );
                channel.name = Some("Front\0Panel".into());
                primitive.colors.push(channel);
            }
            _ => scene.nodes[0].name = Some("Front\0Panel".into()),
        }
        for name in OUTPUTS {
            let error = Exporter::default()
                .with_mode(ExportMode::Strict)
                .export_to_memory(name, &scene)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "usd.label",
                    ..
                }
            ));
            let (assets, report) = Exporter::default().export_to_memory(name, &scene).unwrap();
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|warning| warning.code == "usd.label")
            );
            assert_eq!(readback(assets).meshes.len(), 1);
        }
    }
}

#[test]
fn explicit_encoding_accepts_usd_but_not_a_conflicting_concrete_extension() {
    let scene = triangle_scene();
    let options = ExportOptions::new()
        .with_format_id("usd")
        .with_option(UsdOptions::new(UsdEncoding::Usdc));
    let exporter = Exporter::default();
    let (assets, _) = exporter
        .export_to_memory_with("stage.usd", &scene, &options)
        .unwrap();
    assert!(assets.primary.starts_with(b"PXR-USDC"));
    assert_eq!(readback(assets).meshes.len(), 1);
    let error = exporter
        .export_to_memory_with("stage.usda", &scene, &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
}

#[test]
fn a_generic_usd_extension_accepts_layers_but_not_packages() {
    let scene = triangle_scene();
    let exporter = Exporter::default();
    let options = ExportOptions::new().with_format_id("usd");
    let layer = options
        .clone()
        .with_option(UsdOptions::new(UsdEncoding::Usda));
    let package = options.with_option(UsdOptions::new(UsdEncoding::Usdz));
    for name in ["stage.usd", "stage.USD"] {
        let (assets, _) = exporter
            .export_to_memory_with(name, &scene, &layer)
            .unwrap();
        assert!(assets.primary.starts_with(b"#usda 1.0"));
        assert_eq!(readback(assets).meshes.len(), 1);

        let mut bytes = Vec::new();
        let error = exporter
            .export_to_writer_with(name, &scene, &mut bytes, &package)
            .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
        assert!(bytes.is_empty());
    }
}
