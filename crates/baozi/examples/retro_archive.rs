use std::error::Error;

use baozi::import::util::{
    binary::BinaryReader,
    text::{TextEncoding, decode_text_with},
};
use baozi::import::{DecodeBudget, FormatImporter, FormatInfo, ImportContext};
use baozi::postprocess::{PassContext, util::references::PIN_METADATA_KEY};
use baozi::scene::{
    AttributeDomain, Image, ImageData, LogicalMesh, Material, MetadataValue, Node, Primitive,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
};
use baozi::{
    AssetIo, AssetPath, ExportMode, Exporter, ImportError, ImportMode, Importer, MemoryAssetIo,
    Pipeline, Scene, SceneSpace,
};

struct RetroModel;

impl FormatImporter for RetroModel {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "example.retro-model",
            name: "Retro model",
            extensions: &["rta"],
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let source = ctx.read_primary()?;
        let mut reader = BinaryReader::new(&source);
        if reader.read_array::<4>()? != *b"RTA1" {
            return Err(ImportError::invalid_data("expected an RTA1 header"));
        }
        let encoded_name = reader.read_fixed_cstr(8)?;
        let (name, _) = decode_text_with(encoded_name, TextEncoding::Gbk, ctx.mode())?;
        let count = usize::from(reader.read_u8()?);
        if count != 3 {
            return Err(ImportError::invalid_data("expected one triangle"));
        }
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        budget.count_geometry(count, 0)?;
        let positions = reader.read_vec_bounded(
            count,
            ctx.limits().max_vertices,
            &ctx.budget(),
            ctx.cancellation(),
            |reader| Ok(reader.read_vec3_le()?.to_array()),
        )?;
        if !reader.is_empty() {
            return Err(ImportError::invalid_data("unexpected trailing model data"));
        }

        let origin = ctx.source_path().clone();
        let textures = ctx.resolve_reference(&origin, "textures")?;
        let path = ctx
            .list_dir(&textures)?
            .into_iter()
            .find(|path| path.as_str().ends_with(".tga") || path.as_str().ends_with(".dds"))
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
            media_type: Some(if reference.ends_with(".dds") {
                "image/vnd-ms.dds".into()
            } else {
                "image/x-tga".into()
            }),
            uri: Some(reference),
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut material = Material::default();
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut triangle = Primitive::new(TopologyKind::Triangles, positions.into());
        triangle.material = Some(scene.add_material(material));
        triangle.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        ));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![triangle]));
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

fn export_model(io: &dyn AssetIo, source: &AssetPath) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut scene = Importer::default()
        .with_format(RetroModel)
        .with_mode(ImportMode::Strict)
        .read_asset(io, source)?
        .scene;
    let original_socket = baozi::scene::NodeId::new(1);
    let mut context = PassContext::default().with_arena_remap(&scene);
    Pipeline::max_quality()
        .with(baozi::image_codec::PngTranscoder::default().into_pass())
        .run_with(&mut scene, &mut context)?;
    let remap = context.arena_remap().expect("remap capture is enabled");
    let socket = remap.node(original_socket).unwrap_or(Some(original_socket));
    let socket = socket.ok_or("the socket was removed")?;
    scene
        .metadata
        .insert("socket".into(), MetadataValue::Uint(u64::from(socket.0)));
    let (assets, _) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("retro.glb", &scene)?;
    Ok(assets.primary)
}

const PIXEL: [u8; 4] = [31, 127, 239, 255];

fn example_assets(use_dds: bool) -> Result<(MemoryAssetIo, AssetPath), Box<dyn Error>> {
    let primary = AssetPath::new("bundle/model.rta")?;
    let mut model = b"RTA1\xd7\xf9\0\0\0\0\0\0\x03".to_vec();
    model.extend(
        [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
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
    let use_dds = std::env::args().nth(1).as_deref() == Some("dds");
    let (io, primary) = example_assets(use_dds)?;
    let glb = export_model(&io, &primary)?;
    std::fs::write("retro.glb", glb)?;
    println!("Wrote retro.glb");
    Ok(())
}

#[cfg(test)]
#[test]
fn legacy_archive_textures_roundtrip_through_strict_glb() {
    for use_dds in [false, true] {
        let (io, primary) = example_assets(use_dds).unwrap();
        let glb = export_model(&io, &primary).unwrap();
        let report = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("retro.glb", &glb)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        let MetadataValue::Map(extras) = &scene.metadata["extras"] else {
            panic!("missing scene extras");
        };
        assert_eq!(extras["socket"], MetadataValue::Uint(0));
        assert_eq!(scene.nodes[0].name.as_deref(), Some("\u{5ea7}"));
        let ImageData::Encoded {
            bytes, media_type, ..
        } = &scene.images[0].data
        else {
            panic!("expected an embedded PNG image");
        };
        assert_eq!(media_type.as_deref(), Some("image/png"));
        let mut png = png::Decoder::new(std::io::Cursor::new(bytes.as_ref()))
            .read_info()
            .unwrap();
        let mut pixel = vec![0; png.output_buffer_size().unwrap()];
        png.next_frame(&mut pixel).unwrap();
        assert_eq!(pixel, PIXEL);
    }
}
