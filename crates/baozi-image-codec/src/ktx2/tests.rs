use baozi_core::{
    Image, ImageData, Material, PixelFormat, Scene, SharedBytes, Texture, TextureBinding,
    TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi_postprocess::{Pipeline, PostProcessErrorKind};

use super::*;
use crate::TextureTranscoder;
use crate::resize::{Filter, NormalMap};

#[derive(Default)]
struct Settings {
    limits: DecodeLimits,
    srgb: bool,
    normal_swizzle: Option<TextureChannelSwizzle>,
    mipmaps: bool,
    supercompression: Ktx2Supercompression,
}

fn transcode(
    size: [u32; 2],
    pixels: Vec<u8>,
    settings: Settings,
    output_budget: usize,
) -> Result<SharedBytes, PostProcessError> {
    let mut scene = Scene::new();
    let image = scene.add_image(Image::new(ImageData::Pixels {
        width: size[0],
        height: size[1],
        format: PixelFormat::Rgba8,
        bytes: SharedBytes::from(pixels),
    }));
    let layout = match settings.normal_swizzle {
        Some(swizzle) => Some((TextureRole::Normal, swizzle)),
        None if settings.srgb => Some((TextureRole::BaseColor, TextureChannelSwizzle::RGBA)),
        None => None,
    };
    if let Some((role, swizzle)) = layout {
        let texture = scene.add_texture(Texture::new(image));
        let mut binding = TextureBinding::new(role, texture);
        binding.swizzle = swizzle;
        let mut material = Material::default();
        material.bindings.push(binding);
        scene.add_material(material);
    }
    Pipeline::new()
        .with(
            TextureTranscoder::ktx2_uastc()
                .with_limits(settings.limits)
                .with_mipmaps(settings.mipmaps)
                .with_ktx2_supercompression(settings.supercompression)
                .into_pass()
                .with_max_output_bytes(output_budget),
        )
        .run(&mut scene)?;
    let ImageData::Encoded {
        bytes, media_type, ..
    } = scene.images.pop().unwrap().data
    else {
        panic!("expected a KTX2 replacement");
    };
    assert_eq!(media_type.as_deref(), Some("image/ktx2"));
    Ok(bytes)
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..][..4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..][..8].try_into().unwrap())
}

fn level_bytes(bytes: &[u8], index: usize) -> &[u8] {
    let entry = 80 + 24 * index;
    let offset = read_u64(bytes, entry) as usize;
    let length = read_u64(bytes, entry + 8) as usize;
    &bytes[offset..][..length]
}

fn resize(
    source: [u32; 2],
    target: [u32; 2],
    pixels: &[[u8; 4]],
    srgb: bool,
    normal_map: bool,
) -> Vec<u8> {
    let limits = DecodeLimits::default();
    Filter::new(srgb, normal_map.then_some(NormalMap::Rgb), false)
        .resize(
            limits.dimensions(source[0], source[1]).unwrap(),
            pixels.as_flattened(),
            limits.dimensions(target[0], target[1]).unwrap(),
            || Ok(()),
        )
        .unwrap()
}

#[test]
fn writes_exact_ktx2_framing_and_srgb_dfd() {
    let color = [30, 100, 210, 255];
    let bytes = transcode(
        [8, 12],
        color.repeat(8 * 12),
        Settings {
            srgb: true,
            mipmaps: true,
            ..Settings::default()
        },
        384,
    )
    .unwrap();
    assert_eq!(&bytes[..12], b"\xabKTX 20\xbb\r\n\x1a\n");
    let header = std::array::from_fn::<_, 13, _>(|index| read_u32(&bytes, 12 + index * 4));
    assert_eq!(header, [0, 1, 8, 12, 0, 0, 1, 4, 0, 176, 44, 0, 0]);
    assert_eq!([read_u64(&bytes, 64), read_u64(&bytes, 72)], [0, 0]);

    assert_eq!(bytes.len(), 384);
    for (index, (offset, length)) in [(288, 96), (256, 32), (240, 16), (224, 16)]
        .into_iter()
        .enumerate()
    {
        let entry = 80 + index * 24;
        assert_eq!(read_u64(&bytes, entry), offset);
        assert_eq!(read_u64(&bytes, entry + 8), length);
        assert_eq!(read_u64(&bytes, entry + 16), length);
        assert_eq!(
            level_bytes(&bytes, index),
            uastc::encode(&[color; 16]).repeat(length as usize / 16)
        );
    }
    let dfd = &bytes[176..220];
    assert_eq!(
        [
            read_u32(dfd, 0),
            read_u32(dfd, 4),
            read_u32(dfd, 8),
            read_u32(dfd, 36),
            read_u32(dfd, 40),
        ],
        [44, 0, 0x0028_0002, 0, u32::MAX]
    );
    assert_eq!(
        &dfd[12..32],
        &[
            166, 1, 2, 0, 3, 3, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 127, 0
        ]
    );
    assert_eq!(&dfd[32..36], &[0; 4]);
    assert_eq!(&bytes[220..224], &[0; 4]);
}

#[test]
fn zstd_levels_are_contiguous_and_inflate_to_the_uncompressed_uastc_blocks() {
    use std::io::Read;

    let size = [32, 16];
    let pixels = [217, 64, 13, 255].repeat(32 * 16);
    let settings = |supercompression| Settings {
        mipmaps: true,
        srgb: true,
        supercompression,
        ..Settings::default()
    };
    let plain = transcode(
        size,
        pixels.clone(),
        settings(Ktx2Supercompression::None),
        usize::MAX,
    )
    .unwrap();
    let zstd = settings(Ktx2Supercompression::zstd());
    let compressed = transcode(size, pixels.clone(), zstd, usize::MAX).unwrap();
    let count = read_u32(&compressed, 40) as usize;
    assert_eq!(count, 6);
    assert_eq!(read_u32(&compressed, 44), 2);
    assert_eq!(
        [read_u64(&compressed, 64), read_u64(&compressed, 72)],
        [0, 0]
    );
    let mut next = (read_u32(&compressed, 48) + read_u32(&compressed, 52)) as usize;
    assert!(!next.is_multiple_of(16));
    for mip in (0..count).rev() {
        let entry = 80 + mip * 24;
        assert_eq!(read_u64(&compressed, entry), next as u64);
        let frame = level_bytes(&compressed, mip);
        let expected = level_bytes(&plain, mip);
        assert_eq!(read_u64(&compressed, entry + 16), expected.len() as u64);
        let mut inflated = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(frame)
            .unwrap()
            .read_to_end(&mut inflated)
            .unwrap();
        assert_eq!(inflated, expected);
        next += frame.len();
    }
    assert_eq!(next, compressed.len());
    assert!(compressed.len() < plain.len());
    assert_eq!(
        transcode(
            size,
            pixels.clone(),
            settings(Ktx2Supercompression::zstd()),
            next
        )
        .unwrap(),
        compressed
    );
    let error = transcode(
        size,
        pixels,
        settings(Ktx2Supercompression::zstd()),
        next - 1,
    )
    .unwrap_err();
    assert!(error.to_string().contains("output budget"));
}

#[test]
fn writes_linear_rgba_dfd_and_one_level_without_mipmaps() {
    let bytes = transcode(
        [1, 2],
        [12, 48, 128, 96].repeat(2),
        Settings {
            normal_swizzle: Some(TextureChannelSwizzle::RGB),
            ..Settings::default()
        },
        176,
    )
    .unwrap();
    assert_eq!(
        [
            read_u32(&bytes, 20),
            read_u32(&bytes, 24),
            read_u32(&bytes, 40)
        ],
        [4, 4, 1]
    );
    let dfd = &bytes[104..148];
    assert_eq!(&dfd[12..16], &[166, 0, 1, 0]);
    assert_eq!(dfd[31], 3);
    assert_eq!(&bytes[148..160], &[0; 12]);
    assert_eq!(level_bytes(&bytes, 0).len(), 16);
    assert_eq!(bytes.len(), 176);
}

#[test]
fn block_rows_and_partial_mips_use_actual_texels_and_clamp_to_edges() {
    let colors = [
        [[0, 0, 0, 255], [100, 0, 0, 255], [200, 0, 0, 255]],
        [[0, 120, 0, 255], [100, 120, 0, 255], [200, 120, 0, 255]],
    ];
    let rows = colors.map(|row| {
        row.into_iter()
            .flat_map(|color| color.repeat(4))
            .collect::<Vec<_>>()
            .repeat(4)
    });
    let bytes = transcode(
        [12, 8],
        rows.concat(),
        Settings {
            mipmaps: true,
            ..Settings::default()
        },
        usize::MAX,
    )
    .unwrap();
    assert_eq!(read_u32(&bytes, 40), 4);
    for (block, color) in level_bytes(&bytes, 0)
        .as_chunks::<16>()
        .0
        .iter()
        .zip(colors.into_iter().flatten())
    {
        assert_eq!(*block, uastc::encode(&[color; 16]));
    }
    let pixels = std::array::from_fn(|index| colors[(index / 4).min(1)][(index % 4).min(2)]);
    assert_eq!(level_bytes(&bytes, 2), uastc::encode(&pixels));
    assert_eq!(
        level_bytes(&bytes, 3),
        uastc::encode(&[[100, 60, 0, 255]; 16])
    );
}

#[test]
fn base_resampling_retains_the_full_uv_domain() {
    let pixels = [[0, 0, 0, 0], [120, 120, 120, 60], [240, 240, 240, 120]];
    let expected_row = [
        [0, 0, 0, 0],
        [80, 80, 80, 40],
        [160, 160, 160, 80],
        [240, 240, 240, 120],
    ];
    assert_eq!(
        resize([3, 1], [4, 4], &pixels, false, false),
        expected_row.as_flattened().repeat(4)
    );
    let bytes = transcode(
        [3, 1],
        pixels.as_flattened().to_vec(),
        Settings::default(),
        usize::MAX,
    )
    .unwrap();
    let expected = std::array::from_fn(|index| expected_row[index % 4]);
    assert_eq!(level_bytes(&bytes, 0), uastc::encode(&expected));
}

#[test]
fn rg_normal_filtering_reconstructs_z_for_bases_and_mips() {
    let source = [255, 128, 0, 255];
    let filtered = [255, 128, 128, 255];
    let rg = TextureChannelSwizzle::Two([TextureChannel::Red, TextureChannel::Green]);
    for (size, mipmaps, base) in [([4, 4], true, source), ([3, 2], false, filtered)] {
        let bytes = transcode(
            size,
            source.repeat((size[0] * size[1]) as usize),
            Settings {
                normal_swizzle: Some(rg),
                mipmaps,
                ..Settings::default()
            },
            usize::MAX,
        )
        .unwrap();
        let levels = if mipmaps { 3 } else { 1 };
        assert_eq!(read_u32(&bytes, 40), levels as u32);
        assert_eq!(level_bytes(&bytes, 0), uastc::encode(&[base; 16]));
        for level in 1..levels {
            assert_eq!(level_bytes(&bytes, level), uastc::encode(&[filtered; 16]));
        }
    }
}

#[test]
fn odd_mips_weight_fractional_coverage_and_all_source_edges() {
    let pixels = std::array::from_fn::<_, 15, _>(|index| {
        let row = index / 5;
        let red = match index % 5 {
            2 => 100,
            4 => (row as u8 + 1) * 50,
            _ => 0,
        };
        [red, 0, 0, if row == 2 { 255 } else { 0 }]
    });
    assert_eq!(
        resize([5, 3], [2, 1], &pixels, false, false),
        [20, 0, 0, 85, 60, 0, 0, 85]
    );
}

#[test]
fn srgb_color_uses_linear_light_without_gamma_correcting_alpha() {
    let pixels = [[0; 4], [255; 4]];
    assert_eq!(
        resize([2, 1], [1, 1], &pixels, true, false),
        [188, 188, 188, 128]
    );
    assert_eq!(resize([2, 1], [1, 1], &pixels, false, false), [128; 4]);

    let limits = DecodeLimits::default();
    let source = limits.dimensions(2, 1).unwrap();
    let target = limits.dimensions(1, 1).unwrap();
    let filter = Filter::new(true, None, true);
    assert_eq!(
        filter
            .resize(source, pixels.as_flattened(), target, || Ok(()))
            .unwrap(),
        [255, 255, 255, 128]
    );
    assert_eq!(
        filter
            .resize(source, &[200, 10, 50, 0, 5, 25, 255, 0], target, || Ok(()))
            .unwrap(),
        [0; 4]
    );
}

#[test]
fn normal_mips_normalize_vectors_and_handle_exact_cancellation() {
    assert_eq!(
        resize(
            [2, 1],
            [1, 1],
            &[[255, 128, 127, 0], [128, 255, 128, 255]],
            true,
            true,
        ),
        [218, 218, 128, 128]
    );
    assert_eq!(
        resize(
            [2, 1],
            [1, 1],
            &[[255, 128, 127, 24], [0, 127, 128, 42]],
            false,
            true,
        ),
        [128, 128, 255, 33]
    );
}

#[test]
fn filtering_checks_for_cancellation_during_rows() {
    let limits = DecodeLimits::default();
    let source = limits.dimensions(5, 5).unwrap();
    let target = limits.dimensions(8, 8).unwrap();
    let mut polls = 0;
    let error = Filter::new(false, None, false)
        .resize(source, &[255; 100], target, || {
            polls += 1;
            if polls == 3 {
                return Err(PostProcessErrorKind::Cancelled.into());
            }
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(polls, 3);
}

#[test]
fn rejects_output_budgets_below_the_complete_byte_length() {
    let error = transcode(
        [8, 12],
        [255; 4].repeat(8 * 12),
        Settings {
            mipmaps: true,
            ..Settings::default()
        },
        383,
    )
    .unwrap_err();
    assert!(error.to_string().contains("output budget of 383 bytes"));
}

#[test]
fn counts_the_source_and_only_simultaneous_mip_work_planes() {
    for (size, peak) in [([16, 12], 1008), ([5, 3], 220)] {
        let pixels = [255; 4].repeat((size[0] * size[1]) as usize);
        let settings = |budget| Settings {
            limits: DecodeLimits::default().with_max_pixel_bytes(budget),
            mipmaps: true,
            ..Settings::default()
        };
        let error = transcode(size, pixels.clone(), settings(peak - 1), usize::MAX).unwrap_err();
        assert!(error.to_string().contains("pixel memory limit"));
        transcode(size, pixels, settings(peak), usize::MAX).unwrap();
    }
}

#[test]
fn rejects_block_alignment_outside_dimension_limits_and_integer_range() {
    let error = transcode(
        [5, 3],
        [255; 4].repeat(5 * 3),
        Settings {
            limits: DecodeLimits::default().with_max_dimension(7),
            ..Settings::default()
        },
        usize::MAX,
    )
    .unwrap_err();
    assert!(error.to_string().contains("dimensions 8x4"));
    assert!(block_aligned(u32::MAX).is_err());

    let largest = u32::MAX - 3;
    let limits = DecodeLimits::default()
        .with_max_dimension(u32::MAX)
        .with_max_pixel_bytes(usize::MAX);
    assert!(limits.dimensions(largest, largest).is_err());
}
