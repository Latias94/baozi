use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::image_codec::{DecodeLimits, decode_image_rgba8};
use baozi::scene::{Image, ImageData, TextureRole};
use baozi::{CancellationToken, ImportMode, Importer, Scene};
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

fn write_tga_triangle(dir: &Path, width: u16, height: u16) {
    fs::write(
        dir.join("tile.obj"),
        "mtllib tile.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\n\
         usemtl tile\nf 1/1 2/2 3/3\n",
    )
    .unwrap();
    fs::write(
        dir.join("tile.mtl"),
        b"newmtl tile\nKd 1 1 1\nPr 0.5\nmap_Kd tile.tga\n",
    )
    .unwrap();

    write_rle_tga(&dir.join("tile.tga"), width, height);
}

fn write_rle_tga(path: &Path, width: u16, height: u16) {
    let mut tga = vec![0; 18];
    tga[2] = 10;
    tga[12..14].copy_from_slice(&width.to_le_bytes());
    tga[14..16].copy_from_slice(&height.to_le_bytes());
    tga[16] = 24;
    tga[17] = 32;
    for _ in 0..height {
        let mut remaining = width;
        while remaining > 0 {
            let run = remaining.min(128);
            tga.extend_from_slice(&[0x80 | (run - 1) as u8, 0, 0, 255]);
            remaining -= run;
        }
    }
    fs::write(path, tga).unwrap();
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

fn image_width(image: &Image) -> u32 {
    decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new())
        .unwrap()
        .width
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
                assert_eq!(word(bytes, 44), 2);
            }
        }
    }
}

#[test]
fn web_preset_defaults_to_meshopt_and_resized_web_textures_in_strict_glb() {
    let dir = tempfile::tempdir().unwrap();
    write_tga_triangle(dir.path(), 2052, 8);
    write_rle_tga(&dir.path().join("normal.tga"), 4, 4);
    fs::write(
        dir.path().join("tile.mtl"),
        b"newmtl tile\nKd 1 1 1\nPr 0.5\nmap_Kd tile.tga\nnorm normal.tga\n",
    )
    .unwrap();
    let output = run(
        dir.path(),
        &[
            "convert",
            "tile.obj",
            "web.glb",
            "--preset",
            "web",
            "--strict",
            "--progress",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let progress = String::from_utf8_lossy(&output.stderr);
    for pass in [
        "convert_space",
        "remove_redundant_materials",
        "optimize_graph",
        "optimize_meshes",
        "optimize_vertex_cache",
        "optimize_overdraw",
        "optimize_vertex_fetch",
    ] {
        assert!(
            progress.contains(&format!("progress: postprocess {pass} ")),
            "{progress}"
        );
    }

    let (document, scene) = strict_glb(&dir.path().join("web.glb"));
    let required = document["extensionsRequired"].as_array().unwrap();
    assert!(required.contains(&json!("EXT_meshopt_compression")));
    assert!(required.contains(&json!("EXT_texture_webp")));
    assert_eq!(scene.images.len(), 2);
    let image_for = |role| {
        let binding = scene.materials[0].binding(role).unwrap();
        &scene.images[scene.textures[binding.texture.index()].image.index()]
    };
    let image = image_for(TextureRole::BaseColor);
    assert!(image_bytes(image, "image/jpeg").starts_with(b"\xff\xd8"));
    assert_eq!(image_width(image), 2048);
    assert_eq!(
        &image_bytes(image_for(TextureRole::Normal), "image/webp")[8..16],
        b"WEBPVP8L"
    );
    let validation = run(dir.path(), &["validate", "web.glb", "--strict"]);
    assert!(validation.status.success(), "{validation:?}");
}

#[test]
fn web_preset_resizes_without_gltf_encodings_on_other_outputs() {
    let dir = tempfile::tempdir().unwrap();
    write_tga_triangle(dir.path(), 2052, 8);
    for name in ["web.obj", "web.usdz", "web.3mf"] {
        let output = run(
            dir.path(),
            &["convert", "tile.obj", name, "--preset", "web", "--strict"],
        );
        assert!(output.status.success(), "{name}: {output:?}");
        let report = Importer::default()
            .with_mode(ImportMode::Strict)
            .read_file(dir.path().join(name))
            .unwrap();
        assert_eq!(report.scene.images.len(), 1, "{name}");
        let image = &report.scene.images[0];
        assert!(image_bytes(image, "image/png").starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(image_width(image), 2048, "{name}");
    }
}

#[test]
fn web_preset_ktx2_defaults_allow_explicit_overrides() {
    let dir = tempfile::tempdir().unwrap();
    write_textured_obj(dir.path());
    for (name, overrides) in [
        ("default.glb", &[][..]),
        (
            "overrides.glb",
            &[
                "--compress",
                "none",
                "--ktx2-supercompression",
                "none",
                "--mipmaps=false",
                "--optimize=false",
                "--max-texture-size",
                "4",
            ],
        ),
    ] {
        let mut args = vec![
            "convert",
            "panel.obj",
            name,
            "--preset",
            "web",
            "--texture-format",
            "ktx2",
            "--strict",
            "--progress",
        ];
        args.extend(overrides);
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{name}: {output:?}");

        let uses_defaults = overrides.is_empty();
        let progress = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            progress.contains("progress: postprocess optimize_vertex_fetch "),
            uses_defaults,
            "{progress}"
        );
        let (document, scene) = strict_glb(&dir.path().join(name));
        let required = document["extensionsRequired"].as_array().unwrap();
        assert!(required.contains(&json!("KHR_texture_basisu")));
        assert_eq!(
            required.contains(&json!("EXT_meshopt_compression")),
            uses_defaults
        );
        assert_eq!(scene.images.len(), 2);
        let mut widths = Vec::new();
        for image in &scene.images {
            let bytes = image_bytes(image, "image/ktx2");
            let width = word(bytes, 20);
            assert_eq!(
                word(bytes, 40),
                if uses_defaults { width.ilog2() + 1 } else { 1 }
            );
            assert_eq!(word(bytes, 44), if uses_defaults { 2 } else { 0 });
            widths.push(width);
        }
        widths.sort_unstable();
        assert_eq!(widths, if uses_defaults { [4, 8] } else { [4, 4] });
    }
}

#[test]
fn max_preset_can_disable_optimization_without_dropping_quality_passes() {
    let dir = tempfile::tempdir().unwrap();
    write_tga_triangle(dir.path(), 4, 4);
    let output = run(
        dir.path(),
        &[
            "convert",
            "tile.obj",
            "max.glb",
            "--preset",
            "max",
            "--optimize=false",
            "--texture-format",
            "png",
            "--progress",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(progress.contains("progress: postprocess bake_texture_transforms "));
    assert!(!progress.contains("progress: postprocess remove_redundant_materials "));
}

#[test]
fn convert_overrides_web_encoding_and_applies_jpeg_quality() {
    let dir = tempfile::tempdir().unwrap();
    write_textured_obj(dir.path());
    let [low, high] = [
        ("low.glb", "1", &[][..]),
        ("high.glb", "100", &["--texture-format", "jpeg"]),
    ]
    .map(|(name, quality, overrides)| {
        let mut args = vec![
            "convert",
            "panel.obj",
            name,
            "--preset",
            "web",
            "--jpeg-quality",
            quality,
            "--strict",
        ];
        args.extend(overrides);
        let output = run(dir.path(), &args);
        assert!(output.status.success(), "{name}: {output:?}");
        let (_, scene) = strict_glb(&dir.path().join(name));
        let bytes = image_bytes(&scene.images[0], "image/jpeg");
        assert!(bytes.starts_with(b"\xff\xd8"));
        bytes.to_vec()
    });
    assert_ne!(low, high);
}

#[test]
fn convert_applies_the_import_byte_limit_to_texture_decoding() {
    let dir = tempfile::tempdir().unwrap();
    write_tga_triangle(dir.path(), 128, 128);
    let output = run(
        dir.path(),
        &[
            "convert",
            "tile.obj",
            "limited.glb",
            "--texture-format",
            "png",
            "--max-total-bytes",
            "32768",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("postprocess tile.obj:"), "{stderr}");
    assert!(
        stderr.contains("pixel memory limit of 32768 bytes"),
        "{stderr}"
    );
    assert!(!dir.path().join("limited.glb").exists());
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
        (
            "out.obj",
            &["--texture-format", "web"],
            "require .gltf or .glb output",
        ),
        ("out.glb", &["--preset", "web", "--mipmaps"], ktx2_only),
        (
            "out.glb",
            &["--preset", "web", "--ktx2-supercompression", "zstd"],
            "--ktx2-supercompression requires --texture-format ktx2",
        ),
        (
            "out.glb",
            &[
                "--preset",
                "web",
                "--texture-format",
                "ktx2",
                "--max-texture-size",
                "3",
            ],
            "--max-texture-size must be at least 4",
        ),
        (
            "out.glb",
            &["--texture-format", "png", "--jpeg-quality", "85"],
            "--jpeg-quality requires --texture-format jpeg or web",
        ),
        ("out.glb", &["--jpeg-quality", "0"], "--jpeg-quality"),
        ("out.glb", &["--jpeg-quality", "101"], "--jpeg-quality"),
        (
            "out.glb",
            &["--max-texture-size", "0"],
            "--max-texture-size",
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
