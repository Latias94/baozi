use super::*;

use baozi::Importer;
use baozi::image_codec::ImageContainerFormat::{Jpeg, Png, WebP};
use baozi::image_codec::{TextureTranscoder, inspect_image_data};

const OPENGL_NORMAL: [u8; 4] = [101, 61, 221, 255];
const DIRECTX_NORMAL: [u8; 4] = [101, 194, 221, 255];

fn convert(dir: &Path, input: &str, output: &str, flags: &[&str]) -> Value {
    let mut args = vec!["convert", input, output, "--json"];
    args.extend_from_slice(flags);
    report(dir, &args, 0)
}

fn textured_cube() -> Scene {
    let mut scene = cube(2.0, [0.0, 2.0, 0.0], false);
    let mut material = Material::default();
    for (role, pixel) in [
        (TextureRole::Occlusion, [51, 0, 0, 255]),
        (TextureRole::MetallicRoughness, [0, 93, 173, 255]),
        (TextureRole::Normal, OPENGL_NORMAL),
    ] {
        add_map(&mut scene, &mut material, role, png(2, 2, pixel));
    }
    assign_material(&mut scene, material);
    scene
}

fn read_scene(dir: &Path, name: &str) -> Scene {
    Importer::default().read_file(dir.join(name)).unwrap().scene
}

fn texture_image(scene: &Scene, role: TextureRole) -> &Image {
    let material = scene.meshes[0].primitives[0].material.unwrap();
    let texture = scene[material].binding(role).unwrap().texture;
    &scene[scene[texture].image]
}

fn texture_pixel(scene: &Scene, role: TextureRole) -> [u8; 4] {
    let image = texture_image(scene, role);
    let decoded =
        decode_image_rgba8(image, DecodeLimits::default(), &CancellationToken::new()).unwrap();
    decoded.bytes[..4].try_into().unwrap()
}

fn assert_orm(scene: &Scene) {
    let mr = texture_image(scene, TextureRole::MetallicRoughness);
    let ao = texture_image(scene, TextureRole::Occlusion);
    assert!(std::ptr::eq(mr, ao));
    assert_eq!(
        texture_pixel(scene, TextureRole::MetallicRoughness),
        [51, 93, 173, 255]
    );
}

#[test]
fn convert_target_presets_pack_orm_for_godot_and_bevy() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "material.glb", &textured_cube());
    for target in ["godot", "bevy"] {
        let name = format!("{target}.glb");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        assert_eq!(converted["target"], target);
        assert_eq!(converted["output_space"], json!(SceneSpace::GLTF));
        let document = glb_document(&dir.join(&name));
        assert_eq!(document["images"].as_array().unwrap().len(), 2);
        assert_eq!(document["textures"].as_array().unwrap().len(), 2);
        let output = read_scene(dir, &name);
        assert_orm(&output);
        assert_eq!(texture_pixel(&output, TextureRole::Normal), OPENGL_NORMAL);
        assert!(output.meshes[0].primitives[0].tangents.is_some());
        assert!(output.meshes[0].primitives[0].normals.is_some());
        let strict = report(dir, &["check", &name, "--strict", "--json"], 0);
        assert_eq!(strict["valid"], true);
    }
}

#[test]
fn convert_unreal_and_unity_target_profiles_follow_the_output_format() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "material.glb", &textured_cube());
    for (target, space, packed, normal) in [
        (
            "unreal",
            SceneSpace::UNREAL,
            [51, 93, 173, 255],
            DIRECTX_NORMAL,
        ),
        ("unity", SceneSpace::UNITY, [173, 0, 0, 162], OPENGL_NORMAL),
    ] {
        let name = format!("{target}.obj");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        assert_eq!(converted["output_space"], json!(space));
        let scene = read_scene(dir, &name);
        assert_eq!(texture_pixel(&scene, TextureRole::Metallic), packed);
        assert_eq!(texture_pixel(&scene, TextureRole::Normal), normal);
        let (min, max) = scene.compute_bounds_f64().unwrap();
        let (up, units) = if target == "unreal" {
            (2, 100.0)
        } else {
            (1, 1.0)
        };
        // The OBJ writer emits coordinates in the conditioned basis and units.
        assert_eq!(min[up], 2.0 * units);
        assert_eq!(max[up], 4.0 * units);

        let name = format!("{target}.glb");
        let profile_code = format!("target.{target}_gltf_profile");
        let converted = convert(dir, "material.glb", &name, &["--target", target]);
        let diagnostics = converted["diagnostics"]["postprocess"].as_array().unwrap();
        assert!(diagnostics.iter().any(|row| row["code"] == profile_code));
        assert_eq!(converted["output_space"], json!(SceneSpace::GLTF));
        let scene = read_scene(dir, &name);
        assert_orm(&scene);
        assert_eq!(texture_pixel(&scene, TextureRole::Normal), OPENGL_NORMAL);
        let flags = [
            "convert",
            "material.glb",
            &name,
            "--target",
            target,
            "--dry-run",
        ];
        let text = run(dir, &flags);
        assert!(text.status.success(), "{text:?}");
        assert!(
            String::from_utf8_lossy(&text.stderr).contains(&profile_code),
            "{text:?}"
        );
    }

    for target_flags in [&["--target", "unreal"][..], &[]] {
        let args = [target_flags, &["--normal-handedness", "directx"]].concat();
        let converted = convert(dir, "material.glb", "directx.glb", &args);
        if !target_flags.is_empty() {
            let message = converted["diagnostics"]["postprocess"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["code"] == "target.unreal_gltf_profile")
                .unwrap()["message"]
                .as_str()
                .unwrap();
            assert!(
                !message.contains("Use --normal-handedness directx"),
                "{message}"
            );
        }
        let directx = read_scene(dir, "directx.glb");
        assert_eq!(texture_pixel(&directx, TextureRole::Normal), DIRECTX_NORMAL);
    }
    let flags = [
        "--target=unreal",
        "--space=gltf",
        "--unit=mm",
        "--normal-handedness=opengl",
    ];
    let overrides = convert(dir, "material.glb", "override.obj", &flags);
    let mut millimeters = SceneSpace::GLTF;
    millimeters.unit_scale_to_meters = Some(0.001);
    assert_eq!(overrides["output_space"], json!(millimeters));
    let scene = read_scene(dir, "override.obj");
    assert_eq!(texture_pixel(&scene, TextureRole::Normal), OPENGL_NORMAL);
    assert_eq!(scene.compute_bounds_f64().unwrap().1[1], 4000.0);
}

fn noisy_jpeg() -> Image {
    let mut state = 19_u32;
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let gray = (state >> 24) as u8;
            [gray, gray, gray, 255]
        })
        .collect();
    let mut scene = Scene::new();
    let mut material = Material::default();
    let image = encoded(encode_rgba8_png(64, 64, &pixels).unwrap(), "image/png");
    add_map(&mut scene, &mut material, TextureRole::BaseColor, image);
    scene.add_material(material);
    Pipeline::new()
        .with(TextureTranscoder::jpeg().with_jpeg_quality(30).into_pass())
        .run(&mut scene)
        .unwrap();
    scene.images.pop().unwrap()
}

fn encoded_bytes(image: &Image) -> &[u8] {
    let ImageData::Encoded { bytes, .. } = &image.data else {
        panic!("expected an encoded image");
    };
    bytes.as_ref()
}

fn glb_document(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.starts_with(b"glTF"));
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + len]).unwrap()
}

#[test]
fn convert_target_web_keeps_compact_jpeg_and_normalizes_physical_extent() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let jpeg = noisy_jpeg();
    assert_eq!(inspect_image_data(&jpeg.data).format, Jpeg);
    let mut scene = cube(4.0, [4.0, 8.0, 4.0], false);
    let mut material = Material::default();
    for (role, image) in [
        (TextureRole::Normal, jpeg.clone()),
        (TextureRole::MetallicRoughness, jpeg.clone()),
        (TextureRole::BaseColor, png(2050, 1, [80, 90, 100, 255])),
    ] {
        add_map(&mut scene, &mut material, role, image);
    }
    assign_material(&mut scene, material);
    write_scene(dir, "noisy.glb", &scene);

    let flags = ["--target", "web", "--ground", "--normalize-extent", "1.0"];
    let converted = convert(dir, "noisy.glb", "web.glb", &flags);
    assert_eq!(converted["target"], "web");
    let web_doc = glb_document(&dir.join("web.glb"));
    assert!(
        web_doc["extensionsUsed"]
            .as_array()
            .unwrap()
            .contains(&json!("EXT_meshopt_compression"))
    );
    let web = read_scene(dir, "web.glb");
    let base_color = inspect_image_data(&texture_image(&web, TextureRole::BaseColor).data);
    assert_eq!(base_color.width, Some(2048));
    assert_eq!(base_color.height, Some(1));
    let flags = ["--target=web", "--texture-format=webp"];
    convert(dir, "noisy.glb", "lossless.glb", &flags);
    let lossless = read_scene(dir, "lossless.glb");
    let source = encoded_bytes(&jpeg);
    for role in [TextureRole::Normal, TextureRole::MetallicRoughness] {
        assert_eq!(encoded_bytes(texture_image(&web, role)), source);
        let larger = texture_image(&lossless, role);
        assert_eq!(inspect_image_data(&larger.data).format, WebP);
        assert!(encoded_bytes(larger).len() > source.len());
    }
    let lint = report(dir, &["lint", "web.glb", "--json"], 0);
    assert_eq!(lint["metrics"]["unit_scale_to_meters"], 1.0);
    assert!((lint["metrics"]["max_extent_meters"].as_f64().unwrap() - 1.0).abs() < 1e-6);
    assert!(lint["metrics"]["min_up_meters"].as_f64().unwrap().abs() < 1e-6);
}

#[test]
fn convert_target_respects_explicit_pipeline_and_texture_flags() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write_scene(dir, "in.glb", &textured_cube());
    let args = "convert in.glb override.glb --target=web --preset=fast --optimize=false \
        --compress=none --texture-format=png --max-texture-size=1 --normal-handedness=directx \
        --center --simplify=0.5 --progress --json";
    let output = run(dir, &args.split_ascii_whitespace().collect::<Vec<_>>());
    assert!(output.status.success(), "{output:?}");
    let progress = std::str::from_utf8(&output.stderr).unwrap();
    assert!(!progress.contains("optimize_vertex_cache"));
    assert!(progress.contains("generate_tangents"), "{progress}");
    let pack = progress.find("postprocess pack_pbr_channels").unwrap();
    let flip = progress.find("postprocess flip_normal_green").unwrap();
    let transcode = progress.find("postprocess transcode_images").unwrap();
    assert!(pack < flip && flip < transcode);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["counts_after"]["triangles"].as_u64().unwrap() < 12);
    let doc = glb_document(&dir.join("override.glb"));
    assert!(!doc.to_string().contains("EXT_meshopt_compression"));
    let scene = read_scene(dir, "override.glb");
    assert_orm(&scene);
    for role in [TextureRole::Normal, TextureRole::MetallicRoughness] {
        let metadata = inspect_image_data(&texture_image(&scene, role).data);
        assert_eq!(metadata.format, Png);
        assert_eq!(metadata.width, Some(1));
        assert_eq!(metadata.height, Some(1));
    }
    let (min, max) = scene.compute_bounds_f64().unwrap();
    assert!(
        min.iter()
            .zip(max)
            .all(|(min, max)| (min + max).abs() < 1e-6)
    );
}
