use baozi::{
    ExportMode, Exporter, ImportMode, SceneSpace,
    scene::{
        AttributeDomain, LogicalMesh, MaterialId, Node, Primitive, TexcoordChannel, TexcoordValues,
        TopologyKind,
    },
};

use super::*;

const ALPHA_PNG: &[u8] = include_bytes!("../corpus/image_codec_transcode/alpha_png_resize.bin");
const NORMAL_WEBP: &[u8] = include_bytes!("../corpus/image_codec_transcode/normal_webp_resize.bin");
const OPAQUE_JPEG: &[u8] = include_bytes!("../corpus/image_codec_transcode/opaque_jpeg.bin");
const WEB_JPEG: &[u8] = include_bytes!("../corpus/image_codec_transcode/opaque_web_jpeg.bin");
const WEB_WEBP: &[u8] = include_bytes!("../corpus/image_codec_transcode/alpha_web_webp.bin");
const PRESERVE_WEBP: &[u8] =
    include_bytes!("../corpus/image_codec_transcode/data_preserve_webp.bin");
const KTX2_MIPS: &[u8] = include_bytes!("../corpus/image_codec_transcode/srgb_ktx2_zstd_mips.bin");
const NATIVE_JPEG: &[u8] = include_bytes!("../corpus/image_codec_transcode/native_jpeg_resize.bin");
const TOO_WIDE: &[u8] = include_bytes!("../corpus/image_codec_transcode/oversize_png.bin");

fn replay(seed: &[u8]) -> Scene {
    let input = Input::parse(seed).unwrap();
    let scene = input.run().unwrap();
    assert_eq!(input.run().unwrap().images[0].data, scene.images[0].data);
    scene
}

fn encoded<'a>(scene: &'a Scene, expected_mime: &str) -> &'a [u8] {
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &scene.images[0].data
    else {
        panic!("expected one encoded image");
    };
    assert_eq!(media_type.as_deref(), Some(expected_mime));
    bytes
}

fn raster(scene: &Scene, mime: &str, [width, height]: [u32; 2]) -> DecodedImage {
    assert!(!encoded(scene, mime).is_empty());
    let decoded = decode_image_rgba8(
        &scene.images[0],
        decode_limits(MAX_OUTPUT_BYTES),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!([decoded.width, decoded.height], [width, height]);
    decoded
}

#[test]
fn seed_resize_distinguishes_opacity_and_unit_normals() {
    let opacity = raster(&replay(ALPHA_PNG), PNG, [4, 2]);
    let straight = Input {
        alpha_mode: AlphaMode::Opaque,
        ..Input::parse(ALPHA_PNG).unwrap()
    };
    let straight = raster(&straight.run().unwrap(), PNG, [4, 2]);
    let normal = raster(&replay(NORMAL_WEBP), WEBP, [4, 2]);

    assert_eq!(opacity.bytes.as_ref(), [255, 0, 0, 128].repeat(8));
    assert_eq!(straight.bytes.as_ref(), [188, 0, 0, 128].repeat(8));
    assert_eq!(normal.bytes.as_ref(), [218, 218, 128, 255].repeat(8));
}

#[test]
fn seeds_select_jpeg_or_lossless_webp_by_usage_and_opacity() {
    for seed in [OPAQUE_JPEG, WEB_JPEG] {
        let decoded = raster(&replay(seed), JPEG, [8, 4]);
        assert!(
            decoded
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
    let alpha_webp = raster(&replay(WEB_WEBP), WEBP, [8, 4]);
    assert_eq!(&alpha_webp.bytes[..8], &[255, 0, 0, 255, 0, 0, 0, 0]);

    let web = Input::parse(WEB_JPEG).unwrap();
    let data = Input::parse(PRESERVE_WEBP).unwrap();
    let web_data = Input {
        binding: data.binding,
        ..web
    };
    raster(&web_data.run().unwrap(), WEBP, [8, 4]);

    let alpha = Input::parse(WEB_WEBP).unwrap();
    assert!(
        Input {
            target: Target::Jpeg,
            ..alpha
        }
        .run()
        .is_err()
    );
    assert!(
        Input {
            target: Target::Jpeg,
            ..web_data
        }
        .run()
        .is_err()
    );
}

#[test]
fn seeds_keep_native_bytes_or_resize_even_with_passthrough_enabled() {
    let data = raster(&replay(PRESERVE_WEBP), WEBP, [4, 2]);
    assert_eq!(data.bytes.as_ref(), [128, 100, 109, 255].repeat(8));
    raster(&replay(NATIVE_JPEG), PNG, [4, 2]);

    for (seed, mime) in [(PRESERVE_WEBP, WEBP), (NATIVE_JPEG, JPEG)] {
        let input = Input {
            max_dimension: None,
            max_output_bytes: 0,
            ..Input::parse(seed).unwrap()
        };
        assert_eq!(encoded(&input.run().unwrap(), mime), input.payload);
    }
}

#[test]
fn seeds_exercise_dimension_pixel_and_output_limits() {
    assert!(Input::parse(TOO_WIDE).unwrap().run().is_err());
    let png = Input::parse(ALPHA_PNG).unwrap();
    let pixel_limited = Input {
        limits: png.limits.with_max_pixel_bytes(8 * 4 * 4 - 1),
        ..png
    };
    assert!(pixel_limited.run().is_err());

    let ktx = Input::parse(KTX2_MIPS).unwrap();
    let scene = ktx.run().unwrap();
    let bytes = encoded(&scene, KTX2);
    let exact = Input {
        max_output_bytes: bytes.len(),
        ..ktx
    };
    assert_eq!(encoded(&exact.run().unwrap(), KTX2), bytes);
    assert!(
        Input {
            max_output_bytes: bytes.len() - 1,
            ..ktx
        }
        .run()
        .is_err()
    );
}

#[test]
fn zstd_mip_seed_round_trips_through_strict_glb() {
    let mut scene = replay(KTX2_MIPS);
    let bytes = encoded(&scene, KTX2);
    assert_eq!([read_u32(bytes, 20), read_u32(bytes, 24)], [8, 4]);
    assert_eq!(read_u32(bytes, 40), 4);
    // The smallest mip starts at the DFD end, which is not 16-byte aligned.
    assert_eq!(read_u64(bytes, 80 + 3 * 24), 220);

    scene.space = SceneSpace::GLTF;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.material = Some(MaterialId(0));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene.validate().unwrap();

    let (glb, exported) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("texture.glb", &scene)
        .unwrap();
    assert!(glb.starts_with(b"glTF") && glb.len() <= MAX_OUTPUT_BYTES);
    assert!(exported.diagnostics.is_empty());
    assert!(exported.written_sidecars.is_empty());

    let readback = crate::support::read_gltf(&glb, ImportMode::Strict).unwrap();
    assert!(readback.diagnostics.is_empty());
    readback.scene.validate().unwrap();
    assert_eq!(readback.scene.images.len(), 1);
    assert_eq!(readback.scene.textures.len(), 1);
    assert_eq!(readback.scene.textures[0].image, ImageId(0));
    assert_eq!(
        readback.scene.materials[0].bindings,
        scene.materials[0].bindings
    );
    assert_eq!(encoded(&readback.scene, KTX2), encoded(&scene, KTX2));
}
