use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::scene::{Image, ImageData, TextureRole};
use baozi::{ImportMode, Importer, Scene};
use serde_json::{Value, json};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("baozi starts")
}

fn write_textured_obj(dir: &Path) {
    fs::write(
        dir.join("panel.obj"),
        "mtllib panel.mtl\n\
         v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
         vn 0 0 1\n\
         vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
         usemtl targa\nf 1/1/1 2/2/1 3/3/1\n\
         usemtl directdraw\nf 1/1/1 3/3/1 4/4/1\n",
    )
    .unwrap();
    fs::write(
        dir.join("panel.mtl"),
        "newmtl targa\nKd 1 1 1\nmap_Kd red.tga\n\
         newmtl directdraw\nKd 1 1 1\nmap_Kd green.dds\n",
    )
    .unwrap();

    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 4, 0, 24, 32];
    tga.extend_from_slice(&[0, 0, 255].repeat(16));
    fs::write(dir.join("red.tga"), tga).unwrap();

    let mut dds = vec![0; 128];
    dds[..4].copy_from_slice(b"DDS ");
    for (offset, value) in [
        (4, 124_u32),
        (8, 0x81007),
        (12, 4),
        (16, 8),
        (20, 16),
        (76, 32),
        (80, 4),
        (108, 0x1000),
    ] {
        dds[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    dds[84..88].copy_from_slice(b"DXT1");
    dds.extend_from_slice(&[0xe0, 0x07, 0, 0, 0, 0, 0, 0].repeat(2));
    fs::write(dir.join("green.dds"), dds).unwrap();
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn strict_glb(path: &Path) -> (Value, Scene) {
    let bytes = fs::read(path).unwrap();
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("output.glb", &bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene.validate().unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(&bytes[16..20], b"JSON");
    let json = serde_json::from_slice(&bytes[20..20 + word(&bytes, 12) as usize]).unwrap();
    (json, report.scene)
}

fn image_bytes<'image>(image: &'image Image, mime: &str) -> &'image [u8] {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &image.data
    else {
        panic!("expected an embedded {mime} image");
    };
    assert_eq!(media_type.as_deref(), Some(mime));
    bytes
}

#[test]
fn convert_meshopt_roundtrips_legacy_textures_in_strict_glb() {
    let dir = tempfile::tempdir().unwrap();
    write_textured_obj(dir.path());
    for (name, format, extension, mime, mipmaps) in [
        ("webp.glb", "webp", "EXT_texture_webp", "image/webp", false),
        (
            "base.glb",
            "ktx2",
            "KHR_texture_basisu",
            "image/ktx2",
            false,
        ),
        ("mips.glb", "ktx2", "KHR_texture_basisu", "image/ktx2", true),
    ] {
        let mut args = vec![
            "convert",
            "panel.obj",
            name,
            "--strict",
            "--compress",
            "meshopt",
            "--texture-format",
            format,
        ];
        if mipmaps {
            args.push("--mipmaps");
        }
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{name}: {output:?}");

        let (document, scene) = strict_glb(&dir.path().join(name));
        for field in ["extensionsUsed", "extensionsRequired"] {
            let extensions = document[field].as_array().unwrap();
            for expected in ["EXT_meshopt_compression", extension] {
                assert!(
                    extensions.contains(&json!(expected)),
                    "{name}: missing {expected} in {field}: {extensions:?}"
                );
            }
        }
        let views = document["bufferViews"].as_array().unwrap();
        assert!(
            views
                .iter()
                .any(|view| view["extensions"]["EXT_meshopt_compression"].is_object())
        );
        let triangle_count: usize = scene
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .map(|primitive| primitive.face_count())
            .sum();
        assert_eq!(triangle_count, 2);
        assert_eq!(scene.images.len(), 2);
        assert_eq!(scene.textures.len(), 2);
        for (material_name, width) in [("targa", 4_u32), ("directdraw", 8)] {
            let material = document["materials"]
                .as_array()
                .unwrap()
                .iter()
                .find(|material| material["name"] == material_name)
                .unwrap();
            let texture_index = material["pbrMetallicRoughness"]["baseColorTexture"]["index"]
                .as_u64()
                .unwrap() as usize;
            let texture = &document["textures"][texture_index];
            assert!(texture.get("source").is_none(), "{name}: {texture}");
            let source = texture["extensions"][extension]["source"].as_u64().unwrap() as usize;
            assert_eq!(document["images"][source]["mimeType"], mime);
            assert!(document["images"][source]["bufferView"].is_u64());

            let material = scene
                .materials
                .iter()
                .find(|material| material.name.as_deref() == Some(material_name))
                .unwrap();
            let binding = material.binding(TextureRole::BaseColor).unwrap();
            let image = &scene.images[scene.textures[binding.texture.index()].image.index()];
            let bytes = image_bytes(image, mime);
            if format == "webp" {
                assert!(bytes.starts_with(b"RIFF"));
                assert_eq!(&bytes[8..16], b"WEBPVP8L");
            } else {
                assert!(bytes.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n"));
                assert_eq!(word(bytes, 20), width);
                assert_eq!(word(bytes, 24), 4);
                assert_eq!(word(bytes, 40), if mipmaps { width.ilog2() + 1 } else { 1 });
            }
        }
    }
}

#[test]
fn strict_convert_preserves_native_images_or_encodes_the_requested_format() {
    let dir = tempfile::tempdir().unwrap();
    let source = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 24},
        ],
        "buffers": [{"byteLength": 60, "uri": concat!(
            "data:application/octet-stream;base64,",
            "AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAIA/",
        )}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "images": [{"uri": concat!(
            "data:image/jpeg;base64,",
            "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8U",
            "HRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA",
            "/8QAFAABAAAAAAAAAAAAAAAAAAAABv/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AGP/Z",
        )}],
        "textures": [{"source": 0}],
    });
    let source_path = dir.path().join("native.gltf");
    fs::write(&source_path, source.to_string()).unwrap();
    let original = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_file(source_path)
        .unwrap();
    let jpeg = image_bytes(&original.scene.images[0], "image/jpeg");

    for (name, flags, modern) in [
        ("default.glb", &[][..], None),
        ("preserve.glb", &["--texture-format", "preserve"], None),
        ("png.glb", &["--texture-format", "png"], None),
        (
            "webp.glb",
            &["--texture-format", "webp"],
            Some(("EXT_texture_webp", "image/webp", &b"RIFF"[..])),
        ),
        (
            "ktx2.glb",
            &["--texture-format", "ktx2", "--mipmaps"],
            Some((
                "KHR_texture_basisu",
                "image/ktx2",
                &b"\xabKTX 20\xbb\r\n\x1a\n"[..],
            )),
        ),
    ] {
        let mut args = vec![
            "convert",
            "native.gltf",
            name,
            "--strict",
            "--loss-policy",
            "strict",
        ];
        args.extend(flags);
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{name}: {output:?}");
        let (document, scene) = strict_glb(&dir.path().join(name));
        if let Some((extension, mime, magic)) = modern {
            assert_eq!(document["extensionsRequired"], json!([extension]));
            assert_eq!(
                document["textures"][0]["extensions"][extension]["source"],
                0
            );
            assert!(image_bytes(&scene.images[0], mime).starts_with(magic));
            continue;
        }
        assert_eq!(document["textures"][0]["source"], 0);
        if name == "png.glb" {
            assert!(image_bytes(&scene.images[0], "image/png").starts_with(b"\x89PNG\r\n\x1a\n"));
        } else {
            assert_eq!(image_bytes(&scene.images[0], "image/jpeg"), jpeg);
        }
    }
}

#[test]
fn convert_rejects_incompatible_texture_flags_before_loading_input() {
    let dir = tempfile::tempdir().unwrap();
    let ktx2_only = "--mipmaps requires --texture-format ktx2";
    for (name, flags, message) in [
        ("out.glb", &["--mipmaps"][..], ktx2_only),
        (
            "out.gltf",
            &["--texture-format", "webp", "--mipmaps"],
            ktx2_only,
        ),
        (
            "out.obj",
            &["--texture-format", "webp"],
            "require .gltf or .glb output",
        ),
        (
            "out.obj",
            &["--texture-format", "ktx2", "--mipmaps"],
            "require .gltf or .glb output",
        ),
    ] {
        let mut args = vec!["convert", "missing.obj", name];
        args.extend(flags);
        let output = run(dir.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(message), "{stderr}");
        assert!(!dir.path().join(name).exists());
    }
}
