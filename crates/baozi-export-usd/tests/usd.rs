use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, Camera, CameraProjection, CollisionRole,
    ColorChannel, ColorInterpretation, Image, ImageData, InfluenceRows, LegacyMaterial, Light,
    LogicalMesh, Mat4, Material, MeshInstanceId, MorphDelta, MorphTargetDeltas, MorphTargetInfo,
    Node, PbrMetallicRoughness, PbrSpecularGlossiness, Primitive, Quat, Scene, SceneSpace,
    ShadingModel, Skin, TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, Texture,
    TextureBinding, TextureRole, ToonFactors, TopologyKind, TypedAttribute, Vec3,
};
use baozi_eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi_export::{
    ExportErrorKind, ExportMode, ExportOptions, ExportRegistry, ExportedAssets, Exporter,
};
use baozi_export_usd::{UsdEncoding, UsdExportOptions, UsdExporter};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

const OUTPUTS: [&str; 3] = ["stage.usda", "stage.usdc", "stage.usdz"];
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(UsdExporter).unwrap();
    Exporter::new(registry)
}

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
    let exporter = exporter().with_mode(ExportMode::Strict);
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
fn every_encoding_keeps_vertex_and_corner_tangents_on_a_normal_mapped_mesh() {
    let exporter = exporter().with_mode(ExportMode::Strict);
    for (domain, interpolation, basis) in [
        (AttributeDomain::Vertex, "vertex", TangentBasis::SignInW),
        (
            AttributeDomain::Corner,
            "faceVarying",
            TangentBasis::MikkTSpace(2),
        ),
    ] {
        let mut scene = triangle_scene();
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: PNG.into(),
            media_type: Some("image/png".into()),
            uri: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material
            .bindings
            .push(TextureBinding::new(TextureRole::Normal, texture));
        let material = scene.add_material(material);
        let part = &mut scene.meshes[0].primitives[0];
        part.material = Some(material);
        part.positions = vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
        ]
        .into();
        part.indices = Some(vec![0, 1, 2, 1, 3, 2]);
        let uv = TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]),
        );
        let uv_count = if domain == AttributeDomain::Corner {
            11
        } else {
            1
        };
        part.texcoords = vec![uv; uv_count];
        let tangents = TangentAttribute::new(
            domain,
            [
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, -1.0],
                [-1.0, 0.0, 0.0, -1.0],
            ]
            .into_iter()
            .cycle()
            .take(part.domain_len(domain))
            .collect(),
            basis,
        );
        part.tangents = Some(tangents.clone());
        for name in OUTPUTS {
            let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
            assert!(report.diagnostics.is_empty(), "{name}");
            if name.ends_with(".usda") {
                let text = std::str::from_utf8(&assets.primary).unwrap();
                let (_, property) = text.split_once("float4[] primvars:tangents =").unwrap();
                assert!(property.lines().next().unwrap().ends_with("] ("));
                assert_eq!(
                    property.lines().nth(1).unwrap().trim(),
                    format!("interpolation = \"{interpolation}\"")
                );
                assert!(text.contains("string inputs:frame:tangentsPrimvarName = \"tangents\""));
            }
            let scene = readback(assets);
            let part = &scene.meshes[0].primitives[0];
            let restored = part.tangents.as_ref().unwrap();
            assert_eq!(restored.domain, tangents.domain);
            assert_eq!(restored.values, tangents.values);
            if domain == AttributeDomain::Corner {
                let set = restored.uv_set().unwrap() as usize;
                assert_eq!(part.texcoords[set].name.as_deref(), Some("st2"));
            } else {
                assert_eq!(restored.basis, basis);
            }
        }
    }
}

#[test]
fn all_encodings_keep_hidden_attachments_and_display_names_on_repeated_readback() {
    let source = br#"#usda 1.0
(defaultPrim = "Model"; metersPerUnit = 1)
def Xform "Model" (displayName = "Stage Label") {
    def Xform "Hidden" (displayName = "Closed Cabinet") {
        token visibility = "invisible"
        def Cube "Panel" (displayName = "Door Panel") {}
        def Cube "Detached" (displayName = "Detached Door") {
            uniform token[] xformOpOrder = ["!resetXformStack!"]
        }
        def Camera "Lens" (displayName = "Inspection Camera") {}
        def DistantLight "Lamp" (displayName = "Blue Lamp") {
            float inputs:angle = 0
            color3f inputs:color = (0.25, 0.5, 1)
        }
    }
}
"#;
    let initial = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes("source.usda", source)
        .unwrap();
    assert!(initial.diagnostics.is_empty());
    let exporter = exporter().with_mode(ExportMode::Strict);

    for name in OUTPUTS {
        let mut scene = initial.scene.clone();
        for _ in 0..2 {
            let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
            assert!(report.diagnostics.is_empty(), "{name}");
            if name.ends_with(".usda") {
                let text = std::str::from_utf8(&assets.primary).unwrap();
                assert_eq!(text.matches(r#"token visibility = "invisible""#).count(), 2);
            }
            scene = readback(assets);
            scene.validate().unwrap();
            assert_eq!(scene.name.as_deref(), Some("Stage Label"), "{name}");
            assert_eq!(
                scene
                    .meshes
                    .iter()
                    .map(|mesh| mesh.name.as_deref())
                    .collect::<Vec<_>>(),
                [Some("Door Panel"), Some("Detached Door")],
                "{name}"
            );
            assert_eq!(scene.mesh_instances.len(), 2, "{name}");
            assert_eq!(scene.cameras.len(), 1, "{name}");
            assert_eq!(
                scene.cameras[0].name.as_deref(),
                Some("Inspection Camera"),
                "{name}"
            );
            assert_eq!(scene.lights.len(), 1, "{name}");
            assert_eq!(scene.lights[0].name.as_deref(), Some("Blue Lamp"), "{name}");
            assert_eq!(scene.lights[0].color, [0.25, 0.5, 1.0], "{name}");
            let visibility = scene.compute_effective_visibility();
            assert!(
                scene.nodes_iter().all(|(id, node)| {
                    (node.mesh_instances.is_empty()
                        && node.cameras.is_empty()
                        && node.lights.is_empty())
                        || !visibility[id.index()]
                }),
                "{name}"
            );
        }
        let cabinet = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some("Closed Cabinet"))
            .unwrap()
            .0;
        assert!(!scene[cabinet].visible, "{name}");
        scene[cabinet].visible = true;
        assert!(
            scene.is_node_visible(scene.mesh_instances[0].node),
            "{name}"
        );
        assert!(
            !scene.is_node_visible(scene.mesh_instances[1].node),
            "{name}"
        );
        for node in &mut scene.nodes {
            node.visible = true;
        }
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty(), "{name}");
        let scene = readback(assets);
        assert_eq!(scene.mesh_instances.len(), 2, "{name}");
        assert_eq!(scene.cameras.len(), 1, "{name}");
        assert_eq!(scene.lights.len(), 1, "{name}");
        assert!(
            scene
                .compute_effective_visibility()
                .into_iter()
                .all(|visible| visible),
            "{name}"
        );
    }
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
    let exporter = exporter().with_mode(ExportMode::Strict);

    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(assets.sidecars.len(), usize::from(!name.ends_with(".usdz")));
        #[cfg(not(target_family = "wasm"))]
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

#[cfg(not(target_family = "wasm"))]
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
    part.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[2.0, 0.0, 0.0]],
            }))
            .with_normals(Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[0.5, 1.0, 0.0]],
            })),
    );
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
    let exporter = exporter().with_mode(ExportMode::Strict);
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
                let normals = actual.normals().unwrap();
                assert_eq!(normals, expected.normals().unwrap(), "{name} {time:?}");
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
    let exporter = exporter().with_mode(ExportMode::Strict);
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
    let error = exporter()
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
        let (assets, report) = exporter().export_to_memory(name, &scene).unwrap();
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
fn strip_and_fan_loss_is_independent_of_source_winding() {
    let strict = exporter().with_mode(ExportMode::Strict);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    for space in [SceneSpace::DIRECTX, SceneSpace::GLTF] {
        for topology in [TopologyKind::TriangleStrip, TopologyKind::TriangleFan] {
            let mut scene = triangle_scene();
            scene.space = space;
            scene.meshes[0].primitives.push(Primitive::new(
                topology,
                vec![
                    [4.0_f32, 0.0, 0.0],
                    [5.0, 0.0, 0.0],
                    [4.0, 1.0, 0.0],
                    [5.0, 1.0, 0.0],
                ]
                .into(),
            ));
            let mut output = Vec::new();
            let error = strict
                .export_to_writer(OUTPUTS[0], &scene, &mut output)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "usd.topology",
                    ..
                }
            ));
            assert!(output.is_empty());

            for name in OUTPUTS {
                let (assets, report) = lenient.export_to_memory(name, &scene).unwrap();
                assert_eq!(report.diagnostics.len(), 1);
                assert_eq!(report.diagnostics[0].code, "usd.topology");
                let restored = readback(assets);
                let primitive = &restored.meshes[0].primitives[0];
                assert_eq!(primitive.face_count(), 1);
                assert_eq!(primitive.positions.len(), 3);
            }
        }
    }
}

#[test]
fn omitted_and_faceless_primitives_do_not_trigger_deformation_losses_or_normal_offsets() {
    let exporter = exporter().with_mode(ExportMode::Lenient);
    for (topology, vertices, expected_loss) in [
        (TopologyKind::Points, 1, "usd.topology"),
        (TopologyKind::Lines, 2, "usd.topology"),
        (TopologyKind::Triangles, 1, "usd.faceless_deformation"),
    ] {
        let mut scene = triangle_scene();
        let mesh = &mut scene.meshes[0];
        mesh.morph_targets.push(MorphTargetInfo::default());
        mesh.default_morph_weights.push(0.0);
        let surface = &mut mesh.primitives[0];
        surface.normals = Some(TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![[0.0, 0.0, 1.0]; 3],
        ));
        let position_delta = MorphDelta::Sparse {
            indices: vec![1],
            values: vec![[2.0, 0.0, 0.0]],
        };
        surface
            .morph_deltas
            .push(MorphTargetDeltas::default().with_positions(Some(position_delta)));

        let count = vertices as usize;
        let mut part = Primitive::new(topology, vec![[0.0_f32; 3]; count].into());
        if topology == TopologyKind::Triangles {
            part.indices = Some(Vec::new());
        }
        part.influences = Some(InfluenceRows::new(
            (0..=vertices).collect(),
            vec![0; count],
            vec![1.0; count],
        ));
        part.normals = Some(TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![[0.0, 0.0, 1.0]; count],
        ));
        part.tangents = Some(TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![[1.0, 0.0, 0.0, 1.0]; count],
            TangentBasis::SignInW,
        ));
        part.morph_deltas.push(
            MorphTargetDeltas::default()
                .with_normals(Some(MorphDelta::Dense(vec![[0.5, 0.0, 0.0]; count])))
                .with_tangents(Some(MorphDelta::Dense(vec![[0.0, 0.5, 0.0]; count]))),
        );
        mesh.primitives.push(part);

        let (assets, report) = exporter.export_to_memory(OUTPUTS[0], &scene).unwrap();
        let codes: Vec<_> = report.diagnostics.iter().map(|entry| entry.code).collect();
        assert_eq!(codes, [expected_loss], "{topology:?}");
        let text = std::str::from_utf8(&assets.primary).unwrap();
        assert!(text.contains("pointIndices = [1]"), "{topology:?}");
        assert!(text.contains("offsets = [(2, 0, 0)]"), "{topology:?}");
        assert!(!text.contains("normalOffsets"), "{topology:?}");
    }
}

#[test]
fn faceless_parts_do_not_suppress_skinning_or_add_blend_shape_offsets() {
    let strict = exporter().with_mode(ExportMode::Strict);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    for space in [SceneSpace::GLTF, SceneSpace::WGPU] {
        let mut scene = triangle_scene();
        scene.space = space;
        let joint = scene.add_root_node(Node::new());
        let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
        scene.mesh_instances[0].skin = Some(skin);
        let mesh = &mut scene.meshes[0];
        mesh.morph_targets.push(MorphTargetInfo::default());
        mesh.default_morph_weights.push(1.0);
        let surface = &mut mesh.primitives[0];
        surface.influences = Some(InfluenceRows::new(
            vec![0, 1, 2, 3],
            vec![0; 3],
            vec![1.0; 3],
        ));
        surface.normals = Some(TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![[0.0, 0.0, 1.0]; 3],
        ));
        surface.morph_deltas.push(
            MorphTargetDeltas::default()
                .with_positions(Some(MorphDelta::Sparse {
                    indices: vec![1],
                    values: vec![[2.0, 0.0, 0.0]],
                }))
                .with_normals(Some(MorphDelta::Sparse {
                    indices: vec![1],
                    values: vec![[0.5, 0.0, 0.0]],
                })),
        );
        let mut faceless = Primitive::new(TopologyKind::Triangles, vec![[10.0_f32; 3]].into());
        faceless.indices = Some(Vec::new());
        faceless.normals = Some(TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![[0.0, 0.0, 1.0]],
        ));
        faceless.morph_deltas.push(
            MorphTargetDeltas::default()
                .with_positions(Some(MorphDelta::Dense(vec![[3.0, 4.0, 5.0]])))
                .with_normals(Some(MorphDelta::Dense(vec![[0.0, 0.5, 0.0]]))),
        );
        mesh.primitives.push(faceless);

        for name in OUTPUTS {
            let mut bytes = Vec::new();
            let error = strict
                .export_to_writer(name, &scene, &mut bytes)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "usd.faceless_deformation",
                    ..
                }
            ));
            assert!(bytes.is_empty(), "{name}");

            let (assets, report) = lenient.export_to_memory(name, &scene).unwrap();
            assert_eq!(report.diagnostics.len(), 1, "{name}");
            assert_eq!(report.diagnostics[0].code, "usd.faceless_deformation");
            let restored = readback(assets);
            assert!(restored.mesh_instances[0].skin.is_some(), "{name}");
            let part = &restored.meshes[0].primitives[0];
            assert_eq!(part.positions.len(), 3, "{name}");
            let evaluated = deformed(&restored, None);
            let sign = if space == SceneSpace::WGPU { -1.0 } else { 1.0 };
            assert_eq!(evaluated.positions[1], [sign * 3.0, 0.0, 0.0], "{name}");
            assert!(sign * evaluated.normals().unwrap()[1][0] > 0.0, "{name}");
        }
    }
}

#[test]
fn checks_every_attachment_id_even_when_others_are_placed() {
    let mut placed = triangle_scene();
    let joint = placed.add_root_node(Node::new());
    let camera = placed.add_camera(Camera::new(CameraProjection::Orthographic {
        xmag: 2.0,
        ymag: 1.0,
        znear: 0.25,
        zfar: 100.0,
    }));
    let light = placed.add_light(Light::default());
    let skin = placed.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    placed.nodes[0].cameras.push(camera);
    placed.nodes[0].lights.push(light);
    placed.mesh_instances[0].skin = Some(skin);
    placed.meshes[0].primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));

    let strict = exporter().with_mode(ExportMode::Strict);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    let (_, report) = strict.export_to_memory(OUTPUTS[0], &placed).unwrap();
    assert!(report.diagnostics.is_empty());
    for code in [
        "usd.unplaced_camera",
        "usd.unplaced_light",
        "usd.unplaced_skin",
    ] {
        let mut scene = placed.clone();
        match code {
            "usd.unplaced_camera" => {
                scene.add_camera(Camera::default());
            }
            "usd.unplaced_light" => {
                scene.add_light(Light::default());
            }
            "usd.unplaced_skin" => {
                let unused = scene[skin].clone();
                scene.add_skin(unused);
            }
            _ => unreachable!(),
        }
        let error = strict.export_to_memory(OUTPUTS[0], &scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. }
            if *actual == code),
            "{error}"
        );
        for name in OUTPUTS {
            let (assets, report) = lenient.export_to_memory(name, &scene).unwrap();
            assert_eq!(report.diagnostics.len(), 1);
            assert_eq!(report.diagnostics[0].code, code);
            let restored = readback(assets);
            assert_eq!(restored.cameras.len(), 1);
            assert_eq!(restored.lights.len(), 1);
            assert_eq!(restored.skins.len(), 1);
        }
    }
}

fn empty_skinned_meshes() -> Scene {
    let mut scene = triangle_scene();
    scene.meshes[0].primitives[0].positions = Default::default();
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    scene.mesh_instances[0].skin = Some(skin);

    let mesh = scene.add_mesh(LogicalMesh::new(Vec::new()));
    let node = scene.roots[0];
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene
}

fn assert_unplaced_skin(error: &ExportErrorKind) {
    assert!(
        matches!(
            error,
            ExportErrorKind::UnsupportedFeature {
                code: "usd.unplaced_skin",
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn skipped_collision_only_instances_do_not_activate_skins_or_skel_root() {
    let mut scene = triangle_scene();
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let proxy = &mut scene.mesh_instances[0];
    proxy.skin = Some(skin);
    proxy.collision_role = CollisionRole::Collision;
    let mesh = proxy.mesh;
    scene[mesh].primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));

    let strict = exporter().with_mode(ExportMode::Strict);
    let (assets, report) = strict.export_to_memory(OUTPUTS[0], &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let text = std::str::from_utf8(&assets.primary).unwrap();
    assert!(text.contains("def SkelRoot"));
    assert!(text.contains("PhysicsCollisionAPI"));

    let visual_only = strict.with_option(UsdExportOptions::default().with_physics(false));
    for name in OUTPUTS {
        let (assets, report) = visual_only.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty(), "{name}");
        if name.ends_with(".usda") {
            let text = std::str::from_utf8(&assets.primary).unwrap();
            assert!(!text.contains("SkelRoot"));
        }
        let restored = readback(assets);
        assert!(restored.mesh_instances.is_empty(), "{name}");
        assert!(restored.skins.is_empty(), "{name}");
    }

    let empty = scene.add_mesh(LogicalMesh::new(Vec::new()));
    let visible = scene.add_mesh_instance(scene.roots[0], empty).unwrap();
    scene[visible].skin = Some(skin);
    scene[visible].collision_role = CollisionRole::VisualAndCollision;
    let error = visual_only
        .export_to_memory(OUTPUTS[0], &scene)
        .unwrap_err();
    assert_unplaced_skin(error.kind());

    scene[empty] = scene[mesh].clone();
    let (assets, report) = visual_only.export_to_memory(OUTPUTS[0], &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    assert!(
        std::str::from_utf8(&assets.primary)
            .unwrap()
            .contains("def SkelRoot")
    );
    let restored = readback(assets);
    assert_eq!(restored.skins.len(), 1);
    assert_eq!(restored.mesh_instances.len(), 1);
    assert!(restored.mesh_instances[0].skin.is_some());
}

#[test]
fn empty_skinned_meshes_fail_strict_before_writing() {
    let scene = empty_skinned_meshes();
    let exporter = exporter().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let mut bytes = Vec::new();
        let error = exporter
            .export_to_writer(name, &scene, &mut bytes)
            .unwrap_err();
        assert_unplaced_skin(error.kind());
        assert!(bytes.is_empty(), "{name}");
    }
}

#[test]
fn empty_skinned_meshes_report_loss_in_lenient_mode() {
    let scene = empty_skinned_meshes();
    let exporter = exporter().with_mode(ExportMode::Lenient);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1, "{name}");
        assert_eq!(report.diagnostics[0].code, "usd.unplaced_skin");
        let restored = readback(assets);
        assert!(restored.meshes.is_empty(), "{name}");
        assert!(restored.skins.is_empty(), "{name}");
    }
}

#[test]
fn empty_skinned_meshes_do_not_hide_a_real_skin_binding() {
    let mut scene = empty_skinned_meshes();
    let mut triangle = triangle_scene().meshes.pop().unwrap();
    triangle.primitives[0].influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mesh = scene.add_mesh(triangle);
    let node = scene.roots[0];
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].skin = scene.mesh_instances[0].skin;

    let exporter = exporter().with_mode(ExportMode::Strict);
    let (assets, report) = exporter.export_to_memory(OUTPUTS[0], &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let restored = readback(assets);
    assert_eq!(restored.skins.len(), 1);
    assert_eq!(restored.mesh_instances.len(), 1);
    assert!(restored.mesh_instances[0].skin.is_some());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn empty_skinned_meshes_preserve_existing_atomic_outputs() {
    let scene = empty_skinned_meshes();
    let exporter = exporter().with_mode(ExportMode::Strict);
    let folder = tempfile::tempdir().unwrap();
    for name in OUTPUTS {
        let path = folder.path().join(name);
        std::fs::write(&path, b"current USD output").unwrap();
        let error = exporter.export_to_file(&path, &scene).unwrap_err();
        assert_unplaced_skin(error.kind());
        assert_eq!(std::fs::read(&path).unwrap(), b"current USD output");
    }
    assert_eq!(folder.path().read_dir().unwrap().count(), OUTPUTS.len());
}

#[test]
fn unlit_base_color_reports_only_the_shading_model_loss() {
    let mut scene = triangle_scene();
    let mut material = Material::default();
    material.shading_model = ShadingModel::Unlit;
    material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        base_color: [0.25, 0.5, 0.75, 1.0],
        metallic: 0.0,
        roughness: 0.25,
    });
    let id = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(id);

    for name in OUTPUTS {
        let (_, report) = exporter()
            .with_mode(ExportMode::Lenient)
            .export_to_memory(name, &scene)
            .unwrap();
        assert_eq!(
            report.diagnostics.len(),
            1,
            "{name}: {:?}",
            report.diagnostics
        );
        assert_eq!(report.diagnostics[0].code, "usd.shading_model");
    }
}

#[test]
fn authored_unsupported_material_factors_are_reported_even_at_defaults() {
    let strict = exporter().with_mode(ExportMode::Strict);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    let mut scene = triangle_scene();
    let id = scene.add_material(Material::default());
    scene.meshes[0].primitives[0].material = Some(id);
    let mut specular = Material::default();
    specular.shading_model = ShadingModel::PbrSpecularGlossiness;
    specular.pbr_metallic_roughness = Some(PbrMetallicRoughness::default());
    specular.pbr_specular_glossiness = Some(PbrSpecularGlossiness::default());
    let mut non_primary_spec = Material::default();
    non_primary_spec.pbr_specular_glossiness = Some(PbrSpecularGlossiness::default());
    let mut non_primary_phong = Material::default();
    non_primary_phong.legacy = Some(LegacyMaterial::default());
    let mut toon_mat = Material::default();
    toon_mat.toon = Some(ToonFactors::default());
    let mut dispersion_mat = Material::default();
    dispersion_mat.dispersion = Some(0.1);
    let mut diffuse_tx_mat = Material::default();
    diffuse_tx_mat.diffuse_transmission =
        Some(baozi_core::DiffuseTransmissionFactors::new(0.25, [1.0; 3]));
    let mut non_primary_mr = specular.clone();
    non_primary_mr.pbr_metallic_roughness = Some(PbrMetallicRoughness {
        metallic: 0.25,
        ..PbrMetallicRoughness::default()
    });
    for (material, loss) in [
        (Material::default(), None),
        (specular, None),
        (non_primary_spec, Some("non-primary specular-glossiness")),
        (non_primary_phong, Some("non-primary Phong")),
        (toon_mat, Some("toon")),
        (dispersion_mat, Some("dispersion")),
        (diffuse_tx_mat, Some("diffuse transmission")),
        (non_primary_mr, Some("non-primary metallic-roughness")),
    ] {
        let model = material.shading_model.clone();
        scene[id] = material;
        let assets = if let Some(factors) = loss {
            let error = strict.export_to_memory(OUTPUTS[0], &scene).unwrap_err();
            let ExportErrorKind::UnsupportedFeature {
                code: "usd.material_factors",
                message,
            } = error.kind()
            else {
                panic!("{factors}: {error}");
            };
            assert!(message.contains(factors), "{message}");

            let (assets, report) = lenient.export_to_memory(OUTPUTS[0], &scene).unwrap();
            let [diagnostic] = report.diagnostics.as_slice() else {
                panic!("{factors}: {:?}", report.diagnostics);
            };
            assert_eq!(diagnostic.code, "usd.material_factors");
            assert!(diagnostic.message.contains(factors), "{diagnostic}");
            assets
        } else {
            let (assets, report) = strict.export_to_memory(OUTPUTS[0], &scene).unwrap();
            assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
            assets
        };
        assert_eq!(readback(assets).materials[0].shading_model, model);
    }
}

#[test]
fn max_near_with_infinite_far_exports_a_valid_clipping_range() {
    let mut scene = triangle_scene();
    let camera = scene.add_camera(Camera::new(CameraProjection::Perspective {
        yfov: 0.75,
        aspect_ratio: Some(1.5),
        znear: f32::MAX,
        zfar: None,
    }));
    scene.nodes[0].cameras.push(camera);
    let strict = exporter().with_mode(ExportMode::Strict);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    for name in OUTPUTS {
        let error = strict.export_to_memory(name, &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "usd.camera_projection",
                ..
            }
        ));
        let (assets, report) = lenient.export_to_memory(name, &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.camera_projection");
        let restored = readback(assets);
        let CameraProjection::Perspective { znear, zfar, .. } = restored.cameras[0].projection
        else {
            panic!("expected the preserved perspective camera");
        };
        assert_eq!(znear, f32::MAX.next_down());
        assert_eq!(zfar, Some(f32::MAX));
    }
}

#[test]
fn mixed_uv_widths_do_not_connect_float2_readers_to_promoted_primvars() {
    let mut scene = triangle_scene();
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: PNG.into(),
        media_type: Some("image/png".into()),
        uri: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let textured = scene.add_material(material);
    let other = scene.add_material(Material::default());
    let parts = &mut scene.meshes[0].primitives;
    parts[0].material = Some(textured);
    parts[0].texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.25, 0.75]; 3]),
    ));
    let mut sibling = parts[0].clone();
    sibling.material = Some(other);
    sibling.texcoords[0].values = TexcoordValues::Vec3(vec![[0.5, 0.75, 0.625]; 3]);
    let lenient = exporter().with_mode(ExportMode::Lenient);
    let unplaced = LogicalMesh::new(vec![parts[0].clone(), sibling.clone()]);
    scene.add_mesh(unplaced);
    let (assets, report) = lenient.export_to_memory(OUTPUTS[0], &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.unplaced_mesh");
    assert_eq!(readback(assets).textures.len(), 1);
    scene.meshes.pop().unwrap();

    scene.meshes[0].primitives.push(sibling);
    for name in OUTPUTS {
        let (assets, report) = lenient.export_to_memory(name, &scene).unwrap();
        let codes = report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code)
            .collect::<Vec<_>>();
        assert!(codes.contains(&"usd.texcoord_width"));
        assert!(codes.contains(&"usd.texture_coordinates"));
        assert!(assets.sidecars.is_empty());
        let restored = readback(assets);
        assert!(restored.textures.is_empty());
        let parts = &restored.meshes[0].primitives;
        assert_eq!(parts.len(), 2);
        for expected in [[0.25, 0.25, 0.0], [0.5, 0.25, 0.625]] {
            assert!(parts.iter().any(|part| {
                matches!(&part.texcoords[0].values, TexcoordValues::Vec3(values)
                    if values.contains(&expected))
            }));
        }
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
            let error = exporter()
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
            let (assets, report) = exporter().export_to_memory(name, &scene).unwrap();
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
        .with_option(UsdExportOptions::default().with_encoding(UsdEncoding::Usdc));
    let exporter = exporter();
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
    let exporter = exporter();
    let options = ExportOptions::new().with_format_id("usd");
    let layer = options
        .clone()
        .with_option(UsdExportOptions::new(UsdEncoding::Usda));
    let package = options.with_option(UsdExportOptions::new(UsdEncoding::Usdz));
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

#[test]
fn rotated_scaled_inverse_bind_matrices_roundtrip_as_exact_affine_usd_transforms() {
    let mut scene = triangle_scene();
    let joint = scene
        .add_child_node(scene.roots[0], {
            let mut node = Node::new();
            node.name = Some("Joint0".into());
            node
        })
        .unwrap();
    // Arbitrary rotated, non-uniformly scaled, translated affine matrix whose general 4x4
    // cofactor inverse drifts from exact [0, 0, 0, 1] in the homogeneous row.
    let inverse_bind = Mat4::from_trs(
        Vec3::new(1.37, -2.81, 0.93),
        Quat::from_xyzw(0.271, -0.493, 0.618, 0.549),
        Vec3::new(0.73, 1.41, 0.89),
    );
    let skin = scene.add_skin(Skin::new(vec![joint], vec![inverse_bind]));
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
    let exporter = exporter().with_mode(ExportMode::Strict);
    for name in OUTPUTS {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty(), "{name}");
        let restored = readback(assets);
        assert_eq!(restored.skins.len(), 1, "{name}");
        let actual = deformed(&restored, None).positions;
        let expected = deformed(&scene, None).positions;
        for (actual, expected) in actual.iter().flatten().zip(expected.iter().flatten()) {
            assert!(
                (actual - expected).abs() <= 1e-4,
                "{name}: {actual} vs {expected}"
            );
        }
    }
}
