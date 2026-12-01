#![cfg(feature = "format-gltf")]

use std::collections::BTreeMap;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, Camera, Image, ImageData, InfluenceRows, Light, LogicalMesh, Mat4, Material,
    MeshId, MetadataMap, MetadataValue, Node, NodeId, Positions, Primitive, Scene, SceneSpace,
    ShadingModel, Skin, TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureId,
    TextureRole, TopologyKind,
};
use baozi_export::{
    ExportError, ExportErrorKind, ExportMode, ExportOptions, Exporter,
    formats::{
        GltfBuffer, GltfExportExtension, GltfExportExtensionContext, GltfExportExtensions,
        GltfExtensionTarget as Target,
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const VENDOR: &str = "VENDOR_physics";
const KEY: &str = "example:physics";
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";
const MTOON: &str = "VRMC_materials_mtoon";

type Hook = fn(&Scene, &mut GltfExportExtensionContext<'_, '_>) -> Result<(), ExportError>;

struct Extension(&'static str, Hook);

impl GltfExportExtension for Extension {
    fn name(&self) -> &'static str {
        self.0
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut GltfExportExtensionContext<'_, '_>,
    ) -> Result<(), ExportError> {
        (self.1)(scene, ctx)
    }
}

fn options(handler: Hook) -> ExportOptions {
    ExportOptions::new()
        .with_mode(ExportMode::Strict)
        .with_option(GltfExportExtensions::default().with_extension(Extension(VENDOR, handler)))
}

fn scene() -> Scene {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    let root = scene.add_root_node(Node::new());
    scene.add_child_node(root, Node::new()).unwrap();
    scene
}

fn points_mesh() -> LogicalMesh {
    LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        Positions::F32(vec![[0.0; 3]]),
    )])
}

fn add_texture(scene: &mut Scene) -> TextureId {
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: STANDARD.decode(PNG).unwrap().into(),
        media_type: None,
        uri: None,
    }));
    scene.add_texture(Texture::new(image))
}

fn glb(bytes: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&bytes[..4], b"glTF");
    let json_end = 20 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    assert_eq!(&bytes[json_end + 4..json_end + 8], b"BIN\0");
    (
        serde_json::from_slice(&bytes[20..json_end]).unwrap(),
        &bytes[json_end + 8..],
    )
}

#[test]
fn custom_views_and_node_references_work_with_all_buffer_storage() {
    let mut scene = scene();
    scene
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bytes(vec![1, 2, 3]));
    scene[NodeId(0)]
        .metadata
        .insert(VENDOR.into(), MetadataValue::Uint(1));
    let options = options(|scene, ctx| {
        let MetadataValue::Bytes(bytes) = &scene.metadata[VENDOR] else {
            panic!("physics bytes")
        };
        let MetadataValue::Uint(target) = scene[NodeId(0)].metadata[VENDOR] else {
            panic!("target node ID")
        };
        let first = ctx.append_buffer_view(bytes)?;
        let second = ctx.append_buffer_view(&[4, 5])?;
        ctx.attach_from_metadata(
            Target::Document,
            VENDOR,
            &json!({"views": [first, second]}).to_string(),
        )?;
        let node = ctx.node_index(NodeId::new(target.try_into().unwrap()))?;
        ctx.attach_from_metadata(
            Target::Node(NodeId(0)),
            VENDOR,
            &json!({"target": node}).to_string(),
        )?;
        ctx.require()
    });
    let check = |document: &Value| {
        assert_eq!(document["extensionsRequired"], json!([VENDOR]));
        assert_eq!(document["extensionsUsed"], json!([VENDOR]));
        assert_eq!(document["extensions"][VENDOR], json!({"views": [0, 1]}));
        assert_eq!(
            document["nodes"][0]["extensions"][VENDOR],
            json!({"target": 1})
        );
        assert_eq!(document["nodes"][0]["children"], json!([1]));
        assert!(document.get("extras").is_none());
        assert!(document["nodes"][0].get("extras").is_none());
        assert_eq!(document["buffers"][0]["byteLength"], 6);
        assert_eq!(
            document["bufferViews"],
            json!([
                {"buffer": 0, "byteLength": 3, "byteOffset": 0},
                {"buffer": 0, "byteLength": 2, "byteOffset": 4},
            ])
        );
    };

    let exporter = Exporter::default();
    let error = exporter
        .export_to_bytes_with(
            "physics.glb",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.extension_metadata",
            ..
        }
    ));
    let (bytes, report) = exporter
        .export_to_bytes_with("physics.glb", &scene, &options)
        .unwrap();
    let (document, bin) = glb(&bytes);
    check(&document);
    assert_eq!(bin, &[1, 2, 3, 0, 4, 5, 0, 0]);
    assert!(document["buffers"][0].get("uri").is_none());
    assert!(report.diagnostics.is_empty());

    let mut writer = Vec::new();
    exporter
        .export_to_writer_with("physics.glb", &scene, &mut writer, &options)
        .unwrap();
    assert_eq!(writer, bytes);

    let (bytes, _) = exporter
        .export_to_bytes_with("physics.gltf", &scene, &options)
        .unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    check(&document);
    let encoded = document["buffers"][0]["uri"]
        .as_str()
        .unwrap()
        .strip_prefix("data:application/octet-stream;base64,")
        .unwrap();
    assert_eq!(STANDARD.decode(encoded).unwrap(), [1, 2, 3, 0, 4, 5]);

    let (assets, report) = exporter
        .export_to_memory_with("physics.gltf", &scene, &options)
        .unwrap();
    let document: Value = serde_json::from_slice(&assets.primary).unwrap();
    check(&document);
    assert_eq!(document["buffers"][0]["uri"], "physics.bin");
    assert_eq!(report.written_sidecars, ["physics.bin"]);
    assert_eq!(
        assets.sidecars,
        [("physics.bin".into(), vec![1, 2, 3, 0, 4, 5])]
    );

    let error = exporter
        .export_to_bytes_with(
            "physics.gltf",
            &scene,
            &options.with_option(GltfBuffer::Separate),
        )
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "export.sidecars",
            ..
        }
    ));
}

#[test]
fn metadata_consumption_keeps_authored_extras_and_unhandled_keys() {
    let mut scene = scene();
    scene.metadata = MetadataMap::from([
        (KEY.into(), MetadataValue::Bool(true)),
        (
            "extras".into(),
            MetadataValue::Map(MetadataMap::from([(
                KEY.into(),
                MetadataValue::String("authored".into()),
            )])),
        ),
    ]);
    scene[NodeId(0)].metadata = MetadataMap::from([
        (KEY.into(), MetadataValue::Bool(true)),
        ("extras".into(), MetadataValue::String("scalar".into())),
    ]);
    scene[NodeId(1)]
        .metadata
        .insert(KEY.into(), MetadataValue::Bool(true));

    let exporter = Exporter::default();
    let plain = exporter.export_to_bytes("physics.gltf", &scene).unwrap().0;
    let empty = exporter
        .export_to_bytes_with("physics.gltf", &scene, &options(|_, _| Ok(())))
        .unwrap()
        .0;
    assert_eq!(plain, empty);

    let options = options(|_, ctx| {
        ctx.attach_from_metadata(Target::Document, KEY, &json!({"enabled": true}).to_string())?;
        ctx.attach_from_metadata(
            Target::Node(NodeId(0)),
            KEY,
            &json!({"enabled": true}).to_string(),
        )
    });
    let (bytes, _) = exporter
        .export_to_bytes_with("physics.gltf", &scene, &options)
        .unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["extensionsUsed"], json!([VENDOR]));
    assert!(document.get("extensionsRequired").is_none());
    assert_eq!(document["extras"], json!({(KEY): "authored"}));
    assert_eq!(document["nodes"][0]["extras"], "scalar");
    assert_eq!(document["nodes"][1]["extras"], json!({(KEY): true}));
    assert!(document["nodes"][1].get("extensions").is_none());
}

#[test]
fn namespaced_claim_leaves_raw_extension_metadata_pending_on_the_same_node() {
    const NAMESPACED: &str = "vendor:physics";
    let mut scene = scene();
    scene[NodeId(0)].metadata = MetadataMap::from([
        (NAMESPACED.into(), MetadataValue::Bool(true)),
        (
            VENDOR.into(),
            MetadataValue::String(r#"{"raw":true}"#.into()),
        ),
    ]);
    let encode = options(|_, ctx| {
        ctx.attach_from_metadata(
            Target::Node(NodeId(0)),
            NAMESPACED,
            &json!({"authored": true}).to_string(),
        )
    });
    let exporter = Exporter::default();
    let error = exporter
        .export_to_bytes_with("physics.gltf", &scene, &encode)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature { code: "gltf.extension_metadata", message }
            if message.contains(VENDOR)
    ));

    let (bytes, report) = exporter
        .export_to_bytes_with(
            "physics.gltf",
            &scene,
            &encode.with_mode(ExportMode::Lenient),
        )
        .unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.extension_metadata");
    assert_eq!(
        document["nodes"][0]["extensions"][VENDOR],
        json!({"authored": true})
    );
    assert!(document["nodes"][0].get("extras").is_none());

    let encode_raw =
        options(|_, ctx| ctx.attach(Target::Node(NodeId(0)), &json!({"raw": true}).to_string()));
    let (bytes, report) = exporter
        .export_to_bytes_with("physics.gltf", &scene, &encode_raw)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        document["nodes"][0]["extensions"][VENDOR],
        json!({"raw": true})
    );
    assert_eq!(document["nodes"][0]["extras"], json!({(NAMESPACED): true}));
}

#[test]
fn a_registered_handler_does_not_hide_raw_extension_loss() {
    let mut scene = scene();
    scene[NodeId(0)]
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bool(true));
    scene[NodeId(1)].metadata = MetadataMap::from([
        (VENDOR.into(), MetadataValue::String("{}".into())),
        (
            "extras".into(),
            MetadataValue::Map(MetadataMap::from([(
                VENDOR.into(),
                MetadataValue::Bool(true),
            )])),
        ),
    ]);
    let emitting = options(|_, ctx| {
        ctx.attach_from_metadata(
            Target::Node(NodeId(0)),
            VENDOR,
            &json!({"encoded": true}).to_string(),
        )?;
        ctx.attach(Target::Document, "{}")
    });
    let exporter = Exporter::default();
    let error = exporter
        .export_to_bytes_with("physics.gltf", &scene, &emitting)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.extension_metadata",
            ..
        }
    ));

    let (bytes, report) = exporter
        .export_to_bytes_with(
            "physics.gltf",
            &scene,
            &emitting.with_mode(ExportMode::Lenient),
        )
        .unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.extension_metadata");
    assert_eq!(document["extensions"][VENDOR], json!({}));
    assert_eq!(
        document["nodes"][0]["extensions"][VENDOR],
        json!({"encoded": true})
    );
    assert!(document["nodes"][0].get("extras").is_none());
    assert_eq!(document["nodes"][1]["extras"], json!({(VENDOR): true}));
    assert!(document["nodes"][1].get("extensions").is_none());

    scene[NodeId(1)].metadata.remove(VENDOR);
    let failed_claim = options(|_, ctx| {
        let target = Target::Node(NodeId(0));
        assert!(ctx.attach_from_metadata(target, VENDOR, "[]").is_err());
        ctx.attach(Target::Document, "{}")
    });
    let error = exporter
        .export_to_bytes_with("physics.gltf", &scene, &failed_claim)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.extension_metadata",
            ..
        }
    ));
}

#[test]
fn only_the_matching_handler_can_consume_a_raw_key() {
    const OTHER: &str = "OTHER_physics";
    let mut scene = scene();
    scene
        .metadata
        .insert(OTHER.into(), MetadataValue::Bool(true));
    let extensions = GltfExportExtensions::default()
        .with_extension(Extension(VENDOR, |_, ctx| {
            ctx.attach_from_metadata(Target::Document, OTHER, "{}")
        }))
        .with_extension(Extension(OTHER, |_, _| Ok(())));
    let error = Exporter::default()
        .export_to_bytes_with(
            "physics.gltf",
            &scene,
            &ExportOptions::new().with_option(extensions),
        )
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains(OTHER))
    );
}

#[test]
fn declaration_marker_restores_used_and_required_without_a_payload() {
    let exporter = Exporter::default();
    let ignore = [
        ExportOptions::new().with_mode(ExportMode::Strict),
        options(|_, ctx| ctx.declare_used()),
    ];
    let encode = options(|_, ctx| {
        assert!(matches!(
            ctx.metadata_targets().next(),
            Some((Target::Document, MetadataValue::Bool(_)))
        ));
        ctx.declare_from_metadata()?;
        assert!(ctx.metadata_targets().next().is_none());
        Ok(())
    });
    for required in [false, true] {
        let mut scene = scene();
        scene
            .metadata
            .insert(VENDOR.into(), MetadataValue::Bool(required));
        for ignore in &ignore {
            let error = exporter
                .export_to_bytes_with("physics.gltf", &scene, ignore)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.extension_metadata",
                    ..
                }
            ));
        }

        let (bytes, report) = exporter
            .export_to_bytes_with("physics.gltf", &scene, &encode)
            .unwrap();
        let document: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(document["extensionsUsed"], json!([VENDOR]));
        assert_eq!(
            document.get("extensionsRequired"),
            required.then(|| json!([VENDOR])).as_ref()
        );
        assert!(document.get("extensions").is_none());
    }
}

#[test]
fn declaration_claim_requires_a_boolean_on_the_document() {
    let mut scene = scene();
    scene
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("{}".into()));
    scene[NodeId(0)]
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bool(true));
    let encode = options(|_, ctx| {
        let error = ctx.declare_from_metadata().unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains(VENDOR))
        );
        assert_eq!(ctx.metadata_targets().count(), 2);
        ctx.attach_from_metadata(Target::Document, VENDOR, "{}")?;
        ctx.attach_from_metadata(Target::Node(NodeId(0)), VENDOR, "{}")
    });
    let (bytes, report) = Exporter::default()
        .export_to_bytes_with("physics.gltf", &scene, &encode)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["extensions"][VENDOR], json!({}));
    assert!(document.get("extensionsRequired").is_none());
}

#[test]
fn malformed_extensions_fail_before_output() {
    let cases: [(Hook, &str); 6] = [
        (|_, ctx| ctx.append_buffer_view(&[]).map(|_| ()), "nonempty"),
        (|_, ctx| ctx.attach(Target::Document, "[]"), "JSON object"),
        (
            |_, ctx| ctx.attach(Target::Node(NodeId(2)), "{}"),
            "source node",
        ),
        (
            |_, ctx| ctx.attach(Target::Material(0), "{}"),
            "was not emitted",
        ),
        (
            |_, ctx| {
                ctx.attach(
                    Target::TextureInfo {
                        material: 0,
                        role: TextureRole::BaseColor,
                    },
                    "{}",
                )
            },
            "was not emitted",
        ),
        (
            |_, ctx| {
                ctx.attach(Target::Document, "{}")?;
                ctx.attach(Target::Document, "{}")
            },
            "already contains",
        ),
    ];
    let exporter = Exporter::default();
    let mut scene = scene();
    scene.add_mesh(points_mesh()); // The encoder creates a third node for the unplaced mesh.
    for (handler, text) in cases {
        let mut bytes = Vec::new();
        let error = exporter
            .export_to_writer_with("physics.gltf", &scene, &mut bytes, &options(handler))
            .unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains(text)),
            "{error}"
        );
        assert!(bytes.is_empty());
    }

    for names in [
        vec!["KHR_lights_punctual"],
        vec!["EXT_meshopt_compression"],
        vec!["VENDOR_/bad"],
        vec![VENDOR, VENDOR],
    ] {
        let extensions =
            names
                .into_iter()
                .fold(GltfExportExtensions::default(), |options, name| {
                    options.with_extension(Extension(name, |_, _| panic!("invalid registry")))
                });
        let error = exporter
            .export_to_bytes_with(
                "physics.gltf",
                &scene,
                &ExportOptions::new().with_option(extensions),
            )
            .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::InvalidData(_)));
    }
}

#[test]
fn consumes_extension_metadata_on_all_emitted_host_types() {
    let mut scene = scene();
    let mut mesh = points_mesh();
    mesh.metadata
        .insert(VENDOR.into(), MetadataValue::String("mesh".into()));
    mesh.primitives[0]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("primitive".into()));
    scene.add_mesh(mesh);
    let texture = add_texture(&mut scene);
    scene[texture]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("texture".into()));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    material
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("material".into()));
    material.metadata.insert(
        "pbrMetallicRoughness".into(),
        MetadataValue::Map(MetadataMap::from([(
            "baseColorTexture".into(),
            MetadataValue::Map(MetadataMap::from([
                (VENDOR.into(), MetadataValue::String("textureInfo".into())),
                (
                    "extras".into(),
                    MetadataValue::Map(MetadataMap::from([(
                        VENDOR.into(),
                        MetadataValue::Bool(true),
                    )])),
                ),
            ])),
        )])),
    );
    scene.add_material(material);
    let mut toon = Material {
        shading_model: ShadingModel::Toon,
        bindings: vec![TextureBinding::new(TextureRole::ShadeColor, texture)],
        ..Material::default()
    };
    toon.metadata.insert(
        MTOON.into(),
        MetadataValue::Map(MetadataMap::from([(
            "shadeMultiplyTexture".into(),
            MetadataValue::Map(MetadataMap::from([
                (
                    VENDOR.into(),
                    MetadataValue::String("toonTextureInfo".into()),
                ),
                (
                    "extensions".into(),
                    MetadataValue::Map(MetadataMap::from([(
                        VENDOR.into(),
                        MetadataValue::Map(MetadataMap::new()),
                    )])),
                ),
            ])),
        )])),
    );
    scene.add_material(toon);
    let camera = scene.add_camera(Camera::default());
    let light = scene.add_light(Light::default());
    let root = NodeId(0);
    scene[root].cameras.push(camera);
    scene[root].lights.push(light);
    scene[camera]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("camera".into()));
    scene[light]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("light".into()));
    let skin = scene.add_skin(Skin::new(vec![root], vec![Mat4::IDENTITY]));
    scene[skin]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("skin".into()));
    let animation = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(root),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
        )],
    ));
    scene[animation]
        .metadata
        .insert(VENDOR.into(), MetadataValue::String("animation".into()));

    let options = options(|_, ctx| {
        let view = ctx.append_buffer_view(&[0xfe, 0xff])?;
        ctx.attach(Target::Document, &json!({"bufferView": view}).to_string())?;
        let targets: Vec<_> = ctx.metadata_targets().collect();
        assert_eq!(targets.len(), 10);
        for (target, metadata) in targets {
            let MetadataValue::String(owner) = metadata else {
                panic!("host name")
            };
            let payload = json!({"owner": owner});
            match target {
                Target::Mesh(_) | Target::Camera(_) => ctx.attach(target, &payload.to_string())?,
                _ => ctx.attach_from_metadata(target, VENDOR, &payload.to_string())?,
            }
        }
        assert!(
            ctx.attach(
                Target::TextureInfo {
                    material: 0,
                    role: TextureRole::Height
                },
                "{}"
            )
            .is_err()
        );
        assert!(
            ctx.attach(
                Target::TextureInfo {
                    material: 0,
                    role: TextureRole::Normal
                },
                "{}"
            )
            .is_err()
        );
        Ok(())
    });
    let (bytes, report) = Exporter::default()
        .export_to_bytes_with("hosts.glb", &scene, &options)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let (document, bin) = glb(&bytes);
    let views = document["bufferViews"].as_array().unwrap();
    assert!(views.len() > 1);
    assert_eq!(
        document["extensions"][VENDOR]["bufferView"],
        views.len() - 1
    );
    let offset = views.last().unwrap()["byteOffset"].as_u64().unwrap() as usize;
    assert_ne!(offset, 0);
    assert_eq!(offset % 4, 0);
    assert_eq!(&bin[offset..offset + 2], &[0xfe, 0xff]);
    assert_eq!(
        document["extensionsUsed"],
        json!(["KHR_lights_punctual", VENDOR, MTOON])
    );
    assert_eq!(document["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(
        document["nodes"][0]["extensions"]["KHR_lights_punctual"]["light"],
        0
    );
    for (path, name) in [
        ("/meshes/0", "mesh"),
        ("/meshes/0/primitives/0", "primitive"),
        ("/materials/0", "material"),
        ("/textures/0", "texture"),
        (
            "/materials/0/pbrMetallicRoughness/baseColorTexture",
            "textureInfo",
        ),
        (
            "/materials/1/extensions/VRMC_materials_mtoon/shadeMultiplyTexture",
            "toonTextureInfo",
        ),
        ("/cameras/0", "camera"),
        ("/extensions/KHR_lights_punctual/lights/0", "light"),
        ("/skins/0", "skin"),
        ("/animations/0", "animation"),
    ] {
        assert_eq!(
            document.pointer(path).unwrap()["extensions"][VENDOR],
            json!({"owner": name})
        );
    }
    assert_eq!(
        document["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extras"],
        json!({(VENDOR): true})
    );
}

#[test]
fn omitted_primitives_cannot_claim_another_objects_slot() {
    let mut scene = scene();
    let mut mesh = points_mesh();
    let mut omitted = mesh.primitives[0].clone();
    omitted.indices = Some(Vec::new());
    omitted
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bool(false));
    mesh.primitives[0]
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bool(true));
    mesh.primitives.insert(0, omitted);
    scene.add_mesh(mesh);
    let options = options(|_, ctx| {
        let pending: Vec<_> = ctx.metadata_targets().collect();
        let target = Target::Primitive {
            mesh: 0,
            primitive: 0,
        };
        assert_eq!(pending, [(target, &MetadataValue::Bool(true))]);
        ctx.attach(target, &json!({"present": true}).to_string())
    })
    .with_mode(ExportMode::Lenient);
    let (bytes, report) = Exporter::default()
        .export_to_bytes_with("physics.gltf", &scene, &options)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf.extension_metadata")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf.empty_primitive")
    );
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        document["meshes"][0]["primitives"][0]["extensions"][VENDOR],
        json!({"present": true})
    );
}

#[test]
fn mesh_indices_follow_rigid_and_skinned_output_variants() {
    let mut scene = scene();
    let mut mesh = points_mesh();
    mesh.primitives[0].influences = Some(InfluenceRows::new(vec![0, 1], vec![0], vec![1.0]));
    let mesh = scene.add_mesh(mesh);
    scene.add_mesh(points_mesh());
    scene.add_mesh_instance(NodeId(0), mesh).unwrap();
    let skinned = scene.add_mesh_instance(NodeId(1), mesh).unwrap();
    let skin = scene.add_skin(Skin::new(vec![NodeId(0)], vec![Mat4::IDENTITY]));
    scene[skinned].skin = Some(skin);

    let encode = options(|scene, ctx| {
        let rigid = ctx
            .mesh_index(scene.mesh_instances[0].mesh, false)?
            .unwrap();
        let skinned = ctx.mesh_index(scene.mesh_instances[1].mesh, true)?.unwrap();
        let unplaced = ctx.mesh_index(MeshId(1), false)?.unwrap();
        assert_eq!(ctx.mesh_index(MeshId(1), true)?, None);
        assert!(matches!(
            ctx.mesh_index(MeshId(2), false).unwrap_err().kind(),
            ExportErrorKind::InvalidData(_)
        ));
        ctx.attach(
            Target::Mesh(unplaced),
            &json!({"unplaced": true}).to_string(),
        )?;
        ctx.attach(
            Target::Document,
            &json!({"rigid": rigid, "skinned": skinned, "unplaced": unplaced}).to_string(),
        )
    });
    let (bytes, report) = Exporter::default()
        .export_to_bytes_with("physics.gltf", &scene, &encode)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        document["extensions"][VENDOR],
        json!({"rigid": 0, "skinned": 1, "unplaced": 2})
    );
    assert_eq!(document["nodes"][0]["mesh"], 0);
    assert_eq!(document["nodes"][1]["mesh"], 1);
    assert_eq!(
        document["meshes"][2]["extensions"][VENDOR],
        json!({"unplaced": true})
    );
}

#[test]
fn omitted_texture_info_reports_raw_extensions_across_material_slot_groups() {
    let exporter = Exporter::default();
    let encode = options(|_, ctx| {
        assert!(ctx.metadata_targets().next().is_none());
        Ok(())
    });
    for (group, field, nested) in [
        (None, "normalTexture", false),
        (Some("pbrMetallicRoughness"), "baseColorTexture", false),
        (Some("KHR_materials_clearcoat"), "clearcoatTexture", false),
        (Some(MTOON), "shadeMultiplyTexture", true),
    ] {
        let mut scene = scene();
        let mut material = Material::default();
        let mut raw = MetadataMap::from([(VENDOR.into(), MetadataValue::String("{}".into()))]);
        if nested {
            material.shading_model = ShadingModel::Toon;
            raw = MetadataMap::from([("extensions".into(), MetadataValue::Map(raw))]);
        }
        let slots = MetadataMap::from([(field.into(), MetadataValue::Map(raw))]);
        material.metadata = match group {
            Some(group) => MetadataMap::from([(group.into(), MetadataValue::Map(slots))]),
            None => slots,
        };
        scene.add_material(material);

        let error = exporter
            .export_to_bytes_with("physics.gltf", &scene, &encode)
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature { code: "gltf.appearance_extension", message }
                    if message.contains(field) && message.contains(VENDOR)
            ),
            "{error}"
        );

        let (_, report) = exporter
            .export_to_bytes_with(
                "physics.gltf",
                &scene,
                &encode.clone().with_mode(ExportMode::Lenient),
            )
            .unwrap();
        let losses: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "gltf.appearance_extension")
            .collect();
        assert_eq!(losses.len(), 1, "{field}");
        assert!(losses[0].message.contains(field) && losses[0].message.contains(VENDOR));
    }
}

#[test]
fn material_copies_get_their_own_metadata_targets_for_retained_slots() {
    let mut scene = scene();
    let texture = add_texture(&mut scene);
    let mut material = Material::default();
    let mut normal = TextureBinding::new(TextureRole::Normal, texture);
    normal.uv_set = 1;
    material.bindings = vec![normal, TextureBinding::new(TextureRole::Emissive, texture)];
    material
        .metadata
        .insert(VENDOR.into(), MetadataValue::Bool(true));
    for (field, value) in [("normalTexture", 1), ("emissiveTexture", 0)] {
        material.metadata.insert(
            field.into(),
            MetadataValue::Map(MetadataMap::from([(
                VENDOR.into(),
                MetadataValue::Uint(value),
            )])),
        );
    }
    let material = scene.add_material(material);
    let mut mesh = points_mesh();
    mesh.primitives[0].material = Some(material);
    mesh.primitives[0].texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0; 2]]),
    ));
    scene.add_mesh(mesh);

    let encode = options(|_, ctx| {
        let targets: Vec<_> = ctx.metadata_targets().collect();
        assert_eq!(targets.len(), 5);
        for (target, value) in targets {
            match value {
                MetadataValue::Bool(true) => {
                    ctx.attach(target, &json!({"material": true}).to_string())?
                }
                MetadataValue::Uint(uv) => ctx.attach(target, &json!({"uv": uv}).to_string())?,
                _ => unreachable!(),
            }
        }
        Ok(())
    })
    .with_mode(ExportMode::Lenient);
    let (bytes, report) = Exporter::default()
        .export_to_bytes_with("physics.gltf", &scene, &encode)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.material_uv");
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["meshes"][0]["primitives"][0]["material"], 1);
    let materials = document["materials"].as_array().unwrap();
    assert_eq!(materials.len(), 2);
    for material in materials {
        assert_eq!(material["extensions"][VENDOR], json!({"material": true}));
        assert_eq!(
            material["emissiveTexture"]["extensions"][VENDOR],
            json!({"uv": 0})
        );
    }
    assert_eq!(
        materials[0]["normalTexture"]["extensions"][VENDOR],
        json!({"uv": 1})
    );
    assert!(materials[1].get("normalTexture").is_none());
}

#[test]
fn uses_the_converted_scene_and_normal_strict_loss_policy() {
    let mut scene = scene();
    scene.space = SceneSpace::OPENGL;
    let exporter = Exporter::default();
    let options = options(|scene, ctx| {
        assert_eq!(scene.space, SceneSpace::GLTF);
        ctx.warn_loss("vendor.physics", "omitted authored physics data")?;
        ctx.declare_used()
    });

    let error = exporter
        .export_to_bytes_with("physics.gltf", &scene, &options)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "vendor.physics",
            ..
        }
    ));

    let (bytes, report) = exporter
        .export_to_bytes_with(
            "physics.gltf",
            &scene,
            &options.clone().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "vendor.physics");
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["extensionsUsed"], json!([VENDOR]));
    assert!(document.get("extensions").is_none());
    assert_eq!(scene.space, SceneSpace::OPENGL);

    scene.roots.clear();
    let error = exporter
        .export_to_bytes_with("physics.gltf", &scene, &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Validation(_)));
}

#[test]
fn extension_callbacks_receive_gltf_space_when_conversion_only_fills_missing_conventions() {
    let mut scene = scene();
    let exporter = Exporter::default();
    let strict = options(|scene, ctx| {
        assert_eq!(ctx.mode(), ExportMode::Lenient);
        assert_eq!(scene.space, SceneSpace::GLTF);
        ctx.declare_used()
    });
    let lenient = strict.clone().with_mode(ExportMode::Lenient);

    for space in [
        SceneSpace::UNKNOWN,
        SceneSpace {
            uv_origin: None,
            ..SceneSpace::GLTF
        },
    ] {
        scene.space = space;
        let error = exporter
            .export_to_bytes_with("physics.gltf", &scene, &strict)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.unknown_space",
                ..
            }
        ));

        let (bytes, report) = exporter
            .export_to_bytes_with("physics.gltf", &scene, &lenient)
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1, "{space:?}");
        assert_eq!(report.diagnostics[0].code, "gltf.unknown_space");
        let document: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(document["extensionsUsed"], json!([VENDOR]));
        assert_eq!(scene.space, space);
    }
}

#[test]
fn cancellation_in_a_handler_prevents_primary_and_sidecar_publication() {
    let options = options(|_, ctx| {
        let view = ctx.append_buffer_view(&[1])?;
        ctx.attach(Target::Document, &json!({"bufferView": view}).to_string())?;
        ctx.cancellation().cancel();
        let error = ctx.append_buffer_view(&[2]).unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
        Ok(())
    });
    let mut sink = BTreeMap::new();
    let error = Exporter::default()
        .export_to_sink_with("physics.gltf", &scene(), &mut sink, &options)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert!(sink.is_empty());
}
