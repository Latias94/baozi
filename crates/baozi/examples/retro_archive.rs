use std::{
    collections::BTreeMap,
    error::Error,
    sync::{Arc, Mutex},
};

use baozi::export::formats::GltfCompression;
use baozi::image_codec::{DecodeImagesToRaw, TextureTranscoder};
use baozi::import::{
    DecodeBudget, FormatImporter, FormatInfo, ImportContext,
    util::{BinaryRead, binary::BinaryReader},
};
use baozi::io::ObservingAssetIo;
use baozi::postprocess::{PassContext, util::references::PIN_METADATA_KEY};
use baozi::scene::{
    AttributeDomain, Image, ImageData, LogicalMesh, Material, MetadataValue, Node, Primitive,
    SceneCapabilities, SceneFeature, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind,
};
use baozi::{
    AssetPath, ExportMode, ExportReport, Exporter, ImportError, ImportMode, ImportReport, Importer,
    MemoryAssetIo, Pipeline, PostProcessFlags, Scene, SceneSpace,
};

const GLB: &str = "retro.glb";
const USDZ: &str = "retro.usdz";
const TRIANGLE_VERTICES: usize = 3;

#[derive(BinaryRead)]
#[baozi(magic = b"RTA1", endian = "le")]
struct ModelRecord {
    #[baozi(fixed_str = 8, encoding = "gbk")]
    socket_name: String,
    #[baozi(assert = usize::from(vertex_count) >= TRIANGLE_VERTICES)]
    vertex_count: u8,
    #[baozi(count = vertex_count, max = TRIANGLE_VERTICES)]
    positions: Vec<[f32; 3]>,
}

struct RetroModel;

impl FormatImporter for RetroModel {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("example.retro-model", "Retro model", &["rta"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let source = ctx.read_primary()?;
        let mut reader = BinaryReader::new(&source)
            .with_budget(ctx.budget(), ctx.cancellation().clone())
            .with_max_depth(ctx.limits().max_depth);
        let record = ModelRecord::read_from(&mut reader)?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        budget.count_geometry(usize::from(record.vertex_count), 0)?;
        if !reader.is_empty() {
            return Err(ImportError::invalid_data("unexpected trailing model data"));
        }

        let origin = ctx.source_path().clone();
        let textures = ctx.resolve_reference(&origin, "textures")?;
        let (path, media_type) = ctx
            .list_dir(&textures)?
            .into_iter()
            .find_map(|path| texture_media_type(&path).map(|media_type| (path, media_type)))
            .ok_or_else(|| ImportError::invalid_data("model has no TGA or DDS texture"))?;
        let name_part = path.as_str().rsplit('/').next().unwrap_or_default();
        let reference = format!("textures/{name_part}");
        let (_, bytes) = ctx.read_relative(&origin, &reference)?;

        let mut scene = Scene {
            space: SceneSpace::GLTF,
            ..Default::default()
        };
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes,
            media_type: Some(media_type.into()),
            uri: Some(reference),
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::default();
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut triangle = Primitive::new(TopologyKind::Triangles, record.positions.into());
        triangle.material = Some(scene.add_material(material));
        triangle.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        ));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
        scene.add_root_node(Node::new());
        let mut model = Node::new();
        model.name = Some("model".into());
        let model = scene.add_root_node(model);
        scene.add_mesh_instance(model, mesh)?;
        let mut mount = Node::new();
        mount.name = Some("mount".into());
        let mount = scene.add_child_node(model, mount)?;
        let mut socket = Node::new();
        socket.name = Some(record.socket_name);
        socket
            .metadata
            .insert(PIN_METADATA_KEY.into(), MetadataValue::Bool(true));
        scene.add_child_node(mount, socket)?;
        Ok(scene)
    }
}

fn texture_media_type(path: &AssetPath) -> Option<&'static str> {
    match path.extension()? {
        extension if extension.eq_ignore_ascii_case("tga") => Some("image/x-tga"),
        extension if extension.eq_ignore_ascii_case("dds") => Some("image/vnd-ms.dds"),
        _ => None,
    }
}

type Fingerprints = BTreeMap<AssetPath, u64>;

fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn read_archive(
    archive: MemoryAssetIo,
    source: &AssetPath,
) -> Result<(ImportReport, Fingerprints), ImportError> {
    let fingerprints = Arc::new(Mutex::new(Fingerprints::new()));
    let io = ObservingAssetIo::new(archive, {
        let fingerprints = Arc::clone(&fingerprints);
        move |path, bytes| {
            let digest = fingerprint(bytes);
            fingerprints
                .lock()
                .expect("fingerprint collector is not poisoned")
                .insert(path.clone(), digest);
        }
    });
    let report = Importer::default()
        .with_format(RetroModel)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, source)?;
    let snapshot = std::mem::take(
        &mut *fingerprints
            .lock()
            .expect("fingerprint collector is not poisoned"),
    );
    Ok((report, snapshot))
}

fn runtime_capabilities() -> SceneCapabilities {
    SceneCapabilities::new().with_all([SceneFeature::RawImages, SceneFeature::Metadata])
}

fn prepare_scene(scene: &mut Scene) -> Result<String, Box<dyn Error>> {
    let original_socket = scene
        .nodes_iter()
        .find_map(|(id, node)| {
            (node.metadata.get(PIN_METADATA_KEY) == Some(&MetadataValue::Bool(true))).then_some(id)
        })
        .ok_or("archive has no pinned socket")?;
    let path = scene.canonical_node_paths()[original_socket.index()].clone();
    let mut context = PassContext::default().with_arena_remap(scene);
    Pipeline::from_flags(
        PostProcessFlags::GENERATE_NORMALS
            | PostProcessFlags::UNIFY_AND_JOIN_VERTICES
            | PostProcessFlags::OPTIMIZE_GRAPH,
    )
    .with(DecodeImagesToRaw::new())
    .run_with(scene, &mut context)?;
    let socket = context
        .arena_remap()
        .and_then(|remap| remap.node(original_socket))
        .unwrap_or(Some(original_socket))
        .ok_or("graph optimization removed the pinned socket")?;
    if scene.canonical_node_paths().get(socket.index()) != Some(&path) {
        return Err("graph optimization changed the socket path".into());
    }
    let unsupported = scene.check_capabilities(&runtime_capabilities());
    if !unsupported.is_empty() {
        return Err(format!("unsupported runtime scene features: {unsupported:?}").into());
    }
    Ok(path)
}

fn export_glb(raw_scene: &Scene, webp: bool) -> Result<(Vec<u8>, ExportReport), Box<dyn Error>> {
    let mut scene = raw_scene.clone();
    let transcoder = if webp {
        TextureTranscoder::webp()
    } else {
        TextureTranscoder::png()
    };
    Pipeline::new()
        .with(transcoder.into_pass())
        .run(&mut scene)?;
    Ok(Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(GltfCompression::Meshopt)
        .export_to_bytes(GLB, &scene)?)
}

fn export_usdz(mut scene: Scene) -> Result<(Vec<u8>, ExportReport), Box<dyn Error>> {
    for node in &mut scene.nodes {
        node.metadata.remove(PIN_METADATA_KEY);
    }
    Pipeline::new()
        .with(TextureTranscoder::png().into_pass())
        .run(&mut scene)?;
    Ok(Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes(USDZ, &scene)?)
}

const PIXEL: [u8; 4] = [31, 127, 239, 255];
const POSITIONS: [[f32; 3]; TRIANGLE_VERTICES] =
    [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

fn example_assets(use_dds: bool) -> Result<(MemoryAssetIo, AssetPath), Box<dyn Error>> {
    let primary = AssetPath::new("bundle/model.rta")?;
    let mut model = b"RTA1\xd7\xf9\0\0\0\0\0\0\x03".to_vec();
    model.extend(POSITIONS.into_iter().flatten().flat_map(f32::to_le_bytes));
    let (texture, bytes) = if use_dds {
        let mut bytes = vec![0; 128];
        bytes[..4].copy_from_slice(b"DDS ");
        for (offset, value) in [
            (4, 124_u32),
            (8, 0x100f),
            (12, 1),
            (16, 1),
            (20, 4),
            (76, 32),
            (80, 0x41),
            (88, 32),
            (92, 0xff),
            (96, 0xff00),
            (100, 0xff0000),
            (104, 0xff000000),
            (108, 0x1000),
        ] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes.extend(PIXEL);
        ("bundle/textures/paint.dds", bytes)
    } else {
        let mut bytes = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 32];
        bytes.extend(PIXEL[..3].iter().rev().copied());
        ("bundle/textures/paint.tga", bytes)
    };
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), model);
    io.insert(AssetPath::new(texture)?, bytes);
    Ok((io, primary))
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut use_dds = false;
    let mut webp = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "dds" => use_dds = true,
            "--webp" => webp = true,
            _ => return Err("usage: retro_archive [dds] [--webp]".into()),
        }
    }
    let (io, primary) = example_assets(use_dds)?;
    let (report, fingerprints) = read_archive(io, &primary)?;
    let mut scene = report.scene;
    let socket_path = prepare_scene(&mut scene)?;
    let (glb, _) = export_glb(&scene, webp)?;
    let (usdz, _) = export_usdz(scene)?;
    std::fs::write(GLB, glb)?;
    std::fs::write(USDZ, usdz)?;
    for (path, digest) in fingerprints {
        println!("{path} fnv1a64={digest:016x}");
    }
    println!("Socket path: {socket_path}");
    println!("Wrote {GLB} and {USDZ}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi::image_codec::decode_image_rgba8;
    use baozi::scene::{FeatureEntity, ImageId, PixelFormat};
    use baozi::{AssetIo, CancellationToken, ImportErrorKind};
    use rawzip::{CompressionMethod, ZipArchive};
    use serde_json::Value;

    const SOCKET: &str = "/model/mount/座";
    const MESHOPT: &str = "EXT_meshopt_compression";
    const WEBP: &str = "EXT_texture_webp";

    #[test]
    fn archive_discovery_fingerprints_only_opened_members() {
        let (mut io, primary) = example_assets(false).unwrap();
        let paint = io
            .remove(&AssetPath::new("bundle/textures/paint.tga").unwrap())
            .unwrap();
        let selected = AssetPath::new("bundle/textures/surface.tga").unwrap();
        io.insert(selected.clone(), paint);
        io.insert(
            AssetPath::new("bundle/textures/archive/old.tga").unwrap(),
            &b"unused"[..],
        );
        io.insert(
            AssetPath::new("bundle/textures/notes.txt").unwrap(),
            &b"ignored"[..],
        );
        let children = io
            .list_dir(&AssetPath::new("bundle/textures").unwrap())
            .unwrap();
        assert_eq!(
            children.iter().map(AssetPath::as_str).collect::<Vec<_>>(),
            [
                "bundle/textures/archive",
                "bundle/textures/notes.txt",
                selected.as_str()
            ]
        );

        let (report, fingerprints) = read_archive(io, &primary).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(
            report.loaded_assets().collect::<Vec<_>>(),
            [&primary, &selected]
        );
        assert_eq!(
            fingerprints,
            BTreeMap::from([
                (primary, 0x08a9_469e_4acf_8be2),
                (selected, 0xc1a7_e7ae_03f2_9dd6),
            ])
        );
        assert!(matches!(
            &report.scene.images[0].data,
            ImageData::Encoded { uri: Some(uri), .. } if uri == "textures/surface.tga"
        ));
    }

    #[test]
    fn mixed_case_texture_extensions_are_discovered_and_classified() {
        for (source_name, selected_name, mime) in [
            ("paint.tga", "paint.TgA", "image/x-tga"),
            ("paint.dds", "paint.DdS", "image/vnd-ms.dds"),
        ] {
            let (mut io, primary) = example_assets(source_name.ends_with(".dds")).unwrap();
            let original = AssetPath::new(format!("bundle/textures/{source_name}")).unwrap();
            let pixels = io.remove(&original).unwrap();
            let selected = AssetPath::new(format!("bundle/textures/{selected_name}")).unwrap();
            io.insert(selected.clone(), pixels);

            let (report, _) = read_archive(io, &primary).unwrap();
            assert_eq!(
                report.loaded_assets().collect::<Vec<_>>(),
                [&primary, &selected]
            );
            assert!(matches!(
                &report.scene.images[0].data,
                ImageData::Encoded { media_type: Some(media_type), uri: Some(uri), .. }
                    if media_type == mime && uri == &format!("textures/{selected_name}")
            ));
        }
    }

    #[test]
    fn model_count_is_bounded_before_opening_textures() {
        let (mut io, primary) = example_assets(false).unwrap();
        let mut model = io.get(&primary).unwrap().to_vec();
        model[12] = 6;
        io.insert(primary.clone(), model);
        let error = read_archive(io, &primary).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                actual: 6,
                maximum: 3,
                ..
            }
        ));
        let [only] = error.observed_assets() else {
            panic!("expected only the model to be opened");
        };
        assert_eq!(only.path, primary);
    }

    #[test]
    fn runtime_scene_checks_capabilities_and_keeps_the_socket_path() {
        for use_dds in [false, true] {
            let (io, primary) = example_assets(use_dds).unwrap();
            let (report, _) = read_archive(io, &primary).unwrap();
            let mut scene = report.scene;
            assert_eq!(
                scene.canonical_node_paths(),
                ["/#node-0", "/model", "/model/mount", SOCKET]
            );
            let gaps = scene.check_capabilities(&runtime_capabilities());
            let [encoded] = gaps.as_slice() else {
                panic!("expected the encoded legacy image to be the only unsupported feature");
            };
            assert_eq!(encoded.feature, SceneFeature::EncodedImages);
            assert_eq!(encoded.entities, [FeatureEntity::Image(ImageId::new(0))]);

            assert_eq!(prepare_scene(&mut scene).unwrap(), SOCKET);
            assert_eq!(
                scene.canonical_node_paths(),
                ["/model", "/model/mount", SOCKET]
            );
            assert_eq!(
                scene.nodes[2].metadata[PIN_METADATA_KEY],
                MetadataValue::Bool(true)
            );
            assert!(scene.check_capabilities(&runtime_capabilities()).is_empty());
            let ImageData::Pixels {
                width,
                height,
                format,
                bytes,
            } = &scene.images[0].data
            else {
                panic!("expected decoded pixels");
            };
            assert_eq!(
                (*width, *height, *format, bytes.as_ref()),
                (1, 1, PixelFormat::Rgba8, PIXEL.as_slice())
            );
        }
    }

    #[test]
    fn legacy_textures_roundtrip_through_strict_meshopt_glb_and_usdz() {
        for use_dds in [false, true] {
            let (io, primary) = example_assets(use_dds).unwrap();
            let (report, _) = read_archive(io, &primary).unwrap();
            let mut scene = report.scene;
            let path = prepare_scene(&mut scene).unwrap();

            for webp in [false, true] {
                let (bytes, report) = export_glb(&scene, webp).unwrap();
                assert!(report.diagnostics.is_empty(), "{report:?}");
                assert!(report.written_sidecars.is_empty());
                let mime = assert_glb(&bytes, webp);
                let restored = readback(GLB, &bytes);
                assert!(restored.canonical_node_paths().contains(&path));
                assert_triangle_with_pixels(&restored, mime);
            }

            let (bytes, report) = export_usdz(scene).unwrap();
            assert!(report.diagnostics.is_empty(), "{report:?}");
            assert!(report.written_sidecars.is_empty());
            assert_usdz_members(&bytes);
            let restored = readback(USDZ, &bytes);
            assert_triangle_with_pixels(&restored, "image/png");
            let mesh = restored.mesh_instances[0].node;
            let model = restored[mesh].parent.unwrap();
            let mount = restored[model]
                .children
                .iter()
                .copied()
                .find(|&node| node != mesh)
                .unwrap();
            let [socket] = restored[mount].children.as_slice() else {
                panic!("expected the socket under the mount");
            };
            assert!(restored[*socket].children.is_empty());
        }
    }

    fn assert_glb(bytes: &[u8], webp: bool) -> &'static str {
        assert_eq!(&bytes[..4], b"glTF");
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[16..20], b"JSON");
        let document: Value = serde_json::from_slice(&bytes[20..20 + length]).unwrap();
        for field in ["extensionsUsed", "extensionsRequired"] {
            let extensions = document[field].as_array().unwrap();
            assert!(extensions.iter().any(|ext| ext == MESHOPT));
            assert_eq!(extensions.iter().any(|ext| ext == WEBP), webp);
        }
        let normal = document["meshes"][0]["primitives"][0]["attributes"]["NORMAL"]
            .as_u64()
            .unwrap() as usize;
        let view = document["accessors"][normal]["bufferView"]
            .as_u64()
            .unwrap() as usize;
        let compressed = &document["bufferViews"][view]["extensions"][MESHOPT];
        assert_eq!(compressed["filter"], "OCTAHEDRAL");
        assert_eq!(compressed["mode"], "ATTRIBUTES");
        assert_eq!(compressed["count"], TRIANGLE_VERTICES);
        let texture = &document["textures"][0];
        if webp {
            assert_eq!(texture["extensions"][WEBP]["source"], 0);
            assert!(texture.get("source").is_none());
            "image/webp"
        } else {
            assert_eq!(texture["source"], 0);
            "image/png"
        }
    }

    fn assert_usdz_members(bytes: &[u8]) {
        let zip = ZipArchive::from_slice(bytes).unwrap();
        let mut members = zip.entries();
        for signature in [b"PXR-USDC".as_slice(), b"\x89PNG\r\n\x1a\n"] {
            let record = members.next_entry().unwrap().unwrap();
            let entry = zip.get_entry(record.wayfinder()).unwrap();
            let (start, end) = entry.compressed_data_range();
            assert_eq!(record.compression_method(), CompressionMethod::STORE);
            assert_eq!(start % 64, 0);
            assert!(bytes[start as usize..end as usize].starts_with(signature));
        }
        assert!(members.next_entry().unwrap().is_none());
    }

    fn readback(name: &str, bytes: &[u8]) -> Scene {
        let report = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes(name, bytes)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            report.diagnostics.is_empty(),
            "{name}: {:?}",
            report.diagnostics
        );
        report.scene
    }

    fn assert_triangle_with_pixels(scene: &Scene, mime: &str) {
        let triangle = &scene.meshes[0].primitives[0];
        assert_eq!(triangle.topology, TopologyKind::Triangles);
        assert_eq!(triangle.face_count(), 1);
        assert_eq!(triangle.positions.to_f32_vec(), POSITIONS);
        let normals = triangle.normals.as_ref().unwrap();
        assert_eq!(normals.values, [[0.0, 0.0, 1.0]; TRIANGLE_VERTICES]);
        let material = &scene[triangle.material.unwrap()];
        let binding = material.binding(TextureRole::BaseColor).unwrap();
        let image = scene.resolve_texture_binding(binding).unwrap().image;
        assert!(matches!(
            &image.data, ImageData::Encoded { media_type, .. } if media_type.as_deref() == Some(mime)
        ));
        let decoded =
            decode_image_rgba8(image, Default::default(), &CancellationToken::new()).unwrap();
        assert_eq!(
            (decoded.width, decoded.height, decoded.bytes.as_ref()),
            (1, 1, PIXEL.as_slice())
        );
    }
}
