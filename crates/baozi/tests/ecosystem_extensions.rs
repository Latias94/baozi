#![cfg(all(feature = "format-gltf", feature = "export"))]

use std::sync::Arc;

use baozi::export::formats::gltf::{
    GltfExportExtension, GltfExportExtensionContext, GltfExportExtensions, GltfExtensionTarget,
};
use baozi::formats::gltf::{
    GltfExtensionContext, GltfExtensionHost, GltfExtensionSite, GltfImportExtension, GltfOptions,
};
use baozi::scene::{CameraId, MaterialId, MeshId, MetadataMap, MetadataValue, NodeId, TextureId};
use baozi::{
    ExportError, ExportErrorKind, ExportMode, Exporter, ImportError, ImportMode, Importer, Scene,
};
use serde_json::{Value, json, value::RawValue};

const PHYSICS: &str = "VENDOR_physics";

struct Physics;

impl GltfImportExtension for Physics {
    fn name(&self) -> &'static str {
        PHYSICS
    }

    fn hosts(&self) -> &'static [GltfExtensionHost] {
        &[
            GltfExtensionHost::Document,
            GltfExtensionHost::Node,
            GltfExtensionHost::Mesh,
            GltfExtensionHost::Primitive,
            GltfExtensionHost::Material,
            GltfExtensionHost::Texture,
            GltfExtensionHost::TextureInfo,
            GltfExtensionHost::Camera,
        ]
    }

    fn read(
        &self,
        site: GltfExtensionSite,
        payload: &RawValue,
        ctx: &mut GltfExtensionContext<'_, '_>,
    ) -> Result<Option<MetadataValue>, ImportError> {
        use baozi::import::util::binary::BinaryReader;

        let payload: Value = serde_json::from_str(payload.get())
            .map_err(|error| ImportError::invalid_data(error.to_string()))?;
        let node = index(&payload, "node")?;
        let node = ctx.node_id(node).ok_or_else(|| {
            ImportError::invalid_data("physics node is outside the selected scene")
        })?;
        let mut value =
            MetadataMap::from_iter([("node".to_owned(), MetadataValue::Uint(u64::from(node.0)))]);
        if matches!(site, GltfExtensionSite::Document) {
            let bytes = ctx.buffer_view(index(&payload, "bufferView")?)?;
            if bytes.len() != 4 {
                return Err(ImportError::invalid_data(
                    "physics mass must occupy four bytes",
                ));
            }
            let mass = BinaryReader::new(bytes).read_u32_le()?;
            value.insert("mass".into(), MetadataValue::Uint(u64::from(mass)));
        }
        Ok(Some(MetadataValue::Map(value)))
    }
}

fn index(payload: &Value, field: &str) -> Result<usize, ImportError> {
    payload[field]
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())
        .ok_or_else(|| ImportError::invalid_data(format!("physics payload needs a {field} index")))
}

impl GltfExportExtension for Physics {
    fn name(&self) -> &str {
        PHYSICS
    }

    fn export(
        &self,
        _scene: &Scene,
        ctx: &mut GltfExportExtensionContext<'_, '_>,
    ) -> Result<(), ExportError> {
        let targets: Vec<_> = ctx.metadata_targets().collect();
        for (target, metadata) in targets {
            if target == GltfExtensionTarget::Document && matches!(metadata, MetadataValue::Bool(_))
            {
                ctx.declare_from_metadata()?;
                continue;
            }
            let MetadataValue::Map(fields) = metadata else {
                return Err(ExportError::invalid_data(
                    "expected decoded physics metadata",
                ));
            };
            let node = physics_field(fields, "node")?;
            let mut payload = json!({"node": ctx.node_index(NodeId(node))?});
            if target == GltfExtensionTarget::Document {
                let mass = physics_field(fields, "mass")?;
                payload["bufferView"] = json!(ctx.append_buffer_view(&mass.to_le_bytes())?);
            }
            ctx.attach_from_metadata(target, PHYSICS, payload)?;
            ctx.require()?;
        }
        Ok(())
    }
}

fn physics_field(fields: &MetadataMap, key: &str) -> Result<u32, ExportError> {
    let number = match fields.get(key) {
        Some(MetadataValue::Uint(value)) => u32::try_from(*value).ok(),
        _ => None,
    };
    number.ok_or_else(|| ExportError::invalid_data(format!("physics metadata needs a {key} value")))
}

#[test]
fn external_gltf_extension_roundtrips_binary_and_projected_references_in_strict_mode() {
    let source = br#"{
        "asset":{"version":"2.0"},
        "extensionsUsed":["VENDOR_physics"], "extensionsRequired":["VENDOR_physics"],
        "extensions":{"VENDOR_physics":{"node":2,"bufferView":0}},
        "buffers":[{"byteLength":4,"uri":"data:application/octet-stream;base64,KgAAAA=="}],
        "bufferViews":[{"buffer":0,"byteLength":4}],
        "nodes":[{"name":"unused"},{"children":[2],"mesh":0,"camera":0,"extensions":{"VENDOR_physics":{"node":2}}},{"name":"socket"}],
        "meshes":[{"extensions":{"VENDOR_physics":{"node":2}},"primitives":[{
            "mode":0,"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0,
            "extensions":{"VENDOR_physics":{"node":2}}
        }]}],
        "accessors":[{"componentType":5126,"type":"VEC3","count":1,"min":[0,0,0],"max":[0,0,0]},
                     {"componentType":5126,"type":"VEC2","count":1}],
        "materials":[{"extensions":{"VENDOR_physics":{"node":2}},"pbrMetallicRoughness":{
            "baseColorTexture":{"index":0,"extensions":{"VENDOR_physics":{"node":2}}}
        }}],
        "textures":[{"source":0,"extensions":{"VENDOR_physics":{"node":2}}}],
        "images":[{"uri":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC"}],
        "cameras":[{"type":"perspective","perspective":{"yfov":1,"znear":0.1},"extensions":{"VENDOR_physics":{"node":2}}}],
        "scenes":[{"nodes":[1]}], "scene":0
    }"#;
    let physics = Arc::new(Physics);
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_extension(physics.clone()));
    let imported = importer.read_bytes("physics.gltf", source).unwrap();
    let source_scene = &imported.scene;
    assert!(imported.diagnostics.is_empty());
    assert_eq!(source_scene.nodes.len(), 2);
    assert_eq!(source_scene[NodeId(1)].name.as_deref(), Some("socket"));
    let MetadataValue::Map(fields) = &source_scene.metadata[PHYSICS] else {
        panic!("expected decoded physics")
    };
    assert_eq!(fields["mass"], MetadataValue::Uint(42));
    assert_eq!(fields["node"], MetadataValue::Uint(1));

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let error = exporter
        .export_to_bytes("physics.glb", source_scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.extension_metadata",
            ..
        }
    ));
    let exporter = exporter.with_option(GltfExportExtensions::new().with_extension(physics));
    let (bytes, output) = exporter
        .export_to_bytes("physics.glb", source_scene)
        .unwrap();
    assert!(output.diagnostics.is_empty());
    let readback = importer.read_bytes("physics.glb", &bytes).unwrap();
    assert!(readback.diagnostics.is_empty());
    assert_eq!(
        readback.scene.metadata[PHYSICS],
        source_scene.metadata[PHYSICS]
    );
    assert_eq!(
        readback.scene[NodeId(0)].metadata[PHYSICS],
        source_scene[NodeId(0)].metadata[PHYSICS]
    );
    assert_eq!(readback.scene[NodeId(1)].name.as_deref(), Some("socket"));
    let readback = &readback.scene;
    for metadata in [
        &readback[MeshId(0)].metadata,
        &readback[MeshId(0)].primitives[0].metadata,
        &readback[MaterialId(0)].metadata,
        &readback[TextureId(0)].metadata,
        &readback[CameraId(0)].metadata,
    ] {
        assert_eq!(metadata[PHYSICS], source_scene[NodeId(0)].metadata[PHYSICS]);
    }
    let MetadataValue::Map(pbr) = &readback[MaterialId(0)].metadata["pbrMetallicRoughness"] else {
        panic!("expected PBR metadata");
    };
    let MetadataValue::Map(info) = &pbr["baseColorTexture"] else {
        panic!("expected texture info metadata")
    };
    assert_eq!(info[PHYSICS], source_scene[NodeId(0)].metadata[PHYSICS]);
}

#[test]
fn declaration_only_extension_survives_strict_roundtrip() {
    let physics = Arc::new(Physics);
    let importer = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_extension(physics.clone()));
    let baseline = Exporter::default().with_mode(ExportMode::Strict);
    let exporter = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(GltfExportExtensions::new().with_extension(physics));
    for required in [false, true] {
        let mut json = json!({"asset":{"version":"2.0"}, "extensionsUsed":[PHYSICS]});
        if required {
            json["extensionsRequired"] = json!([PHYSICS]);
        }
        let original = importer
            .read_bytes("declaration.gltf", &serde_json::to_vec(&json).unwrap())
            .unwrap();
        assert_eq!(
            original.scene.metadata[PHYSICS],
            MetadataValue::Bool(required)
        );
        assert!(
            baseline
                .export_to_bytes("declaration.glb", &original.scene)
                .is_err()
        );
        let (glb, result) = exporter
            .export_to_bytes("declaration.glb", &original.scene)
            .unwrap();
        assert!(result.diagnostics.is_empty());
        let imported = importer.read_bytes("declaration.glb", &glb).unwrap();
        assert_eq!(
            imported.scene.metadata[PHYSICS],
            MetadataValue::Bool(required)
        );
    }
}

#[cfg(all(feature = "archive", feature = "format-obj", feature = "postprocess"))]
mod archive {
    use std::io::{Cursor, Write};

    use baozi::import::{
        AssetPath, FormatImporter, FormatInfo, ImportContext, ZipAssetIo,
        util::{
            binary::BinaryReader,
            text::{TextEncoding, decode_text_with},
        },
    };
    use baozi::postprocess::{
        ImageTranscodeRequest, ImageTranscoder, PassContext, PostProcessError, TranscodeImages,
        TranscodedImage, util::references::PIN_METADATA_KEY,
    };
    use baozi::scene::{
        AttributeDomain, Image, ImageData, LogicalMesh, Material, Node, Primitive, SceneSpace,
        TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    };
    use baozi::{ImportLimits, Pipeline};
    use rawzip::{CompressionMethod, ZipArchiveWriter};

    use super::*;

    const RGB: [u8; 3] = [31, 127, 239];

    struct PackedScene;

    impl FormatImporter for PackedScene {
        fn info(&self) -> FormatInfo {
            FormatInfo {
                id: "test.packed-scene",
                name: "Packed scene",
                extensions: &["pvx"],
            }
        }

        fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            let bytes = ctx.read_primary()?;
            let mut reader = BinaryReader::new(&bytes);
            if reader.read_array::<4>()? != *b"PVX1" {
                return Err(ImportError::invalid_data("expected packed-scene signature"));
            }
            let name =
                decode_text_with(reader.read_fixed_cstr(8)?, TextEncoding::Gbk, ctx.mode())?.0;
            let count = usize::from(reader.read_u8()?);
            let positions = reader.read_vec_bounded(
                count,
                ctx.limits().max_vertices.min(3),
                &ctx.budget(),
                ctx.cancellation(),
                |reader| Ok(reader.read_vec3_le()?.to_array()),
            )?;
            if count != 3 || !reader.is_empty() {
                return Err(ImportError::invalid_data("expected one packed triangle"));
            }
            let origin = ctx.source_path().clone();
            let directory = ctx.resolve_reference(&origin, "textures")?;
            let image = ctx
                .list_dir(&directory)?
                .into_iter()
                .find(|path| path.as_str().ends_with(".tga"))
                .ok_or_else(|| ImportError::invalid_data("packed scene has no TGA image"))?;
            let name_part = image.as_str().rsplit('/').next().unwrap_or_default();
            let reference = format!("textures/{name_part}");
            let (_, bytes) = ctx.read_relative(&origin, &reference)?;
            let mut scene = Scene {
                space: SceneSpace::GLTF,
                ..Default::default()
            };
            let image = scene.add_image(Image::new(ImageData::Encoded {
                bytes,
                media_type: Some("image/x-tga".into()),
                uri: Some(reference),
            }));
            let texture = scene.add_texture(Texture::new(image));
            let mut material = Material::default();
            material
                .bindings
                .push(TextureBinding::new(TextureRole::BaseColor, texture));
            let material = scene.add_material(material);
            let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
            primitive.material = Some(material);
            primitive.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Vertex,
                TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
            ));
            let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
            scene.add_root_node(Node::new());
            let mut socket = Node::new();
            socket.name = Some(name.into_owned());
            socket
                .metadata
                .insert(PIN_METADATA_KEY.into(), MetadataValue::Bool(true));
            let socket = scene.add_root_node(socket);
            let model = scene.add_child_node(socket, Node::new())?;
            scene.add_mesh_instance(model, mesh)?;
            scene
                .metadata
                .insert("socket".into(), MetadataValue::Uint(u64::from(socket.0)));
            Ok(scene)
        }
    }

    struct TgaToPng;

    impl ImageTranscoder for TgaToPng {
        fn transcode(
            &self,
            request: ImageTranscodeRequest<'_>,
        ) -> Result<Option<TranscodedImage>, PostProcessError> {
            let ImageData::Encoded {
                bytes,
                media_type: Some(media_type),
                ..
            } = request.source
            else {
                return Ok(None);
            };
            if media_type != "image/x-tga" {
                return Ok(None);
            }
            request.check_cancelled()?;
            let [header @ .., blue, green, red] = bytes.as_ref() else {
                return Err(PostProcessError::invalid("truncated test TGA"));
            };
            if header != [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 32]
                || request.max_output_bytes < 1024
            {
                return Err(PostProcessError::invalid(
                    "expected one uncompressed TGA pixel and room for a PNG",
                ));
            }
            let mut output = Vec::new();
            let mut encoder = png::Encoder::new(&mut output, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder
                .write_header()
                .and_then(|mut writer| writer.write_image_data(&[*red, *green, *blue]))
                .map_err(|error| PostProcessError::invalid(error.to_string()))?;
            Ok(Some(TranscodedImage::new(output.into(), "image/png")))
        }
    }

    fn archive() -> ZipAssetIo {
        let mut packed = b"PVX1\xd7\xf9\0\0\0\0\0\0\x03".to_vec();
        packed.extend(
            [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 32];
        tga.extend(RGB.into_iter().rev());
        let mut zip = ZipArchiveWriter::new(Vec::new());
        for (path, bytes) in [
            ("pack/model.pvx", packed.as_slice()),
            ("pack/textures/paint.tga", tga.as_slice()),
        ] {
            let (mut entry, config) = zip
                .new_file(path)
                .compression_method(CompressionMethod::STORE)
                .start()
                .unwrap();
            let mut written = config.wrap(&mut entry);
            written.write_all(bytes).unwrap();
            let (_, descriptor) = written.finish().unwrap();
            entry.finish(descriptor).unwrap();
        }
        ZipAssetIo::from_bytes(zip.finish().unwrap().into(), &ImportLimits::default()).unwrap()
    }

    #[test]
    fn proprietary_archive_conditions_and_exports_its_socket_and_transcoded_texture() {
        let importer = Importer::default()
            .with_format(PackedScene)
            .with_mode(ImportMode::Strict);
        let source = AssetPath::new("pack/model.pvx").unwrap();
        let mut scene = importer.read_asset(&archive(), &source).unwrap().scene;
        let original_socket = NodeId(1);
        let exporter = Exporter::default().with_mode(ExportMode::Strict);
        let error = exporter.export_to_bytes("packed.glb", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.image",
                ..
            }
        ));

        let mut context = PassContext::default().with_arena_remap(&scene);
        Pipeline::max_quality()
            .with(TranscodeImages::new(Arc::new(TgaToPng)))
            .run_with(&mut scene, &mut context)
            .unwrap();
        let remap = context.arena_remap().unwrap();
        assert_eq!(remap.node(NodeId(0)), Some(None));
        let socket = remap.node(original_socket).flatten().unwrap();
        assert_eq!(socket, NodeId(0));
        assert_eq!(scene[socket].name.as_deref(), Some("\u{5ea7}"));
        let MetadataValue::Uint(reference) = scene.metadata.get_mut("socket").unwrap() else {
            panic!("expected socket ID")
        };
        *reference = u64::from(socket.0);

        let (glb, report) = exporter.export_to_bytes("packed.glb", &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = importer.read_bytes("packed.glb", &glb).unwrap().scene;
        let MetadataValue::Map(extras) = &scene.metadata["extras"] else {
            panic!("expected socket reference")
        };
        assert_eq!(extras["socket"], MetadataValue::Uint(u64::from(socket.0)));
        assert_eq!(scene[socket].name.as_deref(), Some("\u{5ea7}"));
        let draw = &scene.meshes[0].primitives[0];
        let texture = scene[draw.material.unwrap()].bindings[0].texture;
        let ImageData::Encoded {
            bytes, media_type, ..
        } = &scene[scene[texture].image].data
        else {
            panic!("expected embedded PNG")
        };
        assert_eq!(media_type.as_deref(), Some("image/png"));
        let mut png = png::Decoder::new(Cursor::new(bytes.as_ref()))
            .read_info()
            .unwrap();
        let mut pixel = vec![0; png.output_buffer_size().unwrap()];
        png.next_frame(&mut pixel).unwrap();
        assert_eq!(pixel, RGB);
    }
}
