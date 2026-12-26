#![cfg(all(feature = "export", feature = "format-gltf"))]
#![forbid(unsafe_code)]

use baozi_core::SharedBytes;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use baozi::export::ExportedAssets;
use baozi::export::formats::{
    GltfBufferLayout, GltfCompression, GltfExportExtension, GltfExportExtensionContext,
    GltfExportExtensions, GltfExtensionTarget, GltfImageLayout,
};
use baozi::export::{
    ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, ExportMode, ExportOption,
    ExportOptions, ExportRegistry, Exporter, FormatExporter,
};
use baozi::formats::gltf::GltfStrictPreset;
use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AnisotropyFactors, AttributeDomain, AuthoredTransform, Camera, ColorChannel,
    ColorInterpretation, CustomAttribute, CustomAttributeData, EulerOrder, FrontFaceWinding, Image,
    ImageData, ImageId, InfluenceRows, Light, LightId, LightKind, LogicalMesh, Mat4, Material,
    MaterialId, MaterialVariant, MaterialVariantId, MeshId, MeshInstance, MeshInstanceId,
    MetadataMap, MetadataValue, MorphDelta, MorphTargetDeltas, MorphTargetInfo, Node, NodeId,
    PbrMetallicRoughness, Primitive, Quat, Scene, SceneSpace, Skin, SkinId, TexcoordChannel,
    TexcoordValues, Texture, TextureBinding, TextureId, TextureRole, TopologyKind, TypedAttribute,
    UvOrigin, Vec3,
};
#[cfg(feature = "format-vrm")]
use baozi_core::{ShadingModel, ToonFactors};
use baozi_format_gltf::GltfImporter;
#[cfg(feature = "format-vrm")]
use baozi_format_gltf::{GltfOptions, GltfSceneSelection};
use baozi_import::{AssetPath, FormatRegistry, ImportMode, Importer, MemoryAssetIo};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[cfg(feature = "eval")]
#[path = "gltf_export/sparse_morph.rs"]
mod sparse_morph;
#[path = "gltf_export/spec_gloss.rs"]
mod spec_gloss;

const NODE_VISIBILITY: &str = "KHR_node_visibility";
const NODE_VISIBILITY_EXTRAS: &str = "gltf.node_visibility.extras";

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(ImportMode::Strict)
}

fn exporter() -> Exporter {
    Exporter::default().with_mode(ExportMode::Strict)
}

#[test]
fn repaired_node_rotation_roundtrips_under_both_facade_strict_presets() {
    let authored = br#"{
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}], "nodes":[{"rotation":[0,0,0,1.0000001]}]
    }"#;
    let scene = baozi::Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_bytes("authored.gltf", authored)
        .unwrap()
        .scene;
    assert_eq!(
        scene.nodes[0].transform,
        AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 1.000_000_1),
            scale: Vec3::ONE,
        }
    );

    for filename in ["rotation.gltf", "rotation.glb"] {
        let (bytes, report) = exporter().export_to_bytes(filename, &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        for preset in [GltfStrictPreset::KhronosValidator, GltfStrictPreset::Exact] {
            let imported = baozi::Importer::default()
                .with_mode(ImportMode::Strict)
                .with_option(preset)
                .read_bytes(filename, &bytes)
                .unwrap_or_else(|error| panic!("{filename} with {preset:?}: {error}"));
            assert_eq!(
                imported.scene.nodes[0].transform,
                AuthoredTransform::IDENTITY
            );
            assert!(imported.diagnostics.is_empty());
        }
    }
}

fn without_source_indices(mut scene: Scene) -> Scene {
    scene.clear_source_provenance();
    scene
}

fn primitive() -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-1.0_f32, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]].into(),
    );
    primitive.indices = Some(vec![0, 1, 2]);
    primitive
}

fn triangle_scene(primitive: Primitive) -> Scene {
    Scene {
        name: Some("Export scene".into()),
        space: SceneSpace::GLTF,
        roots: vec![NodeId(0)],
        nodes: vec![{
            let mut node = Node::default();
            node.mesh_instances = vec![MeshInstanceId(0)];
            node
        }],
        meshes: vec![LogicalMesh::new(vec![primitive])],
        mesh_instances: vec![MeshInstance::new(MeshId(0), NodeId(0))],
        ..Scene::default()
    }
}

#[cfg(feature = "eval")]
#[test]
fn baked_skin_winding_follows_the_joint_frame_under_a_shared_reflected_parent() {
    let mut triangle = primitive();
    triangle.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    triangle.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mirror = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let mut parent = Node::new();
    parent.transform = mirror;
    let parent = scene.add_root_node(parent);
    let mesh_node = scene.add_child_node(parent, Node::new()).unwrap();
    let joint = scene.add_child_node(parent, Node::new()).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
    let instance = scene.add_mesh_instance(mesh_node, mesh).unwrap();
    let mut skin = Skin::new(vec![joint], vec![Mat4::IDENTITY]);
    skin.skeleton = Some(parent);
    let skin = scene.add_skin(skin);
    scene[instance].skin = Some(skin);
    let clip = scene.add_animation(AnimationClip::new(0.0, Vec::new()));

    for (inverse_bind, indices) in [(Mat4::IDENTITY, [0, 2, 1]), (mirror.to_matrix(), [0, 1, 2])] {
        scene.skins[skin.index()].inverse_bind_matrices[0] = inverse_bind;
        let baked = baozi::eval::bake_frame(&scene, clip, 0.0).unwrap();
        let (glb, _) = exporter().export_to_bytes("baked.glb", &baked).unwrap();
        let roundtrip = importer().read_bytes("baked.glb", &glb).unwrap().scene;
        let primitive = &roundtrip.meshes[0].primitives[0];
        assert_eq!(primitive.indices.as_deref(), Some(indices.as_slice()));
        let [first, second, third] =
            indices.map(|index| Vec3::from(primitive.positions.as_f32().unwrap()[index as usize]));
        let normals = &primitive.normals.as_ref().unwrap().values;
        assert_eq!(normals, &[[0.0, 0.0, 1.0]; 3]);
        assert!((second - first).cross(third - first).dot(normals[0].into()) > 0.0);
    }
}

#[cfg(feature = "postprocess")]
#[test]
fn generated_tangents_roundtrip_with_the_authored_gltf_image_up_sign() {
    use baozi::postprocess::{GenerateTangents, Pipeline, UnifyAndJoinVertices};
    use baozi_core::{TangentAttribute, TangentBasis};

    let mut primitive = primitive();
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [1.0 / 3.0, 0.0]]),
    ));
    let mut generated = triangle_scene(primitive.clone());
    Pipeline::new()
        .with(GenerateTangents::default())
        .with(UnifyAndJoinVertices)
        .run(&mut generated)
        .unwrap();
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; 3],
        TangentBasis::SignInW,
    ));
    let authored = triangle_scene(primitive);
    for scene in [authored, generated] {
        let (bytes, _) = exporter().export_to_bytes("frame.glb", &scene).unwrap();
        let read = importer().read_bytes("frame.glb", &bytes).unwrap();
        let frame = read.scene.meshes[0].primitives[0]
            .tangents
            .as_ref()
            .unwrap();
        assert_eq!(frame.basis, TangentBasis::SignInW);
        assert_eq!(frame.values.len(), 3);
        for &[x, y, z, sign] in &frame.values {
            assert_eq!(sign, 1.0);
            assert!((x - 1.0).abs() <= 1e-6 && y.abs() <= 1e-6 && z.abs() <= 1e-6);
        }
    }
}

#[test]
fn uv_origin_conversion_preserves_anisotropy_rotation_keys() {
    let mut primitive = primitive();
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0; 2], [1.0, 0.0], [0.0, 1.0]]),
    ));
    let mut scene = triangle_scene(primitive);
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    let factors = AnisotropyFactors {
        strength: 0.5,
        rotation: 0.25,
    };
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    material.anisotropy = Some(factors);
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
    let target = AnimationTarget::Pointer(
        "/materials/0/extensions/KHR_materials_anisotropy/anisotropyRotation".into(),
    );
    let values = AnimationValues::Scalar(vec![0.25, -0.75]);
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            target.clone(),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            values.clone(),
        )],
    ));

    let (data, _) = exporter()
        .export_to_bytes("anisotropy.glb", &scene)
        .unwrap();
    let imported = importer().read_bytes("anisotropy.glb", &data).unwrap();
    assert_eq!(imported.scene.space.uv_origin, Some(UvOrigin::TopLeft));
    assert_eq!(imported.scene.materials[0].anisotropy, Some(factors));
    assert_eq!(
        imported.scene.meshes[0].primitives[0].texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]])
    );
    let channel = &imported.scene.animations[0].channels[0];
    assert_eq!(channel.target, target);
    assert_eq!(channel.values, values);
}

#[test]
fn static_visibility_and_extension_extras_roundtrip_strictly() {
    let source = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [NODE_VISIBILITY],
        "scenes": [{"nodes": [0, 2]}],
        "scene": 0,
        "nodes": [
            {
                "children": [1],
                "extras": {"tag": "node"},
                "extensions": {NODE_VISIBILITY: {"visible": false, "extras": {"tag": [true, null]}}}
            },
            {"name": "Default visibility"},
            {
                "extras": {"tag": false},
                "extensions": {NODE_VISIBILITY: {"extras": null}}
            }
        ]
    });
    let scene = validate_gltf_output("source.gltf", &serde_json::to_vec(&source).unwrap());
    assert!(!scene.nodes[0].visible);
    assert!(scene.nodes[1].visible);
    assert!(scene.nodes[2].visible);
    assert_eq!(
        scene.nodes[2].metadata.get(NODE_VISIBILITY_EXTRAS),
        Some(&MetadataValue::Null)
    );
    assert!(!scene.metadata.contains_key(NODE_VISIBILITY));
    assert!(
        scene
            .nodes
            .iter()
            .all(|node| !node.metadata.contains_key(NODE_VISIBILITY))
    );

    let (bytes, report) = exporter()
        .export_to_bytes("visibility.gltf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["extensionsUsed"], json!([NODE_VISIBILITY]));
    assert!(doc.get("extensionsRequired").is_none());
    assert!(doc["nodes"][1].get("extensions").is_none());
    for index in [0, 2] {
        assert_eq!(
            doc["nodes"][index]["extensions"],
            source["nodes"][index]["extensions"]
        );
        assert_eq!(
            doc["nodes"][index]["extras"],
            source["nodes"][index]["extras"]
        );
    }
    let copy = validate_gltf_output("visibility.gltf", &bytes);
    assert_eq!(copy.nodes, scene.nodes);
}

#[test]
fn animated_visibility_roundtrips_on_source_nodes_with_split_attachments() {
    let mut scene = triangle_scene(primitive());
    let root = NodeId(0);
    scene[root].visible = false;
    scene.add_mesh_instance(root, MeshId(0)).unwrap();
    let first_camera = scene.add_camera(Camera::default());
    let second_camera = scene.add_camera(Camera::default());
    scene[root].cameras = vec![first_camera, second_camera];
    let first_light = scene.add_light(Light::default());
    let second_light = scene.add_light(Light::default());
    scene[root].lights = vec![first_light, second_light];
    let child = scene.add_child_node(root, Node::new()).unwrap();
    let extras = MetadataValue::Map(MetadataMap::from([(
        "author".into(),
        MetadataValue::Bool(true),
    )]));
    scene[child]
        .metadata
        .insert(NODE_VISIBILITY_EXTRAS.into(), extras.clone());
    let visibility = |node: NodeId, samples| {
        AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/nodes/{}/extensions/{NODE_VISIBILITY}/visible",
                node.0
            )),
            AnimationInterpolation::Step,
            vec![0.0, 1.0, 2.0],
            AnimationValues::Bool(samples),
        )
    };
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![
            visibility(root, vec![true, false, true]),
            visibility(child, vec![false, true, false]),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(child),
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0; 3], [2.0, 0.0, 0.0]]),
            ),
        ],
    ));

    let (bytes, report) = exporter()
        .export_to_bytes("visibility.glb", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc = assert_glb(&bytes);
    assert_eq!(
        doc["extensionsUsed"],
        json!([
            "KHR_animation_pointer",
            "KHR_lights_punctual",
            NODE_VISIBILITY
        ])
    );
    assert!(doc.get("extensionsRequired").is_none());
    let nodes = doc["nodes"].as_array().unwrap();
    assert_eq!(nodes[0]["children"], json!([1, 2, 3, 4]));
    assert_eq!(
        nodes[0]["extensions"][NODE_VISIBILITY],
        json!({"visible": false})
    );
    assert_eq!(
        nodes[1]["extensions"][NODE_VISIBILITY],
        json!({"visible": true, "extras": {"author": true}})
    );
    assert_eq!(nodes[0]["mesh"], 0);
    assert_eq!(nodes[0]["camera"], 0);
    assert_eq!(nodes[0]["extensions"]["KHR_lights_punctual"]["light"], 0);
    assert_eq!(nodes[2]["mesh"], 0);
    assert_eq!(nodes[3]["camera"], 1);
    assert_eq!(nodes[4]["extensions"]["KHR_lights_punctual"]["light"], 1);
    for node in &nodes[2..] {
        assert!(node["extensions"].get(NODE_VISIBILITY).is_none());
    }
    let copy = validate_gltf_output("visibility.glb", &bytes);
    assert_eq!(copy.roots, scene.roots);
    assert!(!copy[root].visible);
    assert!(copy[child].visible);
    assert_eq!(
        copy[child].metadata.get(NODE_VISIBILITY_EXTRAS),
        Some(&extras)
    );
    assert_eq!(
        copy[root].children,
        [child, NodeId(2), NodeId(3), NodeId(4)]
    );
    assert!(
        copy[root]
            .children
            .iter()
            .all(|&node| copy[node].parent == Some(root))
    );
    assert_eq!(copy.mesh_instances.len(), 2);
    assert_eq!(copy.cameras.len(), 2);
    assert_eq!(copy.lights.len(), 2);
    assert_eq!(copy.animations[0].channels, scene.animations[0].channels);
    assert_eq!(copy.animations[0].duration, 2.0);
    #[cfg(feature = "eval")]
    {
        let evaluator = baozi::eval::SceneEvaluator::new();
        let clip = baozi_core::AnimationClipId(0);
        for (time, expected) in [(0.75, [true, false]), (1.0, [false, true])] {
            let values = evaluator.evaluate_pointers_at(&copy, clip, time).unwrap();
            assert_eq!(
                values
                    .iter()
                    .map(|(_, value)| value.as_bool())
                    .collect::<Vec<_>>(),
                expected.map(Some),
            );
        }
    }
}

#[test]
fn strict_roundtrip_preserves_large_rotated_node_matrices() {
    for magnitude in [1_000.0, 10_000.0] {
        let matrix = Mat4::from_trs(
            Vec3::new(7.0, 8.0, 9.0),
            EulerOrder::Xyz.to_quat([0.25, -0.5, 1.0]),
            [magnitude; 3].into(),
        );
        let source = json!({
            "asset": {"version": "2.0"},
            "nodes": [{"matrix": <[f32; 16]>::from(matrix)}],
            "scenes": [{"nodes": [0]}],
            "scene": 0,
        });
        let import = importer()
            .read_bytes("large.gltf", &serde_json::to_vec(&source).unwrap())
            .unwrap();
        assert!(import.diagnostics.is_empty());
        let (bytes, export) = exporter()
            .export_to_bytes("large.gltf", &import.scene)
            .unwrap();
        assert!(export.diagnostics.is_empty());
        let reimport = importer().read_bytes("large.gltf", &bytes).unwrap();
        assert!(reimport.diagnostics.is_empty());
        assert_eq!(
            reimport.scene.nodes[0].transform,
            AuthoredTransform::Matrix(matrix)
        );
    }
}

#[test]
fn gltf_export_hooks_receive_gltf_space_even_without_texture_coordinates() {
    struct CheckSpace;

    impl GltfExportExtension for CheckSpace {
        fn name(&self) -> &'static str {
            "VENDOR_space_test"
        }

        fn export(
            &self,
            scene: &Scene,
            context: &mut GltfExportExtensionContext<'_, '_>,
        ) -> Result<(), ExportError> {
            assert_eq!(scene.space, SceneSpace::GLTF);
            context.attach(GltfExtensionTarget::Document, "{}")
        }
    }

    let mut scene = triangle_scene(primitive());
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    exporter()
        .with_option(GltfExportExtensions::new().with_extension(CheckSpace))
        .export_to_bytes("extension.gltf", &scene)
        .unwrap();
}

#[test]
fn gltf_export_hooks_neither_restore_nor_claim_source_provenance() {
    const EXTRA_KEY: &str = "gltf:source-index";
    struct VerifyExtras {
        claim_provenance: bool,
    }

    impl GltfExportExtension for VerifyExtras {
        fn name(&self) -> &'static str {
            "VENDOR_provenance_test"
        }

        fn export(
            &self,
            _scene: &Scene,
            context: &mut GltfExportExtensionContext<'_, '_>,
        ) -> Result<(), ExportError> {
            if self.claim_provenance {
                return context.attach_from_metadata(
                    GltfExtensionTarget::Node(NodeId(0)),
                    EXTRA_KEY,
                    "{}",
                );
            }
            context.attach(
                GltfExtensionTarget::Document,
                &json!({"active": true}).to_string(),
            )
        }
    }

    let source = br#"{
      "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1,2,3]}],
      "nodes":[{},{"extras":5},{"extras":[1,"paint"]},{"extras":{"gltf:source-index":99}}]
    }"#;
    let scene = importer().read_bytes("extras.gltf", source).unwrap().scene;
    assert_eq!(scene.nodes[0].source_index, Some(0));
    assert!(scene.nodes[0].metadata.is_empty());
    let options = |claim_provenance| {
        ExportOptions::new()
            .with_mode(ExportMode::Strict)
            .with_option(
                GltfExportExtensions::default().with_extension(VerifyExtras { claim_provenance }),
            )
    };
    let (bytes, report) = exporter()
        .export_to_bytes_with("extras.gltf", &scene, &options(false))
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        doc["extensions"]["VENDOR_provenance_test"],
        json!({"active": true})
    );
    assert_eq!(
        doc["nodes"],
        json!([{}, {"extras": 5}, {"extras": [1, "paint"]}, {"extras": {(EXTRA_KEY): 99}}])
    );
    let error = exporter()
        .export_to_bytes_with("extras.gltf", &scene, &options(true))
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::InvalidData(message)
        if message.contains(EXTRA_KEY)));
}

#[test]
fn validation_options_and_error_chain_are_shared_by_export_entry_points() {
    struct Text(&'static str);
    impl ExportOption for Text {}

    struct Custom;
    impl FormatExporter for Custom {
        fn info(&self) -> ExportFormatInfo {
            ExportFormatInfo::new("test", "Test", &["test"])
        }

        fn export(
            &self,
            _scene: &Scene,
            context: &mut ExportContext<'_>,
            writer: &mut dyn Write,
        ) -> Result<(), ExportError> {
            writer.flush()?;
            context.warn_loss("test.loss", "unsupported test field")?;
            writer.write_all(context.option::<Text>().unwrap().0.as_bytes())?;
            Ok(())
        }
    }

    let mut registry = ExportRegistry::new();
    registry.register(Custom).unwrap();
    assert!(matches!(
        registry.register(Custom).unwrap_err().kind(),
        ExportErrorKind::DuplicateFormat("test")
    ));
    let exporter = Exporter::new(registry).with_option(Text("configured"));
    let mut scene = triangle_scene(primitive());
    scene.meshes[0].primitives[0].indices = Some(vec![0, 1, 3]);
    let mut written = Vec::new();
    let error = exporter
        .export_to_writer("model.TEST", &scene, &mut written)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Validation(_)));
    assert!(written.is_empty());
    let error = exporter
        .export_to_sink("model.test", &scene, |_: &str, _: &[u8]| {
            panic!("invalid scenes must not reach the sink")
        })
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Validation(_)));
    scene.meshes[0].primitives[0] = primitive();
    let (bytes, report) = exporter.export_to_bytes("model.TEST", &scene).unwrap();
    assert_eq!(bytes, b"configured");
    assert_eq!(report.diagnostics[0].code, "test.loss");
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    let exporter = {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("model.test");
        let exporter = exporter.with_option(Text(""));
        exporter.export_to_file(&path, &scene).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"");
        exporter.with_option(Text("configured"))
    };
    let error = exporter
        .with_mode(ExportMode::Strict)
        .export_to_bytes("model.test", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "test.loss",
            ..
        }
    ));
}

#[test]
fn glb_layout_and_json_sidecar_encodings_round_trip() {
    let scene = triangle_scene(primitive());
    let exporter = exporter();
    let (glb, _) = exporter.export_to_bytes("mesh.GLB", &scene).unwrap();
    let document = assert_glb(&glb);
    let position = document["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize;
    assert_eq!(
        document["accessors"][position]["min"],
        json!([-1.0, 0.0, 0.0])
    );
    assert_eq!(
        document["accessors"][position]["max"],
        json!([2.0, 3.0, 0.0])
    );
    assert_eq!(document["buffers"][0]["byteLength"], 39);
    assert_eq!(glb.last(), Some(&0));
    let read = importer();
    assert_eq!(
        without_source_indices(read.read_bytes("mesh.glb", &glb).unwrap().scene).meshes,
        scene.meshes
    );

    let (gltf, report) = exporter.export_to_bytes("mesh.gltf", &scene).unwrap();
    assert!(report.written_sidecars.is_empty());
    let json: Value = serde_json::from_slice(&gltf).unwrap();
    assert!(
        json["buffers"][0]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:application/octet-stream;base64,")
    );
    assert_eq!(
        without_source_indices(read.read_bytes("mesh.gltf", &gltf).unwrap().scene).meshes,
        scene.meshes
    );

    let mut outputs = BTreeMap::new();
    let mut order = Vec::new();
    let report = exporter
        .export_to_sink("floor plan.gltf", &scene, |name: &str, bytes: &[u8]| {
            order.push(name.to_owned());
            outputs.insert(name.to_owned(), bytes.to_vec());
            Ok(())
        })
        .unwrap();
    assert_eq!(report.written_sidecars, ["floor_plan.bin"]);
    assert_eq!(order, ["floor_plan.bin", "floor plan.gltf"]);
    let mut assets = MemoryAssetIo::new();
    for (name, bytes) in outputs {
        assets.insert(AssetPath::new(name).unwrap(), SharedBytes::from(bytes));
    }
    let imported = read
        .read_asset(&assets, &AssetPath::new("floor plan.gltf").unwrap())
        .unwrap();
    assert_eq!(without_source_indices(imported.scene).meshes, scene.meshes);

    let error = exporter
        .with_option(GltfBufferLayout::Separate)
        .export_to_bytes("model.gltf", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "export.sidecars",
            ..
        }
    ));
    khronos("triangle.glb", &glb);
    khronos("triangle.gltf", &gltf);
}

fn glb_with_excess_bin_padding() -> Vec<u8> {
    let (mut glb, _) = exporter()
        .export_to_bytes("oversized-bin.glb", &triangle_scene(primitive()))
        .unwrap();
    let json_size = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let bin_header = 20 + json_size;
    let bin_size_field = bin_header..bin_header + 4;
    let bin_size = u32::from_le_bytes(glb[bin_size_field.clone()].try_into().unwrap());

    glb.extend_from_slice(&[0; 4]);
    let total_size = u32::try_from(glb.len()).unwrap();
    glb[8..12].copy_from_slice(&total_size.to_le_bytes());
    glb[bin_size_field].copy_from_slice(&(bin_size + 4).to_le_bytes());
    glb
}

#[test]
#[should_panic(expected = "invalid GLB BIN padding")]
fn glb_rejects_excess_zero_bin_padding() {
    assert_glb(&glb_with_excess_bin_padding());
}

#[test]
#[should_panic(expected = "rejected Khronos diagnostic BUFFER_GLB_CHUNK_TOO_BIG")]
fn khronos_rejects_glb_bin_padding_warning() {
    let name = "oversized-bin.glb";
    let report = if let Some(module) = khronos_module() {
        khronos_report(&module, name, &glb_with_excess_bin_padding(), None)
    } else {
        json!({"issues": {
            "numErrors": 0,
            "messages": [{"code": "BUFFER_GLB_CHUNK_TOO_BIG", "severity": 1}],
        }})
    };
    assert_eq!(report["issues"]["numErrors"], 0, "{report:#}");
    assert_khronos_clean(name, &report);
}

#[cfg(all(feature = "model-csg", feature = "postprocess"))]
#[test]
fn khronos_validates_compiled_multi_material_solid() {
    use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
    use baozi::model::{csg::CsgControl, external::NoopAssetResolver};
    use baozi::postprocess::{NarrowPositionsToF32, PassContext, PostProcessPass};

    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(
        br#"{
            "schema_version": 1,
            "materials": {
                "body": {"base_color": [0, 0, 1, 1]},
                "foot": {"base_color": [1, 0, 0, 1]},
                "cut": {"base_color": [1, 1, 0, 1]}
            },
            "defs": {
                "sweep": {"op": "sweep", "profile": {"outer": [[-2,-1.5],[2,-1.5],[2,1.5],[-2,1.5]]},
                    "path": {"points": [[0,0,0],[0,2.5,0]], "up_hint": [1,0,0]}},
                "shell": {"op": "shell", "source": "sweep", "thickness": 0.3125,
                    "open_faces": {"facing": {"dir": [0,1,0], "angle_tol_deg": 1}},
                    "assertion": {"exact_count": 2}},
                "body": {"op": "paint_material", "source": "shell", "selector": "all", "material": "body"},
                "loft": {"op": "loft", "resample_segments": 4, "sections": [
                    {"profile": {"outer": [[-0.75,-0.5625],[0.75,-0.5625],[0.75,0.5625],[-0.75,0.5625]]},
                        "seam_index": 0},
                    {"profile": {"outer": [[-0.75,-0.5625],[0.75,-0.5625],[0.75,0.5625],[-0.75,0.5625]]},
                        "seam_index": 0, "transform": {"translate": [0,1,0]}}
                ]},
                "taper": {"op": "deform", "source": "loft", "deform": {
                    "kind": "taper", "axis": "y", "scale_start": [1,1], "scale_end": [0.75,0.875]}},
                "painted_foot": {"op": "paint_material", "source": "taper", "selector": "all", "material": "foot"},
                "foot": {"op": "transform", "source": "painted_foot", "transform": {"translate": [0.375,-0.75,0.25]}},
                "stock": {"op": "box", "size": [1.5,1.25,0.75]},
                "bevel": {"op": "bevel_edges", "source": "stock", "selector": "all", "width": 0.0625},
                "painted_cutter": {"op": "paint_material", "source": "bevel", "selector": "all", "material": "cut"},
                "cutter": {"op": "transform", "source": "painted_cutter", "transform": {"translate": [2.0625,1.75,-0.125]}},
                "tray": {"op": "boolean", "operation": "union", "left": "body", "right": "foot"},
                "result": {"op": "boolean", "operation": "difference", "left": "tray", "right": "cutter"}
            },
            "roots": [{"source": "result"}]
        }"#,
        &budget,
    )
    .unwrap();
    let mut scene = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    NarrowPositionsToF32
        .run(&mut scene, &mut PassContext::new())
        .unwrap();

    let name = "procedural-tray.glb";
    let (bytes, _) = exporter().export_to_bytes(name, &scene).unwrap();
    let document = assert_glb(&bytes);
    let mut materials: Vec<_> = document["meshes"][0]["primitives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|primitive| {
            let index = primitive["material"].as_u64().unwrap() as usize;
            document["materials"][index]["name"].as_str().unwrap()
        })
        .collect();
    materials.sort_unstable();
    assert_eq!(materials, ["body", "cut", "foot"]);
    khronos(name, &bytes);
}

#[cfg(feature = "postprocess")]
#[test]
fn khronos_validates_packed_uv_destinations() {
    use baozi::postprocess::{PackUvs, PassContext, PostProcessPass, UvPackDestination};

    let source_uvs = TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    let mut triangle = primitive();
    triangle.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        source_uvs.clone(),
    ));
    let source = triangle_scene(triangle);
    for (name, destination, set) in [
        ("packed-auto.glb", UvPackDestination::AutoNewSet, 1),
        ("packed-new.glb", UvPackDestination::NewSet(1), 1),
        ("packed-replace.glb", UvPackDestination::Replace(0), 0),
    ] {
        let mut scene = source.clone();
        PackUvs::default()
            .with_destination(destination)
            .run(&mut scene, &mut PassContext::new())
            .unwrap();
        let (bytes, _) = exporter().export_to_bytes(name, &scene).unwrap();

        let imported = importer().read_bytes(name, &bytes).unwrap().scene;
        let channels = &imported.meshes[0].primitives[0].texcoords;
        assert_eq!(channels.len(), set + 1, "{name}");
        assert_eq!(
            channels[set].values, scene.meshes[0].primitives[0].texcoords[set].values,
            "{name}"
        );
        assert_ne!(channels[set].values, source_uvs, "{name}");
        if set > 0 {
            assert_eq!(channels[0].values, source_uvs, "{name}");
        }
        khronos(name, &bytes);
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn native_export_keeps_previous_primary_when_a_companion_conflicts() {
    use std::fs;

    let tick = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let folder = std::env::temp_dir().join(format!("baozi-export-{}-{tick}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let primary = folder.join("bundle.gltf");
    let companion = folder.join("bundle.bin");
    let scene = triangle_scene(primitive());
    let exporter = exporter();
    let first = exporter.export_to_file(&primary, &scene).unwrap();
    assert_eq!(first.written_sidecars, ["bundle.bin"]);
    let previous = fs::read(&primary).unwrap();
    let previous_buffer = fs::read(&companion).unwrap();
    exporter.export_to_file(&primary, &scene).unwrap();
    let changed = triangle_scene({
        let mut primitive = primitive();
        primitive.positions = vec![[0.0_f32; 3]; 3].into();
        primitive
    });
    let error = exporter.export_to_file(&primary, &changed).unwrap_err();
    let unchanged_primary = fs::read(&primary).unwrap();
    let unchanged_buffer = fs::read(&companion).unwrap();
    struct Failing;
    impl FormatExporter for Failing {
        fn info(&self) -> ExportFormatInfo {
            ExportFormatInfo::new("failing", "Failing", &["gltf"])
        }

        fn export(
            &self,
            _scene: &Scene,
            context: &mut ExportContext<'_>,
            writer: &mut dyn Write,
        ) -> Result<(), ExportError> {
            context.write_sidecar("staged.bin", b"new sidecar")?;
            writer.write_all(&[0_u8; 16_384])?;
            Err(std::io::Error::other("encoding failed after writing").into())
        }
    }
    let mut registry = ExportRegistry::new();
    registry.register(Failing).unwrap();
    let failure = Exporter::new(registry)
        .export_to_file(&primary, &scene)
        .unwrap_err();
    assert!(matches!(failure.kind(), ExportErrorKind::Io(_)));
    assert_eq!(fs::read(&primary).unwrap(), previous);
    assert!(!folder.join("staged.bin").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);

    let directory_target = folder.join("directory.gltf");
    fs::create_dir(&directory_target).unwrap();
    let failure = exporter
        .export_to_file(&directory_target, &scene)
        .unwrap_err();
    assert!(directory_target.is_dir());
    assert!(!folder.join("directory.bin").exists());
    assert!(
        matches!(failure.kind(), ExportErrorKind::Asset { name, source } if name == "directory.gltf" && source.kind() == std::io::ErrorKind::IsADirectory)
    );
    fs::remove_dir_all(folder).unwrap();
    assert!(
        matches!(error.kind(), ExportErrorKind::Asset { name, source } if name == "bundle.bin" && source.kind() == std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(unchanged_primary, previous);
    assert_eq!(unchanged_buffer, previous_buffer);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn native_export_rejects_trailing_directory_components_without_creating_outputs() {
    let folder = tempfile::tempdir().unwrap();
    for suffix in ["foo.gltf/", "foo.gltf/."] {
        let error = exporter()
            .export_to_file(folder.path().join(suffix), &triangle_scene(primitive()))
            .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
    }
    assert_eq!(folder.path().read_dir().unwrap().count(), 0);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn native_export_reports_strict_loss_before_checking_the_destination() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("missing/model.gltf");
    let existing_directory = folder.path().join("directory.gltf");
    std::fs::create_dir(&existing_directory).unwrap();
    let mut scene = triangle_scene(primitive());
    scene.space = SceneSpace::UNKNOWN;
    for path in [&missing, &existing_directory] {
        let error = exporter().export_to_file(path, &scene).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.unknown_space",
                    ..
                }
            ),
            "{error}"
        );
    }

    let error = exporter()
        .export_to_file(missing, &triangle_scene(primitive()))
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::Asset { name, source }
            if name == "model.gltf" && source.kind() == std::io::ErrorKind::NotFound
    ));
    assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    assert_eq!(existing_directory.read_dir().unwrap().count(), 0);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn native_export_rolls_back_new_sidecars_on_conflict_or_primary_commit_failure() {
    use std::{fs, path::PathBuf};

    struct Bundle {
        block_primary: Option<PathBuf>,
    }

    impl FormatExporter for Bundle {
        fn info(&self) -> ExportFormatInfo {
            ExportFormatInfo::new("test", "Test", &["bundle"])
        }

        fn export(
            &self,
            _scene: &Scene,
            context: &mut ExportContext<'_>,
            writer: &mut dyn Write,
        ) -> Result<(), ExportError> {
            context.write_sidecar("reused.bin", b"reused")?;
            context.write_sidecar("new.bin", b"new")?;
            context.write_sidecar("last.bin", b"last")?;
            writer.write_all(b"new primary")?;
            if let Some(path) = &self.block_primary {
                fs::create_dir(path)?;
            }
            Ok(())
        }
    }

    let scene = triangle_scene(primitive());
    for fail_primary in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("test.bundle");
        let last = folder.path().join("last.bin");
        let reused = folder.path().join("reused.bin");
        fs::write(&reused, b"reused").unwrap();
        if !fail_primary {
            fs::write(&output, b"old primary").unwrap();
            fs::write(&last, b"conflict").unwrap();
        }
        let mut registry = ExportRegistry::new();
        registry
            .register(Bundle {
                block_primary: fail_primary.then(|| output.clone()),
            })
            .unwrap();
        let error = Exporter::new(registry)
            .export_to_file(&output, &scene)
            .unwrap_err();
        let failed_name = if fail_primary {
            "test.bundle"
        } else {
            "last.bin"
        };
        assert!(matches!(error.kind(), ExportErrorKind::Asset { name, .. } if name == failed_name));
        assert!(!folder.path().join("new.bin").exists());
        assert_eq!(fs::read(reused).unwrap(), b"reused");
        if fail_primary {
            assert!(output.is_dir());
            assert!(!last.exists());
            assert_eq!(folder.path().read_dir().unwrap().count(), 2);
        } else {
            assert_eq!(fs::read(output).unwrap(), b"old primary");
            assert_eq!(fs::read(last).unwrap(), b"conflict");
            assert_eq!(folder.path().read_dir().unwrap().count(), 3);
        }
    }
}

#[test]
fn gltf_decodes_srgb_vertex_colors_with_linear_alpha() {
    let mut primitive = primitive();
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        vec![[0.02, 0.041, 0.8, 0.25]; 3],
    ));
    let scene = triangle_scene(primitive);
    let (bytes, report) = exporter().export_to_bytes("srgb.glb", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let imported = importer().read_bytes("srgb.glb", &bytes).unwrap();
    let channel = imported.scene.meshes[0].primitives[0]
        .primary_color()
        .unwrap();
    assert_eq!(channel.color_space, ColorInterpretation::LinearColor);
    assert_eq!(
        channel.values,
        [[0.001_547_987_6, 0.003_174_279, 0.603_827_36, 0.25]; 3]
    );
}

#[test]
fn gltf_triangulates_only_polygons_and_reports_winding_lowering() {
    let positions = vec![
        [0.0_f32, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let mut polygon = Primitive::new(TopologyKind::Polygons, positions.clone().into());
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut scene = triangle_scene(polygon);
    scene.meshes[0].primitives.extend([
        Primitive::new(TopologyKind::TriangleStrip, positions.clone().into()),
        Primitive::new(TopologyKind::TriangleFan, positions.into()),
    ]);
    let assert_export = |scene: &Scene, code, modes: [u8; 3]| {
        let error = exporter().export_to_bytes("mixed.glb", scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code)
        );
        let (glb, report) = Exporter::default()
            .export_to_bytes("mixed.glb", scene)
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
        let doc = assert_glb(&glb);
        let primitives = doc["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(primitives.len(), modes.len());
        for (primitive, mode) in primitives.iter().zip(modes) {
            assert_eq!(primitive["mode"].as_u64().unwrap_or(4), u64::from(mode));
        }
        assert!(importer().read_bytes("mixed.glb", &glb).is_ok());
    };
    assert_export(&scene, "gltf.polygon_triangulation", [4, 5, 6]);

    scene.meshes[0].primitives[0] = primitive();
    scene.space.front_face_winding = Some(FrontFaceWinding::Clockwise);
    assert_export(&scene, "gltf.winding_topology", [4, 4, 4]);
}

#[cfg(feature = "format-vrm")]
#[test]
fn gltf_reports_space_assumptions_and_unit_conversion() {
    let mut scene = triangle_scene(primitive());
    for space in [
        SceneSpace::UNKNOWN,
        SceneSpace {
            uv_origin: Some(UvOrigin::BottomLeft),
            ..SceneSpace::UNKNOWN
        },
    ] {
        scene.space = space;
        let error = exporter().export_to_bytes("space.glb", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.unknown_space",
                ..
            }
        ));
        let (glb, report) = Exporter::default()
            .export_to_bytes("space.glb", &scene)
            .unwrap();
        assert_eq!(report.diagnostics[0].code, "gltf.unknown_space");
        let copy = importer().read_bytes("space.glb", &glb).unwrap().scene;
        assert_eq!(
            copy.meshes[0].primitives[0].positions,
            primitive().positions
        );
    }

    scene.space = SceneSpace {
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::GLTF
    };
    let mut toon_material = Material::default();
    toon_material.shading_model = ShadingModel::Toon;
    toon_material.toon = Some({
        let mut toon = ToonFactors::default();
        toon.outline_width_mode = baozi::scene::ToonOutlineWidthMode::WorldCoordinates;
        toon.outline_width = 0.2;
        toon
    });
    scene.materials.push(toon_material);
    scene.meshes[0].primitives[0].material = Some(MaterialId(0));
    scene.lights.push({
        let mut light = Light::default();
        light.intensity = 2.0;
        light
    });
    scene.nodes[0].lights = vec![LightId(0)];
    let error = exporter().export_to_bytes("space.glb", &scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.unit_scale",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("space.glb", &scene)
        .unwrap();
    for code in ["gltf.unit_scale", "gltf.light_intensity_scale"] {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
    }
    assert!(
        report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "gltf.toon_outline_scale")
    );
    let copy = importer().read_bytes("space.glb", &glb).unwrap().scene;
    assert_eq!(
        copy.meshes[0].primitives[0].positions.get_f32(1),
        [0.02, 0.0, 0.0]
    );
    assert!((copy.materials[0].toon.unwrap().outline_width - 0.002).abs() < 1e-6);
    assert_eq!(copy.lights[0].intensity, 2.0);
}

#[test]
fn gltf_reports_document_and_asset_extensions_and_preserves_extras() {
    let mut scene = triangle_scene(primitive());
    for key in ["VENDOR_document", "asset.VENDOR_asset"] {
        scene
            .metadata
            .insert(key.into(), MetadataValue::String("{}".into()));
    }
    for key in ["extras", "asset.extras"] {
        scene.metadata.insert(
            key.into(),
            MetadataValue::Map(MetadataMap::from([(
                "VENDOR_authored".into(),
                MetadataValue::Bool(true),
            )])),
        );
    }
    let error = exporter()
        .export_to_bytes("metadata.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.extension_metadata",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("metadata.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 2);
    let doc = assert_glb(&glb);
    let payload = json!({"VENDOR_authored": true});
    assert_eq!(doc["extras"], payload);
    assert_eq!(doc["asset"]["extras"], payload);
}

#[test]
fn gltf_emits_zero_scale_as_trs_and_diagnoses_shear() {
    let mut scene = triangle_scene(primitive());
    scene.nodes[0].transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [0.0, 0.0, 0.0, 0.0],
        [-2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 3.0, 0.0],
        [1.0, 2.0, 3.0, 1.0],
    ]));
    let (glb, report) = exporter()
        .export_to_bytes("zero-scale.glb", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc = assert_glb(&glb);
    assert_eq!(doc["nodes"][0]["scale"], json!([0.0, 2.0, 3.0]));
    assert!(doc["nodes"][0]["matrix"].is_null());
    let copy = importer().read_bytes("zero-scale.glb", &glb).unwrap().scene;
    assert_eq!(copy.compute_bounds(), scene.compute_bounds());
    khronos("zero-scale.glb", &glb);

    scene.nodes[0].transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1.0e8, 0.0, 0.0, 0.0],
        [256.0, 1.0e8, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]));
    let error = exporter().export_to_bytes("shear.glb", &scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.node_shear",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("shear.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf.node_shear");
    assert!(importer().read_bytes("shear.glb", &glb).is_ok());
    khronos("shear.glb", &glb);
}

#[test]
fn gltf_reports_non_unit_animation_samples_before_normalizing_them() {
    let mut scene = triangle_scene(primitive());
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(NodeId(0)),
            AnimationInterpolation::Step,
            vec![1.0],
            AnimationValues::Quat(vec![[0.0, 0.0, 0.0, 2.0]]),
        )],
    ));
    let error = exporter()
        .export_to_bytes("rotation.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.animation_rotation",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("rotation.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf.animation_rotation");
    let copy = importer().read_bytes("rotation.glb", &glb).unwrap().scene;
    assert_eq!(
        copy.animations[0].channels[0].values,
        AnimationValues::Quat(vec![Quat::IDENTITY.to_array()])
    );
}

#[test]
fn gltf_instance_metadata_never_overwrites_authored_node_extras() {
    let mut scene = triangle_scene(primitive());
    scene.mesh_instances[0]
        .metadata
        .insert("purpose".into(), MetadataValue::String("instance".into()));
    let (glb, _) = exporter().export_to_bytes("metadata.glb", &scene).unwrap();
    assert_eq!(
        assert_glb(&glb).pointer("/nodes/0/extras/baoziInstanceMetadata/purpose"),
        Some(&json!("instance"))
    );

    scene.nodes[0].metadata.insert(
        "extras".into(),
        MetadataValue::Map(MetadataMap::from([(
            "baoziInstanceMetadata".into(),
            MetadataValue::String("authored".into()),
        )])),
    );
    let error = exporter()
        .export_to_bytes("metadata.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.instance_metadata",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("metadata.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf.instance_metadata");
    assert_eq!(
        assert_glb(&glb).pointer("/nodes/0/extras/baoziInstanceMetadata"),
        Some(&json!("authored"))
    );
}

#[cfg(all(feature = "format-ply", feature = "format-stl"))]
#[test]
fn flattening_a_large_translation_promotes_ply_and_reports_stl_rounding() {
    let mut scene = triangle_scene(Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    ));
    scene.name = None;
    scene.space = SceneSpace::UNKNOWN;
    scene.nodes[0].transform = AuthoredTransform::Trs {
        translation: Vec3::new(16_777_216.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let (ply, report) = exporter()
        .with_option(baozi::export::formats::ply::PlyEncoding::Ascii)
        .export_to_bytes("translated.ply", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let ply = std::str::from_utf8(&ply).unwrap();
    assert!(ply.contains("property double x\n"));
    assert!(ply.contains("16777217 0 0\n"));
    let error = exporter()
        .export_to_bytes("translated.stl", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "stl.precision",
            ..
        }
    ));
    let (_, report) = Exporter::default()
        .export_to_bytes("translated.stl", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "stl.precision");
}

#[cfg(feature = "format-obj")]
#[test]
fn obj_reports_when_the_default_smoothing_state_cannot_be_restored() {
    let mut scene = triangle_scene({
        let mut primitive = primitive();
        primitive.smoothing_groups = Some(vec![2]);
        primitive
    });
    scene.name = None;
    scene.space = SceneSpace::UNKNOWN;
    scene.meshes[0].primitives.push(primitive());
    let error = exporter()
        .export_to_bytes("smoothing.obj", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "obj.smoothing_default",
            ..
        }
    ));
    let (obj, report) = Exporter::default()
        .export_to_bytes("smoothing.obj", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "obj.smoothing_default");
    assert!(std::str::from_utf8(&obj).unwrap().contains("s off\n"));
}

#[test]
fn gpu_instances_share_mesh_and_keep_material_variants_and_optics() {
    let mut scene = triangle_scene({
        let mut primitive = primitive();
        primitive.material = Some(MaterialId(0));
        primitive.material_variants = vec![(MaterialVariantId(0), MaterialId(1))];
        primitive.custom_attributes = vec![CustomAttribute {
            name: "gltf:_IDS".into(),
            domain: AttributeDomain::Vertex,
            data: CustomAttributeData::I32(vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
            lanes: 3,
        }];
        primitive
    });
    scene.materials = vec![Material::default(), {
        let mut material = Material::default();
        material.name = Some("Cloth".into());
        material
    }];
    scene.material_variants = vec![{
        let mut variant = MaterialVariant::default();
        variant.name = Some("Blue".into());
        variant
    }];
    let local = |x| AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    scene.mesh_instances[0].instance_transforms = Some(vec![local(2.0), local(4.0)]);
    scene.nodes[0].transform = AuthoredTransform::Matrix(Mat4::IDENTITY);
    scene.nodes[0].cameras = vec![baozi_core::CameraId(0)];
    scene.nodes[0].lights = vec![LightId(0)];
    scene.cameras = vec![Camera::default()];
    scene.lights = vec![Light::new(
        LightKind::Spot {
            range: Some(7.0),
            inner_cone_angle: 0.125,
            outer_cone_angle: std::f32::consts::FRAC_PI_2,
        },
        [0.125, 0.5, 0.75],
        14.0,
    )];
    scene.metadata.insert(
        "extras".into(),
        MetadataValue::Map(MetadataMap::from([(
            "workshop".into(),
            MetadataValue::Bool(true),
        )])),
    );
    let (glb, report) = exporter().export_to_bytes("instanced.glb", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let document = assert_glb(&glb);
    assert_eq!(
        document["extensionsRequired"],
        json!(["EXT_mesh_gpu_instancing"])
    );
    let primitive = &document["meshes"][0]["primitives"][0];
    let custom = primitive["attributes"]["_IDS"].as_u64().unwrap() as usize;
    let custom_view = document["accessors"][custom]["bufferView"]
        .as_u64()
        .unwrap() as usize;
    assert_eq!(document["bufferViews"][custom_view]["byteStride"], 8);
    assert_eq!(
        document["extensions"]["KHR_lights_punctual"]["lights"][0]["color"],
        json!([0.125, 0.5, 0.75])
    );
    assert_eq!(
        document["extensions"]["KHR_lights_punctual"]["lights"][0]["intensity"],
        14.0
    );
    assert_eq!(
        document["extensions"]["KHR_lights_punctual"]["lights"][0]["spot"]["outerConeAngle"],
        std::f64::consts::FRAC_PI_2
    );
    let copy = without_source_indices(importer().read_bytes("instanced.glb", &glb).unwrap().scene);
    assert_eq!(copy.nodes, scene.nodes);
    assert_eq!(copy.mesh_instances, scene.mesh_instances);
    assert_eq!(copy.compute_bounds(), scene.compute_bounds());
    assert_eq!(copy.cameras, scene.cameras);
    assert_eq!(copy.lights, scene.lights);
    assert_eq!(copy.material_variants, scene.material_variants);
    assert_eq!(copy.meshes[0].primitives[0], scene.meshes[0].primitives[0]);
    assert_eq!(copy.metadata["extras"], scene.metadata["extras"]);
    khronos("instanced.glb", &glb);
}

#[test]
fn gltf_vertex_strides_match_float_and_quantized_rows() {
    let mut data = primitive();
    data.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
    ));
    data.texcoords.push(TexcoordChannel {
        name: Some("TEXCOORD_0".into()),
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 0.0], [0.0, 0.0]]),
    });
    let scene = triangle_scene(data);
    let (glb, report) = exporter()
        .with_option(GltfCompression::Quantized)
        .export_to_bytes("quantized.glb", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let document = assert_glb(&glb);
    let attributes = &document["meshes"][0]["primitives"][0]["attributes"];
    for (semantic, component, stride) in [
        ("POSITION", 5126, 12),
        ("NORMAL", 5122, 8),
        ("TEXCOORD_0", 5123, 4),
    ] {
        let accessor = &document["accessors"][attributes[semantic].as_u64().unwrap() as usize];
        let view = &document["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
        assert_eq!(accessor["componentType"], component, "{semantic}");
        assert_eq!(view["byteStride"], stride, "{semantic}");
        assert_eq!(view["byteLength"], 3 * stride, "{semantic}");
    }
    let copy = validate_gltf_output("quantized.glb", &glb);
    let actual = &copy.meshes[0].primitives[0];
    let expected = &scene.meshes[0].primitives[0];
    assert_eq!(actual.normals, expected.normals);
    assert_eq!(actual.texcoords, expected.texcoords);
}

#[test]
fn gltf_meshopt_vertex_view_declares_its_decoded_stride() {
    let scene = triangle_scene(Primitive::new(
        TopologyKind::Points,
        vec![[0.0_f32, 0.0, 1.0]; 64].into(),
    ));
    let (bytes, report) = exporter()
        .with_option(GltfCompression::Meshopt)
        .export_to_bytes("compressed.gltf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let position = &document["meshes"][0]["primitives"][0]["attributes"]["POSITION"];
    let accessor = &document["accessors"][position.as_u64().unwrap() as usize];
    let view = &document["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let compressed = &view["extensions"]["EXT_meshopt_compression"];
    assert_eq!(compressed["filter"], "EXPONENTIAL");
    assert_eq!(view["byteStride"], 12);
    assert_eq!(view["byteStride"], compressed["byteStride"]);
}

#[test]
fn sparse_morph_with_cubic_animation_and_two_joint_sets_round_trips() {
    let mut data = primitive();
    data.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 1.0]; 3],
    });
    data.influences = Some(InfluenceRows {
        offsets: vec![0, 5, 6, 7],
        joints: vec![0, 1, 2, 3, 4, 0, 4],
        weights: vec![0.5, 0.125, 0.125, 0.125, 0.125, 1.0, 1.0],
    });
    data.morph_deltas =
        vec![
            MorphTargetDeltas::default().with_positions(Some(MorphDelta::Sparse {
                indices: vec![1],
                values: vec![[0.0, 0.0, 0.5]],
            })),
        ];
    let mut scene = triangle_scene(data);
    scene.roots.push(NodeId(1));
    scene.nodes.extend((1..=5).map(|node| {
        let mut new_node = Node::default();
        new_node.parent = (node > 1).then_some(NodeId(1));
        new_node.children = if node == 1 {
            (2..=5).map(NodeId).collect()
        } else {
            Vec::new()
        };
        new_node
    }));
    scene.mesh_instances[0].skin = Some(SkinId(0));
    scene.mesh_instances[0].morph_weights = Some(vec![0.5]);
    scene.skins = vec![{
        let mut skin = Skin::new((1..=5).map(NodeId).collect(), vec![Mat4::IDENTITY; 5]);
        skin.skeleton = Some(NodeId(1));
        skin
    }];
    scene.meshes[0].morph_targets = vec![MorphTargetInfo::default().with_name(Some("Lift".into()))];
    scene.meshes[0].default_morph_weights = vec![0.25];
    scene.animations = vec![AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0)),
                AnimationInterpolation::CubicSpline,
                vec![0.25, 2.0],
                AnimationValues::MorphWeights {
                    target_count: 1,
                    values: vec![0.0, 0.5, 0.25, 0.125, 1.0, 0.0],
                },
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(NodeId(1)),
                AnimationInterpolation::Step,
                vec![0.5, 1.5],
                AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
            ),
        ],
    )];
    let (glb, _) = exporter().export_to_bytes("deformed.glb", &scene).unwrap();
    let document = assert_glb(&glb);
    let primitive = &document["meshes"][0]["primitives"][0];
    let joints = primitive["attributes"]["JOINTS_0"].as_u64().unwrap() as usize;
    let joints_view = document["accessors"][joints]["bufferView"]
        .as_u64()
        .unwrap() as usize;
    assert_eq!(document["bufferViews"][joints_view]["byteStride"], 8);
    assert!(primitive["attributes"]["JOINTS_1"].is_number());
    let morph = primitive["targets"][0]["POSITION"].as_u64().unwrap() as usize;
    assert_eq!(document["accessors"][morph]["sparse"]["count"], 1);
    assert_eq!(document["accessors"][morph]["min"], json!([0.0, 0.0, 0.0]));
    assert_eq!(document["accessors"][morph]["max"], json!([0.0, 0.0, 0.5]));
    for (index, (interpolation, min, max)) in [("CUBICSPLINE", 0.25, 2.0), ("STEP", 0.5, 1.5)]
        .into_iter()
        .enumerate()
    {
        let sampler = &document["animations"][0]["samplers"][index];
        assert_eq!(sampler["interpolation"], interpolation);
        let input = &document["accessors"][sampler["input"].as_u64().unwrap() as usize];
        assert_eq!(input["min"], json!([min]));
        assert_eq!(input["max"], json!([max]));
    }
    assert_eq!(document["meshes"][0]["weights"], json!([0.25]));
    let copy = without_source_indices(validate_gltf_output("deformed.glb", &glb));
    assert_eq!(
        copy.meshes[0].primitives[0].morph_deltas,
        scene.meshes[0].primitives[0].morph_deltas
    );
    let rows = copy.meshes[0].primitives[0].influences.as_ref().unwrap();
    assert_eq!(rows.row(0).unwrap().0[..5], [0, 1, 2, 3, 4]);
    assert_eq!(
        rows.row(0).unwrap().1[..5],
        [0.5, 0.125, 0.125, 0.125, 0.125]
    );
    assert_eq!(copy.meshes[0].morph_targets, scene.meshes[0].morph_targets);
    assert_eq!(copy.meshes[0].default_morph_weights, [0.25]);
    assert_eq!(copy.skins, scene.skins);
    assert_eq!(copy.mesh_instances, scene.mesh_instances);
    assert_eq!(copy.animations, scene.animations);

    scene.meshes[0].primitives[0]
        .influences
        .as_mut()
        .unwrap()
        .weights[0] = 1.0;
    let error = exporter()
        .export_to_bytes("weights.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.skin_weight_sum",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("weights.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf.skin_weight_sum");
    assert!(importer().read_bytes("weights.glb", &glb).is_ok());
}

#[test]
fn gltf_embeds_encoded_images_and_emits_texture_transforms_and_pbr_extensions() {
    let mut scene = triangle_scene({
        let mut primitive = primitive();
        primitive.material = Some(MaterialId(0));
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }];
        primitive
    });
    let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC").unwrap();
    scene.images = vec![{
        let mut image = Image::new(ImageData::Encoded {
            bytes: SharedBytes::from(png.clone()),
            media_type: Some("image/png".into()),
            uri: None,
        });
        image.name = Some("Albedo".into());
        image
    }];
    scene.textures = vec![Texture::new(ImageId(0))];
    let mut material = Material::default();
    material.pbr_metallic_roughness = Some(baozi_core::PbrMetallicRoughness::default());
    material.emissive = [0.25, 0.125, 0.5];
    material.emissive_strength = 2.0;
    material.ior = Some(1.625);
    material.clearcoat = Some(baozi_core::ClearcoatFactors {
        factor: 0.5,
        roughness: 0.125,
    });
    material.sheen = Some(baozi_core::SheenFactors {
        color: [0.25, 0.5, 0.75],
        roughness: 0.5,
    });
    material.specular = Some(baozi_core::SpecularFactors::default());
    material.transmission = Some(baozi_core::TransmissionFactors { factor: 0.25 });
    material.volume = Some(baozi_core::VolumeFactors {
        thickness: 0.5,
        ..baozi_core::VolumeFactors::default()
    });
    material.anisotropy = Some(baozi_core::AnisotropyFactors {
        strength: 0.5,
        rotation: 0.25,
    });
    material.iridescence = Some(baozi_core::IridescenceFactors {
        factor: 0.5,
        ..baozi_core::IridescenceFactors::default()
    });
    material.bindings.push({
        let mut binding = TextureBinding::new(TextureRole::BaseColor, TextureId(0));
        binding.transform = baozi_core::TextureTransform {
            offset: [0.25, 0.5].into(),
            ..baozi_core::TextureTransform::default()
        };
        binding
    });
    scene.materials = vec![material];
    let (glb, _) = exporter().export_to_bytes("material.glb", &scene).unwrap();
    let document = assert_glb(&glb);
    assert_eq!(document["images"][0]["mimeType"], "image/png");
    assert!(document["images"][0]["uri"].is_null());
    assert_eq!(document["extensionsUsed"].as_array().unwrap().len(), 10);
    let copy = without_source_indices(importer().read_bytes("material.glb", &glb).unwrap().scene);
    assert_eq!(copy.materials, scene.materials);
    let ImageData::Encoded { bytes, .. } = &copy.images[0].data else {
        panic!("expected encoded PNG");
    };
    assert_eq!(bytes.as_ref(), png);
    khronos("material.glb", &glb);

    scene.meshes[0].primitives[0].texcoords.clear();
    let error = exporter()
        .export_to_bytes("missing-uv.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.material_uv",
            ..
        }
    ));
    let (glb, report) = Exporter::default()
        .export_to_bytes("missing-uv.glb", &scene)
        .unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf.material_uv");
    let copy = importer().read_bytes("missing-uv.glb", &glb).unwrap().scene;
    assert!(copy.materials[0].bindings.is_empty());
    khronos("missing-uv.glb", &glb);
}

const TEXTURE_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";

// The 4×4 textures are the lossless WebP and toktx UASTC fixtures used by the exporter tests.
const MODERN_TEXTURES: [(&str, &str, &str); 2] = [
    (
        "EXT_texture_webp",
        "webp",
        "UklGRh4AAABXRUJQVlA4TBEAAAAvA8AAAAfQsFaUtf+BiOh/AAA=",
    ),
    (
        "KHR_texture_basisu",
        "ktx2",
        concat!(
            "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAAAAAAAaAAAACwAAACUAAAAfAAA",
            "AAAAAAAAAAAAAAAAAAAAAAAQAQAAAAAAABAAAAAAAAAAEAAAAAAAAAAsAAAAAAAAAAIAKACmAQIAAwMAABAA",
            "AAAAAAAAAAB/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9r",
            "dHggdjQuNC4yIC8gbGlia3R4IHY0LjQuMgAAMwAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIHVhc3Rj",
            "IC0tdWFzdGNfcXVhbGl0eSAwAAC3Ioz1PxqsAgAAAAAAAAAA",
        ),
    ),
];

fn textured_triangle(bytes: &[u8], media_type: &str) -> Scene {
    let mut primitive = primitive();
    primitive.material = Some(MaterialId(0));
    primitive.texcoords = vec![TexcoordChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    }];
    let mut scene = triangle_scene(primitive);
    scene.images = vec![Image::new(ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some(media_type.into()),
        uri: None,
    })];
    scene.textures = vec![Texture::new(ImageId(0))];
    let mut material = Material::default();
    material.pbr_metallic_roughness = Some(baozi_core::PbrMetallicRoughness::default());
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, TextureId(0)));
    scene.materials = vec![material];
    scene
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn khronos_validates_separate_buffer_and_texture() {
    let stem = "textured";
    let name = format!("{stem}.gltf");
    let buffer_name = format!("{stem}.bin");
    let image_name = format!("{stem}_image_0.png");
    let expected_sidecars = [&buffer_name, &image_name];
    let png = STANDARD.decode(TEXTURE_PNG).unwrap();
    let (assets, export) = exporter()
        .with_option(GltfBufferLayout::Separate)
        .with_option(GltfImageLayout::SeparateFiles)
        .export_to_memory(&name, &textured_triangle(&png, "image/png"))
        .unwrap();
    assert_eq!(assets.primary_name, name);
    for mut sidecars in [
        assets
            .sidecars
            .iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        export.written_sidecars.iter().collect(),
    ] {
        sidecars.sort_unstable();
        assert_eq!(sidecars, expected_sidecars);
    }
    let directory = tempfile::tempdir().unwrap();
    write_validation_assets(directory.path(), &assets).unwrap();
    let bytes = std::fs::read(directory.path().join(&name)).unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["buffers"][0]["uri"], buffer_name);
    assert_eq!(document["images"][0]["uri"], image_name);
    let buffer_length = directory
        .path()
        .join(&buffer_name)
        .metadata()
        .unwrap()
        .len();
    assert_eq!(document["buffers"][0]["byteLength"], buffer_length);
    assert_eq!(
        std::fs::read(directory.path().join(&image_name)).unwrap(),
        png
    );

    let Some(module) = khronos_module() else {
        return;
    };
    let report = validate_khronos(&module, &name, &bytes, Some(directory.path()));
    assert_eq!(report["externalReads"], json!(expected_sidecars));
    let resources = report["info"]["resources"].as_array().unwrap();
    let resource = |pointer: &str| {
        let resource = resources
            .iter()
            .find(|resource| resource["pointer"] == pointer)
            .unwrap_or_else(|| panic!("missing validated resource {pointer}: {report:#}"));
        assert_eq!(resource["storage"], "external");
        resource
    };
    let buffer = resource("/buffers/0");
    assert_eq!(buffer["uri"], buffer_name);
    assert_eq!(buffer["byteLength"], buffer_length);
    let image = resource("/images/0");
    assert_eq!(image["uri"], image_name);
    assert_eq!(image["mimeType"], "image/png");
    assert_eq!(image["image"]["width"], 1);
    assert_eq!(image["image"]["height"], 1);
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn validation_assets_reject_escaping_names_before_writing() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("export");
    std::fs::create_dir(&root).unwrap();
    let absolute = directory.path().join("outside.gltf");
    for name in [
        absolute.to_str().unwrap(),
        "../outside.gltf",
        "nested/../inside.gltf",
        r"nested\..\inside.gltf",
        r"C:\outside.gltf",
    ] {
        for (primary, sidecars) in [
            (name, vec!["valid.bin"]),
            ("valid.gltf", vec!["valid.bin", name]),
        ] {
            let assets = ExportedAssets::new(
                primary,
                vec![1],
                sidecars
                    .into_iter()
                    .map(|name| (name.to_owned(), vec![2]))
                    .collect(),
            );
            let error = write_validation_assets(&root, &assets).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
            assert!(root.read_dir().unwrap().next().is_none(), "{name:?}");
            assert!(!absolute.exists(), "{name:?}");
        }
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
#[test]
fn khronos_confines_external_resource_uris() {
    let Some(module) = khronos_module() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("export");
    let sibling = directory.path().join("export-sibling");
    std::fs::create_dir_all(root.join("textures")).unwrap();
    std::fs::create_dir(&sibling).unwrap();
    let png = STANDARD.decode(TEXTURE_PNG).unwrap();
    std::fs::write(root.join("textures/base color.png"), &png).unwrap();
    let outside = sibling.join("outside.png");
    std::fs::write(&outside, &png).unwrap();
    let check = |uri: &str| {
        let document = json!({"asset": {"version": "2.0"}, "images": [{"uri": uri}]});
        khronos_report(
            &module,
            "external-image.gltf",
            document.to_string().as_bytes(),
            Some(&root),
        )
    };

    let report = check("textures/base%20color.png");
    assert_khronos_clean("external-image.gltf", &report);
    assert_eq!(report["info"]["resources"][0]["image"]["width"], 1);

    let assert_rejected = |uri: &str, reason: &str| {
        let report = check(uri);
        assert!(
            report["issues"]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == "IO_ERROR"
                    && issue["pointer"] == "/images/0/uri"
                    && issue["message"].as_str().unwrap().contains(reason)),
            "{uri}: {report:#}"
        );
    };
    for uri in [
        "../export-sibling/outside.png",
        "%2e%2e/export-sibling/outside.png",
        "textures%2Fbase%20color.png",
        "textures%5Cbase%20color.png",
    ] {
        assert_rejected(uri, "Invalid relative resource URI");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside, root.join("escape.png")).unwrap();
        assert_rejected("escape.png", "Resource escapes export root");
    }
}

#[test]
fn gltf_separate_modern_textures_round_trip_strict() {
    let exporter = exporter().with_option(GltfImageLayout::SeparateFiles);
    for (extension, suffix, fixture) in MODERN_TEXTURES {
        let bytes = STANDARD.decode(fixture).unwrap();
        let media_type = format!("image/{suffix}");
        let scene = textured_triangle(&bytes, &media_type);
        for name in ["texture.gltf", "texture.glb"] {
            let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
            assert!(report.diagnostics.is_empty());
            let document: Value = if name.ends_with(".glb") {
                assert_glb(&assets.primary)
            } else {
                serde_json::from_slice(&assets.primary).unwrap()
            };
            let image_name = format!("texture_image_0.{suffix}");
            assert_eq!(document["images"], json!([{"uri": image_name}]));
            assert_eq!(
                document["textures"],
                json!([{"extensions": {(extension): {"source": 0}}}])
            );
            assert_eq!(document["extensionsUsed"], json!([extension]));
            assert_eq!(document["extensionsRequired"], json!([extension]));

            let primary = AssetPath::new(&assets.primary_name).unwrap();
            let image_path = AssetPath::new(&image_name).unwrap();
            let mut io = MemoryAssetIo::new();
            io.insert(primary.clone(), assets.primary);
            for (name, bytes) in &assets.sidecars {
                io.insert(AssetPath::new(name).unwrap(), bytes.as_slice());
            }
            let copy = importer().read_asset(&io, &primary).unwrap();
            assert!(copy.diagnostics.is_empty());
            assert!(copy.loaded_assets().any(|loaded| loaded == &image_path));
            let mut materials = copy.scene.materials.clone();
            for material in &mut materials {
                material.source_index = None;
            }
            assert_eq!(materials, scene.materials);
            assert_eq!(copy.scene.textures, scene.textures);
            assert_eq!(copy.scene.images.len(), 1);
            assert_eq!(
                copy.scene.images[0].data,
                ImageData::Encoded {
                    bytes: bytes.as_slice().into(),
                    media_type: Some(media_type.clone()),
                    uri: Some(image_name),
                },
            );

            let (reexported, report) = exporter.export_to_memory(name, &copy.scene).unwrap();
            assert!(report.diagnostics.is_empty());
            assert_eq!(reexported.sidecars, assets.sidecars);
        }
    }
}

fn core_texture_document() -> Value {
    let png = STANDARD.decode(TEXTURE_PNG).unwrap();
    let (document, _) = exporter()
        .export_to_bytes("texture.gltf", &textured_triangle(&png, "image/png"))
        .unwrap();
    serde_json::from_slice(&document).unwrap()
}

#[test]
fn gltf_modern_texture_extensions_check_host_declarations_and_image_headers() {
    let strict = importer();
    let read =
        |document: &Value| strict.read_bytes("texture.gltf", document.to_string().as_bytes());
    for (extension, suffix, fixture) in MODERN_TEXTURES {
        let mut document = core_texture_document();
        document["images"] = json!([{"uri": format!("data:image/{suffix};base64,{fixture}")}]);
        document["textures"] = json!([{"extensions": {(extension): {"source": 0}}}]);
        document["extensionsUsed"] = json!([extension]);
        document["extensionsRequired"] = json!([extension]);
        assert!(read(&document).is_ok(), "valid {extension} data URI");

        let mut invalid = document.clone();
        invalid.as_object_mut().unwrap().remove("extensionsUsed");
        let error = read(&invalid).unwrap_err().to_string();
        assert!(error.contains("extensionsUsed"), "{error}");

        let mut invalid = document.clone();
        invalid
            .as_object_mut()
            .unwrap()
            .remove("extensionsRequired");
        let error = read(&invalid).unwrap_err().to_string();
        assert!(error.contains("extensionsRequired"), "{error}");

        let mut invalid = document.clone();
        invalid["images"][0]["extensions"] = json!({(extension): {"source": 0}});
        let error = read(&invalid).unwrap_err().to_string();
        assert!(
            error.contains("invalid host") && error.contains("/images/0"),
            "{error}"
        );

        let mut invalid = document.clone();
        invalid["images"][0]["mimeType"] = json!("image/png");
        let error = read(&invalid).unwrap_err().to_string();
        assert!(
            error.contains("image/png") && error.contains(suffix),
            "{error}"
        );

        let mut invalid = document;
        let mut truncated = STANDARD.decode(fixture).unwrap();
        truncated.truncate(if suffix == "ktx2" { 79 } else { 19 });
        invalid["images"][0]["uri"] = json!(format!(
            "data:image/{suffix};base64,{}",
            STANDARD.encode(truncated),
        ));
        let error = read(&invalid).unwrap_err().to_string();
        assert!(
            error.contains("header") && error.to_ascii_lowercase().contains(suffix),
            "{error}"
        );
    }
}

#[test]
fn gltf_optional_modern_texture_preserves_core_fallback_and_skips_sidecar() {
    let mut document = core_texture_document();
    document["images"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uri": "unavailable.webp"}));
    document["extensionsUsed"] = json!(["EXT_texture_webp"]);
    document["textures"][0]["extensions"] = json!({"EXT_texture_webp": {"source": 1}});
    let strict = importer();
    let report = strict
        .read_bytes("fallback.gltf", document.to_string().as_bytes())
        .unwrap();
    assert_eq!(report.scene.textures[0].image, ImageId(0));
    assert_eq!(report.scene.images.len(), 1);
    assert_eq!(report.loaded_assets().count(), 1);
    assert_eq!(
        report.scene.textures[0].metadata["EXT_texture_webp"],
        MetadataValue::String(r#"{"source":1}"#.into())
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-texture-fallback")
    );

    document["textures"][0]["extensions"]["EXT_texture_webp"]["source"] = json!(2);
    let bytes = document.to_string();
    let error = strict
        .read_bytes("fallback.gltf", bytes.as_bytes())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("EXT_texture_webp") && error.contains("out of range"),
        "{error}"
    );
    let report = strict
        .with_mode(ImportMode::Lenient)
        .read_bytes("fallback.gltf", bytes.as_bytes())
        .unwrap();
    assert_eq!(report.scene.textures[0].image, ImageId(0));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-texture-fallback")
    );
}

#[cfg(feature = "format-vrm")]
#[test]
fn vrm_expression_and_visibility_bindings_follow_generated_mesh_nodes() {
    use baozi_core::vrm::{
        VrmAvatar, VrmData, VrmExpression, VrmExpressions, VrmFirstPerson, VrmHumanBone,
        VrmHumanoid, VrmMeshAnnotation, VrmMeshAnnotationKind, VrmMeta, VrmMorphTargetBind,
        VrmSpecVersion,
    };

    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let head = scene.add_root_node(Node::new());
    let static_mesh = scene.add_mesh(LogicalMesh::new(vec![primitive()]));
    scene.add_mesh_instance(head, static_mesh).unwrap();
    let mut morph = primitive();
    morph.morph_deltas.push(MorphTargetDeltas::default());
    let mut mesh = LogicalMesh::new(vec![morph]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let animated_mesh = scene.add_mesh(mesh);
    scene.add_mesh_instance(head, animated_mesh).unwrap();
    scene.add_mesh_instance(head, animated_mesh).unwrap();

    let mut meta = VrmMeta::default();
    meta.name = Some("Avatar".into());
    meta.authors.push("Baozi".into());
    meta.license_url = Some("https://vrm.dev/licenses/1.0/".into());
    let mut expression = VrmExpression::default();
    expression
        .morph_target_binds
        .push(VrmMorphTargetBind::new(head, 0, 0.5));
    let mut expressions = VrmExpressions::default();
    expressions.preset.insert("happy".into(), expression);
    let mut avatar = VrmAvatar::new("1.0");
    avatar.meta = Some(meta);
    let mut human_bones = BTreeMap::from([("head".into(), VrmHumanBone::new(head))]);
    for &bone in VrmHumanoid::REQUIRED_V1_BONES {
        human_bones
            .entry(bone.into())
            .or_insert_with(|| VrmHumanBone::new(scene.add_root_node(Node::new())));
    }
    avatar.humanoid = Some(VrmHumanoid::new(human_bones));
    avatar.expressions = Some(expressions);
    avatar.first_person = Some(VrmFirstPerson::new(vec![VrmMeshAnnotation::new(
        head,
        VrmMeshAnnotationKind::ThirdPersonOnly,
    )]));
    let mut vrm = VrmData::new(VrmSpecVersion::V1);
    vrm.avatar = Some(avatar);
    scene.vrm = Some(Box::new(vrm));

    let (glb, _) = exporter().export_to_bytes("avatar.glb", &scene).unwrap();
    let document = assert_glb(&glb);
    let avatar = &document["extensions"]["VRMC_vrm"];
    assert_eq!(
        avatar.pointer("/expressions/preset/happy/morphTargetBinds"),
        Some(&json!([
            {"node": 15, "index": 0, "weight": 0.5},
            {"node": 16, "index": 0, "weight": 0.5}
        ]))
    );
    assert_eq!(
        avatar.pointer("/firstPerson/meshAnnotations"),
        Some(&json!([
            {"node": 0, "type": "thirdPersonOnly"},
            {"node": 15, "type": "thirdPersonOnly"},
            {"node": 16, "type": "thirdPersonOnly"}
        ]))
    );
    importer().read_bytes("avatar.glb", &glb).unwrap();
}

#[cfg(feature = "format-vrm")]
#[test]
fn vrm_roundtrip_preserves_remapped_nodes_materials_and_images() {
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";
    let mut hips_children = vec![3usize, 4usize];
    let mut nodes = vec![
        json!({"name": "Unselected"}),
        json!({"name": "Unused"}),
        json!({"name": "Hips", "children": []}),
        json!({"name": "Head", "mesh": 0, "extensions": {
            "VRMC_node_constraint": {"specVersion": "1.0", "constraint": {"rotation": {"source": 2, "weight": 0.5}}}
        }}),
        json!({"name": "Tail"}),
    ];
    let mut human_bones = serde_json::Map::from_iter([
        ("hips".into(), json!({"node": 2})),
        ("head".into(), json!({"node": 3})),
        ("tail".into(), json!({"node": 4})),
    ]);
    for &bone in baozi_core::vrm::VrmHumanoid::REQUIRED_V1_BONES {
        if !human_bones.contains_key(bone) {
            let index = nodes.len();
            hips_children.push(index);
            nodes.push(json!({"name": bone}));
            human_bones.insert(bone.into(), json!({"node": index}));
        }
    }
    nodes[2]["children"] = json!(hips_children);
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [2]}],
        "nodes": nodes,
        "meshes": [{"primitives": [{
            "mode": 0, "attributes": {"POSITION": 0, "TEXCOORD_0": 1},
            "material": 1, "targets": [{"POSITION": 0}]
        }]}],
        "accessors": [
            {"componentType": 5126, "type": "VEC3", "count": 1, "min": [0, 0, 0], "max": [0, 0, 0]},
            {"componentType": 5126, "type": "VEC2", "count": 1}
        ],
        "images": [{"uri": "unused.png"}, {"uri": png}, {"name": "Thumbnail", "uri": png}],
        "textures": [{"source": 1}],
        "materials": [{"name": "Unused"}, {
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}},
            "extensions": {
                "KHR_materials_unlit": {},
                "KHR_materials_emissive_strength": {"emissiveStrength": 2.0},
                "VRMC_materials_mtoon": {"specVersion": "1.0", "shadeColorFactor": [0.125, 0.25, 0.5]}
            }
        }],
        "extensionsUsed": ["KHR_materials_unlit", "KHR_materials_emissive_strength", "VRMC_vrm", "VRMC_node_constraint", "VRMC_materials_mtoon", "VRMC_springBone"],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {"name": "Avatar", "authors": ["Baozi"], "licenseUrl": "https://vrm.dev/licenses/1.0/", "thumbnailImage": 2},
                "humanoid": {"humanBones": Value::Object(human_bones)},
                "expressions": {"preset": {"happy": {
                    "morphTargetBinds": [{"node": 3, "index": 0, "weight": 0.5}],
                    "materialColorBinds": [{"material": 1, "type": "color", "targetValue": [0.25, 0.5, 0.75, 1.0]}]
                }, "smile": {"morphTargetBinds": [{"node": 3, "index": 0, "weight": 0.25}]}}}
            },
            "VRMC_springBone": {"specVersion": "1.0", "springs": [{"name": "Tip", "center": 2, "joints": [{"node": 3}]}]}
        }
    });
    let scene = importer()
        .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1)))
        .read_bytes("avatar.vrm", &serde_json::to_vec(&document).unwrap())
        .unwrap()
        .scene;
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.images.len(), 2);
    let (glb, report) = exporter().export_to_bytes("avatar.glb", &scene).unwrap();
    assert!(report.diagnostics.is_empty());
    let document = assert_glb(&glb);
    let avatar = &document["extensions"]["VRMC_vrm"];
    assert_eq!(
        document["materials"][0]["extensions"]["KHR_materials_unlit"],
        json!({})
    );
    assert!(
        document["extensionsUsed"]
            .as_array()
            .unwrap()
            .contains(&json!("KHR_materials_unlit"))
    );
    assert_eq!(
        avatar.pointer("/humanoid/humanBones/hips/node"),
        Some(&json!(0))
    );
    assert_eq!(avatar.pointer("/meta/thumbnailImage"), Some(&json!(1)));
    assert_eq!(
        avatar.pointer("/humanoid/humanBones/tail/node"),
        Some(&json!(2))
    );
    assert_eq!(
        avatar.pointer("/expressions/preset/happy/materialColorBinds/0/material"),
        Some(&json!(0))
    );
    assert_eq!(
        avatar.pointer("/expressions/preset/happy/morphTargetBinds/0/node"),
        Some(&json!(1))
    );
    assert_eq!(
        avatar.pointer("/expressions/preset/smile/morphTargetBinds/0/node"),
        Some(&json!(1))
    );
    assert_eq!(
        document.pointer("/extensions/VRMC_springBone/springs/0/joints/0/node"),
        Some(&json!(1))
    );
    assert_eq!(
        document.pointer("/nodes/1/extensions/VRMC_node_constraint/constraint/rotation/source"),
        Some(&json!(0))
    );
    let copy = importer().read_bytes("avatar.glb", &glb).unwrap().scene;
    let vrm = copy.vrm.as_deref().unwrap();
    assert_eq!(vrm.human_bone("head"), Some(NodeId(1)));
    assert_eq!(vrm.human_bone("tail"), Some(NodeId(2)));
    let thumbnail = vrm
        .avatar
        .as_ref()
        .unwrap()
        .meta
        .as_ref()
        .unwrap()
        .thumbnail_image
        .unwrap();
    assert_eq!(thumbnail, ImageId(1));
    assert_eq!(copy.materials[0].toon, scene.materials[0].toon);
    assert_eq!(copy.materials[0].emissive_strength, 2.0);
    let (ImageData::Encoded { bytes: source, .. }, ImageData::Encoded { bytes: result, .. }) =
        (&scene.images[1].data, &copy.images[1].data)
    else {
        panic!("thumbnail payload should stay encoded");
    };
    assert_eq!(result, source);

    #[cfg(feature = "postprocess")]
    {
        use baozi_postprocess::{Pipeline, RemoveRedundantMaterials};

        let mut scene = scene;
        scene.textures[0].image = ImageId(1);
        Pipeline::new()
            .with_target_space(SceneSpace::WGPU)
            .with(RemoveRedundantMaterials::default())
            .run(&mut scene)
            .unwrap();
        assert_eq!(scene.images.len(), 1);
        let (glb, report) = exporter().export_to_bytes("pruned.glb", &scene).unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.code != "gltf.vrm_space")
        );
        let copy = importer().read_bytes("pruned.glb", &glb).unwrap().scene;
        let thumbnail = copy.images.first().unwrap();
        assert_eq!(thumbnail.name.as_deref(), Some("Thumbnail"));
        assert_eq!(
            assert_glb(&glb)["extensions"]["VRMC_vrm"]["meta"]["thumbnailImage"],
            0
        );
    }
    khronos("avatar.glb", &glb);
}

fn assert_glb(glb: &[u8]) -> Value {
    assert_eq!(&glb[..8], b"glTF\x02\0\0\0");
    let u32_at = |offset| u32::from_le_bytes(glb[offset..offset + 4].try_into().unwrap()) as usize;
    assert_eq!(u32_at(8), glb.len());
    assert_eq!(&glb[16..20], b"JSON");
    let json_size = u32_at(12);
    assert_eq!(json_size % 4, 0);
    let json_end = 20 + json_size;
    let json = &glb[20..json_end];
    let json_unpadded = json.trim_ascii_end();
    assert!(json[json_unpadded.len()..].iter().all(|&byte| byte == b' '));
    let document: Value = serde_json::from_slice(json).unwrap();
    if document["buffers"].is_array() {
        let len = u32_at(json_end);
        assert_eq!(&glb[json_end + 4..json_end + 8], b"BIN\0");
        assert_eq!(len % 4, 0);
        assert_eq!(len + json_end + 8, glb.len());
        let declared =
            usize::try_from(document["buffers"][0]["byteLength"].as_u64().unwrap()).unwrap();
        assert!(
            matches!(len.checked_sub(declared), Some(0..=3)),
            "invalid GLB BIN padding: chunk length {len}, declared buffer length {declared}"
        );
        assert!(glb[json_end + 8 + declared..].iter().all(|&byte| byte == 0));
        for view in document["bufferViews"].as_array().unwrap() {
            let offset = view["byteOffset"].as_u64().unwrap() as usize;
            assert_eq!(offset % 4, 0);
            assert!(offset + view["byteLength"].as_u64().unwrap() as usize <= declared);
        }
    } else {
        assert_eq!(json_end, glb.len());
    }
    document
}

fn validate_gltf_output(name: &str, bytes: &[u8]) -> Scene {
    let report = baozi::Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, bytes)
        .unwrap();
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    khronos(name, bytes);
    report.scene
}

fn khronos(name: &str, bytes: &[u8]) {
    if let Some(module) = khronos_module() {
        validate_khronos(&module, name, bytes, None);
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn write_validation_assets(root: &Path, assets: &ExportedAssets) -> io::Result<()> {
    let outputs = std::iter::once((assets.primary_name.as_str(), assets.primary.as_slice())).chain(
        assets
            .sidecars
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
    );
    for (name, _) in outputs.clone() {
        // Export bundles use sibling filenames across all platforms.
        if matches!(name, "" | "." | "..") || name.contains(['/', '\\', ':', '\0']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid exported filename {name:?}"),
            ));
        }
    }
    for (name, bytes) in outputs {
        std::fs::write(root.join(name), bytes)?;
    }
    Ok(())
}

fn khronos_module() -> Option<PathBuf> {
    let Some(configured) = std::env::var_os("BAOZI_GLTF_VALIDATOR") else {
        assert_ne!(
            std::env::var_os("BAOZI_REQUIRE_GLTF_VALIDATOR").as_deref(),
            Some(OsStr::new("1")),
            "BAOZI_GLTF_VALIDATOR must be set when BAOZI_REQUIRE_GLTF_VALIDATOR=1"
        );
        return None;
    };
    assert!(!configured.is_empty(), "BAOZI_GLTF_VALIDATOR is empty");
    let module = Path::new(&configured)
        .canonicalize()
        .unwrap_or_else(|error| {
            panic!("invalid BAOZI_GLTF_VALIDATOR path {configured:?}: {error}")
        });
    Some(module)
}

fn validator_command() -> Command {
    Command::new(std::env::var_os("BAOZI_NODE").unwrap_or_else(|| "node".into()))
}

fn validate_khronos(module: &Path, name: &str, bytes: &[u8], root: Option<&Path>) -> Value {
    let report = khronos_report(module, name, bytes, root);
    assert_khronos_clean(name, &report);
    report
}

fn khronos_report(module: &Path, name: &str, bytes: &[u8], root: Option<&Path>) -> Value {
    let script = r#"
        const fs = require('node:fs');
        const path = require('node:path');
        const [modulePath, name, exportRoot] = process.argv.slice(1);
        const options = { uri: name, maxIssues: 0 };
        const externalReads = new Set();
        if (exportRoot !== undefined) {
            const root = fs.realpathSync.native(exportRoot);
            const rootPrefix = root.endsWith(path.sep) ? root : root + path.sep;
            options.externalResourceFunction = async (uri) => {
                const segments = uri.split('/').map((segment) => decodeURIComponent(segment));
                if (/[?#]/.test(uri) || segments.some((segment) =>
                    !segment || segment === '.' || segment === '..' || /[/\\:\x00-\x1f\x7f]/.test(segment))) {
                    throw new Error(`Invalid relative resource URI: ${uri}`);
                }
                const file = fs.realpathSync.native(path.join(root, ...segments));
                // Both paths are canonical, so keep case and the directory boundary intact.
                if (!file.startsWith(rootPrefix)) {
                    throw new Error(`Resource escapes export root: ${uri}`);
                }
                if (!fs.statSync(file).isFile()) {
                    throw new Error(`Resource is not a regular file: ${uri}`);
                }
                // Copy out of the Node buffer pool to give the validator an exact backing buffer.
                const bytes = fs.readFileSync(file);
                externalReads.add(segments.join('/'));
                return new Uint8Array(bytes);
            };
        }
        require(modulePath).validateBytes(new Uint8Array(fs.readFileSync(0)), options)
            .then((report) => {
                report.externalReads = [...externalReads].sort();
                process.stdout.write(JSON.stringify(report));
            })
            .catch((error) => { console.error(error); process.exitCode = 1; });
    "#;
    let mut command = validator_command();
    command
        .args(["-e", script, "--"])
        .arg(module)
        .arg(name)
        .args(root);
    let output = run_node(&mut command, bytes, Duration::from_secs(30))
        .unwrap_or_else(|error| panic!("Khronos Validator failed to run for {name}: {error}"));
    assert!(
        output.status.success(),
        "Khronos Validator failed for {name}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn khronos_node_times_out_during_input_and_exit() {
    if khronos_module().is_none() {
        return;
    }
    let large_input = vec![0; 2 * 1024 * 1024];
    let timeout = Duration::from_millis(500);
    let stall_after_input = "require('node:fs').readFileSync(0); setTimeout(() => {}, 3000)";
    for (phase, script, bytes) in [
        (
            "stdin",
            "setTimeout(() => {}, 3000)",
            large_input.as_slice(),
        ),
        ("exit", stall_after_input, b"input".as_slice()),
    ] {
        let error = run_node(validator_command().args(["-e", script]), bytes, timeout).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{phase}: {error}");
    }
}

fn run_node(command: &mut Command, bytes: &[u8], timeout: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("start Node ({:?}): {error}", command.get_program()),
            )
        })?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    thread::scope(|scope| {
        let input = scope.spawn(move || stdin.write_all(bytes));
        let output = scope.spawn(move || read_pipe(stdout));
        let errors = scope.spawn(move || read_pipe(stderr));

        let status = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("Node timed out after {timeout:?}"),
                ));
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(error) => break Err(error),
            }
            thread::sleep(remaining.min(Duration::from_millis(5)));
        };
        if status.is_err() {
            // Closing Node's pipe ends releases the scoped I/O threads.
            let _ = child.kill();
            child.wait()?;
        }
        let status = status?;
        let written = input.join().unwrap();
        let stdout = output.join().unwrap()?;
        let stderr = errors.join().unwrap()?;
        if status.success() {
            written?;
        }
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })
}

fn read_pipe(mut pipe: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn assert_khronos_clean(name: &str, report: &Value) {
    let issues = &report["issues"];
    assert_eq!(issues["numErrors"], 0, "{name}: {issues:#}");
    for issue in issues["messages"].as_array().unwrap() {
        let code = issue["code"].as_str().unwrap();
        assert!(
            !matches!(code, "IO_ERROR" | "BUFFER_GLB_CHUNK_TOO_BIG"),
            "{name}: rejected Khronos diagnostic {code}: {issues:#}"
        );
    }
}
